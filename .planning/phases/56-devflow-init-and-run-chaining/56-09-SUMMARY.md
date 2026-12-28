---
phase: 56-devflow-init-and-run-chaining
plan: 09
subsystem: cli
tags: [rust, cli, start, currency, fetch, refusal, worktree, d-13, d-14, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-01: git::Revision; 56-07: start forks from and records the commit of refs/heads/<base>, and the e2e file base_revision_e2e.rs"
provides:
  - "The base currency check fetches refs/heads/<base> and compares it with refs/remotes/origin/<base>"
  - "preflight::BaseHolder and base_holder; stale_base_message takes the holder; new diverged_base_message"
affects: [56-16, 56-17]

actuals:
  tokens: 48000
  basis: touched
  tasks: 2
  commits: 4
plan_head_before: a65db2fecc98e7d0c3ab2a64e0a17f8fdcb632b1
plan_head_after: b31df7f69af7f14774d724a9b9af049cb1eaa992

tech-stack:
  added: []
  patterns:
    - "A test of a refusal takes the command out of the message and runs it through sh"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/preflight.rs
    - crates/devflow-cli/tests/base_revision_e2e.rs

key-decisions:
  - "[auto] A holder's path that is special to the shell is printed in single quotes, so the copied command runs as printed"
  - "[auto] With no holder, or when git cannot list the worktrees, both refusals keep their old text word for word, as the plan says"

patterns-established:
  - "The invariant 'a colliding ref changes nothing' is tested over its whole finite domain instead of by generated cases"

requirements-completed: ["#207", "#186"]

coverage:
  - id: D1
    description: "A tag at the remote, or a tag or other ref in the clone, with the base's name or origin/<base>'s, does not change whether the base reads as current, ahead, behind or diverged"
    requirement: "#207"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::currency_sees_a_moved_remote_branch_behind_a_remote_tag"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::currency_ignores_a_local_tag_named_like_the_base"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::no_colliding_ref_changes_the_currency_answer"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::currency_is_undeterminable_in_a_single_branch_clone_of_another_branch"
        status: pass
    human_judgment: false
  - id: D2
    description: "A start over a stale base whose remote has a tag of its name fast-forwards the base and forks from the remote branch's tip"
    requirement: "#207"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/base_revision_e2e.rs#a_stale_base_is_fast_forwarded_and_the_run_forks_from_its_new_tip"
        status: pass
    human_judgment: false
  - id: D3
    description: "The command in the stale and in the diverged refusal runs as printed while a worktree, or the primary checkout, holds the base"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::the_stale_refusal_command_works_while_a_worktree_holds_the_base"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::the_diverged_refusal_command_works_while_a_worktree_holds_the_base"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::refusals_name_the_primary_checkout_when_it_holds_the_base"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::shell_word_reads_back_as_the_same_word"
        status: pass
    human_judgment: false
  - id: D4
    description: "Neither refusal contains an absolute path, with the holder under the project root or outside it"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::currency_messages_contain_no_absolute_path"
        status: pass
    human_judgment: false

duration: 12min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 09: Currency from branches, refusals with a working command Summary

**`devflow start` fetches and compares the base by its full refs, so a same-named tag cannot hide a moved branch, and its stale and diverged refusals name a `git -C <relative path>` command that runs where the base is checked out**

## Performance

- **Duration:** about 12 min
- **Completed:** 2026-12-28
- **Tasks:** 2 of 2
- **Files modified:** 2

## Accomplishments

- A tag at the remote with the base's name no longer makes a stale base read as current. Before, the fetch brought the tag, succeeded, and left the remote-tracking ref where it was.
- A tag or other ref in the clone, named like the base or like `origin/<base>`, no longer changes the answer either.
- The stale refusal names `git -C <path> merge --ff-only origin/<base>` and the diverged one `git -C <path> merge origin/<base>`, with a pull request as the way for a protected base. The path is relative to the project root, and `.` is the root itself.
- A holder outside the project is described ("in the worktree that has `<base>` checked out"), so no absolute path is printed.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. Currency is read from branches (tracer) | `49697e6` | `7b830cc` (fix) |
| 2. Refusals that name a working command | `99c7796` | `b31df7f` (feat) |

The three Task 1 tests were run again after `7b830cc`, as the tracer gate, and passed.

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for these nine, and each failure was read.

| Test | How it failed |
|------|---------------|
| `currency_sees_a_moved_remote_branch_behind_a_remote_tag` | `Current`, not `Behind { count: 2 }` |
| `currency_ignores_a_local_tag_named_like_the_base` | `Behind { count: 1 }`, not `Current` |
| `no_colliding_ref_changes_the_currency_answer` | wrong answers for the tag in the remote and for each colliding ref in the clone |
| `a_stale_base_is_fast_forwarded_and_the_run_forks_from_its_new_tip` | forked at and recorded the old tip |
| `the_stale_refusal_command_works_while_a_worktree_holds_the_base` | the named command failed: "already used by worktree" |
| `the_diverged_refusal_command_works_while_a_worktree_holds_the_base` | the same |
| `refusals_name_the_primary_checkout_when_it_holds_the_base` | the old checkout chain, not `git -C . merge` |
| `currency_messages_contain_no_absolute_path` | the message did not name the holder |
| `shell_word_reads_back_as_the_same_word` | a stub without quoting lost the word `;` |

`currency_is_undeterminable_in_a_single_branch_clone_of_another_branch` passed when first run (`unexpected_green`). It holds behaviour the plan wants unchanged, and settles research assumption A5 for a clone of another branch.

## Verification

- All seven tests the plan names pass by exact name with `--no-tests=fail`.
- The CLI unit suite with `removed_surface_scan`, `start_refusals_e2e`, `base_revision_e2e`, `start_reachability_e2e`, `hermetic_spawn_sites`, `git_env_hermeticity` and `test_home_isolation`: 1360 passed, 7 skipped. `doc_check` in `devflow-core`: 25 passed. The remaining integration files and the doctests were left to the orchestrator's workspace run.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete` and `cargo deny check`: clean. No `Cargo.toml` or `Cargo.lock` changed (T-56-SC), and `devflow-core` was not touched.
- `cargo mutants` was skipped, since it does not finish on this host. Twelve hand mutations of the refs, the holder and the commands were tried. Eleven were caught at once. The bare name in the `rev-parse` survived Task 1's tests, so the single-branch test got a local tag named `origin/develop`, which catches it.
- Property tests: `shell_word` has a proptest that reads each word back through `sh`. The rule that a colliding ref changes no answer has a small finite domain, so one test covers all of it (four answers, each colliding ref, each commit involved); plan 56-16 adds the generated branch names.

## Decisions Made

- A holder's path with a character special to the shell is printed in single quotes.
- With no holder both refusals keep their old text word for word.

## Deviations from Plan

**1. [Rule 2 - Missing critical] Shell quoting of the holder's path.** The plan does not mention it, but a path with a space would have made the printed command fail. It is a private function with a property test. Commit `b31df7f`.

**2. [Rule 2 - Missing test] Three tests beyond the plan's list:** `no_colliding_ref_changes_the_currency_answer`, `currency_is_undeterminable_in_a_single_branch_clone_of_another_branch` and `shell_word_reads_back_as_the_same_word`.

**3. Two existing tests changed in Task 2.** `currency_message_contains_no_absolute_path` is replaced by the plan's `currency_messages_contain_no_absolute_path`, which covers both messages. `a_remote_that_is_behind_still_warns` passes the new holder argument. No existing currency test was edited in Task 1.

**Total deviations:** 1 small function and 3 tests added. **Impact:** none on scope.

## Known Limits

- **A holder whose directory was deleted without `git worktree prune`** is still listed by git, and git still refuses to check the base out (probed). The refusal then names `git -C <deleted path> …`, which fails because the directory is not there. The old text failed there too. `git worktree prune` clears it. The plan fixes three holder cases, so this one was left out.
- The fast-forward still checks and writes in separate steps (#653), as the plan says.

## Known Stubs

None.

## Issues Encountered

None.

## Next Phase Readiness

- **56-16:** the currency check has no bare revision left. The no-holder texts and the "could not fetch" warning still print `origin <base>` and `origin/<base>` for the operator; the source scan should read those as text.
- #207 is not closed by this plan alone; 56-16 holds the scan and the property.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

Both files exist, the four commits are ancestors of HEAD, and the coverage block classifies without errors.
