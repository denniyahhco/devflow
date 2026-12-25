Three findings. No edits were made.

## 1. Blocking — unreadable worktree in the main worktree path still exits 0

**Where:** `crates/devflow-cli/src/commands.rs:2270-2306`, `:2398-2427` (folds read errors into `held`; only `NotFound` at `:2411` is special), and `:2306` returns `CleanupOutcome::Kept`.

**Trigger:** A finished, merged run whose recorded worktree is git-listed and matched by `recorded_worktree_phase` (so `cleanup_phase_worktree` handles it), with the path unreadable *after* metadata succeeds or with a metadata error other than `NotFound`. Concrete: create the worktree normally under a real `.worktrees`, lock it, replace `.worktrees/phase-N` with a self-referential symlink (or `chmod 000` the directory). `prune` skips the locked registration, `git worktree list` still lists the path, and `same_path` compares the two uncanonicalizable strings as equal, so this goes to `cleanup_phase_worktree`, not `cleanup_finished_state`.

**Wrong result:** `cleanup_worktree_holds` turns `git.commits_not_in_develop` error (`:2404-2407`) or `uncommitted_changes` error (`:2421-2427`) into a `held` string. `cleanup_phase_worktree` then prints the finished-run keep line ending “run `devflow cleanup` again then” and returns `Kept`; `cleanup` exits **0**. This violates the rule that an unreadable path keeps everything **and exits non-zero**, and the OPERATIONS.md cleanup row (“a list, a branch or a directory that cannot be read keeps everything and makes the exit non-zero”). Repeating the verb makes no progress and the line does not tell the operator what must be fixed. The new test only exercises the `cleanup_finished_state` path, so it stays green with this path broken. **CONFIRMED** by source trace.

## 2. Should-fix — `cleanup_finished_state` treats a metadata-OK but unreadable directory as readable

**Where:** `crates/devflow-cli/src/commands.rs:2557-2577` (the `Ok(_) => {}` at `:2558`) and `:2586-2603` (the `Ok(_)` at `:2588`).

**Trigger:** A finished, merged run whose recorded worktree is matched through the basename fallback (e.g. `.worktrees` symlink removed so git lists the real path, then `chmod 000` that directory), or a moved project whose new `.worktrees/phase-N` is `chmod 000` (or a final-component symlink loop, where `symlink_metadata` returns `Ok` for the symlink itself).

**Wrong result:** `symlink_metadata` succeeds, so the code returns `keep(...)` and exits **0**. It never probes whether the directory can actually be read, contradicting both the rule and the OPERATIONS.md sentence quoted above. (`Err` other than `NotFound` is handled as `unsettled`; `Ok` is not.) **CONFIRMED** by source trace.

## 3. Should-fix — `status` prints a review line from the wrong checkout when the worktree path exists but is not the run’s checkout

**Where:** `crates/devflow-cli/src/commands.rs:5520-5525` (`if !root.is_dir()`); reading occurs via `crates/devflow-cli/src/review_cover.rs:41-46`, which runs `git` with only `current_dir(root)`.

**Trigger:** A gate that takes a sign-off with a loaded state whose `worktree_path` is `/proj/.worktrees/phase-N`, where the directory exists but is no longer a git worktree — delete only its `.git` file (as in `cleanup_keeps_a_finished_run_whose_unlisted_worktree_is_still_on_disk`), or delete the worktree and recreate a plain directory at the same path inside the project.

**Wrong result:** `root.is_dir()` is true, `git_command(root)` starts in `/proj/.worktrees/phase-N`, and git walks up to `/proj/.git`. `status` then prints a coverage/changed sentence read from the **main project’s HEAD**, not the run’s checkout, even though it cannot read the run’s own checkout. If the path is outside any repository, `sentence` still prints “Whether an external review covers the current code could not be read from git.” — again a review line when the checkout cannot be read. OPERATIONS.md (`:1127`) only promises silence when the worktree is “gone”; the stated rule is stronger (“only when it can read the run’s own checkout”). The added test only removes the directory, so it passes with this wrong. **CONFIRMED** by source trace.
