---
phase: 55-failover-generalized
plan: 11
subsystem: failover
status: complete
tags: [rust, failover, utilization, rotation, resume, handoff, FAIL-02]

requires:
  - phase: 55-09
    provides: "agent_result::stage_utilization, config::rotate_at_utilization (refuses a value outside (0,1))"
  - phase: 55-08
    provides: "fail_over_on_rate_limit's rotation walk, agent_handoff_refused, agent_health_check_timed_out during handoff, rotation_exhausted_clause"
  - phase: 55-06
    provides: "HandoffReason::cause, hand_off_agent writes handoff_note"
  - phase: 55-10
    provides: "resume_loaded's judged copy and the three --agent cases"
provides:
  - "HandoffReason::Utilization (wire string `utilization`, cause HandoffCause::Utilization); agent_handoff payload keys `utilization` and `threshold` on that reason"
  - "pub(crate) fn walk_rotation(..) -> Result<RotationWalk, CliError> and enum RotationWalk { HandedOff, AllRefused, Empty }, shared by the denial walk and both utilization walks"
  - "pub(crate) fn utilization_trigger(project_root, state, phase, threshold) -> Option<f64> (Claude-only)"
  - "pub(crate) fn route_on_utilization(..) -> Result<UtilizationRoute, CliError> and enum UtilizationRoute { Stay, HandedOff, AllRefused }, called at a transition and at the Validate->Code loop-back"
  - "pub(crate) fn handle_utilization_exhausted(..) in pipeline_outcomes.rs: the plain blocking gate with no timer"
  - "struct HandoffExtras { rearm, telemetry, advance }, struct HandoffTelemetry, fn apply_resume_advance, fn commit_resume_advance (pipeline_launch.rs, private or pub(crate))"
  - "Event utilization_check_skipped {stage, reason}"
  - "start and resume refuse an unreadable rotate_at_utilization before any write"
affects: [55-12 docs (utilization_check_skipped, agent_handoff reason utilization with utilization/threshold, the resume-time refusal text, the plain utilization gate)]

actuals:
  tokens: 19406
  tasks: 3
  commits: 6
plan_head_before: f8443c8d5b5e6fc1711a9754675720e081fbb48e
plan_head_after: bc0801916296ee4206f4abf30f9b22806c738626

tech-stack:
  added: []
  patterns:
    - "One rotation walk (walk_rotation) serves a denial, a boundary's utilization check and a resume's utilization check; each member is checked once, inside hand_off_agent, right before its own commit"
    - "A resume's advance rides the handoff's commit through HandoffExtras.advance, so the run is never left advanced but not handed off"
    - "A config value a boundary cannot read is a warning and an event there, and a refusal at start and resume"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/pipeline_launch.rs
    - crates/devflow-cli/src/pipeline_gate.rs
    - crates/devflow-cli/src/pipeline_outcomes.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/test_support.rs

key-decisions:
  - "Routing is keyed on the stage actually launching: transition's Boundary::Entered arm, the loop-back, and a resume only when resume_advance is Some and no --agent was given"
  - "utilization_trigger returns None unless the run is on Claude, so a capture another agent left never routes (T-55-24)"
  - "At the loop-back a utilization handoff drops the Claude prompt override and lets the new driver render the persisted intent (T-55-25)"
  - "A resume's utilization members are the --fallback-agent list when given, else the saved rotation; the re-arm, the advance, the spend and the switch are one commit"
  - "Every member refused at a resume refuses the resume with nothing written (operator-confirmed 2026-12-15); at a boundary the run waits at a plain gate with no timer"
  - "A bad rotate_at_utilization refuses start (before dry_run) and resume (before any write); at a boundary it only warns and emits utilization_check_skipped"

patterns-established:
  - "Mutation controls for each Task 3 guard: routing on any resume, a pre-check before the walk, the saved rotation instead of the re-arm, and the advance left out of the handoff commit each fail their named test for the intended reason"

requirements-completed: [FAIL-02]

