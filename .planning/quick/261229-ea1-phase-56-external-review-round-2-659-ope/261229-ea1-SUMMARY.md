---
phase: quick-261229-ea1
plan: 01
subsystem: init, start, doctor, discard, wait
tags: [git, init, start, doctor, review-fixes]
requires: ["quick-261229-az5"]
provides:
  - "D-02 of 2026-12-29: init takes no branch but develop without being told"
  - "a move-aside step before a printed command that would replace an untracked devflow.toml"
  - "a base fetch that leaves a symbolic tracking ref alone"
  - "commands for a base named `@` that do not touch the checked-out branch"
  - "run files judged by git under their real path"
  - "the stage in workflow_finished and resume_launch_failed"
affects: [devflow-cli]
tech-stack:
  added: []
  patterns: ["every state of a rule enumerated, with the printed command run in each"]
key-files:
  created: []
  modified:
    - crates/devflow-cli/src/init.rs
    - crates/devflow-cli/src/setup.rs
    - crates/devflow-cli/src/preflight.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/pipeline_outcomes.rs
    - crates/devflow-cli/src/pipeline_gate.rs
    - crates/devflow-cli/src/pipeline_launch.rs
    - crates/devflow-cli/tests/init_e2e.rs
    - crates/devflow-cli/tests/discard_debris_e2e.rs
    - crates/devflow-cli/tests/supervisor_e2e.rs
    - .planning/phases/56-devflow-init-and-run-chaining/56-CONTEXT.md
    - CHANGELOG.md
    - OPERATIONS.md
    - docs/guides/quickstart.md
    - docs/guides/unattended-mode.md
decisions:
  - "[auto] B covers init's detached-HEAD refusal and the discard refusal too"
  - "[auto] finding 3: a symbolic tracking ref is neither fetched into nor compared"
status: complete
tasks_completed: [1, 2, 3]
tasks_open: []
metrics:
  duration: "94 min to the end of the closing checks"
  completed: 2026-12-29
plan_head_before: 9b70652245603af491ecd9d3edb734b59ae8478a
plan_head_after: 7df23a8e4d6ecaca882f31563582600f3e272b72
actuals:
  # chars/4 of the diff only. Files read and check output were not counted, so there is no `basis`.
  tokens: 48439
  tasks: 3
  commits: 9
---

# Quick task 261229-ea1: Phase 56 external review round 2 (#659) Summary

`devflow init` no longer guesses a base, and no command printed by `init`, `doctor`, `start` or `discard` that was in
scope replaces an untracked `devflow.toml` without saying so first. Decisions A and B and findings 1 to 10 are done in 9
commits. Nothing is pushed. No finding turned out to be wrong.

## Closing checks

| Check | Result |
|---|---|
| `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` | exit 0, `208 checks: 208 pass, 71 skip`. Nothing under `crates/devflow-core` changed |
| `scripts/check.sh all` on 7df23a8 | exit 0. `3887 tests run: 3887 passed (2 slow), 61 skipped`, doctests ok, `==> check.sh: all OK` |
| The 21 tests the plan names | each has a PASS line in that run |
| `git status --short` | only this quick task's directory |

The first `check.sh all` ended with exit 124: my own limit of 590 s stopped it part way, with no test failed until then.
The result above is from a second, complete run (nextest alone took 608 s).

Semver-checks ran before the last commit, which changes only documents.
Not run by me: `cargo machete`, `cargo deny`, the container check. The three `<automated>` chains were not run as
written; their parts ran one by one or in the full suite.

## Task 1: Nothing of the operator's is lost

### A: `init` takes no branch but `develop` without being told

- Commit: `37a7f24` `fix(56): take no branch but develop without being told`
- D-02 is rewritten in 56-CONTEXT.md, and the changelog, OPERATIONS.md and the guides follow it. It replaces the rule
  that took the only branch with the planning files, and with it the exception made for WR-81 of #656.
- Tests and first failing lines:
  - `init::tests::the_base_choice_follows_the_order`: "init refused: no local branch that phases can start from holds
    GSD's…" where the new text was expected.
  - `init_takes_no_branch_but_develop_on_its_own`: "init was not refused: devflow.toml names `alpha`, the branch phases
    start from".
- Left as it is: with `develop` only at origin and without the files, and other branches that have them, `init` names
  `--base` while `doctor` names `git branch develop …`. Following `doctor` leads on to `init`.

### Finding 2: a merge named that would not bring the planning files

- Commit: `37a7f24`, with A. The merge is named only while `develop` is strictly behind.
- Test: `a_merge_that_would_not_bring_the_planning_files_is_not_named`, which failed with "\"git merge\" in: … First, run
  `git merge refs/remotes/origin/develop`".
- Left out: for a base the operator named, `init` and `doctor` still put the merge before a repair by commit.

### B and finding 1: a printed command that replaces `devflow.toml`

