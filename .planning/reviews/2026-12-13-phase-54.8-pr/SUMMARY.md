# Phase 54.8 PR external review: SUMMARY

Reviewed: `feature/phase-54.8-pr` @ a0ab4c142bdffcfd525bccac3a2897860ff98032 (diff origin/develop...head, 75 files, +15951/-1274), challenge lens, 2026-12-13.
Lanes: codex gpt-6.2-sol high (review-codex.md, 76 cites), agy gemini-4-neon-high (review-agy.md), pi deepseek-flash (review-pi.md, 39 cites). None dropped.

## Confirmed (checked against the source by the host)

1. ~~devflow-core semver break~~ (codex 7, agy 1): **not a defect.** `cargo semver-checks` vs origin/develop does report 2 major breaks (`PlanState.committed`, `PhasePlans::with_uncommitted`, removed in 7ffce57), but the operator approved that removal as D-40.3: `plan_snapshot.rs` was added 2026-12-08 (9b49096), after the last published crate (4.0.0-alpha.3, 2026-11-29), so nothing published carries them. Issue #551 closed as filed in error.
2. **cleanup exits 0 after a failed removal** (all three lanes). `cleanup_phase_worktree` prints "(branch … kept: …)" and `clear_run_state` prints "warning: could not remove the run state", but both still return `CleanupOutcome::Removed` (commands.rs ~2074-2088, ~2244-2254). `sweep_recorded_merged_branches` warns and returns Ok (run_ownership.rs ~122). OPERATIONS.md:60 promises "cleanup exits non-zero at the end".
3. **The post-pass branch sweep takes no holder and runs no liveness check** (codex 1, agy 3). It skips a phase only when it has a state file, a checkout on the branch, or unmerged commits (run_ownership.rs ~102-126). A registry-only phase with a held runner lock and no worktree can have its merged branch deleted after the per-phase pass reported "keeping". Reachability is not reproduced.
4. **Two path comparisons disagree** (pi C6, agy 4). `remove_run_state_with_worktree` compares raw paths (`recorded != removed`, commands.rs ~2232); matching elsewhere uses `same_path` (canonical).
5. **A SUMMARY is read before it is paired** (codex 8). `blocked_plans` calls `read_summary(...)?` before pairing (plan_snapshot.rs ~365), so a missing SUMMARY that matches no plan fails the read, contrary to its doc comment.

## Plausible (source consistent, not reproduced)

- **`gate answer` exits 1 with "no registered waiter" after the ask server consumed the answer** (codex 4, agy 2). `pickup_after_write` treats a gate as taken only on a live waiter, a claim file, or `gate_resolved`; the ask server finishes, closes and emits `question_answered`. The test (commands.rs ~14353) keeps the waiter registered through its assertions.
- **An external SIGTERM at an approval gate records `advance_stopped` with no cause fields**, and the later runner stop returns AlreadyRecorded (codex 5).
- **A resume handoff refused on the second check has already committed the stage advance** (codex 6). Only a race between the two handoff checks reaches this.
- **#269's honour-a-recorded-stop runs late** (agy 5). **`Gates::answer` fails open on gates-dir read errors** (agy 6). Not checked.
- **A `devflow stop` on a state with no launch_id reads as unexpected** (pi C3). This is documented in `record_stop_intent`, and only pre-field states hit it (no-migration rule).
- **Discard clears state after a failed worktree removal**, so a retry can use a different base (codex 3).

## Minor / residual

Doc drift (agy 7; pi C5: `stop` doc says it writes nothing; orphan stop-intent temps not swept), weak tests (codex 9, agy 8), process-global UNIT_RESULT OnceLock (pi S3, agy S1), OOM cause path not reachable live (pi C4), read_summary TOCTOU (agy S2), sweep vs per-phase base mismatch (pi C7), speculative ref race in delete (codex 10).


## Round 2 (fix delta a0ab4c1..b84ec6c, 2026-12-13)

Lanes: codex (review2-codex.md), agy (review2-agy.md), pi (review2-pi.md). None dropped. All three found the same gaps in the round-1 fixes, which were fixed test first on feature/phase-54.8:

