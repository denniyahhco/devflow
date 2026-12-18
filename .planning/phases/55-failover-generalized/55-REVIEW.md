---
phase: 55-failover-generalized
reviewed: 2026-12-16T22:20:06Z
depth: deep
files_reviewed: 5
files_reviewed_list:
  - OPERATIONS.md
  - crates/devflow-cli/src/pipeline_gate.rs
  - crates/devflow-cli/src/pipeline_launch.rs
  - crates/devflow-core/src/doc_check.rs
  - crates/devflow-core/src/state.rs
findings:
  critical: 0
  warning: 1
  info: 2
  total: 3
  necessity: 0
status: issues_found
---

# Phase 55: Code Review Report

**Reviewed:** 2026-12-16T22:20:06Z
**Depth:** deep
**Files Reviewed:** 5
**Status:** issues_found

## Summary

This is an incremental re-review of `130084e..HEAD` (gap-closure plan 55-14, commits
`0067992..eea7e27`) for the five scoped files. It covers two changes:

- **The loop-back pause resume (WR-01 last round).** `prepare_loop_back_to_code` now records
  `until_halt_target = Some(Code)` on its pause halt. `resume_advance` drops a pause target equal
  to the halted stage. The new `paused_at_a_loop_back_to_code` widens the routing condition in
  `resume_loaded`, and the utilization walk now takes an optional advance.
- **The `resume --agent` timeout event (WR-03 last round).** The new `refuse_resume_handoff` is
  now the only place either `resume --agent <other>` refusal branch turns into an error.

The review also covers the OPERATIONS.md, `doc_check` and `State` doc changes that go with them.

Cross-file tracing:

- **Every `until_halt_target` writer:** `apply_boundary_halt` (pipeline_gate.rs:97),
  `pause_before_relaunch` (:170), `enter_stage` (:355) and `prepare_loop_back_to_code` (:689).
- **Every production reader:** `resume_advance` and `paused_at_a_loop_back_to_code` only. No
  status, wait or doctor code reads the field.
- **Every production `transition()` call site:** pipeline_outcomes.rs:2313/2328/2601/2645,
  code_gaps.rs:77, orphan_check.rs:53/72. None calls `transition(Code, Code)`, so only the
  loop-back halt can leave a pause-fired state at Code with target Code. The predicate's
  `stage == Code` term is needed because a Plan→Code pause halt records target Code at stage Plan.
- **Every `pause_before_relaunch` call site:** pipeline_outcomes.rs:2256/2267/3047.
- **`resume_with_fallback`'s archive ordering:** the capture is archived only after
  `resume_loaded` returns `Ok`.
- **`hand_off_agent` and `walk_rotation` with `advance: None`:** the refused-member stage is
  `state.stage` (Code), and the commit keeps `code_fix` because no `enter_stage` runs.

The two 55-14 fixes are correct for the paths they target:

- The loop-back resume routes Code on utilization, keeps the fix pass and records no
  `transition`.
- A same-stage pause still never routes. Its control test writes the Code target first and then
  runs the real `pause_before_relaunch`, so a predicate keyed on `pause_fired` and stage Code
  alone would fail that test.
- The timeout event is recorded once on either `--agent` refusal branch and never for an
  unhealthy (not hung) target.
- The `doc_check` pin matches the first and only OPERATIONS.md row that starts
  `` | `agent_health_check_timed_out` `` (line 944).

The one Warning is in the leftover state that 55-14's new OPERATIONS.md text now documents as
intended: the advance stays after a refused `--agent` handoff. That state hides the crossed
boundary from the next resume. The two Info items are a field value the loop-back resume never
uses up, and imprecise wording in the `agent_handoff` row.

**Finding IDs.** This round numbers its findings from WR-05 and IN-07. The paired
55-REVIEW-DISPOSITION.md replaces an `open` row without notice when a new finding reuses its id.
Last round's WR-02, WR-04 and IN-01..IN-06 are outside the 55-14 delta, so this round did not
reassess them. They stay open in the disposition record. WR-01 and WR-03 are closed by 55-14, as
verified above.

No cargo build or test was run (per instructions), so test pass status is taken from
55-14-SUMMARY.md and was not re-checked here.

## Warnings

### WR-05: After an advancing `resume --agent` is refused at the handoff's own check, the next plain resume launches the advanced stage without routing on utilization and reports the old stop

**File:** `crates/devflow-cli/src/pipeline_launch.rs:3474-3519` (with `apply_resume_advance` at :2367-2373, `crosses_boundary` at :3395 and `resume_advance` at :3648-3665); `OPERATIONS.md:944`

**Issue:** The setup is a run halted by its own `--until` cap or by a pause at a transition,
followed by `devflow resume --agent <other>`. That resume does the following:

1. It passes the pre-check (:3369-3382).
2. It commits the advance and its `transition` through `commit_resume_advance` (:3474-3476),
   because `agent` is `Some`, so the utilization branch is skipped.
3. It is refused by the second check inside `hand_off_agent` (:3510-3518). 55-14 now records the
   timeout for that refusal and documents the result in the OPERATIONS.md `during` cell: "the
   advance and its `transition` then stay".

The state left behind has these fields:

