---
phase: 56-devflow-init-and-run-chaining
plan: 15
subsystem: cli
tags: [rust, cli, init, setup, gitignore, refusals, retry, d-05, d-07, d-08, d-24, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-14: init.rs with decide and write, and the e2e helpers snapshot, refused, follow and install_hook"
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-12: setup.rs with missing_ignore_lines, tracked_derived_files and the git rm --cached line"
provides:
  - "decide: twelve checks in the plan's order, each with its own message, before init changes anything"
  - "is_committed_or_target: .gitignore is accepted, in the index and on disk, only as the base has it or as init would write it"
  - "already set up: exit 0 and no change, whatever the checkout is busy with"
  - "A failed commit names the exact devflow init line to run again"
affects: [56-17]

actuals:
  tokens: 85000
  basis: touched
  tasks: 2
  commits: 5
plan_head_before: 9911d9ef32d5cf6cce3cce3c24505931a7726980
plan_head_after: 98d010f20f58c989c03cff9f32b08df9bae6332e

tech-stack:
  added: []
  patterns:
    - "Checks that ask whether the setup can work come before 'already set up'; checks that protect a write come after it"
    - "A rule that says what git would do is tested against git's own answer"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/init.rs
    - crates/devflow-cli/src/setup.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/pipeline_outcomes.rs
    - crates/devflow-cli/tests/init_e2e.rs
    - OPERATIONS.md

key-decisions:
  - "[auto] init also refuses while a runner that let go of its lock is still exiting, because it may still use the checkout"
  - "[auto] A set-up project still gets the push line when origin lacks a commit of the base, since D-03 asks for it whenever the base is ahead"
  - "[auto] A dirty-tree refusal names the first five files and counts the rest, as doctor does"

patterns-established:
  - "refused_by takes the command and every directory whose snapshot must not change"

requirements-completed: ["#261"]

coverage:
  - id: D1
    description: "init refuses a subdirectory, a linked worktree, a bare repository, a directory without git, a detached HEAD and a repository without a commit, each with its own message and an unchanged snapshot"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_refuses_the_wrong_place"
        status: pass
    human_judgment: false
  - id: D2
    description: "init refuses a dirty tree and names the files, a changed GSD runtime file included, and leaves out exactly the untracked files its new rules cover"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_refuses_a_dirty_tree_naming_the_files"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/init.rs#init::tests::a_path_is_covered_exactly_when_git_would_ignore_it"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#a_hand_written_devflow_toml_is_accepted"
        status: pass
    human_judgment: false
  - id: D3
    description: "A base that is not checked out is refused only when it needs the ignore commit; otherwise init writes devflow.toml alone"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_refuses_when_the_base_is_not_checked_out"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_on_a_topic_checkout_writes_only_the_config"
        status: pass
    human_judgment: false
  - id: D4
    description: "init refuses while a run is live, while its runner is still exiting, and when liveness cannot be read"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_refuses_while_a_run_is_live"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/init.rs#init::tests::an_unreadable_liveness_is_a_refusal"
        status: pass
    human_judgment: false
  - id: D5
    description: "Another DEVFLOW_BASE_BRANCH and a derived file tracked on the base are refused with the command that fixes them, also in a set-up project for the first"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_refuses_a_differing_environment_base"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_refuses_a_derived_file_tracked_on_the_base"
        status: pass
    human_judgment: false
  - id: D6
    description: "After a commit git refused, init names the line to run again, and that run commits each rule once; a .gitignore with any other content, in the index or on disk, is refused and kept"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#a_rejecting_hook_then_a_second_init_ends_set_up"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/init.rs#init::tests::only_the_committed_or_target_bytes_are_accepted"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#a_staged_custom_gitignore_is_refused_under_a_matching_file"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#a_gitignore_with_other_edits_is_still_dirty"
        status: pass
    human_judgment: false
  - id: D7
    description: "On a set-up project init says already set up, changes nothing and exits 0; a broken devflow.toml, a broken planning config and rules on a topic branch only never count as set up"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#a_set_up_project_is_left_alone"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#a_broken_planning_config_is_refused_before_set_up_and_before_a_retry"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#rules_only_on_a_topic_checkout_do_not_count_as_set_up"
        status: pass
    human_judgment: false
  - id: D8
    description: "Two inits at the same time leave one ignore commit and one base_branch line"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#two_inits_at_once_leave_one_commit_and_one_line"
        status: pass
    human_judgment: false

duration: 45min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 15: init refusals, retry and "already set up" Summary

**`devflow init` now runs twelve ordered checks before it changes anything, finishes the setup when it is run again after a refused commit, and says "already set up" when nothing is left to do**

## Performance

- **Duration:** about 45 min
- **Started:** 2026-12-29T00:55:06Z
- **Completed:** 2026-12-28 (local date)
- **Tasks:** 2 of 2
- **Files:** 6 modified

## Accomplishments

- `init` takes only the top of the main work tree, with a branch and a commit. Each wrong place has its own message.
- It stops for a live run, an unreadable run state, a dirty tree, another `DEVFLOW_BASE_BRANCH`, and a derived file that the base tracks. Each message says what to do, and every refusal test compares a snapshot of the checkout.
- A base that is not checked out is refused only when `init` has a commit to make. Otherwise it writes `devflow.toml` alone.
- After a commit that git refused, `init` names the exact line to run again. That run commits each rule once.
- `.gitignore` is accepted only as the base has it or as `init` would write it, in the index and on disk. An operator's staged edit under a matching file is refused and kept.
- On a set-up project `init` says so and changes nothing, also with a changed file, another branch checked out or a live run. A broken planning config or `devflow.toml` is refused before that.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. Refuse the wrong place and the wrong state (tracer) | `34d4b5d` | `aeceabb` (feat) |
| 2. Retry after a rejected commit, and "already set up" | `47d5a98` | `a209b42` (feat) |

`98d010f` (test) adds three cases that hand mutations got past. Task 1's checks ran again after its commit and passed before Task 2 began.

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for each of these, and each failure was read.

| Task | Tests |
|------|-------|
| 1 | `init_refuses_the_wrong_place`, `init_refuses_a_dirty_tree_naming_the_files`, `init_refuses_when_the_base_is_not_checked_out`, `init_refuses_a_differing_environment_base`, `init_refuses_a_derived_file_tracked_on_the_base`, `init_refuses_while_a_run_is_live`, `an_unreadable_liveness_is_a_refusal` |
| 2 | `a_rejecting_hook_then_a_second_init_ends_set_up`, `a_gitignore_with_other_edits_is_still_dirty`, `a_staged_custom_gitignore_is_refused_under_a_matching_file`, `only_the_committed_or_target_bytes_are_accepted`, `a_set_up_project_is_left_alone`, `a_broken_planning_config_is_refused_before_set_up_and_before_a_retry`, `rules_only_on_a_topic_checkout_do_not_count_as_set_up`, `init_prints_the_push_line_when_the_base_is_ahead` |

- Four of Task 2's tests failed on their control or on the new "already set up" text, because their refusals already worked: `a_gitignore_with_other_edits_is_still_dirty`, `a_staged_custom_gitignore_is_refused_under_a_matching_file`, `a_broken_planning_config_…` and `rules_only_on_a_topic_checkout_…`. Mutations of the rules they hold make each of them fail.
- Three tests passed when first run: `init_on_a_topic_checkout_writes_only_the_config`, `a_hand_written_devflow_toml_is_accepted` and `two_inits_at_once_leave_one_commit_and_one_line`. Plan 14's code already behaved that way. A mutation of check 11 makes the first fail. The other two have no mutation that aims at them.
- The property test came with the GREEN commit and has its own control instead of a RED run.

## Verification

- Every test that the plan's `verify` blocks name passes by exact name with `--no-tests=fail`.
- The whole `devflow` unit suite on the code of `a209b42`: 1345 passed. After it only tests changed, and the `init` unit tests and `init_e2e` ran again on those: 39 passed.
- On `98d010f`: 14 integration files the change can reach, 179 passed; `devflow-core --lib`, 1525 passed, the source scans and `doc_check` included. The other suites and the doctests are left to the orchestrator's workspace run.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete` and `cargo deny check` are clean. `Cargo.toml`, `Cargo.lock` and `devflow-core` did not change (T-56-SC).
- `cargo mutants` was skipped, since it does not finish on this host. Of 25 hand mutations of the checks and their order, the tests catch 24. Four survived at first; three led to the cases in `98d010f`. The fourth is equivalent: an absent `.gitignore` has been judged by the index and mode rules before the changed line is reached.
- Property test: for generated paths, `init` leaves an untracked file out of the clean-tree check exactly when `git check-ignore` ignores it under the lines `init` adds. The control, a rule that compares only how a path starts, finds a counterexample.
- `two_inits_at_once_leave_one_commit_and_one_line` ran 30 times without a failure. It shows the end state and does not force a particular interleaving.

## Decisions Made

See `key-decisions`. They are recorded in STATE.md.

## Deviations from Plan

**1. `setup.rs` and `OPERATIONS.md` changed, which the plan does not list.** `init` and `doctor` now share the text that names the `git rm --cached` line, and `quoted_list` is crate-visible. The OPERATIONS.md row for `init` describes the refusals and the second run.

**2. [Rule 2 - Missing test] Tests beyond the plan's list:** the property test on covered paths, the two inits at once, more states in the `.gitignore` table, and the push line on a set-up project.

**3. A plan 14 unit test changed.** `a_devflow_toml_init_cannot_edit_is_refused` staged a `devflow.toml` and expected `init` to go on. A staged file is now a dirty tree, so the test commits it first.

**Total deviations:** 3. None changes the scope.

## Known Limits

- A process that switches the checkout between the checks and the commit is not stopped (T-56-50, accepted). `init` then sees that the base still lacks the rules and names the commit.
- When two inits run at once, one of them may stop with a message. Running `init` again finishes the job.
- Without a systemd user manager, the note that only the runner lock was read is printed once for each phase with run files.

## Known Stubs

None.

## Next Phase Readiness

- **56-17:** `docs/guides/quickstart.md` and `docs/guides/configuration.md` still say that no init step is needed. The OPERATIONS.md row is up to date. The README.md row did not need a change.
- `init` does what #261 asks for. The guides are what is left of it in this phase.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The files exist, the five commits are ancestors of HEAD, and the coverage block classifies without errors.
