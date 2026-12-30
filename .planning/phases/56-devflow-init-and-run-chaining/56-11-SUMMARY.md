---
phase: 56-devflow-init-and-run-chaining
plan: 11
subsystem: cli
tags: [rust, cli, start, dry-run, preflight, planning-config, d-10, d-11, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-07: start resolves its base to one commit; 56-06: StartBase with its source and --base; 56-18: parked-run tests that carry a planning config"
provides:
  - "setup.rs: BaseConfig, base_config, base_config_problem and is_work_tree, the checks doctor and init share next"
  - "start and start --dry-run refuse a base without a usable planning config (auto), a missing local develop, and a directory that is not a git work tree"
  - "the runner's config refusal names the recorded base and devflow init"
affects: [56-12, 56-14, 56-15, 56-17]

actuals:
  tokens: 90000
  basis: touched
  tasks: 3
  commits: 7
plan_head_before: 254e1703ea73ee2c7c0379f2171baaaca0978329
plan_head_after: ed4f90a43c0055bd961935e38f2744a0b38d5a49

tech-stack:
  added: []
  patterns:
    - "A setup check takes a Revision, not a path, and returns Err when git could not answer"

key-files:
  created:
    - crates/devflow-cli/src/setup.rs
  modified:
    - crates/devflow-cli/src/main.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/preflight.rs
    - crates/devflow-core/src/config.rs
    - crates/devflow-cli/tests/start_refusals_e2e.rs

key-decisions:
  - "[auto] The planning config is read from the repository's root (ls-tree --full-tree), also when the project root is a directory below it, because a phase worktree has it there"
  - "[auto] The runner's refusal names no base when the state records none"

patterns-established:
  - "A refused real start is compared on refs, worktrees and the state file (start_snapshot); a refused dry run on all of .devflow/ and the refs (repo_snapshot)"

requirements-completed: ["#261"]

coverage:
  - id: D1
    description: "start --mode auto, real and dry, refuses a base whose tip has no planning config, one that does not parse, one that is not a JSON object and one git cannot read, names the base, its source and devflow init, and leaves nothing behind"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_auto_refuses_a_base_without_a_usable_config"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_auto_refuses_a_config_git_cannot_read"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/setup.rs#setup::tests::a_non_object_config_is_refused"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/setup.rs#setup::tests::only_a_json_object_is_usable"
        status: pass
    human_judgment: false
  - id: D2
    description: "In supervise mode the same finding is one note on stderr and the run starts"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_supervise_notes_an_unusable_config_and_starts"
        status: pass
    human_judgment: false
  - id: D3
    description: "A real start reads the commit it forks from, after the base was brought up to date; the dry run reads the local tip and says so"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#the_config_is_read_from_the_forked_commit"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::a_base_that_moves_after_the_resolve_changes_nothing"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#dry_run_with_reviews_names_the_reviews_check_as_not_checked"
        status: pass
    human_judgment: false
  - id: D4
    description: "A missing local develop is refused by start and its dry run before the currency check, with git branch develop origin/develop or devflow init as the way on"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_refuses_a_missing_develop_before_anything_else"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_names_the_remote_develop_when_it_exists"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::the_missing_develop_message_makes_no_merge_claim"
        status: pass
    human_judgment: false
  - id: D5
    description: "A directory that is not a git work tree is refused first, by both starts, and gets no .devflow/"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_refuses_a_directory_that_is_not_a_work_tree"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_says_when_git_cannot_be_run"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::start_refuses_a_plain_directory_before_the_user_manager_probe"
        status: pass
    human_judgment: false
  - id: D6
    description: "The runner's config check accepts what it accepted and names the recorded base and devflow init when it refuses"
    requirement: "#261"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::the_runner_check_reads_the_worktree_and_not_the_primary_checkout"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::the_runner_check_still_accepts_any_json_value"
        status: pass
    human_judgment: false

duration: 40min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 11: Start refusals before the fork Summary

**`devflow start` and its dry run refuse a base without a JSON-object `.planning/config.json` (auto mode), a repository without a local `develop`, and a directory without git, each before a branch, worktree or state is left behind**

## Performance

- **Duration:** about 40 min
- **Started:** 2026-12-28T22:11:10Z
- **Completed:** 2026-12-28
- **Tasks:** 3 of 3
- **Files modified:** 6

## Accomplishments

- An auto start whose base has no planning config, an unparsable one, or one that is not a JSON object is refused before the fork. The message names the base, where its name came from and `devflow init`. A config git cannot read is refused too, with git's error.
- In supervise mode the same finding is one `note:` line on stderr, and the run starts.
- A real start reads the commit it forks from, after the base was brought up to date. The dry run reads the local tip, and its "not checked" line says so.
- A missing local `develop` is refused by the real start and the dry run with the same text, before any fetch. It names `git branch develop origin/develop` when this clone has that remote branch, and `devflow init` otherwise.
- Outside a git work tree both starts refuse before the user-manager probe and the phase's holder, so no `.devflow/` is left there. A git that cannot run gets a text of its own.
- The runner's own config refusal names the recorded base and `devflow init`. What it accepts is unchanged.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. A base without a usable planning config (tracer) | `577a01e` | `f09c4e7` (feat) |
| 2. A missing develop and a directory without git | `8219274` | `373a7de` (feat) |
| 3. The runner's message and the fixtures | `86c234a` | `0da1fec` (feat) |

`ed4f90a` (test) covers a case a hand mutation got past. Task 1's gate passed on the code of `f09c4e7` before Task 2 began.

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for these sixteen, and each failure was read.

| Test | How it failed |
|------|---------------|
| `a_non_object_config_is_refused`, `the_config_is_read_from_the_repository_root`, `only_a_json_object_is_usable` | the stub called every config an object |
| `every_unusable_config_names_the_base_its_source_and_the_fix` | no text |
| `start_auto_refuses_a_base_without_a_usable_config`, `the_config_is_read_from_the_forked_commit` | the dry run passed |
| `start_supervise_notes_an_unusable_config_and_starts` | no note |
| `dry_run_with_reviews_names_the_reviews_check_as_not_checked` | the old skipped-checks line |
| `only_a_work_tree_is_a_work_tree` | the stub called a plain directory a work tree |
| `the_missing_develop_message_makes_no_merge_claim` | no text |
| `start_refuses_a_plain_directory_before_the_user_manager_probe` | the user-manager refusal came first |
| `start_refuses_a_missing_develop_before_anything_else`, `start_names_the_remote_develop_when_it_exists` | the dry run passed, and the real start said the branches had diverged |
| `start_refuses_a_directory_that_is_not_a_work_tree` | the start failed later, on resolving `develop` |
| `start_says_when_git_cannot_be_run` | a bare "failed to execute git" |
| `the_runner_check_reads_the_worktree_and_not_the_primary_checkout` | the refusal named neither the base nor `devflow init` |

`the_runner_check_still_accepts_any_json_value` and the edited fixture of `start_refuses_an_absent_user_manager_naming_lingering` passed when first run (`unexpected_green`); they hold behaviour the plan wants unchanged. `start_auto_refuses_a_config_git_cannot_read` was added after the implementation, so it has no RED run; a hand mutation that reads an unreadable config as missing makes it fail.

## Verification

- Every test the plan's `verify` blocks name passes by exact name with `--no-tests=fail`.
- The whole `devflow` package: 875 integration tests and 1319 unit tests passed, run in parts on the code of `0da1fec`. `devflow-core --lib`: 1525 passed. `ed4f90a` changes one unit test, which was run again. The doctests were left to the orchestrator's workspace run.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete` and `cargo deny check`: clean. No `Cargo.toml` or `Cargo.lock` changed (T-56-SC). In `devflow-core` only a doc comment changed.
- `start_reachability_e2e.rs`, `stop_notify_e2e.rs`, `gate_wedge_e2e.rs` and `gate_notify_persist_e2e.rs` are unchanged, and pass.
- `cargo mutants` was skipped, since it does not finish on this host. Nineteen hand mutations of the config check, its two call sites, the work-tree check, the base refusal and the runner's message were tried. One survived (the start judging the base read again instead of the commit it resolved); `ed4f90a` catches it.
- Property test: `only_a_json_object_is_usable` checks the config rule over generated JSON values, cut-off text and arbitrary bytes. The other rules have small finite domains, which the example tests list.

## Decisions Made

See `key-decisions`. Both are recorded in STATE.md.

## Deviations from Plan

**1. A second unit test needed a repository.** `commands::tests::a_start_that_fails_after_reserving_gives_the_reservation_back` is about a failed start giving its phase reservation back. It started in a plain directory, so it now got the work-tree refusal before it reserved. Its root is a repository now; its assertions are unchanged. Commit `373a7de`.

**2. `a_base_that_moves_after_the_resolve_changes_nothing` starts in auto mode now**, and the commit that moves the base also drops the config. Its assertions stay, and it gained a control. Commit `ed4f90a`.

**3. [Rule 2 - Missing test] Tests beyond the plan's list:** the unreadable config, the config below the repository's root, the texts, the proptest, `only_a_work_tree_is_a_work_tree`, the plain directory before the manager probe, and git that cannot run.

**4. Two test edits after RED, in `f09c4e7`.** The real start also warns that no `origin` is configured, so the config refusals are compared on their `error:` line and not on all of stderr. The fast-forward case needed the base not checked out.

**5. `gsd_derived_paths_warning` uses `setup::is_work_tree`** instead of its own copy of the same git call.

**6. `phase7_cli.rs` was not changed.** It already commits a config, and it passes.

**Total deviations:** 6, none in what is refused.

## Known Limits

- When the dry run refuses because the local base lacks the config, it uses the real start's words and does not add that the base was not brought up to date. A real start may then pass, when the remote base has the config. The sentence about the local tip is on the line a passing dry run prints.
- A `.planning/config.json` committed as a symbolic link reads as "does not parse", because git shows the link's target. The runner would follow the link.
- A repository git refuses to open, for example over its ownership, is reported as not a work tree, as the plan defines it.

## Known Stubs

None.

## Issues Encountered

None in the code. The commit guard in the agent's own setup twice refused a command that held both a heredoc and a commit; the commits were made in commands of their own.

## Next Phase Readiness

- **doctor and init plans:** `setup::base_config`, `base_config_problem` and `is_work_tree` are ready to call. `devflow init` does not exist yet, and these refusals already name it, so it has to land before a release.
- **56-17:** OPERATIONS.md needs the three refusals, the supervise note and the dry run's one read of the base's local tip.
- #261 stays open until `init` and `doctor` are done.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The six files exist, the seven commits are ancestors of HEAD, and the coverage block classifies without errors.
