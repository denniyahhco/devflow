### Round-3 Finding Closure

| Round-3 finding | Disposition |
|---|---|
| **Regression: `ask_server::close_gate` emitting `question_answered` before `Gates::close_if_current`** (`round3-codex.md` C1 & S2, `round3-agy.md` C1, `round3-pi.md` C2; `REVIEW-SUMMARY.md:47`) | **Closed for the `wait` echo and double-terminal-event crash regressions.** Reverted at [ask_server.rs:1202-1231](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/ask_server.rs#L1202-L1231) so `Gates::close_if_current` again runs before `emit_question_answered`. The #554 gap is instead bridged by a 1 s re-check loop in [verb_line.rs:112-142](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L112-L142), which introduces **CONFIRMED #2–#3** and **SUSPECTED #1–#3**, and still leaves real `ask_server::close_gate` teardown untested. |
| **#552: Kept run state advertised unfinishable `devflow cleanup` retry** (`round3-codex.md` C2, `round3-agy.md` C2, `round3-pi.md` C1; `REVIEW-SUMMARY.md:48`) | **Closed in production code and docs** at [commands.rs:2156-2160](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/commands.rs#L2156-L2160) and [OPERATIONS.md:60](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/OPERATIONS.md#L60), **but not pinned by the changed test** ([cleanup_rules_e2e.rs:819-843](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/tests/cleanup_rules_e2e.rs#L819-L843); **CONFIRMED #1**). |
| **#552: `_ if !branch_removed` shadowed `Existing::Missing` and `!state_owns_worktree`** (`round3-agy.md` C3, `round3-pi.md` S3; `REVIEW-SUMMARY.md:49`) | **Closed** at [commands.rs:2152-2166](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/commands.rs#L2152-L2166) (no test covers the reordered arms). |
| **#554: `verb_line::resolved` failed on any non-UTF-8 line** (`round3-agy.md` S1; `REVIEW-SUMMARY.md:50`) | **Closed** at [verb_line.rs:148-162](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L148-L162) and pinned by [verb_line.rs:341-358](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L341-L358). |
| **#553: `OPERATIONS.md:60` omitted `.devflow/` and `.devflow/.state-NN.lock` creation** (`round3-codex.md` table, `round3-agy.md` C4, `round3-pi.md` S4; `REVIEW-SUMMARY.md:51`) | **Closed** at [OPERATIONS.md:60](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/OPERATIONS.md#L60) (`.devflow/.gitignore` created by `ensure_devflow_dir` at [workflow.rs:192-200](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-core/src/workflow.rs#L192-L200) and non-removal of `.state-NN.lock` remain unmentioned, minor). |
| **Declared residuals (out of delta)** (`REVIEW-SUMMARY.md:53`) | Unchanged: pre-loop stale `checkouts` ([run_ownership.rs:114, 130](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/run_ownership.rs#L114)), untested post-guard checkout re-read ([run_ownership.rs:147-159](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/run_ownership.rs#L147-L159)), kept state retaining deleted `worktree_path`, and fail-soft `events::emit` in [ask_server.rs:1624](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/ask_server.rs#L1624). |

### Interaction & Changed-Test Check

- **`refuse_a_gate_with_no_waiter`:** Unaffected. It calls `waiter_is_live` directly ([commands.rs:5963-5976](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/commands.rs#L5963-L5976)), never `pickup_after_write`, so pre-write refusals do not incur the 1 s wait.
- **`verb_line.rs:341-358` (`a_non_utf8_log_line_does_not_hide_this_gates_question_answered`):** **Can fail.** Reverting `std::fs::read` + byte split ([verb_line.rs:149-153](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L149-L153)) to `std::fs::read_to_string` fails on `b"\xff\xfe torn\n"`, returns `Pickup::NoWaiter`, and fails the assertion.
- **`verb_line.rs:316-336` (`a_question_answered_just_after_the_post_write_check_starts_reads_as_taken`):** **Races in both directions** (fails without the loop only when main enters `pickup_after_write` within 200 ms; see **CONFIRMED #2**).
- **`cleanup_rules_e2e.rs:819-843` (`cleanup_exits_non_zero_when_a_merged_runs_branch_cannot_be_deleted`):** **Does not fail if the round-3 bug is reverted** (see **CONFIRMED #1**).

---

## CONFIRMED

### 1. [minor] The updated phase 103 test still passes if the round-3 `devflow cleanup` recovery-message bug is reverted, and does not prove custom-base preservation

- **Location:** [cleanup_rules_e2e.rs:781-844](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/tests/cleanup_rules_e2e.rs#L781-L844), [commands.rs:2155-2161](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/commands.rs#L2155-L2161), [OPERATIONS.md:60](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/OPERATIONS.md#L60)
- **Quoted text:**
  - `cleanup_rules_e2e.rs:819-823`:
    ```rust
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("devflow discard --phase 103"),
        "the kept run state does not name its recovery verb:\n{}",
        text(&out)
    );
    ```
  - `cleanup_rules_e2e.rs:782, 833-843`:
    ```rust
    let case = Case::finished_merged(PhaseId::new(103));
    ...
    let recovered = case.discard(&[]);
    assert!(recovered.status.success(), ...);
    ```
- **Failure scenario:**
  1. The round-3 defect in `commands.rs` printed `"run \`devflow cleanup\` again once it can be, or \`devflow discard --phase 103\`"`, which already contained `"devflow discard --phase 103"`. Reverting [commands.rs:2156-2159](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/commands.rs#L2156-L2159) to re-advertise the broken `devflow cleanup` retry leaves every assertion in `cleanup_rules_e2e.rs:781-844` green.
  2. `Case::finished_merged` merges `feature/phase-103` into default `develop`, not a custom base (`OTHER_BASE`). So `case.discard(&[])` at `:833` succeeds even if `discard` ignores `state.base_branch` or falls back to `develop`, leaving the documented reason for keeping the state (`OPERATIONS.md:60`: `"so devflow discard --phase N, once the branch can be deleted, still reads the run's base"`) unexercised on the recovery path.
- **Fix shape:** Assert `!String::from_utf8_lossy(&out.stderr).contains("devflow cleanup")` (or match the exact recovery clause) in phase 103, and merge phase 103 only into `OTHER_BASE` (with `state.base_branch = Some(OTHER_BASE.into())`) so `case.discard(&[])` would refuse on an unmerged branch if the kept state's base were not preserved and read.

---

### 2. [minor] New retry test has an unsynchronized wall-clock race in both directions, and two existing `NoWaiter` unit tests now unconditionally sleep 1 s each

- **Location:** [verb_line.rs:112-142](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L112-L142), [verb_line.rs:316-336](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L316-L336), [verb_line.rs:362-391](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L362-L391)
- **Quoted text:**
  - `verb_line.rs:320-330`:
    ```rust
    let writer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        events::emit(
            &root,
            phase,
            events::QUESTION_ANSWERED,
            serde_json::json!({ "stage": "code", "gate_id": late.as_str() }),
        );
    });
    let pickup = pickup_after_write(dir.path(), phase, Stage::Code, &gate);
    writer.join().expect("the event writer");
    ```
  - `verb_line.rs:371, 387`:
    ```rust
    pickup_after_write(dir.path(), phase, Stage::Code, &gate),
    Pickup::NoWaiter,
    ```
- **Failure scenario:**
  1. `a_question_answered_just_after_the_post_write_check_starts_reads_as_taken` has no synchronization between `writer` and `pickup_after_write`. If the main thread is preempted for >200 ms between `thread::spawn` and entering `pickup_after_write`, `events::emit` completes before the first poll — producing a false green even if the retry loop is deleted. Conversely, if the spawned thread is delayed >800 ms (taking >1 s total to start, sleep 200 ms, and write `events.jsonl` under container/CI load), `pickup_after_write` hits `PICKUP_RECHECK_BOUND` (1 s) first and returns `Pickup::NoWaiter` — flaky failure.
  2. Both existing negative-control tests (`a_question_answered_for_another_gate_reads_as_no_waiter` at `:362` and `an_answer_nobody_claimed_with_no_waiter_reads_as_no_waiter` at `:378`) call `pickup_after_write` directly and now each block for a full 1 s wall-clock sleep.
- **Fix shape:** Extract a `pickup_after_write_with(..., bound, tick, on_miss)` helper (matching `wait::wait_with` in [wait.rs:291](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/wait.rs#L291)). Emit `question_answered` inside `on_miss` on the first miss so the retry test is deterministic and zero-sleep, and pass a short bound/tick in the `NoWaiter` unit tests.

---

### 3. [minor] `pickup_after_write`'s 1 s loop stalls `devflow gate abort` on a closed question gate for 1 s and repeats waiter probe warnings ~21 times on stderr

- **Location:** [verb_line.rs:112-162](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L112-L162), [commands.rs:5377-5380](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/commands.rs#L5377-L5380), [commands.rs:5526](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/commands.rs#L5526), [commands.rs:6005-6020](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/commands.rs#L6005-L6020), [ask_server.rs:1219-1235](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/ask_server.rs#L1219-L1235), [ask_server.rs:1746-1753](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/ask_server.rs#L1746-L1753), [OPERATIONS.md:54](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/OPERATIONS.md#L54)
- **Quoted text:**
  - `verb_line.rs:118-135`:
    ```rust
    let taken = || {
        crate::commands::waiter_is_live(project_root, phase, stage, gate)
            || Gates::claim_path(project_root, phase, stage, gate).exists()
            || resolved(project_root, phase, gate)
    };
    let deadline = std::time::Instant::now() + PICKUP_RECHECK_BOUND;
    loop {
        if taken() {
            return Pickup::Live;
        }
        if std::time::Instant::now() >= deadline {
            return Pickup::NoWaiter;
        }
        std::thread::sleep(PICKUP_RECHECK_TICK);
    }
    ```
  - `verb_line.rs:156-160`:
    ```rust
    && matches!(
        event["event"].as_str(),
        Some("gate_resolved" | events::QUESTION_ANSWERED)
    )
    ```
  - `commands.rs:6013-6019`:
    ```rust
    Err(error) => {
        eprintln!(
            "warning: could not probe the waiter registration of phase {phase} {stage} \
             gate {observed}: {error}"
        );
        false
    }
    ```
- **Failure scenario:**
  1. `devflow gate abort` on an open question gate runs through `gate_respond_answered_by` -> `written_pickup` -> `pickup_after_write` ([commands.rs:5526, 5735](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/commands.rs#L5526)). When `ask_server` claims the abort before `written_pickup` runs, `consume` returns `Err(Unanswered::Closed { ending: Ending::AbortedByOperator, .. })` ([ask_server.rs:1746-1752](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/ask_server.rs#L1746-L1752)) and `close_gate` finishes registration (`:1219`), removes the claim (`:1221`), and emits `question_closed` (`:1233`) — never `gate_resolved` or `question_answered`. Because `verb_line::resolved` omits `question_closed` (unlike `wait::released` at [wait.rs:560](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/wait.rs#L560)), `pickup_after_write` now blocks `gate abort` (which `OPERATIONS.md:54` says `"exits 0 once it has published the abort and follows nothing"`) for the full 1 s (~21 full log reads) and still returns `Pickup::NoWaiter`.
  2. Whenever `Gates::waiter_status` returns `Err` during `pickup_after_write` (with no claim or resolution event), `waiter_is_live` prints its stderr warning on every 50 ms iteration — ~21 identical warning lines in 1 s instead of one.
- **Fix shape:** Match `events::QUESTION_CLOSED` with `reason == "aborted_by_operator"` for abort pickup (or apply the 1 s re-check only on question-gate answers, since approval gates emit `gate_resolved` before removing their claim in [pipeline_gate.rs:1442](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/pipeline_gate.rs#L1442)), and emit a waiter-probe warning at most once per `pickup_after_write` call.

---

## SUSPECTED

### 1. [minor] `pickup_after_write`'s 1 s wait runs outside `wait::WAIT_BOUND`, shrinking the safety margin under the 10 s harness hand-back window

- **Location:** [verb_line.rs:126-135](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L126-L135), [verb_line.rs:180-185](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L180-L185), [wait.rs:29-33](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/wait.rs#L29-L33), [OPERATIONS.md:45](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/OPERATIONS.md#L45)
- **Quoted text:**
  - `verb_line.rs:180-185`:
    ```rust
    let outcome = wait::wait(
        root,
        phase,
        &from,
        std::time::Instant::now() + wait::WAIT_BOUND,
    );
    ```
  - `verb_line.rs:131-134`:
    ```rust
    if std::time::Instant::now() >= deadline {
        return Pickup::NoWaiter;
    }
    std::thread::sleep(PICKUP_RECHECK_TICK);
    ```
- **Failure scenario:** `OPERATIONS.md:45` states the 8 s `WAIT_BOUND` covers the follow only, not the answer, so starting `Instant::now() + wait::WAIT_BOUND` after `pickup_after_write` does not violate the follow bound literally. However, `WAIT_BOUND = 8 s` was chosen specifically to stay under the 10 s harness hand-back window (`wait.rs:29-33`). If a slow close-to-emit gap takes ~0.8–1.0 s (plus up to 50 ms unclamped sleep overshoot on the final tick) and the run stays still-running through the follow, total wall-clock time reaches ~9.0–9.5+ s, consuming half the margin. Unmeasured under real I/O load.
- **Fix shape:** Clamp `pickup_after_write`'s sleep to `deadline.saturating_duration_since(Instant::now())`, and restrict the re-check loop to question gates (or shorten the bound if empirical close-to-emit latency permits).

---

### 2. [minor] `pickup_after_write` now repeats a full byte-0 read and JSON parse of `.devflow/events.jsonl` up to ~21 times per second

- **Location:** [verb_line.rs:126-162](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L126-L162), [commands.rs:5367, 5561](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/commands.rs#L5367), [gate_signoff.rs:38](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/gate_signoff.rs#L38)
- **Quoted text:**
  - `verb_line.rs:148-153`:
    ```rust
    fn resolved(project_root: &Path, phase: PhaseId, gate: &GateId) -> bool {
        let Ok(log) = std::fs::read(events::events_path(project_root)) else {
            return false;
        };
        log.split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
    ```
- **Failure scenario:** All callers (`gate_respond`, `gate_answer`, `gate_signoff`) already capture `LogCursor::at_end(project_root)` before writing the answer, yet `resolved()` ignores it and calls `std::fs::read` + full JSON parsing from byte 0 on every 50 ms tick. On a long-lived project with a large append-only `events.jsonl`, a `NoWaiter` outcome or slow gap multiplies that full-log parse by up to 21x and can overshoot `PICKUP_RECHECK_BOUND` when a single pass exceeds 50 ms. Unmeasured at scale.
- **Fix shape:** Pass the pre-answer `LogCursor` into `pickup_after_write` / `resolved` and read only bytes appended after `cursor` (or seek to `cursor.offset` via `BufReader`), matching `wait::first_after`.

---

### 3. [minor] A fixed 1 s wall-clock re-check narrows rather than closes the #554 claim-to-event race under heavy disk/fsync contention

- **Location:** [verb_line.rs:139](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/verb_line.rs#L139), [ask_server.rs:1219-1228](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-cli/src/ask_server.rs#L1219-L1228), [gates.rs:1245-1246, 1376-1379](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr4/snapshot/crates/devflow-core/src/gates.rs#L1245-L1246)
- **Quoted text:**
  - `verb_line.rs:138-139`:
    ```rust
    /// How long [`pickup_after_write`] keeps re-checking before it reads no waiter (#554).
    const PICKUP_RECHECK_BOUND: std::time::Duration = std::time::Duration::from_secs(1);
    ```
- **Failure scenario:** Between `remove_durably(claim_path)` (`gates.rs:1379`) and `emit_question_answered` (`ask_server.rs:1227`), `ask_server` still performs durable unlinks with directory `fsync`s (`remove_durably(gate_path)` at `gates.rs:1246`) and an append to `events.jsonl`. On a stalled/contended filesystem (or VM/container pause) where that sequence exceeds 1 s, `pickup_after_write` still expires with `Pickup::NoWaiter` and exits 1 for an answer `ask_server` already consumed and delivered. Unreproduced.
- **Fix shape:** Acceptable if a 1 s heuristic is explicitly chosen over structural coordination; otherwise, remove `claim_path` only after `question_answered` is emitted (or record a pickup marker/suppress `answered: Some(gate_id)` permanently by ID in `wait::open_question` while emitting before claim removal).
