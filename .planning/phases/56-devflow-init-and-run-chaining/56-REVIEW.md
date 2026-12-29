---
phase: 56-devflow-init-and-run-chaining
reviewed: 2026-12-29T03:10:00Z
depth: deep
diff_base: 1b078e4
head: 811c766
files_reviewed: 45
files_reviewed_list:
  - crates/devflow-core/src/git.rs
  - crates/devflow-core/src/agent_result.rs
  - crates/devflow-core/src/gates.rs
  - crates/devflow-core/src/monitor.rs
  - crates/devflow-core/src/state.rs
  - crates/devflow-core/src/config.rs
  - crates/devflow-core/src/gsd_runtime_files.rs
  - crates/devflow-cli/src/commands.rs
  - crates/devflow-cli/src/preflight.rs
  - crates/devflow-cli/src/pipeline_launch.rs
  - crates/devflow-cli/src/pipeline_launch/orphan_check.rs
  - crates/devflow-cli/src/pipeline_outcomes.rs
  - crates/devflow-cli/src/pipeline_gate.rs
  - crates/devflow-cli/src/review.rs
  - crates/devflow-cli/src/run_ownership.rs
  - crates/devflow-cli/src/phase_worktree.rs
  - crates/devflow-cli/src/code_gaps.rs
  - crates/devflow-cli/tests/base_revision_e2e.rs
  - crates/devflow-cli/tests/cleanup_rules_e2e.rs
  - crates/devflow-cli/tests/discard_debris_e2e.rs
  - crates/devflow-cli/tests/start_refusals_e2e.rs
  - crates/devflow-cli/tests/start_reachability_e2e.rs
  - crates/devflow-cli/tests/supervisor_e2e.rs
  - crates/devflow-cli/src/init.rs
  - crates/devflow-cli/src/setup.rs
  - crates/devflow-cli/src/wait.rs
  - crates/devflow-cli/src/main.rs
  - crates/devflow-core/src/test_support.rs
  - crates/devflow-cli/tests/init_e2e.rs
  - crates/devflow-cli/tests/bare_revision_scan.rs
  - crates/devflow-cli/tests/doctor_json_e2e.rs
  - crates/devflow-cli/tests/wait_e2e.rs
  - crates/devflow-cli/tests/phase7_cli.rs
  - crates/devflow-cli/tests/stop_notify_e2e.rs
  - crates/devflow-cli/tests/gate_wedge_e2e.rs
  - crates/devflow-cli/tests/gate_notify_persist_e2e.rs
  - crates/devflow-cli/tests/common/mod.rs
  - crates/devflow-cli/tests/snapshots/devflow-help.txt
  - README.md
  - ARCHITECTURE.md
  - CHANGELOG.md
  - OPERATIONS.md
  - docs/guides/configuration.md
  - docs/guides/quickstart.md
  - docs/guides/unattended-mode.md
findings:
  critical: 0
  warning: 7
  info: 8
  total: 15
status: issues_found
---

# Phase 56: Code Review Report

Two reviewers split the diff by area, because it is about 15,600 added lines. Reviewer A (ids 01 and up) read the git,
run and gate paths. Reviewer B (ids 51 and up) read `init`, `doctor`'s setup section, `wait` and the docs. The
orchestrator joined the two reports; the findings are as each reviewer wrote them.

## Summary

**Reviewer A.** No Critical. I found no wrong range and no path that loses commits. The three
warnings are one start that leaves its branch behind when a git hook fails, and
two operator-facing texts that promise something the code does not do.

Two existing tests assert the wrong text of WR-02 and WR-03, so they pass with
those defects present and need changing with the fix.

**Reviewer B.** No Critical. In every throwaway repository tried, `init` neither lost nor committed an edit of the operator's, and
every text starting with "init refused" left the project unchanged. The `wait --json` contract held in what was run.

The Warnings are about advice and one unsafe state: `init` can put the base into the diverged state that `start`
refuses, and then names a `git push` that git rejects.

Behaviour was run with `target/debug/devflow` (4.0.0-alpha.4, `a6bd318`, marked dirty), HOME in the scratch directory.
`git diff a6bd318 HEAD -- crates` is empty, so the committed crate sources of that build equal HEAD's.

