---
phase: 55-failover-generalized
plan: 02
subsystem: monitor
tags: [rust, stream-reader, capture, idle-timeout, rate-limit, torn-line, FAIL-04]

requires:
  - phase: 51
    provides: "torn-line rule (classify_capture_denial), torn-flagged idle-timeout record (673c07e)"
  - phase: 50
    provides: "WR-03 bounded stdout wait (join_within, close_shared_capture, 010f4f9)"
provides:
  - "stream reader that publishes unterminated bytes in a shared pending buffer (fill_buf/consume)"
  - "bounded close that appends pending bytes inside its deadline-bounded try_lock (CaptureClose)"
  - "stream_wait_bounded payload key pending_bytes_appended"
  - "idle-path denial suppression withdrawal on a torn final capture (SuppressedIdleTimeout)"
  - "named test confirming #548 (same-group leftover killed before the bounded wait)"
affects: [failover, rate-limit classification, idle timeout, events.jsonl consumers]

actuals:
  tokens: 11415
  tasks: 3
  commits: 5
plan_head_before: ff492103b519ccbd65709fcea074f0e71db3df71
plan_head_after: 8ed92cbcdcd28e9442a6044312fdfa5c18b92ae0

tech-stack:
  added: []
  patterns:
    - "Capture lock first, then pending; the reader writes a kept line through the guard it holds (write_capture_line), never re-locking"
    - "A suppression that depends on bytes not yet final is returned and judged again once the capture is final"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/monitor.rs
    - crates/devflow-core/src/agent_result.rs
    - OPERATIONS.md
    - ARCHITECTURE.md

key-decisions:
  - "fire_idle_timeout returns Option<SuppressedIdleTimeout> instead of writing to a shared Arc<Mutex<Option<..>>>: the idle closure runs synchronously inside drive_stream_io, so a captured local is enough"
  - "A stdout read error emits pending bytes as the final line, like EOF (read_until used to drop them on error)"
  - "tee_to_capture is removed, not kept: its only caller was the reader, and leaving it would be dead code under clippy -D warnings"
  - "#548 needs no code change: wait_owned_agent's group SIGKILL already runs before finish_stream_threads (test passed on the unchanged ordering)"

patterns-established:
  - "Escaped-holder tests run in process through supervise_stream_on_thread with a setsid holder recorded by pid and start time (HeldStdout)"

requirements-completed: [FAIL-04]

coverage:
  - id: D1
    description: "Order 2: a partial line held back by an escaped (setsid) process reaches the capture as a torn tail at the bounded close, and the verdict is not RateLimited"
    requirement: FAIL-04
    verification:
      - kind: integration
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::a_partial_line_held_by_an_escaped_process_is_torn"
        status: pass
      - kind: integration
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::a_complete_denial_held_by_an_escaped_process_is_rate_limited"
        status: pass
      - kind: integration
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::an_escaped_holder_with_no_partial_bytes_changes_nothing"
        status: pass
    human_judgment: false
  - id: D2
    description: "The bounded close stays deadline-bounded: a capture lock held past the deadline appends nothing and returns on time"
    requirement: FAIL-04
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::a_capture_lock_held_past_the_deadline_appends_nothing_and_returns_on_time"
        status: pass
    human_judgment: false
  - id: D3
    description: "Order 1: a partial line read at EOF after the idle check makes the final capture torn, and the monitor writes the torn-flagged idle-timeout record (suppression withdrawn)"
    requirement: FAIL-04
    verification:
      - kind: integration
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::a_partial_line_read_at_eof_after_the_idle_check_is_torn"
        status: pass
      - kind: integration
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::a_complete_denial_at_the_idle_check_is_rate_limited"
        status: pass
      - kind: integration
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::a_denial_followed_by_a_torn_line_at_the_idle_timeout_is_recorded_not_suppressed"
        status: pass
    human_judgment: false
  - id: D4
    description: "#548: a same-group leftover holding stdout is killed before the bounded stdout wait"
    verification:
      - kind: integration
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::a_same_group_leftover_holding_stdout_is_killed_before_the_bounded_wait"
        status: pass
    human_judgment: false

duration: 17min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 02: Torn-Line Orders Summary

**Both orders of a torn line after a quota denial now end as torn, never `RateLimited`. In order 2 the stream reader keeps its unterminated bytes in a shared buffer that the bounded close appends inside its deadline-bounded `try_lock`. In order 1 the idle path's denial suppression is checked again on the final capture and replaced with a torn-flagged idle-timeout record when that capture is torn.**

## Performance

- **Duration:** 17 min
- **Started:** 2026-12-16T00:07:45Z
- **Completed:** 2026-12-16T00:24:28Z
- **Tasks:** 3
- **Files modified:** 4

