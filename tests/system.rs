//! Discovery, parsing, Windows calls, autostart and the built binaries.
//! Nothing here registers a task or runs a real updater.

mod common;

use agentup::config::{Config, State};
use agentup::discover::{discover, Appx, Install, Places, Product, Route};
use agentup::engine::{self, parse_signature};
use agentup::win::{self, Process};
use agentup::{autostart, exec};
use common::{calls, fake, Temp};
use std::path::{Path, PathBuf};
use std::process::Command;

fn touch(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "x").unwrap();
}

#[test]
fn bundled_and_standalone_copies_are_separate_installs() {
    let t = Temp::new();
    let places = Places {
        home: t.0.join("home"),
        local: t.0.join("local"),
        roaming: t.0.join("roaming"),
        path: vec![t.0.join("home/.local/bin"), t.0.join("npm")],
        appx: vec![Appx {
            name: "OpenAI.Codex".into(),
            version: "1.0".into(),
            location: t.0.join("pkg"),
        }],
    };
    for file in [
        "home/.local/bin/claude.exe",
        "roaming/Claude/claude-code/2.1.9/claude.exe",
        "roaming/Claude/claude-code/2.1.10/abc123/claude.exe",
        "local/Programs/OpenAI/Codex/bin/codex.exe",
        "home/.opencode/bin/opencode.exe",
        "local/Programs/ai.opencode.desktop/opencode-cli.exe",
        "local/agy/bin/agy.exe",
        "local/Programs/antigravity/Antigravity.exe",
        "local/Microsoft/WinGet/Packages/Anthropic.ClaudeCode_x/claude.exe",
        "local/Microsoft/WinGet/Packages/OpenAI.Codex_x/codex-x86_64-pc-windows-msvc.exe",
        "local/Microsoft/WinGet/Packages/Anomaly.OpenCode.Desktop_x/opencode.exe",
        "npm/codex.cmd",
    ] {
        touch(&t.0.join(file.replace('/', "\\")));
    }
    let found = discover(&places);
    let ids: Vec<&str> = found.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "claude-native",
            "claude-desktop-managed",
            "codex-standalone",
            "opencode-standalone",
            "opencode-desktop-bundled",
            "antigravity-cli",
            "antigravity-desktop",
            "claude-winget",
            "codex-winget",
            "codex-desktop-bundled",
            "codex-path-1",
        ]
    );
    let get = |id: &str| found.iter().find(|i| i.id == id).unwrap();
    assert!(get("claude-desktop-managed")
        .exe
        .ends_with("2.1.10\\abc123\\claude.exe"));
    for id in [
        "claude-desktop-managed",
        "opencode-desktop-bundled",
        "antigravity-desktop",
        "codex-desktop-bundled",
        "codex-path-1",
    ] {
        assert!(matches!(get(id).route, Route::ReportOnly(_)), "{id}");
    }
    for id in [
        "codex-standalone",
        "antigravity-cli",
        "claude-winget",
        "codex-winget",
    ] {
        assert!(matches!(get(id).route, Route::ReportOnly(_)), "{id}");
    }
    for id in ["claude-native", "opencode-standalone"] {
        assert!(matches!(get(id).route, Route::SelfUpdate(_)), "{id}");
    }
}

#[test]
fn busy_matches_this_copy_only() {
    let install = Install {
        id: "claude-native".into(),
        product: Product::Claude,
        exe: "C:\\u\\.local\\bin\\claude.exe".into(),
        route: Route::SelfUpdate(&["update"]),
        roots: vec![
            "C:\\u\\.local\\bin\\claude.exe".into(),
            "C:\\u\\.local\\share\\claude".into(),
        ],
        app_version: None,
    };
    let with = |path: Option<&str>| {
        engine::busy(
            &install,
            &[Process {
                name: "Claude.exe".into(),
                path: path.map(PathBuf::from),
            }],
        )
    };
    assert!(with(Some("c:\\U\\.local\\bin\\CLAUDE.exe")));
    assert!(with(Some("C:\\u\\.local\\bin\\claude.exe.old.123")));
    assert!(with(Some(
        "C:\\u\\.local\\share\\claude\\versions\\2\\claude.exe"
    )));
    assert!(with(None), "unreadable path with the same name is busy");
    assert!(!with(Some("C:\\Apps\\Claude\\claude.exe")));
}

