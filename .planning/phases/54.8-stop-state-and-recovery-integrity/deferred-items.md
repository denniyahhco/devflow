# Phase 54.8 deferred items

Out-of-scope discoveries logged by executors; not fixed in the plan that found them.

## From 54.8-33 (2026-12-11)

- `cargo check -p devflow-core --tests --target aarch64-apple-darwin` exits 0 but warns on code that is only used on
  Linux. The warnings do not fail the check; clippy's `-D warnings` gate runs on Linux only. They were there before
  54.8-33 and are in files the plan does not own:
  - `crates/devflow-core/src/stop.rs:447`: variants `Exited` and `Signalled` of `AgentEnd` are never constructed (lib).
  - `crates/devflow-core/src/liveness.rs:582`: unused import `spawn_test_in_child` (lib test).
  - `crates/devflow-core/src/monitor.rs:5026`: method `pid_file_exists` is never used (lib test).
  Fix shape: put the same `#[cfg(target_os = "linux")]` gate on each item as on its Linux-only users.
