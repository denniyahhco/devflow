# Review of REVIEW.diff (PR #645, round 3)

## CONFIRMED

### 1. Hand-moved/renamed worktree is pruned first, then its branch and state are deleted while the directory and its uncommitted files are still on disk — should-fix

**Files/lines**
- `crates/devflow-cli/src/commands.rs:1946-1949`: `worktree::prune(project_root)?; let worktrees = worktree::list(project_root)?;`
- `crates/devflow-cli/src/commands.rs:2530-2556`: the worktree check only searches freshly listed worktrees, and the on-disk check is `recorded.symlink_metadata()` on the recorded path only.
- `crates/devflow-cli/src/commands.rs:2572-2613`: after that, a merged branch is force-deleted (`git.delete_branch(&branch, true)`) and the state is cleared.

**Trigger**  
A finished run with a merged `feature/phase-25` and a finished state recording `.worktrees/phase-25`. Move (or rename) the worktree directory by hand, e.g. `mv .worktrees/phase-25 /elsewhere/phase-25`, leaving an untracked/uncommitted file in it. Run `devflow cleanup`.

`git worktree prune` removes the stale admin entry because the old recorded path is gone. `worktree::list` no longer contains the moved worktree, so the same-path/same-directory-name match at 2530 never sees it. `recorded.symlink_metadata()` is `NotFound`, so cleanup skips the on-disk keep branch. Branch `feature/phase-25` has zero commits outside the base, so it is deleted, and the run state is removed.

**Wrong result**  
The run's state and branch disappear while the moved worktree directory still exists with uncommitted work in it. This is a regression from before the early prune: previously the stale `prunable` entry was listed and matched by the recorded path, so cleanup kept the worktree/state (or named the unlock). The operator's exception only says “a detached worktree that was moved AND renamed by hand is not recognised”; a moved worktree that kept its name is not recognised here either, and the comment at 2527-2529 (“the worktree was moved … a listed worktree of the same directory name is taken for it too”) does not hold once the early prune removes the listing.

---

### 2. Same-directory-name fallback matches the primary checkout and can keep a finished run forever with a command that cannot work — should-fix

**File/lines**
- `crates/devflow-cli/src/commands.rs:2530-2552`:
  ```rust
  if let Some(wt) = worktrees.iter().find(|wt| {
      crate::run_ownership::same_path(recorded, &wt.path)
          || (recorded.file_name().is_some() && recorded.file_name() == wt.path.file_name())
  }) {
      ...
      return keep(format!(
          "the worktree it recorded is still there, at {path}, a path cleanup removes no \
           worktree from; remove it with `git worktree remove {path}`{detached}"
      ));
  }
  ```

**Trigger**  
A repository whose root basename happens to be `phase-NN`, e.g. `/home/user/src/phase-25`, with a finished run for phase 25 whose recorded worktree `.worktrees/phase-25` was removed by hand (or pruned). `worktree::list` always includes the primary checkout at `/home/user/src/phase-25`; both paths have `file_name() == "phase-25"`.

**Wrong result**  
`cleanup_finished_state` treats the primary checkout as the recorded worktree. It prints “remove it with `git worktree remove /home/user/src/phase-25`” and keeps the state and branch. `git worktree remove` refuses the main working tree, and every later `devflow cleanup` repeats the same keep line. The state is a finished-run state (`finished: true`); no cleanup verb removes it unless the operator edits the state or moves the project root. The line also names a worktree the run never recorded.

---

### 3. A locked worktree whose directory is gone does not name `git worktree unlock` on the incomplete-run or unrecorded-worktree paths, contradicting OPERATIONS.md and dead-ending at `discard` — should-fix

**Files/lines**
- `crates/devflow-cli/src/commands.rs:2252-2261`: incomplete runs return before `cleanup_worktree_holds` is called.
  ```rust
  if let workflow::Existing::Loaded(state) = existing
      && incomplete_run(state)
  {
      println!("keeping worktree {} for phase {phase}: {}", ... incomplete_run_keep(state));
      return CleanupOutcome::Kept;
  }
  ```
- `crates/devflow-cli/src/commands.rs:2398-2407`: the new unlock text exists only inside `cleanup_worktree_holds`, which is bypassed above.
- `crates/devflow-cli/src/run_ownership.rs:245-254`: `unrecorded_worktree_keep_line` names `devflow discard --phase N` or `git worktree remove <path>`, never `git worktree unlock`.
- `OPERATIONS.md` cleanup row (line 58): “git prunes no locked worktree, so one of those is kept, naming `git worktree unlock <path>`.”

**Trigger A**  
A stopped, unfinished run whose worktree is locked and whose directory was deleted: `git worktree lock .worktrees/phase-22 && rm -rf .worktrees/phase-22`, then `devflow cleanup`. `worktree::prune` skips the locked entry; the worktree pass reaches `cleanup_phase_worktree`, which returns at the incomplete-run branch. The printed keep line names `devflow resume` and `devflow discard`, not `git worktree unlock`. Following `devflow discard` hits `discard_worktree` (`commands.rs:3918-3925`), whose message says “If its directory is gone, run `git worktree prune`” — pruning cannot remove a locked worktree, so the advice is a dead end.

