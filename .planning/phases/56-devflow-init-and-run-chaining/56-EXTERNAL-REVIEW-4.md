---
phase: 56
reviewed_commit: b4cc3a7
reviewed_range: 70091c8..b4cc3a7 (first pass at 0aeb53b, second on the uncommitted rework, third at b4cc3a7)
lens: challenge
reviewers: [claude (claude-fable-5-2, medium), codex (gpt-6.3-astra, medium), agy (gemini-4-neon-high, high)]
date: 2026-12-29
round: 4
---

# Phase 56 code review: external, round 4 (WR-83 and WR-85 of #662)

The operator asked for both fixes in PR #665. Fable, Codex and Antigravity reviewed the first version, `0aeb53b`. Fable and
Codex then reviewed the rework twice. DeepSeek was skipped (peak hours). The findings were checked by reading the source; "ran"
marks what a reviewer ran.

## First pass: 0aeb53b

That version worked out which base the untracked `devflow.toml` named and put it into the move-aside advice.

1. **The advice could name the wrong base** (all three): it ignored `--base` and `DEVFLOW_BASE_BRANCH`, read the file of
   another worktree, and could name `main` or a flag-shaped value. Fixed by removal: the advice now only reminds of
   `base_branch`.
2. **`devflow init --base <base>`, which it named, is refused in that state** (Fable, Codex). Removed with 1.
3. **`start --base develop` was told to re-run without the base** (Codex, Antigravity). Fixed: the refusals always name it.
4. **The printed command left out `--phase` and `--mode`** (Fable, Codex). Fixed: the text says to re-run `devflow start`
   with `--base <base>`.
5. **A second fetch rule still wrote other refs** (Codex, ran; item 2 of #661). Fixed with `--refmap=`.
6. **The end-to-end test followed the steps with a dry run**, which skips the currency check (Fable, Codex). Fixed: it
   now does a real start.

The full suite on `0aeb53b` had one failure, the scan of base-name readers, over the helper that 1 removed.

## Second pass: the rework

Neither reviewer found a state where following `start`'s refusal forks from another base.

1. **The fetch that the refusal prints had neither new flag** (Codex, ran; Fable). Fixed after this pass.
2. **The "no refspec" test case had a refspec** (Codex). Fixed after this pass.
3. **A dry-run control claimed to show that no note is printed** (Fable, Codex). Claim and assertion removed after this pass.
4. **Git 2.48 to 2.49 may also create `origin/HEAD`** (Fable, from memory). Not checked.
5. **No test pins the `base_branch` reminder** (Fable). Left: it is fixed text.

## Third pass: b4cc3a7

Fable and Codex found nothing important in the final version. Left as they are:

1. The refs test skips every ref that starts with `refs/remotes/origin/develop`, and the test of the printed fetch would pass
   if that fetch went away altogether (Codex, read).
2. `OPERATIONS.md` says to run the command the refusal names, but not to add `--base` (Fable, read). Incomplete, not wrong.

## Left open

- `init` and `doctor` still name themselves without the base after the move-aside advice, so a plain `init` can then take
  another base. `init` prints the base it ends on.
- `discard` names itself after the same advice. Without a run state that records a base it can then compare with `develop`; it
  prints the base it used (Antigravity, Fable; read).
- The fetch can still move remote-tracking refs inside submodules (Antigravity, ran).
