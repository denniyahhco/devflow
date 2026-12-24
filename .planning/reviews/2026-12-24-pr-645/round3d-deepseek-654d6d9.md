## Findings

### 1. Early `git worktree prune` silently drops on-disk worktrees whose `.git` pointer is missing, and makes cleanup report “no worktree” for a directory that exists — **should-fix (CONFIRMED)**

`crates/devflow-cli/src/commands.rs:1945-1948`
```rust
    // A worktree whose directory was deleted by hand is still registered until git
    // prunes it. Pruned first, its run is read as one with no worktree left, in this pass.
    worktree::prune(project_root)?;
    let worktrees = worktree::list(project_root)?;
```

`git worktree prune` does not only prune worktrees whose directory is gone. With git 2.56.1, if `<wt>/.git` is deleted (or invalid) while `<wt>` and its files remain, `git worktree list --porcelain` shows the entry as `prunable gitdir file points to non-existent location`, and `git worktree prune` removes `.git/worktrees/<id>` entirely. I reproduced this: before prune the entry is listed; after prune it is gone, along with the worktree’s `index`, `HEAD`, `logs/`, and `gitdir`.

Consequences of moving that prune ahead of `worktree::list`:

- A worktree no run record names at `.worktrees/phase-99` whose `.git` file was deleted but whose directory and untracked files remain is no longer in `worktrees`, so the loop at `commands.rs:1949-1975` never calls `unrecorded_worktree_keep_line`. Cleanup prints `no worktrees to clean up` (or omits the directory from its listing) while the directory is still present. `OPERATIONS.md:58` says “A worktree or branch no run record names is kept and named” and that prune is for “a worktree whose directory is gone”; the help snapshot repeats “Keeps every worktree no run record names”.
- For an unloadable state or dead reservation whose derived worktree directory still exists but whose `.git` pointer is missing, `kept_worktree_note` (`crates/devflow-cli/src/run_ownership.rs:259-271`) checks `path.is_dir() && worktrees.iter().any(...)`. The directory check is true but the listing no longer contains it, so `kept_state_keep_reason` (`run_ownership.rs:298-300`) prints `..., with no worktree` and `dead_reservation_removed_line` (`run_ownership.rs:280-282`) prints `, and it has no worktree`, both false.
- The prune also destroys the worktree’s index and detached `HEAD`/reflog. Staged-only changes and commits reachable only from a detached worktree `HEAD` lose their only reference (I confirmed a detached commit on no branch has zero `for-each-ref --contains` after prune).

The new test `cleanup_keeps_a_finished_run_whose_unlisted_worktree_is_still_on_disk` (`tests/phase7_cli.rs:2149`) accepts that prune removes the registration for a recorded finished run, but nothing covers an unrecorded or unloadable-state directory that survives on disk and is reported as absent.

---

### 2. `cleanup` still tells the user to run `devflow discard --phase N` for a FINISHED run in the `--no-worktree` + derived-worktree case — **should-fix (CONFIRMED)**

`crates/devflow-cli/src/run_ownership.rs:245-255`
```rust
pub(crate) fn unrecorded_worktree_keep_line(path: &Path, phase: Option<PhaseId>) -> String {
    let path = path.display();
    let verb = match phase {
        Some(phase) => {
            format!("run devflow discard --phase {phase} to remove the worktree and its branch")
        }
```

Trigger: a finished `--no-worktree` run (`state.finished == true`, `state.worktree_path == None`). The primary checkout is switched off `feature/phase-NN`, then `scripts/phase-worktree.sh` attaches the existing branch at `.worktrees/phase-NN` (script lines 78-91). In `cleanup`’s worktree loop, `recorded_worktree_phase` returns `None` because the finished state has no `worktree_path`; `derived_worktree_phase` returns `Some(N)` because the path is `.worktrees/phase-NN` and the branch is `feature/phase-NN`. Cleanup prints:

> `keeping worktree …/phase-NN: no DevFlow run record names it, so cleanup leaves it; run devflow discard --phase NN to remove the worktree and its branch`

The state-only pass then keeps the finished state because the branch is checked out there. Following the printed advice runs `discard` on a finished run and drops its results from the recalibration trigger, contrary to #643 and to the new `OPERATIONS.md:58` / help claim that a finished run is kept “never `devflow discard`”. The unrecorded-worktree line needs to know that a finished state exists for that phase, or suppress the `discard` advice in that case.

---

### 3. The same-directory-name fallback in `cleanup_finished_state` can bind a finished run to an unrelated same-named worktree — **minor (CONFIRMED)**

`crates/devflow-cli/src/commands.rs:2525-2536`
```rust
        if let Some(wt) = worktrees.iter().find(|wt| {
            crate::run_ownership::same_path(recorded, &wt.path)
                || (recorded.file_name().is_some()
                    && recorded.file_name() == wt.path.file_name()
                    && !crate::run_ownership::same_path(project_root, &wt.path))
        }) {
```

