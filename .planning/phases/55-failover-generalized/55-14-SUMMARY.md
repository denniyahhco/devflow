---
phase: 55-failover-generalized
plan: 14
subsystem: failover
tags: [rust, resume, utilization-routing, health-check, events, gap-closure]

requires:
  - phase: 55-failover-generalized
    provides: "55-08 agent_health_check_timed_out and the rotation walk; 55-10 pause halts; 55-11 utilization routing at a boundary and an advancing resume; 55-12 OPERATIONS.md rotation docs"
provides:
  - "refuse_resume_handoff: both `devflow resume --agent <other>` refusal branches record agent_health_check_timed_out (during resume) for a timed-out probe"
  - "paused_at_a_loop_back_to_code and the widened resume_loaded routing: a resume after a pause at any loop-back to Code routes the Code fix pass on utilization"
  - "prepare_loop_back_to_code's pause halt records until_halt_target Some(Code); resume_advance ignores a pause target equal to the halted stage"
  - "OPERATIONS.md: during: resume names devflow resume --agent (doc_check-pinned); routing text names the loop-back resume"
affects: [55-verification, 55-validation, failover, resume]

actuals:
  tokens: 15277
  tasks: 3
  commits: 6
plan_head_before: 5d5b5f2834f62cc4686ee391c7a5af8228255cc4
plan_head_after: eea7e27dbf83feefe1d29166c553199a1b619b00

tech-stack:
  added: []
  patterns:
    - "A pause halt's until_halt_target equal to the halted stage means 'advance nowhere, new pass'; None means a same-stage relaunch"
    - "One helper turns a refused resume --agent handoff into its error and records the timeout event, so both branches cannot drift"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/pipeline_launch.rs
    - crates/devflow-cli/src/pipeline_gate.rs
    - crates/devflow-core/src/state.rs
    - crates/devflow-core/src/doc_check.rs
    - OPERATIONS.md

key-decisions:
  - "The loop-back pause halt records Code as its target (no new field, operator decision 2026-12-16); pause_before_relaunch keeps None, which is what keeps a same-stage resume unrouted"
  - "resume_advance filters a pause target equal to state.stage, so the loop-back resume never runs enter_stage(Code, Code), which would drop the fix pass and record a false transition"
  - "agent_health_check_timed_out for resume --agent is keyed on agents::health_check_timed_out(refusal.reason()), so an unhealthy (not hung) target records nothing"

patterns-established:
  - "Failing controls by temporary mutation: weaken the guard, run the named control, restore from a scratch copy"

requirements-completed: [FAIL-02, FAIL-01]

coverage:
  - id: D1
    description: "A hung `devflow resume --agent <other>` target writes exactly one agent_health_check_timed_out (during resume) at the pre-check and at the check inside hand_off_agent; an unhealthy target writes none; the state file is unchanged"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_agent_with_a_hung_target_emits_the_timeout_event"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_resume_agent_target_hung_at_its_handoff_check_emits_the_timeout_event"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::an_unhealthy_resume_agent_target_emits_no_timeout_event"
        status: pass
    human_judgment: false
  - id: D2
    description: "A resume without --agent after a pause at a loop-back to Code (after Validate, or after a gate answer's fix pass at a Code gate) routes the Code fix pass to the next member at or above rotate_at_utilization, keeping the fix, with one utilization agent_handoff and no transition; below the threshold and after a same-stage pause it stays; with every member refused it is refused before any write"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_resume_after_a_loop_back_pause_routes_code_on_utilization"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_resume_after_a_code_gate_loop_back_pause_routes_code_on_utilization"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_loop_back_pause_resume_below_the_threshold_stays"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_same_stage_pause_resume_never_routes_on_utilization"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_loop_back_pause_resume_with_every_member_refused_changes_nothing"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_after_a_loop_back_pause_relaunches_code_with_its_fix"
        status: pass
    human_judgment: false
  - id: D3
    description: "OPERATIONS.md names devflow resume --agent in the agent_health_check_timed_out row (doc_check pin) and the loop-back resume in the routing paragraph, the resume row and the agent_handoff row"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/doc_check.rs#doc_check::operations_md_documents_the_fallback_agent_and_its_events"
        status: pass
    human_judgment: true
    rationale: "doc_check pins only the timeout row's `devflow resume --agent`; whether the three routing sentences read correctly to an operator is a prose judgment"

duration: 33min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 14: Resume Gap Closure Summary

**A resume after a pause at any loop-back to Code now routes the Code fix pass on utilization (the halt records Code as its target, with no new field), and both `devflow resume --agent` refusal branches record `agent_health_check_timed_out` for a hung target.**

## Performance

- **Duration:** 33 min
- **Started:** 2026-12-16T19:14:38Z
- **Completed:** 2026-12-16T19:47:14Z
- **Tasks:** 3
- **Files modified:** 5