#[test]
fn config_and_state_reject_what_they_do_not_understand() {
    let c = Config::parse("# note\nidle_minutes = 5\ndisable = a, b\n").unwrap();
    assert_eq!((c.idle_minutes, c.disabled.len()), (5, 2));
    for bad in [
        "idle_minute=5",
        "interval_hours=0",
        "claude_any_channel=true",
        "x",
    ] {
        assert!(Config::parse(bad).is_err(), "{bad}");
    }
    assert!(State::parse("only\ttwo\n").is_err());

    let t = Temp::new();
    let path = t.0.join("state.txt");
    let mut s = State::default();
    s.0.entry("a".into()).or_default().quarantine = "two\nlines\there".into();
    s.save(&path).unwrap();
    s.save(&path).unwrap(); // replacing an existing file must work
    assert_eq!(
        State::load(&path).unwrap().0["a"].quarantine,
        "two lines here"
    );
}

#[test]
fn signature_output_is_read_strictly() {
    let ok = "Valid\r\nCN=\"Anthropic, PBC\", O=\"Anthropic, PBC\"\r\n";
    assert_eq!(parse_signature(ok).unwrap(), "Anthropic, PBC");
    assert_eq!(
        parse_signature("Valid\nCN=Google LLC, O=x").unwrap(),
        "Google LLC"
    );
    assert_eq!(
        parse_signature("Valid\nSERIALNUMBER=123, CN=\"Anthropic, PBC\", O=x").unwrap(),
        "Anthropic, PBC"
    );
    assert_eq!(
        parse_signature("Valid\nO=Google LLC, CN=Google LLC, L=Mountain View").unwrap(),
        "Google LLC"
    );
    assert!(parse_signature("NotSigned\n\n").is_err());
    assert!(parse_signature("HashMismatch\nCN=Google LLC").is_err());
    assert!(parse_signature("Valid\nO=Google LLC").is_err());
    assert!(parse_signature("Valid\nXCN=Fake").is_err());
}

#[test]
fn real_windows_calls_work() {
    let me = std::env::current_exe().unwrap();
    let list = win::processes().unwrap();
    assert!(list.iter().any(|p| p.path.as_deref() == Some(me.as_path())));
    win::user_idle_secs().unwrap();
    let name = format!("Local\\agentup-test-{}", std::process::id());
    let first = win::single_instance(&name).unwrap();
    assert!(win::single_instance(&name).is_none());
    drop(first);
    assert!(win::single_instance(&name).is_some());
    let sid = win::current_user_sid().unwrap();
    assert!(sid.starts_with("S-1-"), "{sid}");
}

#[test]
fn autostart_is_registered_through_the_given_scheduler_only() {
    let t = Temp::new();
    let schtasks = t.0.join("schtasks.exe");
    let runner = t.0.join("a & b").join("agentupw.exe");
    fake(&schtasks, "");
    assert!(autostart::enable(&schtasks, &runner, "PC\\user", &t.0).is_err());
    assert_eq!(calls(&schtasks), "");

    touch(&runner);
    autostart::enable(&schtasks, &runner, "PC\\user", &t.0).unwrap();
    autostart::disable(&schtasks).unwrap();
    let log = calls(&schtasks);
    assert!(log.contains("/Create /TN agentup /XML"), "{log}");
    assert!(log.contains("/Delete /TN agentup /F"), "{log}");

    let bytes = std::fs::read(schtasks.with_extension("xml")).unwrap();
    assert_eq!(&bytes[..2], [0xFF, 0xFE]);
    let units: Vec<u16> = bytes[2..]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let xml = String::from_utf16(&units).unwrap();
    for part in [
        "<LogonTrigger>",
        "<Interval>PT1H</Interval>",
        "<Hidden>true</Hidden>",
        "<RunLevel>LeastPrivilege</RunLevel>",
        "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
        "a &amp; b",
        "<Command>\"",
        "agentupw.exe\"</Command>",
    ] {
        assert!(xml.contains(part), "{part}\n{xml}");
    }

    fake(&schtasks, "exit=1\n");
    assert!(autostart::disable(&schtasks).is_err());
}

#[test]
fn autostart_binary_has_no_console() {
    let subsystem = |path: &str| {
        let b = std::fs::read(path).unwrap();
        let pe = u32::from_le_bytes(b[0x3c..0x40].try_into().unwrap()) as usize;
        u16::from_le_bytes([b[pe + 92], b[pe + 93]])
    };
    assert_eq!(subsystem(env!("CARGO_BIN_EXE_agentupw")), 2); // GUI
    assert_eq!(subsystem(env!("CARGO_BIN_EXE_agentup")), 3); // console
}