coverage:
  - id: D1
    description: "Utilization over the threshold at a transition hands the next stage to the next unused member, with agent_handoff reason utilization, the reading and the threshold"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::utilization_over_the_threshold_hands_the_next_stage_to_the_next_member"
        status: pass
    human_judgment: false
  - id: D2
    description: "Control: utilization below the threshold keeps the agent"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::utilization_below_the_threshold_keeps_the_agent"
        status: pass
    human_judgment: false
  - id: D3
    description: "Edge: utilization exactly at the threshold routes"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::utilization_exactly_at_the_threshold_routes"
        status: pass
    human_judgment: false
  - id: D4
    description: "No threshold, an empty rotation, or a capture left by another agent never routes"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::no_threshold_configured_never_routes_on_utilization"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::utilization_with_an_empty_rotation_continues_on_the_agent"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::a_capture_left_by_another_agent_never_routes"
        status: pass
    human_judgment: false
  - id: D5
    description: "Every member refused at a boundary waits at a plain gate with no timer, the capture archived under the finished stage's label first, every resume command naming --agent"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::utilization_with_every_member_refused_waits_at_a_plain_gate"
        status: pass
    human_judgment: false
  - id: D6
    description: "A utilization handoff at the Validate->Code loop-back renders the new driver's prompt"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::a_utilization_handoff_at_the_loop_back_renders_the_new_drivers_prompt"
        status: pass
    human_judgment: false
  - id: D7
    description: "A resume without --agent that advances routes on utilization; the advance and the handoff are one write and each member is checked once; a same-stage resume and a resume with --agent never route"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_routes_on_utilization_when_no_agent_is_given"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_same_stage_resume_never_routes_on_utilization"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_utilization_handoff_on_resume_advances_and_hands_off_in_one_write"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_with_an_agent_does_not_route_on_utilization"
        status: pass
    human_judgment: false
  - id: D8
    description: "A re-arming resume routes on the new rotation in one commit and its notice never names the agent it handed to"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_rearming_resume_routes_on_the_new_rotation_in_one_commit"
        status: pass
    human_judgment: false
  - id: D9
    description: "Every member refused at a resume refuses it before any write"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_resume_whose_every_member_is_refused_is_refused_before_any_write"
        status: pass
    human_judgment: false
  - id: D10
    description: "A bad rotate_at_utilization refuses start and resume with the key named and nothing written"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_bad_rotation_threshold_refuses_resume"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::a_bad_rotation_threshold_refuses_start"
        status: pass
    human_judgment: false
  - id: D11
    description: "Operator-facing wording of the plain utilization gate and the resume-time refusal"
    requirement: FAIL-02
    verification: []
    human_judgment: true

duration: 27min
completed: 2026-12-16
---

# Phase 55 Plan 11: Route the next stage on utilization Summary

**When the finished stage's Claude capture reaches `rotate_at_utilization`, the next stage launches on the next unused rotation member before any denial. This happens at a transition, at the Validate->Code loop-back, and at an advancing resume, where the advance, the re-arm and the handoff are one commit.**

## Performance

- **Duration:** 27 min
- **Started:** 2026-12-16T12:38:54Z
- **Completed:** 2026-12-16T13:06:10Z
- **Tasks:** 3
- **Files modified:** 5

## Accomplishments

- **Boundaries.**
  - `transition`'s `Boundary::Entered` arm and `loop_back_to_code` call `route_on_utilization` after the boundary's commit and before the launch.
  - It reads `rotate_at_utilization`, asks `utilization_trigger` (Claude only, reading at or above the threshold), and walks `state.fallback_agents` with `HandoffReason::Utilization`.
  - The `agent_handoff` event carries `utilization` and `threshold`, and the agent the run leaves is spent.
  - An unreadable key is a warning plus `utilization_check_skipped`, never a stop.
- **One walk.** `walk_rotation` is the single rotation walk. `fail_over_on_rate_limit` was rewritten on top of it, so a denial and a utilization check refuse members, and emit `agent_handoff_refused` and `agent_health_check_timed_out`, the same way.
- **Every member refused at a boundary.**
  - `handle_utilization_exhausted` first archives the finished stage's capture under its own label.
  - It then opens the rate-limit gate with no reset time.
  - The gate text names the exhausted rotation, the reading and the threshold, and a resume command with an explicit `--agent {agent}`.