## Warnings

### WR-01: a `start --no-worktree` refused by a failing git hook leaves the phase branch behind and does not say so

**Files:** `crates/devflow-core/src/git.rs:239-244`,
`crates/devflow-cli/src/commands.rs:1417-1422`,
`crates/devflow-cli/src/run_ownership.rs:395-421`

**Issue:** `git checkout -b <branch> <commit>` returns the `post-checkout`
hook's exit status even though the branch was created and checked out.
`feature_start_at` returns `Err`, the `?` at `commands.rs:1421` leaves before
`fork.branch` is set at 1422, and the undo does not know a branch exists. The
undo's own `git checkout <prior>` fails through the same hook, so it reports a
failed restore although the checkout was restored.

**Failure scenario:** a repository whose `post-checkout` hook exits non-zero,
for example the git-lfs hook where `git-lfs` is not installed.
1. `devflow start --phase 7 --no-worktree` exits 1 and prints "could not restore
   the checkout to `develop` ... it is on `develop`".
2. `feature/phase-07` is left and never mentioned.
3. The next `start` is refused because the branch "is left from an earlier run".

No commit is lost.

**Reproduced:** yes, with the HEAD binary in a scratch repository
(`/tmp/p56-orch-l1rz/revA/repro.sh h1 1 --no-worktree`).

**Regression:** yes for `--no-worktree`. The old `feature_start` ran
`git checkout develop` first. With the hook that exits 1 even when already on
`develop` (checked), so the old code stopped before creating a branch. This
rests on the old source plus that git behaviour; I did not run the old binary.

**Same shape, not from this phase:** in worktree mode `git worktree add -b` also
fails after creating both, and `fork.worktree` / `fork.branch` are set only after
success (`commands.rs:1397-1399`). The worktree and the branch are left with no
message at all. Reproduced (`repro.sh h2 1`).

**Tests:** the e2e fixtures set `core.hooksPath=/dev/null`, so none covers this.

**Fix:** undo by what is there, not by what returned `Ok`. The branch and the
worktree path are both checked absent just before the fork, so on an error the
caller can record whichever now exists:

```rust
let branch = match git.feature_start_at(phase, &fork_point) {
    Ok(branch) => branch,
    Err(err) => {
        // git reports a failing post-checkout hook after it created the branch.
        if git.branch_exists(&branch) {
            fork.branch = Some(branch);
        }
        return Err(err.into());
    }
};
fork.branch = Some(branch.clone());
```

In `undo_checkout_start`, after a failed `git.checkout(prior)`, treat
`current_checkout(project_root) == Some(prior)` as restored and go on to the
branch. Do the same for the worktree path. Add an e2e test with a failing hook
for both modes.

### WR-02: at a `stale` or `missing` gate, approve promises a re-verify pass but can run the full execute pass

**Files:** `crates/devflow-cli/src/pipeline_outcomes.rs:1487` and `:1387`,
`crates/devflow-cli/src/pipeline_outcomes/reverify_route.rs:36-52`

**Issue:** the new clause says "so approve relaunches Code for a re-verify pass,
then Validate", and the short form says "approve runs a re-verify pass, then
Validate". `Step::Reverify` runs `reverify_route::reverify`, which reads the
phase's plans first. If any plan is not executed or its SUMMARY is blocked, it
launches `FixType::FullExecute`, the whole `/gsd-execute-phase` pass.

**Failure scenario:** a run reaches Validate with plan 02 unexecuted and GSD
answers `missing` or `stale`. The gate, `status` and `gate list` say approve runs
a re-verify pass. The operator approves what reads as a short check, and an agent
implements plan 02. Before this phase the clause was the general rule and made no
such promise.

**D-id check:** D-20 asks for `step_phrase`'s words for the step `next_step`
returns, and the code does that. The words themselves are wrong for this branch,
so the fix belongs in the words. D-20's routing is unchanged.

**Reproduced:** in two halves, not end to end. I ran
`a_reverify_with_incomplete_plans_runs_the_full_execute_pass`, which passes and
shows the route launching `FullExecute`, though it arrives there from a reject.
That approve reaches the same function is by source (`run_step`,
`pipeline_outcomes.rs:3062`).

