---
phase: 55-failover-generalized
plan: 10
subsystem: failover
status: complete
tags: [rust, failover, canary, resume, handoff, e2e, FAIL-06, FAIL-03, "999.194"]

requires:
  - phase: 55-06
    provides: "HandoffCause::CanaryRefused, HandoffReason::cause, hand_off_agent writes handoff_note"
  - phase: 55-08
    provides: "failover_e2e rig (CODEX_TO_A_FAILED_CLAUDE_CANARY, answer_the_failed_canary_gate), rotation walk"
  - phase: 55-01
    provides: "hand_off_agent's reason-independent removal of `to` from fallback_agents (Q4)"
provides:
  - "resume_loaded's three --agent cases (D-16): none refuses a recorded canary refusal, <same> clears it in the resume's commit, <other> hands off"
  - "event canary_cleared_by_resume {stage, agent}"
  - "fn same_agent_resume_note(agent, cleared) -> String (private) and its two stderr lines"
  - "HandoffReason::ResumeAfterCanaryRefusal (private): wire string `resume --agent`, cause CanaryRefused"
  - "e2e: a second canary refusal for the same agent ends at a gate"
affects: [55-12 docs (canary_cleared_by_resume, resume --agent <same>), commands::resume_verb wording]

actuals:
  tokens: 5746
  tasks: 2
  commits: 3
plan_head_before: d6616fc158c2e6055c2d11685ae85d2acdc89325
plan_head_after: b1449e068c6f2f97c51784812813311de37ee09e

tech-stack:
  added: []
  patterns:
    - "A canary clear happens only inside an operator's resume, in the resume's own commit; a re-run canary that refuses records the refusal again, so nothing loops"
    - "A handoff reason may share its wire string with another and differ only in the cause its note carries"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/pipeline_launch.rs
    - crates/devflow-cli/tests/failover_e2e.rs

key-decisions:
  - "refuse_recorded_canary_for_resume returns Ok for any --agent; only a resume without --agent is refused by a recorded refusal (D-16)"
  - "rerun_canary and the handoff reason are judged on the stage the resume launches (the `judged` copy) before any write"
  - "resume --agent <other> after a canary refusal uses HandoffReason::ResumeAfterCanaryRefusal: wire string stays `resume --agent`, cause CanaryRefused, no fallback_spent push"
  - "The same-agent relaunch in the unit test is counted as one launched runner unit, because resume launches through the runner child, never an in-process launch_stage"

patterns-established:
  - "A planted mutation proves the no-agent refusal control can fail: refuse_recorded_canary_for_resume forced to Ok makes resume_without_an_agent_still_refuses_a_refused_canary fail at its expect_err"

requirements-completed: [FAIL-06, FAIL-03]

coverage:
  - id: D1
    description: "resume --agent claude on a recorded refused canary clears it in the resume's commit, emits one canary_cleared_by_resume naming claude and code, hands nothing off, and relaunches once"
    requirement: FAIL-06
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_with_the_same_agent_reruns_a_refused_canary_once"
        status: pass
    human_judgment: false
  - id: D2
    description: "Control: a plain resume still refuses a recorded canary refusal with the existing text naming `--agent <other>`, and writes nothing"
    requirement: FAIL-06
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_without_an_agent_still_refuses_a_refused_canary"
        status: pass
    human_judgment: false
  - id: D3
    description: "resume --agent claude with no recorded refusal says nothing changed and is otherwise a plain resume (canary, rotation and agent kept; no clear, no handoff)"
    requirement: FAIL-06
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_with_the_same_agent_and_no_refusal_says_nothing_changed"
        status: pass
    human_judgment: false
  - id: D4
    description: "resume --agent codex after a canary refusal writes HandoffNote(claude, CanaryRefused), drops codex from the rotation, leaves fallback_spent unchanged, emits reason `resume --agent`, and the codex prompt ends with the canary block"
    requirement: FAIL-03
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_agent_after_a_canary_refusal_carries_the_canary_cause"
        status: pass
    human_judgment: false
  - id: D5
    description: "End to end: after a stop, resume --agent claude says it cleared the refusal, the re-run canary refuses again, the run waits at the Code gate, and nothing launches again"
    requirement: FAIL-06
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/failover_e2e.rs#a_second_canary_refusal_for_the_same_agent_ends_at_a_gate"
        status: pass
    human_judgment: false
  - id: D6
    description: "The operator-facing wording of the two same-agent stderr lines"
    requirement: FAIL-06
    verification: []
    human_judgment: true
    rationale: "Plan assumption (edge probe, left unresolved): the wording is judged at review, not by a test; the tests pin the text, not whether it reads well"

