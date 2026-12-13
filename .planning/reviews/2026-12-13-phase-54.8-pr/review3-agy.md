### Round-2 Finding Closure Check

- **#552 — `same_path` after worktree removal** (`round2-codex.md` C2, `round2-agy.md` C1, `round2-pi.md` C6): **Closed** at [commands.rs:2108-2114](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L2108-L2114) and [cleanup_rules_e2e.rs:947-968](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/tests/cleanup_rules_e2e.rs#L947-L968). `state_owns_worktree` is evaluated before `remove_worktree_with_retry`.
- **#552 — Failed branch delete deleting `state-NN.json`** (`round2-codex.md` C3, `round2-agy.md` S1, `round2-pi.md` C1): **Not closed cleanly** — [commands.rs:2152-2160](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L2152-L2160) keeps `state-NN.json`, but introduces **CONFIRMED #2** (a retry with `devflow cleanup` never removes the kept state or branch) and **CONFIRMED #3** (wrong match-arm order).
- **#554 — `ask_server::close_gate` pickup gap between claim removal and `question_answered`** (`round2-codex.md` C1, `round2-agy.md` C2, `round2-pi.md` C4): **Closes the `pickup_after_write` gap** at [ask_server.rs:1223-1225](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/ask_server.rs#L1223-L1225), **but introduces CONFIRMED #1** (`wait` can echo the just-answered gate back as `QuestionOpen`) and remains untested (**CONFIRMED #5**).
- **#554 — `verb_line::resolved` only reading last `question_answered`, and invalid `"another-gate"` control** (`round2-codex.md` C1, `round2-agy.md` C3, `round2-pi.md` C4): **Closed** at [verb_line.rs:132-146](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/verb_line.rs#L132-L146) and [verb_line.rs:275-311](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/verb_line.rs#L275-L311); see **SUSPECTED #1** on `read_to_string`/forward scan.
- **#553 — Sweep reusing stale `checkouts` under `_hold`** (`round2-codex.md` S1, `round2-agy.md` C4, `round2-pi.md` C5): **Closes the post-guard direction** at [run_ownership.rs:147-159](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/run_ownership.rs#L147-L159); pre-loop staleness for later phases remains (**SUSPECTED #2**) and the re-read has no test (**CONFIRMED #5**).
- **#553 — Undocumented lock files created by sweep** (`round2-codex.md` C5, `round2-agy.md` S2, `round2-pi.md` C3): **Partially closed** at [OPERATIONS.md:60](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/OPERATIONS.md#L60); omits `.devflow/.state-NN.lock` and `.devflow/` creation (**CONFIRMED #4**).
- **#552/#553 — Weak tests** (`round2-codex.md` C4/C5, `round2-agy.md` C5, `round2-pi.md` C2/C7): **Partially closed** — each new/changed test in [verb_line.rs:275-311](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/verb_line.rs#L275-L311) and [cleanup_rules_e2e.rs:781-968](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/tests/cleanup_rules_e2e.rs#L781-L968) can fail on its targeted regression, except gaps listed in **CONFIRMED #5** (and the explicitly acknowledged unfixed residuals in [REVIEW-SUMMARY.md:38-40](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/REVIEW-SUMMARY.md#L38-L40): sweep-only stdout contradiction, `clear_run_state` failure test, and `kept_phases` vs sweep-guard overlap on phase 105).

---

## CONFIRMED

### 1. [major] Emitting `question_answered` before `Gates::close_if_current` causes `gate answer`'s follow (`wait`) to report the just-answered question gate back as the next stop (#554 regression)

