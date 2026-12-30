---
phase: 56-devflow-init-and-run-chaining
plan: 02
subsystem: cli
tags: [rust, cli, wait, json, d-15, d-16, d-17, d-18, d-19, tdd]

requires: []
provides:
  - "devflow wait --json: one object with kind, phase, stage, exit_code, message, gate_id, gate_kind, runner_exiting"
  - "wait::WaitKind and WaitOutcome::json; WaitOutcome fields kind, stage, gate_id, gate_kind, runner_exiting"
affects: [56-13, 56-17, phase-57]

actuals:
  tokens: 62000
  basis: touched
  tasks: 3
  commits: 6
plan_head_before: 9777e15524866ed2558fa18b591192c76a0246f8
plan_head_after: 88e1c4c702813126a5e24c52ba62c85d2c6244a2

tech-stack:
  added: []
  patterns:
    - "A WaitOutcome is built with a required kind; a stop's builder names no stage or gate, and the caller that knows them adds them"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/wait.rs
    - crates/devflow-cli/src/main.rs
    - crates/devflow-cli/tests/wait_e2e.rs
    - OPERATIONS.md

key-decisions:
  - "[auto] In wait --json, stage at a pause is the stage the pause completed, as its line and its event name it, not the state's stage, which a loop-back to Code has already moved"
  - "[auto] In wait --json, a run whose state is gone has the stage its last terminal event records; workflow_aborted records none, so a completed abort has null"

patterns-established:
  - "The kinds, codes and keys a script depends on are literals in the tests, never read from name() or exit_code()"

requirements-completed: ["#423"]

coverage:
  - id: D1
    description: "devflow wait --json prints one JSON object naming the kind of stop, with the plain line as its message and the unchanged exit code"
    requirement: "#423"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/wait_e2e.rs#wait_json_names_an_open_question_gate"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/wait_e2e.rs#one_branch_history_gives_five_kinds"
        status: pass
    human_judgment: false
  - id: D2
    description: "Every outcome has one of sixteen kinds, exactly eight keys and fixed types; an absent value is null"
    requirement: "#423"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/wait.rs#wait::tests::every_wait_outcome_reports_its_kind_and_exit_code"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/wait.rs#wait::tests::a_wait_object_never_guesses_an_absent_value"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/wait.rs#wait::tests::a_phase_like_7_1_and_a_whole_phase_are_both_json_strings"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/wait.rs#wait::tests::superseded_prints_its_own_name"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/wait.rs#wait::tests::a_wait_object_carries_any_text_unchanged"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/wait.rs#wait::tests::stop_kind_exit_codes_follow_the_operators_map"
        status: pass
    human_judgment: false
  - id: D3
    description: "A stop found while its runner is still exiting keeps its kind and sets runner_exiting"
    requirement: "#423"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/wait.rs#wait::tests::a_stop_whose_runner_is_still_exiting_keeps_its_kind"
        status: pass
    human_judgment: false
  - id: D4
    description: "An error before the wait leaves stdout empty; an existing directory without a project answers no_run"
    requirement: "#423"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/wait_e2e.rs#wait_json_errors_before_the_wait_leave_stdout_empty"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/wait_e2e.rs#wait_json_in_a_directory_without_a_project_says_no_run"
        status: pass
    human_judgment: false
  - id: D5
    description: "The help and the OPERATIONS.md row name every key and kind and say that finished does not mean merged"
    requirement: "#423"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/wait_e2e.rs#the_wait_texts_name_every_kind_and_say_finished_is_not_merged"
        status: pass
    human_judgment: false

duration: 39min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 02: devflow wait --json with sixteen kinds Summary

**`devflow wait --json` prints one JSON object whose `kind` tells a question gate, a paused or stopped run, an `--until` cap and a finished run apart, where exit code 0 covers all five**

## Performance

- **Duration:** about 39 min
- **Completed:** 2026-12-28
- **Tasks:** 3 of 3
- **Files modified:** 4

## Accomplishments

