### Earlier Review Findings Status

#### `.review/earlier-codex.md`
1. **Replay leaks workspace-only files without trailing newline / `git show || true` (`scripts/close-phase.sh:379`):** **FIXED** at [scripts/close-phase.sh:394-400] (`git ls-tree` + `git show` on standalone lines, read via `<<<"$manifest"` here-string; tested at [close_phase_script.rs:1147-1184]).
2. **Rolled-back remote branch passes ownership check (`scripts/close-phase.sh:366`):** **NOT FIXED** on the `cut_approved` path. Fixed inside `pr_branch_takes_fixes` at [scripts/close-phase.sh:372-380], but bypassed whenever `PHASE_BRANCH` matches `cut.ok` ([scripts/close-phase.sh:479-482], [scripts/close-phase.sh:586-596]) — see Finding 2 below.
3. **Interruption strands a successful replay / `tee` truncation (`scripts/close-phase.sh:417-418`):** **NOT FIXED** for the push-to-`cut.pushed` kill window. Fixed for kills between `update-ref` and `cut.ok` when `cut.pushed` already exists ([scripts/close-phase.sh:359-362], [scripts/close-phase.sh:449-453]), but still strands the PR when killed between [scripts/close-phase.sh:595] and [scripts/close-phase.sh:596] (or on pre-existing open PRs lacking `cut.pushed`) — see Finding 1 below.
4. **Failed `git rev-list --merges` / `git diff --cached --quiet` swallowed (`scripts/close-phase.sh:396`, `410`):** **FIXED** at [scripts/close-phase.sh:417-419] and [scripts/close-phase.sh:438-440] (merge-check fault tested at [close_phase_script.rs:1271-1287]).
5. **Replay moves a branch checked out in another worktree (`scripts/close-phase.sh:417`):** **FIXED** at [scripts/close-phase.sh:424-429] (tested at [close_phase_script.rs:1244-1251]).
6. **Early workspace merge hides skipped phase work (`scripts/close-phase.sh:350`):** **NOT FIXED** (left on purpose per prompt; [scripts/close-phase.sh:350] unchanged).

