---
phase: quick-261223-dk6
plan: 01
subsystem: auto-answer
tags: [recalibration, jev, status, proptest]
status: complete
requires:
  - phase: 55.2
    provides: the recalibration run, its trigger and its status lines
provides:
  - "an unmeasured model starts no recalibration run (finding 1, D-04)"
  - "the impact score on a question a run catches during its impact check (finding 2, D-17)"
  - "status names an invalid impact_threshold beside another error (finding 3, D-13)"
  - "OPERATIONS.md says which question ends a run after a model change (finding 6)"
  - "a threshold that rounds in the log is not a change (finding 9)"
  - "status takes the run state and whether a run is due from one read (finding 11)"
  - "recalibration_unavailable is the reason for an unmeasured model too (finding 12)"
affects: [55.2 Validate, auto-answer]
actuals:
  tokens: 6304
  tasks: 3
  commits: 3
plan_head_before: b4d71bd89d56c45a807db9c0730562803cb5c9df
plan_head_after: 2c8e71ec7b622bdd4207deef9b854a97caf06089
tech-stack:
  added: []
  patterns: ["property tests of public API in crates/devflow-cli/tests/*_properties.rs"]
key-files:
  created:
    - crates/devflow-cli/tests/recalibration_properties.rs
  modified:
    - crates/devflow-cli/src/ask_server.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/tests/recalibration_e2e.rs
    - crates/devflow-core/src/doc_check.rs
    - crates/devflow-core/src/recalibration.rs
    - OPERATIONS.md
key-decisions:
  - "[auto] Logged and configured thresholds are the same within 1e-9: wide enough for JSON rounding, far below any edit"
  - "[auto] recalibration::state_and_run_due replaces run_due, which was never on origin/develop"
  - "[auto] Finding 1 covers the unmeasured model only; an invalid impact_threshold on the measured model still lets a due run start, as before"
requirements-completed: []
duration: 17 min
completed: 2026-12-23
---

# Quick task 261223-dk6: Seven recalibration review findings Summary

**All seven findings of #627 are fixed in three commits, each with a named test seen to fail first; the full gate passes.**

`requirements-completed` is empty on purpose: the plan names #570, #437 and #545, and this fix pass alone
completes none of them.

## Commits

| Task | Findings | Commit |
|---|---|---|
| 1 | 2, 12 | `36b8d7c` fix(quick-261223-dk6): keep impact and reason on recalibration gates |
| 2 | 1, 9 | `5ce9047` fix(quick-261223-dk6): correct when a recalibration run starts |
| 3 | 3, 11, 6 | `2c8e71e` fix(quick-261223-dk6): correct recalibration status and docs |

Each carries `Refs #627`.

## Red and green

Every red run was made before the production fix and exited 100. Every green run exited 0. The command form is
`cargo nextest run -p <pkg> <target> --no-tests=fail -E 'test(=<name>)'`.

| # | Target and test | Red | Green |
|---|---|---|---|
| 2 | `devflow --test recalibration_e2e`, `a_run_that_starts_during_the_impact_check_stops_the_decision` | `the impact score:` left `None`, right `Some(Number(0.1))` | `PASS [2.301s]` |
| 2 | same target, `a_miss_during_the_impact_check_stops_the_decision` | same text | `PASS [1.316s]` |
| 12 | same target, `a_damaged_run_file_is_the_reason_for_an_unmeasured_model_too` | left `String("unmeasured_model")`, right `"recalibration_unavailable"` | `PASS [1.174s]` |
| 1 | `devflow-core --lib`, `recalibration::tests::a_model_without_an_impact_threshold_starts_no_run` | `a run started without an impact threshold` left `Active(ActiveRun { .. answered: 0 })`, right `Inactive` | `PASS [0.012s]` |
| 9 | `devflow-core --lib`, `recalibration::tests::a_threshold_that_rounds_in_the_log_still_trips` | left `([], false)`, right `(["q1", "q2"], true)` | `PASS [0.009s]` |
| 9 | `devflow --test recalibration_properties`, `unchanged_thresholds_always_trip` | `Test failed: (0.036305397335825676, 0.0)` with a minimal failing input | `PASS [0.063s]` |
| 3 | `devflow --bin devflow`, `commands::tests::status_names_an_invalid_impact_key_beside_another_error` | left ends `has an error)`, right ends `; impact invalid in devflow.toml` | `PASS [0.008s]` |
| 11 | `devflow --bin devflow`, `commands::tests::status_takes_the_run_and_whether_one_is_due_from_one_read` | left `recalibration: the run ended after 20 answers and Jev resumed on the thresholds above` | `PASS [0.029s]` |
| 6 | `devflow-core --lib`, `doc_check::operations_md_says_which_question_ends_a_run_after_a_model_change` | `OPERATIONS.md does not say "Changing `model` ends the run at the next question Jev scores"` | `PASS [0.020s]` |

The three green results of Task 1 are from the run of the whole file: 13 tests run, 13 passed, 1 skipped.

**Controls.** Green before and after the fix: `an_in_flight_ask_escalates_when_recalibration_starts_before_decision`,
`a_miss_while_jev_scores_stops_the_decision` and `a_changed_threshold_never_trips`.

**The tolerance guard.** With `THRESHOLD_TOLERANCE` at 1e-2, `a_changed_threshold_never_trips` failed:
`Test failed: option 0.12615984181916642 to 0.13492695088679976`. Set back to 1e-9 it passed (`PASS [0.299s]`).

## Checks

- Semver against origin/develop (`20e3aed`): `Checked [   0.123s] 208 checks: 208 pass, 71 skip`, exit 0.
- `scripts/check.sh all`: exit 0, last line `==> check.sh: all OK`; 3639 tests run, 3639 passed, 59 skipped. It ran on
  the Task 3 working tree just before that commit, with the same content.
- `cargo machete` and `cargo deny check`: exit 0.
- #625 and #626: `decide_now`, `state_for_decision`, `run_answers` and `last_run` are byte-identical to `b4d71bd`.
  `corpus.rs`, `auto_answer.rs`, `config.rs` and `Cargo.lock` have no diff.
- Not run: `cargo mutants`, the container gate (`scripts/check-in-container.sh`). The installed binary was not
  rebuilt, so it does not have these fixes.

## Deviations from Plan

1. **The commits name an issue.** The first Task 1 commit was refused by the operator's bash-command-guard, because a
   fix commit must name an issue with an attribution. Work stopped until #627 was filed; the plan had no issue step.
2. **Tests taken from the planner's reference diff.** The test code was spliced from it per task, each time before the
   fix. The production fixes were written after the red runs and follow the same shape as the diff.

No code was fixed outside the plan.

## Self-check after each task

- Docs: `only_score`, `thresholds_line` and `state` comments match the code. OPERATIONS.md gained the sentence that no
  run starts for a model that lacks one of its three thresholds.
- Leaked data: gitleaks found nothing in the commits. The gate line now shows the impact, not Jev's pick;
  `the_pick_never_changes_pre_answer_text` passes.
- No stubs, skipped tests or new threat surface.

## Self-Check: PASSED

The created files exist and the three commits are on `feature/phase-55.2`. Nothing was pushed.
