---
phase: 56-devflow-init-and-run-chaining
plan: 12
subsystem: cli
tags: [rust, cli, doctor, gitignore, setup, json, d-05, d-09, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-11: setup.rs with base_config and is_work_tree, and start's texts for a missing develop"
provides:
  - "devflow doctor: a setup section with five checks, each with what it read and a repair, and the JSON key setup"
  - "setup.rs for init: missing_ignore_lines (committed or proposed root rules), committed_ignore_files, tracked_derived_files, commits_ahead_of_origin, config_repair"
affects: [56-14, 56-15, 56-17]

actuals:
  tokens: 95000
  basis: touched
  tasks: 2
  commits: 6
plan_head_before: b2d916091329d84bebaaf7df5a6660487ff65dc7
plan_head_after: 3188d3777f02a0897289e4f7564a6eb9010c2774

tech-stack:
  added: []
  patterns:
    - "Ignore rules are judged by git itself, in a scratch repository that holds only the base's committed ignore files"
    - "Git's error text goes through without_absolute_paths before it reaches a finding"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/setup.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/preflight.rs
    - crates/devflow-cli/tests/doctor_json_e2e.rs
    - OPERATIONS.md

key-decisions:
  - "[auto] A setup check that cannot run because there is no base branch is info and starts with 'not checked'; one git could not answer is a problem or warning without a repair"
  - "[auto] A base with no origin/<base> in this clone counts as not ahead, and the line says there is nothing to compare with"
  - "[auto] doctor names git rm --cached with the directory and not each file below it, so no file name needs quoting"
  - "[auto] git branch <base> origin/<base> is not offered for a base named HEAD, because git makes no such branch"

patterns-established:
  - "An e2e test that claims a command writes nothing compares every file below the project, .git included, with maintenance.auto off in the fixture"

requirements-completed: ["#261"]

coverage:
  - id: D1
    description: "doctor judges the ignore rules on the base's committed tree: a topic checkout with all rules does not hide a base without them, and the other way round"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/doctor_json_e2e.rs#doctor_judges_the_base_and_not_the_topic_checkout"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/setup.rs#setup::tests::ignore_rules_are_judged_by_effect"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/setup.rs#setup::tests::exactly_the_absent_lines_are_missing"
        status: pass
    human_judgment: false
  - id: D2
    description: "The same check takes proposed bytes for the root .gitignore and keeps the nested files as committed, so init can ask before it writes"
    requirement: "#261"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/setup.rs#setup::tests::proposed_root_rules_are_judged_with_the_nested_files"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/setup.rs#setup::tests::the_ignore_files_that_decide_a_line_are_read"
        status: pass
    human_judgment: false
  - id: D3
    description: "Each of the five checks fails alone, names the branch or checkout it read, and gives a repair that depends on where the base came from"
    requirement: "#261"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/setup.rs#setup::tests::each_setup_check_fails_alone"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/setup.rs#setup::tests::the_repair_that_works_comes_first"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/setup.rs#setup::tests::the_git_repairs_clear_their_finding"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/doctor_json_e2e.rs#doctor_repairs_a_base_set_in_the_environment"
        status: pass
    human_judgment: false
  - id: D4
    description: "doctor exits 0 when a setup check fails and writes nothing in the project; the scratch directory is removed on every path"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/doctor_json_e2e.rs#doctor_exits_zero_with_a_failed_setup_check"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/setup.rs#setup::tests::the_scratch_directory_is_removed_on_every_path"
        status: pass
    human_judgment: false
  - id: D5
    description: "doctor --json has one key more, setup, null outside a git project"
    requirement: "#261"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::doctor_json_is_unchanged"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/doctor_json_e2e.rs#doctor_setup_is_null_outside_a_git_project"
        status: pass
    human_judgment: false

duration: 40min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 12: Doctor's setup section Summary

**`devflow doctor` checks a project's setup on the base branch's committed tree, with git itself judging the ignore rules, and names a repair for each of five checks; `--json` carries them under one new key, `setup`**

## Performance

- **Duration:** about 40 min
- **Started:** 2026-12-28T23:01:04Z
- **Completed:** 2026-12-28
- **Tasks:** 2 of 2
- **Files modified:** 5

## Accomplishments

- `doctor` has a setup section: base branch, devflow.toml, ignore rules, unpushed commits and clean checkout. Each line names the branch or checkout it read. The last two only warn.
- The ignore rules are judged by effect. Another spelling of a rule counts; a later or nested `!` rule takes it back; rules in the working tree, in `.git/info/exclude`, in a global ignore file or behind a symbolic link do not count.
- The same function judges proposed bytes for the root `.gitignore`, for `init`.
- The base's repair depends on the finding and on where the base came from: `devflow init`, `git branch <base> origin/<base>`, a corrected and committed config, a change in devflow.toml, or `unset DEVFLOW_BASE_BRANCH`.
- `doctor` writes nothing in the project, not even a refreshed git index, and exits 0 whatever it finds. Outside a git project `setup` is null and the text has no section.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. The base's ignore rules (tracer) | `11577bf` | `431d150` (feat) |
| 2. The other four checks, text and JSON | `363be4b` | `6fe0022` (feat) |

`995de8d` (test) steadies a fixture of Task 1. `3188d37` (test) runs the git commands the repairs name.

Task 1's gate was run again on `431d150` before Task 2 began. Three of its four tests passed at once; the e2e test failed once, for the reason under Issues Encountered, and passed from `995de8d` on.

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for these fourteen, and each failure was read.

| Test | How it failed |
|------|---------------|
| `ignore_rules_are_judged_by_effect`, `proposed_root_rules_are_judged_with_the_nested_files`, `exactly_the_absent_lines_are_missing` | the stub found nothing missing |
| `the_ignore_files_that_decide_a_line_are_read`, `tracked_derived_files_are_read_from_the_revision` | the stub listed no file |
| `the_scratch_directory_is_removed_on_every_path` | the stub gave no answer |
| `no_absolute_path_survives` | the path was still in the text |
| `doctor_judges_the_base_and_not_the_topic_checkout` | no `setup` array |
| `each_setup_check_fails_alone` | only the ignore check was there |
| `the_repair_that_works_comes_first`, `doctor_exits_zero_with_a_failed_setup_check` | no base branch check |
| `a_base_without_a_remote_branch_is_not_ahead` | the stub knew no count |
| `a_git_that_cannot_run_is_a_finding` | no section |
| `doctor_repairs_a_base_set_in_the_environment` | no `setup` array for a refused base |

`doctor_setup_is_null_outside_a_git_project` passed when first run (`unexpected_green`), because Task 1 already made the key null there. A hand mutation that gives an empty list instead makes it fail. `the_git_repairs_clear_their_finding` came after the implementation, so it has no RED run.

## Verification

- Every test the plan's `verify` blocks name passes by exact name with `--no-tests=fail`.
- 1527 tests passed, in two halves, on the code of `6fe0022`: the whole `devflow` unit suite, `doctor_json_e2e`, `doctor_antigravity`, `start_refusals_e2e`, `base_revision_e2e`, `phase7_cli`, `test_home_isolation`, the `discard` tests and core's `doc_check`. The other integration suites and the doctests are left to the orchestrator's workspace run. `3188d37` adds one unit test, which was run after it.
- The setup and doctor e2e tests also pass with `DEVFLOW_BASE_BRANCH=nope` in the shell.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete` and `cargo deny check` are clean. No `Cargo.toml` or `Cargo.lock` changed (T-56-SC). `devflow-core` did not change.
- `cargo mutants` was skipped, since it does not finish on this host. Eighteen hand mutations of the checks, the repairs and the scratch directory were tried. Three survived at first: two led to added test lines and are caught now; the third, reading a symlinked `.gitignore` as an empty file, changes no answer.
- Property test: `no_absolute_path_survives` (T-56-30) runs over generated paths. The ignore check is tested on all 32 sets of the five lines. The repairs are a small fixed table, which the example tests list.

## Decisions Made

See `key-decisions`. They are recorded in STATE.md.

## Deviations from Plan

**1. The JSON pins changed in Task 1**, not in Task 2, because the new key arrived there and the commit had to be green. `doctor_json_is_unchanged` now also pins one setup finding.

**2. `preflight.rs` changed, which the plan does not list.** `resolve_start_base` and doctor share the mapping of a base's source (`From<BaseBranchSource>`) and `setup::ref_exists`, which replaces `origin_branch_exists`. No text of `start` changed.

**3. [Rule 2 - Missing critical] `uncommitted_changes` passes `--no-optional-locks`.** A plain `git status` may rewrite the index, and `doctor` must write nothing. `discard` and the leftover check use the same function; they only read its count.

**4. [Rule 2 - T-56-30] Absolute paths are taken out of git's error text**, also in `base_config`, whose error `start` prints.

**5. [Rule 2 - Missing test] Tests beyond the plan's list:** `exactly_the_absent_lines_are_missing`, `the_ignore_files_that_decide_a_line_are_read`, `tracked_derived_files_are_read_from_the_revision`, `no_absolute_path_survives`, `the_repair_that_works_comes_first`, `the_git_repairs_clear_their_finding`, `a_base_without_a_remote_branch_is_not_ahead` and `a_git_that_cannot_run_is_a_finding`.

**6. A git that cannot run gives one failed finding** and not null, because null says the project is not a git project.

**Total deviations:** 6. None changes what the plan's checks report.

## Issues Encountered

- `doctor_judges_the_base_and_not_the_topic_checkout` failed in about one run of 25. `git commit` in the fixture starts `git maintenance` in the background, whose `maintenance.lock` below `.git` looked like a change made by `doctor`. The assertion now names the changed files, which showed it. With `maintenance.auto` off, 150 runs passed.
- **A rule was broken once.** I ran the built `devflow doctor .` in this worktree to look at the text. DevFlow maps a linked worktree to its main checkout, so the command read the main checkout, which these executor instructions forbid. `doctor` only reads, and no other command was run there.

## Known Limits

- `doctor` in a linked worktree of a project that has no `.devflow/` stays in that worktree, and still says "the primary checkout".
- A base branch that shares its name with a tag gets a push repair git may call ambiguous.
- The repair of a missing rule is `devflow init` also when a nested `!` rule is the cause. `init` refuses then and names the file (56-14).

## Known Stubs

None.

## Next Phase Readiness

- **56-14 and 56-15:** `missing_ignore_lines`, `committed_ignore_files`, `tracked_derived_files`, `commits_ahead_of_origin` and `config_repair` are ready. `branch_from_origin`, `untrack_command`, `another_base_repair` and `CORRECT_SETTINGS` hold the other repair texts; they are private to `setup.rs` and can be made `pub(crate)` so `init` prints the same words.
- `CommittedIgnoreFile` already has the mode and blob id that `init` compares with the index.
- `doctor` names `devflow init`, which does not exist yet, so it has to land before a release.
- **56-17:** the doctor row in OPERATIONS.md is done, without the name of the new verb.
- #261 stays open until `init` is done.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The five files exist, the six commits are ancestors of HEAD, and the coverage block classifies without errors.
