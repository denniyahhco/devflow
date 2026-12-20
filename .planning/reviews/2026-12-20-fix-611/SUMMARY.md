# External review: fix/611-validate-artifacts-commit (#611, #605 item 1)

Lens: challenge. Lanes each round: Antigravity (gemini-4-neon-high), Codex (gpt-6.2-sol), pi (deepseek-flash).
No lane dropped in any round. Lane outputs were kept in the session scratchpad only; this file is the record.

| Round | Reviewed commit | Citations (agy / codex / pi) | Critical | Major | Outcome |
|---|---|---|---|---|---|
| 1 | 3d69eaf (whole diff) | 38 / 18 / 37 | 1 | 4 | fixed in ce28c3b |
| 2 | ce28c3b (delta) | 37 / 46 / 32 | 1 | 4 | fixed in 092b92e, one accepted |
| 3 | 092b92e (delta) | 31 / 16 / 37 | 0 | 3 | fixed in d3686a0 |
| 4 | d3686a0 (delta) | 6 / 3 / 6 | 0 | 2 (test strength) | not changed, listed below |

## Confirmed and fixed

Round 1
- An unmerged `AA` entry passed the per-column status check; GSD's commit could then conclude a merge and carry a
  staged `.planning/state.json` (Antigravity, Codex; Codex reproduced the two-parent commit).
- The commit ran on any agent PASS, whatever GSD reported (all three).
- GSD's status was read before the commit and not again (all three).
- The planning-root check the completion commit makes was skipped (pi).
- The unreadable-report test skipped its only negative assertion under root (all three).

Round 2 (defects in the round-1 fix)
- The second status read ran only when the commit landed, not when it was attempted (all three).
- The operation check missed a rebase stopped at `break`, `git am` and `merge --squash`, and matched a branch named
  `MERGE_HEAD` (all three; Codex and Antigravity reproduced).
- `core.quotePath=false` plus lossy decoding accepted a mangled non-UTF-8 path (all three). The override was removed.
- Two controls could pass with their safeguard removed (Codex, pi). Each now fails without it (checked by removing
  the `passed` predicate and the second read in turn).
- The `setfsuid` test guard was not Linux-gated (Codex, pi).

Round 3 (defects in the round-2 fix)
- Path quoting still followed the configured `core.quotePath` (all three). Now pinned to `true`.
- The marker paths were decoded lossily, so a non-UTF-8 git directory hid a marker (Codex, pi). Now read as bytes.
- The unreadable-report test skipped without asserting why (all three). Now asserts its premise as
  `agent_result` does.
- The event's `reason` lost its redaction (all three). Restored.

## Accepted, not changed

- A merge started by someone else in the milliseconds between the last marker read and GSD's commit is not excluded
  (Codex, round 2, reproduced by pausing inside the window). The tree and the markers are re-read immediately before
  the commit; closing the window fully needs GSD's commit to take a pathspec or DevFlow to commit with git itself.
- `read_tree` treats a staged GSD runtime file as clean. Pre-existing (0cbc6d1, #306); filed as #614.
- No test drives the installed GSD's commit with real hooks; the test stub commits with git.
- A non-ASCII artifact name is not committed and needs a hand commit (documented in OPERATIONS.md).

## Round 4, not changed (test strength only; no production defect reported)

- The unreadable-report refusal is asserted on `report_in_round`, its one caller being `parse_result`, and not through
  a whole round (Codex major, pi minor).
- The marker test names git's markers itself and checks one real stopped merge, but not a non-UTF-8 git directory or
  a signature-verifying merge config (Codex, pi).
- The Err-arm control matches substrings of the event; the quotePath pin and the reason redaction have no test that
  fails when reverted (Antigravity, pi).
- The skip-reason assertion is Linux-only (Antigravity, pi).
