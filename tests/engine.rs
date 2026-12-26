mod common;

use agentup::config::{Config, State};
use agentup::discover::{Install, Product, Route};
use agentup::engine::{self, Host, Options, Outcome};
use agentup::target;
use agentup::win::Process;
use common::{calls, fake, Temp};
use std::path::{Path, PathBuf};
use std::time::Duration;

struct FakeHost {
    signer: &'static str,
    processes: Result<Vec<PathBuf>, String>,
    idle: u64,
    /// What the official pointer says; `None` is a network failure.
    latest: Option<&'static str>,
    /// Which pointer was asked for.
    asked: std::cell::RefCell<Vec<String>>,
    channel: Option<&'static str>,
    now: u64,
    /// Generous by default: a freshly copied program can be slow to start.
    timeout: Duration,
}

impl Host for FakeHost {
    fn signer(&self, _: &Path) -> Result<String, String> {
        Ok(self.signer.into())
    }
    fn processes(&self) -> Result<Vec<Process>, String> {
        Ok(self
            .processes
            .clone()?
            .into_iter()
            .map(|p| Process {
                name: p.file_name().unwrap().to_string_lossy().into_owned(),
                path: Some(p),
            })
            .collect())
    }
    fn user_idle_secs(&self) -> Result<u64, String> {
        Ok(self.idle)
    }
    fn fetch(&self, url: &str) -> Result<String, String> {
        self.asked.borrow_mut().push(url.into());
        let v = self.latest.ok_or("offline")?;
        Ok(if url == target::OPENCODE {
            format!("{{\"channel\":\"latest\",\"version\":\"{v}\"}}")
        } else {
            format!("{v}\n")
        })
    }
    fn claude_channel(&self) -> Option<String> {
        self.channel.map(str::to_string)
    }
    fn now(&self) -> u64 {
        self.now
    }
    fn update_timeout(&self) -> Duration {
        self.timeout
    }
}

struct Rig {
    temp: Temp,
    host: FakeHost,
    install: Install,
    config: Config,
    state: State,
}

impl Rig {
    fn new(state: &str) -> Rig {
        let temp = Temp::new();
        let exe = temp.0.join("app").join("claude.exe");
        fake(&exe, state);
        Rig {
            host: FakeHost {
                signer: "Anthropic, PBC",
                processes: Ok(vec![PathBuf::from("C:\\other\\tool.exe")]),
                idle: 3600,
                latest: Some("1.1.0"),
                asked: Default::default(),
                channel: None,
                now: 1_000_000,
                timeout: Duration::from_secs(45),
            },
            install: Install {
                id: "claude-native".into(),
                product: Product::Claude,
                exe: exe.clone(),
                route: Route::SelfUpdate(&["update"]),
                roots: vec![exe],
                app_version: None,
            },
            config: Config::default(),
            state: State::default(),
            temp,
        }
    }

    fn go_with(&mut self, dry_run: bool, force_due: bool) -> Outcome {
        engine::process(
            &self.host,
            &self.config,
            &mut self.state,
            &self.install,
            &Options {
                dry_run,
                force_due,
                backups: self.temp.0.join("backup"),
            },
            &|_| Ok(()),
        )
    }

    fn go(&mut self) -> Outcome {
        self.go_with(false, false)
    }

    fn calls(&self) -> String {
        calls(&self.install.exe)
    }

    fn updated(&self) -> bool {
        self.calls().lines().any(|l| l.starts_with("update "))
    }

    /// Makes the fake updater damage its own program file, as a bad update would.
    fn break_exe_on_update(&self) {
        let state = self.install.exe.with_extension("state");
        let mut text = std::fs::read_to_string(&state).unwrap();
        text.push_str("replace_exe=1\n");
        std::fs::write(state, text).unwrap();
        std::fs::copy(&self.install.exe, self.temp.0.join("original.exe")).unwrap();
    }

