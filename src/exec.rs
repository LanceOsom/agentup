//! Running child programs: no shell, no window, no stdin, bounded time.

use std::fs::File;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Output {
    pub code: i32,
    pub text: String,
}

pub fn system32(relative: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(root).join("System32").join(relative)
}

pub fn run(
    program: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
) -> io::Result<Output> {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    // Output goes to a file, so a background child that keeps the handle open
    // cannot stall us the way an inherited pipe would.
    let dir = std::env::temp_dir().join(format!(
        "agentup-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir)?;
    let out_path = dir.join("out.txt");
    let out = File::create(&out_path)?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .creation_flags(CREATE_NO_WINDOW)
        // A PowerShell 7 parent leaves a module path Windows PowerShell cannot load.
        .env_remove("PSModulePath");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let result = (|| {
        let mut child = cmd.spawn()?;
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if start.elapsed() > timeout {
                let pid = child.id().to_string();
                let _ = Command::new(system32("taskkill.exe"))
                    .args(["/T", "/F", "/PID", &pid])
                    .creation_flags(CREATE_NO_WINDOW)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::new(io::ErrorKind::TimedOut, "timed out"));
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let bytes = std::fs::read(&out_path)?;
        Ok(Output {
            code: status.code().unwrap_or(-1),
            text: String::from_utf8_lossy(&bytes).into_owned(),
        })
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

pub fn powershell(script: &str, env: &[(&str, &str)]) -> io::Result<Output> {
    run(
        &system32("WindowsPowerShell\\v1.0\\powershell.exe"),
        &["-NoProfile", "-NonInteractive", "-Command", script],
        env,
        Duration::from_secs(60),
    )
}
