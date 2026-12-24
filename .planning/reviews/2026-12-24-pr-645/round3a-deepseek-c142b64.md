## 1. Detached-HEAD finished worktree advice can lose an unreferenced commit

**Severity:** should-fix
**Status:** CONFIRMED

`crates/devflow-cli/src/commands.rs:2273-2278`

> `"cleanup removes it once the worktree has its branch {} checked out, that branch is merged into `{base}` and the worktree is clean: run `devflow cleanup` again then"`

Trigger: a finished, merged run whose worktree has a detached HEAD that is not a commit on `feature/phase-NN`, for example:

```sh
git -C .worktrees/phase-N checkout --detach
git -C .worktrees/phase-N commit --allow-empty -m "unmerged detached work"
devflow cleanup
```

`cleanup_worktree_holds` holds on the detached HEAD (`commands.rs:2381-2383`), but the new keep line tells the operator to check out `feature/phase-NN` and run cleanup again. After that checkout the worktree is clean, the branch is merged, `cleanup_worktree_holds` is empty, and `cleanup_phase_worktree` removes the worktree, force-deletes `feature/phase-NN`, and removes the state (`commands.rs:2262-2360`). The extra detached commit is left unreachable from any branch or ref (reflog only), so it is eventually lost. The keep reason itself says “cleanup cannot tell what removing it would lose”, yet the way-on instructs how to make cleanup remove it. The same hazard exists in the new `cleanup_finished_state` keep line at `commands.rs:2520-2525` (“remove it with `git worktree remove …`”) for a recorded worktree outside `.worktrees/` that is detached at an unmerged commit: removing that worktree loses the detached commit while leaving the branch untouched.

## 2. A locked worktree with a deleted directory is never pruned and no DevFlow verb removes it

**Severity:** should-fix
**Status:** CONFIRMED

`crates/devflow-cli/src/commands.rs:1946-1948`

> `// A worktree whose directory was deleted by hand is still registered until git`  
> `// prunes it. Pruned first, its run is read as one with no worktree left, in this pass.`  
> `worktree::prune(project_root)?;`

and `OPERATIONS.md:58`

> `Cleanup first prunes the registration of a worktree whose directory is gone, so a directory deleted by hand counts as removed in the same pass.`

Trigger:

```sh
git worktree add .worktrees/phase-30 feature/phase-30
git worktree lock .worktrees/phase-30 --reason held
rm -rf .worktrees/phase-30
devflow cleanup
```

`git worktree prune` deliberately skips locked worktrees, so `worktree::list` still lists `.worktrees/phase-30`. The worktree pass reaches `cleanup_phase_worktree`, `cleanup_worktree_holds` calls `uncommitted_changes` on the missing directory, git fails to start there, and the kept reason is the misleading “its uncommitted changes could not be counted …” (`commands.rs:2397-2403`). For a finished run the line then says “cleanup removes it once its branch is merged into … and the worktree is clean: run `devflow cleanup` again then” (`commands.rs:2269-2272`), which never becomes true. `discard` also refuses at `commands.rs:3891-3897` with “If its directory is gone, run `git worktree prune`”, which is a no-op on the locked entry. Neither verb removes it; only manual `git worktree unlock`/`prune` does, and no line names that. The same held text substitutes the wrong reason for the keep, and the OPERATIONS statement is false for this state.

## 3. A shallow clone without the notes ref still answers “not used” instead of “unknown”

**Severity:** should-fix
**Status:** CONFIRMED

`crates/devflow-cli/src/review_cover.rs:69-83`

> `let (_, refs) = git(root, env, &["for-each-ref", "--format=%(refname)", NOTES_REF], &[0])?;`  
> `if !refs.lines().any(|name| name == NOTES_REF) {`  
> `    return Ok(ReviewCover::NotUsed);`  
> `}`  
> `// A shallow clone's history stops short: ... Unknown, whatever it shows.`  
> `let (_, shallow) = git(root, env, &["rev-parse", "--is-shallow-repository"], &[0])?;`

Trigger: `git clone --depth 1 <repo-with-external-review-notes>` without a later `fetch origin refs/notes/external-review:refs/notes/external-review`. A default shallow clone does not fetch notes refs; I verified `rev-parse --is-shallow-repository` prints `true` and `for-each-ref refs/notes/external-review` is empty. `read_cover` returns `Ok(ReviewCover::NotUsed)` and `sentence` returns `""`, so a sign-off gate prints nothing. This contradicts the commit’s stated rule that “any shallow repository is an error (unknown), checked before the notes are read” and `OPERATIONS.md:1123-1125` (“a failed read, or any shallow clone … it says the cover could not be read”). The `a_shallow_clone_is_unknown` test misses this because `shallow_clone` explicitly fetches the notes ref (`review_cover.rs:302-305`), so it still passes with the shallow check left after the early return.