    fn exe_is_original(&self) -> bool {
        agentup::rollback::same(&self.install.exe, &self.temp.0.join("original.exe"))
    }

    fn backup(&self) -> PathBuf {
        self.temp.0.join("backup\\claude-native\\claude.exe")
    }

    fn quarantine(&self) -> &str {
        &self.state.0[&self.install.id].quarantine
    }
}

fn text(o: &Outcome) -> String {
    o.to_string()
}

#[test]
fn updates_and_verifies_when_idle() {
    let mut rig = Rig::new("version=1.0.0\nnext=1.1.0\n");
    assert_eq!(text(&rig.go()), "updated 1.0.0 -> 1.1.0");
    assert_eq!(rig.quarantine(), "");
    assert!(!rig.backup().exists());
    // Looking is done with self-update off; the real update is not.
    let calls = rig.calls();
    assert!(calls.contains("--version [no-self-update=true]"), "{calls}");
    assert!(calls.contains("--help [no-self-update=true]"), "{calls}");
    // The update itself only inherits what the parent already had.
    let inherited = std::env::var("DISABLE_AUTOUPDATER").is_ok_and(|v| v == "1");
    assert!(
        calls.contains(&format!("update [no-self-update={inherited}]")),
        "{calls}"
    );
}

#[test]
fn already_current_never_starts_the_updater() {
    for latest in ["1.1.0", "1.0.0"] {
        let mut rig = Rig::new("version=1.1.0\nnext=9.9.9\n");
        rig.host.latest = Some(latest); // an older stable pointer must not downgrade
        assert_eq!(text(&rig.go()), "current: 1.1.0");
        assert!(!rig.updated());
    }
}

#[test]
fn no_official_target_means_no_update() {
    for latest in [None, Some("garbage"), Some("1.1.0-rc.1")] {
        let mut rig = Rig::new("version=1.0.0\nnext=1.1.0\n");
        rig.host.latest = latest;
        assert!(matches!(rig.go(), Outcome::Blocked(_)), "{latest:?}");
        assert!(!rig.updated());
    }
}

#[test]
fn waits_while_the_copy_runs_or_the_user_is_active() {
    let mut rig = Rig::new("version=1.0.0\nnext=1.1.0\n");
    rig.host.processes = Ok(vec![rig.install.exe.clone()]);
    assert!(matches!(rig.go(), Outcome::Waiting(_)));

    rig.host.processes = Err("denied".into());
    assert!(matches!(rig.go(), Outcome::Waiting(_)));

    rig.host.processes = Ok(vec![]);
    rig.host.idle = 30;
    assert!(matches!(rig.go(), Outcome::Waiting(_)));

    assert_eq!(rig.calls(), "", "nothing may be executed while busy");
    assert!(rig.state.0.is_empty(), "a skipped run is retried next hour");
}

#[test]
fn never_executes_a_binary_from_the_wrong_signer() {
    let mut rig = Rig::new("version=1.0.0\n");
    rig.host.signer = "Somebody Else";
    assert!(matches!(rig.go(), Outcome::Blocked(_)));
    assert_eq!(rig.calls(), "");
}

#[test]
fn checks_once_a_day() {
    let mut rig = Rig::new("version=1.0.0\n");
    rig.host.latest = Some("1.0.0");
    rig.go();
    rig.host.now += 23 * 3600;
    assert_eq!(rig.go(), Outcome::NotDue);
    assert!(matches!(rig.go_with(false, true), Outcome::Current(_)));
    rig.host.now += 25 * 3600;
    assert!(matches!(rig.go(), Outcome::Current(_)));
}

#[test]
fn dry_run_changes_nothing() {
    let mut rig = Rig::new("version=1.0.0\nnext=1.1.0\n");
    assert!(matches!(rig.go_with(true, false), Outcome::WouldUpdate(..)));
    assert!(!rig.updated());
    assert!(rig.state.0.is_empty());
}

