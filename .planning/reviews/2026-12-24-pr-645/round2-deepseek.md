# Review of the #643/#644 follow-up commit

## 1. should-fix — CONFIRMED: a finished run whose worktree directory was deleted by hand is not handled by one `cleanup`

`crates/devflow-cli/src/commands.rs:2263-2268`:
> `let way_on = if finished_run(existing) { ... "cleanup removes it once its branch is merged into \`{base}\` and the worktree is clean: run \`devflow cleanup\` again then" ... }`

`crates/devflow-cli/src/commands.rs:2389-2391`:
> `"its uncommitted changes could not be counted ({why})"`

Trigger: finished run, merged clean `feature/phase-NN`, and the worktree directory is deleted by shell (`rm -rf .worktrees/phase-NN`) without `git worktree prune`. `git worktree list --porcelain` still lists the path with its branch and a `prunable` line, so `cleanup`'s main worktree loop routes the phase to `cleanup_phase_worktree`, not `cleanup_finished_state`. `uncommitted_changes(&wt.path)` spawns git with a deleted `current_dir`, fails, and `cleanup_worktree_holds` returns "its uncommitted changes could not be counted". The finished-run keep line then says cleanup will remove it once the branch is merged and the worktree is clean, though both are already true. The branch and state remain; only `worktree::prune` at the end of this same pass clears the metadata, so a second `devflow cleanup` is required. The e2e test hides this because it removes the worktree with `git worktree remove --force` (`crates/devflow-cli/tests/phase7_cli.rs:2024-2027`), which also removes the admin entry.

Wrong result: the case the commit says it handles ("one whose worktree was removed by hand", `OPERATIONS.md:58` and the `cleanup_finished_state` doc at `commands.rs:2461-2463`) is not removed on the first cleanup, prints a misleading reason, and is only handled by a second invocation.

## 2. should-fix — CONFIRMED: `cleanup_finished_state` treats a failed `branch_exists` probe as "no branch" and deletes the run state anyway

`crates/devflow-cli/src/commands.rs:2487`:
> `if git.branch_exists(&branch) {`

`crates/devflow-cli/src/commands.rs:2523-2524`:
> `if clear_run_state(project_root, phase) { CleanupOutcome::Removed`

`crates/devflow-core/src/git.rs:276-286`:
> `.output() .map(|o| o.status.success()) .unwrap_or(false)`

Trigger: finished run with no worktree and an unmerged `feature/phase-NN`; if `git rev-parse --verify --quiet refs/heads/feature/phase-NN` fails for any reason other than "absent" (unreadable/corrupt ref, spawn error, transient repository read failure), `branch_exists` returns `false`. `cleanup_finished_state` skips `commits_not_in_develop`, skips the checkout check, and calls `clear_run_state`, returning `Removed`. The unmerged branch survives, but the state holding the run's recorded base is gone. The phase is no longer in `recorded_phases` on the next cleanup (the registry entry is removed at finish), so future cleanup never considers that branch again; `start` will now refuse over a "leftover branch" and name `discard`, contradicting #643. This violates the fail-closed rule stated for `commits_not_in_develop` ("An absent branch or trunk is an error, never `0`", `git.rs:226-229`): absence of a branch and inability to read it are conflated.

## 3. should-fix — CONFIRMED: `OPERATIONS.md` and `cleanup --help` still tell a finished run's operator to use `devflow discard`

`OPERATIONS.md:1281-1287`:
> "`devflow start` removes nothing an earlier run left: over the kept worktree (or, with `--no-worktree`, the kept branch) it refuses with \"phase N: the phase worktree PATH is left from an earlier run, and `start` removes nothing. Run `devflow discard --phase N` to remove ... then run this start again\"."

Trigger: a finished run whose worktree/branch is still kept (the normal state after finishing). The paragraph is under "How a run ends" and immediately follows the finished-run cleanup/discard description, so it addresses that kept worktree/branch. But `launch_guards` checks `StateFact::Finished` in `refuse_an_existing_run` (`commands.rs:1663`) before the leftover checks (`commands.rs:1677-1686`), so `start` actually prints the finished refusal naming `devflow cleanup`, never the quoted `leftover_refusal` text. This is a remaining place where a finished run is told to run `discard`.

Also `crates/devflow-cli/src/main.rs:360-362` (and the snapshot at `crates/devflow-cli/tests/snapshots/devflow-help.txt:13`):
> "Keeps every worktree no run record names and says why it keeps the rest, naming `devflow discard` (or `git worktree remove`, or `devflow resume` for an incomplete run)."

This is now inaccurate: cleanup no longer names `devflow discard` for a finished run, and it omits the new finished state-only branch/state removal.