## Accomplishments

- Gap 2 (D-17, #287, review WR-03): `refuse_resume_handoff` is now the only place a refused `resume --agent` handoff becomes an error. When the probe timed out it first writes `agent_health_check_timed_out` with `stage`, `agent` and `during: resume`. The pre-check passes `judged.stage`; the `HandoffOutcome::Refused` arm passes `state.stage`.
- Gap 1 (FAIL-02, D-08, review WR-01):
  - `prepare_loop_back_to_code`'s pause halt writes `until_halt_target = Some(Code)`.
  - `resume_advance` drops a pause target equal to the halted stage.
  - `paused_at_a_loop_back_to_code` checks `pause_fired`, stage Code and target Code.
  - `resume_loaded` routes on `advance.is_some() || paused_at_a_loop_back_to_code(&state)` and passes `advance` through `HandoffExtras` as an `Option`.
  - `RotationWalk::Empty` commits an advance only when there is one.
- Docs:
  - `State::until_halt_target` doc (doc comment only).
  - OPERATIONS.md: the `during: resume` text, the Routing on utilization paragraph, the `devflow resume` row and the `agent_handoff` row.
  - A `FALLBACK_ROW_FRAGMENTS` pin on the timeout row.

## Task Commits

1. **Task 1 (tracer): hung `--agent` target at the pre-check is recorded and documented**
   - RED `0067992` (test). GREEN `1602f07` (feat).
2. **Task 2: the check inside hand_off_agent records a timeout too; non-timeout records none**
   - RED `29e5a57` (test). GREEN `cbeca79` (feat).
3. **Task 3: a resume after a pause at a loop-back to Code routes the fix pass**
   - RED `badca2e` (test). GREEN `eea7e27` (feat).

**Plan metadata:** recorded in the docs commit that carries this file.

## TDD RED evidence

The RED evidence is nextest JUnit from a `--config-file` copy of `.config/nextest.toml` with a `red` profile. Each record was classified by `gsd_run check tdd-red-evidence`. The records are under `.gsd/tdd-evidence/55-14/` (ignored).

- **Task 1 RED (`0067992`):** both returned `RED_EVIDENCE_OK target_test_failed`.
  - `resume_agent_with_a_hung_target_emits_the_timeout_event` failed at `one timeout event: []` (left 0, right 1), after its two error-text assertions passed. That is the planned assertion.
  - `doc_check::operations_md_documents_the_fallback_agent_and_its_events` failed after its planted controls passed. The finding was: the row starting "| `agent_health_check_timed_out`" lacks "devflow resume --agent".
- **Task 2 RED (`29e5a57`):** `a_resume_agent_target_hung_at_its_handoff_check_emits_the_timeout_event` failed at `one timeout event: []`, `RED_EVIDENCE_OK`. The control `an_unhealthy_resume_agent_target_emits_no_timeout_event` passed, as a control should.
- **Task 3 RED (`badca2e`):** 7 of 8 failed, each `RED_EVIDENCE_OK target_test_failed`:
  - The four new loop-back tests (routes, Code-gate routes, below-threshold, all-refused) failed at the fixture premise: "the loop-back halt records Code as its target", left `None`, right `Some(Code)`. The plan names this premise as the RED reason.
  - The two halt-shape tests failed on `until_halt_target` `None` against `Some(Code)`.
  - `resume_after_a_loop_back_pause_relaunches_code_with_its_fix`, with its fixture now carrying the Code target, failed on `code_fix` `None` against `Some(StaleReverify)`. This is the predicted `enter_stage(Code, Code)` drop.
  - The same-stage control `a_same_stage_pause_resume_never_routes_on_utilization` passed at HEAD.

## Failing controls (by temporary mutation, then restored)

- With the `health_check_timed_out` guard in `refuse_resume_handoff` forced true, `an_unhealthy_resume_agent_target_emits_no_timeout_event` failed: "an unhealthy target is not recorded as hung".
- With `paused_at_a_loop_back_to_code` reduced to `pause_fired && stage == Code` (WR-01's sketch), `a_same_stage_pause_resume_never_routes_on_utilization` failed: "a same-stage resume does not route". `resume_after_a_relaunch_pause_relaunches_the_stage_with_its_note` still passed.
- With `pause_before_relaunch`'s `s.until_halt_target = None;` removed, the same control failed at its premise: "the same-stage halt records no target".

## Verification

- Every `<automated>` chain passed, and each command printed `1 test run: 1 passed`. That covers Task 1's 3 tests, Task 2's 3 tests and Task 3's 18 tests.
- `scripts/check.sh all` **exit 0** in 11m43s:
  - `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings` passed.
  - `cargo nextest run --workspace --retries 0`: 3507 tests run, 3507 passed, 58 skipped.
  - `cargo test --workspace --doc` passed.
- The run includes the plan's verification set:
  - the whole `devflow` binary;
  - `failover_e2e` and `runner_e2e`, including `a_pause_from_a_second_process_mid_stage_halts_after_that_stage`;
  - `doc_check::source_devflow_env_vars_and_subcommands_are_documented`;
  - `resume_writes_no_stdout_line_before_its_follow`;
  - `pipeline_gate::tests::a_halt_and_resume_into_validate_keep_the_mark`;
  - `resume_after_a_pause_launches_the_next_stage`;
  - the three `a_pause_after_*_halts_before_the_relaunch` tests.
- No `crates/devflow-core` `pub` item changed: `state.rs` gained `///` lines only (checked with `git diff -U0`), and `doc_check.rs` is `#[cfg(test)]`. So no semver-checks run was needed.
- Acceptance greps:
  - `fn refuse_resume_handoff(`: 1.
  - `Err(refuse_resume_handoff(` in `resume_loaded`'s non-comment lines: 2.
  - In pipeline_gate.rs: `s.until_halt_target = Some(Stage::Code);` 1 and `s.until_halt_target = None;` 1.
  - `fn paused_at_a_loop_back_to_code(`: 1.
  - In `resume_loaded`: `walk_rotation(` 1, `HandoffReason::Utilization` 1, `route_on_utilization(` 0.
  - OPERATIONS.md lines with `loop-back to Code`: 3.

## Files Created/Modified

- `crates/devflow-cli/src/pipeline_launch.rs`:
  - New functions: `refuse_resume_handoff` and `paused_at_a_loop_back_to_code`.
  - Changed: `resume_advance`'s pause branch and `resume_loaded`'s two `--agent` refusal branches and utilization routing.
  - Tests: 8 new tests, 2 stubs (`PI_READY_ONCE_THEN_HUNG_STUB`, `PI_NOT_READY_STUB`), fixtures `a_run_with_a_pause_pending_at` and `halt_at_a_loop_back_pause`, and 2 updated loop-back tests.
- `crates/devflow-cli/src/pipeline_gate.rs`: the loop-back pause halt's Code target, and the docs on `prepare_loop_back_to_code` and `pause_before_relaunch`. The loop-back pause test now asserts `Some(Code)`.
- `crates/devflow-core/src/state.rs`: `until_halt_target` doc comment only.
- `crates/devflow-core/src/doc_check.rs`: a `FALLBACK_ROW_FRAGMENTS` pin for the timeout row.
- `OPERATIONS.md`: the `during: resume` text, the Routing on utilization paragraph, the `devflow resume` row and the `agent_handoff` row.

## Decisions Made

None beyond the plan. The plan's operator decisions of 2026-12-16 were applied as written:
- no new field;
- every loop-back to Code routes;
- the pre-check-then-commit order on an advancing `--agent` resume is unchanged.

## Deviations from Plan

None in behaviour or scope. Three small test-helper additions, beyond the two fixtures the plan named, to avoid repeating assertions:
- `stale_reverify_report()`, the report the plan cites at 5670-5674, as a function;
- `assert_loop_back_resume_routed`, shared by the Validate and Code-gate routed tests;
- `the_archived_capture`.

`a_run_with_a_pause_pending_at` also creates the capture directory before it writes the exit-code file.

**Total deviations:** 0 auto-fixed.
**Impact on plan:** none.

## Issues Encountered

None.

## Known Stubs

None. The stub scan over the plan's diff found no TODO, FIXME or placeholder text.

## Not changed (carried forward as the plan states)

- On an advancing `resume --agent <other>`, a refusal at the check inside `hand_off_agent` keeps the advance and its `transition`. The pre-check-then-commit order is unchanged; OPERATIONS.md now says so.
- An operator's `resume --agent <other>` refusal still writes no `agent_handoff_refused`, and a non-timeout refusal writes no event. This stays as a human check under the 55-08 FAIL-01 transparency prohibition.
- The gaps-Plan-gate loop-back (paused after Plan) has no routed test of its own. `paused_at_a_loop_back_to_code` does not read which stage completed.
- VALIDATION.md rows B1 and B2 are left for the re-audit after re-verification, as the plan directs.

## User Setup Required

None.

## Next Phase Readiness

Both 55-VERIFICATION.md gaps have code, tests and docs: truth 2 (D-08) and truth 9 (D-17). Phase 55 is ready for re-verification.

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED

- All five modified files exist.
- All six task commits (`0067992`, `1602f07`, `29e5a57`, `cbeca79`, `badca2e`, `eea7e27`) are ancestors of HEAD.
- `git rev-list --count 5d5b5f2..eea7e27` = 6.