- Commit: `243f45a` `fix(56): say when a printed command would replace devflow.toml`
- Tests and first failing lines (left false, right true: the operator's bytes were gone):
  - `setup::tests::an_untracked_devflow_toml_is_named_exactly_when_git_would_replace_it`: "ignored, incoming has one: true,
    diverged: false: lost without a word". It goes through every state.
  - `no_command_of_init_or_doctor_replaces_an_untracked_devflow_toml`: at all five merge sites.
  - `preflight::tests::no_command_of_start_replaces_an_untracked_devflow_toml`: "diverged: false, held at: root, command 0".
  - `discard_names_the_devflow_toml_its_switch_would_replace`: "Run `git switch trunk` there".
- `[auto]` Included beyond the operator's three commands: the `discard` refusal, because its `git switch` has the same
  effect, and `init`'s refusal of a detached HEAD.
- Left out: `git … --abort` in `init`'s check 10; `unreachable_message`, which names no branch; a commit that reaches origin
  after the text was printed; untracked files other than `devflow.toml`.

### Finding 3: the fetch wrote through a symbolic tracking ref

- Commit: `c9ceff0` `fix(56): fetch into no symbolic tracking ref`
- Test: `preflight::tests::a_symbolic_tracking_ref_is_not_fetched_into`. It failed with `refs/heads/work` moved to another
  commit and staged changes in its worktree ("R  remote.txt -> unpushed.txt").
- `[auto]` The first shape of the review: `start` warns, names `git symbolic-ref -d`, fetches and compares nothing, and
  goes on as it does offline. The existing "could not determine" line follows the new warning.
- Left out: the moment between the question and the fetch. `init` and `doctor` fetch nothing.

## Task 2: Commands and checks that say what is so

### Finding 4: a base named `@`

- Commit: `ff8b1cc` `fix(56): switch to no base that git reads as HEAD`
- Tests and first failing lines:
  - `preflight::tests::the_currency_commands_for_a_base_named_at_move_only_that_base`: `git checkout '@' && git merge
    --ff-only …` ended in "Not possible to fast-forward".
  - `setup::tests::a_merge_is_named_exactly_when_the_base_is_behind` (property test): minimal failing input ahead 0, behind 1,
    base `@`, holder gone.
  - `no_command_switches_to_a_base_named_at`: "Run `git switch '@'`".
  - `discard_names_no_switch_to_a_base_named_at`: "Run `git switch '@'` there".

### Finding 9: the merge from `main` where `develop` is checked out

- Commit: `ee882ed` `fix(56): merge main where develop is checked out`
- Test: `the_merge_from_main_runs_where_develop_is_checked_out`. With the old source it failed with "fatal: 'develop' is
  already used by worktree at …".

### Findings 5, 6 and 7: is a run file covered

- Commit: `fcffdef` `fix(56): ask git about the real path of a run file`
- Tests and first failing lines:
  - Finding 5, `setup::tests::a_rule_for_another_name_covers_no_run_directory`: the rules `x`, `?` and `.worktrees/x` each
    counted as covering the directory. `a_rule_named_x_hides_no_run_file`: `init` left out both ignore lines.
  - Findings 6 and 7, `nested_and_unusual_names_are_judged_by_the_bases_rules`: `init` refused over
    `"caf\303\251/.devflow/x.txt"`, `sub/.planning/milestone.lock` and `sub/.planning/state.json`.
  - `init::tests::a_path_is_covered_exactly_when_git_would_ignore_it` (property test against git): one counterexample per
    finding, each found with the generator narrowed to that cause.
  - `pipeline_outcomes::tests::the_exact_read_names_paths_as_git_has_them`: failed on quoted names while the new read was
    still an alias of the old one.
- Left out: `start`'s `gsd_derived_paths_warning` (5); names that are not UTF-8 (7).

## Task 3: JSON, an error text and the documents

### Finding 8: the stage of a run whose state is gone

- Commit: `a3ab258` `fix(56): record the stage of a finish and a failed resume`
- Tests: `pipeline_gate::tests::a_finished_run_records_its_stage` (left Null, right "validate") and
  `pipeline_launch::tests::a_failed_resume_launch_records_its_stage` (left Null, right "plan").
- Eight tests in `supervisor_e2e.rs` pinned the whole finish payload. They now expect the added `stage`.
- Left out: events that an older binary wrote stay `null`.

### Finding 10: the verb in a git error

- Commit: `497da96` `fix(56): name git's verb in its error`
- Test: `setup::tests::a_git_error_names_the_verb`, which failed with "git --literal-pathspecs: fatal: Not a valid object
  name gone".

### Documents

- Commit: `7df23a8` `docs(56): list what the second review fixed`
- The changelog has two new lines under Fixed, for the two things 4.0.0-alpha.4 printed (checked in the source at its tag).
  `init`, `wait --json` and the fetch destination are new since then, so their fixes need no line.
- README.md and docs/guides/configuration.md were read and hold no old rule, so they did not change.

## Deviations from Plan

- **Commit (a) was made once while a test failed.** `every_reader_of_the_base_name_is_classified` had failed and my command
  did not stop on it. I renamed one local variable, ran the tests again (1370 passed) and amended the commit (74e7c7d
  became 37a7f24, never pushed). Every later commit was made by a script that stops on a failed test.
- `supervisor_e2e.rs` changed and is not in the plan's file list (finding 8). `start_refusals_e2e.rs`,
  `bare_revision_scan.rs`, README.md and configuration.md are in the list and did not need a change.
- For finding 9 and the counterexamples of findings 5 to 7, the failing run was made by putting the old code back for a
  moment, after the fix was written. The other tests failed before their fix.

## Observed, not changed

When the base tracks a `devflow.toml` that already names it and the main checkout has no such file, `init` says that git
tracks the file and asks to add `base_branch`, which is already there. The text is confusing. Filed by the orchestrator as #660.

## Self-checks

After each task: documents against code, leaked data, build, claims about outside state. The one drift found is the
commit described above. No absolute home path or user name is in the diff. No stub, skipped test or new `DEVFLOW_*` read
was added.

## Self-Check: PASSED

All nine commits are ancestors of HEAD, and every listed file exists and differs from 9b70652.