/// Runs a built binary with every per-user location pointed at an empty folder.
fn sandboxed(exe: &str, home: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(exe)
        .args(args)
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", home.join("local"))
        .env("APPDATA", home.join("roaming"))
        .env("PATH", exec::system32(""))
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn command_line_startup() {
    let t = Temp::new();
    let exe = env!("CARGO_BIN_EXE_agentup");
    let (code, out) = sandboxed(exe, &t.0, &["--help"]);
    assert_eq!(code, 0);
    assert!(out.contains("Usage: agentup"));
    assert_eq!(
        sandboxed(exe, &t.0, &["--version"]).1.trim(),
        "agentup 0.1.0"
    );
    for bad in [&[][..], &["update-everything"], &["run", "--yolo"]] {
        assert_eq!(sandboxed(exe, &t.0, bad).0, 2, "{bad:?}");
    }
    let (code, xml) = sandboxed(exe, &t.0, &["autostart", "print"]);
    assert_eq!(code, 0);
    assert!(xml.contains("agentupw.exe"));
    assert!(xml.contains("<UserId>S-1-"), "{xml}");
    assert!(
        !t.0.join("local").exists(),
        "read-only commands write nothing"
    );
}

#[test]
fn redact_home_is_case_insensitive_on_windows() {
    let home = Path::new("C:\\Users\\Alice"); // devkit: allow (synthetic path fixture)
    assert_eq!(
        agentup::cli::redact_home("c:\\users\\alice\\.local\\bin\\claude.exe", home), // devkit: allow (synthetic path fixture)
        "%USERPROFILE%\\.local\\bin\\claude.exe"
    );
    assert_eq!(
        agentup::cli::redact_home("C:\\USERS\\ALICE\\a and C:\\Other\\Alice", home), // devkit: allow (synthetic path fixture)
        "%USERPROFILE%\\a and C:\\Other\\Alice"
    );
}

#[test]
fn windowless_run_with_nothing_to_update_is_quiet_and_clean() {
    let t = Temp::new();
    let (code, _) = sandboxed(env!("CARGO_BIN_EXE_agentupw"), &t.0, &["run"]);
    assert_eq!(code, 0);
    // Packaged apps on this machine may be listed, but only ever as report-only.
    let log = std::fs::read_to_string(t.0.join("local/agentup/log.txt")).unwrap_or_default();
    assert!(log.lines().all(|l| l.contains("report only")), "{log}");
}

#[test]
fn a_bad_config_stops_the_run() {
    let t = Temp::new();
    let data = t.0.join("local").join("agentup");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("config.txt"), "idle_minuets=1\n").unwrap();
    let (code, _) = sandboxed(env!("CARGO_BIN_EXE_agentup"), &t.0, &["run"]);
    assert_eq!(code, 1);
    let log = std::fs::read_to_string(data.join("log.txt")).unwrap();
    assert!(log.contains("config line 1"), "{log}");
}

#[test]
fn official_pointers_are_read_strictly() {
    use agentup::target::{self, parse};
    let ok = |url, body: &str| parse(url, body).unwrap().to_string();
    assert_eq!(ok(target::CLAUDE_LATEST, "2.1.358\n"), "2.1.358");
    let codex = "{\n \"assets\": [],\n \"tag_name\": \"rust-v0.180.0\"\n}";
    assert_eq!(ok(target::CODEX, codex), "0.180.0");
    let open = r#"{"channel":"latest","version":"2.6.7","minimum":false}"#;
    assert_eq!(ok(target::OPENCODE, open), "2.6.7");
    assert_eq!(ok(target::ANTIGRAVITY, "{\"version\": \"1.6.4\"}"), "1.6.4");
    for (url, body) in [
        (target::CLAUDE_STABLE, "<html>2.1.0</html>"),
        (target::CODEX, "{\"tag_name\": \"rust-v0.181.0-alpha.1\"}"),
        (target::CODEX, "{\"tag_name\": \"v9.9.9\"}"),
        (target::OPENCODE, "{}"),
    ] {
        assert!(parse(url, body).is_err(), "{body}");
    }
}

#[test]
fn rollback_restores_exact_bytes() {
    use agentup::rollback;
    let t = Temp::new();
    let exe = t.0.join("tool.exe");
    std::fs::write(&exe, vec![7u8; 3_000_000]).unwrap();
    let backup = rollback::backup_path(&t.0.join("b"), "x", &exe);
    rollback::save(&exe, &backup).unwrap();
    assert!(rollback::same(&exe, &backup));
    std::fs::write(&exe, "broken").unwrap();
    rollback::restore(&exe, &backup).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), vec![7u8; 3_000_000]);
    std::fs::remove_file(&exe).unwrap();
    rollback::restore(&exe, &backup).unwrap();
    assert!(rollback::same(&exe, &backup));
    std::fs::remove_file(&backup).unwrap();
    assert!(rollback::restore(&exe, &backup).is_err());
}