**Tests that pass with it present (both run, both pass):**
- `the_approve_clause_is_right_for_every_evidence_row` has the same wrong
  sentence hand-written as its expected text (`:14203-14211`).
- `the_approve_clause_names_the_step_the_router_takes` compares the step's name
  (`reverify`), not what that step launches.

**Fix:** say what both branches do. Clause: "relaunches Code (for the plans not
yet executed, or a re-verify pass when none is left), then Validate". Short form:
"approve relaunches Code, then Validate". Check that the longer clause still
meets `the_status_cause_starts_inside_the_display_bound`.

### WR-03: `start --base X` over a leftover names the wrong base for `discard`, so the command it gives is then refused

**Files:** `crates/devflow-cli/src/phase_worktree.rs:64-71`,
`crates/devflow-cli/src/commands.rs:1729-1739` and `:1395-1412`,
`discard_base` at `commands.rs:3398`

**Issue:** the refusal says discard "refuses a branch with commits not merged
into `{base}`", with the `--base` flag's value filled in. `discard` has no
`--base`. With no run state it compares against the project's base.

**Failure scenario:** `start --phase 7 --base other` fails at launch, which clears
the state and keeps the worktree and branch. `other` is ahead of `develop`. The
same start again says discard only refuses commits not merged into `other`. The
branch has none, so the operator expects it to work.

**Reproduced:** yes, with a hand-made leftover in place of a failed launch:

```
start --base other:  ... refuses a branch with commits not merged into `other` unless you name it
commits beyond other: 0
discard --phase 7:   no run state of phase 7 records a base, so discard uses the project's base `develop`
                     error: discard refused: ... has 1 commit not merged into `develop`
```

Nothing is lost, and discard's own refusal names the command that works. It does
go against D-13.3 (a refusal names a working command) in the case `--base` exists
for, a stacked run.

**Test that passes with it present:** `start_refusals_e2e.rs:1458` asserts
"not merged into `other`".

