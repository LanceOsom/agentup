# Changelog

## 0.1.0 (unreleased)

- Discovery of separate Claude Code, Codex, OpenCode and Antigravity installs.
- Idle-only, signature-checked updates to the official latest stable version, with rollback
  and quarantine. Routes with no safe way back are report only.
- Quiet per-user autostart, off by default.
- MIT license (`LICENSE`, `Cargo.toml` metadata), SID-based autostart principal, quoted command
  paths with spaces, unique temporary task XML, locked autostart enable/disable, case-insensitive
  path redaction, RDN-safe Authenticode CN parsing, pre-update backup cleanup on state-save
  failure, and `HOME` pinning for `opencode-standalone`.