## 4. minor — CONFIRMED: the finished-run worktree keep line promises a removal cleanup can never perform when the worktree is detached or its merge state is unreadable

`crates/devflow-cli/src/commands.rs:2263-2268`:
> `"cleanup removes it once its branch is merged into \`{base}\` and the worktree is clean: run \`devflow cleanup\` again then"`

`crates/devflow-cli/src/commands.rs:2369-2371`:
> `"it has a detached HEAD, so cleanup cannot tell what removing it would lose"`

Trigger: finished run whose worktree is clean but switched to a detached HEAD (`git checkout --detach` inside `.worktrees/phase-NN`), or whose merge check errors. `held` contains the detached-HEAD reason, but `way_on` still says cleanup will remove it once its branch is merged and the worktree is clean. There is no branch to merge; `cleanup_worktree_holds` will keep this worktree on every future cleanup. `cleanup` exits 0 and directs the operator to repeat an action with an unsatisfiable condition, naming no way to actually remove the worktree.

## 5. minor — SUSPECTED: the shallow check only runs when *no* reviewed commit was found, so a shallow clone that includes an older reviewed commit can still return a wrong cover

`crates/devflow-cli/src/review_cover.rs:74-79`:
> `let Some(newest) = commits.lines().find(|commit| reviewed.contains(commit)) else { ... let (_, shallow) = git(root, &["rev-parse", "--is-shallow-repository"], &[0])?; if shallow.trim() != "false" { return Err("the clone is shallow, so its history is not all here".to_string()); }`

Trigger: shallow clone whose truncated history still contains a reviewed commit `R_old`, while the notes ref (fetched separately) also holds a note on a newer reviewed commit `R_new` that was truncated away on another merged branch. `find` succeeds on `R_old`, so the `else` and shallow test never run; `read_cover` returns `Covered(R_old)` or `Changed(R_old)` instead of the unknown error. Because the clone cannot know whether `R_old` is the newest note in the full history, the sentence can state that `R_old` "covers the code committed at HEAD" when a newer review note exists on the full history. A safer check is to test shallowness whenever the notes ref lists commits not found in `rev-list HEAD` (or whenever the repo is shallow and matching notes were not all resolved), not only when no reviewed commit matched at all.

## 6. minor — CONFIRMED: the new review_cover hardening for three of the five items has no test that would fail if the hardening were removed

Read all tests in `crates/devflow-cli/src/review_cover.rs:187-320`: none sets `GIT_LITERAL_PATHSPECS`, none creates a submodule (or sets `diff.ignoreSubmodules=all` with a gitlink change), and none creates a date-skewed parent/child pair of reviewed commits. Removing `.arg("--no-literal-pathspecs")` (`review_cover.rs:33`), `"--ignore-submodules=none"` (`review_cover.rs:88`), or `"--topo-order"` (`review_cover.rs:73`) leaves every test in the module green. The tests added by this commit cover only the exact notes-ref match (`a_ref_under_the_name_is_not_the_notes_ref`), textconv/`--no-ext-diff`, and the shallow no-match case; they would not detect a regression in those three new flags.

---

Checked with no finding:

- **Discard warning (`commands.rs:2532-2540`, `2656-2662`)**: printed with `eprintln!` only when `existing` loads with `finished`, after the listing and all refusal checks, before `record_run_discarded`; it adds no branch and changes neither removals nor exit code. It is not printed for stopped, missing, or unloadable states. Minor wording caveat only: if `record_run_discarded` then fails, the warning already printed even though nothing is removed.
- **Non-finished discard advice**: `incomplete_run_keep` (`commands.rs:2557-2569`), `kept_state_keep_reason` in `run_ownership.rs:292-305` (now reached only for unloadable/other states), and the non-finished arms of `cleanup_phase_worktree` (`commands.rs:2269-2274`) still name `devflow discard`; the `StateFact::Unloadable`, incomplete, and reservation-only guard arms are unchanged.
- **Exact notes-ref match (`review_cover.rs:56-64`)**: `for-each-ref --format=%(refname) refs/notes/external-review` returns the full ref name and includes the exact ref, so comparing `name == NOTES_REF` correctly rejects `refs/notes/external-review/codex` without rejecting the real ref (confirmed with local git).
- **`--no-literal-pathspecs` and `--ignore-submodules=none` mechanics**: local git confirms `git --no-literal-pathspecs diff ... -- ':(top)' ':(top,exclude).planning'` detects a code change under `GIT_LITERAL_PATHSPECS=1` where the unflagged command returns no difference, and `--ignore-submodules=none` is the documented override for submodule-ignore config. The gap is test coverage, not the flags' behavior.
