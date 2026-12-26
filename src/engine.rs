//! The gate every update has to pass, and the verification after it.

use crate::config::{Config, State};
use crate::discover::{Install, Product, Route};
use crate::exec;
use crate::version::Version;
use crate::win::{self, Process};
use crate::{rollback, target};
use std::path::{Path, PathBuf};
use std::time::Duration;

const PROBE_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_FAILURES: u32 = 3;
const PENDING: &str = "an update started and was never verified";

/// What the engine asks of the machine. Tests supply their own.
pub trait Host {
    fn signer(&self, exe: &Path) -> Result<String, String>;
    fn processes(&self) -> Result<Vec<Process>, String>;
    fn user_idle_secs(&self) -> Result<u64, String>;
    /// Body of an HTTPS GET of an official version pointer.
    fn fetch(&self, url: &str) -> Result<String, String>;
    /// Claude Code's own `autoUpdatesChannel`, if set.
    fn claude_channel(&self) -> Option<String>;
    fn now(&self) -> u64;
    fn update_timeout(&self) -> Duration {
        Duration::from_secs(20 * 60)
    }
}

pub struct RealHost {
    pub home: PathBuf,
    pub local: PathBuf,
}

impl Host for RealHost {
    fn signer(&self, exe: &Path) -> Result<String, String> {
        let script = "$s = Get-AuthenticodeSignature -LiteralPath $env:AGENTUP_TARGET; \
                      \"$($s.Status)\"; \"$($s.SignerCertificate.Subject)\"";
        let target = exe.to_string_lossy();
        let out = exec::powershell(script, &[("AGENTUP_TARGET", &target)])
            .map_err(|e| format!("signature check failed: {e}"))?;
        parse_signature(&out.text)
    }

    fn processes(&self) -> Result<Vec<Process>, String> {
        win::processes().map_err(|e| e.to_string())
    }

    fn user_idle_secs(&self) -> Result<u64, String> {
        win::user_idle_secs().map_err(|e| e.to_string())
    }

    fn fetch(&self, url: &str) -> Result<String, String> {
        let out = exec::run(
            &exec::system32("curl.exe"),
            &[
                "--fail",
                "--silent",
                "--show-error",
                "--proto",
                "=https",
                "--max-redirs",
                "0",
                "--max-time",
                "30",
                "--max-filesize",
                "5000000",
                url,
            ],
            &[],
            Duration::from_secs(45),
        )
        .map_err(|e| e.to_string())?;
        if out.code != 0 {
            return Err(format!("curl exited with {}", out.code));
        }
        Ok(out.text)
    }

    fn claude_channel(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.home.join(".claude\\settings.json")).ok()?;
        target::json_string(&text, "autoUpdatesChannel")
    }

    fn now(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
}

/// Takes `Status\nSubject` and returns the signer's common name if the signature is valid.
pub fn parse_signature(text: &str) -> Result<String, String> {
    let mut lines = text.lines().map(str::trim);
    if lines.next() != Some("Valid") {
        return Err("signature is missing or not valid".into());
    }
    let subject = lines.next().unwrap_or("");
    let rest = if let Some(s) = subject.strip_prefix("CN=") {
        s
    } else {
        subject.split(", CN=").nth(1).ok_or("signer has no name")?
    };
    let name = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => rest.split(", ").next(),
    };
    name.filter(|n| !n.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "signer has no name".into())
}

/// Signature, then `--version`, then `--help`. Nothing unsigned is ever executed.
pub fn probe(host: &dyn Host, install: &Install) -> Result<Version, String> {
    if !install.exe.is_file() {
        return Err("executable is missing".into());
    }
    let signer = host.signer(&install.exe)?;
    if !install.product.signers().contains(&signer.as_str()) {
        return Err(format!("unexpected signer: {signer}"));
    }
    let ask = |arg: &str| {
        let out = exec::run(
            &install.exe,
            &[arg],
            install.product.probe_env(),
            PROBE_TIMEOUT,
        )
        .map_err(|e| format!("{arg} failed: {e}"))?;
        if out.code != 0 {
            return Err(format!("{arg} exited with {}", out.code));
        }
        Ok(out.text)
    };
    let version = Version::find(&ask("--version")?).ok_or("--version printed no version")?;
    let help = ask("--help")?;
    if let Route::SelfUpdate(args) = &install.route {
        let listed = help
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == args[0]);
        if !listed {
            return Err(format!("--help does not list `{}`", args[0]));
        }
    }
    Ok(version)
}

/// For `<home>\.opencode\bin\opencode.exe`, returns `<home>` so OpenCode's
/// curl installer targets the exact copy being verified.
fn opencode_home_for(exe: &Path) -> Option<PathBuf> {
    let is_name = |name: Option<&std::ffi::OsStr>, want: &str| {
        name.is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(want))
    };
    if !is_name(exe.file_name(), "opencode.exe") {
        return None;
    }
    let bin = exe.parent()?;
    if !is_name(bin.file_name(), "bin") {
        return None;
    }
    let opencode_dir = bin.parent()?;
    if !is_name(opencode_dir.file_name(), ".opencode") {
        return None;
    }
    opencode_dir.parent().map(Path::to_path_buf)
}

