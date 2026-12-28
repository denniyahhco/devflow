---
phase: 56-devflow-init-and-run-chaining
plan: 01
subsystem: git
tags: [rust, git, revision, fork-commit, base-branch, d-13, d-14, tdd]

requires: []
provides:
  - "git::Revision::{local_branch, origin_branch, commit, as_str, range_to}, Display"
  - "git::MeasureStart::{At, Unmeasured, Refused} and git::measure_start"
  - "GitFlow::resolve_local_branch, GitFlow::feature_start_at"
  - "State::base_fork_commit, absent from the JSON when unset; nothing sets it yet"
affects: [56-05, 56-07, 56-09, 56-10]

actuals:
  tokens: 51000
  basis: touched
  tasks: 3
  commits: 6
plan_head_before: 1b078e458d046b8d77e9b22005860ce2a018a13f
plan_head_after: 11855a3d0a2d5e1b801c7760c33452952784f2ed

tech-stack:
  added: []
  patterns:
    - "A branch name goes to git as a revision only through Revision; checkout, branch creation and deletion, and name comparisons keep the plain name"
    - "A git question has three outcomes: git said yes or no, git could not answer (Unmeasured), and the one refusal"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/git.rs
    - crates/devflow-core/src/state.rs

key-decisions:
  - "[auto] merge_feature_into_develop passes its own merge subject: given the full ref, git writes \"Merge branch 'refs/heads/...'\" into the history"
  - "[auto] No property test in this plan: devflow-core has no proptest dependency and the phase keeps Cargo.toml unchanged; the name-collision property is plan 56-16's"

patterns-established:
  - "A shadowing test loops over refs/tags/<name> and refs/<name>, each on a commit other than the branch's, and shows in the same body that git reads the bare name differently"

requirements-completed: ["#207", "#186"]

coverage:
  - id: D1
    description: "A phase branch forks from the commit of the branch the operator named, also when a tag has its name, when it is named @, or when a worktree holds it"
    requirement: "#207"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::feature_start_at_uses_the_branch_not_a_same_named_tag"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::feature_start_at_works_while_a_worktree_holds_the_base"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::feature_start_forks_from_a_base_named_like_head"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::resolve_local_branch_names_a_missing_branch"
        status: pass
    human_judgment: false
  - id: D2
    description: "The run state can carry the fork commit; the key is absent when unset and an older state loads"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/state.rs#state::tests::base_fork_commit_is_skipped_when_unset_and_round_trips"
        status: pass
    human_judgment: false
  - id: D3
    description: "A tag, or a ref directly under refs/, with a branch's name changes no merge answer, count, list entry or sweep in git.rs"
    requirement: "#207"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::a_tag_named_like_the_phase_branch_does_not_read_as_merged"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::a_tag_named_like_the_base_does_not_change_the_count"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::feature_branches_are_listed_when_a_tag_shares_their_name"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::cleanup_merged_keeps_an_unmerged_branch_when_a_tag_shares_the_base_name"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::merge_takes_the_phase_branch_not_a_same_named_tag"
        status: pass
    human_judgment: false
  - id: D4
    description: "measure_start gives the base's commit, the fork commit with a notice, Unmeasured, or D-13.4's stop"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::measure_start_prefers_the_base_branch_while_it_exists"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::measure_start_still_counts_after_the_base_is_deleted"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::measure_start_falls_back_to_the_fork_commit_with_a_notice"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::measure_start_refuses_after_a_rebase"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::measure_start_is_unmeasured_without_a_fork_commit"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::measure_start_is_unmeasured_when_git_cannot_run"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::measure_start_is_unmeasured_when_the_fork_commit_cannot_be_read"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/git.rs#git::tests::measure_start_outside_a_repository_keeps_the_base_ref"
        status: pass
    human_judgment: false

duration: 26min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 01: Core revision type, fork-commit field, measuring choice Summary

**`Revision` spells a branch as `refs/heads/<name>` for every git call in `git.rs`, and `measure_start` chooses the commit a run's own work is counted from, also after its base branch is deleted**

## Performance

- **Duration:** about 26 min, with a wait for the attribution on #207
- **Completed:** 2026-12-28
- **Tasks:** 3 of 3
- **Files modified:** 2

## Accomplishments