The other two new tests do fail if their flags are removed, as intended: without `--no-literal-pathspecs` the `GIT_LITERAL_PATHSPECS=1` diff exits 0 instead of 1; without `--ignore-submodules=none` the `.gitmodules` `ignore = all` diff exits 0; without `--topo-order` `rev-list` lists `base` before `code` and `read_cover` returns `Changed(base)` instead of `Covered(code)`.

## 4. Status reads the review cover from the wrong root when state is missing/unloadable or the recorded worktree path is not a git worktree

**Severity:** should-fix
**Status:** CONFIRMED

`crates/devflow-cli/src/commands.rs:5441-5445`

> `let root = match workflow::load_state(project_root, gate.phase) {`  
> `    Ok(state) => crate::pipeline_outcomes::evidence_root(project_root, &state),`  
> `    Err(_) => project_root.to_path_buf(),`  
> `};`  
> `let sentence = crate::review_cover::sentence(&root);`

Trigger A (missing/unloadable state): an open `human_needed` gate exists for a phase whose state file was removed or is corrupt, while the run's worktree was `.worktrees/phase-N`. `status` lists the phase from its gate file as `Debris` (`not_live_status`, `commands.rs:3711-3716`) and still renders the gate through `brief_phase_lines`/`render_pending_gate_banner`. `sign_off_review_lines` falls back to `project_root`, so it prints a live “covers the code committed at HEAD” or “Warning: code changed …” computed from the main checkout HEAD (usually the base branch), not the branch the gate's stored sentence described. That can tell the operator the reviewed code covers HEAD when it is describing a different branch.

Trigger B (recorded worktree path still on disk but no longer git-listed): this is a state that `cleanup_finished_state` explicitly preserves at `commands.rs:2529-2534` (“still on disk; remove that directory”). If the recorded path is now a plain directory under the project root (for example `.worktrees/phase-N` still exists without its `.git` file), `evidence_root` returns it, and `git -C .worktrees/phase-N` walks up to the parent repository, so `read_cover` reads the main checkout's HEAD and prints that sentence under the gate. The wrong reading comes from a different repository root/HEAD than the gate is about; it should not silently read the enclosing repo.

## 5. Early prune silently drops the keep line for an unrecorded worktree whose directory was deleted

**Severity:** minor
**Status:** CONFIRMED

`crates/devflow-cli/src/commands.rs:1948` and `1965-1973`

> `worktree::prune(project_root)?;`  
> …
> `None => {`  
> `    println!("{}", crate::run_ownership::unrecorded_worktree_keep_line(...));`  
> `    outcomes.push(CleanupOutcome::Kept);`  
> `}`

Trigger: no run state for phase 42, branch `feature/phase-42` exists, `.worktrees/phase-42` is checked out on it, and the directory is deleted by hand (`rm -rf .worktrees/phase-42`). Before this commit `worktree::list` still listed the unrecorded worktree, so cleanup printed the keep line from `run_ownership.rs:245-253` naming `devflow discard --phase 42` (or `git worktree remove`). Now the early prune removes the registration before the loop, the loop sees nothing, and cleanup prints “no worktrees to clean up” while leaving the orphan `feature/phase-42` branch unnamed. This contradicts `OPERATIONS.md:58` “A worktree or branch no run record names is kept and named”.

## 6. The new status test cannot catch a wrong root

**Severity:** minor
**Status:** CONFIRMED

`crates/devflow-cli/src/commands.rs:10035-10112`

The test writes only a `GateFile` for phase 6441; it never writes a state or a run worktree. Every call therefore takes the `Err(_) => project_root.to_path_buf()` branch at `commands.rs:5443`, or the same root via an already-missing state. An implementation of `sign_off_review_lines` that always called `review_cover::sentence(project_root)` and ignored `workflow::load_state`/`evidence_root` entirely would pass this test, including the “read when status runs” part. It also calls `brief_gate_lines` and `render_pending_gate_banner` directly rather than `status_report`, so the nonverbose path that only visits phases with rows is not exercised.

## D — no finding

Read `discard` (`commands.rs:2724-2762`), `record_run_discarded` (`commands.rs:2768-2785`), `remove_discarded`/`remove_discarded_debris`, and the finished-run warning (`commands.rs:2619-2627`). A `Loaded` finished state always reaches `record_run_discarded` inside the `?`, so a failed append prints neither the warning nor removes anything, and if the append succeeds the `run_discarded` record has already dropped the results from the recalibration trigger even when a later file removal fails. No path removes a loaded finished state without passing the warning; `record_run_discarded` cannot return `Ok(false)` for a `Loaded` finished state.
