---
phase: quick-261223-iog
plan: 01
status: complete
subsystem: recalibration
tags: [auto-answer, recalibration, devflow-toml]
requires: []
provides:
  - "a devflow.toml error no longer makes the recalibration trigger forget misses (WR-03, #630)"
affects: [55.2 verification]
tech-stack:
  added: []
  patterns: []
key-files:
  created: []
  modified:
    - crates/devflow-cli/tests/recalibration_e2e.rs
    - crates/devflow-cli/tests/recalibration_properties.rs
    - crates/devflow-core/src/recalibration.rs
    - crates/devflow-core/src/corpus.rs
    - OPERATIONS.md
decisions:
  - "An ask with at least one threshold missing and no pre-check score is no threshold change (operator, devflow_ask 18f3f571b652f729)"
completed: 2026-12-23
actuals:
  tokens: 2470
  tasks: 2
  commits: 3
plan_head_before: b019163
plan_head_after: afe69d2adf3d36f2180aa73d33b37696244fbd1e
---

# Quick task 261223-iog: Keep misses through a devflow.toml error Summary

After two misses, a question asked while `devflow.toml` has an error no longer cancels the due recalibration run: once
the file is repaired, the next question records `recalibrating`, where it used to record `decided`.

## The rule, and who decided it

In `window_start`, an ask with **at least one threshold missing and no pre-check score** is not a threshold change.
This is an operator decision (denniyahh, devflow_ask `18f3f571b652f729`). It is wider than the sketch in
`55.2-REVIEW.md`, which said "neither threshold", because an invalid `threshold` or `pre_check_threshold` clears only
that key. A question Jev scored while a threshold was missing still counts as a change, and so does a real change.

## Commits

| Commit | What |
|--------|------|
| `20ff756` | `test`: the end-to-end test and the property; both fail in this commit on purpose |
| `27d0a9d` | `fix`: the rule in `window_start` and its statement in the `trigger_window` doc comment |
| `afe69d2` | `docs`: two sentences in OPERATIONS.md (IN-06), the `read_events_strict` comment (IN-07) |

## Red and green

`cargo nextest run -p devflow --test recalibration_e2e --no-tests=fail -E 'test(=a_config_error_does_not_make_the_trigger_forget_misses)'`

- Red, exit 100: `left: [("", "recalibrating"), ("model = 3", "decided"), ("exclude_label_phases = \"53.1\"", "decided"), ("threshold = 1.5", "decided"), ("pre_check_threshold = 1.5", "decided")]`.
  The control with no error already passed, so only the four errors failed.
- Green: `1 test run: 1 passed, 14 skipped`.

`cargo nextest run -p devflow --test recalibration_properties --no-tests=fail -E 'test(=an_unscored_question_without_a_threshold_is_no_change)'`

- Red, exit 100: `Test failed: (None, None) unscored`.
- Green: `1 test run: 1 passed, 2 skipped`.

`cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=recalibration::tests::a_threshold_change_starts_the_window_again)'`

- Green after the fix: `1 test run: 1 passed, 1556 skipped`. It was not run before the fix here.

## Full gate

`scripts/check.sh all` exited 0 and ended `==> check.sh: all OK`: fmt, clippy, nextest
`3641 tests run: 3641 passed (2 slow), 59 skipped` with no retries, and the doctests, of which the workspace has none.
It ran on the tree that `afe69d2` then committed, just before that commit. `cargo machete` and `cargo deny check` also
exited 0. The container check (`scripts/check-in-container.sh`) was not run; it runs at push.

`git diff --stat b019163 -- crates OPERATIONS.md Cargo.lock` lists the five planned files only; `Cargo.lock` is
unchanged.

## Deviations from Plan

None in the code or text: the plan's tested blocks were applied as given.

## Not done

Nothing was pushed, and the installed `devflow` binary was not rebuilt, so it still has the old behaviour. The phase's
verification and review files are unchanged.

## Self-Check: PASSED

The three commits are on `feature/phase-55.2` and the five files are changed as listed.