- **Loop-back.** A utilization handoff at the loop-back drops the Claude prompt override, so the new driver renders the persisted intent.
- **Resume.**
  - A resume without `--agent` whose `resume_advance` is `Some` routes on the rotation it leaves armed: the `--fallback-agent` list, else the saved one.
  - `HandoffExtras.advance` makes `hand_off_agent` judge the member at the advanced stage and write the advance, the re-arm, the switch, the spend and the note in one commit. After that commit it emits `transition`, then `agent_handoff`.
  - `apply_resume_advance` holds the advance bookkeeping. The plain advance commit (`commit_resume_advance`) calls it too, so the two paths cannot drift.
- **Bad threshold.** `start` (before `dry_run`) and `resume` (before any write) refuse an unreadable `rotate_at_utilization`.

## Task Commits

1. **Task 1: route the next stage on utilization at a transition**: `7412e0f` (test, RED), `6d27ae9` (feat, GREEN)
2. **Task 2: wait at a plain gate when every member is refused; loop-back**: `167fec9` (test, RED), `809295a` (feat, GREEN)
3. **Task 3: resume routes on the rotation it leaves armed; start and resume refuse a bad threshold**: `0836f6d` (test, RED), `bc08019` (feat, GREEN)

**Plan metadata:** recorded in the docs commit that carries this SUMMARY.

## Resume-time refusal in place of Task 2's gate

A foreground `resume` holds no runner, `run_gate` blocks until it gets an answer, and `runner_first_step` refuses a state left `gate_pending`. So when every member is refused, a resume cannot open the plain utilization gate. It refuses instead, before any write. Every refusal happened inside `hand_off_agent` before its commit, so the state file is byte-identical, the run stays halted at Plan, and there is no `transition` event. The text is:

`the fallback rotation is exhausted (spent: …; refused: …) after rate-limit utilization U reached rotate_at_utilization T; nothing was changed: `devflow resume --phase N --agent <agent>` continues on the same agent, or pass --fallback-agent to arm another rotation.`

The operator confirmed this refinement of Q2 on 2026-12-15 (devflow_ask, answered by denniyahh, question 18ff45a705299a45), over a persisted marker that would have made the runner open the gate first. `a_resume_whose_every_member_is_refused_is_refused_before_any_write` asserts the text, the two `agent_handoff_refused` events, the absence of a `transition` event, and the unchanged state bytes.

## TDD Gate Compliance

The RED evidence is nextest JUnit, written by a `--config-file` copy of `.config/nextest.toml` that has a `red` profile. Each record was classified by `gsd_run check tdd-red-evidence`. The records are under `.gsd/tdd-evidence/55-11/` (ignored).

- **Task 1 RED:** 6 tests in one run, exit 100. The 4 controls passed. `utilization_over_the_threshold_…` and `utilization_exactly_at_the_threshold_routes` failed at the launch probe (left `[(Code, Claude)]`, right `[(Code, Codex)]`). Both returned `RED_EVIDENCE_OK target_test_failed`.
- **Task 2 RED:**
  - The plain-gate test failed because `0.95` was not in the existing exhausted-rotation context.
  - The loop-back test failed on the probe (`[(Code, Claude)]`).
  - Both returned `RED_EVIDENCE_OK`.
- **Task 3 RED:** 8 tests in one run, exit 100. The 2 controls passed (`a_same_stage_resume_never_routes_on_utilization`, `resume_with_an_agent_does_not_route_on_utilization`). The other 6 failed on their planned assertions:
  - No handoff: the `set_after_handoff` hook never ran, or the transition was not followed by `agent_handoff`.
  - `expect_err` hit an `Ok` resume.
  - `start` refused late, with `agent binary claude not found`, instead of naming the key.
  - All 6 returned `RED_EVIDENCE_OK target_test_failed`.
