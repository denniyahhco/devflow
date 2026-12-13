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

## From 54.8-34 (2026-12-11)

- `scripts/cut-pr-branch.sh:442-444`: the fidelity check compares one way only (`comm -13`: paths the PR changes
  that no replayed commit touched). A path a replayed commit adds that the cut then loses never reaches
  `CHANGED_SET`, so the cut exits 0 with no warning. Seen in 54.8-34's RED run: the glob removal dropped the added
  `docs/x1.md` and the cutter printed `Fidelity: 1 path(s) differ ... all from replayed commits` and no warning, so
  #486 item 6's "fails closed" holds only when the dropped path already exists on the base. 54.8-34's
  `--literal-pathspecs` removes this cause, not the gap. Fix shape: also report `comm -23` (touched, outside the
  forbidden rule, absent from the PR's change set and differing from the source branch). Needs a GitHub issue
  (not filed: the executor may not call `gh` in this run).
- `scripts/cut-pr-branch.sh:312-313`: the unmerged-forbidden removal iterates an unquoted `$FORBIDDEN_UNMERGED`
  (word splitting and bash pathname expansion) and runs `git rm -f "$f"` with a glob pathspec, the same class as
  #486 item 6. Not changed: the staged removal above it (now literal) may already remove a conflicted forbidden
  path first, which was not established, and no test reaches this branch. Fix shape: `while IFS= read -r f` over
  NUL-delimited names and `git --literal-pathspecs rm -f`, with a conflict fixture.
- `scripts/close-phase.sh` `push_branch` and `install_devflow` still die with `... exited 1` when only their log
  failed (run_logged now prints `could not write <log>` first and sets `LOG_WRITE_FAILED`, which they do not read).
  Fix shape: name `LOG_WRITE_FAILED` in those two messages as `cut_step` does.
