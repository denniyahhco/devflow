---
phase: quick-261229-az5
plan: 01
subsystem: start, init
tags: [git, init, start, review-fixes]
requires: []
provides:
  - "checkout and feature_start_at that refuse to overwrite an ignored file"
  - "a compare before devflow.toml is replaced"
  - "diverged advice that moves only the base"
  - "a base fetch that names the remote-tracking ref, and printed commands with full refs"
  - "an undo that reads HEAD before it says restored"
  - "branch names read back exactly as git has them"
  - "nested run files judged by git with the base's rules"
  - "doctor's setup checks on the main checkout, also from a linked worktree"
  - "D-02: origin's merge before any other branch"
affects: [devflow-core, devflow-cli]
status: complete
tasks_completed: [1, 2, 3]
tasks_open: []
plan_head_before: 861c48e
plan_head_after: 58eb1a1
commits: [6b0ac37, 5cffe20, 0fd34b6, ec2504c, 8cd7eaf, dfad344, 608d15f, feddf1e, 1f2540a, 3e4c1ed, 8678a04, b2828f6, bbd9729, 5eeb12a, 383ed0a, df8f755, 1679eff, c194f5d, 58eb1a1]
---

# Quick task 261229-az5: Fix the external code review findings of phase 56

All three tasks are done: the 17 findings of #658, and the new case of D-02 (WR-81 of #656), in 19 commits. None is
pushed. The orchestrator ran the closing checks on 58eb1a1: `cargo semver-checks` against `origin/develop` 208 of 208 passed (additive), and `scripts/check.sh all` exit 0 with 3869 tests passed and 61 skipped.

## Task 1: Settings and work are not lost

### Finding 1: `start --no-worktree` replaced ignored files

- Commit: `6b0ac37` `fix(56): keep ignored files when start switches branches`
- Fix: `GitFlow::feature_start_at` and `GitFlow::checkout` pass `--no-overwrite-ignore`. No signature changed.
- Tests and first failing lines:
  - `git::tests::a_checkout_keeps_an_ignored_file_the_target_tracks`, fork: `the fork replaced the ignored file, with the
    rule in .gitignore`, left `Some("settings")`, right `Some("mine\n")`. With only the fork fixed it failed again: `the
    restore replaced the ignored file, with the rule in .gitignore`.
  - `a_no_worktree_start_keeps_the_ignored_settings_its_base_tracks`: `start replaced the operator's settings`, left
    `"# theirs\n"`, right `"# mine\ncapture_retention = 7\n"`.
- Covered by the tests: a rule in `.gitignore`, one in `.git/info/exclude`, an ignored directory where the target has a
  file. Control: with nothing in the way both checkouts work.
- Not tested: a rule in the global ignore file, and a file with the same bytes as the tracked one (refused too, G3).
- Left out: `feature_start`, `feature_start_force` and `merge_feature_into_develop`. The plan found no caller outside
  git.rs and its tests.
- No property test: git's own check holds this rule.

### Finding 2: `init` overwrote an edit of devflow.toml made during its commit

- Commit: `5cffe20` `fix(56): keep a devflow.toml edited while init commits`
- Fix: the plan carries the bytes that were read (`SettingsEdit`). `replace_settings` compares right before the rename
  (`is_as_read`) and returns `NotReplaced::Changed` when the file is not that any more.
- Tests and first failing lines, seen with the new types in place and no comparison:
  - `init::tests::settings_are_replaced_only_while_they_are_as_they_were_read` (property): minimal input `read = None`,
    `now = Some([])`; left was the new text, right `Some([])`.
  - `an_edit_made_while_init_commits_is_kept`: `init lost the edit`, left `"base_branch = \"develop\"\n# mine\n"`, right
    `"# mine\n# late\n"`.
  - `init::tests::a_changed_devflow_toml_without_a_commit_says_so`: `called Result::unwrap_err() on an Ok value`.
- Covered: an edited file, a deleted one, one that appears, one replaced by a link or a directory.
- Left out: the moment between the comparison and the rename (T-az5-07, accepted), and a hook that edits devflow.toml when
  `init` had no edit to make.

### Finding 3: the diverged advice could reset another branch

- Commit: `0fd34b6` `fix(56): move only the base in the diverged advice`
- Fix: the arm for a base that no worktree holds prints `git branch -f <base> refs/remotes/origin/<base>` instead of
  `git reset --hard`, and the rebase uses the full ref. `shell_word` quotes both.
