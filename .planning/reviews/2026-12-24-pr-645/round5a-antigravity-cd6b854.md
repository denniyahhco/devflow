### Findings

#### 1. `blocking` — [commands.rs:2543-2586](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/commands.rs#L2543-L2586), [commands.rs:2675-2700](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/commands.rs#L2675-L2700) (**CONFIRMED**)
**`cleanup_finished_state` refuses to close out a finished run whose worktree is gone, and tells the operator to `git worktree remove` the project checkout itself (or another unrelated worktree).**

- **Exact trigger:**
  - *(a) Direct regression on `project_root`:* The main repository is at `/parent/main` and `project_root` is a linked worktree named after the phase, `/parent/phase-41` (`git -C /parent/main worktree add /parent/phase-41 develop`, registered at `/parent/main/.git/worktrees/phase-41`). Phase 41 runs in `/parent/phase-41` (recording `worktree_path = /parent/phase-41/.worktrees/phase-41`), finishes, merges into `develop`, and its worktree is removed (`git worktree remove` or `rm -rf`). The operator runs `devflow cleanup` in `/parent/phase-41`.
  - *(b) Unrelated worktree with no creation-time collision and no move:* Phase 40 finishes in `/repo`, merges, and `/repo/.worktrees/phase-40` is removed (freeing `<common>/worktrees/phase-40`). Another linked worktree with basename `phase-40` is then created in the same git repository (e.g. `git worktree add /tmp/phase-40 other-branch`, or a sibling linked checkout running its own phase 40 at `/repo2/.worktrees/phase-40`, even if later moved with `git worktree move`). The operator runs `devflow cleanup` in `/repo`.
- **Wrong result:**
  - `registered_worktree` looks up `<common>/worktrees/<recorded.file_name()>/gitdir` solely by basename, and the diff removed the prior `&& !crate::run_ownership::same_path(project_root, &wt.path)` guard under the assumption that `"the main checkout has no such entry"` ([commands.rs:2674](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/commands.rs#L2674)) — which does not hold when `project_root` itself is a linked worktree. (The new test [phase7_cli.rs:2184-2208](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/tests/phase7_cli.rs#L2184-L2208) only tests `main` named `phase-41` with `project_root` named `dev`, not the symmetric case.)
  - In both triggers, the run's own worktree is gone, yet `cleanup_finished_state` matches `/parent/phase-41` (or `/tmp/phase-40`) in `worktrees`, keeps the finished run's branch and state forever (violating rule 2), and advises `remove it with git worktree remove /parent/phase-41, then run devflow cleanup again` — telling the operator to remove `project_root` itself (which holds `.devflow/state-41.json`) or an unrelated worktree.

---

#### 2. `should-fix` — [commands.rs:2551-2593](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/commands.rs#L2551-L2593), [commands.rs:2691-2697](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/commands.rs#L2691-L2697) (**CONFIRMED**)
**Relative `gitdir` paths (`worktree.useRelativePaths = true`) fail to match a listed locked worktree whose directory is gone, exiting non-zero with a false "does not list it" error and dropping the unlock and detached-commit instructions.**

- **Exact trigger:**
  1. Repository has `git config worktree.useRelativePaths true` (so `<common>/worktrees/<name>/gitdir` stores a relative path such as `../../../../elsewhere/kept/.git`, which `registered_worktree` explicitly intends to support at [commands.rs:2692](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/commands.rs#L2692)).
  2. A finished run's worktree is moved with `git worktree move` to `/elsewhere/kept` (or created through a symlinked `.worktrees` whose symlink is later removed), detached onto a new commit, locked (`git worktree lock`), and its directory deleted (`rm -rf /elsewhere/kept`).
  3. `devflow cleanup` runs.
- **Wrong result:**
  - `entry.join(gitdir.trim_end_matches('\n')).parent()` does not normalize `..` components, returning `<repo>/.git/worktrees/phase-NN/../../../../elsewhere/kept`, while `git worktree list --porcelain` normalizes the path to `/elsewhere/kept`.
  - Because `/elsewhere/kept` does not exist on disk, `same_path` ([run_ownership.rs:192-195](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/run_ownership.rs#L192-L195)) fails `canonicalize()` on both sides and falls back to raw `PathBuf` equality, which is `false`.
  - `worktrees.iter().find(...)` misses `wt` and falls through to `if let Some(path) = registered` ([commands.rs:2587-2593](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/commands.rs#L2587-L2593)): `cleanup` exits non-zero (`Unsettled`), falsely claims git `"does not list it"`, gives no way on (`"once that is settled"` instead of `git worktree unlock /elsewhere/kept`), and omits `detached_commit_first(wt)` (`git branch <name> <head>`), risking loss of the detached commit when the operator unlocks and reruns `cleanup`.

---

#### 3. `should-fix` — [commands.rs:5566-5572](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/commands.rs#L5566-L5572), [OPERATIONS.md:1128-1131](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/OPERATIONS.md#L1128-L1131) (**CONFIRMED**)
**`sign_off_review_lines` only checks `state.worktree_path.is_some() && !root.join(".git").exists()`, so `status` still prints a review line (or reads a parent/main checkout) when the run's own checkout cannot be read.**

- **Exact triggers:**
  - *(a) Non-git `.git` directory in worktree:* `state.worktree_path = Some(wt)` under `project_root/.worktrees/phase-NN`, where `wt/.git` is an empty/non-git directory instead of a `.git` file. `Path::exists()` returns `true` for directories; git's repository discovery rejects the non-git `.git/` directory and walks up to `project_root/.git`.
  - *(b) Dangling, corrupt, or unreadable `.git` file in worktree:* `state.worktree_path = Some(wt)` where `wt/.git` exists on disk, but its `gitdir:` target was removed/moved, or the file is empty/corrupt/unreadable (`chmod 000`). `Path::exists()` returns `true`, so `review_cover::sentence(&root)` runs `git for-each-ref` ([review_cover.rs:64-70](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/review_cover.rs#L64-L70)), which exits 128 (`fatal: not a git repository`).
  - *(c) `--no-worktree` run whose checkout lost `.git`:* `state.worktree_path = None` and `project_root/.git` is gone. Because line 5569 guards with `state.worktree_path.is_some() &&`, the check is skipped entirely.
- **Wrong result:**
  - In *(a)* and in *(c)* when nested under a parent git repo, `status` prints a review line answering for the **main/parent checkout's HEAD** instead of the run's own checkout (violating rule 4, and mismatching [OPERATIONS.md:1130](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/OPERATIONS.md#L1130), which says `"has lost its .git file"`).
  - In *(b)* and in *(c)* outside any git repo, `review_cover::sentence` ([review_cover.rs:130-134](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/review_cover.rs#L130-L134)) returns `"Whether an external review covers the current code could not be read from git."`, so `status` prints a review line when `root` is no longer a readable checkout — even in a repository that has no `refs/notes/external-review` (violating rule 4, the doc comment at [commands.rs:5548](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/crates/devflow-cli/src/commands.rs#L5548), and [OPERATIONS.md:1131](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r5/agy/OPERATIONS.md#L1131)).

---

### Notes on Other Checks
- **Rule 1 (no deletion while worktree is on disk/listed; unreadable path exits non-zero):** No deletion bug found in the diff outside the known/accepted list.
- **Rule 3 (no `devflow discard` for finished runs):** All touched keep/unsettled paths name `git worktree remove`, `git worktree unlock`, or `devflow cleanup`, never `discard`.
- **`OPERATIONS.md:58`:** Matches the intended lookup (`registered_worktree`) aside from Findings 1–2 above.