- `wait --json` prints one object on stdout. `message` is the plain line of the same call, `exit_code` is the process's own code, and neither the line nor the codes changed.
- Every outcome has a kind by construction: `WaitOutcome` has a required `kind` and no default. The four answers that are not a stop live in `WaitKind`; `StopKind::ALL` stays at 13.
- A stop found while its runner is still exiting keeps its kind and sets `runner_exiting`, for a held lock and for a unit still stopping.
- Errors before the wait stay text on stderr with empty stdout. An existing directory without a project answers `no_run`.
- The help and OPERATIONS.md name the eight keys and sixteen kinds, and say that `finished` does not mean merged.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. An open question gate end to end | `60d284b` | `7159356` |
| 2. Every outcome's kind, keys and types | `2cf9df8` | `2cd8813` |
| 3. One history, five kinds, and the texts | `17c3782` | `88e1c4c` |

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for each run below, and each failure was read.

Failed on the missing behaviour:
- `wait_json_names_an_open_question_gate`: no `--json` flag, stdout empty.
- `every_wait_outcome_reports_its_kind_and_exit_code`: `liveness_unreadable` had no stage.
- `a_stop_whose_runner_is_still_exiting_keeps_its_kind`: `runner_exiting` was false.
- `a_wait_object_never_guesses_an_absent_value`: the stage in the event log was not read.
- `the_wait_texts_name_every_kind_and_say_finished_is_not_merged`: the OPERATIONS.md row had no `--json`.

**Passed when first run**, because the earlier task's code already covered them. Each was shown to fail under a temporary change to the source, then the change was removed:

| Test | Change that made it fail |
|------|--------------------------|
| `a_phase_like_7_1_and_a_whole_phase_are_both_json_strings` | `phase` in `PhaseId`'s own form |
| `superseded_prints_its_own_name` | its name panics |
| `a_wait_object_carries_any_text_unchanged` | the message alters a quote |
| `one_branch_history_gives_five_kinds` | `paused` named `stopped` |
| `wait_json_errors_before_the_wait_leave_stdout_empty` | the refused path prints to stdout |
| `wait_json_in_a_directory_without_a_project_says_no_run` | such a directory is an error |

## Verification

- All eight tests the plan names, and the four added ones, pass by exact name with `--no-tests=fail`.
- `wait_e2e` (26 passed) and `help_snapshot` (8 passed). The existing `wait_e2e` tests and `stop_kind_exit_codes_follow_the_operators_map` are unedited.
- The `devflow` package, in three partitions run at the same time: 2088 passed, 11 failed. All 11 failed with "No such file or directory" when nextest started the `close_phase_script` and `phase7_cli` binaries. Run again alone, those two binaries passed (121). The likely cause is one partition's build replacing test binaries another was about to start; that cause was not proven.
- `doc_check` (25 passed), `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete` and `cargo deny check`: clean.
- Ten hand-made mutations of the stage, gate and kind fields in `wait.rs` were all caught by the new tests.
- `cargo mutants` did not complete: the Mac was unreachable, and on this host it ran out of time after 5 of 23 mutants (3 caught, 2 did not compile).

## Decisions Made

- `stage` at a pause is the stage the pause completed, so it agrees with `message` and with the `workflow_finished` event.
- `stage` for a run whose state is gone comes from its last terminal event, when that event names one.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 2 - Missing test] Four tests beyond the plan's list**
- `a_stop_whose_runner_is_still_exiting_keeps_its_kind` holds the `runner_exiting` cases, so the main table stays at exactly sixteen rows.
- `a_wait_object_never_guesses_an_absent_value` covers the null and recovered values.
- `a_wait_object_carries_any_text_unchanged` is the property test for T-56-04.
- `the_wait_texts_name_every_kind_and_say_finished_is_not_merged` pins D-18's text, which no listed test covered.

**Total deviations:** 1, tests only. **Impact:** none on behaviour.

## Known Stubs

None.

## Issues Encountered

None in the code. See Verification for the partitioned run and `cargo mutants`.

## Next Phase Readiness

- 56-13 adds the short form in `gate_outcome` and `PendingGate::Read`. `message` follows the line, so `--json` shows it without a change; the match on `PendingGate::Read` in `gate_outcome` already ignores further fields.
- README.md's `wait` row does not name `--json` yet. That row is in 56-17's scope.
- No plan of this phase lists CHANGELOG.md, so `wait --json` has no entry there.
- `requirements-completed` lists #423 as the plan does, but this is part 1 only. Part 2 (`--through`) is Phase 57, so the GitHub issue should stay open.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The four modified files exist, the six commits are ancestors of HEAD, and the coverage block classifies without errors.
