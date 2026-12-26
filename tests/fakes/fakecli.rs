//! Stand-in for a vendor CLI and schtasks. Behaviour comes from `<exe>.state`
//! (`key=value` lines) and every call is appended to `<exe>.calls`.

use std::io::Write;

fn main() {
    let exe = std::env::current_exe().unwrap();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quiet = std::env::var("DISABLE_AUTOUPDATER").is_ok_and(|v| v == "1");
    let home = std::env::var("HOME").ok();
    let mut calls = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(exe.with_extension("calls"))
        .unwrap();
    match home {
        Some(h) => writeln!(calls, "{} [no-self-update={quiet}] [home={h}]", args.join(" ")).unwrap(),
        None => writeln!(calls, "{} [no-self-update={quiet}]", args.join(" ")).unwrap(),
    }

    let own = exe.with_extension("state");
    let read = |p: &std::path::Path| std::fs::read_to_string(p).unwrap_or_default();
    let get = |text: &str, key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(&format!("{key}=")))
            .map(str::to_string)
    };
    let good = exe.with_extension("good");
    let restored = good.exists()
        && !std::fs::read(&exe).is_ok_and(|b| b.ends_with(b"changed"));
    if restored {
        let original = read(&good)
            .replace("replace_exe=1\n", "")
            .lines()
            .filter(|l| !l.starts_with("next") && !l.starts_with("exit="))
            .map(|l| format!("{l}\n"))
            .collect::<String>();
        std::fs::write(&own, original).unwrap();
        std::fs::remove_file(&good).unwrap();
    }
    let mine = read(&own);
    let text = mine.clone();
    let version = get(&text, "version").unwrap_or_default();

    match args.first().map(String::as_str) {
        Some("--version") => println!("fake-cli {version}"),
        Some("--help") => println!(
            "commands: {}",
            get(&text, "help").unwrap_or_else(|| "update upgrade".into())
        ),
        Some("update" | "upgrade") => {
            if get(&mine, "hang").is_some() {
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
            if let Some(next) = get(&mine, "next") {
                let kept: String = text
                    .lines()
                    .filter(|l| !l.starts_with("version=") && !l.starts_with("help="))
                    .map(|l| format!("{l}\n"))
                    .collect();
                let help = get(&mine, "next_help").map_or(String::new(), |h| format!("help={h}\n"));
                std::fs::write(&own, format!("{kept}version={next}\n{help}")).unwrap();
            }
            // Stand-in for a damaged download: the program file changes and the
            // version beside it goes back once the original program is restored.
            if get(&mine, "replace_exe").is_some() {
                let mut bytes = std::fs::read(&exe).unwrap();
                bytes.extend_from_slice(b"changed");
                std::fs::rename(&exe, exe.with_extension("running")).unwrap();
                std::fs::write(&exe, bytes).unwrap();
                std::fs::write(exe.with_extension("good"), &mine).unwrap();
            }
            std::process::exit(get(&mine, "exit").and_then(|c| c.parse().ok()).unwrap_or(0));
        }
        Some("/Create") => {
            let xml = args.iter().position(|a| a == "/XML").unwrap() + 1;
            std::fs::copy(&args[xml], exe.with_extension("xml")).unwrap();
        }
        Some("/Delete") => {
            std::process::exit(get(&mine, "exit").and_then(|c| c.parse().ok()).unwrap_or(0))
        }
        _ => std::process::exit(64),
    }
}