#[test]
fn repeated_updater_failures_end_in_quarantine() {
    let mut rig = Rig::new("version=1.0.0\nexit=1\n");
    for _ in 0..3 {
        assert!(matches!(rig.go_with(false, true), Outcome::Failed(_)));
    }
    assert!(rig.quarantine().contains("failed 3 times"));
    assert!(matches!(rig.go_with(false, true), Outcome::Blocked(_)));
}

#[test]
fn a_bad_result_is_rolled_back_and_quarantined() {
    for after in [
        "next=0.9.0\n",
        "next=1.1.0-beta.1\n",
        "next=garbage\n",
        "next=1.2.0\n", // not the official target
        "next=1.1.0\nnext_help=nothing\n",
        "next=garbage\nexit=1\n",
    ] {
        let mut rig = Rig::new(&format!("version=1.0.0\n{after}"));
        // The fake keeps its version beside the exe, so record the bytes as well.
        rig.break_exe_on_update();
        assert!(matches!(rig.go(), Outcome::RolledBack(..)), "{after}");
        assert!(rig.quarantine().contains("restored 1.0.0"), "{after}");
        assert!(rig.exe_is_original(), "{after}");
        assert!(!rig.backup().exists(), "{after}");
        let runs = rig.calls();
        assert!(matches!(rig.go_with(false, true), Outcome::Blocked(_)));
        assert_eq!(rig.calls(), runs, "a quarantined copy is not touched");
    }
}

#[test]
fn a_failed_restore_keeps_the_saved_copy() {
    let mut rig = Rig::new("version=1.0.0\nnext=garbage\n");
    let out = rig.go(); // exe unchanged, but it no longer reports a version
    assert!(text(&out).contains("saved copy kept"), "{out}");
    assert!(rig.backup().exists());
    assert!(matches!(rig.go_with(false, true), Outcome::Blocked(_)));
}

#[test]
fn an_interrupted_update_is_restored_on_the_next_run() {
    let mut rig = Rig::new("version=1.0.0\n");
    let original = std::fs::read(&rig.install.exe).unwrap();
    std::fs::create_dir_all(rig.backup().parent().unwrap()).unwrap();
    std::fs::write(rig.backup(), &original).unwrap();
    std::fs::write(&rig.install.exe, b"half written").unwrap();
    let entry = rig.state.0.entry("claude-native".into()).or_default();
    entry.version = "1.0.0".into();
    entry.quarantine = "an update started and was never verified".into();

    assert!(matches!(rig.go_with(true, false), Outcome::Blocked(_)));
    assert!(matches!(rig.go(), Outcome::RolledBack(..)));
    assert_eq!(std::fs::read(&rig.install.exe).unwrap(), original);
    assert!(matches!(rig.go_with(false, true), Outcome::Blocked(_)));
}

#[test]
fn a_hung_updater_is_stopped() {
    let mut rig = Rig::new("version=1.0.0\nhang=1\n");
    rig.host.timeout = Duration::from_secs(5);
    let out = rig.go();
    assert!(text(&out).contains("timed out"), "{out}");
}

#[test]
fn prerelease_and_older_than_seen_are_left_alone() {
    let mut rig = Rig::new("version=1.0.0-alpha.2\nnext=1.0.0\n");
    assert!(matches!(rig.go(), Outcome::Blocked(_)));
    assert!(!rig.updated());

    let mut rig = Rig::new("version=2.0.0\n");
    rig.go();
    std::fs::write(rig.install.exe.with_extension("state"), "version=1.0.0\n").unwrap();
    assert!(matches!(rig.go_with(false, true), Outcome::Blocked(_)));
}

#[test]
fn help_must_list_the_update_command() {
    let mut rig = Rig::new("version=1.0.0\nhelp=run updates-never\n");
    assert!(matches!(rig.go(), Outcome::Blocked(_)));
    assert!(!rig.updated());
}

