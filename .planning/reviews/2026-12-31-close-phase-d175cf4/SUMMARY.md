# Review of the close-out script fix (#664, #666)

Reviewed: d175cf4 (round 1), then the uncommitted follow-up (rounds 2 and 3). Lens: challenge.
Lanes: codex (gpt-6.3-astra, medium) and Antigravity (gemini-4-neon-high, high). Both returned in all three rounds; none dropped.

## Fixed, each with a test that failed on the earlier version unless marked

- Last `only` line of the manifest without a newline leaked a workspace-only file onto the PR.
- A PR branch moved back on origin was accepted and pushed forward again (with and without a new commit).
- A killed run, or a fix amended after a failed push, left a PR branch the script refused.
- The PR branch was moved while checked out in another worktree.
- Failed git queries read as answers: unreachable origin, merge check. The staged-changes check and `push_workspace` had the same flaw; fixed, no test.
- `GIT_LITERAL_PATHSPECS` made the replay add nothing and pass.
- No test: atomic write of the `pr` record, exclusion rules read from the captured phase tip, push worktree left by a kill, compare-and-swap on the checked local tip.

The last edits (captured phase tip, worktree cleanup, one assertion) came after round 3 and were not reviewed again.

## Left open

- A path newly declared `only` after the PR was cut stays on the PR (codex, round 3).
- A run killed right after its push, followed by someone moving the branch back, looks like a failed push and is pushed again (both lanes).
- Another process moving the local PR branch while the script runs can get its commit pushed (both lanes).
- A phase merged into the workspace before the cut hides an unscoped skipped commit (stated in #664).
- A review note on a later fix is not carried to its replay; the script prints a reminder.
- Test gaps: replay onto a file that differs on develop, directory `only` entries, full run in the #664 test.