- The worktree-ownership `same_path` check ran after the worktree was removed, so it fell back to a raw compare. It is now judged before removal; test `cleanup_removes_a_state_that_records_its_worktree_through_a_symlink` (failed before the fix).
- A failed branch delete still removed the run state. The state is now kept and named with the recovery verbs; `cleanup_exits_non_zero_when_a_merged_runs_branch_cannot_be_deleted` now asserts this (failed before the fix).
- #554: the pickup looked only at the last `question_answered`, and there was a window between the claim removal and the event. Any event naming the gate now counts (`a_later_question_answered_does_not_hide_this_gates` failed before the fix), and the ask server records `question_answered` before the close. That reordering is covered by the ask/gate e2e suites passing; no test pins the order.
- The sweep re-check used a stale checkout list; it now re-reads the list under the holder.
- Weak tests: assertions added (stderr keep lines, exit 0 for a live keep, worktree gone). New `cleanup_keeps_the_merged_branch_of_a_registry_phase_whose_liveness_does_not_read`: negative control verified (it fails with the guard's `cleanup_liveness` removed).

Residual, not fixed: after a sweep-only failure, stdout says "no worktrees to clean up" while the exit code is 1 and stderr names the failure (pi S2). A run-state unlink failure after worktree removal has no live test, because the root test containers cannot inject one.

Not a defect: `kept_phases` and the guard both keep a live phase, so test 105 passes with either one removed (pi 2); the behaviour is still pinned.


## Round 3 (delta b84ec6c..2cd0878, 2026-12-13)

Lanes: codex, agy, pi (review3-*.md). None dropped. They confirmed that the round-2 symlink fix and the any-event pickup scan close their findings. They found:

- **Regression (all three lanes agree):** recording `question_answered` before the gate closes let `wait`'s follow report the question that was just answered as still open (OPERATIONS.md:55), and might leave two terminal events if the server exited mid-close. **Reverted**; ask_server.rs is back to its pre-fix content. The #554 window is closed on the reader side instead: `gate answer` re-checks its pickup for up to 1 s (`a_question_answered_just_after_the_post_write_check_starts_reads_as_taken` failed before the fix).
- The recovery line advertised a `cleanup` retry that cannot finish (cleanup keeps a finished state with no worktree). It now names `devflow discard --phase N`; test 103 releases the ref lock and checks that discard removes the kept branch and state.
- The `!branch_removed` arm shadowed `Missing` and foreign-state arms. Reordered.
- The pickup scan failed on a non-UTF-8 log line. It now scans by bytes (`a_non_utf8_log_line_does_not_hide_this_gates_question_answered` failed before the fix).
- The docs did not name `.devflow/.state-NN.lock` and `.devflow/` creation by the sweep's holder claim. Now named.

Residual, not fixed (minor): the sweep's initial eligibility filter uses the checkout list read before the loop, so a branch switched out of its checkout during an earlier phase's wait is skipped (kept), not deleted. No test pins the sweep's re-read under the holder. A kept finished state still records the derived worktree path.


## Round 4 (delta 2cd0878..13d0462, 2026-12-13) — final

Lanes: codex, agy, pi (review4-*.md). None dropped. All three confirm that the round-3 findings are closed in code, that ask_server.rs is byte-identical to its pre-fix content, and that no lane finds a major defect or regression. Open, filed as a follow-up issue rather than iterated:

- #554 is narrowed, not closed: the server's close removes the claim and does several directory fsyncs before `question_answered` is appended, so a close slower than the 1 s re-check (or a failed append) still reads as no waiter (pi 1, codex suspected, agy S3). The structural fix is a per-gate pickup receipt that survives the close.
- The re-check costs: `gate abort` and a NoWaiter answer can take up to 1 s longer, the full log is re-read up to ~21 times, and a waiter-probe warning can repeat (codex 1-2, pi 3, agy 3).
- Test quality: the late-event test is a sleep-based race; test 103's recovery-text assertion also matches the old message and does not use a custom base; .devflow/.gitignore is not in the sweep's documented side effects.

The review is recorded on 13d0462 (lanes codex, agy, pi).
