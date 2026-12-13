## Verdict per round-2 finding (delta `ROUND2-FIX-DELTA.diff`, snapshot at 2cd0878)

| Round-2 finding | Verdict |
|---|---|
| **#552** `same_path` judged after the worktree is gone (codex 2, agy 1, pi 6) | **Closed.** `commands.rs:2106-2114` computes `state_owns_worktree` before `remove_worktree_with_retry` (`:2115`), and `:2161` consumes it instead of re-canonicalizing a deleted path. Mutation-checked: restoring the old post-removal compare makes `cleanup_removes_a_state_that_records_its_worktree_through_a_symlink` fail with exit 0 and `"the state of the removed worktree was left behind"`. |
| **#552** failed branch delete still removes the state (codex 3, agy S1, pi 1) | **Closed for the state.** `commands.rs:2152-2160` keeps it and names both. Mutation-checked: deleting that arm makes `the run state went although its branch was kept` fail. The recovery half is **not** closed — see CONFIRMED 1. |
| **#552** weak tests (codex 4, pi 7) | **Closed.** Every added assertion kills a mutation I ran (state retained, stderr `keeping phase 103's branch …`, `!worktree().exists()`), and `cleanup_rules_e2e.rs:842-845` now reads `out.stderr` rather than `text(&out)`. pi 7's weak tip premise on the *locked-worktree* test is untouched (out of delta scope). |
| **#553** sweep liveness/held untested (codex 5, agy 5, pi 2) | **Closed for liveness.** New `cleanup_keeps_the_merged_branch_of_a_registry_phase_whose_liveness_does_not_read` (`cleanup_rules_e2e.rs:907-941`) fails with `"deleted merged branch feature/phase-107"` when `cleanup_liveness(project_root, phase)?` (`commands.rs:1870`) is removed — verified. `out.status.success()` for the live case added (`:870-873`). pi 2's `kept_phases` gap is unchanged (not re-verified). |
| **#553** stale checkout list (codex SUSPECTED, agy 4, pi 5) | **Fixed in code, untested.** `run_ownership.rs:145-158` re-reads under the holder. Deleting the whole re-read (`eligible(&checkouts)` again) leaves the cleanup suite 41/41 green — see CONFIRMED 3. |
| **#553** undocumented side-effect files (codex 5, agy 2, pi 3) | **Partly closed.** `OPERATIONS.md:60` now says "Claiming that holder can create the phase's `.devflow/.holder-NN`." `.state-NN.lock`, the creation of `.devflow/` and its `.gitignore` are still undocumented — see SUSPECTED 4. |
| **#553** sweep-only failure still prints "no worktrees to clean up" (pi S2, agy 3) | **Not addressed** (declared residual; source unchanged at `commands.rs:1852-1859`). |
| **#554** pickup looks only at the last `question_answered` (codex 1, agy 3, pi 4) | **Closed.** `verb_line.rs:132-146` scans for any matching event; `phase.matches_json` accepts both phase shapes (`phase_id.rs:77-91`); malformed lines are skipped and non-object lines index to `Null`. Mutation-checked: restoring `last_event_of_kind_for_phase` makes `a_later_question_answered_does_not_hide_this_gates` fail `NoWaiter` vs `Live`. The invalid negative control is fixed (`verb_line.rs:305`, now 16 hex digits). |
| **#554** emit-after-close window (codex 1, agy 2, pi 4) | **Closed in code, no regression guard.** `ask_server.rs:1224` now precedes `:1226`; the claim file removed inside the close (`gates.rs:1379`, reached via `close_stage_locked` `:1228` → `remove_claimed_pair` `:1307`) is created earlier by `consume` → `Gates::claim` (`ask_server.rs:1736`, `gates.rs:1657-1661`), so the invariant "claim or event" holds across the whole window. **No reader depends on close-before-event**: `wait.rs:832-837` `answered()` and `wait.rs:789-799` `open_question` probe the answer/claim files, not the log, and the claim outlives the emit; `wait.rs:556-570` `released()` only needs the event. See CONFIRMED 2 for the missing test. |
| **#554** cost (pi S3) | **Not a regression.** Old code did up to two full `read_to_string` passes (`any` short-circuits only on a `gate_resolved` hit); new code does one. |
| **#555** | Not in this delta; no change to `plan_snapshot.rs`. |

