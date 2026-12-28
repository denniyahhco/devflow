---
phase: 56-devflow-init-and-run-chaining
plan: 06
subsystem: cli
tags: [rust, cli, start, base-branch, d-12, d-13, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-02 and 56-03: the main.rs, preflight.rs and commands.rs this plan builds on"
provides:
  - "devflow start --base <BRANCH>, for one run, with --no-worktree and --dry-run"
  - "preflight::StartBase, StartBaseSource (Flag, Environment, File, Default) with label(), and resolve_start_base(project_root, flag)"
  - "commands::ensure_base_is_a_local_branch(project_root, base, source): the refusal names where the base came from"
affects: [56-07, 56-11, 56-12, 56-14, 56-17]

actuals:
  tokens: 55000
  basis: touched
  tasks: 2
  commits: 4
plan_head_before: d69e99648bf2c6b7c9f3d74516d9721d8cc4355d
plan_head_after: e1be8178ae35fc13cf5a80006564204708c2d46b

tech-stack:
  added: []
  patterns:
    - "start resolves its base once into a StartBase; the value and its source travel together"
    - "With --base the configured base is never read, so a bad value the flag outranks cannot refuse or warn"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/main.rs
    - crates/devflow-cli/src/preflight.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/tests/start_refusals_e2e.rs
    - OPERATIONS.md

key-decisions:
  - "[auto] A --base value that fails validation is refused with the prefix `--base: `, as core prefixes DEVFLOW_BASE_BRANCH and devflow.toml"
  - "[auto] With a leftover worktree or branch, start names the --base value in the leftover refusal without checking it first, because the run guards answer before the base checks"

patterns-established:
  - "A base refusal takes its source label from StartBaseSource::label()"

requirements-completed: ["#186"]

coverage:
  - id: D1
    description: "devflow start --base forks one run from the named branch, in a worktree or with --no-worktree, and records it, with devflow.toml untouched"
    requirement: "#186"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_base_forks_from_the_named_branch"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_base_with_no_worktree_forks_from_the_named_branch"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#dry_run_with_base_names_the_flags_branch"
        status: pass
    human_judgment: false
  - id: D2
    description: "The start note says the run forks from the base and is measured against it, with its source, for --base develop too"
    requirement: "#186"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_base_develop_names_its_source"
        status: pass
    human_judgment: false
  - id: D3
    description: "The order is --base, DEVFLOW_BASE_BRANCH, devflow.toml, develop, and a bad value the flag outranks causes no output"
    requirement: "#186"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::start_base_outranks_the_environment_and_the_file"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_base_is_silent_about_bad_values_it_outranks"
        status: pass
    human_judgment: false
  - id: D4
    description: "--base is refused as a configured base is, naming --base, after the run guards; resume has no --base"
    requirement: "#186"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_base_refuses_what_a_configured_base_refuses"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::start_base_accepts_only_the_exact_name_of_a_local_branch"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::ensure_base_is_a_local_branch_rejects_commit_ish_that_is_not_a_local_branch"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#run_guards_refuse_before_the_base_check"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#resume_has_no_base_flag"
        status: pass
    human_judgment: false

duration: 17min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 06: start --base for one run Summary

**`devflow start --base <branch>` forks one run from a named local branch, ahead of `DEVFLOW_BASE_BRANCH` and `devflow.toml`, and every base note and refusal now says where the base came from**

## Performance

- **Duration:** about 17 min
- **Completed:** 2026-12-28
- **Tasks:** 2 of 2
- **Files modified:** 5

## Accomplishments

- `--base` decides the fork of one run in both fork modes and in the dry run, and the run records it. `devflow.toml` is not written, and without the flag the checked-out branch is never used.
- The start note reads "the run forks from `X` and is measured against it (source: `--base`)". It no longer speaks of merging back, and it is printed for `--base develop` too.
- A bad base in the environment or the file is neither refused nor warned about when `--base` outranks it, also with a leftover phase worktree. A `devflow.toml` that does not parse is still refused.
- `main`, an empty name, `-x`, a commit ID, `refs/heads/main`, `other~1` and a missing branch are refused, each with its own text naming `--base`. The live, finished and leftover guards still answer first.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. start --base forks a real run (tracer) | `901f1ef` | `eebab2b` |
| 2. Order, refusals and silence | `8395243` | `e1be817` |

The Task 1 chain was run again after its commit, as the tracer gate, and passed.

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for these six, and each failure was read.

| Test | How it failed |
|------|---------------|
| the four Task 1 tests | the start or dry run was refused: "unexpected argument '--base' found" |
| `start_base_refuses_what_a_configured_base_refuses` | the refusal of `main` did not begin with `--base: ` |
| `ensure_base_is_a_local_branch_rejects_commit_ish_that_is_not_a_local_branch` (edited) | the text said "configured base branch" and named no source |

**Passed when first run**, so the classifier called them `unexpected_green`: `start_base_outranks_the_environment_and_the_file`, `start_base_is_silent_about_bad_values_it_outranks`, `run_guards_refuse_before_the_base_check`, `resume_has_no_base_flag` and the added property test. The plan puts the behaviour they hold in Task 1, or it held before. The mutations below make the first three and the property test fail. `resume_has_no_base_flag` had no mutation; its assertion is clap's own unknown-argument text.

## Verification

- Every test the plan names passes by exact name with `--no-tests=fail`, `start_writes_no_stdout_line_before_its_follow` and `a_dry_run_refuses_an_unresolvable_base_like_start` included, both unedited.
- The CLI unit suite with nine integration files that start runs or scan the source (`start_refusals_e2e`, `start_reachability_e2e`, `phase7_cli`, `start_lock_e2e`, `removed_surface_scan`, `test_home_isolation`, `help_snapshot`, `no_auto_answer_flag_e2e`, `fallback_agent_config`): 1433 passed, 12 skipped. `doc_check`: 25 passed. The other integration files and the doctests were left to the orchestrator's workspace run.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete` and `cargo deny check`: clean. No `Cargo.toml` or `Cargo.lock` changed (T-56-SC), and `devflow-core` was not touched.
- `cargo mutants` was skipped, since it does not finish on this host. Ten hand mutations were all caught: the guards warning through `for_project`, the guards ignoring the flag, the flag dropped in the dry run or in the real start, no note for `--base develop`, no validation, no local-branch check, the environment labelled as the file, the configured base read despite the flag, and the base checked before the guards.

## Decisions Made

- A value that fails validation is refused as `--base: <reason>`, in the form core uses for the other two sources.
- With a leftover worktree or branch, the leftover refusal names the `--base` value as given, valid or not, because D-12 keeps the guards first. The start after the discard checks it.

## Deviations from Plan

**1. [Rule 2 - Missing test] One property test beyond the plan's list**
- `start_base_accepts_only_the_exact_name_of_a_local_branch` holds T-56-14 and T-56-15 over any text: `--base` is accepted only when it is exactly the name of a local branch other than `main`.
- It sits in `preflight.rs`, because the package has no library a `tests/*_properties.rs` file could call.
- **Commit:** `8395243`

**2. The Task 2 RED commit holds a stub parameter** in `ensure_base_is_a_local_branch`, as the plan allows, so that the edited test failed on its assertion and not on a compile error.

**Total deviations:** 1 added test, 1 stub removed by the next commit. **Impact:** none on behaviour.

## Known Stubs

None.

## Issues Encountered

None.

## Next Phase Readiness

- **56-07:** `start_reserved` holds the resolved `StartBase`; the fork still goes by branch name, and `--no-worktree` still checks the base out first.
- **56-11:** the exemption for `StartBaseSource::Default` is in one `if` at the end of `resolve_start_base`.
- **56-17:** the `DEVFLOW_BASE_BRANCH` row, the README row, `configuration.md`'s flag table and `unattended-mode.md` do not mention `--base` yet. Only the `devflow start` row in OPERATIONS.md does.
- `config::validate_base_branch` in core still says DevFlow refuses to "merge phase work into" `main`. This plan did not list that file.
- No plan of this phase lists CHANGELOG.md, so `--base` has no entry there.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The five modified files exist, the four commits are ancestors of HEAD, and the coverage block classifies without errors.
