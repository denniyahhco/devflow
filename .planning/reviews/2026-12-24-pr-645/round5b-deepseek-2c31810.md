**Finding 1 — should-fix (violates the no-delete-while-worktree-exists invariant; borderline blocking)**
`crates/devflow-cli/src/commands.rs:2543-2559`, `:2679-2699` (`registered_worktree`, lookup by `recorded.file_name()`); the removed basename fallback was at `:2554-2558`.

**Trigger (CONFIRMED by tracing):**
1. The project root is a linked worktree whose directory basename is `phase-NN` (exactly the setup of the new test `cleanup_does_not_take_the_main_checkout_for_the_recorded_worktree`, second case). Git already has `.git/worktrees/phase-NN` for the project itself, so `git worktree add .worktrees/phase-NN ...` gets a suffixed admin entry (`phase-NN1`, per git-worktree docs: the id is “possibly appended with a number to make it unique”).
2. The run is finished and merged, and its worktree has a detached HEAD (as in `cleanup_keeps_a_finished_run_whose_recorded_path_no_longer_resolves`), while `.worktrees` was a symlink that is since removed. The real worktree directory remains on disk and git still lists it under its suffixed entry.
3. `cleanup` skips it in the worktree loop because the listed path is the symlink target, not under `project_root/.worktrees`. It then reaches `cleanup_finished_state`: `registered_worktree` hashes `recorded.file_name()` = `phase-NN`, reads the project's own admin entry, and the filter at :2546 drops it (`same_path(project_root, path)`), yielding `None`. The `worktrees.find` finds neither the recorded path (symlink gone) nor a registered path. The directory checks at :2603 see nothing, the branch is merged, and the detached worktree does not hold `feature/phase-NN` checked out, so `git.delete_branch` runs and `clear_run_state` deletes the state.

**Wrong result:** cleanup removes a finished run's merged branch and state while its worktree is still on disk and still listed by git — contrary to the first rule. Before this diff the old directory-name fallback (`recorded.file_name() == wt.path.file_name()`, excluding only `project_root`) matched the real worktree and kept the run. This state is not the accepted “already-taken name and later moved by `git worktree move`” one: the worktree was never moved; the symlink path stopped resolving, which is the separately tested supported case. It can orphan detached commits and drops the run's state.

**Finding 2 — minor (test passes with wrong advice)**
`crates/devflow-cli/tests/phase7_cli.rs:2164-2167`

`text.contains("git worktree remove") && text.contains("kept")` does not check that the keep line names the moved path. `"kept"` is already present in the summary line (“removed nothing; kept 1 …”), so a regression that printed the old recorded path in the `git worktree remove <path>` advice would still pass; the operator would be told to remove a path that no longer exists. Asserting `kept_arg` (or the full `git worktree remove {kept_arg}`) would catch it. CONFIRMED by tracing the fixture summary output.

**OPERATIONS.md:** the changed sentence matches the intended code path for ordinary worktrees, but its claim that cleanup matches “by the entry git keeps under the directory name it was created with” is false in the collision state above, where git keeps the entry under the suffixed unique id, not `recorded.file_name()`. That is the same gap as Finding 1; I found no other mismatch in the changed text.

No other issues found; I did not build or run tests.