Verification: `cleanup_rules_e2e` 38/38 green on the snapshot as given; ask/gate suites 32/32 and `verb_line` 10/10 green. All mutations and the behaviour probe ran in a `/tmp` copy; the snapshot was only read.

## CONFIRMED

**1. [major] The new recovery line tells the operator to run a verb that can never delete the branch; the retry then exits 0 with the branch still there and no longer named.**
`crates/devflow-cli/src/commands.rs:2155-2156`
```rust
"keeping run state {} for phase {phase}: its branch was not deleted; run \
 `devflow cleanup` again once it can be, or `devflow discard --phase {phase}`",
```
Scenario (reproduced): phase 109, `finished_merged`, ref lock held → first `cleanup` exits 1, stderr names the kept branch *and* the kept state. Release the lock, run `cleanup` again → **exit 0**, `probe: branch tip after second: Some(1cde62a…)`, stdout only `keeping run state … the run finished …; run devflow discard --phase 109` + `removed nothing; kept 1`. The branch is never mentioned again. Why: the kept state makes `sweep_recorded_merged_branches` skip the phase (`run_ownership.rs:116` `state_path(...).exists()`), and the per-phase pass takes `cleanup_state_only` (`commands.rs:2218`) because no worktree resolves any more, which returns `CleanupOutcome::Kept` (`:2264`) — no code path re-attempts `git.delete_branch`. So the delta converted #552's "leftover branch nothing names" into "leftover branch cleanup can never name on a retry", while printing an instruction that is false. `discard` does work (probe: `removed branch feature/phase-109`), and the recorded base survives, so this is a recovery-instruction defect, not data loss. The same overstatement is in `OPERATIONS.md:60`: *"so a later cleanup or discard still reads the run's base"* — `cleanup_state_only` never calls `discard_base`, so cleanup reads no base and acts on no branch.
Fix shape: drop the `devflow cleanup` half of the message (name only `discard`, which is what `kept_state_keep_reason` at `run_ownership.rs:275-278` already says), or make the state-only pass retry the derived merged branch when a kept state records no worktree; and correct the `OPERATIONS.md:60` clause to name `discard` only.

**2. [minor] Nothing pins the #554 emit-before-close order, so the fix can be reverted silently.**
`crates/devflow-cli/src/ask_server.rs:1221-1226`
```rust
    // #554: `question_answered` is recorded before the close removes the claim file, so a
    // `gate answer` checking its pickup always finds the claim or the event.
    if let Ok(answer) = result { emit_question_answered(args, &gate_id, answer); }
```
Scenario (reproduced): moving that block back to the `Ok(answer)` arm of `let answered = match result` — i.e. restoring the exact pre-delta order — leaves `ask_e2e` + `answer_provenance_e2e` + `ask_checkpoint_e2e` (32 tests) and `verb_line` (10 tests) **all green**. The only new test injects `question_answered` by hand (`verb_line.rs:275-294`), so it exercises `resolved()`, not `close_gate`. Codex's actual request ("add a test that exercises `ask_server::close_gate` … with both timing windows") is unmet.
Fix shape: an e2e assertion on the real close path that the `question_answered` line is on `events.jsonl` while the gate's `.ack.json` claim is still present (or a unit test on `close_gate` with a hook that observes the claim between the two steps).

