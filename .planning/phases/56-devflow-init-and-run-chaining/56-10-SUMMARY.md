---
phase: 56-devflow-init-and-run-chaining
plan: 10
subsystem: cli
tags: [rust, cli, cleanup, discard, merge-check, deleted-base, d-13, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-01: commits_not_in_develop counts full refs; 56-07: a run records its base's fork commit"
provides:
  - "cleanup, its merged-branch sweep and discard say that a merge cannot be checked because the base no longer exists, and name git branch <base> <commit> as the way on"
  - "BranchMerge (NoBranch, Unmerged, BaseGone) in discard, and unmerged_count, which asks whether the base exists before it counts"
  - "sweep_recorded_merged_branches takes the base's name; SweepReport::kept_base_gone"
affects: [56-16, 56-17]

actuals:
  tokens: 75000
  basis: touched
  tasks: 3
  commits: 7
plan_head_before: c4c393a20b3f4921d27ff09c90c6d94eb8979aa4
plan_head_after: f7d0f0c07c4fce59b0f294a7dd6a1d3567402d73

tech-stack:
  added: []
  patterns:
    - "A test of a keep line or refusal takes the command out of the message, runs it, and checks that the verb then finishes"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/run_ownership.rs
    - crates/devflow-cli/tests/cleanup_rules_e2e.rs
    - crates/devflow-cli/tests/discard_debris_e2e.rs
    - crates/devflow-cli/tests/phase7_cli.rs

key-decisions:
  - "[auto] The way on names the base again (recreate `trunk` where ...) instead of the plan's 'recreate it', because the line can name an uncommitted change in between"
  - "[auto] discard's line about the project's base says only that no run state records one and which base it uses, so it stays true when that base is gone; it is not printed when there is no branch to compare"

patterns-established:
  - "Only BranchMerge::Unmerged lets remove_discarded delete a branch"

requirements-completed: ["#186"]

coverage:
  - id: D1
    description: "With the recorded base deleted, cleanup keeps the branch, worktree and state, says why, and never names discard for a finished run; carrying out its advice removes the run"
    requirement: "#186"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/cleanup_rules_e2e.rs#cleanup_keeps_a_run_whose_base_branch_is_gone"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/cleanup_rules_e2e.rs#cleanup_keeps_a_finished_state_only_run_whose_base_branch_is_gone"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/cleanup_rules_e2e.rs#recreating_the_base_as_cleanup_says_lets_cleanup_finish"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/cleanup_rules_e2e.rs#cleanup_sends_a_dead_start_to_discard_after_the_base_is_recreated"
        status: pass
    human_judgment: false
  - id: D2
    description: "With the base deleted, discard removes nothing with or without --delete-unmerged-branch, and its advice works"
    requirement: "#186"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/discard_debris_e2e.rs#discard_refuses_when_the_base_branch_is_gone_even_with_the_branch_named"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/discard_debris_e2e.rs#recreating_the_base_as_discard_says_lets_discard_go_on"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/discard_debris_e2e.rs#discard_of_a_checked_out_branch_names_a_possible_switch_when_the_base_is_gone"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::discard_passes_a_branch_only_on_a_merge_it_could_read"
        status: pass
    human_judgment: false
  - id: D3
    description: "A comparison with the project's base says so in cleanup, the sweep and discard; the sweep keeps, names and counts a branch when that base is gone; a worktree without a state claims no comparison"
    requirement: "#186"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/cleanup_rules_e2e.rs#cleanup_names_the_project_base_when_the_state_records_none"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/cleanup_rules_e2e.rs#the_sweep_says_when_the_projects_base_is_gone"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/run_ownership.rs#run_ownership::tests::the_sweep_takes_no_guard_for_a_branch_it_cannot_compare"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/discard_debris_e2e.rs#discard_prints_the_project_base_when_the_state_is_gone"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/cleanup_rules_e2e.rs#cleanup_compares_nothing_for_a_worktree_without_a_state"
        status: pass
    human_judgment: false
  - id: D4
    description: "Any other failure to count commits keeps and refuses with today's text"
    requirement: "#186"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/cleanup_rules_e2e.rs#cleanup_still_reports_an_unreadable_count"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/discard_debris_e2e.rs#discard_still_refuses_on_an_unreadable_count"
        status: pass
    human_judgment: false

duration: 25min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 10: Cleanup and discard once the base is gone Summary

**`cleanup`, its merged-branch sweep and `discard` ask whether the base branch still exists before they count, keep everything when it does not (`--delete-unmerged-branch` included), and name `git branch <base> <commit>` as the way on**

## Performance

- **Duration:** about 25 min
- **Completed:** 2026-12-28
- **Tasks:** 3 of 3
- **Files modified:** 5

## Accomplishments

- `cleanup` keeps a finished run whose recorded base was deleted, with its worktree on the branch, detached or gone, and says that the merge cannot be checked because that base no longer exists. It says to recreate the base and run `devflow cleanup` again, never `discard`.
- `discard` refuses while the base is gone, for a finished and a stopped run, with the branch named or not. The refusal does not mention `--delete-unmerged-branch`, and it no longer tells the operator to switch to a branch that does not exist.
- A base that no run state recorded is called the project's base in `cleanup`, `discard` and the sweep's delete line. When it is gone too, the sweep keeps the branch, says so and counts it, and `cleanup` still exits 0.
- `discard` no longer warns about a bad project base that the run's own base outranks.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. cleanup with its base gone (tracer) | `9c0a54f` | `66356c2` (feat) |
| 2. discard with its base gone | `a92c3d9` | `cbcf0bf` (feat) |
| 3. The merged-branch sweep | `f1c66b5` | `b029acc` (feat) |

`f7d0f0c` (test) adds two cases that hand mutations got past. The seven tests of Task 1 were run again after `66356c2`, as the tracer gate, and passed.

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for these fourteen, and each failure was read.

| Test | How it failed |
|------|---------------|
| `cleanup_keeps_a_run_whose_base_branch_is_gone`, `cleanup_keeps_a_finished_state_only_run_whose_base_branch_is_gone` | the line held git's `bad revision` error, not the deleted base |
| `recreating_the_base_as_cleanup_says_lets_cleanup_finish` | the line named no `git branch` command |
| `cleanup_names_the_project_base_when_the_state_records_none` | the count did not say whose base it is |
| `cleanup_sends_a_dead_start_to_discard_after_the_base_is_recreated` | `discard` was named without the base's recreation |
| `discard_refuses_when_the_base_branch_is_gone_even_with_the_branch_named`, `discard_refuses_when_the_merge_state_cannot_be_read` | the refusal held git's error and "Make ... resolve" |
| `recreating_the_base_as_discard_says_lets_discard_go_on` | the refusal named no `git branch` command |
| `discard_of_a_checked_out_branch_names_a_possible_switch_when_the_base_is_gone` | the count's refusal came first |
| `discard_prints_the_project_base_when_the_state_is_gone` | no line named the project's base |
| `discard_does_not_warn_about_a_bad_project_base_the_run_outranks` | the warning about `main` was printed |
| `cleanup_sweeps_a_merged_branch_a_registry_entry_names` | the old delete line |
| `the_sweep_says_when_the_projects_base_is_gone` | silence, and "no worktrees to clean up" |
| `the_sweep_takes_no_guard_for_a_branch_it_cannot_compare` | the report counted no kept branch |

`cleanup_compares_nothing_for_a_worktree_without_a_state`, `cleanup_still_reports_an_unreadable_count` and `discard_still_refuses_on_an_unreadable_count` passed when first run (`unexpected_green`). They hold behaviour the plan wants unchanged. The proptest `discard_passes_a_branch_only_on_a_merge_it_could_read` came with Task 2's GREEN commit, because it needs the new enum to compile.

## Verification

- All eighteen tests the plan's `verify` blocks name pass by exact name with `--no-tests=fail`.
- The CLI unit suite: 1310 passed, 3 skipped. `cleanup_rules_e2e`, `discard_debris_e2e`, `phase7_cli` and twelve more integration files that run these verbs or scan the sources: 294 passed, 12 skipped. `doc_check` in `devflow-core`: 25 passed. `service_e2e` and `supervisor_e2e`, the remaining integration files and the doctests were not run here; they are left to the orchestrator's workspace run.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete` and `cargo deny check`: clean. No `Cargo.toml` or `Cargo.lock` changed (T-56-SC), and `devflow-core` was not touched.
- No line of the source diff reads `base_fork_commit`, and no changed line of `cleanup` contains `--delete-unmerged-branch`.
- `cargo mutants` was skipped, since it does not finish on this host. Sixteen hand mutations of the base check, the three verdicts, the refusal and the sweep were tried. Two survived (a branch-only phase read as nothing to discard; a git error read as a base that is gone, in the sweep). `f7d0f0c` catches both, and all sixteen are now caught.
- Property test: `discard_passes_a_branch_only_on_a_merge_it_could_read` checks the refusal over generated names and counts. Cleanup's rule has a small finite domain (worktree on the branch, detached or gone; base present, gone or unreadable), so its example tests list the cases.
- Everything ran in temporary repositories.

## Decisions Made

- The way on names the base again instead of "it", since an uncommitted change can stand between the base and that sentence.
- `discard`'s line about the project's base makes no claim that a comparison was made, so it is also true when that base is gone.

## Deviations from Plan

**1. Wording of the way on.** The plan has "recreate it where this phase's work was merged"; the text says "recreate `<base>` where ...". The rest of the sentence is the plan's.

**2. [Rule 2 - Missing test] Tests beyond the plan's list:** `cleanup_sends_a_dead_start_to_discard_after_the_base_is_recreated` for the unfinished-run text the plan's action describes, the proptest, and the two cases of `f7d0f0c`.

**3. Fixture of the unreadable count.** A base ref that points at a blob does not make `git rev-list` fail (it counts as if nothing were excluded), so the tests delete a commit in the branch's history, and separately point the base at an object the repository lacks.

**4. A stub in Task 3's RED commit.** The sweep's new argument and the new report field were added unused, so the unit test builds and fails on its assertion.

**Total deviations:** 4, none in what is deleted or kept.

## Known Limits

- The operator chooses the commit the base is recreated at. A base recreated at the phase branch's own tip makes the branch read as merged, and `cleanup` or `discard` then deletes it.
- `OPERATIONS.md` does not describe this yet; plan 56-17 has it.

## Known Stubs

None.

## Issues Encountered

None.

## Next Phase Readiness

- **56-17:** the rows for `cleanup` and `discard` need the base-gone rule, the sweep's new line "deleted merged branch X (merged into `<base>`, the project's base)" and its keep on stderr with exit 0.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The five files exist, the seven commits are ancestors of HEAD, and the coverage block classifies without errors.