## Accomplishments

- **Order 2 (#302, 999.209), fixed.** Before this change the reader used `read_until`, which kept a partial line in a buffer local to the reader thread. An escaped (`setsid`) holder of stdout meant the bounded close detached the reader and closed the capture without that line. The verdict then read a clean denial and returned `RateLimited`, which would trigger a failover. The reader now splits lines over `fill_buf`/`consume` and keeps the unterminated bytes in `pending: Arc<Mutex<Vec<u8>>>`. `pending` is emptied for every completed line, whether `CaptureFilter` keeps the line or drops it. `close_shared_capture(capture, pending, wait) -> CaptureClose` appends `pending` (no newline) under the same `try_lock` that closes the capture. `stream_wait_bounded` gains `pending_bytes_appended`.
- **No re-lock deadlock.** The reader holds the capture guard and writes through `write_capture_line(slot, line)`. `tee_to_capture`, which took the lock itself, is gone. Wherever both locks are held, the capture lock is taken first and `pending` second.
- **Order 1 (#255, 999.207), fixed.** `fire_idle_timeout` returns `Some(SuppressedIdleTimeout { kill, child_pid, workdir })` when it suppresses the record on `Denied`. `run_stage` then calls `finish_stream_threads`, so the capture is final, and calls `withdraw_denial_suppression_if_torn`. That function re-reads the capture. When the capture is now `Torn`, it computes the commits and the cause and writes the torn-flagged record. It kills nothing.
- **#548 confirmed, no code change needed.** On the unchanged ordering, a same-group leftover holding stdout is SIGKILLed by `wait_owned_agent` before `finish_stream_threads` runs.
- The 999.207 "known residual" text is removed from OPERATIONS.md and from the `agent_result.rs` and `monitor.rs` doc comments. ARCHITECTURE.md describes the pending append.

## Task Commits

1. **Task 1: Order 2, the reader publishes pending bytes and the bounded close appends them**: `9bca3ed` (test, RED), `6dd38de` (fix, GREEN)
2. **Task 2: Order 1, the idle path withdraws its denial suppression when the final capture is torn**: `bbb8133` (test, RED), `6e647ae` (fix, GREEN)
3. **Task 3: #548, a same-group leftover is killed before the bounded stdout wait**: `8ed92cb` (test; passed on the unchanged ordering)

## TDD Evidence

RED evidence is nextest JUnit from a `red` profile (a copy of `.config/nextest.toml` under `/tmp/gsd-exec-55/55-02/`). Each record was classified with `gsd_run check tdd-red-evidence`, and all returned `RED_EVIDENCE_OK` (records under `.gsd/tdd-evidence/55-02/`, which git ignores).

- **Task 1 RED.** Target: `a_partial_line_held_by_an_escaped_process_is_torn`. On the unchanged reader it failed with `the partial line held by the escaped process must end the capture: "{...init...}\n{...rejected denial...}\n"`. The capture ended at the complete denial, and the partial bytes never reached it. `an_escaped_holder_with_no_partial_bytes_changes_nothing` failed with `no entry found for key`, because `stream_wait_bounded` had no `pending_bytes_appended` key yet. The complete-denial control passed at RED, as it should. Semantic assessment: the target ran and failed on the planned assertion for the intended reason, the lost partial bytes.
- **Task 1 controls, after GREEN, each reverted:**
  - Lock-held control. The bounded `try_lock` was replaced with a blocking `lock()`, and `a_capture_lock_held_past_the_deadline_appends_nothing_and_returns_on_time` failed with `the bounded close must return within its wait plus 1 s, took 3.000398895s`.
  - Filtered-line control. A dropped line was pushed back into `pending`, and `an_escaped_holder_with_no_partial_bytes_changes_nothing` failed on `the filtered stream_event line must not reach the capture at the close`, with the `stream_event` line appended to the capture.
- **Task 2 RED.** Target: `a_partial_line_read_at_eof_after_the_idle_check_is_torn`. The `Torn` and not-`RateLimited` assertions held, and the record assertion failed with `the denial suppression was not withdrawn: ... wrote no idle-timeout record: ... NotFound`. The control `a_complete_denial_at_the_idle_check_is_rate_limited` passed at RED. Semantic assessment: the test failed on the planned record assertion for the intended reason, the suppression on `Denied`.
- **Task 3 (#548).** The test passed on the unchanged ordering: `PASS [0.066s]`, with no `stream_wait_bounded` event and the leftover gone. Failing control: with the leftover started under `setsid` (outside the group), the test failed with `returned after 3.016985613s`. The control was reverted, and the escaped `sleep` was killed by its recorded pid.

## Files Created/Modified

- `crates/devflow-core/src/monitor.rs`: the `PendingLine` type, the reader rewrite, `complete_stream_line`, `write_capture_line`, `CaptureClose`, `append_pending_bytes`, `close_shared_capture(capture, pending, wait)`, `pending_bytes_appended` on `UnjoinedStreamThreads` and the event, `SuppressedIdleTimeout`, `withdraw_denial_suppression_if_torn`, and 7 new tests.
- `crates/devflow-core/src/agent_result.rs`: doc comments only. The 999.207 residual is replaced with the withdrawal.
- `OPERATIONS.md`: the residual paragraph now describes both torn orders and `pending_bytes_appended`.
- `ARCHITECTURE.md`: the bounded-wait step names the pending append.

## Decisions Made

- `fire_idle_timeout` returns the suppression. The plan called for a shared `Arc<Mutex<Option<..>>>`, but the idle closure runs synchronously inside `drive_stream_io`, so a captured local `Option` carries it with no lock. The capture-idle shape ignores the return value, so the withdrawal applies to the stream shape only, as planned.
- A stdout read error ends the loop as EOF and emits the pending bytes as the final line. `read_until` used to drop them on error, so a torn tail is now visible on that path as well.
- The close takes `pending` with `std::mem::take`, so a pending byte reaches the capture exactly once: either through the reader's line write or through the close's append.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 1 - Bug] The lock-held control's hold time could not catch a blocking close**
- **Found during:** Task 1
- **Issue:** The plan's helper held the lock for 3 x 300 ms = 900 ms, which is below the test's bound of the wait plus 1 s (1.3 s). A blocking `lock()` would have returned within that bound, so the timing assertion could not fail.
- **Fix:** The helper holds the lock for 10 x the wait (3 s). The failing control then failed on the timing assertion itself (`took 3.000398895s`).
- **Files modified:** crates/devflow-core/src/monitor.rs
- **Committed in:** 6dd38de

**2. [Rule 3 - Blocking] `tee_to_capture` removed instead of kept**
- **Found during:** Task 1
- **Issue:** The plan said `tee_to_capture` should lock and call `write_capture_line` so that "its other callers keep working", but the reader was its only caller. Keeping it would be dead code and would fail `clippy -D warnings`.
- **Fix:** Removed it. `write_capture_line` is the single write path.
- **Committed in:** 6dd38de

**3. [Rule 2 - Missing] Stale docs corrected in the same change**
- **Found during:** Task 2
- **Issue:** OPERATIONS.md and the `agent_result.rs` and `monitor.rs` doc comments still described 999.207 as a known residual, and issue #302 asked for the OPERATIONS.md sentence to be corrected. ARCHITECTURE.md did not mention the append.
- **Fix:** Updated those docs. `agent_result.rs` is outside the plan's `files_modified` list, and only its doc comments changed.
- **Committed in:** 6dd38de, 6e647ae

**4. [Process] Issue attribution and references**
- The commit guard refuses a `fix` commit that names no issue. Before the fix commits, `## Attribution` comments were posted on #302 (introduced by `010f4f9`, 50-26) and #255 (introduced by `092c215`, with the torn flag added in `673c07e`). The fix commits say `Fixes #302` and `Fixes #255`. #548 got an evidence comment, and the Task 3 commit says `Refs #548`.

---

**Total deviations:** 3 auto-fixed (1 bug in a planned test, 1 blocking, 1 missing docs) plus 1 process note.
**Impact on plan:** None of these widen the scope. Deviation 1 makes the planned control effective.

## Issues Encountered

None.

## Verification

- Task 1 verify chain (5 named tests): exit 0, each `1 passed`.
- Task 2 verify chain (3 named tests): exit 0, each `1 passed`.
- Task 3 verify (1 named test): exit 0, `1 passed`.
- `cargo nextest run -p devflow-core --lib`: 1482 passed, 0 failed, including `doc_check`.
- `scripts/check.sh clippy`: OK.

## User Setup Required

None. No external service configuration is required.

## Next Phase Readiness

FAIL-04 is covered: each torn order has a named test and a paired complete-line control, and #548 has a confirming test. Issues #302 and #255 close when this branch merges (`Fixes`). #548 can be closed by the operator on the evidence posted there. #169 is settled by these tests (D-15), and closing it is the operator's call.

## Self-Check: PASSED

- All 5 commits (9bca3ed, 6dd38de, bbb8133, 6e647ae, 8ed92cb) are ancestors of HEAD.
- All 4 modified files exist.
- All 7 new named tests exist in monitor.rs and passed in the full lib suite run.
- `check evaluation-scope --plan 55-02 --commits-only` resolved the plan's commits.

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*