- `stage` is the new stage.
- `stop_until` is `None`, because `apply_resume_advance` spends a fired cap.
- `until_halt_target` is `None`, because `enter_stage` clears it.
- `stopped` is still `true`.
- `stop_reason` still names the halt of the previous stage. For example, a run halted by
  `--until plan` keeps "stopped after plan completed (--until plan)" while it now sits at Code.

The capture is still in place, because `archive_prior_capture` runs only after `resume_loaded`
returns `Ok` (:2840-2868).

A later plain `devflow resume` then gets two things wrong:

- **It skips the utilization routing (D-08).** `resume_advance` returns `None`: `until_cap_fired`
  needs `stop_until == Some(stage)`, and a pause halt's target is now `None`.
  `paused_at_a_loop_back_to_code` is false, because the target is not Code. So
  `crosses_boundary` is false and the advanced stage launches on the run's agent, even when the
  previous stage's capture read at or above `rotate_at_utilization`. That is the same D-08 gap
  WR-01 closed for the loop-back pause, now reached through a state the docs present as
  intended.
- **It misreports the stop.** For the cap case, `until_cap_fired` is false, so `devflow wait`
  (wait.rs:664-690) classifies the run as "stopped by a failure (stopped after plan completed
  (--until plan))" and exits 1, at stage Code. The run did not fail. It waits on a resume.

The two-step sequence existed before 55-14. 55-14 touched this exact refusal arm and wrote the
leftover state into the OPERATIONS.md contract without covering it with a test. Every new test
uses `save_stopped_code_run`, a run that does not advance, and no test drives an advancing
resume that is refused at the second check.

**Fix:** Pick one of these and pin it with a test that halts on `--until plan` with a 0.95
capture and a hung-on-second-check `--agent pi`, then runs a plain resume:

- **Recommended: do not leave an advance behind on a refused handoff.** Pass the advance into
  `hand_off_agent` the way the utilization walk already does, so the advance and the switch are
  one commit and a refusal writes nothing:

  ```rust
  // resume_loaded: when handoff_to is Some, do not commit the advance separately
  } else if let Some((from, to)) = advance.filter(|_| handoff_to.is_none()) {
      commit_resume_advance(project_root, &mut state, from, to)?;
  }
  if let Some(requested) = handoff_to {
      let handed = hand_off_agent(
          project_root, &mut state, requested, handoff_reason,
          HandoffExtras { rearm: rearm.clone(), advance, ..HandoffExtras::default() },
          &mut report,
      );
      // ...
  }
  ```

  This makes the `during` cell's exception unnecessary. Drop it from OPERATIONS.md:944.
- **Or keep the advance but make the leftover state honest.** In the same commit, rewrite
  `stop_reason` to name a refused handoff at the new stage, and record that the boundary is still
  unrouted, so the next plain resume routes as an advancing one would.

## Info

### IN-07: The loop-back resume never clears `until_halt_target = Some(Code)`, so the predicate depends on every future halt writer overwriting it

**File:** `crates/devflow-cli/src/pipeline_launch.rs:3551-3593`; `crates/devflow-core/src/state.rs:200-212`

**Issue:** An advancing resume uses up the target through `enter_stage`, which matches the field
doc's first paragraph: "clears it as it enters the stage, so no later resume reuses it". The
loop-back resume runs no `enter_stage`, and its final commit does not clear the target. So a
running Code pass carries `until_halt_target = Some(Code)` until the next stage entry or halt.

It is harmless today, because all three pause and cap halt writers rewrite the field:
pipeline_gate.rs:97, :170 and :689. The new paragraph in state.rs admits the value "then stays".
But the correctness of `paused_at_a_loop_back_to_code` now depends on any future halt writer that
sets a pause reason also rewriting this field. Otherwise a same-stage halt at Code would inherit
the stale Code target, and its resume would route mid-stage, against D-08.

**Fix:** In `resume_loaded`'s final commit, clear the target when this resume was the loop-back
resume, for example
`if paused_at_a_loop_back_to_code(s) { s.until_halt_target = None; }` before `s.stopped = false`.
Then update the state.rs paragraph so the value is used up by the resume that reads it.

### IN-08: The `agent_handoff` row's `utilization` wording misdescribes the loop-back resume and makes "whose reading" ambiguous

**File:** `OPERATIONS.md:942`

**Issue:** The new cell text reads: "`utilization` for a move at a stage boundary or a loop-back to
Code, or at a resume that launches the stage a stop held back whose reading reached
`rotate_at_utilization`". It has two problems:

- **It misdescribes the loop-back resume.** For that resume the stop did not hold Code back. The
  halt had already entered Code (pipeline_gate.rs:659, :689), and the resume relaunches Code.
- **"Whose reading" has no clear antecedent.** It now attaches to "a stop" or "the stage" rather
  than to the move, so it is unclear which reading must reach the threshold.

**Fix:** Reword it, for example: "`utilization` when the finished stage's reading reached
`rotate_at_utilization` at a stage boundary, a loop-back to Code, or a resume without `--agent`
that advances or relaunches Code after a pause at a loop-back to Code".

---

_Reviewed: 2026-12-16T22:20:06Z_
_Reviewer: Claude (gsd-code-reviewer)_
_Depth: deep_
