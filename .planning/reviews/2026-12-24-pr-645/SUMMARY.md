# External review of PR #645 (fix/643-close-out-review-signals)

Lanes: Antigravity (`gemini-4-carbon-medium`) and DeepSeek (`deepseek-flash` through pi), challenge lens, on `git archive` snapshots. Both lanes returned a review in rounds 1 and 2 (round 3 is DeepSeek only, see below); neither changed a snapshot file. The Claude and Codex lanes were not run (operator named these two).

The note is recorded on the last reviewed commit: see State.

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

The confirmed round-2 findings are fixed in `c142b64`, with `devflow status` printing the review line on its own (operator, 2026-12-24). The round-2 reproduction, rerun on `c142b64`, keeps everything in case A1 and closes case D1 out in one pass.

## Round 3 — `7f17809..ec6431e` (2026-12-24)

DeepSeek only. Antigravity was started twice and dropped both times on its account quota (0 bytes of review); at 23:20Z it said the quota resets in 54 h. A dropped lane is no agreement.

| Pass | Reviewed | Fixed as a result |
|---|---|---|
| 3a | `7f17809..c142b64` | `e9b4f5e`: detached-HEAD advice says to keep its commits first; a locked worktree whose directory is gone names `git worktree unlock`; no review line in `status` without a run state |
| 3b | `7f17809..e9b4f5e` | `078a9f8`: a recorded path that no longer resolves read as a removed worktree, so branch and state went (regression of the same kind as round 2's) |
| 3c | `7f17809..078a9f8` | `654d6d9`: the directory-name match of `078a9f8` also matched the project's own checkout |
| 3d | `7f17809..654d6d9` | `ec6431e`: a finished `--no-worktree` run beside a hand-made worktree was still sent to `discard` |
| 3e | `654d6d9..ec6431e` | nothing: three minor findings |

Left as they are:

- A worktree directory moved with plain `mv` out of `.worktrees/` is pruned and reads as deleted; git cannot tell the two apart, and no file is lost.
- An unrecorded worktree directory whose `.git` pointer is gone is pruned without a line naming it.
- An unrelated worktree with the same directory name as a finished run's removed one keeps that run.
- A locked worktree still on disk fails to be removed with git's own "unlock first" message, not a keep line.
- `status` re-reads the gate file by its derived path.
- Tests: the read-error branches; a shallow clone without the notes ref; the stopped-run control of the last test reads the whole output, not the worktree's line.
- The `cleanup` doc comment (`commands.rs`, near line 1910) does not mention the finished-run exception of `ec6431e`.
- A run that finishes between cleanup's state scan and its worktree line can still be named `discard`.

Rejected: naming `--force` for a dirty worktree outside `.worktrees/` (git's refusal is the wanted answer); a shallow clone without the notes ref reading as unknown (a repository that uses no notes would get a line at every gate).

Antigravity reviewed the same range at `ec6431e` later (pass 3f, 2026-12-25, after two more quota drops). Confirmed and fixed in `41673a7`:

- **Regression, reproduced (`round3f-repro.sh`).** A project directory moved after the run finished: `cleanup` deleted the branch and state with the worktree still on disk. The installed `5a9b5f2` keeps both.
- An unreadable listed worktree exited 0; the detached-commit advice was missing for a locked worktree whose directory is gone; `status` printed a read error for a run whose worktree is gone; tests for the detached lines.

Left: the review line under a gate nothing waits on; two keep lines for a worktree moved below `.worktrees/`.

## Round 4 — `ec6431e..41673a7` (2026-12-25)

Both lanes. Confirmed and fixed in `cd6b854`:

- **Regression, reproduced (`round4-repro.sh`, 3.1), Antigravity.** A worktree renamed with `git worktree move` and detached was not matched by directory name, so branch and state went. Fixed by reading git's own entry for the worktree in place of the name match. This also closes 3.2, a main checkout named like the phase that kept a run for ever.
- `status` read the main checkout's HEAD for a worktree without its `.git` file. Both lanes. First judged not worth fixing on DeepSeek's report; that was wrong.

Not this PR: an unreadable worktree on the ordinary path exits 0, the same on `develop` (#649). Both lanes.

Rejected: DeepSeek, a directory that exists and cannot be opened should be a failed read: it is there, so the keep is right.

## Round 5 — `41673a7..2c31810` (2026-12-25)

- 5a, Antigravity (`gemini-4-neon-high`, the operator's default from this date) on `41673a7..cd6b854`: no wrong deletion. A project that is itself a worktree named like the phase was named for removal; fixed in `2c31810`. Left: relative `gitdir` paths with a moved, locked, deleted worktree; a dangling or non-git `.git`.
- 5b, Antigravity on `cd6b854..2c31810`: no findings.
- 5b, DeepSeek on `41673a7..2c31810`: one should-fix, a worktree git filed under a suffixed name, whose recorded path also stopped resolving. Traced, not reproduced; loses a merged branch's name and the run state, no work. Filed as #650, with its minor test finding.

## State

`2c31810` is the last reviewed commit. Both lanes completed; the note on it names both.