**Fix:** pass `leftover_refusal` the base `discard` would use (the recorded one,
else the project's), or drop the name: "refuses a branch with commits not merged
into the base it compares with". Change the assertion with it.

### WR-51: `init` commits on a base that is behind origin, makes it diverge, then names a push that git rejects

**File:** `crates/devflow-cli/src/init.rs:160-196` (no check), `init.rs:785-799` (`push_notice`),
`crates/devflow-cli/src/setup.rs:384` and `617-643` (`commits_ahead_of_origin`, `check_unpushed`)

**Issue:** `init` and `doctor` only ask how many commits the base has that origin lacks, never the reverse. The clone
may already know (last fetch) that `origin/<base>` is ahead. `init` commits anyway, so the two diverge.

**Failure scenario:** the documented flow of one `devflow init` per clone.
1. Clone A runs `init` and pushes the ignore commit.
2. Clone B has fetched, and its `develop` is behind. `doctor` there says the ignore rules are missing, repair
   "run `devflow init`", and shows a green "unpushed commits" line. The missing commit is the one it should pull.
3. `init` in B makes a second ignore commit. State: `[ahead 1, behind 2]`.
4. It prints "push `develop` now: `git push -u origin develop`. Once `origin/develop` has a commit that `develop`
   lacks, `devflow start` refuses". Origin already has one. The push is rejected as non-fast-forward.
5. `doctor` then reports only "1 not on the last fetched `origin/develop`", repair "run `git push origin develop`",
   which is rejected as well.

Before `init`, one `git merge --ff-only` was enough. Afterwards it takes a merge commit or a pull request.

**Tests:** `init_prints_the_push_line_when_the_base_is_ahead` and
`a_remote_commit_after_init_makes_start_refuse_as_diverged` pass with this present. Neither starts from a base that is
behind.

**Reproduced:** yes, steps 1 to 5. `start`'s refusal of the resulting state was not run here; the second test above
covers a diverged base and passes.

**Fix:** count both directions. In `decide`, once a commit is needed, refuse while `refs/heads/<base>..origin/<base>` is
not empty, naming `git merge --ff-only origin/<base>` (or `git merge origin/<base>` when both sides have commits). Make
`push_notice` and `check_unpushed` name the merge, not the push, when origin has commits the base lacks. Add an e2e case
with a second clone that is behind.

### WR-52: when another worktree has the base checked out, `init`'s two refusals point at each other

**File:** `crates/devflow-cli/src/init.rs:178-187` and `207-243`

**Issue:** if the base needs the ignore commit and is not checked out here, `init` says "Run `git switch develop`, then
`devflow init` again". Git refuses that switch when a linked worktree holds `develop`. In that worktree `init` says "this
is a linked worktree. Run `devflow init` in the top directory of the project's main work tree".

**Failure scenario:** the main checkout is on a personal branch and `develop` is checked out in a worktree. Neither
instruction works, and no text names the holder. `start` already handles this case (D-13.3, `base_holder` in
`preflight.rs`); `init` does not.

**Reproduced:** yes. `git switch develop` exits 128, "already used by worktree at ...", and `init` in that worktree
exits 1.

**Fix:** reuse `base_holder`. When another worktree holds the base, say so and name a step that works: add the listed
rules to `.gitignore` and commit in that worktree, then run `devflow init` here, which then only writes `devflow.toml`.

### WR-53: following the repair for a tracked `.gsd/` file can loop

**File:** `crates/devflow-cli/src/init.rs:297-300`, `crates/devflow-cli/src/setup.rs:377`

**Issue:** for a tracked `.gsd/` file, `init` and `doctor` say to run `git rm -r --cached .gsd` and commit. The file is
then untracked. No rule `init` writes covers `.gsd/` (D-27), so the next `init` refuses it: "Commit or remove them".
Committing brings back the first refusal.

**Failure scenario:** a repository that committed `.gsd/` files and has no `.gsd/.gitignore` that ignores them. If GSD's
own ignore file is on disk and covers them, the loop should not occur (not run). Removing the files is the way out, but
the text lists "Commit" first.

**Tests:** `init_refuses_a_derived_file_tracked_on_the_base` follows the repair only for `.planning/state.json`, which
the new rules cover.

**Reproduced:** yes, the full loop.

**Fix:** in `ensure_clean`, when an entry is under `GSD_TRACKED_PATHS`, do not offer "Commit". Say that GSD writes these
files, and to delete them or let GSD write its `.gsd/.gitignore`. Add the `.gsd/` case to the test.

### WR-54: the bare-revision scan silently passes common git forms, and its header names only one blind spot

**File:** `crates/devflow-cli/tests/bare_revision_scan.rs:93-116`, `626-640` (`_ => Vec::new()`), `453-481`, header `8-11`

**Issue:** a verb that is not listed yields no revision slots and no report, so the guard for #207 fails open. The
header says only that a range joined without `format!` is not seen. That case is in fact reported when it reaches a
listed verb.

**Failure scenario:** a later change adds one of these with a plain base name, and the test stays green while a tag of
the same name decides the result. Each gave an empty finding list, while the control `git(["log", base])` was reported:
- `["checkout", base, "--", ".planning"]`, `["checkout", "--detach", base]`
- `["worktree", "add", "--detach", &path, base]`
- `["for-each-ref", "--merged", base, "refs/heads"]`, `["branch", &format!("--merged={base}")]`
- `format-patch`, `cherry`, `range-diff`, `shortlog`, `diff-index`, `read-tree` and `grep` with a bare base
- `if let Some(tip) = other { git(["log", tip]) }` and `for tip in names { .. }`, when an outer `tip: &Revision` exists:
  the pattern binding is skipped and the outer type is used

No current production call was found to use one of the unlisted forms: I printed every git list for which the scan finds
no slot and read them. The shadowing form was not searched for in production.

**Reproduced:** yes, with a copy of the scan compiled in the scratch directory.

**Fix:** fail closed. Keep an explicit list of verbs that take no revision (`add`, `commit`, `status`, `config`,
`ls-files`, `check-ignore`, `symbolic-ref`, `push`, ...) and report any other verb as unclassified. Handle `checkout`
with `--` or `--detach`, `worktree add --detach`, and `--merged`/`--contains` in both spellings for `branch`, `tag` and
`for-each-ref`. In `is_bound_to_a_revision`, treat a pattern binding of the name as unknown. Add these as planted cases.

## Info

### IN-01: the undo of a refused start counts from the base's name, not from the commit it forked from

**File:** `crates/devflow-cli/src/run_ownership.rs:434-442` (callers `:376`, `:423`)

**Issue:** `no_commits_beyond_base` measures against the base branch as it is at
undo time. If the base is rewound or deleted while `start` runs, a branch with no
work of its own counts commits, or cannot be counted, and is kept. The window is
narrow, the result is safe and the message names `discard`. It departs from
D-13.1 (a base that moves changes nothing). By source, not reproduced.

**Fix:** carry `fork_point` in `StartCreated` and count from it.

### IN-02: suggested `git branch` commands do not quote the base name

**File:** `crates/devflow-cli/src/commands.rs:182`, `:3471`, `:4344`

**Issue:** git accepts names holding `$`, `;` or `&`, and these messages print the
name bare in a command meant to be copied. The phase's other copied commands use
`shell_word` for paths. By source, not reproduced.

**Fix:** pass the name through `shell_word`.

### IN-03: two range checks still use bare names (not from this phase)

**Files:** `crates/devflow-cli/src/commands.rs:10033` (`merge-base --is-ancestor
<tag> <base>`), `crates/devflow-core/src/git.rs:647` and `:655` (`origin/main`)

**Issue:** a tag with the same name as the base branch changes the answer doctor
gives about release tags. The phase's scan allowlists the first. Both are
read-only checks. By source, not reproduced.

**Fix:** use `refs/tags/<tag>`, `refs/heads/<base>` and `refs/remotes/origin/main`.

### IN-51: for a base set in `devflow.toml` that has no planning config, the repair never says the name may be wrong

**File:** `crates/devflow-cli/src/setup.rs:528-537`, `crates/devflow-cli/src/init.rs:543-556`

**Issue:** with `base_branch = "trunk"`, where `trunk` lacks the file and `develop` has it, `init` and `doctor` say
"correct `.planning/config.json` on `trunk`". There is no such file to correct, and the likely mistake is the setting.
The environment case does offer the other way out. Reproduced.

**Fix:** for `(Missing, File)`, add `another_base_repair(source)` as the first option, as the environment arm does.

### IN-52: some commit failures that can be known beforehand are found only after `.gitignore` is written and staged

**File:** `crates/devflow-cli/src/init.rs:813-820`

**Issue:** OPERATIONS.md says `init` "checks everything first". Reproduced exceptions:
- a content-free merge in progress. The lines stay staged, so the operator's merge commit would include them (that last
  step was not run);