- **Controls that can fail (mutations; the file was restored each time and its sha256 matched):**
  - Task 1: dropping the Claude-only check in `utilization_trigger` fails `a_capture_left_by_another_agent_never_routes`.
  - Task 2: removing the pre-gate archive fails at "the Plan capture was archived before the gate opened".
  - Task 3:
    - Routing on a same-stage resume fails `a_same_stage_resume_never_routes_on_utilization` ("a same-stage resume does not route").
    - A `handoff_refusal` pre-check before the walk fails `a_utilization_handoff_on_resume_advances_and_hands_off_in_one_write` at "the resume hands Code to pi", because the second stub call refused.
    - Taking the members from the saved rotation instead of the re-arm fails `a_rearming_resume_routes_on_the_new_rotation_in_one_commit`.
    - Leaving the advance out of the handoff commit fails at "the advance is in the handoff's write".
- **Gate check:** each `test(55-11)` commit precedes its `feat(55-11)` commit. No REFACTOR commit was needed.

## Files Created/Modified

- `crates/devflow-cli/src/pipeline_launch.rs`:
  - `HandoffReason::Utilization`, `HandoffTelemetry`, `HandoffExtras`, `apply_resume_advance`, `commit_resume_advance`
  - `walk_rotation`, `RotationWalk`, `utilization_trigger`, `route_on_utilization`, `UtilizationRoute`
  - `fail_over_on_rate_limit` rewritten on top of `walk_rotation`
  - `resume_loaded`'s threshold read and utilization branch
  - `archive_prior_capture` made `pub(crate)`
  - 7 tests and their fixtures
- `crates/devflow-cli/src/pipeline_gate.rs`: routing in `transition` and `loop_back_to_code`, plus 8 tests
- `crates/devflow-cli/src/pipeline_outcomes.rs`: `handle_utilization_exhausted`
- `crates/devflow-cli/src/commands.rs`: the threshold read in `start` before `dry_run`, plus `a_bad_rotation_threshold_refuses_start`
- `crates/devflow-cli/src/test_support.rs`: `utilization_event`, `write_utilization_capture`, `write_rotate_at_utilization`

## Verification

- **Task `<automated>` chains:**
  - Task 1: exit 0, 6 commands each showing `1 test run: 1 passed`.
  - Task 2: exit 0.
  - Task 3: exit 0, 8 commands each showing `1 test run: 1 passed`.
- **Plan `<verification>`, run at `bc08019`:**
  - `cargo nextest run -p devflow --bin devflow`: 1177 passed, 3 skipped.
  - `cargo nextest run -p devflow --test failover_e2e`: 18 passed, 1 skipped.
  - `scripts/check.sh clippy`: OK.
- **Also run:**
  - `cargo nextest run -p devflow-core --lib -E 'test(/doc_check::/)'`: 22 passed.
  - `cargo fmt -p devflow`.
  - `cargo clippy -p devflow --all-targets -- -D warnings`: clean.
  - This plan adds no environment-variable read and no `Command` variant.
- **Acceptance (Task 3), from a scan of `resume_loaded`'s body:**
  - `rotate_at_utilization(` appears 1 time.
  - `utilization_trigger(` appears 1 time, inside the `(None, Some(stages), Some(threshold))` arm only.
  - `route_on_utilization(` appears 0 times.
  - The single `handoff_refusal(` is the `--agent` pre-check, outside the routing branch.
  - `fn apply_resume_advance(` is defined, and `commit_resume_advance` calls it.
  - `start` calls `rotate_at_utilization(` at commands.rs:440, before `dry_run`.
- **Not run:** `scripts/check.sh all`, the container parity check and semver-checks. `devflow-core` did not change.

## Decisions Made

- At a resume, routing is keyed on `resume_advance(..).is_some()` with no `--agent`. A same-stage resume (after `stop`, a crash, a gate, or `--reviews`) relaunches on the run's agent as before.
- At a resume, the members are filtered against the run's agent before the walk. An empty list continues through the plain advance commit.
- The `--agent` path keeps its pre-check-then-commit order, as the plan's ledger defers.
- In `walk_rotation`, `agent_handoff_refused` names the advanced stage when a resume's advance is carried.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] `archive_prior_capture` made `pub(crate)` in a RED commit**
- **Found during:** Task 2 RED
- **Issue:** The Task 2 tests and `handle_utilization_exhausted` in `pipeline_outcomes.rs` call it across modules.
- **Fix:** The visibility was widened in `167fec9`. The plan's Artifacts list names this change.
- **Committed in:** 167fec9

