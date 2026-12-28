---
phase: 56-devflow-init-and-run-chaining
plan: 18
subsystem: testing
tags: [rust, e2e, fixtures, gates, preflight, d-10]

requires: []
provides:
  - "common::write_plan_needing_a_human: a planning config holding {} and a plan with a human-action checkpoint, for the caller to commit"
  - "common::assert_parked_on_a_human_only_plan: the open Plan gate names the human-only checkpoint condition and not the config condition"
affects: [56-11]

actuals:
  tokens: 32000
  basis: touched
  tasks: 2
  commits: 2
plan_head_before: 7ebff4e11bb4b8eb242a6599b9d6f2e1bd76bc51
plan_head_after: 4a3d65a8dc9272d9c01ac6fc63a405bb9eb8050a

tech-stack:
  added: []
  patterns:
    - "A test that needs a run parked at Plan commits a plan that needs a human, and checks the gate's text for that reason"

key-files:
  created: []
  modified:
    - crates/devflow-cli/tests/common/mod.rs
    - crates/devflow-cli/tests/stop_notify_e2e.rs
    - crates/devflow-cli/tests/gate_wedge_e2e.rs
    - crates/devflow-cli/tests/gate_notify_persist_e2e.rs

key-decisions:
  - "[auto] The two resumes that park again at Plan are checked for their reason too, not only the starts: each opens a new gate, which could name another cause"

patterns-established:
  - "assert_parked_on_a_human_only_plan runs inside the helper that parks the run, so every caller gets it"

requirements-completed: ["#261"]

coverage:
  - id: D1
    description: "The stop notify tests get a run parked at its Plan gate over a base with a usable planning config, and each park is checked for its reason"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/stop_notify_e2e.rs#a_runner_stopped_at_an_open_gate_notifies_once"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/stop_notify_e2e.rs#a_stop_at_an_open_gate_then_resume_refuses_the_old_gate_id"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/stop_notify_e2e.rs#approve_after_a_hand_written_stop_at_a_gate_matches_the_269_verdict"
        status: pass
    human_judgment: false
  - id: D2
    description: "The gate wedge and gate notify tests park the same way, with the same check"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/gate_wedge_e2e.rs#start_wedge_arm_interrupted_start_leaves_a_plan_gate_nothing_answers"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/gate_wedge_e2e.rs#start_self_resolving_arm_live_start_consumes_the_plan_rejection"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/gate_notify_persist_e2e.rs#resume_without_the_variable_runs_no_hook"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/gate_notify_persist_e2e.rs#agent_via_legacy_monitor_never_receives_the_notify_variable"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/gate_notify_persist_e2e.rs#agent_via_default_launch_canary_never_receives_the_notify_variable"
        status: pass
    human_judgment: false

duration: 31min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 18: Parked runs without a missing config Summary

**Three e2e test files now park a run at its Plan gate with a human-action checkpoint over a valid project, and check the gate's text for that reason, so D-10 can refuse a base without a planning config**

## Performance

- **Duration:** 31 min
- **Started:** 2026-12-28T18:35:50Z
- **Completed:** 2026-12-28T19:06:43Z
- **Tasks:** 2 of 2
- **Files modified:** 4, all under `crates/devflow-cli/tests`

## Accomplishments

- `write_plan_needing_a_human` writes `.planning/config.json` (`{}`) and `NN-01-PLAN.md` with a human-action checkpoint, which no mode approves.
- `assert_parked_on_a_human_only_plan` reads the open Plan gate and fails unless its context names the human-only checkpoint and not the config.
- `stop_notify_e2e`, `gate_wedge_e2e` and `gate_notify_persist_e2e` use both for every start or resume that parks at Plan.
- No production file changed, and no existing assertion was changed or removed.

## Task Commits

1. **Task 1: Park a run on a plan that needs a human** - `1520207` (test)
2. **Task 2: The gate wedge and gate notify tests park the same way** - `4a3d65a` (test)

Test-only plan, so there is no RED commit. The new assertion was run on the old fixtures first.

### The assertion on the old fixtures

`a_runner_stopped_at_an_open_gate_notifies_once` failed with:

> the run did not park on a plan that needs a human: [never-silent] Answers — approve: relaunches the plan stage with the failed check overridden; reject: not offered; abort: ends the run. preflight failed for stage plan: unattended launch refused (D-07) — GSD config can hold the chain flag [DOES NOT HOLD] — no `.planning/config.json` under the launch root — nowhere for the chain flag to live

`start_self_resolving_arm_live_start_consumes_the_plan_rejection` and `resume_without_the_variable_runs_no_hook` failed with the same text.

### Controls on the new fixture

| Change to the fixture | Result |
|-----------------------|--------|
| The config does not parse | the second assertion fails: "the run parked on its planning config" |
| The checkpoint is `human-verify` | the run does not park at preflight; the start goes on to a failed Plan stage and the test fails on its exit code |

## Verification

- Every test the plan names passes by exact name, and the three files pass whole: 5, 12 and 9 tests run, one ignored listener entry each.
- All 840 non-ignored integration tests of the `devflow` package passed, over three runs (see Issues Encountered).
- `scripts/check.sh clippy`, `cargo fmt --all --check` and `cargo machete`: clean.
- Not run here: the `devflow` unit tests, `devflow-core` and the doctests. No source file changed; the orchestrator runs the workspace suite.
- No property test: the plan changes fixtures, not a rule. `cargo mutants` does not apply to test-only code; the two controls above stand in for it.

## Decisions Made

See `key-decisions`. It is recorded in STATE.md.

## Deviations from Plan

**1. [Rule 2 - Missing check] The resumed runs are checked too**
- **Found during:** Tasks 1 and 2
- **Issue:** The plan's first truth covers each parked run. Its actions put the assertion in the helpers that start a run, but two tests resume a run that parks at a new Plan gate: `a_stop_at_an_open_gate_then_resume_refuses_the_old_gate_id` and `resume_without_the_variable_runs_no_hook`.
- **Fix:** Both call the assertion once the new gate is there.
- **Committed in:** `1520207`, `4a3d65a`

**Total deviations:** 1. **Impact:** one more line in each of two tests.

`with_spawned_resume` is called only in supervise mode today. Its auto-mode sentence was corrected as planned, but no test runs that arm.

## Known Stubs

None.

## Issues Encountered

- The first full run of the integration tests was cut off by its own 580 s limit, on a machine with a load of about 32 from other work. 532 tests had passed; four were ended by that limit, and `build_dirty_flips_false_to_true_across_a_working_tree_edit_after_rebuild` hit its 300 s timeout. That test runs a nested build. The remaining binaries then passed (370 tests), and `build_provenance` passed alone, with that test taking 124 s.
- `agent_via_default_launch_canary_never_receives_the_notify_variable` takes about 25 s. It took the same time on the old fixture.

## Next Phase Readiness

- 56-11 can refuse a base without a planning config; these three files need no change for it. `start_reachability_e2e` also starts in auto mode without a config, but it is refused earlier for reachability, and 56-11 already accounts for that order.
- #261 stays open: `devflow init` itself is in later plans.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The four modified files exist, both commits are ancestors of HEAD, and the coverage block classifies without errors.
