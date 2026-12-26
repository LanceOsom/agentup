# Release checklist

- [x] Owner picks a licence; add `LICENSE` and `Cargo.toml` `license = "MIT"` (keep `publish = false` until owner approves publishing).
- [ ] Settle the name, create/approve repository, and decide when to remove `publish = false`.
- [ ] Enable and verify GitHub private vulnerability reporting before making the repository public.
- [x] `cargo test`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`.
- [x] Disposable isolated update + rollback verified for `claude-native` and `opencode-standalone`.
- [ ] Live WinGet and standalone Codex installs verified (layout + signer names).
- [x] Actual per-user Task Scheduler registration, manual invocation, and subsequent hourly current-version check on one Windows machine (no live executable replacement).
- [ ] On a throwaway Windows account or VM: confirm no window appears at fresh logon, and `autostart disable`.
- [x] Confirm OpenCode standalone signer name (`Anomaly Innovations, Inc https://anoma.ly/`).
- [ ] Recheck the sources in `docs/DESIGN.md` immediately before tagging a release.
- [x] Offline GNU Windows Rust 1.100.1 tests (35 passed), with formatting and lint on the installed MSVC Rust toolchain. Two fresh GNU release builds match when PE timestamp insertion is disabled.
- [x] Hosted CI passed pinned MSVC Windows tests, lint, two clean release-build checksums with `/Brepro`, and the stated Rust minimum.
- [ ] Download the trusted main CI candidate artifact; independently verify both executable hashes, license and README against the release commit. Confirm the package contains only those two executables, SHA256SUMS.txt, LICENSE and README.md.
- [ ] Decide on code signing or an explicitly unsigned pre-release; publish SHA-256 sums only with owner approval.
- [x] Scan the source tree for personal paths and names (0 hits).