- A phase branch can be cut at a resolved commit in one step, without checking the base out.
- A tag, or a ref directly under `refs/`, with a branch's name no longer changes a merge answer, a commit count, the branch list or the merged-branch sweep in `git.rs`.
- `measure_start` answers with a commit id, so a base deleted after the choice cannot turn a run's commits into zero. A question git could not answer is `Unmeasured`; `Refused` has one producer.
- `State::base_fork_commit` exists and stays out of the JSON while unset.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. Fork from the named branch's commit | `ebc836e` | `a2d77ee` |
| 2. Full ref for every revision in git.rs | `9d56585` | `11855a3` |
| 3. Choose what a run is measured from | `f7ab6f7` | `1a01011` |

### RED evidence

All 18 new tests were run alone before their code existed; `check tdd-red-evidence` gave `RED_EVIDENCE_OK` for each. Assessed by reading each failure:

- **Task 1** (stubs with the old behaviour): the resolve returned the tag's commit; git refused the second checkout of `trunk`, naming the worktree; a base named `@` forked from `HEAD`; a tag resolved as a branch; the unset key was written as `null`.
- **Task 2** (no stub, the shipped code): unmerged work read as merged; the count was 0 instead of 2; the list was empty; the sweep deleted the unmerged branch; the merge took the tag.
- **Task 3** (a stub that names the base): each test failed on its variant, revision or notice, and the deletion test on its count.

## Verification

- All 15 tests the plan names, and the 3 added ones, pass by exact name with `--no-tests=fail`. The Task 2 tests were run again after `11855a3`.
- `cargo nextest run -p devflow-core --lib`: 1513 passed at `11855a3`.
- `cargo nextest run -p devflow --bin devflow`: 1254 passed, 3 skipped, on the same source just before that commit.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`: clean.
- `cargo semver-checks` against `origin/develop`, release type minor: 208 checks pass, no update required.
- Not run here: the CLI's integration tests and doctests. The orchestrator runs the workspace suite after the wave.

## Decisions Made

- `merge_feature_into_develop` passes its own subject, so the history keeps `Merge branch 'feature/phase-NN' into <base>`.
- `measure_start` reads the base through `resolve_local_branch`, so there is one place that turns a branch into a commit.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 1 - Bug] The full ref leaked into the merge subject**
- **Found during:** Task 2
- **Issue:** with `merge --no-ff refs/heads/<branch>`, git writes `Merge branch 'refs/heads/feature/phase-08'`.
- **Fix:** the subject is passed with `-m`; `merge_takes_the_phase_branch_not_a_same_named_tag` checks it.
- **Commit:** `11855a3`

**2. [Rule 2 - Missing test] Three tests beyond the plan's list**
- `feature_start_forks_from_a_base_named_like_head`, `resolve_local_branch_names_a_missing_branch` and `merge_takes_the_phase_branch_not_a_same_named_tag` cover behaviour the actions ask for and no listed test did.

### Process deviations

- **The plan waited on #207.** The operator's commit guard refused Task 2's `fix` commit, because the issue had no `## Attribution` section. The executor may not comment on issues, so it stopped and returned the facts from git history. The orchestrator posted the section, and the commit then went through the guard unchanged.
- **Task 3 was committed before Task 2's fix.** It does not depend on that fix. As a result the five Task 2 tests fail at `f7ab6f7` and `1a01011`, which matters to a bisect.
- **`a2d77ee` predates the attribution.** It is a `feat` that also corrects `feature_start` for a base named `@` and references #207. The guard checks only `fix` commits, so it was not asked for the attribution there.
- **No property test here.** See the decisions above; plan 56-16 has it.

## Known Stubs

None. `State::base_fork_commit` and `measure_start` have no production caller yet; later plans of this phase set and call them.

## Issues Encountered

`cargo doc -p devflow-core` with warnings denied fails on existing links to private items in other files. None is in `git.rs` or `state.rs`, and the project's checks do not run it.

## Next Phase Readiness

- `commits_not_in_develop` now takes only a plain local branch name. A commit id or `HEAD` is an error; every current caller passes a branch name.
- `measure_start` takes plain names for the base and the phase branch, and its `At` revision is a commit id. Text that should name the base has to name the branch itself.
- #207 is not closed by this plan: `agent_result.rs`, `monitor.rs` and the CLI sites still pass bare names until their plans run.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

Both modified files exist, the six commits are ancestors of HEAD, and the coverage block classifies without errors.
