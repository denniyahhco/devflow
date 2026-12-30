---
phase: 56-devflow-init-and-run-chaining
plan: 07
subsystem: cli
tags: [rust, cli, start, base-branch, git-revision, d-13, d-14, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-01: git::Revision, GitFlow::resolve_local_branch and feature_start_at, State::base_fork_commit; 56-06: resolve_start_base and start --base"
provides:
  - "start resolves refs/heads/<base> to one commit after the currency step; the checks, both fork modes and State::base_fork_commit use it"
  - "&Revision parameters on phase_artifact_on_base, require_reviews_file_on_base, ensure_phase_reachable_on_base, phase_reachability_on_base and ensure_phase_worktree"
  - "tests/base_revision_e2e.rs, with a fixture that puts the base branch, a tag of its name and HEAD on three commits"
affects: [56-08, 56-09, 56-11, 56-12, 56-16]

actuals:
  tokens: 57000
  basis: touched
  tasks: 3
  commits: 7
plan_head_before: 3be2a55dac5acf32d3e135d851d861e8dab961cc
plan_head_after: e5c3feb0bec1225410ac309afd055c915cb0d1d7

tech-stack:
  added: []
  patterns:
    - "A function that needs a base for git and for its message takes both: the name as &str and the tree as &Revision"

key-files:
  created:
    - crates/devflow-cli/tests/base_revision_e2e.rs
  modified:
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/preflight.rs
    - crates/devflow-cli/src/phase_worktree.rs
    - crates/devflow-cli/src/run_ownership.rs

key-decisions:
  - "[auto] The moving-base test uses a test-only hook called right after the resolve, not a split of start_reserved, so production code gets no new function or option"
  - "[auto] The CONTEXT.md check is tested at the runner's own call, because no shipped driver needs an existing CONTEXT.md and a start therefore never reads it"

patterns-established:
  - "A test for a shadowed base shows in the same body which commit git gives for the bare name"

requirements-completed: ["#207", "#186"]

coverage:
  - id: D1
    description: "With a tag of the base's name, or a base named @, a run forks from the branch's commit and records it, in both fork modes"
    requirement: "#207"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/base_revision_e2e.rs#the_fork_uses_the_branch_and_not_the_tag"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/phase_worktree.rs#phase_worktree::tests::ensure_phase_worktree_forks_from_the_supplied_base"
        status: pass
    human_judgment: false
  - id: D2
    description: "The reachability, REVIEWS.md and CONTEXT.md checks read the branch, not a tag of its name"
    requirement: "#207"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/base_revision_e2e.rs#reachability_reads_the_branch_and_not_the_tag"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/base_revision_e2e.rs#the_reviews_check_reads_the_branch_and_not_the_tag"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::preflight_interactivity_check_reads_the_branch_and_not_the_tag"
        status: pass
    human_judgment: false
  - id: D3
    description: "A base that moves during a start changes neither the checks, the fork nor the recorded commit"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::a_base_that_moves_after_the_resolve_changes_nothing"
        status: pass
    human_judgment: false
  - id: D4
    description: "A run stacked on a phase branch that its own worktree holds starts in both fork modes"
    requirement: "#186"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/base_revision_e2e.rs#a_run_stacked_on_a_phase_branch_starts_in_both_fork_modes"
        status: pass
    human_judgment: false
  - id: D5
    description: "A refused --no-worktree start puts the checkout back on its branch beside a tag of that name, and keeps a branch that has work"
    requirement: "#207"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/run_ownership.rs#run_ownership::tests::current_checkout_names_the_branch_when_a_tag_shares_its_name"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/run_ownership.rs#run_ownership::tests::current_checkout_keeps_the_commit_on_a_detached_head"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/run_ownership.rs#run_ownership::tests::a_branch_with_commits_is_kept_when_a_tag_shares_the_base_name"
        status: pass
    human_judgment: false

duration: 23min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 07: One commit checked, forked and recorded Summary

**`devflow start` resolves `refs/heads/<base>` once and checks, forks from and records that commit in both fork modes, and `--no-worktree` no longer checks the base out**

## Performance

- **Duration:** about 23 min
- **Completed:** 2026-12-28
- **Tasks:** 3 of 3
- **Files modified:** 5 (1 new)

## Accomplishments

- A tag with the base's name, or a base named `@`, no longer decides what a run forks from or whether it may start. The state records the commit in `base_fork_commit`.
- The reachability, REVIEWS.md and CONTEXT.md/PLAN.md checks read the same commit, or the branch's full ref in the runner's own check. They take a `&Revision`, so a bare name does not compile.
- A base that gets a commit in the middle of a start changes nothing: the checked, forked and recorded commits are the earlier one.
- A run can stack on a phase branch that its own worktree holds, in both fork modes. That worktree is left as it was.
- A refused `--no-worktree` start puts the operator back on their branch when a tag shares its name. Before, HEAD ended detached.

## Task Commits

| Task | RED | Then |
|------|-----|------|
| 1. Fork at the branch's commit (tracer) | `dd4504e`, corrected in `1a4e623` | `1976ded` (feat) |
| 2. A moving base, and a base in use | `b792c24` | `8ce98a9` (test: calls the hook) |
| 3. Restore the checkout by its real name | `5bee013` | `e5c3feb` (fix) |

The Task 1 chain was run again after its commit, as the tracer gate, and passed.

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for these six, and each failure was read.

| Test | How it failed |
|------|---------------|
| `the_fork_uses_the_branch_and_not_the_tag` | `trunk` in a worktree: git refused the ambiguous name. `@` in a worktree: forked at another commit. No case recorded a commit |
| `reachability_reads_the_branch_and_not_the_tag` | the start was refused over the tag's ROADMAP |
| `the_reviews_check_reads_the_branch_and_not_the_tag` | the tag's REVIEWS.md passed the check, and git then refused the fork |
| `preflight_interactivity_check_reads_the_branch_and_not_the_tag` | the tag's CONTEXT.md passed the check |
| `a_base_that_moves_after_the_resolve_changes_nothing` | on its control, since nothing called the hook yet: the base did not move |
| `current_checkout_names_the_branch_when_a_tag_shares_its_name` | it returned `heads/topic` |

**Three passed when first run**, so the classifier called them `unexpected_green`:

- `a_run_stacked_on_a_phase_branch_starts_in_both_fork_modes`: Task 1 had already made it work. Over the sources before Task 1 it fails in both modes, with `--no-worktree` on git's "already used by worktree".
- `current_checkout_keeps_the_commit_on_a_detached_head` and `a_branch_with_commits_is_kept_when_a_tag_shares_the_base_name`: they hold behaviour that existed before, the second one from plan 01. Each fails under a mutation, below.

## Verification

- Every test the plan names passes by exact name with `--no-tests=fail`.
- The CLI unit suite: 1285 passed, 3 skipped. `start_refusals_e2e`, `start_reachability_e2e` and `base_revision_e2e`: 40 passed. Twelve further integration files that start runs or scan the source: 160 passed. The remaining files and the doctests were left to the orchestrator's workspace run.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete`, `cargo deny check` and `doc_check`: clean. No `Cargo.toml` or `Cargo.lock` changed (T-56-SC), and `devflow-core` was not touched.
- `cargo mutants` was skipped, since it does not finish on this host. Twelve hand mutations were all caught: reading the base again, or passing it bare, at the reachability check and at each fork; the bare name at the REVIEWS.md check and at the runner's CONTEXT.md check; no recorded commit; checking the base out before the fork; no fallback for a detached HEAD; and a bare commit count in core.
- No property test is added here. The rule that the branch wins over any colliding name is plan 56-16's property, over these same functions.

## Decisions Made

- The moving-base test uses a hook compiled only into tests, the form `pause` already has in this file.
- Task 2 has no `feat` commit: its only change to `start_reserved` is the call of that hook.

## Deviations from Plan

**1. [Rule 1 - Bug] The first version of one test could not pass**
- **Found during:** Task 1
- **Issue:** `dd4504e` tested the CONTEXT.md and PLAN.md checks through a real start. No shipped driver declares that it needs an existing CONTEXT.md, so a start never runs them. The test had failed before the change for another reason, git's refusal of the ambiguous name.
- **Fix:** the REVIEWS.md case stayed a real start, and the CONTEXT.md case moved to the runner's check, which has a test driver. Both were shown to fail over the old sources before the implementation went back in.
- **Commit:** `1a4e623`

**2. [Rule 2 - Missing test] Two tests beyond the plan's list**, the two named above. The plan's truths cover these checks and no listed test did.

**3. An existing test follows the new calls.** `no_worktree_start_forks_the_feature_branch_from_the_configured_base` said it made the call `start` makes; it now makes the new ones. Its assertions are unchanged.

**Total deviations:** 1 test corrected, 2 tests added, 1 test updated. **Impact:** none on behaviour.

## Known Stubs

None.

## Issues Encountered

None.

## Next Phase Readiness

- **56-08:** a run started from now on has `base_fork_commit`. An older state does not.
- **56-09:** `base_ref_currency_within` and `fetch_within` still pass the bare base name and `origin/<base>` to git, so #207 is not closed by this plan alone.
- **56-11:** with no local `develop` and no configured base, a real start now stops with "cannot resolve the local branch `develop` to a commit", also with `--no-worktree`, where `git checkout develop` could create the branch from `origin/develop` before. A dry run still accepts it. That plan's refusal replaces both.
- In `start_reserved`, `base` is only a name after the resolve. A new check there takes `fork_point`.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The five files exist, the seven commits are ancestors of HEAD, and the coverage block classifies without errors.
