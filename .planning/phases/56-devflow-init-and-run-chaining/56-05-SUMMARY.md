---
phase: 56-devflow-init-and-run-chaining
plan: 05
subsystem: core
tags: [rust, git, commit-count, idle-timeout, fork-commit, d-13, d-14, tdd]

requires:
  - phase: 56-01
    provides: "Revision, MeasureStart, measure_start, State::base_fork_commit"
provides:
  - "agent_result::phase_commit_count_from and phase_source_commit_count_from: the two counts from a chosen Revision to a phase branch's full ref"
  - "evaluate_agent_result counts from measure_start's choice; a refusal is ResultError::Io with D-13.4's message"
  - "The idle-timeout commit log starts at measure_start's choice; its note carries the notice, the reason or the refusal"
affects: [56-08, 56-16]

actuals:
  tokens: 50000
  basis: touched
  tasks: 2
  commits: 4
plan_head_before: 9ec11f4e5f64a7a7e5007974522337da5decfd6b
plan_head_after: 812dc9e9d2ff828aa87caaeb7eea1ccad24cf86f

tech-stack:
  added: []
  patterns:
    - "Layers 2 and 3 take the count as Option<u32>; the choice of where to count from is made once, in evaluate_agent_result_inner, after Layers 0 and 1"
    - "A refusal is raised only after Layer 2 declined, so a verdict the exit code decides is never lost to a deleted base"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/agent_result.rs
    - crates/devflow-core/src/monitor.rs

key-decisions:
  - "[auto] measure_start runs in the idle timeout's workdir, where the git log already ran, so both answers come from one place"
  - "[auto] No property test: devflow-core has no proptest dependency and the phase keeps Cargo.toml unchanged; the name-collision property is plan 56-16's"

patterns-established:
  - "The refs that could shadow a branch are tried in a loop over refs/tags/<name> and refs/<name>, for the base and for the phase branch, with a control that the bare names give nothing"

requirements-completed: ["#186", "#207"]

coverage:
  - id: D1
    description: "With the base deleted, a stage's commits are counted from the recorded fork commit; after a rebase a verdict that rests on the count stops, naming the base and the fork commit"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::a_deleted_base_is_measured_from_the_fork_commit"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::a_rebased_phase_with_a_deleted_base_stops_with_the_message"
        status: pass
    human_judgment: false
  - id: D2
    description: "A count that could not be taken is Unknown at Layer 3 with the reason, and a verdict that needs no count keeps its status, exit code and layer"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::a_deleted_base_with_no_fork_commit_is_unknown_and_not_failed"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::a_verdict_that_reads_no_count_ignores_a_deleted_base"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::evaluate_agent_result_with_unrunnable_git_does_not_report_failed"
        status: pass
    human_judgment: false
  - id: D3
    description: "An idle timeout names the phase's commits from the fork commit, or says why it cannot, and its verdict is still written"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::enumerate_phase_commits_uses_the_fork_commit_when_the_base_is_gone"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::enumerate_phase_commits_degrades_after_a_rebase"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::enumerate_phase_commits_degrades_without_a_fork_commit"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::a_failed_commit_log_names_the_base"
        status: pass
    human_judgment: false
  - id: D4
    description: "A tag, or a ref directly under refs/, named like the base or the phase branch changes no count and no commit name"
    requirement: "#207"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::a_tag_named_like_the_base_does_not_change_the_count"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::enumerate_phase_commits_ignores_a_tag_named_like_the_base"
        status: pass
    human_judgment: false

duration: 20min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 05: Core commit counts and commit log survive a deleted base Summary

**`evaluate_agent_result` and the idle-timeout commit log now measure a phase's commits from what `measure_start` chooses, so a deleted base no longer reads as "no work done" and a same-named tag changes nothing**

## Performance

- **Duration:** about 20 min
- **Completed:** 2026-12-28
- **Tasks:** 2 of 2
- **Files modified:** 2

## Accomplishments