**3. [minor] Nothing pins the sweep's re-read: the whole change is deletable with the suite green.**
`crates/devflow-cli/src/run_ownership.rs:145-158`
```rust
        // The checkouts are read again under the holder: one may have changed during the
        // liveness read's wait.
        let now = match worktree::list(project_root) {
```
Scenario (reproduced): reverting to `if !eligible(&checkouts)` (the stale vector) leaves `cleanup_rules_e2e` 41/41 green. Neither the new `worktree::list` error arm (`:149-155`, a path no test can reach) nor the post-guard checkout decision has a test.
Fix shape: pass a guard closure in a unit test of `sweep_recorded_merged_branches` that adds a checkout of the branch (or a fake `worktree::list`) before returning `Ok`, then assert the branch survives and `failed == 0`.

## SUSPECTED

**1. [minor] The #554 guarantee is only as strong as a fail-soft append.**
`crates/devflow-cli/src/ask_server.rs:1626-1634` — `emit_question_answered` calls `events::emit`, which only warns (`devflow-core/src/events.rs:70-92`), unlike `record_decision`/`record_rule_answer`, which use `try_emit` and refuse. If the append fails, the claim is still removed by the close, so `pickup_after_write`'s three probes are all false again and `gate answer` exits 1 with `no registered waiter will act on it` for an answer the server consumed — the original #554 symptom. Not reproduced (needs an unwritable/`EPERM` log). Fix shape: `try_emit` here, and on failure leave a durable marker for `pickup_after_write` (or keep the claim and let the runner's backstop apply).

**2. [minor] The kept state now claims the derived worktree path, so a later worktree created there is treated as this finished run's.**
`crates/devflow-cli/src/run_ownership.rs:182-192` joins a worktree to a phase solely by `state.worktree_path`. After the delta, `.devflow/state-NN.json` survives a failed branch delete with `worktree_path` pointing at a directory that no longer exists. If a worktree is later created at that same derived path (a script, a manual `git worktree add`), `cleanup` resolves it to this phase and — merged and clean only (`commands.rs:1979-2105`) — removes it and its branch. Pre-delta the state was gone and such a worktree was "unrecorded", kept and named. Uncommitted work is still protected, so the exposure is a clean, merged worktree. Not reproduced. Fix shape: either accept and document it, or have the kept state record that its worktree is already gone (and let `recorded_worktree_phase` ignore that path).

**3. [minor] The `!branch_removed` arm shadows the `Missing` arm, so a stateless phase would be told it has a kept run state.**
`crates/devflow-cli/src/commands.rs:2152-2165`
```rust
    let state_removed = match existing {
        _ if !branch_removed => { eprintln!("keeping run state {} …") … false }
        …
        workflow::Existing::Missing => true,
```
For `Existing::Missing` with a failed branch delete the message names `.devflow/state-NN.json`, which does not exist. Reachable only if the state file disappears between `list_states` and the re-read (`cleanup_phase_worktree` is normally entered only through a `Loaded` state, `run_ownership.rs:182`), so I could not construct it. Fix shape: `workflow::Existing::Missing if !branch_removed => true` ahead of the catch-all, so the message is printed only when a state file exists.

**4. [minor] The sweep's remaining side effects are still undocumented.**
`OPERATIONS.md:60` now documents `.holder-NN` only. `claim_foreground_holder` (`commands.rs:6736-6773`) also passes through `update_state_with_within`, which creates `.devflow/.state-NN.lock`, and `ensure_devflow_dir` creates `.devflow/` + its `.gitignore` in a repo that had none — the three effects pi 3 and agy 2 measured. Fix shape: name the state lock (and the directory creation) in the same sentence.

**5. [minor] The re-read adds a failure mode for phases that would have been skipped.**
`crates/devflow-cli/src/run_ownership.rs:147-155` counts a `worktree::list` error as `failed += 1` before knowing whether the phase is still eligible, so a transient git failure now turns a previously clean `cleanup` into exit 1 for a branch that a fresh read might have shown as checked out or unmerged; it also costs two extra git spawns per candidate under the holder. Cost/noise only; not reproduced.

Both sections are non-empty.