#[test]
fn does_not_start_the_updater_if_state_cannot_be_saved() {
    let mut rig = Rig::new("version=1.0.0\nnext=1.1.0\n");
    let out = engine::process(
        &rig.host,
        &rig.config,
        &mut rig.state,
        &rig.install,
        &Options {
            dry_run: false,
            force_due: false,
            backups: rig.temp.0.join("backup"),
        },
        &|_| Err("disk full".into()),
    );
    assert!(matches!(out, Outcome::Blocked(_)));
    assert!(!rig.updated());
    assert!(
        !rig.backup().exists(),
        "backup must be removed if save fails"
    );
}

#[test]
fn disabled_and_report_only_copies_are_never_executed() {
    let mut rig = Rig::new("version=1.0.0\n");
    rig.config.disabled.push("claude-native".into());
    assert_eq!(rig.go(), Outcome::Disabled);
    rig.config.disabled.clear();
    rig.install.route = Route::ReportOnly("owner app");
    assert_eq!(rig.go(), Outcome::ReportOnly("owner app"));
    assert_eq!(rig.calls(), "");
}

#[test]
fn claude_follows_its_own_channel_pointer() {
    for (channel, url) in [
        (None, target::CLAUDE_LATEST),
        (Some("latest"), target::CLAUDE_LATEST),
        (Some("stable"), target::CLAUDE_STABLE),
    ] {
        let mut rig = Rig::new("version=1.0.0\n");
        rig.host.channel = channel;
        assert_eq!(
            text(&rig.go_with(true, false)),
            "would update 1.0.0 -> 1.1.0"
        );
        assert_eq!(rig.host.asked.borrow().as_slice(), [url]);
    }
    let mut rig = Rig::new("version=1.0.0\n");
    rig.host.channel = Some("nightly");
    assert!(matches!(rig.go(), Outcome::Blocked(_)));
}

#[test]
fn opencode_is_given_the_exact_target() {
    let mut rig = Rig::new("version=1.0.0\nnext=1.1.0\n");
    rig.install.product = Product::OpenCode;
    rig.install.route = Route::SelfUpdate(&["upgrade"]);
    rig.host.signer = "Anomaly Innovations, Inc https://anoma.ly/";
    assert_eq!(text(&rig.go()), "updated 1.0.0 -> 1.1.0");
    assert!(rig.calls().contains("upgrade 1.1.0 --method curl "));
}

#[test]
fn opencode_standalone_pins_home_to_install_root() {
    let temp = Temp::new();
    let exe = temp.0.join(".opencode\\bin\\opencode.exe");
    fake(&exe, "version=1.0.0\nnext=1.1.0\n");
    let host = FakeHost {
        signer: "Anomaly Innovations, Inc https://anoma.ly/",
        processes: Ok(vec![]),
        idle: 3600,
        latest: Some("1.1.0"),
        asked: Default::default(),
        channel: None,
        now: 1_000_000,
        timeout: Duration::from_secs(45),
    };
    let install = Install {
        id: "opencode-standalone".into(),
        product: Product::OpenCode,
        exe: exe.clone(),
        route: Route::SelfUpdate(&["upgrade"]),
        roots: vec![exe.clone()],
        app_version: None,
    };
    let mut state = State::default();
    let out = engine::process(
        &host,
        &Config::default(),
        &mut state,
        &install,
        &Options {
            dry_run: false,
            force_due: false,
            backups: temp.0.join("backup"),
        },
        &|_| Ok(()),
    );
    assert_eq!(text(&out), "updated 1.0.0 -> 1.1.0");
    let log = calls(&exe);
    let expected = format!("[home={}]", temp.0.display());
    assert!(log.contains(&expected), "{log}");
}

#[test]
fn a_successful_exit_that_misses_the_target_is_a_failure() {
    let mut rig = Rig::new("version=1.0.0\n");
    assert!(matches!(rig.go(), Outcome::Failed(_)));
    assert_eq!(rig.quarantine(), "");
    assert_eq!(rig.state.0["claude-native"].failures, 1);
    assert!(!rig.backup().exists());
}