Trigger: a finished run recorded `.worktrees/phase-07`, that directory is gone, and the same repository has an unrelated worktree at `/tmp/phase-07` (any branch, any owner). `find` matches by basename and cleanup returns a keep line saying “the worktree it recorded is still there, at /tmp/phase-07 … remove it with `git worktree remove /tmp/phase-07`”, leaving the merged finished run’s branch and state in place. The run should have been closed out; instead cleanup blocks on a different worktree and advises deleting it. The path match is exact; the fallback matches any basename anywhere in the repository.

---

### 4. A locked worktree whose directory still exists is not kept with an undo line; cleanup retries `git worktree remove` and fails on every run — **minor (CONFIRMED, doc mismatch)**

`OPERATIONS.md:58`
> “git prunes no locked worktree, so a finished run’s locked one is kept, naming `git worktree unlock <path>`.”

`crates/devflow-cli/src/commands.rs:2395-2406` only diagnoses a missing directory:
```rust
    // Cleanup pruned the worktrees whose directory is gone, and git prunes no locked one.
    if matches!(wt.path.symlink_metadata(), Err(err) if err.kind() == std::io::ErrorKind::NotFound)
    {
        held.push(format!(
            "its directory is gone and git still lists it, as it does a locked worktree; run \
             `git worktree unlock {}` first",
```

Trigger: a finished, merged, clean run with `git worktree lock .worktrees/phase-NN` while the directory is still present. `cleanup_worktree_holds` returns empty (branch merged, directory exists, status clean), so `cleanup_phase_worktree` calls `remove_worktree_with_retry(..., false)`. Git refuses a locked worktree (`cannot remove a locked working tree; use 'remove -f -f' to override or unlock first`) on all three attempts; cleanup prints `warning: could not remove worktree ... after retrying` and returns `Unsettled`, exiting non-zero. It never prints a keep line naming `git worktree unlock <path>`, and every later `cleanup` repeats the same failure. git’s stderr happens to mention “unlock first”, but the documented unlock line and keep outcome do not occur.

---

### 5. Two new review-cover tests do not guard what their comments claim — **minor (CONFIRMED)**

**(a) `an_inherited_literal_pathspecs_setting_does_not_hide_a_change` is green if the env plumbing is removed.**  
`crates/devflow-cli/src/review_cover.rs:332-343` only asserts `Ok(ReviewCover::Changed(first))`. If `.envs(env.iter().copied())` at line 44 were deleted, git would run without `GIT_LITERAL_PATHSPECS=1`; with `--no-literal-pathspecs` still present, `diff --quiet` returns 1 and the test still passes. If both the env plumbing and `--no-literal-pathspecs` were removed, the normal diff also returns 1 and the test still passes. I verified with git 2.56.1 that with the env set and no flag the diff exits 0 (`Covered(first)`), so the test only detects flag removal while the env plumbing actually works; the env plumbing itself is untested. `read_cover_in`’s comment (“so a test can stand in for a setting inherited from the caller's environment”) is not enforced.

**(b) No test covers a shallow clone without the notes ref.**  
`review_cover.rs:313-327` only exercises shallow clones after `review()` and `shallow_clone()` fetched `refs/notes/external-review`. If the shallow check at `review_cover.rs:78-82` were moved above the `for-each-ref` check for the notes ref, every test would still pass, but a shallow clone without the notes ref would return an error/“could not be read” instead of `NotUsed`, contradicting `OPERATIONS.md:1132-1134` (“Without that ref the gate says nothing about it”). A shallow-clone-without-ref assertion is missing.

For the record on the three flagged tests: with the env plumbing intact I confirmed each test fails if its flag is removed — `--no-literal-pathspecs` removed + env set gives exit 0 (`Covered`), `--ignore-submodules=none` removed gives exit 0 (`Covered`), and `--topo-order` removed gives rev-list order `merge, planning, base, code`, selecting `base` (`Changed(base)`) instead of `code` (`Covered(code)`).

---

## Categories with no confirmed finding

- **B (`sign_off_review_lines`):** Read `commands.rs:5247-5274, 5444-5524`, `pipeline_outcomes.rs:2320-2328`, `review_cover.rs:121-139`. The function checks `gate_kind` against `HumanNeeded | DisagreementOverHumanNeeded`, returns empty on any `load_state` error, reads the root from `evidence_root(project_root, &state)`, and prints only fixed sentence text (the commit id comes from `rev-list HEAD`, not raw note content). The stored stale copy is cut: the way-on sentence is 386 chars and the shortest reopen cause brings the review sentence to char 458, while `render_gate_context` keeps at most 450 chars including the truncation suffix (413-char head), so status does not print both stale and live copies. Cost for other gates is one extra `read_to_string`/parse per gate; no git calls.
- **D (discard warning placement):** Read `commands.rs:2755-2790, 2793-2814, 4032-4103, 2645-2656` and `tests/phase7_cli.rs:2850-2875, 2808-2845`. The warning is emitted only after `record_run_discarded` returns `Ok` and only when `existing` is `Loaded` with `finished`, and all refusals precede it. A loaded finished run therefore cannot be removed without the warning; the existing positive test at `phase7_cli.rs:2870` covers the successful case. Only an unloadable state whose finished flag cannot be read skips it, which is not distinguishable as finished.
