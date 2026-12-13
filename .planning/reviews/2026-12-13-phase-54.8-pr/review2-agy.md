## CONFIRMED

### 1. [major] `remove_run_state_with_worktree` calls `same_path` after the worktree directory is deleted, reducing it back to raw path comparison (#552 / Round 1 #4)

- **Location:** [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/commands.rs#L2106-L2146), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/commands.rs#L2296-L2306), [run_ownership.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/run_ownership.rs#L161-L164)
- **Quoted text:**
  - `commands.rs:2106`: `if let Err(err) = remove_worktree_with_retry(project_root, &wt.path, false)`
  - `commands.rs:2140-2143`:
    ```rust
    let state_removed = match existing {
        workflow::Existing::Loaded(state) => {
            remove_run_state_with_worktree(project_root, state, &wt.path)
        }
    ```
  - `commands.rs:2297-2304`:
    ```rust
    if state
        .worktree_path
        .as_deref()
        // #552: the worktree was matched by canonical path, so the state is too.
        .is_some_and(|recorded| !crate::run_ownership::same_path(recorded, removed))
    {
        return true;
    }
    ```
  - `run_ownership.rs:161-164`:
    ```rust
    pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
        let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        canonical(left) == canonical(right)
    }
    ```
- **Failure scenario:** Suppose `state.worktree_path` stores a symlinked alias (e.g. `/home/<user>/repo/.worktrees/phase-01` on ostree/Silverblue where `/home -> /var/home`, or `/tmp/...` on macOS, or any symlinked project path) while `git worktree list --porcelain` returns the canonical path (`/var/home/<user>/repo/.worktrees/phase-01`).
  1. `recorded_worktree_phase` (`commands.rs:1794`) calls `same_path` while the directory exists; `canonicalize()` resolves both sides and matches `Some(phase)`.
  2. `remove_worktree_with_retry` (`commands.rs:2106`) deletes the worktree directory from disk.
  3. `remove_run_state_with_worktree` (`commands.rs:2142`) then calls `same_path(recorded, removed)`. Because the directory no longer exists, `Path::canonicalize()` returns `Err(NotFound)` on **both** paths, so `same_path` falls back to raw `PathBuf` equality (`recorded == removed`), which is `false`.
  4. `remove_run_state_with_worktree` skips `clear_run_state` and returns `true`; `cleanup_phase_worktree` returns `CleanupOutcome::Removed` and `cleanup` exits 0 while silently leaving `.devflow/state-NN.json` on disk (contradicting [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/OPERATIONS.md#L60): "A finished run's recorded worktree and its state ... are removed").
- **Fix shape:** Evaluate whether `state.worktree_path` matches `&wt.path` via `same_path` *before* `remove_worktree_with_retry` deletes the directory (and/or canonicalize the existing parent when the leaf is missing in `same_path`), and add an e2e test whose saved `state.worktree_path` goes through a symlink.

---

### 2. [major] #554 leaves a multi-fsync race window in `ask_server::close_gate` where `gate answer` still exits 1 with "no registered waiter will act"

- **Location:** [verb_line.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/verb_line.rs#L112-L126), [ask_server.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/ask_server.rs#L1219-L1238), [gates.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-core/src/gates.rs#L1228-L1261), [gates.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-core/src/gates.rs#L1379)
- **Quoted text:**
  - `verb_line.rs:118-120`:
    ```rust
    let taken = crate::commands::waiter_is_live(project_root, phase, stage, gate)
        || Gates::claim_path(project_root, phase, stage, gate).exists()
        || resolved(project_root, phase, gate);
    ```
  - `ask_server.rs:1219-1228`:
    ```rust
    registration.finish();
    if !keeps_gate_open(result)
        && let Err(error) = Gates::close_if_current(root, phase, stage, &gate_id)
    {
        eprintln!("devflow __ask: could not close phase {phase} {stage}'s gate {gate_id}: {error}");
    }
    let answered = match result {
        Ok(answer) => {
            emit_question_answered(args, &gate_id, answer);
            true
        }
    ```
  - `gates.rs:1379` (called inside `Gates::close_if_current` → `close_stage_locked` → `remove_claimed_pair`):
    ```rust
    crate::durable::remove_durably(&Self::claim_path(project_root, phase, stage, gate))?;
    ```
- **Failure scenario:** Unlike approval gates ([pipeline_gate.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/pipeline_gate.rs#L1369-L1442)), which keep the claim file on disk until after `gate_resolved` is emitted, `ask_server::close_gate` removes the waiter registration (`ask_server.rs:1219`), then runs `Gates::close_if_current` (`ask_server.rs:1221`) — which durably removes the claim file (`gates.rs:1379`), durably removes the gate file (`gates.rs:1246`), and scans stage temps and abandoned waiters (`gates.rs:1251-1259`) — and only *after* all of those fsyncs and directory scans calls `emit_question_answered` (`ask_server.rs:1227`). When `gate answer`'s `pickup_after_write` runs in that window between `remove_durably(&claim_path)` and `emit_question_answered`, all three checks (`waiter_is_live`, `claim_path.exists()`, `resolved`) return `false`, so `gate answer` still reports `no registered waiter will act on it` and exits 1 even though the ask server already consumed the answer.
- **Fix shape:** In `ask_server::close_gate`, emit `question_answered` (when `result` is `Ok(answer)`) *before* `Gates::close_if_current` deletes the claim file, so the claim file bridges `registration.finish()` → `question_answered` with zero gap. Add a test that exercises `ask_server::close_gate` rather than only emitting `question_answered` by hand in a `verb_line` unit test.

---

### 3. [minor] `verb_line::resolved` checks only the single latest `question_answered` event for the phase, so a rapid follow-up standing or auto-answer shadows pickup (#554)

- **Location:** [verb_line.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/verb_line.rs#L131-L138), [events.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-core/src/events.rs#L271-L289), [ask_server.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/ask_server.rs#L1511-L1522), [ask_server.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/ask_server.rs#L1547-L1558)
- **Quoted text:**
  - `verb_line.rs:131-138`:
    ```rust
    fn resolved(project_root: &Path, phase: PhaseId, gate: &GateId) -> bool {
        ["gate_resolved", events::QUESTION_ANSWERED]
            .iter()
            .any(|kind| {
                events::last_event_of_kind_for_phase(project_root, phase, kind)
                    .is_some_and(|event| event["gate_id"] == gate.as_str())
            })
    }
    ```
  - `ask_server.rs:1547-1558` (`record_rule_answer`, and `record_decision` at `1511-1522`): emits `events::QUESTION_ANSWERED` with no `"gate_id"` key (per [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/OPERATIONS.md#L157): `both with no gate_id`).
- **Failure scenario:** After `ask_server` emits `question_answered` for gate `G1` and drops `ask_lock` (`ask_server.rs:1238`), a queued or immediate next `devflow_ask` call answered locally by a standing rule (`record_rule_answer`) or auto-answer (`record_decision`) appends a newer `question_answered` without `"gate_id"` before `gate answer` finishes `pickup_after_write`. `last_event_of_kind_for_phase` returns only that newer event, so `event["gate_id"] == gate.as_str()` compares `Null == G1` (`false`), causing `pickup_after_write` to return `Pickup::NoWaiter` and exit 1. (Compare [wait.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/wait.rs#L550-L564), which scans for any matching event.)
- **Fix shape:** Scan `events.jsonl` for any `gate_resolved` or `question_answered` event for `phase` whose `"gate_id"` equals `gate.as_str()`, rather than inspecting only the last event of each kind.

---

### 4. [minor] `sweep_recorded_merged_branches` reuses a stale `worktree::list` snapshot in its post-guard `eligible()` re-check (#553)

- **Location:** [run_ownership.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/run_ownership.rs#L114-L154)
- **Quoted text:**
  ```rust
  114:     let checkouts = worktree::list(project_root)?;
  ...
  120:         let eligible = || {
  121:             !workflow::state_path(project_root, phase).exists()
  122:                 && git.branch_exists(&branch)
  123:                 && !checkouts
  124:                     .iter()
  125:                     .any(|wt| wt.branch.as_deref() == Some(branch.as_str()))
  126:                 && matches!(git.commits_not_in_develop(&branch), Ok(0))
  127:         };
  128:         // Judged once before the guard, so a phase with nothing to sweep takes no holder,
  129:         // and again under it, so nothing that changed in between is deleted.
  130:         if !eligible() {
  131:             continue;
  132:         }
  133:         let _hold = match guard(phase) {
  ...
  145:         if !eligible() {
  146:             continue;
  147:         }
  ```
- **Failure scenario:** `checkouts` is read once at line 114 before the loop and before `guard(phase)` runs (which can block up to 15 s in `cleanup_liveness` waiting on a stopping unit, or behind earlier phases). If another process checks out `feature/phase-NN` (e.g. `git switch feature/phase-NN` or `git worktree add`) before `_hold` is acquired, the second `eligible()` call at line 145 still checks the stale `checkouts` vector, treats the branch as unchecked-out, and invokes `git.delete_branch(&branch, true)`. Git refuses to delete a checked-out branch, turning what should be a clean skip into a `warning: could not delete merged branch ...` failure (`failed += 1`) and a non-zero exit from `cleanup`.
- **Fix shape:** Pass `&[worktree::WorktreeInfo]` into `eligible` and call `worktree::list(project_root)?` fresh after `_hold` is acquired.

---

### 5. [minor] New #552/#553 tests can pass for the wrong reason and leave key fix-round branches unexercised

- **Location:** [cleanup_rules_e2e.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/tests/cleanup_rules_e2e.rs#L781-L878)
- **Quoted text:**
  - `cleanup_rules_e2e.rs:856-878` (`cleanup_keeps_the_merged_branch_of_a_registry_phase_another_verb_holds`):
    ```rust
    /// #553: the sweep takes the phase's foreground holder before deleting, so a branch
    /// whose phase another verb holds is kept, named, and cleanup exits non-zero.
    #[test]
    fn cleanup_keeps_the_merged_branch_of_a_registry_phase_another_verb_holds() {
        ...
        assert!(case.tip_of(&case.branch()).is_some(), ...);
        assert!(!out.status.success(), ...);
        drop(holder);
    }
    ```
  - `cleanup_rules_e2e.rs:835-854` (`cleanup_keeps_the_merged_branch_of_a_registry_phase_whose_runner_is_live`): asserts stderr contains `"devflow stop --phase 105"` and `tip_of().is_some()`, without asserting `out.status.success()`.
  - `cleanup_rules_e2e.rs:781-803` (`cleanup_exits_non_zero_when_a_merged_runs_branch_cannot_be_deleted`): asserts `tip_of()`, `!out.status.success()`, and `"cleanup kept 1 item(s)"`, without asserting `!case.worktree().exists()` or stderr naming the kept branch.
- **Failure scenario:**
  1. `cleanup_keeps_the_merged_branch_of_a_registry_phase_another_verb_holds` never inspects stdout or stderr at all (despite its doc comment saying "kept, named"); any unrelated early failure in `cleanup` before the sweep passes both assertions for the wrong reason.
  2. `cleanup_keeps_the_merged_branch_of_a_registry_phase_whose_runner_is_live` omits `assert!(out.status.success())`, so a regression that makes keeping a live run exit non-zero (violating `OPERATIONS.md:60` / `#497`) still passes. Moreover, because `runner_lock_phases_not_free` (`commands.rs:1834`) catches phase 105 in the per-phase pass and inserts it into `kept_phases`, the sweep skips it at `run_ownership.rs:116` (`if kept.contains(&phase)`): **no test in the workspace exercises `sweep_recorded_merged_branches`'s own `Err(LivenessKeep::Live(_))` branch (`run_ownership.rs:135-138`) or its `cleanup_liveness` unsettled/stopping path**.
  3. `cleanup_exits_non_zero_when_a_merged_runs_branch_cannot_be_deleted` does not distinguish `PartlyRemoved` from an earlier failure in `remove_worktree_with_retry`. And neither `clear_run_state` failure (`commands.rs:2310-2326`) nor symlinked `remove_run_state_with_worktree` (`commands.rs:2296-2306`) is tested at all (allowing Confirmed #1 to ship).
- **Fix shape:** Assert the exact stderr keep line (branch + holder pid + `cleanup kept 1 item(s)`) in `phase 106`; assert `out.status.success()` in `phase 105`; add direct unit tests on `sweep_recorded_merged_branches` for `LivenessKeep::Live` (`Ok(0)`, branch kept) and `LivenessKeep::Unsettled` (`Ok(1)`, branch kept); assert `!case.worktree().exists()` and the branch-keep stderr line in `phase 103`; add tests for failed `clear_run_state` and symlinked `worktree_path`.

---

## SUSPECTED

### 1. [minor] `cleanup_phase_worktree` still deletes `state-NN.json` after branch deletion fails, which may contradict `OPERATIONS.md:60` and drops the only run record on retry (#552)

- **Location:** [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/OPERATIONS.md#L60), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/commands.rs#L2117-L2151)
- **Quoted text:**
  - `OPERATIONS.md:60`: `(when the worktree was already removed and its branch or run state then fails to go, the rest is kept and named, #552)`
  - `commands.rs:2126-2146`: On `git.delete_branch` `Err`, sets `branch_removed = false` and prints `keeping phase {phase}'s branch {branch}: it could not be deleted: {err}` to stderr, then still executes `remove_run_state_with_worktree` / `clear_run_state` and removes `.devflow/state-NN.json`.
- **Failure scenario:** Speculative as a contract contradiction because "the rest" in `OPERATIONS.md:60` can be read either as "whatever item failed to go" or "all remaining items after the failure". However, when a run has only `state-NN.json` (no machine-global registry entry, as in `Case::finished_merged` at `cleanup_rules_e2e.rs:782`), deleting `state-NN.json` while `feature/phase-NN` fails to delete destroys the only run record naming `feature/phase-NN`. After clearing the blocker (e.g., removing a stale ref lock), rerunning `devflow cleanup` will not sweep `feature/phase-NN`, and the stderr line at `commands.rs:2128-2130` does not name `devflow discard --phase {phase}`.
- **Fix shape:** Either keep the run state when `!branch_removed` (and name both on stderr so a retry or `discard` sees the record), or clarify `OPERATIONS.md:60` and include `devflow discard --phase {phase}` in the branch-failure message at `commands.rs:2128-2130`.

---

### 2. [minor] Sweeping a registry-only phase with no `.devflow/` directory permanently creates `.devflow/.holder-NN` and `.devflow/.state-NN.lock` (#553)

- **Location:** [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/commands.rs#L1867-L1872), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/commands.rs#L6733-L6757), [run_ownership.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/run_ownership.rs#L130-L144), [liveness.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-core/src/liveness.rs#L317-L343), [workflow.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-core/src/workflow.rs#L328-L353)
- **Quoted text:**
  - `commands.rs:1868`: `let hold = claim_foreground_holder(project_root, phase)`
  - `commands.rs:6737, 6750`: calls `liveness::claim_phase_holder(project_root, phase)` then `workflow::update_state_with_within(project_root, phase, ...)`
- **Failure scenario:** Speculative as a regression because `run_ownership.rs:128-132` already gates `guard(phase)` on `eligible()` so phases with nothing to sweep create no files, and taking a lock-backed foreground holder before deleting an eligible branch inherently requires `.holder-NN`. Still, for a registry-only phase in a repository where `.devflow/` does not exist (as in `cleanup_rules_e2e.rs:808`), sweeping its merged branch now creates `.devflow/`, `.devflow/.gitignore`, `.devflow/.holder-NN`, and `.devflow/.state-NN.lock` (even if deletion then fails), and `.holder-NN` is never removed.
- **Fix shape:** Confirm whether creating `.devflow/{.holder-NN,.state-NN.lock}` on a registry-only branch sweep is the intended trade-off of #553; if so, no code change is needed.

---

### 3. [minor] `cleanup` prints `"no worktrees to clean up"` on stdout before the sweep keeps a branch and exits non-zero (#552/#553)

- **Location:** [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr2/snapshot/crates/devflow-cli/src/commands.rs#L1844-L1889)
- **Quoted text:**
  - `commands.rs:1854-1855`: `if kept == 0 { println!("no worktrees to clean up"); }`
  - `commands.rs:1862-1888`: runs `sweep_recorded_merged_branches(...)` after that print, then returns `Err("cleanup kept {unsettled} item(s) ...")` when `sweep_failures > 0`.
- **Failure scenario:** Speculative as a regression because the print already ran before the sweep prior to this fix round. Now that sweep failures (or held-phase keeps in the sweep, e.g. `cleanup_rules_e2e.rs:807, 859`) make `cleanup` exit non-zero, a registry-only sweep failure prints `"no worktrees to clean up"` to stdout right before printing `"keeping merged branch ..."` and `"cleanup kept 1 item(s) ..."` to stderr.
- **Fix shape:** Print the summary line after `sweep_recorded_merged_branches` (accounting for swept/kept/failed branches).
