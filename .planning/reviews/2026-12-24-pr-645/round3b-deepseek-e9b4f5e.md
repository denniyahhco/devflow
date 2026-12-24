# Review of REVIEW.diff (PR #645, round 3 pass 2)

## CONFIRMED

### 1. `should-fix` — a finished run's branch and state are deleted while its worktree is still listed by git and still on disk (`commands.rs:2524-2553`, `2586-2605`)

```rust
// commands.rs:2524-2543
if let Some(wt) = worktrees
    .iter()
    .find(|wt| crate::run_ownership::same_path(recorded, &wt.path))
...
// commands.rs:2545-2547
match recorded.symlink_metadata() {
    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
```

`same_path` is `canonicalize(...).unwrap_or(path)` (`run_ownership.rs:200-203`), and `recorded` is the path `start` wrote (`<root>/.worktrees/phase-NN`). If the `.worktrees` symlink is removed or retargeted — or if the worktree was moved with `git worktree move` — `recorded` cannot be canonicalized, so it is compared as written: `<root>/.worktrees/phase-NN` ≠ `/elsewhere/phase-NN` (the path git lists). `recorded.symlink_metadata()` then returns `NotFound`, which the code reads as "no worktree left", and it proceeds to the branch check.

Trigger, using the commit's own fixture (`cleanup_keeps_a_finished_run_whose_recorded_worktree_is_still_there`): symlink `.worktrees` → `elsewhere`, add phase 25 worktree there, `git checkout --detach`, add `stray.txt`, then `rm root/.worktrees`, then `devflow cleanup`. git still lists `/elsewhere/phase-25` (its gitdir is intact; prune does not remove it). `cleanup_finished_state` sees no `same_path` match, `NotFound`, branch `feature/phase-25` merged and not checked out (worktree is detached), and prints `deleted merged branch feature/phase-25` / `removed run state ...`, exiting 0.

Wrong result: the run record is deleted while its worktree still holds detached commits and untracked files, and the worktree is never even named — the worktree pass's filter `wt.path.starts_with(&worktrees_dir)` (`commands.rs:1950`) skips paths outside `.worktrees/` and the state pass has now been emptied. After that, no later cleanup mentions it either. This contradicts `OPERATIONS.md:58`: "It removes nothing this way while the worktree the run recorded is still there: one git still lists at a path outside `.worktrees/` … or a directory still on disk that git no longer lists." Here git lists it *and* the directory is on disk; only the recorded path no longer resolves.

### 2. `should-fix` — a locked worktree outside `.worktrees/` whose directory is gone keeps the finished run forever with an instruction that cannot be followed; the new `git worktree unlock` hint is unreachable (`commands.rs:1950-1951`, `2396-2405`, `2586-2592`)

The unlock hint lives only in `cleanup_worktree_holds`, which is reached only through the worktree pass, which only iterates `wt.path.starts_with(&worktrees_dir)` (`commands.rs:1950`). A recorded worktree listed outside `.worktrees/` (the symlinked-`.worktrees` case this commit adds a test for) goes to `cleanup_finished_state` instead.

Trigger: the commit's fixture with `.worktrees` symlinked, `git worktree lock .worktrees/phase-25`, `rm -rf` the directory (the locked worktree survives the early prune, as git reports it without `prunable`). Then `devflow cleanup`:

- `same_path(recorded, wt.path)`: both canonicalizations fail (directory gone), so `recorded != wt.path`, no match.
- `recorded.symlink_metadata()` → `NotFound`.
- branch `feature/phase-25` exists and is merged; the checkout scan at `commands.rs:2586-2592` finds the locked worktree (`wt.branch == Some("feature/phase-25")`) and keeps with `"its merged branch feature/phase-25 is checked out at /elsewhere/phase-25; switch that checkout to another branch"`.

Wrong result: the suggested action targets a directory that no longer exists, so `git` there fails; cleanup exits 0 and repeats the same line on every later run. `git worktree unlock` is never named. (If the worktree is detached instead, finding 1 applies: the state and branch are deleted and the listing still shows the locked, directory-less worktree.) The same reachability gap exists for an unlocked/locked *unrecorded* worktree whose directory is gone and which is locked: `recorded_worktree_phase` returns `None`, so `cleanup_worktree_holds` never runs and the keep line is only `unrecorded_worktree_keep_line` naming `devflow discard --phase N` — also contradicting `OPERATIONS.md:58` "git prunes no locked worktree, so one of those is kept, naming `git worktree unlock <path>`."

### 3. `minor` — the early `git worktree prune` drops a worktree whose directory still exists when its `.git` pointer file is gone, losing the unrecorded keep line (`commands.rs:1946-1948`)

```rust
// A worktree whose directory was deleted by hand is still registered until git
// prunes it. Pruned first, its run is read as one with no worktree left, in this pass.
worktree::prune(project_root)?;
```

`git worktree prune` does not test whether the directory is gone; it prunes when the gitdir pointer (`<path>/.git`) is missing. Verified with git 2.56.1: after `git worktree add`, `echo untracked > ../wt5/stray.txt`, `rm ../wt5/.git`, `git worktree prune`, the listing loses `wt5` while `ls ../wt5` still shows the tracked file and `stray.txt`.