#### `.review/earlier-agy.md`
1. **`read_never_upstream` drops final `only` line without trailing newline / `git show || true`:** **FIXED** at [scripts/close-phase.sh:394-400].
2. **`set -e` disabled in `pr_branch_takes_fixes`, `rev-list --merges`, `diff --cached --quiet`:** **FIXED** for those three sites at [scripts/close-phase.sh:483], [scripts/close-phase.sh:417-418], and [scripts/close-phase.sh:438-440]. *(The same `remote_tip`-inside-`if` defect still exists in `push_pr_branch` at [scripts/close-phase.sh:586] — see Finding 3.)*
3. **`pr_branch_takes_fixes` accepts any ancestor of `cut.ok` on remote:** **NOT FIXED** completely — fixed in `pr_branch_takes_fixes` ([scripts/close-phase.sh:372-380]), bypassed by `cut_approved` + `push_pr_branch` ([scripts/close-phase.sh:479-482], [scripts/close-phase.sh:586-596]) — see Finding 2.
4. **`replay_fixes` mutates `PR_BRANCH`/`cut.made`/`cut.ok` before push, wedging amend/reset and non-atomic `cut.ok`:** **NOT FIXED** completely — fixed when `cut.pushed` already exists ([scripts/close-phase.sh:359-362], [scripts/close-phase.sh:449-453]), still wedges when `cut.pushed` is absent or stale — see Finding 1.
5. **`replay_fixes` moves `$PR_BRANCH` checked out in another worktree:** **FIXED** at [scripts/close-phase.sh:424-429].
6. **`require_review_note` never carries review note from post-cut fix commit:** **NOT FIXED** (left on purpose per prompt; [scripts/close-phase.sh:549-555] unchanged).
7. **Test gaps (`.workspace-divergence`, base-diverged 3-way replay, full-run success for #664):** **NOT FIXED** completely — `.workspace-divergence` without trailing newline and a clean PR tree are now tested ([close_phase_script.rs:1147-1184]), while base-diverged `--3way` replay and full-run success in [close_phase_script.rs:916-929] remain absent.

---

### New and Remaining Findings

[MAJOR] `replay_fixes` overwrites `cut.ok` without first writing `cut.pushed`, so the `cut.ok` crash-recovery fallback self-destructs and permanently strands the PR if the next push fails ([scripts/close-phase.sh:365-375], [scripts/close-phase.sh:453], [scripts/close-phase.sh:595-596])
- **Why it breaks:** `pr_branch_takes_fixes` explicitly falls back to `cut.ok` *"when a run was killed between its push and that record"* (line 366) — which is also the exact state of any open PR created before this change introduced `cut.pushed`, or after any kill between `push_branch` (line 595) and `write_state cut.pushed` (line 596). On the next fix run, `pr_branch_takes_fixes` matches `cut.ok` (`P1`), sets `PUSHED_SOURCE`/`PUSHED_TIP`, and calls `replay_fixes`. Line 453 then immediately overwrites `cut.ok` with `(S2, P2)` **without** persisting `write_state cut.pushed "$PUSHED_SOURCE" "$PUSHED_TIP"` first. If `require_review_note` fails, `pre-push` fails, or the run is killed before line 596, `origin` is still at `P1`, `cut.ok` now names `P2`, and `cut.pushed` is still absent (or stale at an earlier `P0`). When the operator amends `S2` or commits another fix and re-runs `pr`, `cut_approved` returns 1, `pr_branch_takes_fixes` matches neither `cut.pushed` nor `cut.ok`, and `reject_unapproved_pr_branch` permanently refuses the script's own PR branch.
- **State & trigger (reproduced against `scripts/close-phase.sh`):**
  1. Run `scripts/close-phase.sh pr 7.1` to open a PR at `P1` from `S1`.
  2. Delete `$STATE_DIR/cut.pushed` (simulating a kill between lines 595 and 596, or a PR opened before this change).
  3. Commit fix `S2` on `feature/phase-7.1`, force `pre-push` to exit 1, and run `scripts/close-phase.sh pr 7.1` (exits 1 after `replay_fixes` overwrites `cut.ok` with `P2`).
  4. Clear the `pre-push` failure, amend `S2` (`git commit -a --amend --no-edit`), and run `scripts/close-phase.sh pr 7.1`.
  5. **Observed:** exits 1 with `close-phase: error: a PR branch feature/phase-7.1-pr exists that this script did not approve; inspect it, delete it yourself, and re-run`.
- *(Secondary consequence of the same lag: if Run 2 was killed between lines 595 and 596 after pushing `P2` while `cut.pushed` still holds `P1`, and someone then rolls `origin` back to `P1`, `pr_branch_takes_fixes` checks `cut.pushed` first, matches `P1`, and overwrites the rollback.)*

[MAJOR] `cut_approved` skips `pr_branch_takes_fixes` and `push_pr_branch` does not verify the remote tip against `cut.pushed`, so a re-run without a new phase commit silently fast-forwards over a rolled-back remote PR branch ([scripts/close-phase.sh:479-482], [scripts/close-phase.sh:582-596], [.review/issues.md:64])
- **Why it breaks:** The rollback refusal in `pr_branch_takes_fixes` (lines 372-380) only executes when `cut_approved "$source"` returns 1. When `PHASE_BRANCH` has not moved since `cut.ok` — e.g. re-running `pr` after a CI timeout, re-running after a `pre-push` failure without amending the commit, or re-running after adding a missing review note before the first push — `cut_step` returns early at line 481. `push_pr_branch` (line 586) then only tests whether local `PR_BRANCH` equals `remote_tip`; when `origin` was rolled back to an ancestor (`P1^`, `develop`, etc.), they differ and `push_branch` fast-forwards `origin` straight back to `P1` (or `P2`) and records `cut.pushed`.
- **State & trigger (reproduced against `scripts/close-phase.sh`):**
  1. Run `scripts/close-phase.sh pr 7.1` to open a PR at `P1` from `S1`.
  2. Roll `origin` back to `P1^` (`git -C origin.git update-ref refs/heads/feature/phase-7.1-pr "$(git rev-parse feature/phase-7.1-pr^)"`).
  3. Re-run `scripts/close-phase.sh pr 7.1` without adding a new commit on `feature/phase-7.1`.
  4. **Observed:** exits 0, skips `pr_branch_takes_fixes`, fast-forwards `origin/feature/phase-7.1-pr` from `P1^` back to `P1`, and overwrites `cut.pushed`.

[MAJOR] `remote_tip` inside `if [ ... ]` in `push_pr_branch` (and `push_workspace`) disables `set -e`, so an unreachable `origin` logs an error and still runs the `pre-push` hook ([scripts/close-phase.sh:586], [scripts/close-phase.sh:791])
- **Why it breaks:** The script's own invariants at [scripts/close-phase.sh:325-327] and [scripts/close-phase.sh:410-411] state that `remote_tip` and every git query must be read on its own line so a failure stops execution instead of reading as empty. `push_pr_branch` (edited in this diff at lines 581-598) still calls `if [ "$(branch_tip "$PR_BRANCH")" = "$(remote_tip "$PR_BRANCH")" ]; then` on line 586. Because `if` disables `errexit`, a failing `git ls-remote` inside `remote_tip` exits only the command-substitution subshell after printing `cannot reach origin`, evaluates to `""`, fails the `[ ... = "" ]` test, and falls through into `git worktree add` + `push_branch` — executing the full `pre-push` hook (`scripts/check-in-container.sh all`, 2–9 min) before `git push` fails (or succeeding with exit 0 if the outage was transient, leaving a bogus `close-phase: error:` in the output). `push_workspace` has the identical defect at line 791.
- **State & trigger (reproduced against `scripts/close-phase.sh`):**
  1. Inject a `git` shim that exits 128 on the 4th `git ls-remote` call (the one at line 586 after `cut_step`, `reject_unapproved_pr_branch`, and `require_review_note` succeed) and run `scripts/close-phase.sh pr 7.1`.
  2. **Observed:** prints `close-phase: error: cannot reach origin to read refs/heads/feature/phase-7.1-pr`, does **not** abort, runs `==> Push: feature/phase-7.1-pr ... (pre-push hook runs here)`, increments `pre-push.log` to 1, and exits 0.

[MINOR] `$STATE_DIR/pr` is still overwritten non-atomically (`>"$STATE_DIR/pr"`), contradicting the atomic state-write rule adopted for `cut.*` ([scripts/close-phase.sh:357-362], [scripts/close-phase.sh:731])
- **Why it breaks:** `write_state` replaces `cut.made`, `cut.ok`, and `cut.pushed` via `.tmp` + `mv -f` so an interrupted run never leaves a truncated state file, but `run_pr` line 731 still redirects directly to `>"$STATE_DIR/pr"`. A kill or write failure during line 731 leaves `$STATE_DIR/pr` truncated/partial (unlike the old or new record), causing `finish` ([scripts/close-phase.sh:743-748]) to invoke `gh pr view ""` on an empty PR number.
- **Trigger (direct shell mechanics, not fault-injected):** Kill or trigger `ENOSPC` between shell truncation (`>"$STATE_DIR/pr"`) and `printf` flush at line 731 on a replay run, then run `scripts/close-phase.sh finish <N>`.

[MINOR] New tests leave the two surviving recovery/rollback holes and `read_never_upstream` directory/error paths uncovered ([close_phase_script.rs:1147-1287], [close_phase_script.rs:916-929])
- **Gaps:**
  1. `pr_recovers_from_a_replay_interrupted_before_it_was_recorded` ([close_phase_script.rs:1227-1241]) only simulates a kill between lines 452 and 453 while `cut.pushed` already exists; it never tests a kill between lines 595 and 596 (deleting `cut.pushed`), which triggers Finding 1.
  2. `pr_refuses_a_fix_when_the_pr_branch_was_moved_back_on_origin` ([close_phase_script.rs:1189-1202]) commits `one.txt` before re-running, so it never tests a re-run with unchanged `PHASE_BRANCH`, which triggers Finding 2.
  3. `pr_keeps_declared_workspace_paths_off_a_replayed_fix` ([close_phase_script.rs:1147-1184]) tests only single-file `only` entries and a brand-new `code.txt`, leaving directory `only` prefixes (the majority of `.workspace-divergence`), base-diverged `--3way` replay (`modified .gitignore`), and `git ls-tree`/`git show` failure inside `read_never_upstream` untested.
  4. `pr_ignores_old_workspace_commits_after_develop_was_merged_into_both_branches` ([close_phase_script.rs:916-929]) still checks only `cut.ok.exists()` without asserting `out.status.success()`.

---

**Verification scope:** Findings 1–3, `:(top,exclude,literal)` directory/glob/prefix matching vs `cut-pr-branch.sh`, `core.fileMode=false` mode-only replay, and `--3way` diverged-file application were exercised directly in disposable scratch repositories under this directory using the reviewed `scripts/close-phase.sh` (scratch directories removed; no remote contacted; Rust test suite not built or run). Finding 4 is from direct shell inspection and was not fault-injected with `ENOSPC`.
