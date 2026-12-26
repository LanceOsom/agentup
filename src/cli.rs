//! Command handling shared by the console and windowless binaries.

use crate::config::{Config, State};
use crate::discover::{self, Appx, Install, Places, Route};
use crate::engine::{self, Host, Options, RealHost};
use crate::{autostart, exec, win};
use std::io::Write;
use std::path::{Path, PathBuf};

const USAGE: &str = "agentup - fail-closed, idle-only updater for coding-agent CLIs

Usage: agentup <command>

  scan                     list every installed copy and its version (read only)
  check                    say what a run would do right now (read only)
  run [--force-due]        update eligible copies; --force-due skips the daily wait
  status                   show remembered state, including quarantines
  clear <id>               lift a quarantine after you have checked that copy
  autostart enable         register the quiet hourly task for the current user
  autostart disable        remove that task
  autostart print          show the task definition without registering it
  --help, --version
";

fn var_dir(name: &str) -> Result<PathBuf, String> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| format!("{name} is not set"))
}

fn appx_packages() -> Vec<Appx> {
    let script = "Get-AppxPackage | Where-Object { $_.Name -in 'OpenAI.Codex','Claude' } | \
                  ForEach-Object { \"$($_.Name)|$($_.Version)|$($_.InstallLocation)\" }";
    let Ok(out) = exec::powershell(script, &[]) else {
        return Vec::new();
    };
    out.text
        .lines()
        .filter_map(|line| {
            let mut f = line.trim().splitn(3, '|');
            Some(Appx {
                name: f.next()?.to_string(),
                version: f.next()?.to_string(),
                location: PathBuf::from(f.next()?),
            })
        })
        .collect()
}