/// Fails closed: an unreadable process with the same file name counts as busy.
pub fn busy(install: &Install, processes: &[Process]) -> bool {
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    let exe_name = install
        .exe
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    processes.iter().any(|p| match &p.path {
        None => p.name.to_lowercase() == exe_name,
        Some(path) => {
            let path = lower(path);
            install.roots.iter().any(|root| {
                let root = lower(root);
                // Also matches `claude.exe.old.123`, left by an earlier self-update.
                path == root
                    || path.starts_with(&format!("{root}\\"))
                    || path.starts_with(&format!("{root}."))
            })
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Disabled,
    ReportOnly(&'static str),
    NotDue,
    Blocked(String),
    Waiting(String),
    WouldUpdate(Version, Version),
    Current(Version),
    Updated(Version, Version),
    RolledBack(Version, String),
    Failed(String),
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Outcome::Disabled => write!(f, "disabled in config"),
            Outcome::ReportOnly(why) => write!(f, "report only: {why}"),
            Outcome::NotDue => write!(f, "checked recently"),
            Outcome::Blocked(why) => write!(f, "blocked: {why}"),
            Outcome::Waiting(why) => write!(f, "waiting: {why}"),
            Outcome::WouldUpdate(a, b) => write!(f, "would update {a} -> {b}"),
            Outcome::RolledBack(v, why) => write!(f, "FAILED and restored {v}: {why}"),
            Outcome::Current(v) => write!(f, "current: {v}"),
            Outcome::Updated(a, b) => write!(f, "updated {a} -> {b}"),
            Outcome::Failed(why) => write!(f, "FAILED: {why}"),
        }
    }
}

pub struct Options {
    pub dry_run: bool,
    /// Ignore the daily interval. Never ignores idle or safety checks.
    pub force_due: bool,
    /// Where the previous version of a copy is kept while it is being updated.
    pub backups: PathBuf,
}

fn idle_gate(host: &dyn Host, config: &Config, install: &Install) -> Result<(), String> {
    let idle = host
        .user_idle_secs()
        .map_err(|e| format!("cannot read idle time: {e}"))?;
    if idle < config.idle_minutes.saturating_mul(60) {
        return Err("you are using the computer".into());
    }
    let processes = host
        .processes()
        .map_err(|e| format!("cannot list processes: {e}"))?;
    if busy(install, &processes) {
        return Err("this copy is running".into());
    }
    Ok(())
}

/// The official latest stable version for a copy.
pub fn latest(host: &dyn Host, install: &Install) -> Result<Version, String> {
    let channel = host.claude_channel();
    let url = target::url(install, channel.as_deref())?;
    let body = host
        .fetch(url)
        .map_err(|e| format!("cannot read the official latest version: {e}"))?;
    target::parse(url, &body)
}

/// An update was cut short: put the saved version back and leave the copy quarantined.
fn recover(
    host: &dyn Host,
    config: &Config,
    state: &mut State,
    install: &Install,
    backup: &Path,
    save: &dyn Fn(&State) -> Result<(), String>,
) -> Outcome {
    let mut entry = state.0[&install.id].clone();
    let Some(before) = Version::parse(&entry.version) else {
        return Outcome::Blocked(format!("quarantined: {PENDING}"));
    };
    if let Err(why) = idle_gate(host, config, install) {
        return Outcome::Waiting(why);
    }
    let why = "an update was interrupted";
    let restored = rollback::restore(&install.exe, backup)
        .map_err(|e| e.to_string())
        .and_then(|()| probe(host, install));
    let outcome = match restored {
        Ok(v) if v == before => {
            entry.quarantine = format!("{why}; restored {before}");
            Outcome::RolledBack(before, why.into())
        }
        other => {
            let detail = other.map_or_else(|e| e, |v| format!("found {v}"));
            entry.quarantine = format!("{why}; restore FAILED: {detail}");
            Outcome::Failed(format!("{} (saved copy kept)", entry.quarantine))
        }
    };
    let restored_ok = matches!(outcome, Outcome::RolledBack(..));
    state.0.insert(install.id.clone(), entry);
    match save(state) {
        Ok(()) => {
            if restored_ok {
                let _ = std::fs::remove_file(backup);
            }
            outcome
        }
        Err(why) => Outcome::Failed(format!("cannot save state: {why}")),
    }
}

/// Handles one copy. `save` persists state and is called before the updater starts.
pub fn process(
    host: &dyn Host,
    config: &Config,
    state: &mut State,
    install: &Install,
    options: &Options,
    save: &dyn Fn(&State) -> Result<(), String>,
) -> Outcome {
    if config.disabled.contains(&install.id) {
        return Outcome::Disabled;
    }
    let command = match &install.route {
        Route::ReportOnly(why) => return Outcome::ReportOnly(why),
        Route::SelfUpdate(args) => args[0],
    };
    let backup = rollback::backup_path(&options.backups, &install.id, &install.exe);
    let entry = state.0.get(&install.id).cloned().unwrap_or_default();
    if !entry.quarantine.is_empty() {
        if entry.quarantine == PENDING && backup.is_file() && !options.dry_run {
            return recover(host, config, state, install, &backup, save);
        }
        return Outcome::Blocked(format!("quarantined: {}", entry.quarantine));
    }
    let interval = config.interval_hours.saturating_mul(3600);
    let now = host.now();
    // A timestamp in the future means the clock moved; treat it as due.
    let recent = entry.checked_at <= now && now - entry.checked_at < interval;
    if recent && !options.force_due {
        return Outcome::NotDue;
    }
    if let Err(why) = idle_gate(host, config, install) {
        return Outcome::Waiting(why);
    }
    let before = match probe(host, install) {
        Ok(v) => v,
        Err(why) => return Outcome::Blocked(why),
    };
    if !before.is_stable() {
        return Outcome::Blocked(format!("{before} is a pre-release; left as is"));
    }
    if Version::parse(&entry.version).is_some_and(|last| before.older_than(&last)) {
        return Outcome::Blocked(format!(
            "{before} is older than last seen {}",
            entry.version
        ));
    }
    let wanted = match latest(host, install) {
        Ok(v) => v,
        Err(why) => return Outcome::Blocked(why),
    };
    let mut done = entry.clone();
    done.version = before.to_string();
    if !before.older_than(&wanted) {
        if options.dry_run {
            return Outcome::Current(before);
        }
        done.checked_at = host.now();
        done.failures = 0;
        state.0.insert(install.id.clone(), done);
        return match save(state) {
            Ok(()) => Outcome::Current(before),
            Err(why) => Outcome::Failed(format!("cannot save state: {why}")),
        };
    }
    if options.dry_run {
        return Outcome::WouldUpdate(before, wanted);
    }

    if let Err(e) = rollback::save(&install.exe, &backup) {
        return Outcome::Blocked(format!("cannot keep a copy to roll back to: {e}"));
    }
    // Probing and copying take a while, so look again right before touching anything.
    if let Err(why) = idle_gate(host, config, install) {
        let _ = std::fs::remove_file(&backup);
        return Outcome::Waiting(why);
    }
    let mut pending = done.clone();
    pending.quarantine = PENDING.into();
    state.0.insert(install.id.clone(), pending);
    if let Err(why) = save(state) {
        let _ = std::fs::remove_file(&backup);
        return Outcome::Blocked(format!("cannot save state: {why}"));
    }

    let exact = wanted.to_string();
    let opencode_home = (install.product == Product::OpenCode)
        .then(|| opencode_home_for(&install.exe))
        .flatten();
    let home_str = opencode_home.as_ref().map(|p| p.to_string_lossy());
    let mut env = Vec::new();
    if let Some(h) = home_str.as_deref() {
        env.push(("HOME", h));
    }
    let args: Vec<&str> = match install.product {
        // OpenCode accepts the version to move to, so it gets exactly the one checked.
        Product::OpenCode => vec![command, &exact, "--method", "curl"],
        _ => vec![command],
    };
    let problem = match exec::run(&install.exe, &args, &env, host.update_timeout()) {
        Ok(out) if out.code == 0 => None,
        Ok(out) => Some(format!("updater exited with {}", out.code)),
        Err(e) => Some(format!("updater: {e}")),
    };

    let after = probe(host, install).and_then(|after| {
        // The vendor may publish again while we work; the new pointer is then the target.
        if after == wanted || latest(host, install).is_ok_and(|newer| newer == after) {
            Ok(after)
        } else {
            Err(format!("expected {wanted}, found {after}"))
        }
    });
    done.checked_at = host.now();
    let outcome = match (after, problem) {
        (Ok(after), None) => {
            done.failures = 0;
            done.version = after.to_string();
            Outcome::Updated(before, after)
        }
        (after, problem) => {
            let why = [problem, after.err()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("; ");
            let untouched = rollback::same(&install.exe, &backup);
            let restored = rollback::restore(&install.exe, &backup)
                .map_err(|e| e.to_string())
                .and_then(|()| probe(host, install));
            match restored {
                // Nothing was changed, so this is only a failed attempt.
                Ok(v) if v == before && untouched => {
                    done.failures += 1;
                    if done.failures >= MAX_FAILURES {
                        done.quarantine = format!("failed {MAX_FAILURES} times: {why}");
                    }
                    Outcome::Failed(why)
                }
                Ok(v) if v == before => {
                    done.quarantine =
                        format!("update to {wanted} failed, restored {before}: {why}");
                    Outcome::RolledBack(before, why)
                }
                other => {
                    let detail = other.map_or_else(|e| e, |v| format!("found {v}"));
                    done.quarantine = format!("{why}; restore FAILED: {detail}");
                    Outcome::Failed(format!("{} (saved copy kept)", done.quarantine))
                }
            }
        }
    };
    let keep_backup = done.quarantine.contains("restore FAILED");
    state.0.insert(install.id.clone(), done);
    match save(state) {
        Ok(()) => {
            if !keep_backup {
                let _ = std::fs::remove_file(&backup);
            }
            outcome
        }
        Err(why) => Outcome::Failed(format!("cannot save state: {why}")),
    }
}
