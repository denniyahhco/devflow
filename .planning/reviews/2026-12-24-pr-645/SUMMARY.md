# External review of PR #645 (fix/643-close-out-review-signals)

Lanes: Antigravity (`gemini-4-carbon-medium`) and DeepSeek (`deepseek-flash` through pi), challenge lens, on `git archive` snapshots. Both lanes returned a review in both rounds; neither changed a snapshot file. The Claude and Codex lanes were not run (operator named these two).

No review note is recorded yet: round 2 found defects in the reviewed commit.

## Round 1 — `origin/develop..8031179` (2026-12-24)

Confirmed against source, the event log or a scratch repository:

- The #644 sentence starts at character 464 or 480 of the gate context in this project's last 8 sign-off gates; `status`, `gate list` and the notify hook keep 411. Both lanes. **Open: operator decision on where to show it.**
- `cleanup` sent a finished run to `discard` (no worktree; unmerged; dirty). Both lanes. Fixed in `7f17809` under the operator's rule of 2026-12-24.
- `start`/`resume` under a finished run's live runner named `discard`; `OPERATIONS.md` lines 40 and 41 stale. Fixed in `7f17809`.
- Cover read: `GIT_LITERAL_PATHSPECS=1` and a submodule with `ignore = all` gave a false "covered" (reproduced); a ref under the notes ref counted as the ref (reproduced); shallow clone read "no review" (reproduced); "the current code" while comparing commits only (reproduced). Addressed in `7f17809`.

Rejected:

- Antigravity, textconv hides a change: not with `--no-ext-diff`, which the code passes (reproduced both ways; an earlier test of mine without that flag misled me).
- Antigravity, a note on a develop commit is "not on the branch": the behaviour is the intended one; only the wording "on the branch" was loose.

Not addressed: the git reads have no timeout; `validate_gate_context` passes `state.project_root`.

## Round 2 — `8031179..7f17809` (2026-12-24)

Confirmed:

- **Regression, reproduced (`round2-repro.sh`, case A1).** With `.worktrees` a symlink, a finished run's recorded worktree is not matched by the worktree loop, the phase reaches the new no-worktree path, and `cleanup` deletes the branch and the run state while the worktree, detached and holding an untracked file, is still on disk. Control with a real `.worktrees` directory keeps everything. Antigravity.
- A worktree directory removed with `rm -rf` takes two `cleanup` runs, and the first prints a keep line whose condition is already met (reproduced, case D1). Both lanes.
- `GitFlow::branch_exists` returns false when git cannot be run, so the no-worktree path would remove the state of a run whose branch it could not read (source read, `git.rs:276`). DeepSeek.
- Branch deleted and state removal failed returns `Unsettled`, so the summary says "removed nothing" under "deleted merged branch" (source read). Antigravity.
- The no-worktree path uses the worktree list read before the phase holder was taken (source read). Antigravity.
- A finished run's keep line promises removal "once its branch is merged" when the hold is a detached HEAD (seen in the A1 control output). DeepSeek.
- Stale text: `cleanup --help` and its snapshot, `OPERATIONS.md` lines 58 (the #552 clause), 543-546 and 1281-1288 (source read). Both lanes.
- The discard warning prints before `run_discarded` is written, so a discard refused at that write still warns (source read). Both lanes.
- No test for: the checked-out-branch keep, the warning's place, `--no-literal-pathspecs`, `--ignore-submodules=none`, `--topo-order`. Both lanes.
- The shallow check runs only when no reviewed commit is found, so it can be skipped or can fire when the answer is known. Both lanes. Simplest sound rule: any shallow repository reads as unknown.

Rejected:

- Antigravity, the textconv test passes without `--no-ext-diff`: the mutation was run and the test failed (`Covered` where `Changed` was expected).
- Antigravity, a corrupt notes ref reads as "not used": true, and no git probe tells a corrupt ref from an absent one (`for-each-ref`, `rev-parse --verify` and `show-ref --verify` all answer as for absent; reproduced). Same before `7f17809`.
- Antigravity, the timed-out-launch message names `discard` for a finished run: needs a run to pass Validate inside the launch timeout; the message is for a state start could not confirm.

## State

`7f17809` is local only (its push was interrupted during the pre-push run). Fixes for round 2, then a round on that delta, then the note on the last reviewed commit.