- Test and first failing line: `preflight::tests::the_diverged_refusal_moves_only_the_base_while_nothing_holds_it`:
  `` `topic` was moved by: git reset --hard origin/develop ``.
- Covered: another branch checked out, and a detached HEAD in a repository with tags `develop` and `origin/develop`.
- Left out: the first command checks the base out, which a base named `@` does not allow (G14). The arms with a holder
  change in finding 5 (Task 2).

## Test results after Task 1

| Suite | Result |
|-------|--------|
| The five tests of Task 1's verify block | 5 passed |
| `cargo nextest run -p devflow-core --lib` | 1527 passed, 0 skipped |
| `cargo nextest run -p devflow --bin devflow` | 1358 passed, 3 skipped |
| `--test init_e2e --test start_refusals_e2e` | 92 passed, 2 skipped |

`cargo fmt --check` and `scripts/check.sh clippy` passed before each commit.

## Task 2: Git is asked, told and read correctly

### Finding 4: a moved base was not seen when the refspec leaves it out

- Commit: `ec2504c` `fix(56): see a moved base when the refspec leaves it out`
- Fix: `fetch_within` passes `+refs/heads/<base>:refs/remotes/origin/<base>`.
- Test and first failing line: `preflight::tests::a_moved_base_is_seen_when_the_fetch_refspec_leaves_it_out`: `one
  branch`, left `Undeterminable`, right `Behind { count: 1 }`. With the `+` taken out it fails at `rewritten`, left
  `Current`, right `Diverged`. The control (the old form moves no ref) is in the test.
- Left out: a fetch that fails, which warns and goes on as before.
- Effect to know: `start` now makes `refs/remotes/origin/<base>` in a clone whose refspec leaves the base out, and can
  refuse there where it used to warn.

### Finding 5: printed commands with short names

- Commits: `8cd7eaf` `fix(56): name branches in printed commands by full ref`; `3e4c1ed` `docs(56): quote init's branch
  commands as it prints them`.
- Tests and first failing lines:
  - `preflight::tests::printed_start_repairs_work_beside_tags_of_the_same_name`: `` `git branch develop origin/develop`
    failed: ... ambiguous object name ``, and `` `develop` lacks the remote's commit after: `` for the stale and the
    diverged refusals (nowhere, in a worktree, in a deleted worktree). All six cases failed.
  - `setup::tests::printed_setup_repairs_work_beside_tags_of_the_same_name`: left `(false, [false, false], false)`, right
    `(true, [true, true], true)` for (push, merges, branch).
  - `init_repairs_work_beside_tags_of_the_same_name`: `` `git switch -c develop main` failed: ... ambiguous object name ``.
  - The property test `setup::tests::a_merge_is_named_exactly_when_the_base_is_behind`: minimal input `ahead = 0, behind = 1,
    base = "$", holder = Nowhere`, the merge named `'origin/$'`.

Site list, searched again after the change over every string literal with a git verb in the production part of both
crates. No new site was found in the source.

| # | Site | Now |
|---|------|-----|
| 1 | preflight.rs `missing_default_base_message` | `git branch <base> refs/remotes/origin/<base>`, both through `shell_word` |
| 2 | preflight.rs `stale_base_message` | the merge in both arms by full ref; the fetch with finding 4's refspec, in quotes |
| 3 | preflight.rs `diverged_base_message` | the merge, the rebase and the `branch -f` by full ref |
| 4 | setup.rs `merge_step` | the merge by full ref |
| 5 | setup.rs `branch_from_origin` | the start point by full ref |
| 6 | setup.rs `check_unpushed` | `git push origin refs/heads/<base>` |
| 7 | init.rs `push_notice` | `git push -u origin refs/heads/<base>` |
| 8 | init.rs `choose_base` | `git merge refs/heads/main`, `git switch -c develop refs/heads/main` |
| 9 | commands.rs `ensure_base_is_a_local_branch` | full ref here, `branch_from_origin` with finding 8 |

Right as they are, as the plan says: `git switch <x>` and `git checkout <x>`, `git branch <x> <commit>`, and the detached
HEAD line with a commit id. Docs: OPERATIONS.md rows for the base checks, and also its `init` row, which the plan did not
name; `docs/guides/unattended-mode.md`. Left: `docs/guides/quickstart.md` line 23 (`git switch -c develop main`), a line for a
new project that DevFlow does not print.

