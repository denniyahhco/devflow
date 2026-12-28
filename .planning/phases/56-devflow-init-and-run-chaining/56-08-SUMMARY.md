---
phase: 56-devflow-init-and-run-chaining
plan: 08
subsystem: cli
tags: [rust, cli, review, orphan-check, validate, handoff, fork-commit, d-13, d-14, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-01: measure_start and State::base_fork_commit; 56-05: phase_commit_count_from, phase_source_commit_count_from and evaluate_agent_result's refusal; 56-07: start records base_fork_commit"
provides:
  - "review_base_for, the orphan check, record_validate_failure and hand_off_agent measure through measure_start"
  - "advance shows D-13.4's stop as `could not evaluate agent result: <message>`, without the I/O error text"
affects: [56-16, 56-17]

actuals:
  tokens: 60000
  basis: touched
  tasks: 2
  commits: 5
plan_head_before: 40dae79a4098bfc95e96225e401636ddfbb8688b
plan_head_after: 7ee0b4bf6241ae7bc622b0fe6ac78ee27e9d2735

tech-stack:
  added: []
  patterns:
    - "A site that measures the phase's own commits matches all three MeasureStart answers and prints a notice as `note: …` on stderr"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/review.rs
    - crates/devflow-cli/src/pipeline_launch/orphan_check.rs
    - crates/devflow-cli/src/pipeline_launch.rs
    - crates/devflow-cli/src/pipeline_outcomes.rs

key-decisions:
  - "[auto] advance prints D-13.4's stop without ResultError::Io's own text, which would blame a read of the agent's output; the variant itself is public and stays"
  - "[auto] The phase branch comes from run_ownership::recorded_branch, the name the CLI already uses, so core's private phase_branch_name stays private"

patterns-established:
  - "A test of a printed note runs in a hermetic child and counts the line on the child's stderr"

requirements-completed: ["#186", "#207"]

coverage:
  - id: D1
    description: "With the base deleted, a review round and the orphan check measure from the recorded fork commit and say so on stderr"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/review.rs#review::tests::review_base_survives_a_deleted_base"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::the_orphan_check_uses_the_fork_commit_when_the_base_is_gone"
        status: pass
    human_judgment: false
  - id: D2
    description: "After a rebase over a deleted base both stop with the base and the fork commit named; a review base recorded in an earlier round does not skip that stop, and is returned in every other case"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/review.rs#review::tests::review_base_stops_after_a_rebase_with_a_deleted_base"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/review.rs#review::tests::a_recorded_review_base_does_not_skip_the_stop"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/review.rs#review::tests::a_recorded_review_base_is_returned_in_every_other_case"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::the_orphan_check_opens_its_gate_after_a_rebase_with_a_deleted_base"
        status: pass
    human_judgment: false
  - id: D3
    description: "A tag named like the base neither narrows a review nor hides an orphaned plan, and a failed merge-base names the branch beside its commit id"
    requirement: "#207"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/review.rs#review::tests::review_base_ignores_a_tag_named_like_the_base"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/review.rs#review::tests::a_failed_merge_base_names_the_base_branch"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::the_orphan_check_ignores_a_tag_named_like_the_base"
        status: pass
    human_judgment: false
  - id: D4
    description: "A failed Validate counts from the fork commit; a start that is not known moves both counters and leaves the baseline; only a rebase over a deleted base stops, before the state commit"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::a_validate_failure_counts_from_the_fork_commit_when_the_base_is_gone"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::a_validate_failure_with_a_deleted_base_and_no_fork_commit_is_counted"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::a_validate_failure_stops_before_its_state_commit_after_a_rebase"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::an_uncounted_start_moves_both_counters_and_a_refused_one_moves_none"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::validate_failure_with_unmeasurable_count_accumulates_the_streak"
        status: pass
    human_judgment: false
  - id: D5
    description: "A handoff whose start is not known records commit_count null, says why on stderr and proceeds; a result that cannot be judged after a rebase shows the reason"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_hand_off_records_null_when_the_start_cannot_be_chosen"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::an_agent_result_after_a_deleted_base_names_the_base"
        status: pass
    human_judgment: false

duration: 26min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 08: CLI readings survive a deleted base Summary

**A review round, the orphan check, the Validate failure count and the handoff event now measure a run's own commits from what `measure_start` chooses, so a deleted base or a same-named tag no longer stops a review, hides an orphaned plan or miscounts work**

## Performance

- **Duration:** about 26 min
- **Completed:** 2026-12-28
- **Tasks:** 2 of 2
- **Files modified:** 4

## Accomplishments

- With the base deleted, a review and the orphan check work from the commit the run forked from, and print a note naming the base.
- After a rebase both stop, naming the base and the fork commit. A review does so in every round: the refusal outranks the base that round 1 recorded.
- A failed Validate is counted from the fork commit. If the start is not known, the per-phase total and the streak still go up and the baseline stays. Only the rebase case stops, before the state commit.
- A handoff whose start is not known records `commit_count: null`, says why and proceeds.
- A tag named like the base no longer narrows a review or hides an orphaned plan.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. A review round and the orphan check (tracer) | `9bf08e0` | `9539d84` |
| 2. The Validate failure count and the handoff event | `d046b9f` | `76a13c0` |

`7ee0b4b` adds the property test for the failure counters after Task 2.

### RED evidence

Each new test was run alone before its code existed. `check tdd-red-evidence` gave `RED_EVIDENCE_OK` for 13 of the 14 example tests, and each failure was read:

| Test | How it failed |
|------|---------------|
| `review_base_survives_a_deleted_base` | `Not a valid object name trunk` instead of the fork commit |
| `review_base_stops_after_a_rebase_with_a_deleted_base` | the error held git's text without the fork commit |
| `a_recorded_review_base_does_not_skip_the_stop` | the recorded commit came back |
| `a_failed_merge_base_names_the_base_branch` | measured from the name, not from the branch's commit |
| `review_base_ignores_a_tag_named_like_the_base` | the tag's commit came back |
| `the_orphan_check_uses_the_fork_commit_when_the_base_is_gone` | the gate named a failed `git log`, not the plan |
| `the_orphan_check_opens_its_gate_after_a_rebase_with_a_deleted_base` | the gate did not name the fork commit |
| `the_orphan_check_ignores_a_tag_named_like_the_base` | the run moved to Validate with the plan orphaned |
| `a_validate_failure_counts_from_the_fork_commit_when_the_base_is_gone` | the count read zero: streak 2, baseline 0 |
| `a_validate_failure_with_a_deleted_base_and_no_fork_commit_is_counted` | the baseline was overwritten with 0 |
| `a_validate_failure_stops_before_its_state_commit_after_a_rebase` | the failure was counted |
| `a_hand_off_records_null_when_the_start_cannot_be_chosen` | the event held 0 |
| `an_agent_result_after_a_deleted_base_names_the_base` | "I/O error reading agent output: " stood before the message |

**Passed when first run:** `a_recorded_review_base_is_returned_in_every_other_case`. The plan names it as a guard for today's answer. Two mutations below fail it. The property test was written after the code; three of the mutations fail it.

## Verification

- All tests the plan names pass by exact name with `--no-tests=fail`, the unedited existing ones included. The Task 1 chain was run again after its commit, as the tracer gate.
- CLI unit suite: 1299 passed, 3 skipped, before the property test was added. That test passes by name.
- Ten integration files near the change (failover, gate wedge, runner, supervisor, git hermeticity, spawn sites, wording, base revision, removed surface, home isolation): 82 passed, 6 skipped. `doc_check` and the fixture scan pass. The remaining integration files and the doctests are left to the orchestrator's workspace run.
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`, `cargo machete` and `cargo deny check`: clean. No `Cargo.toml`, `Cargo.lock` or `devflow-core` file changed (T-56-SC).
- No call to `phase_commit_count(` or `phase_source_commit_count(` is left in the CLI.
- `cargo mutants` was skipped, since it does not finish on this host. Twenty hand mutations were all caught, among them: a recorded base before the refusal, a bare base name at the review and the orphan check, a dropped notice at each site, an unmeasured start read as zero or as a stop, and a refusal read as "nothing orphaned" or counted.

## Decisions Made

See `key-decisions`. Both are recorded in STATE.md.

## Deviations from Plan

**1. [Rule 1 - Wrong text] The stop no longer reads as a failed read of the agent's output**
- **Found during:** Task 2
- **Issue:** The plan says the evaluation returns the core's message behind "could not evaluate agent result: ". `ResultError::Io` put "I/O error reading agent output: " between the two.
- **Fix:** `advance_with` prints the inner message for an error of kind `Other`, which only the refusal has. Any other error keeps its text.
- **Commits:** `d046b9f`, `76a13c0`

**2. [Rule 2 - Missing test] Two tests beyond the plan's list**
- `the_orphan_check_ignores_a_tag_named_like_the_base`: the plan's truths cover it and no listed test did (`9bf08e0`).
- `an_uncounted_start_moves_both_counters_and_a_refused_one_moves_none`: the property test for T-56-40 (`7ee0b4b`).

**Property tests.** The review rule has none: its inputs are a few git states, which the example tests list in full. The rule that the branch wins over any colliding name is plan 56-16's property.

**Commit type.** Both GREEN commits are `feat`, although Task 1 also corrects #207: they name #186, a feature.

**Total deviations:** 1 text corrected, 2 tests added. **Impact:** none on routes or gates.

## Known Stubs

None.

## Issues Encountered

None.

## Next Phase Readiness

- The note can print more than once in one advance, because each site measures for itself.
- `phase_commit_count` and `phase_source_commit_count` have no CLI caller left. They are public in `devflow-core`, so removing them would be a semver change.
- `read_commit_refs` still takes its base as text; its one CLI caller passes a commit id.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The four modified files exist, the five commits are ancestors of HEAD, and the coverage block classifies without errors.