duration: 11min
completed: 2026-12-16
---

# Phase 55 Plan 10: resume --agent on a refused delivery canary Summary

**`devflow resume --agent <same>` now clears a refused delivery canary in the resume's own commit, records `canary_cleared_by_resume`, says so on stderr and relaunches once, so the canary runs again. A plain `resume` still refuses. `resume --agent <other>` after a refusal hands off with the `CanaryRefused` cause in the new agent's prompt. If the re-run canary refuses again, the run waits at a gate, proven end to end.**

## Performance

- **Duration:** 11 min
- **Started:** 2026-12-16T12:14:41Z
- **Completed:** 2026-12-16T12:25:53Z
- **Tasks:** 2
- **Files modified:** 2

## Accomplishments

- `refuse_recorded_canary_for_resume` now refuses only a resume without `--agent`. Its refusal text is unchanged.
- `resume_loaded` computes `rerun_canary` (same agent and a recorded refusal) and the handoff reason before any write, both on the `judged` copy. The final commit sets `canary = None` when `rerun_canary` holds. After that commit the resume emits `canary_cleared_by_resume {stage, agent}` and prints `same_agent_resume_note(agent, cleared)`, for a same-agent resume only.
- `HandoffReason::ResumeAfterCanaryRefusal` has the wire string `resume --agent`, so the OPERATIONS events table and doc_check still hold, and the cause `CanaryRefused`. Like `ResumeAgent`, it does not push onto `fallback_spent`. Plan 55-01's reason-independent removal drops the handoff target from the rotation; the test checks that.
- A second refusal needed no new code. The re-run canary records `Absent` again, `canary_gate` refuses the launch, and the runner's failed first step opens the never-silent Code gate. The e2e test proves there is no loop.

## Task Commits

1. **Task 1: resume's three --agent cases and the canary-refusal cause**: `ebb7bed` (test, RED), `1368ba1` (feat, GREEN)
2. **Task 2: a second canary refusal for the same agent ends at a gate (e2e)**: `b1449e0` (test)

**Plan metadata:** recorded in the docs commit that carries this SUMMARY.

## TDD Gate Compliance

RED evidence is nextest JUnit, written by a `--config-file` copy of `.config/nextest.toml` with a `red` profile. Each record was classified by `gsd_run check tdd-red-evidence`. The records are under `.gsd/tdd-evidence/55-10/` (ignored).

- **Task 1 RED**, one run of all four tests, exit 100: 1 passed, 3 failed. Each record returned `RED_EVIDENCE_OK` on its planned assertion:
  - `resume_with_the_same_agent_reruns_a_refused_canary_once` failed at `assert!(result.is_ok(), …)`. The resume was refused with `resume refused: the delivery canary recorded for this run refuses claude at the code stage …`.
  - `resume_with_the_same_agent_and_no_refusal_says_nothing_changed` failed at the note equality (left `""`, the RED scaffold).
  - `resume_agent_after_a_canary_refusal_carries_the_canary_cause` failed at the handoff note: left `HandoffNote { from: Claude, cause: OperatorResume }`, right `… CanaryRefused`.
  - `resume_without_an_agent_still_refuses_a_refused_canary` passed. It is the control, and it describes behaviour that already existed.
  - The RED commit carries one piece of scaffolding: a `same_agent_resume_note` stub that returns `String::new()`. `1368ba1` replaced it.
- **Control that can fail:** I forced `refuse_recorded_canary_for_resume` to always return `Ok` and ran the control. It failed at `expect_err("a plain resume is refused")`, because the resume launched. The file was then restored and its sha256 matched GREEN.
- **Task 2 RED:** Task 1's GREEN commit already contains the behaviour, so the e2e test would pass at HEAD. To get RED, I put the pre-GREEN `pipeline_launch.rs` (from `ebb7bed`) into the working tree and ran the e2e test once. It failed on its planned assertion, the stderr line, because `resume --agent claude` was refused. That record returned `RED_EVIDENCE_OK`. I then restored the file and checked its sha256 against GREEN. Task 2 has a test commit and no feat commit of its own; its GREEN is `1368ba1`.
- Gate check: `test(55-10)` `ebb7bed` precedes `feat(55-10)` `1368ba1`. No REFACTOR commit was needed.

## Files Created/Modified

- `crates/devflow-cli/src/pipeline_launch.rs`:
  - `HandoffReason::ResumeAfterCanaryRefusal`
  - `same_agent_resume_note`
  - the `refuse_recorded_canary_for_resume` change
  - the three-way split, clear, event and note in `resume_loaded`
  - a fixture, `save_stopped_code_run_with_a_refused_canary`
  - four tests
