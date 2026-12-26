//! Quiet per-user autostart through Task Scheduler. No resident process.

use crate::exec;
use std::path::Path;
use std::time::Duration;

pub const TASK_NAME: &str = "agentup";

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Runs shortly after logon and then hourly. The tool itself decides what is due,
/// so a run skipped because you were busy is retried within the hour.
pub fn task_xml(runner: &Path, user: &str) -> String {
    let user = escape(user);
    let runner_raw = runner.to_string_lossy();
    let runner_escaped = escape(&runner_raw);
    let runner = if runner_raw.chars().any(char::is_whitespace)
        && !(runner_raw.starts_with('"') && runner_raw.ends_with('"'))
    {
        format!("\"{runner_escaped}\"")
    } else {
        runner_escaped
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.3" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger>
      <UserId>{user}</UserId>
      <Delay>PT5M</Delay>
    </LogonTrigger>
    <TimeTrigger>
      <StartBoundary>2000-01-01T00:00:00</StartBoundary>
      <Repetition><Interval>PT1H</Interval></Repetition>
    </TimeTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>true</RunOnlyIfNetworkAvailable>
    <ExecutionTimeLimit>PT2H</ExecutionTimeLimit>
    <Priority>8</Priority>
    <Hidden>true</Hidden>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{runner}</Command>
      <Arguments>run</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

fn schtasks_run(schtasks: &Path, args: &[&str]) -> Result<(), String> {
    let out = exec::run(schtasks, args, &[], Duration::from_secs(60)).map_err(|e| e.to_string())?;
    match out.code {
        0 => Ok(()),
        code => Err(format!("schtasks exited with {code}: {}", out.text.trim())),
    }
}

pub fn enable(schtasks: &Path, runner: &Path, user: &str, work: &Path) -> Result<(), String> {
    if !runner.is_file() {
        return Err("agentupw.exe was not found next to agentup.exe".into());
    }
    // schtasks wants the XML in UTF-16 with a byte-order mark.
    let mut bytes = vec![0xFF, 0xFE];
    for unit in task_xml(runner, user).encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let file = work.join(format!("task-{}.xml", std::process::id()));
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    let result = schtasks_run(
        schtasks,
        &[
            "/Create",
            "/TN",
            TASK_NAME,
            "/XML",
            &file.to_string_lossy(),
            "/F",
        ],
    );
    let _ = std::fs::remove_file(file);
    result
}

pub fn disable(schtasks: &Path) -> Result<(), String> {
    schtasks_run(schtasks, &["/Delete", "/TN", TASK_NAME, "/F"])
}