- With the base deleted, a finished Plan or Code stage is counted from the commit the run forked from. After a rebase, a verdict that rests on the count stops, naming the base and the fork commit.
- A count that could not be taken is Unknown with the reason. Exit codes 137 and 127, any other non-zero exit, and exit 0 at Validate keep their verdict.
- An idle timeout names the phase's commits from the fork commit, or says why it cannot, and still writes its verdict.
- Every count and the commit log use the full refs, so a tag, or a ref directly under `refs/`, with a branch's name changes nothing.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. Evaluate a Code result after the base is deleted (tracer) | `e37548d` | `0f26f72` |
| 2. Keep the commit names of an idle timeout | `7018808` | `812dc9e` |

### RED evidence

Each of the 11 new tests was run alone before the code existed, and `check tdd-red-evidence` gave `RED_EVIDENCE_OK` for each. Assessed by reading each failure:

- **Task 1:** the shipped cascade answered Failed, "no commits found on feature/phase-08", for the deleted base, the rebased branch, the missing fork commit and the tag. The verdict table failed on a count of `Some(0)` where none was measured. The contract test of the new pair failed on the stubs' `None`.
- **Task 2:** the fork-commit test got an empty list, and the two degrade tests got git's "ambiguous argument" text without the fork commit or the reason. The tag test got an empty list and no note.
- **`a_failed_commit_log_names_the_base`** failed on its first assertion, that the range is the measured one. The shipped note already held the base's name, because the range began with it, so the test also requires the name beside the commit id.

## Verification

- All tests the plan names, and the 2 added ones, pass by exact name with `--no-tests=fail`. The Task 1 chain was run again after its commit, as the tracer gate.
- `cargo nextest run -p devflow-core --lib`: 1525 passed. `cargo nextest run -p devflow --bin devflow`: 1278 passed, 3 skipped. No existing test was edited.
- `cargo semver-checks` against `origin/develop`, release type minor: 208 checks pass, no update required.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`: clean.
- 96 tests in the integration files closest to the change (monitor, runner, supervisor, failover, gate wedge, git hermeticity, architecture wording) and `doc_check` pass. The remaining integration files and the doctests were not run here; the orchestrator runs the workspace suite.
- `cargo mutants` was skipped, since it does not finish on this host. Of 10 hand mutations, 9 were caught: refusing before Layer 2, reading an unmeasured count as zero, a bare phase branch in either range, and dropping a reason, a refusal, a notice or the base's name. The survivor, a bare phase branch in the `rev-parse --verify` step, has the same result: a tag without a branch passes that step, and the range then fails and gives the same zero.

## Decisions Made

- `measure_start` runs in the idle timeout's workdir, as the `git log` it feeds does. Branches are shared between worktrees.
- No property test, for the reason plan 56-01 recorded. The verdict rule is held by a table of four exit cases, each with the base present and gone in both ways.

## Deviations from Plan

**1. [Rule 2 - Missing test] Two tests beyond the plan's list**
- `counts_from_a_revision_keep_the_contract_of_the_older_pair` holds the `None` and zero contract for the two new public functions, and that only one of them ignores `.planning/` commits.
- `enumerate_phase_commits_degrades_without_a_fork_commit` covers the unmeasured answer in the commit log.
- **Commits:** `e37548d`, `7018808`
- One check was added inside a planned test: `enumerate_phase_commits_degrades_after_a_rebase` fires a real timeout on a silent process and reads the verdict back.

**Commit type.** Both GREEN commits are `feat`, although they also correct #207 in these two files: they name #186, a feature, which the commit guard refuses in a `fix`.

## Known Stubs

None. `State::base_fork_commit` still has no writer; plan 56-07 sets it at `start`. Until then a deleted base ends as Unknown, not as a count.

## Issues Encountered

None.

## Next Phase Readiness

- **Text of the stop.** `ResultError::Io` prints "I/O error reading agent output: " before its content, and the CLI adds "could not evaluate agent result: ". The operator will read D-13.4's message after both. The plan ruled out a new variant; plan 56-08 can shorten the text where it prints.
- **A base that never existed** as a local branch now ends exit 0 at Plan or Code as Unknown, where it was Failed. Both open the review gate (`outcome_policy::decide_action`).
- `phase_commit_count` and `phase_source_commit_count` still give a plain zero for a deleted base. Their two CLI callers move to the new pair in plan 56-08.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

Both modified files exist, the four commits are ancestors of HEAD, and the coverage block classifies without errors.