- `crates/devflow-cli/tests/failover_e2e.rs`: `a_second_canary_refusal_for_the_same_agent_ends_at_a_gate`

## Verification

- Task 1 `<automated>`: the plan's chained command exited 0, and each of the four commands showed `1 test run: 1 passed`.
- Task 2 `<automated>`: exit 0, `1 test run: 1 passed`.
- Plan `<verification>`:
  - `cargo nextest run -p devflow --bin devflow --no-fail-fast`: 1161 passed, 3 skipped. This ran at `1368ba1`. Task 2 changed only `tests/failover_e2e.rs`.
  - `cargo nextest run -p devflow --test failover_e2e --no-fail-fast`: 18 passed, 1 skipped.
  - `scripts/check.sh clippy`: OK.
- Also run: the `doc_check::` tests in `devflow-core`, 22 passed, and `cargo fmt --check -p devflow`, clean. This plan adds no environment-variable read and no `Command` variant.
- Acceptance greps: `fn same_agent_resume_note(` is at pipeline_launch.rs:3361, and `"canary_cleared_by_resume"` is emitted at :3209. `HandoffReason::ResumeAfterCanaryRefusal.as_wire_str() == "resume --agent"` is asserted in the D4 test.
- Not run: `scripts/check.sh all`, the container parity check and semver-checks. `devflow-core` did not change.

## Decisions Made

- Any `--agent` passes the recorded-canary refusal check. The same-agent case clears the refusal; the other-agent case hands off, and the handoff clears it as before.
- The clear is in the resume's final commit, after every refusal. A refused resume still writes nothing.
- The cause is chosen from the `judged` state's recorded refusal, so a resume that advances a stage judges the stage it launches.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] The same-agent relaunch is counted by launched runner units, not `LAUNCH_PROBE`**
- **Found during:** Task 1, while designing `resume_with_the_same_agent_reruns_a_refused_canary_once`
- **Issue:** `LAUNCH_PROBE` is a thread-local that records in-process `launch_stage` calls. `resume_with_fallback` launches no stage in process. It starts the runner unit, and in tests the service double runs that unit as a child process. A probe in the test's process records nothing.
- **Fix:** The test asserts `crate::service::double::launched_units().len() == 1`, which is the single relaunch the resume makes. The e2e test (D5) proves that this relaunch runs the canary again, from the claude stub's log: `["canary", "canary"]`.
- **Files modified:** crates/devflow-cli/src/pipeline_launch.rs (test only)
- **Committed in:** ebb7bed

**2. [Rule 3 - Blocking] Task 2's RED was run against the pre-GREEN production file**
- **Found during:** Task 2
- **Issue:** Task 1's GREEN already implements the behaviour the e2e test checks, so a RED run at HEAD would have passed unexpectedly.
- **Fix:** I ran RED once with `pipeline_launch.rs` from `ebb7bed` in the working tree, then restored the file and checked its sha256. Nothing from that state was committed.
- **Committed in:** b1449e0 (the test)

**3. The operator stops the run through the gate's retry answer**
- **Found during:** Task 2
- **Issue:** The plan says to build on the stop-then-resume steps of `after_the_refused_relaunch_status_and_resume_lead_to_another_agent`. In that test the run is stopped by `gate approve` on the failed-canary gate, which ends the run stopped and naming the way on, not by `devflow stop`.
- **Fix:** I reused `answer_the_failed_canary_gate(&rig, &["approve"])` and its `assert_the_relaunch_was_refused_loudly`. The test then waits for `status` to name the way on, which means the supervisor has ended, and runs `resume --agent claude`.
- **Committed in:** b1449e0

---

**Total deviations:** 3. Two were blocking issues fixed under Rule 3; the third reuses an existing test step.
**Impact on plan:** Each one keeps the plan's intent. No scope creep.

## Issues Encountered

None.

## Follow-ups (not in this plan's files)

- `commands::resume_verb`'s doc comment still says "only a handoff clears that canary". The plain-resume refusal text and `status` still name only `--agent <other>`. Plan 55-12, which documents `resume --agent <same>` and `canary_cleared_by_resume`, should decide whether the refusal should also name `--agent <same>`. Wording is the operator's call.

## User Setup Required

None. No external service configuration is required.

## Next Phase Readiness

- Plan 55-12 can document `canary_cleared_by_resume` (payload `stage`, `agent`) and the two stderr lines.
- Unverified, by design: whether the operator-facing wording reads well (D6, human judgment).

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED

- All three task commits (ebb7bed, 1368ba1, b1449e0) are ancestors of HEAD, and both modified files exist.