- an untracked `.gitignore` that `.git/info/exclude` ignores: every rerun fails the same way;
- `core.autocrlf=true` with `core.safecrlf=true`: every rerun fails the same way.

Each message is honest about what was written and gives git's error, so this is not a misreport.

**Fix:** refuse in `decide` while `MERGE_HEAD`, `CHERRY_PICK_HEAD` or `REVERT_HEAD` exists, and when
`git check-ignore .gitignore` matches an untracked file.

### IN-53: a sparse checkout without `.gitignore` gets advice that cannot help

**File:** `crates/devflow-cli/src/init.rs:307-311`, `628-639`

**Issue:** with `.gitignore` tagged skip-worktree, `init` says it "is not as `develop` has it. Commit the change or undo
it". There is no change, and `git status` shows none. Refusing is right; the reason is wrong. Reproduced.

**Fix:** give the index-flag case its own text, naming `git ls-files -v .gitignore`.

### IN-54: printed commands leave out the project path and do not quote branch names

**File:** `crates/devflow-cli/src/init.rs:199-204`, `785-799`, `crates/devflow-cli/src/setup.rs:567`, `640`

**Issue:** `devflow init /path/to/project` from another directory says "run `devflow init` again", which would act on the
current directory. Branch names are printed raw: for the legal name `a;b$(id)` the line is
`git push -u origin a;b$(id)`, which a shell would split and expand if pasted. Reproduced (printed, not pasted). The
56-14 summary accepts the raw names as a known limit; the missing path is not listed there.