**2. [Rule 3 - Blocking] Interim `AllRefused` routing in Task 1**
- **Found during:** Task 1 GREEN
- **Issue:** Task 1's GREEN needs some handling for `UtilizationRoute::AllRefused` before Task 2 adds the plain gate.
- **Fix:** Task 1 sent `AllRefused` to the existing `handle_exhausted_rotation_outcome`, so that Task 2's RED failed on its planned assertion (the reading missing from the context). Task 2's GREEN replaced this with `handle_utilization_exhausted`.
- **Committed in:** 6d27ae9 (interim), 809295a (final)

**3. [Rule 1 - Lint] `type_complexity` in a test helper**
- **Found during:** Task 1 clippy
- **Fix:** Added `type Launches = Vec<(Stage, AgentKind)>;` in the pipeline_gate tests.
- **Committed in:** 6d27ae9

**4. [Rule 3 - Blocking] Test helpers in `test_support.rs`**
- **Found during:** Task 1 RED
- **Issue:** The plan's `files_modified` does not list `test_support.rs`, but the boundary, gate and resume tests share the capture and config writers.
- **Fix:** Added `utilization_event`, `write_utilization_capture` and `write_rotate_at_utilization` there.
- **Committed in:** 7412e0f

**5. `commit_resume_advance` helper**
- **Found during:** Task 3 GREEN
- **Issue:** The plain advance commit and its `transition` event are needed both on the non-routing path and, defensively, on a `RotationWalk::Empty` from the routing branch. `Empty` cannot occur there, because the members are pre-filtered and non-empty.
- **Fix:** Added one small private helper that calls `apply_resume_advance`, which satisfies the "separate advance commit calls it" acceptance item.
- **Committed in:** bc08019

---

**Total deviations:** 5, all within the plan's intent. No scope creep.

## Operator review note

The plain utilization gate is opened with `GateKind::RateLimit` and `GateLabel::rate_limit(None)`, as the plan specifies. Its context leads with the way-on text the RateLimit kind uses, which reads "…into the same limit until it resets", followed by the utilization detail. When no denial has happened, that lead is slightly off. The wording is the operator's call (coverage D11, human judgment). Plan 55-12 or a follow-up can give the utilization gate a lead of its own.

## Issues Encountered

None.

## Follow-ups (not in this plan's files)

- Plan 55-12 should document:
  - the event `utilization_check_skipped` (`{stage, reason}`)
  - the `agent_handoff` reason `utilization` with its `utilization` and `threshold` keys
  - the resume-time refusal text and the plain utilization gate
  - that `start` and `resume` refuse an unreadable `rotate_at_utilization`
- The `resume --agent` path still pre-checks and then commits separately (deferred in the plan's ledger). The planner raised it to the orchestrator to decide whether to file it.
- commands.rs repeats one comment line (`// D-09: judged with the other refusals before dry_run …`) just above the new threshold read. It predates this plan and was left alone.

## Threat Flags

None. This plan adds no endpoint, auth path, file access pattern or schema change beyond the threat model (T-55-24, T-55-25, T-55-26, T-55-30 are mitigated by the tests above).

## User Setup Required

None. `rotate_at_utilization` in `devflow.toml` is optional. When it is not set, nothing routes early.

## Next Phase Readiness

- FAIL-02 is complete in code. Plan 55-12 can document the new event, the reason and its payload, and both operator-facing texts.
- Unverified, by design:
  - Whether the operator-facing wording reads well (D11).
  - Whether a real Claude `rejected` `rate_limit_event` carries `utilization` (the plan's flagged assumption; it does not affect routing, which runs only on an advancing resume or at a boundary).

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED

- All six task commits (7412e0f, 6d27ae9, 167fec9, 809295a, 0836f6d, bc08019) are ancestors of HEAD, and all five modified source files exist.
- The requirements ready-ids gate held FAIL-02 back, which is correct: 55-12 also lists FAIL-02 and has no SUMMARY yet, so FAIL-02 is marked complete when 55-12 finishes.