### Findings 6 and 16: "restored" when nothing was

- Commit: `dfad344` `fix(56): say "restored" only when start moved HEAD back`
- Tests and first failing lines:
  - `run_ownership::tests::a_refused_start_from_a_branch_named_at_is_not_called_restored`: ``from `@`, the branch is recorded:
    true: start: restored the checkout to `@` ``, left `true`, right `false`. Control: `topic` is restored.
  - `run_ownership::tests::a_fork_that_never_moved_head_restores_nothing`: `a checkout ran, made a branch: false, detached:
    false`, the reflog had `checkout: moving from develop to develop` on top.
- `a_no_worktree_start_keeps_the_ignored_settings_its_base_tracks` (Task 1) now also asserts that no "restored" line is
  printed.
- Left out: moving HEAD back to a branch named `@`.

### Finding 17: branch names cut at Unicode white space

- Commit: `608d15f` `fix(56): read a branch name exactly as git has it`
- Tests and first failing lines:
  - `init::tests::a_branch_name_is_read_back_as_git_has_it` (property): minimal input `name = "a\u{85}"`, left
    `(Some("refs/heads/a"), Some("a"), false)`, right `(Some("refs/heads/a\u{85}"), Some("a\u{85}"), true)`. With all three
    fixed, putting the `trim` back in one reader at a time fails on that reader's value alone, for each of the three.
  - `init_takes_a_base_whose_name_ends_in_a_no_break_space`: `init refused: ... another worktree has ... checked out (.)`.
- Left out: `list_feature_branches`, `plan_snapshot.rs`, names that are not UTF-8.

### Finding 7: `discard` named a switch git refuses

- Commit: `feddf1e` `fix(56): name a switch git accepts when discard refuses`
- Test and first failing line: `discard_of_a_stacked_run_names_a_switch_git_accepts`: `below: ... Run git switch
  feature/phase-07 there`, left `["git switch feature/phase-07"]`, right `[]`. Control, passing before: a base held nowhere.
