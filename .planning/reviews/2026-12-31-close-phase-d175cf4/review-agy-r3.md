No blocking defects (`[CRITICAL]` or `[MAJOR]`) remain in this follow-up.

### Earlier Review Findings Disposition

#### `.review/earlier-codex.md` (Round 2)
1. **Unchanged source bypasses remote ownership check (`scripts/close-phase.sh:479-483,586-596`):** **FIXED** at [scripts/close-phase.sh:592-600] (`push_pr_branch` refuses any non-empty remote tip other than `cut.ok` unless `cut.pushed` names it); tested at [close_phase_script.rs:1286-1299].
2. **Two interrupted runs lose the only record of the published head (`scripts/close-phase.sh:372-380,453,596`):** **FIXED** at [scripts/close-phase.sh:454-458] (`replay_fixes` persists `cut.pushed` before touching `PR_BRANCH`, `cut.made`, or `cut.ok`); tested at [close_phase_script.rs:1301-1319].
3. **Rollback step can discard a concurrent local commit (`scripts/close-phase.sh:376-379,449-450`):** **FIXED** at [scripts/close-phase.sh:379-382] and [scripts/close-phase.sh:455-457] (`pr_branch_takes_fixes` records `LOCAL_TIP`, and `git update-ref` compares against `"$LOCAL_TIP"` then `"$PUSHED_TIP"`).
4. **Literal pathspec mode silently approves an empty replay (`scripts/close-phase.sh:403,433-435,453`):** **FIXED** at [scripts/close-phase.sh:35] (`unset GIT_LITERAL_PATHSPECS`); tested at [close_phase_script.rs:1340-1356]. *(Sibling env vars `GIT_ICASE_PATHSPECS=1` and `GIT_GLOB_PATHSPECS=1` fail loudly with exit 128 in `git ls-tree` at [scripts/close-phase.sh:396] rather than silently dropping files; `GIT_NOGLOB_PATHSPECS=1` preserves explicit `literal` magic.)*
5. **Failing remote query inside `if` permits a push despite `set -e` (`scripts/close-phase.sh:586`):** **FIXED** at [scripts/close-phase.sh:592-593] and [scripts/close-phase.sh:803-804] (`remote="$(remote_tip ...)"` on standalone lines); tested for `push_pr_branch` at [close_phase_script.rs:1321-1338].
6. **Non-atomic write of `$STATE_DIR/pr` (`scripts/close-phase.sh:731`):** **FIXED** at [scripts/close-phase.sh:741-742] (writes `pr.tmp` then `mv -f`).
- *(Round 1 items carried in table: Codex 6 / early workspace merge at [scripts/close-phase.sh:349] and Agy 6 / later review note at [scripts/close-phase.sh:552-558] remain intentionally left; Agy 7 test gaps are **NOT FIXED** — see `[MINOR]` below.)*

#### `.review/earlier-agy.md` (Round 2)
1. **`replay_fixes` overwrites `cut.ok` without first writing `cut.pushed`:** **FIXED** at [scripts/close-phase.sh:454-458] and [close_phase_script.rs:1301-1319].
2. **`cut_approved` + `push_pr_branch` bypasses remote rollback check on unchanged source:** **FIXED** at [scripts/close-phase.sh:592-600] and [close_phase_script.rs:1286-1299].
3. **`remote_tip` inside `if` in `push_pr_branch` and `push_workspace` disables `set -e`:** **FIXED** at [scripts/close-phase.sh:592-593], [scripts/close-phase.sh:803-804], and [close_phase_script.rs:1321-1338].
4. **Non-atomic overwrite of `$STATE_DIR/pr`:** **FIXED** at [scripts/close-phase.sh:741-742].
5. **Test gaps:** **NOT FIXED** in full — items 1–2 are **FIXED** at [close_phase_script.rs:1286-1319], while items 3–4 remain open (see `[MINOR]` below).

---

### Remaining Non-Blocking Findings

[MINOR] [close_phase_script.rs:916-929], [close_phase_script.rs:1147-1184] — Remaining test-coverage gaps from earlier reviews are still open.
- `pr_ignores_old_workspace_commits_after_develop_was_merged_into_both_branches` ([close_phase_script.rs:923-928]) still asserts only `cut.ok.exists()` instead of `assert_succeeded(&out)`, so a failure after `cut_step` would still pass the test.
- `pr_keeps_declared_workspace_paths_off_a_replayed_fix` ([close_phase_script.rs:1168-1176]) tests only file-level `only` entries and a brand-new `code.txt`; directory `only` prefixes (the main form in [.workspace-divergence]), `--3way` replay onto a base-diverged file (e.g. `modified .gitignore`), and a failing `git ls-tree`/`git show` in `read_never_upstream` remain untested.

[INFO] [scripts/close-phase.sh:590-605] — `push_pr_branch` checks out and pushes `$PR_BRANCH` by branch name rather than the verified `$tip` from `cut.ok`.
- Requires fault injection / concurrent local ref mutation between `cut_step` and `push_pr_branch` (during `require_review_note`): if another process updates `refs/heads/$PR_BRANCH` to `$foreign` in that window, `git worktree add "$path" "$PR_BRANCH"` and `push_branch` push `$foreign`, while line 605 records `cut.pushed` as `$tip` from `cut.ok`.

---

**Verification scope:** Verified the round 2 fixes (unchanged rerun on rolled-back origin, missing `cut.pushed` + failed push + amend recovery, `GIT_LITERAL_PATHSPECS=1`), `GIT_{ICASE,GLOB,NOGLOB}_PATHSPECS=1`, `diff.noprefix`/`diff.mnemonicPrefix`/`core.fileMode=false`/`apply.whitespace=error`, symlinks, file-to-dir replacement, non-ASCII/glob manifest entries, and `--3way` diverged `.gitignore` application in disposable scratch repos under this directory (removed afterward; no reviewed files modified, no remote contacted, Rust test suite not built/run).