Before this commit, `worktree::list` still listed such an entry (`prunable gitdir file points to non-existent location`) and cleanup named it:
- an unrecorded phase worktree got `keeping worktree <path>: no DevFlow run record names it…` via `unrecorded_worktree_keep_line`;
- a state that does not load went through `kept_worktree_note` and got `its worktree <path> is kept (no run record names it)`.

After the early prune, both are silent: an unrecorded directory with untracked files is skipped by the worktree pass forever and cleanup prints `no worktrees to clean up` (exit 0); an unloadable state's keep line changes to `…, with no worktree via kept_state_keep_reason` (`run_ownership.rs:298-301`). This is not the decided "unrecorded worktree whose directory is gone" case — the directory and its files are still there. It also makes the OPS sentence "Cleanup first prunes the registration of a worktree whose directory is gone" (`OPERATIONS.md:58`) describe a stricter condition than the command enforces.

### 4. `minor` — the named way-on `git worktree remove <path>` fails on the exact dirty worktree that line is printed for (`commands.rs:2537-2541`)

```rust
"the worktree it recorded is still there, at {}, a path cleanup removes no \
 worktree from; remove it with `git worktree remove {}`{detached}",
```

The commit's own fixture creates an untracked `stray.txt` in that worktree. `git worktree remove <path>` refuses a worktree containing untracked or modified files without `--force` (and a locked one needs unlock / `-f -f`). The test only asserts `text.contains("git worktree remove")`; running the printed command errors. Given the rule that cleanup must name a way on that works, the line should name `--force` (or say why it refuses) for the dirty case, and the checkout-switch line in finding 2 has the same "named command fails" problem.

### 5. `minor` — the new `cleanup_finished_state` paths are largely untested (`commands.rs:2520-2522`, `2560-2567`, `2596-2605`; `tests/phase7_cli.rs:2053-2210`)

- The re-list `worktree::list(project_root)` at `commands.rs:2520` is not what any added test discriminates: in both `cleanup_keeps_a_finished_run_whose_recorded_worktree_is_still_there` and `cleanup_keeps_a_finished_runs_branch_that_another_checkout_holds`, the worktree/checkout already exists before cleanup's outer `worktrees` list, which passes the same worktrees including those outside `.worktrees/`. Replacing the re-list with the outer list leaves every new test passing, so the OPS claim "The worktrees are listed again under the phase's holder for this" has no regression guard.
- No test exercises: `local_branch_exists` returning an error (exit code other than 0/1), the new `PartlyRemoved` branch when the branch is deleted and `clear_run_state` fails, the `worktree::list` error or `symlink_metadata` error paths, or the decided "shallow clone without the notes ref reads as not used" behavior (the only shallow test has the ref).

## No findings in B, C, D (code read)

- **B (status / `sign_off_review_lines`, `commands.rs:5447-5473`, `5253`, `5505-5517`)**: the root is `evidence_root(project_root, &state)`, the same expression `validate_gate_context` uses (`pipeline_outcomes.rs:2332-2335`); the kind is re-read from the gate file because `OpenGate` carries no kind; unparsable gate files and missing/unloadable state return empty; `sentence` emits only fixed prose plus a hex commit id, and git error detail only goes to `tracing`. I also measured the real HumanNeeded/Disagreement context: the way-on lead alone is ~386 chars and the review sentence starts at ≥ ~494 chars, past the 411-char head of the 450-char display cut, so status does not print the stale stored sentence next to the live one. Only cost note: each sign-off gate now spawns 5 git processes including `rev-list HEAD --topo-order` (full history) and a tree diff per `status` call; other gates add only one file read + JSON parse.
- **C (`review_cover.rs` in full, `devflow-core/src/git.rs` scrub lists)**: shallow check is after the ref test and before `notes list`; in a worktree the common-dir shallow file is resolved by git. I verified locally that `git --no-literal-pathspecs` overrides inherited `GIT_LITERAL_PATHSPECS=1` (and without the flag the diff returns 0 / `Covered`), that `.gitmodules ignore = all` makes `git diff` report no change without `--ignore-submodules=none` in a checked-out repo, and that the date/dag ordering in `commit_dates_do_not_reorder_reviewed_commits` returns `base` before `code` without `--topo-order` and `code` first with it — so each of the three tests fails if its flag is removed. `GIT_LITERAL_PATHSPECS` is not in the scrub lists, so the test's `read_cover_in` env plumbing faithfully simulates production.
- **D (`discard`, `commands.rs:2732-2782`, `record_run_discarded`, `remove_discarded`, `finished_discard_warning`)**: every refusal (`refuse_discard_of_a_checked_out_branch`, `refuse_discard_of_branch`, liveness, empty-items) runs before `record_run_discarded`; `remove_discarded` has no post-warning refusal, only removals. The only paths that remove a finished run's leftovers without the warning are a state that is `Missing`/`Unloadable`, where "finished" is unknowable (and `record_run_discarded` also writes no `run_discarded`), which is pre-existing. `recalibration.rs:187/710` drops results from the `run_discarded` event itself, so the warning remains accurate even when a later removal fails and the rerun message is printed.
