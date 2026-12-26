# Design notes

## Choices

| Choice | Why |
|---|---|
| Hourly scheduled task, no daemon | Nothing resident to crash or leak. A busy machine is simply retried. |
| Separate windowless binary | A console program started by Task Scheduler flashes a window. |
| Vendor update commands only | No download, mirror or install logic to keep correct or secure. |
| Target read before updating | The result has one right answer, and current copies are never touched. |
| Rollback by saved file | Works offline and writes no settings. Only for single-file programs. |
| Refuse rather than guess | A route with no dependable way back is report only. |
| Signature before execution | A planted `claude.exe` is rejected without being run. |
| State written before the updater starts | A crash mid-update cannot be mistaken for success. |
| Known install locations, then PATH as report-only | The route is tied to the exact file, not to a name lookup. |
| No crates | Small audit surface; a few Win32 calls are declared by hand. |

## Modules

`discover` finds copies, `target` reads the official version, `rollback` saves and restores, `engine` gates and verifies, `exec` runs children without a shell or
window, `win` holds the unsafe calls, `config` holds settings and state, `autostart` writes the
task, `cli` ties them together. `engine::Host` is the seam tests use instead of the real machine.

## Sources for update routes

Read on 2026-12-26. Recheck before each release.

| Tool | Latest stable pointer | Update and rollback source |
|---|---|---|
| Claude Code | `downloads.claude.ai/claude-code-releases/latest` or `/stable` | https://code.claude.com/docs/en/setup |
| Codex | `releases.openai.com/codex/channels/latest` (`tag_name`) | https://releases.openai.com/codex/install.ps1 |
| OpenCode | `opencode.ai/update/api/latest/cli/npm` (`version`) | `opencode upgrade --help`: takes a target version; on Windows `--method curl` runs `opencode.ai/v2/install` via Git Bash into `$HOME/.opencode/bin` (pinned via `HOME` by agentup) |
| Antigravity CLI | the `manifests/windows_amd64.json` its installer reads | https://antigravity.google/cli/install.ps1 has no version option |
| WinGet | not used | https://learn.microsoft.com/windows/package-manager/winget/upgrade says nothing of downgrades |

Task Scheduler autostart binds `<UserId>` to the current user's Windows SID rather than
`USERDOMAIN\USERNAME` so principal matching does not depend on domain/display formatting.

Two public projects were read for ideas; no code was copied from either:
CodedK/claude-updater (MIT) for comparing `--version` before and after, and aicodeking/pandacode
(MIT with an attribution condition for forks).