**Fix:** pass the names through `shell_word` (`preflight.rs`), and add the project argument when one was given.

### IN-55: `doctor` shows no problem for a base that is only behind origin

**File:** `crates/devflow-cli/src/setup.rs:617-643`

**Issue:** when the last fetched `origin/<base>` is ahead, `doctor` prints a green line, though `start` refuses a base
that is behind and checked out. D-09.4 asks only for the "ahead" direction, so this follows the decision. Reproduced for
`doctor`; the `start` behaviour was read in `preflight.rs`, not run.

**Fix:** covered by counting both directions for WR-51.

## Reviewer A: coverage

### Checked, no finding

- Commit counts, the review base, the orphan check, the monitor log, the handoff
  and the recorded Validate failure all measure from a full ref or a commit id.
- `MeasureStart::Refused` and `Unmeasured` reach their callers; neither is read as
  "no work".
- Config is judged on the resolved base commit, and a dry run writes nothing.
- Cleanup, discard and the sweep never answer "merged" from the fork commit when
  the base is gone (D-13.4).
- The approve clause is right at Code `gaps_found`, at the Plan gate, at the
  reopened gates and at `failure_cap` over a reviewer change.

These are from reading the source, apart from the runs named above.

### Not examined

- `devflow init`, `setup`, `wait` and the docs (reviewer B).
- The `bare_revision_scan.rs` test itself.
- Real agent launches, systemd units, macOS.
- Only three named tests were run. No e2e file and no full suite was run, so this
  report says nothing about whether the suite is green.

### Tests run

`cargo nextest run -j 2 -p devflow --bin devflow --no-tests=fail`, 3 of 3 passed,
all in `pipeline_outcomes::tests`:
`a_reverify_with_incomplete_plans_runs_the_full_execute_pass`,
`the_approve_clause_is_right_for_every_evidence_row`,
`the_approve_clause_names_the_step_the_router_takes`.

_Reviewer: Claude Opus 5.6 (gsd-code-reviewer)_

## Reviewer B: coverage

### What held up

Run in throwaway repositories, with no defect found:
- a rejecting pre-commit hook and the retry, and a hook that stages another file
- `base_branch` empty, `main`, unknown, of a wrong type, or only inside another table
- a tracked `devflow.toml`, and `devflow.toml` as a directory
- `DEVFLOW_BASE_BRANCH` naming another branch
- a submodule, a subdirectory, a linked worktree, and a directory without git
- `status.showUntrackedFiles=no`, and an edit hidden by assume-unchanged (left alone and not committed)
- `wait --json` for `no_run` and `state_unreadable`, and for `no_run` with `RUST_LOG=trace`: one JSON object on stdout

Named tests run, all passing:
- `init::tests::an_inserted_base_branch_reads_back_and_comes_out_clean`
- `init::tests::a_path_is_covered_exactly_when_git_would_ignore_it`
- `wait::tests::every_wait_outcome_reports_its_kind_and_exit_code`
- both tests of `bare_revision_scan`
- `init_e2e`: `init_prints_the_push_line_when_the_base_is_ahead`,
  `a_remote_commit_after_init_makes_start_refuse_as_diverged`, `init_refuses_a_derived_file_tracked_on_the_base`

### Not examined

- A real `devflow start` or a live run in the throwaway repositories. `init`'s live-run refusal was only read.
- `wait --json` at real gates, `running`, `liveness_unreadable` and `runner_exiting`: read, and covered by the unit test
  above, not driven by hand.
- Two `init` runs at once, a commit-signing prompt, a full disk, and macOS.
- The scan's `ALLOWED` and `READERS` entries, one by one.
- The bodies of most `init_e2e` tests and of the `setup.rs` and `init.rs` unit tests.
- `phase7_cli`, `stop_notify_e2e`, `gate_wedge_e2e` and `gate_notify_persist_e2e`: diffs read, tests not run.
- Docs about gates, review, `cleanup` and `discard` were read but not checked against the code (reviewer A's area).
- The full test suite and `scripts/check.sh`.
