# agentup

A small Windows updater for coding-agent CLIs: Claude Code, Codex, Antigravity and OpenCode.
It updates a copy only when you are away and that copy is not running, using the vendor's own
update command. It first reads the exact latest stable version from the vendor, checks the
result against it, and puts the previous program back if anything is wrong. Where it cannot
do that, it does not update.

Status: pre-release (0.1.0). An installed scheduled task has run successfully on one
Windows machine, including an idle/current-version check. No live executable replacement
by AgentUp has been verified; see [Limits](#limits).

- No dependencies beyond the Rust standard library and Windows.
- AgentUp itself reads only vendor version pointers over HTTPS with Windows' `curl.exe`.
  Vendor update commands download their own replacements. No telemetry or AI model calls.
- No resident process. Autostart is off until you turn it on.

![AgentUp scan lists each copy, check waits while you use the computer, and autostart is turned on by choice](assets/agentup-demo.gif)

*Illustration. Output follows the format in the source; versions and paths are examples.*

## Quick start (Windows x64, portable)

1. Download the unsigned Windows x64 ZIP from [GitHub Releases](https://github.com/LanceOsom/agentup/releases).
   Compare the ZIP's SHA-256 against the checksum published with that release before extracting.
2. Extract both `.exe` files and `SHA256SUMS.txt` into a stable, user-owned folder such as
   `%LOCALAPPDATA%\Programs\AgentUp`. No installer, administrator access or PATH changes are needed.
   Keep both executables together; do not move the folder while autostart is enabled.
3. Open PowerShell in the extracted folder and compare the executable digests with the published
   checksums. A matching hash checks integrity, not publisher identity: the binaries are unsigned.
   Stop on any mismatch or Windows security warning; don't bypass the warning. You can build from
   the reviewed source instead.

```powershell
Set-Location "$env:LOCALAPPDATA\Programs\AgentUp"  # use your actual folder if different
Get-FileHash -Algorithm SHA256 -LiteralPath .\agentup.exe, .\agentupw.exe
Get-Content -LiteralPath .\SHA256SUMS.txt
.\agentup.exe scan
.\agentup.exe check
```

`scan` inventories copies; `check` previews updates without applying them. Once you have reviewed
that output, autostart is optional:

```powershell
.\agentup.exe autostart print
.\agentup.exe autostart enable
```

Disable autostart with `.\agentup.exe autostart disable` before moving or removing the program.

## Build

Rust 1.80 or newer on Windows.

```powershell
cargo build --release --locked --offline
```

This produces `agentup.exe` (console) and `agentupw.exe` (the same commands with no window,
used by autostart). Keep the two side by side in a folder only you can write to.
The current pre-release executables are unsigned; verify checksums and build from the
reviewed source. Do not bypass Windows security warnings. CI uses a pinned Rust toolchain,
checks the declared minimum Rust version, and compares two independent release builds
on the same Windows runner. For the pinned MSVC CI build, the linker gets `/Brepro`;
with a GNU toolchain the equivalent release option is `-Wl,--no-insert-timestamp`
(pass either through `RUSTFLAGS=-C link-arg=...`). On one Windows GNU toolchain, two
fresh release builds have matched byte-for-byte with that flag. Reproducibility across
different Windows/SDK/compiler versions is not claimed. Hosted Windows CI has passed
MSVC Rust 1.100.1 and the stated Rust 1.80.0 minimum, including two matching MSVC release
builds with `/Brepro`. CI retains candidates built on the trusted main branch for manual
verification; it does not automatically publish them.

## Use

```powershell
.\agentup.exe scan
```

```powershell
.\agentup.exe check
```

```powershell
.\agentup.exe run
```

| Command | What it does |
|---|---|
| `scan` | Lists every copy found, its version and its update route. Read only. |
| `check` | Says what `run` would do right now. Read only. |
| `run [--force-due]` | Updates eligible copies. `--force-due` skips only the daily wait. |
| `status` | Shows remembered state, including quarantines. |
| `clear <id>` | Lifts a quarantine after you have looked at that copy. |
| `autostart enable\|disable\|print` | Manages the hourly, per-user, non-admin scheduled task. |

## What is covered

One product can be installed several times. Each copy has its own id and route.

| Id | Found at | Action |
|---|---|---|
| `claude-native` | `~\.local\bin` | `claude update`, with rollback |
| `opencode-standalone` | `~\.opencode\bin` | `opencode upgrade <version> --method curl`, with rollback |
| `antigravity-cli` | `%LOCALAPPDATA%\agy\bin` | report only: no official way back; agy's own updater would undo a restore |
| `codex-standalone` | `%LOCALAPPDATA%\Programs\OpenAI\Codex\bin` | report only: multi-file install, no verified way back |
| `claude-winget`, `codex-winget`, `opencode-winget` | WinGet package | report only: no documented rollback for portable packages |
| `claude-desktop-managed`, `claude-desktop-app` | Claude desktop | report only |
| `codex-desktop-bundled` | Codex app package | report only |
| `opencode-desktop-bundled` | OpenCode desktop | report only |
| `antigravity-desktop` | Antigravity app | report only |
| `<name>-path-N` | anything else on `PATH`, including npm shims | report only |

`scan` shows the official latest version next to each copy where the vendor publishes one. For
bundled copies that is the command-line release, not necessarily what the owning app will ship.

Copies owned by a desktop app are left to that app, so two updaters never fight over one file.

## Rules a copy must pass

1. Not disabled, not quarantined, not already checked in the last 24 hours.
2. You have been idle for 10 minutes and no process from that copy is running.
   A process whose path cannot be read, with the same file name, counts as running.
3. The file has a valid Authenticode signature from the expected vendor. Unsigned files are
   never executed.
4. `--version` parses and is not a pre-release, and not older than last time.
5. `--help` lists the update command that is about to be used.
6. The vendor's official pointer gives a stable version newer than the installed one. No answer
   means no update. An installed version at or above the pointer is left alone.
7. The program file is copied aside and the copy compared byte for byte. Idle and not-running
   are checked again, the state is written, then the updater runs.
8. Afterwards the signature, `--version` and `--help` checks are repeated, and the version must
   equal the target.

If step 8 fails and the program changed, the saved file is put back, checked, and the copy is
quarantined. If the program did not change, it is retried the next day and quarantined after
three failures. A run cut short mid-update is restored on the next idle run. If a restore itself
fails, the saved copy is kept in `%LOCALAPPDATA%\agentup\backup`.

Rollback restores the program file only, not any data or settings the new version changed.

**Claude Code.** agentup reads `autoUpdatesChannel` from `~\.claude\settings.json` (`latest` when
unset), uses that channel's pointer, and never edits the setting. Claude Code's own background
updater is separate: it can re-apply a version that agentup rolled back. `claude update` leaves
side-artifacts (`claude.exe.old.*` and `~\.local\share\claude\versions\<ver>`) that single-file
rollback does not remove.

**OpenCode.** On Windows, `opencode upgrade <version> --method curl` requires Git Bash (located
via `git --exec-path` or `OPENCODE_GIT_BASH_PATH`). agentup sets `HOME` to the install's user root
so OpenCode's installer writes to the same `$HOME\.opencode\bin` copy being verified. The
installer also writes a sibling `opencode2.cmd` shim.

## Configuration

Optional file `%LOCALAPPDATA%\agentup\config.txt`. An unknown key or bad value stops the run.

```ini
idle_minutes = 10
interval_hours = 24
disable = antigravity-cli, codex-winget
```

State and a size-capped log are kept in the same folder. Your user folder is written as
`%USERPROFILE%` in the log and on screen.

## Limits

- Disposable isolated update and rollback checks have been run for `claude-native` and
  `opencode-standalone`, confirming OpenCode's signer (`Anomaly Innovations, Inc https://anoma.ly/`).
  Per-user Task Scheduler registration and an actual scheduled run have been verified
  on one Windows machine; a subsequent idle check found the installed Claude CLI current.
  No live executable replacement or actual fresh-logon run has been verified.
- An updater that hands off to a background process may be verified before it finishes.
- WinGet and standalone Codex layouts have not been confirmed against live installs, nor have
  their signer names (the Codex desktop package is signed by `OpenAI OpCo, LLC`).
- The version pointers are read over HTTPS and are not separately signed.
- Idle detection covers the signed-in session that runs the task.

## Uninstall

```powershell
.\agentup.exe autostart disable
```

Then delete the two programs and `%LOCALAPPDATA%\agentup`.

## Licence

MIT — see [LICENSE](LICENSE).

This project is not affiliated with Anthropic, OpenAI, Google or Anomaly. Product names belong to
their owners.
