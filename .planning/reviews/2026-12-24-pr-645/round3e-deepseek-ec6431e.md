## Findings

### minor — Control assertion does not check the worktree line, and the single-state fixture hides a phase-blind filter
`crates/devflow-cli/tests/phase7_cli.rs:2195` — `assert_eq!(text.contains("discard"), !done, "finished={done}: {text}");`

Triggering state: the `done = false` case (`PhaseId::new(36)`), a stopped non-finished run with an unrecorded derived worktree. `cleanup_state_only` reaches `incomplete_run_keep`, which already prints ``run `devflow resume --phase 36` … or `devflow discard --phase 36` ``. So `text.contains("discard")` is true from the state keep line even if the worktree keep line lost its discard advice or was omitted entirely. The test's doc comment says it checks "the worktree's line names it", but it only checks the aggregate output; an implementation that stopped printing the unrecorded-worktree line in the non-finished case would pass both assertions. Separately, each loop iteration builds a repo with one phase, so a wrong filter that ignored `state.phase` (suppressing discard for phase 36 whenever *any* phase in the project has a finished run) would also pass. CONFIRMED.

### minor — Internal doc comment still states the old rule
`crates/devflow-cli/src/commands.rs:1910-1912` — `Every other worktree is kept and named, with `devflow discard --phase N` when it is the phase's derived worktree on its derived branch, else `git worktree remove``

After this commit, a derived worktree on its derived branch whose phase has a finished run is intentionally *not* named discard; it is named `git worktree remove`. The function's own doc comment is now false for that case. Similarly `crates/devflow-cli/src/run_ownership.rs:243` says `phase` is `derived_worktree_phase`'s answer, while the caller now filters that answer before passing it. CONFIRMED.

### minor — Finished check uses the pre-scan `states` snapshot with no holder
`crates/devflow-cli/src/commands.rs:1972-1978` — `crate::run_ownership::derived_worktree_phase(project_root, wt).filter(|phase| { !states.iter().any(|state| state.phase == *phase && state.finished) })`

`states` is loaded once at `cleanup()` entry (`workflow::list_states`, line 1940), before the worktree loop and without claiming the derived phase's foreground holder. If a run for that phase finishes after the snapshot (for example a live run whose state was `finished: false` at the snapshot, while a hand-made unrecorded worktree sits at the derived path), the line is still printed with `devflow discard --phase N`, and running it then appends `run_discarded` with the finished run's `started_at`, dropping its results from the recalibration trigger. The window is small (prune + worktree list), so this is a concurrency edge, not the common path. SUSPECTED.

Code read: `cleanup()` and its helpers in `crates/devflow-cli/src/commands.rs` (1924-2770), `crates/devflow-cli/src/run_ownership.rs` (1-330), `crates/devflow-cli/src/worktree.rs` list/parse, `workflow::list_states`/`state_file_phases`, the `cleanup_finished_state`/`cleanup_state_only`/`cleanup_phase_worktree` paths, and the new test plus fixtures in `crates/devflow-cli/tests/phase7_cli.rs` (1940-2200, 2713). No bug found in the core condition for loaded, non-concurrent states: a loaded finished state suppresses discard, and `cleanup_finished_state`/`cleanup_phase_worktree` already avoid discard for finished runs.
