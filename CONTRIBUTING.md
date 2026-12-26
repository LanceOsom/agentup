# Contributing

```powershell
cargo test
```

```powershell
cargo fmt --check
```

```powershell
cargo clippy --all-targets -- -D warnings
```

- Tests must use stand-ins (`tests/fakes`) and temporary folders. No test may run a real updater
  or register a task.
- A new route needs a vendor source in `docs/DESIGN.md` and a test showing it fails closed.
- No new dependencies without a reason that the standard library cannot meet.
- Keep personal paths, names and logs out of commits.