/// Replaces `home` with `%USERPROFILE%` using ASCII case-insensitive matching.
pub fn redact_home(text: &str, home: &Path) -> String {
    let needle = home.to_string_lossy();
    if needle.is_empty() || !needle.is_ascii() {
        return text.replace(needle.as_ref(), "%USERPROFILE%");
    }
    let lower_needle = needle.to_ascii_lowercase();
    let lower_bytes = lower_needle.as_bytes();
    let text_bytes = text.as_bytes();
    let n = lower_bytes.len();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text_bytes.len() {
        if i + n <= text_bytes.len() && text_bytes[i..i + n].eq_ignore_ascii_case(lower_bytes) {
            out.push_str("%USERPROFILE%");
            i += n;
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

struct App {
    host: RealHost,
    data: PathBuf,
}

impl App {
    fn new() -> Result<App, String> {
        let home = var_dir("USERPROFILE")?;
        let local = var_dir("LOCALAPPDATA")?;
        let data = local.join("agentup");
        Ok(App {
            data,
            host: RealHost { home, local },
        })
    }

    fn installs(&self) -> Result<Vec<Install>, String> {
        Ok(discover::discover(&Places {
            home: self.host.home.clone(),
            local: self.host.local.clone(),
            roaming: var_dir("APPDATA")?,
            path: std::env::var_os("PATH")
                .map(|p| std::env::split_paths(&p).collect())
                .unwrap_or_default(),
            appx: appx_packages(),
        }))
    }

    /// Hides the user name in anything printed or logged.
    fn redact(&self, text: &str) -> String {
        redact_home(text, &self.host.home)
    }

    fn log(&self, line: &str) {
        let path = self.data.join("log.txt");
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024) {
            let _ = std::fs::rename(&path, self.data.join("log.old.txt"));
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{} {}", self.host.now(), self.redact(line));
        }
    }
}

fn say(text: &str) {
    // The windowless binary has no console; a failed write must not panic.
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn scan(app: &App) -> Result<(), String> {
    for i in app.installs()? {
        let version = match &i.app_version {
            Some(v) => v.clone(),
            // Desktop apps are not command-line tools and must not be launched.
            None if i.id == "antigravity-desktop" => "app".into(),
            None => match engine::probe(&app.host, &i) {
                Ok(v) => v.to_string(),
                Err(why) => format!("unverified ({why})"),
            },
        };
        let route = match &i.route {
            Route::SelfUpdate(a) => format!("{} {}", i.product.command(), a.join(" ")),
            Route::ReportOnly(why) => format!("report only: {why}"),
        };
        let latest = engine::latest(&app.host, &i).map_or_else(|why| why, |v| v.to_string());
        say(&app.redact(&format!(
            "{}\n  version: {version}\n  latest:  {latest}\n  path:    {}\n  update:  {route}",
            i.id,
            i.exe.display()
        )));
    }
    Ok(())
}

fn update(app: &App, options: Options) -> Result<(), String> {
    let config = Config::load(&app.data.join("config.txt"))?;
    let state_path = app.data.join("state.txt");
    let _lock = if options.dry_run {
        None
    } else {
        std::fs::create_dir_all(&app.data).map_err(|e| e.to_string())?;
        match win::single_instance("Local\\agentup-run") {
            Some(lock) => Some(lock),
            None => return Err("another run is in progress".into()),
        }
    };
    let mut state = State::load(&state_path)?;
    let save = |s: &State| s.save(&state_path).map_err(|e| e.to_string());
    let mut failed = false;
    for i in app.installs()? {
        let outcome = engine::process(&app.host, &config, &mut state, &i, &options, &save);
        let mut line = format!("{}: {outcome}", i.id);
        // Read-only checks also show the target for copies that are never touched.
        if options.dry_run && matches!(outcome, engine::Outcome::ReportOnly(_)) {
            if let Ok(v) = engine::latest(&app.host, &i) {
                line.push_str(&format!(" (official latest CLI: {v})"));
            }
        }
        say(&app.redact(&line));
        if !options.dry_run && !matches!(outcome, engine::Outcome::NotDue) {
            app.log(&line);
        }
        failed |= matches!(
            outcome,
            engine::Outcome::Failed(_) | engine::Outcome::RolledBack(..)
        );
    }
    if failed {
        return Err("at least one update failed".into());
    }
    Ok(())
}

fn autostart_command(app: &App, what: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let runner = exe.with_file_name("agentupw.exe");
    let user = win::current_user_sid().map_err(|e| format!("cannot identify current user: {e}"))?;
    let schtasks: &Path = &exec::system32("schtasks.exe");
    match what {
        "print" => say(&autostart::task_xml(&runner, &user)),
        "enable" => {
            let _lock = win::single_instance("Local\\agentup-run")
                .ok_or_else(|| "a run is in progress".to_string())?;
            std::fs::create_dir_all(&app.data).map_err(|e| e.to_string())?;
            autostart::enable(schtasks, &runner, &user, &app.data)?;
            say("autostart enabled");
        }
        "disable" => {
            let _lock = win::single_instance("Local\\agentup-run")
                .ok_or_else(|| "a run is in progress".to_string())?;
            autostart::disable(schtasks)?;
            say("autostart disabled");
        }
        _ => return Err("use: autostart enable|disable|print".into()),
    }
    Ok(())
}

fn dispatch(args: &[&str]) -> Result<(), (i32, String)> {
    let fail = |e: String| (1, e);
    match args {
        ["--help"] | ["-h"] | ["help"] => say(USAGE),
        ["--version"] => say(concat!("agentup ", env!("CARGO_PKG_VERSION"))),
        ["scan"] => scan(&App::new().map_err(fail)?).map_err(fail)?,
        ["check"] => update(
            &App::new().map_err(fail)?,
            Options {
                dry_run: true,
                force_due: true,
                backups: PathBuf::new(),
            },
        )
        .map_err(fail)?,
        ["run", rest @ ..] if matches!(rest, [] | ["--force-due"]) => update(
            &App::new().map_err(fail)?,
            Options {
                dry_run: false,
                force_due: !rest.is_empty(),
                backups: var_dir("LOCALAPPDATA")
                    .map_err(fail)?
                    .join("agentup\\backup"),
            },
        )
        .map_err(fail)?,
        ["status"] => {
            let app = App::new().map_err(fail)?;
            for (id, e) in State::load(&app.data.join("state.txt")).map_err(fail)?.0 {
                say(&app.redact(&format!(
                    "{id}: version {} checked {} failures {} {}",
                    e.version, e.checked_at, e.failures, e.quarantine
                )));
            }
        }
        ["clear", id] => {
            let app = App::new().map_err(fail)?;
            let _lock = win::single_instance("Local\\agentup-run")
                .ok_or_else(|| fail("a run is in progress".into()))?;
            let path = app.data.join("state.txt");
            let mut state = State::load(&path).map_err(fail)?;
            if state.0.remove(*id).is_none() {
                return Err(fail(format!("no state for {id}")));
            }
            state.save(&path).map_err(|e| fail(e.to_string()))?;
            say("cleared");
        }
        ["autostart", what] => autostart_command(&App::new().map_err(fail)?, what).map_err(fail)?,
        _ => return Err((2, USAGE.into())),
    }
    Ok(())
}

pub fn main_with_args() -> i32 {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match dispatch(&args) {
        Ok(()) => 0,
        Err((code, message)) => {
            let _ = writeln!(std::io::stderr(), "{message}");
            // A windowless run has nowhere else to report why it stopped.
            if args.first() == Some(&"run") {
                if let Ok(app) = App::new() {
                    app.log(&message);
                }
            }
            code
        }
    }
}