- **Location:** [ask_server.rs:1220-1230](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/ask_server.rs#L1220-L1230), [gates.rs:1228-1246](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-core/src/gates.rs#L1228-L1246), [gates.rs:1376-1379](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-core/src/gates.rs#L1376-L1379), [wait.rs:525-533](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/wait.rs#L525-L533), [wait.rs:550-564](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/wait.rs#L550-L564), [wait.rs:789-807](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/wait.rs#L789-L807), [wait.rs:832-837](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/wait.rs#L832-L837), [OPERATIONS.md:55](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/OPERATIONS.md#L55)
- **Quoted text:**
  - `ask_server.rs:1223-1230`:
    ```rust
    if let Ok(answer) = result {
        emit_question_answered(args, &gate_id, answer);
    }
    if !keeps_gate_open(result)
        && let Err(error) = Gates::close_if_current(root, phase, stage, &gate_id)
    {
        eprintln!("devflow __ask: could not close phase {phase} {stage}'s gate {gate_id}: {error}");
    }
    ```
  - `gates.rs:1376-1379` (inside `close_if_current` → `close_stage_locked` → `remove_claimed_pair`) and `gates.rs:1245-1246`:
    ```rust
    crate::durable::remove_durably(&path)?;
    ...
    crate::durable::remove_durably(&Self::claim_path(project_root, phase, stage, gate))?;
    ...
    let gate_file =
        crate::durable::remove_durably(&Self::gate_path(project_root, phase, stage));
    ```
  - `wait.rs:526-532`:
    ```rust
    let held = match answered {
        Some(gate) if !released(project_root, phase, cursor, gate, &|| reads.check())? => {
            Some(gate)
        }
        _ => None,
    };
    state_observation(project_root, state, held, liveness, reads)?
    ```
  - `wait.rs:792-799`:
    ```rust
    let text = std::fs::read_to_string(Gates::gate_path(project_root, phase, stage)).ok()?;
    let gate = parse_gate_file(&text)?;
    if gate.gate_kind != Some(GateKind::Question)
        || answered(project_root, phase, stage, &gate.gate_id)
        || is_held(held, &gate.gate_id)
    {
        return None;
    }
    ```
  - `OPERATIONS.md:55`: `The question it answered is named only as the answer taken, never reported back as the stop`
- **Failure scenario:** Unlike approval gates ([pipeline_gate.rs:1399, 1442](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/pipeline_gate.rs#L1399)), which clear `state.gate_pending` before emitting `gate_resolved`, question gates leave `gate_pending == false` and are detected by `wait::open_question` solely from `gate_path` on disk. Before this delta, `Gates::close_if_current` deleted `gate_path` before `emit_question_answered`, so `wait::released()` stayed `false` (keeping `held = Some(gate_id)`) until `gate_path` was gone. After this delta:
  1. `close_gate` appends `question_answered` for `G1` at `ask_server.rs:1224`.
  2. `Gates::close_if_current` (`ask_server.rs:1227`) durably removes `answer_path` (`gates.rs:1376`) and then `claim_path` (`gates.rs:1379`, with directory fsync), and only afterwards durably removes `gate_path` (`gates.rs:1246`).
  3. Between `gates.rs:1379` and `gates.rs:1246` — or permanently if `remove_durably(gate_path)` errors (logged and ignored at `ask_server.rs:1227-1229`) — `devflow gate answer`'s follow (`WaitFrom::After { answered: Some(G1), .. }`, [verb_line.rs:164](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/verb_line.rs#L164)) polls `follow_reads`:
     - `released(...)` finds `question_answered` for `G1` and returns `true`, setting `held = None`.
     - `open_question` reads `gate_path` (still on disk with `gate_id == G1`), sees `answered(...) == false` (both `answer_path` and `claim_path` are gone) and `is_held(None, G1) == false`, and returns `Some(StopKind::QuestionOpen)` naming `G1`.
  4. `gate answer` prints `phase N: answer "..." taken at the <stage> gate <G1>; waiting at its <stage> question gate <G1> — answer it with ...` and exits 0, violating `OPERATIONS.md:55` and `verb_line.rs:6-7`.
- **Fix shape:** Because `gates.rs:1225` intentionally deletes `gate_path` last for crash-safe close recovery, keep `close_stage_locked` order intact and prevent `wait` from reporting an already-answered `GateId`: in `wait::follow_reads` / `wait::open_question`, never release `held` against the same `gate_id` on `question_answered` (a `GateId` is never reused; `is_held` only blocks exact `gate_id` equality, so a next question with a fresh `gate_id` is still reported immediately — and `open_question` can also ignore a `gate_id` that already has a `question_answered` event). Add a `wait` unit test with `WaitFrom::After { answered: Some(G1) }`, `question_answered(G1)` logged, `gate_path(G1)` on disk, and no answer/claim file asserting `STILL_RUNNING_EXIT_CODE`.

---

### 2. [major] Keeping `state-NN.json` after a failed branch delete makes a later `devflow cleanup` keep both the state and the branch forever and exit 0, contradicting the new stderr line and `OPERATIONS.md:60` (#552)

- **Location:** [commands.rs:2149-2160](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L2149-L2160), [commands.rs:1780-1822](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L1780-L1822), [commands.rs:1967-1970](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L1967-L1970), [commands.rs:2218-2265](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L2218-L2265), [run_ownership.rs:116](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/run_ownership.rs#L116), [OPERATIONS.md:60](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/OPERATIONS.md#L60)
- **Quoted text:**
  - `commands.rs:2153-2160`:
    ```rust
    _ if !branch_removed => {
        eprintln!(
            "keeping run state {} for phase {phase}: its branch was not deleted; run \
             `devflow cleanup` again once it can be, or `devflow discard --phase {phase}`",
            workflow::state_path(project_root, phase).display()
        );
        false
    }
    ```
  - `OPERATIONS.md:60`: `(when the worktree was already removed and its branch then fails to go, the branch and the run state are both kept and named, so a later cleanup or discard still reads the run's base; a run state that fails to go is named, #552)`
  - `commands.rs:2251-2264` (`cleanup_state_only`):
    ```rust
    workflow::Existing::Loaded(_) | workflow::Existing::Unloadable(_) => {
        crate::run_ownership::kept_state_keep_reason(
            project_root,
            phase,
            worktrees,
            &run_description(existing),
        )
    }
    ...
    CleanupOutcome::Kept
    ```
- **Failure scenario:** Take a finished merged run (such as `cleanup_rules_e2e.rs:781`, phase 103) whose branch ref lock is held during the first `devflow cleanup`:
  1. First `devflow cleanup` removes `.worktrees/phase-103`, fails `git.delete_branch`, keeps `.devflow/state-103.json`, prints `"run \`devflow cleanup\` again once it can be, or \`devflow discard --phase 103\`"`, and exits 1.
  2. The operator removes the ref lock and follows the instruction to run `devflow cleanup` again.
  3. Because `.worktrees/phase-103` is gone, the worktree loop (`commands.rs:1787-1813`) skips phase 103. The state-file loop (`commands.rs:1814-1822`) calls `cleanup_phase(..., None, ...)` → `cleanup_state_only` (`commands.rs:1969`).
  4. Because `state.finished == true`, neither `dead_reservation` nor `incomplete_run` matches; `cleanup_state_only` unconditionally hits `commands.rs:2251-2264`, prints `keeping run state ...: the run finished, ..., with no worktree; run \`devflow discard --phase 103\` ...`, and returns `CleanupOutcome::Kept` without ever checking `discard_base` or `feature/phase-103`.
  5. `record(phase, CleanupOutcome::Kept)` inserts phase 103 into `kept_phases` (`commands.rs:1781-1782`), and `sweep_recorded_merged_branches` (`run_ownership.rs:116`) skips it on both `kept.contains(&phase)` and `state_path.exists()`.
  6. The second `devflow cleanup` exits **0** with both `.devflow/state-103.json` and `feature/phase-103` still on disk. `OPERATIONS.md:60` also contradicts itself in the same row (earlier stating `"a run state with no worktree, other than a dead start's reservation, names devflow discard --phase N"`).
  - *Note on `devflow discard --phase N`:* `discard` (`commands.rs:2352-2397, 2681-2696`) does handle the kept state correctly—it reads `state.base_branch` via `discard_base` and removes both `state-NN.json` and `feature/phase-NN`—though it also appends `run_discarded` to `.devflow/events.jsonl` (`commands.rs:2403-2420`), which makes `devflow ledger override` refuse that finished run's questions (`OPERATIONS.md:61`).
- **Fix shape:** Either (a) keep the existing state-only rule and stop promising `devflow cleanup` retry: change `commands.rs:2155-2156` to name only `devflow discard --phase {phase}` and update `OPERATIONS.md:60` to `"so \`devflow discard --phase N\` still reads the run's base"`, plus test releasing the lock and running `discard` against a custom base; or (b) teach `cleanup_state_only` to remove a finished state + its merged branch (checked against `discard_base` when unchecked-out) when no worktree exists, update `OPERATIONS.md:60`'s earlier state-only clause, and test releasing the lock followed by a second `devflow cleanup` on a custom-base phase.

---

### 3. [minor] `_ if !branch_removed` precedes `Existing::Missing` and `!state_owns_worktree`, falsely reporting a kept state when no owning state exists (#552)

- **Location:** [commands.rs:2152-2166](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L2152-L2166), [commands.rs:1770](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L1770), [commands.rs:1945-1968](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L1945-L1968)
- **Quoted text:**
  ```rust
  let state_removed = match existing {
      _ if !branch_removed => {
          eprintln!(
              "keeping run state {} for phase {phase}: its branch was not deleted; run \
               `devflow cleanup` again once it can be, or `devflow discard --phase {phase}`",
              workflow::state_path(project_root, phase).display()
          );
          false
      }
      workflow::Existing::Loaded(_) if !state_owns_worktree => true,
      workflow::Existing::Loaded(_) | workflow::Existing::Unloadable(_) => {
          clear_run_state(project_root, phase)
      }
      workflow::Existing::Missing => true,
  };
  ```
- **Failure scenario:** `recorded_worktree_phase` matches against the pre-holder `states` snapshot (`commands.rs:1770, 1794`), then `cleanup_phase` reloads `existing` under the holder (`commands.rs:1945`) and still calls `cleanup_phase_worktree` when `wt.is_some()` even if `existing` became `Missing` or changed its `worktree_path` (`!state_owns_worktree`). When `!branch_removed`, `_ if !branch_removed` fires before `Existing::Missing` and `!state_owns_worktree`: it prints `keeping run state <path> for phase N: its branch was not deleted...` for a nonexistent state file, or tells the operator to `discard` a state that belongs to a different worktree.
- **Fix shape:** Place `workflow::Existing::Missing => true` and `workflow::Existing::Loaded(_) if !state_owns_worktree => true` ahead of the `!branch_removed` arm (`workflow::Existing::Loaded(_) | workflow::Existing::Unloadable(_) if !branch_removed => { ... }`). `branch_removed` is still `false`, so `commands.rs:2167` still returns `CleanupOutcome::PartlyRemoved`.

---

### 4. [minor] `OPERATIONS.md:60` omits `.devflow/.state-NN.lock` (and `.devflow/` creation) from the sweep's documented file side effects (#553)

- **Location:** [OPERATIONS.md:60](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/OPERATIONS.md#L60), [commands.rs:6736-6760](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L6736-L6760), [workflow.rs:339-346](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-core/src/workflow.rs#L339-L346)
- **Quoted text:**
  - `OPERATIONS.md:60`: `Claiming that holder can create the phase's .devflow/.holder-NN. .devflow/.holder-NN and .devflow/.runner-NN are never removed`
  - `commands.rs:6753-6758`:
    ```rust
    workflow::update_state_with_within(
        project_root,
        phase,
        workflow::WRITE_LOCK_REPAIR_WAIT,
        |_| Ok::<_, CliError>((None, ())),
    )?;
    ```
- **Failure scenario:** `claim_foreground_holder` calls `liveness::claim_phase_holder` (creating `.devflow/`, `.devflow/.gitignore`, `.devflow/.holder-NN`) and then `workflow::update_state_with_within`, whose `lock_for_write` (`workflow.rs:339-346`) also creates `.devflow/.state-NN.lock` (never removed). Round-2 `round2-codex.md:11` and `round2-pi.md:21` specifically flagged both `.holder-NN` and `.state-NN.lock`; `OPERATIONS.md:60` only added `.devflow/.holder-NN`.
- **Fix shape:** Update that sentence in `OPERATIONS.md:60` to name `.devflow/.holder-NN` and `.devflow/.state-NN.lock` (creating `.devflow/` when absent).

---

### 5. [minor] Key fixes in this delta have no test that fails if reverted, and phase 107's stderr check does not distinguish liveness from holder failures

- **Location:** [ask_server.rs:1223-1225](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/ask_server.rs#L1223-L1225), [run_ownership.rs:147-159](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/run_ownership.rs#L147-L159), [cleanup_rules_e2e.rs:781-819](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/tests/cleanup_rules_e2e.rs#L781-L819), [cleanup_rules_e2e.rs:915-941](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/tests/cleanup_rules_e2e.rs#L915-L941)
- **Quoted text:**
  - `cleanup_rules_e2e.rs:933-940`:
    ```rust
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(&format!(
            "keeping merged branch {} of phase 107",
            case.branch()
        )),
        "the sweep's keep is not named on stderr:\n{}",
        text(&out)
    );
    ```
- **Failure scenario:**
  1. Reverting `ask_server.rs:1223-1225` (moving `emit_question_answered` back after `Gates::close_if_current`) passes the entire test suite: no test exercises `ask_server::close_gate`'s ordering (as noted in `REVIEW-SUMMARY.md:34`).
  2. Reverting `run_ownership.rs:147-159` (replacing the post-guard `worktree::list` re-read with `if !eligible(&checkouts)`) passes the entire test suite: no unit test injects a checkout change inside the `guard` closure or tests the `worktree::list` error path.
  3. `cleanup_exits_non_zero_when_a_merged_runs_branch_cannot_be_deleted` (`cleanup_rules_e2e.rs:781-819`) never exercises the recovery verb (`rm lock` + retry), which let **CONFIRMED #2** ship unnoticed.
  4. `cleanup_keeps_the_merged_branch_of_a_registry_phase_whose_liveness_does_not_read` (`cleanup_rules_e2e.rs:915-941`) only checks the generic `"keeping merged branch ... of phase 107"` prefix, which is identical for holder errors and liveness errors (though in this fixture removing `cleanup_liveness` does delete the branch and fail the test).
- **Fix shape:** Add a unit test on `sweep_recorded_merged_branches` whose `guard` closure checks out the branch in a worktree (asserting clean skip, `Ok(0)`, branch kept) and one verifying `LivenessKeep::Live` (`Ok(0)`); test `ask_server::close_gate` ordering directly (confirming claim exists when `question_answered` is emitted); assert the liveness-specific reason text in phase 107 (and holder PID in phase 106); and test the retry path in phase 103.

---

## SUSPECTED

### 1. [minor] `verb_line::resolved` uses `std::fs::read_to_string` scanning forward from byte 0, which fails the entire log on a single invalid UTF-8 byte (#554)

- **Location:** [verb_line.rs:128-146](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/verb_line.rs#L128-L146), [wait.rs:918-945](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/wait.rs#L918-L945), [wait.rs:1147-1174](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/wait.rs#L1147-L1174), [commands.rs:5561](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/commands.rs#L5561)
- **Quoted text:**
  - `verb_line.rs:130-137`:
    ```rust
    /// ... An unreadable log or line reads as no such event.
    fn resolved(project_root: &Path, phase: PhaseId, gate: &GateId) -> bool {
        let Ok(log) = std::fs::read_to_string(events::events_path(project_root)) else {
            return false;
        };
        log.lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
    ```
- **Failure scenario:** Speculative as a regression because round-1's `events::last_event_of_kind_for_phase` ([events.rs:276](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-core/src/events.rs#L276)) already used `std::fs::read_to_string` (twice). However, `verb_line::resolved` is newly written inline log-reading code whose doc comment promises an unreadable line is skipped; if any historical line in the append-only project-wide `.devflow/events.jsonl` has a torn multi-byte UTF-8 sequence from a prior crash, `read_to_string` fails the entire file (`InvalidData` → `false`), causing `pickup_after_write` to report `Pickup::NoWaiter` and exit 1 for a taken answer. In addition, forward `.lines()` parses every historical line from byte 0 even though the relevant resolution event is at the tail (and `gate_answer` already took a `LogCursor` at `commands.rs:5561`).
- **Fix shape:** Read bytes line-by-line via `BufReader::new(file).split(b'\n')` + `serde_json::from_slice` (matching `wait.rs:1163-1170`), ideally seeking to the `LogCursor` already captured before the answer (or scanning in reverse), and add a test with a corrupt non-UTF-8 line preceding a valid `question_answered`.

---

### 2. [minor] `sweep_recorded_merged_branches` keeps using the pre-loop `checkouts` snapshot for subsequent phases' pre-guard checks (#553)

- **Location:** [run_ownership.rs:114-160](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr3/snapshot/crates/devflow-cli/src/run_ownership.rs#L114-L160)
- **Quoted text:**
  - `run_ownership.rs:114, 130, 147-159`:
    ```rust
    let checkouts = worktree::list(project_root)?;
    ...
    if !eligible(&checkouts) {
        continue;
    }
    ...
    let now = match worktree::list(project_root) { ... };
    if !eligible(&now) {
        continue;
    }
    ```
- **Failure scenario:** Speculative/low-impact: `now` read under an earlier phase's holder is discarded rather than updating `checkouts`. If phase 1 waits up to 15 s in `guard(phase_1)` (`cleanup_liveness`) and another checkout switches off phase 2's merged branch during that wait, phase 2's pre-guard `eligible(&checkouts)` at line 130 still sees phase 2 as checked out and silently skips it until the next `devflow cleanup` (the first half of `round2-codex.md:17`). No data loss or spurious failure occurs.
- **Fix shape:** Make `checkouts` `mut` and assign `checkouts = now;` after the re-read at `run_ownership.rs:147` (or keep it as a documented sweep-start snapshot).
