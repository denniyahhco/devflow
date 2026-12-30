---
phase: 56-devflow-init-and-run-chaining
plan: 14
subsystem: cli
tags: [rust, cli, init, setup, gitignore, toml, base-branch, d-02, d-04, d-08, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-12: setup.rs with missing_ignore_lines, committed_ignore_files, commits_ahead_of_origin, config_repair and doctor's setup section"
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-11: base_config and start's texts for a missing develop"
provides:
  - "devflow init [--base <branch>] [PROJECT]: chooses the base, commits the missing ignore rules, writes base_branch to devflow.toml"
  - "init.rs: decide (reads only, gives a Plan or a Refusal) and write (reports by how far it got)"
  - "tests/init_e2e.rs: GSD project fixtures and the helpers snapshot, refused, init_ok, install_hook, doctor_setup and start_refusal, for plan 15"
affects: [56-15, 56-17]

actuals:
  tokens: 90000
  basis: touched
  tasks: 3
  commits: 6
plan_head_before: 5e40f7a47682d9b9347c2d7a82030a3150498bbf
plan_head_after: 39825e12a03aac62f66a7c146e45af8d9ccdbe5b

tech-stack:
  added: []
  patterns:
    - "init decides everything first and writes last, so a refusal is always a refusal before any change"
    - "Whether init made a commit is read from HEAD, and one place turns that into the text"

key-files:
  created:
    - crates/devflow-cli/src/init.rs
    - crates/devflow-cli/tests/init_e2e.rs
  modified:
    - crates/devflow-cli/src/main.rs
    - crates/devflow-cli/src/setup.rs
    - crates/devflow-cli/tests/snapshots/devflow-help.txt
    - ARCHITECTURE.md
    - OPERATIONS.md
    - README.md

key-decisions:
  - "[auto] init prints the push line only when the repository has a remote named origin; without one there is nothing to push to and nothing to diverge from"
  - "[auto] init refuses a devflow.toml that is a symbolic link, because its rename would put a file in the link's place"
  - "[auto] init keeps the file mode of the devflow.toml it replaces, since the file may be private"
  - "[auto] devflow.toml counts as tracked when it is in the index or on the base branch"
  - "[auto] --base naming a branch that is only at origin gets the same git branch line that doctor and start give"

patterns-established:
  - "An e2e refusal goes through refused(), which compares every file, ref and the index before and after"

requirements-completed: ["#261"]

coverage:
  - id: D1
    description: "A main-only GSD project is refused with the two commands to run; after them doctor's setup section has no problem and start --mode auto --dry-run passes"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#a_main_only_project_is_refused_then_set_up"
        status: pass
    human_judgment: false
  - id: D2
    description: "init makes one commit that holds only .gitignore, from the base's committed bytes plus the missing lines, and refuses before any write when that would not work or would replace an edit"
    requirement: "#261"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/init.rs#init::tests::the_target_is_the_committed_bytes_plus_the_missing_lines"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#a_nested_rule_that_beats_the_new_lines_is_refused_before_any_write"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_refuses_a_gitignore_with_uncommitted_changes"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_refuses_a_symlinked_gitignore"
        status: pass
    human_judgment: false
  - id: D3
    description: "A failure after the first write says how far init got: it names its commit when there is one and claims none when there is none"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_names_its_commit_when_a_later_step_fails"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_says_what_it_wrote_when_the_commit_fails"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_claims_no_commit_when_git_had_nothing_to_commit"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_stops_when_its_commit_does_not_stay_on_the_base"
        status: pass
    human_judgment: false
  - id: D4
    description: "The base is chosen in D-02's order, and init asks instead of guessing between branches"
    requirement: "#261"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/init.rs#init::tests::the_base_choice_follows_the_order"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#several_candidates_are_listed_and_refused"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#no_planning_branch_names_gsd_new_project"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#a_develop_without_planning_files_is_named"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_refuses_a_base_without_a_usable_planning_config"
        status: pass
    human_judgment: false
  - id: D5
    description: "doctor, start and init name the same way out for a base that is missing or cannot be one"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#doctor_start_and_init_name_the_same_way_out"
        status: pass
    human_judgment: false
  - id: D6
    description: "init prints the push line when origin lacks the base or a commit of it, and start does refuse the base as diverged once origin moves on"
    requirement: "#261"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#init_prints_the_push_line_when_the_base_is_ahead"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#a_remote_commit_after_init_makes_start_refuse_as_diverged"
        status: pass
    human_judgment: false
  - id: D7
    description: "base_branch goes into devflow.toml as one line that the production resolver reads back, and no other byte changes; a file init cannot edit safely is refused"
    requirement: "#261"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/init.rs#init::tests::an_inserted_base_branch_reads_back_and_comes_out_clean"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/init.rs#init::tests::a_devflow_toml_init_cannot_edit_is_refused"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/init.rs#init::tests::a_symlinked_devflow_toml_is_refused"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/init_e2e.rs#an_edited_devflow_toml_keeps_its_mode"
        status: pass
    human_judgment: false

duration: 40min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 14: devflow init Summary

**`devflow init` sets a GSD project up in one command: it picks the base branch only when there is one answer, commits the missing ignore rules on it, and writes `base_branch` into `devflow.toml` without touching another byte**

## Performance

- **Duration:** about 40 min
- **Started:** 2026-12-29T00:07:14Z
- **Completed:** 2026-12-28 (local date)
- **Tasks:** 3 of 3
- **Files:** 2 created, 6 modified

## Accomplishments

- #261's case works with two commands. A project with only `main` is refused with `git switch -c develop main` and `devflow init`. After them doctor's setup section has no problem, and `start --mode auto --dry-run` passes.
- `init` reads and decides everything first. A refusal changes nothing and says what to do. It then makes one commit holding only `.gitignore`, and writes `devflow.toml` last.
- The new `.gitignore` is checked with doctor's own function before it is written, and the base is asked again after the commit.
- The base follows D-02: `--base`, the `base_branch` already set, `develop`, or the only branch with the planning files. Otherwise `init` lists the candidates and asks for `--base`.
- `init` prints the push line when origin lacks the base or a commit of it. It pushes nothing itself.
- `doctor`, `start` and `init` name the same way out of a missing base.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. #261's case from refusal to a passing dry run (tracer) | `313cc02` | `d9ad72c` (feat) |
| 2. The choice of base, and the push line | `92b3e76` | `424086e` (feat) |
| 3. The edit of devflow.toml | `2f63f6d` | `39825e1` (feat) |

Task 1's checks ran again after its commit and passed before Task 2 began.

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for these, and each failure was read.

| Task | Tests |
|------|-------|
| 1 (stubs: "init is not built yet", an empty target) | `a_main_only_project_is_refused_then_set_up`, `a_nested_rule_that_beats_the_new_lines_is_refused_before_any_write`, `init_refuses_a_gitignore_with_uncommitted_changes`, `init_refuses_a_symlinked_gitignore`, `init_names_its_commit_when_a_later_step_fails`, `init_says_what_it_wrote_when_the_commit_fails`, `the_target_is_the_committed_bytes_plus_the_missing_lines` |
| 2 | `the_base_choice_follows_the_order`, `several_candidates_are_listed_and_refused`, `no_planning_branch_names_gsd_new_project`, `a_develop_without_planning_files_is_named`, `init_prints_the_push_line_when_the_base_is_ahead`, `init_refuses_a_base_without_a_usable_planning_config`, `a_remote_commit_after_init_makes_start_refuse_as_diverged`, `doctor_start_and_init_name_the_same_way_out` |
| 3 | `an_inserted_base_branch_reads_back_and_comes_out_clean`, `a_devflow_toml_init_cannot_edit_is_refused`, `a_symlinked_devflow_toml_is_refused`, `an_edited_devflow_toml_keeps_its_mode`, and `doctor_start_and_init_name_the_same_way_out` with new rows |

`a_remote_commit_after_init_makes_start_refuse_as_diverged` passed when first run, because `start` already refused. It now also asserts `init`'s push line, and failed on that.

`init_claims_no_commit_when_git_had_nothing_to_commit` and `init_stops_when_its_commit_does_not_stay_on_the_base` came after the implementation, so they have no RED run. Hand mutations make both fail.

## Verification

- Every test the plan's `verify` blocks name passes by exact name with `--no-tests=fail`, the property test also with `DEVFLOW_BASE_BRANCH=not-the-base` in the shell.
- On `39825e1`: the whole `devflow` unit suite, 1342 passed. Fourteen integration files the change can reach, 164 passed: `init_e2e`, `doctor_json_e2e`, `start_refusals_e2e`, `start_reachability_e2e`, `base_revision_e2e`, `help_snapshot`, `phase7_cli`, `closed_stdout_e2e`, `gitignore_coverage`, `architecture_wording`, `removed_surface_scan`, `hermetic_spawn_sites`, `git_env_hermeticity`, `test_home_isolation`.
- Core's `doc_check`: 25 passed, on the same bytes before the commit. The other suites and the doctests are left to the orchestrator's workspace run.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete` and `cargo deny check` are clean. `Cargo.toml`, `Cargo.lock` and `devflow-core` did not change (T-56-SC).
- `cargo mutants` was skipped, since it does not finish on this host. Twenty-six hand mutations of the decisions and the write path were tried, and the tests catch all of them now. Seven survived at first. They led to the two tests above, to added rows and assertions, and to one simpler piece of code: `write` had two copies of the rule for what to say about the commit.
- Property test (D-25, T-56-33): 64 generated pairs of a `devflow.toml` and a branch name that git and DevFlow accept, quotes and non-ASCII characters included, read back through the production resolver. The control, an edit that does not quote the name, finds a counterexample.

## Decisions Made

See `key-decisions`. They are recorded in STATE.md. The plan and D-02 did not contradict each other on how the base is chosen.

## Deviations from Plan

**1. [Rule 2 - T-56-34] Two rules for `devflow.toml` beyond the plan:** a symbolic link is refused, and the replaced file's mode is kept. The rename would have replaced the link with a file and made a private file readable to others.

**2. [Rule 2 - Missing test] Tests beyond the plan's list:** the symlinked `.gitignore`, the text of a refused commit, git having nothing to commit, a commit that does not stay on the base, the symlinked `devflow.toml` and its mode.

**3. ARCHITECTURE.md changed, which the plan does not list.** It said that DevFlow has no initialization step.

**4. `setup.rs` gained shared readers.** `read_settings` and `tracks_settings` are used by `init`, the first by doctor's check too. `branch_from_origin` now offers its line only for a name that can be a base, which is the plan's rule for `main`.

**5. Commit `d9ad72c` does not pass `cargo clippy --all-targets`** (`type_complexity`, in the new test file). I read the check through `tail`, which hid its exit status. `92b3e76`, the next commit, fixes it.

**Total deviations:** 5. None changes the scope.

## Known Limits

Plan 15 adds the refusals of D-07. Until then:

- `init` does not check where it runs, `DEVFLOW_BASE_BRANCH`, a tracked derived file, a live run or a dirty tree.
- When the base is not the checked-out branch and lacks a rule, the commit lands on the checked-out branch. `init` then sees that the base still lacks the rule, stops, and names the commit and its branch.
- After a commit that git refused, `.gitignore` holds the new lines uncommitted. A second `init` refuses that as an edit, and the first text has no line to run again.
- On a project that is set up, `init` changes nothing and prints its usual lines. It does not say "already set up".

A branch name with a quote or another shell character is printed as it is in the commands, as `doctor` does.

## Known Stubs

None.

## Next Phase Readiness

- **56-15:** put the checks into `decide`, which holds every read before the first write; the order there is settings, base, planning config, devflow.toml, `.gitignore`. `ensure_as_committed` is where the target becomes the second accepted content. In `write`, `stopped` makes the text of a failed commit; `stopped_after_commit` already has the line to run again, `--base` included.
- **56-15:** `Command::Init` passes the raw path, not `project_root()`. `tests/init_e2e.rs` has the helpers; `refused` takes the snapshot.
- **56-17:** `docs/guides/quickstart.md` and `docs/guides/configuration.md` still say that no init step is needed. The rows in OPERATIONS.md and README.md are done for what `init` does now.
- #261 stays open until plan 15 is done.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The files exist, the six commits are ancestors of HEAD, and the coverage block classifies without errors.