**Trigger B**  
No state names a locked worktree whose directory was deleted (or a worktree left by `gate abort` / `scripts/phase-worktree.sh`). Cleanup prints the unrecorded keep line naming `devflow discard` or `git worktree remove`; neither line names unlock.

**Wrong result**  
The documented guarantee (“naming `git worktree unlock <path>`”) is false for two reachable paths, and the suggested command/verb does not resolve the lock.

---

### 4. The new safety branches are not covered by tests: the on-disk-but-unlisted keep branch and the `show-ref` error branch can be removed without failing any test — minor

**Files/lines**
- `crates/devflow-cli/src/commands.rs:2554-2570`: the `recorded.symlink_metadata()` `Ok(_)` branch (“still on disk; remove that directory”).
- `crates/devflow-cli/src/commands.rs:2572-2577`: the `local_branch_exists` error branch.
- New tests: `crates/devflow-cli/tests/phase7_cli.rs:2075-2243`.

**Trigger / wrong result**  
In the new tests, every recorded worktree is either still listed by git (returns at 2530 before `symlink_metadata`), or its directory was deleted (hits `Err(NotFound)` at 2555). No test creates the case the branch exists for: a recorded directory still on disk while git no longer lists it. Deleting the whole `match recorded.symlink_metadata()` block (or the `Ok(_)` arm) leaves all new tests passing, even though cleanup would then delete the branch and state while the directory remains. Likewise, no test makes `git show-ref` fail; replacing `local_branch_exists` with `GitFlow::branch_exists` (the exact round-2 bug: errors read as “no branch”) leaves every test green. The `PartlyRemoved` branch at 2614-2618 is also untested; reverting it to `Unsettled` would not fail a test (both make cleanup exit non-zero).

---

### 5. `sign_off_review_lines` re-opens the gate file by a reconstructed path instead of using the file `list_open` read, and the kind it sees can belong to a different gate — minor

**Files/lines**
- `crates/devflow-cli/src/commands.rs:5456-5467`:
  ```rust
  let path = Gates::gate_path(project_root, gate.phase, gate.stage);
  let kind = std::fs::read_to_string(path)
      .ok()
      .and_then(|text| crate::pipeline_gate::parse_gate_file(&text))
      .and_then(|file| file.gate_kind);
  ```
- `crates/devflow-core/src/gates.rs:1716-1767`: `Gates::list_open` discovers files by directory scan and builds `OpenGate` from the JSON's `gate.phase`/`gate.stage` (and `gate_id`), not from the filename.

**Trigger**  
A gate file whose stored `phase`/`stage` does not match its filename (e.g. a copied/hand-placed `foo.json` containing phase 7/validate, or a stale file), or the gate being rewritten between `Gates::list_open` and `sign_off_review_lines` (e.g. reopened with a new `gate_kind`). `list_open` lists the gate from file contents; `sign_off_review_lines` reads `07-validate.json` instead. It can read a different/absent gate file, silently drop the live review lines, or attach the live review sentence to a gate whose displayed context belongs to another kind/gate. It also parses a gate file per open gate on every `status`, including non-sign-off gates, though a failed parse is silently ignored.

---

## Checked with no finding

- **`review_cover.rs` (C):** read the whole file and the three new tests. In a scratch repository, removing `--ignore-submodules=none` flips the ignored-submodule test from `Changed` to `Covered`; without `--no-literal-pathspecs`, `GIT_LITERAL_PATHSPECS=1` flips the pathspec test to `Covered`; without `--topo-order`, `rev-list` lists the reviewed ancestor dated 2030 before the reviewed branch commit dated 2020, so the date test fails. The shallow check is after the notes-ref lookup (so the no-ref clone still reads `NotUsed`) and before `notes list`; an error is returned before any note is interpreted. No wrong-answer path found.
- **Discard warning placement (D):** read `discard` (`commands.rs:2722-2789`), `record_run_discarded`, `remove_discarded*`, and `finished_discard_warning`. Every removal of a loaded finished run passes `record_run_discarded` then prints the warning; all refusals and the nothing-to-discard exit occur before both. A failed record permits neither warning nor removal. No path removes a finished run without the warning, and the warning is not printed for a refused/no-op discard.
- **Category A exit outcomes:** for the normal proven paths, `Kept` returns 0, `Unsettled`/`PartlyRemoved` count toward the non-zero exit, and `Untouched` is ignored; the `PartlyRemoved` summary handling at `commands.rs:2010-2042` is consistent.
- **`OPERATIONS.md` / `--help` support:** the `start` finished-run refusal and `cleanup` summary text match `refuse_an_existing_run` (`commands.rs:1705-1710`) and the help snapshot, except for the locked-worktree sentence already reported in finding 3.