- Covered: a base in a worktree below or outside the project, in a deleted worktree, held nowhere, and the phase's own branch.
- Left out: a base `@`; a deleted worktree that is locked, which `git worktree prune` skips (IN-82 of #656).

### Finding 8: `git branch X origin/X` for a branch origin lacks

- Commit: `1f2540a` `fix(56): print git branch only for a base origin has` (with backquotes in the subject)
- Test and first failing line: `a_named_base_that_origin_lacks_gets_no_command_that_fails`: `--base, absent: ... Create it
  locally (e.g. git branch absent refs/remotes/origin/absent)`. The control, in all three sources: the command for a branch
  origin has works, and the dry run then passes.
- The text says "no branch `origin/X`", because a clone has an `origin/HEAD` that is no branch.
- Left out: the default base (D-11) and the not-well-formed text, both unchanged.

### Finding 9: `echo '*'` joined the last line

- Commit: `8678a04` `fix(56): keep the last rule when .gsd/.gitignore gets one`
- Test and first failing line: `the_gsd_ignore_command_works_without_a_closing_newline`: `from Some("cache/")`, left
  `["cache/*"]`, right `["cache/", "*"]`. The other three cases passed before.
- Left out: a later `!` rule in that file.

## Test results after Task 2

All on `8678a04`.

| Suite | Result |
|-------|--------|
| The twelve tests of Task 2's verify block | 12 passed |
| `cargo nextest run -p devflow --bin devflow` | 1364 passed, 3 skipped |
| init_e2e, start_refusals_e2e, discard_debris_e2e, base_revision_e2e, bare_revision_scan, cleanup_rules_e2e, phase7_cli | 247 passed, 7 skipped |
| Every integration test of `devflow` (`-E 'kind(test)'`) | 940 passed, 58 skipped |
| `devflow-core` `doc_check` tests | 25 passed |

`cargo fmt` and `scripts/check.sh clippy` ran before each code commit. Task 2 changes nothing in `devflow-core`.

## Task 3: Setup checks, what DevFlow says, and D-02

### Finding 10: a tracked file under `.worktrees/` passed as set up

- Commit: `b2828f6` `fix(56): refuse a base that tracks a file under .worktrees/`
- Test and first failing line: `a_base_that_tracks_a_file_under_worktrees_is_refused`: `init was not refused: committed
  .gitignore on develop as ee4be78`.
- Covered: a regular file, and a worktree that was added as a gitlink.
- Left out: a tracked `.worktrees/` below another directory.

### Finding 11: a nested run file counted as covered by its name

- Commit: `bbd9729` `fix(56): ask git which nested run files a rule covers`
- Fix: the name only picks what to ask. `setup::ignored_paths` asks `git check-ignore` in the scratch repository, with the
  base's root and nested `.gitignore` files. `init` passes the root file it is about to write.
- Tests and first failing lines, the first one seen with the new functions in place and no question to git:
  - `init::tests::a_path_is_covered_exactly_when_git_would_ignore_it` (property, `git status` as the oracle): `.devflow/a`
    under `a/.devflow/`, left `[]`, right `[("??", ".devflow/a")]`. Control in the test: the names alone still find a
    counterexample.
  - `nested_run_files_that_an_anchored_rule_misses_are_named`: `init was not refused: devflow.toml names develop`.
- Added: `setup::tests::a_nested_ignore_file_decides_for_its_directory`, for nested committed files, names that start with
  `:` and rules that cannot be read.
- Left out: a parent directory with an escaped name that has a `.gitignore` of its own. And, because one question stands
  for a whole directory: a rule that takes back a single file in it, such as `.devflow/*` with `!.devflow/keep`. That file
  still counts as covered, as before.

### Finding 12: `doctor` checked the linked worktree

- Commit: `5eeb12a` `fix(56): check the main checkout when doctor runs in a worktree`
- Test and first failing line: `doctor_in_a_linked_worktree_checks_the_primary_checkout`: left `"1 uncommitted or untracked
  file(s)"`, right `"2 uncommitted or untracked file(s)"`.
- Covered: the top of a linked worktree, a directory below it, `--separate-git-dir`.
- The note now reads "The commands are for the project's main checkout, so change to its top directory first." It is one
  text for a directory below the project and for a linked worktree, because it is true for both.
- Left out: a worktree of a bare repository, and one whose main checkout no parent directory leads to.

### Finding 13: the notice of a deleted base was only logged

- Commit: `383ed0a` `fix(56): print that a verdict counted from the fork commit`
- Tests and first failing lines:
  - `agent_result::tests::a_deleted_base_is_named_when_the_verdict_counts_commits`: `exit Some("0"): ""`, nothing printed.
  - `monitor::tests::an_idle_timeout_records_what_its_commits_were_measured_from`: `record: ""`.
- **The second half needed a change.** The plan expected none by reading. The caller of `enumerate_phase_commits` put the
  note in a log line only, and the log is off unless `RUST_LOG` is set. The record has a new optional key, `commits_note`,
  and the reason of the verdict repeats it. The type is crate-private, so nothing public changed.
- Left out: a verdict from Layer 0 or 1 that reads no base. Not tested: the note in the record that is written when a quota
  denial is withdrawn; it goes through the same function.

### Findings 14 and 15: no short approve form, no stage

- Commit: `df8f755` `fix(56): say what approve does and the stage of an abort`
- Tests and first failing lines:
  - `pipeline_outcomes::tests::every_verification_gate_site_sets_a_short_form`, with its exception list gone: left
    `["reopen_verification_gate: ...(context.as_str(), event_context.as_str()).into()..."]`, right `[]`.
  - `pipeline_outcomes::tests::a_gate_reopened_for_changed_reviewers_has_a_short_form`: `approve_clause` left `Null`, right
    `"approve runs the external review round with the changed files acknowledged"`.
  - `pipeline_gate::tests::an_aborted_run_records_its_stage`: `stage` left `Null`, right `"plan"`.
- The conversion from a pair stays: `run_gate` still uses it in production.
- Left out: an abort event that an older binary wrote, which stays `null`.

### D-02, WR-81 of #656

- Commit: `1679eff` `fix(56): name origin's merge before init takes another branch`
- Order now: `--base`; a usable `base_branch`; `develop` with the files; the merge of `origin/develop`; the only other
  branch; the rest as before. The refusal adds that `devflow init --base <branch>` starts phases from another branch.
- Tests and first failing lines:
  - `init::tests::the_base_choice_follows_the_order`: `a base was chosen: "topic"`.
  - `planning_files_that_wait_at_origin_are_merged_and_not_made_again`: `init was not refused: devflow.toml names topic`.
- Tested with it: `doctor` names the same merge, nothing is changed, `--base topic` and a `base_branch` of `topic` pick
  `topic`, and after the merge a plain `init` picks `develop`.
- `[auto]`, from the plan: a `base_branch` that is only at origin keeps its own refusal ahead of the merge.
- Left out, by git's answer: a `develop` that has origin's commits and deleted the files. The old order applies.
- Docs: 56-CONTEXT.md D-02, D-03 and D-11 (full refs too), CHANGELOG.md, the `init` row of OPERATIONS.md and
  `docs/guides/unattended-mode.md`. README.md and `docs/guides/quickstart.md` do not state the old rule.

### Changelog

- Commit: `c194f5d` `docs(56): list the released behaviour that the review fixed`: findings 1, 3, 4, 5 and 8, and that
  `start` can now refuse a base where it only warned.

## Test results after Task 3

| Suite | Result |
|-------|--------|
| The ten tests of Task 3's verify block | 10 passed |
| `cargo nextest run -p devflow --bin devflow --test init_e2e` (on the code of `1679eff`) | 1417 passed, 4 skipped |
| Every integration test of `devflow` (`-E 'kind(test)'`, on the content of `58eb1a1`) | 943 passed, 58 skipped |
| `cargo nextest run -p devflow-core` (on `c194f5d`) | 1541 passed, 0 skipped |

`cargo fmt` and `scripts/check.sh clippy` passed before each code commit. Not run: `cargo semver-checks`,
`scripts/check.sh all` (both left to the orchestrator), `cargo mutants`, the container check.

## Decisions

- `[auto]` The message for a changed devflow.toml says "Its newer state was kept", not "the newer file", because the file
  can also have been deleted.

- `[auto]` The refusal of finding 7 for a base that is the phase's own branch gives no reason, because no other worktree has
  it: "Switch that checkout to another branch".

## Deviations from Plan

Task 1:


- Added `init::tests::a_changed_devflow_toml_without_a_commit_says_so`. No hook runs when `init` commits nothing, so no
  end-to-end test reaches that message.
- Updated two existing tests: the one that read the plan's settings as bytes, and
  `copied_git_commands_quote_the_base_name`, which now also expects a quoted full ref.

Task 2:

- `currency_is_undeterminable_in_a_single_branch_clone_of_another_branch` asserted the behaviour finding 4 changes. Its clone is
  now a case of the new test, and `currency_is_undeterminable_when_origin_does_not_have_the_base` keeps the rest of it.
- Site 9 got its full ref in the commit of finding 5 and not of finding 8, because an end-to-end test compares it with
  `init`'s and `doctor`'s command, and each commit has to pass.
- One more commit than planned: `3e4c1ed`, for the `init` row of OPERATIONS.md, found by the search after finding 5.
- `ec2504c` was amended once before any other commit, to wrap a doc comment.
- Three existing tests changed with the texts: `copied_git_commands_quote_the_base_name`,
  `ensure_base_is_a_local_branch_rejects_commit_ish_that_is_not_a_local_branch` (both now give the clone the branch from
  origin first), and `follow_all` in init_e2e.rs, which runs `printf` lines in place of `echo` lines.

Task 3:

- Finding 13 changed `monitor.rs` and the idle-timeout record, as its item allows, and OPERATIONS.md has a sentence on it.
- The changelog also lists finding 1, which the plan did not name. By reading, `feature_start` of 4.0.0-alpha.4 checks the
  base out without the flag, so it could overwrite an ignored file too.
- One more commit than planned: `58eb1a1`. Finding 11 moved a read into a new function, and the allow-list of
  `bare_revision_scan` names functions. That scan was not among the suites run per commit, so it fails on `bbd9729` to
  `c194f5d` and passes from `58eb1a1` on.
- `init_from_another_directory_says_where_its_commands_run` expects the new note of finding 12.

## Open, for whoever takes it

- `check_checkout` keeps its filter of lines without effect, as the plan says. In one case it makes `doctor` count a file
  that `init` leaves out: the base tracks `devflow.toml` and also has the rule for it, another branch without that rule is
  checked out, and there is a nested untracked `devflow.toml`. `doctor` only warns there. By reading, not tested.
- By reading only, not tested and not changed: `worktree::parse_porcelain` (devflow-core) uses `trim_start_matches`, so a
  branch that is itself named `refs/heads/<x>` would be read as `<x>`.

## Self-Check: PASSED
