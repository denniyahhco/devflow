# Spike 002: hand DevFlow's git work to wsx

**Status:** PENDING, not run. This file is the feasibility analysis of 2026-12-29; the spike itself is the trial
described under "What the spike should prove".
**Asked by:** the operator, 2026-12-29, during the Phase 56 review rounds.
**Decision so far:** none. The operator asked for the analysis to be captured, and for the option of moving
DevFlow's built git handling into wsx to be explored instead of deleting it.

## Question

Phase 56 (`devflow init`, `doctor`, `start --base`, base currency) went through three external review rounds
(#658, #659, #661). Each round found about ten new problems, nearly all in three places: choosing the base branch,
keeping it current with origin, and the git commands DevFlow prints for the operator to run. wsx
(`~/Github/wsx`) already does these jobs for the workspace-branch model. How much of this should DevFlow hand over?

## Recommendation

Hand it over, as a DevFlow phase of its own, after wsx finishes its Phase 14 (release gate) and Phase 15 (cutover).
Do not fold it into Phase 56. Require wsx rather than keep DevFlow's own git path as a fallback: a fallback keeps
both sets of code and both sets of defects, and DevFlow has no outside users.

This matches a boundary the operator already set. wsx `.planning/PROJECT.md` (2026-10-19): "devflow drives wsx
through its JSON interface for repo operations instead of reimplementing them", and lists "`devflow start` →
`wsx new`, Ship → `wsx land`" as DevFlow's own roadmap.

## What overlaps

| DevFlow today | wsx | Fit |
|---|---|---|
| `start`: fetch the base, check currency, fork branch and worktree | `wsx sync`, `wsx new` | Good, except chaining |
| `cleanup`, `discard` | `wsx rm`, `wsx rm --force` | Good |
| `init`, `doctor`: base choice, repo health | `wsx init`, `wsx doctor`, `wsx check` | Partial |
| `scripts/cut-pr-branch.sh`, close-out scripts, divergence check | `wsx cut`, `wsx land`, `wsx check` | Good; already wsx Phase 15 |
| A run's commit accounting, review diff base | none | Stays in DevFlow |
| `devflow.toml`, `.devflow/` and GSD ignore rules | none | Stays in DevFlow |

## Evidence

- **Where the findings sit.** By a reading of the finding titles (an estimate, not a count), about two thirds of
  the three rounds concern base choice, base currency or printed git commands.
- **wsx already avoids several of the exact faults.** `wsx sync` fetches with `--no-tags --refmap=` (the fix
  Codex proposed for #661 item 2), reads a branch only as `refs/heads/<name>`, refuses a symbolic ref
  (`symbolic_ref`), never moves a checked-out integration branch, and merges by commit id under a lock.
- **wsx acts; DevFlow advises.** `wsx sync` performs the merge and refuses when it cannot verify the result.
  DevFlow prints a command for each state, and each printed command is a small program that reviewers can break
  in some repository state.
- **Size.** `git.rs`, `init.rs`, `setup.rs` and `preflight.rs` total about 13,100 lines with their in-file
  tests; Phase 56 added about 7,200 of them. How much the move would delete is not measured.
- **wsx maturity.** Rust rewrite, about 80,000 lines under `src/`, Phases 1 to 13 complete, versioned JSON and
  exit-code contract for every command. Version 0.0.0, not published.

## What the move does not fix

- **The complexity moves; it does not vanish.** wsx Phase 13 took six external review rounds, and one finding
  (RR-07) was the same merge-advice fault DevFlow had. The cost is paid once instead of twice.
- **wsx works only with the workspace-branch model.** `wsx new` forks from the workspace tip and from nothing
  else, and refuses a workspace that tracks no personal path. All of the operator's repositories use that model; a
  plain `develop`-only project would need `wsx init` first.
- **Chaining has no wsx equivalent.** `devflow start --base <branch>` forks from a named branch. Either wsx gains
  that, or chaining becomes "`wsx land` the first phase, then start the next".
- **Worktree paths differ.** wsx puts a worktree at `<worktreeDir>/<branch>` (`.worktrees/feature/phase-56`);
  DevFlow uses `.worktrees/phase-N`.
- **wsx needs Git 2.55 or newer.** This host has 2.56.1. The CI image was not checked.
- **No library crate.** DevFlow would call the `wsx` binary and read its JSON.

## Explore: move what DevFlow built into wsx instead of deleting it (operator, 2026-12-29)

Phase 56 paid for behaviour and tests that wsx may not have. Before any DevFlow code is deleted, compare each of
these with wsx and move what wsx lacks, as wsx scenarios or features. wsx's rule is "improve over prior art; never
inherit worse behaviour", and its oracle harness already takes DevFlow's scripts as a floor, so DevFlow's Rust
tests can serve the same way.

| DevFlow asset | Where | Question for wsx |
|---|---|---|
| The untracked-settings overwrite check (decision B): which merge, rebase, checkout or switch would replace an untracked file | `setup.rs` `settings_aside`, `place_to_join` | Does wsx protect ignored, untracked files in a worktree it merges into or switches? Generalise from `devflow.toml` to any ignored file |
| Checkouts that refuse to overwrite an ignored file (`--no-overwrite-ignore`, and its limit on diverged merges) | `devflow-core` `git.rs` | Same |
| Base currency states (behind, ahead, diverged, held by a worktree, holder gone) and their property test | `preflight.rs`, `setup.rs` `a_merge_is_named_exactly_when_the_base_is_behind` | Does `wsx sync` cover every state? Port the state table as scenarios |
| Symbolic tracking ref guard | `preflight.rs` `tracking_ref_kind` | wsx refuses symbolic refs; check the second-refspec case |
| Branch names git reads as something else (`@`, a tag of the same name, U+00A0) | `preflight.rs`, `bare_revision_scan.rs` | wsx has a revspec ban; port the cases as scenarios |
| "Is this path ignored under the base's rules" asked of git in a scratch repository, with a property test against git | `setup.rs`, `init.rs` `a_path_is_covered_exactly_when_git_would_ignore_it` | Useful to `wsx doctor`; fix the missing-directory fault first (#661 item 4) |
| The source scan that refuses a bare revision in a printed command | `tests/bare_revision_scan.rs` | Compare with wsx's clippy revspec ban |
| The reproduced cases of #658, #659 and #661 | the three `56-EXTERNAL-REVIEW*.md` files | Run each against wsx; every one wsx fails is a wsx scenario |
| `init`'s compare before it replaces a file edited during its commit | `init.rs` `replace_settings` | Does `wsx init --apply` have the same window? |

What stays DevFlow's and is not a candidate: `devflow.toml` handling, GSD planning-file checks, a run's commit
accounting, `wait --json`, gates.

## What the spike should prove

Given the DevFlow repository with wsx installed, when a throwaway phase is started, updated, finished and cleaned
up with `wsx sync`, `wsx new`, `wsx update`, `wsx land` and `wsx rm` in place of DevFlow's own git steps, then:

1. Every state `devflow start` must tell apart is in wsx's JSON (refusal kinds, outcomes, exit codes).
2. A DevFlow run works in a worktree at wsx's path and on a branch wsx made.
3. Chaining has an answer: a wsx change, or `land` then `new`.
4. Each reproduced case from #658, #659 and #661 is run against wsx and its result recorded.
5. The table above has a verdict per row: wsx has it, port it, or drop it.

## Open decisions for the operator

1. Require wsx, or keep DevFlow's git path as a fallback. Recommended: require.
2. Chaining: add a base to `wsx new`, or express it as `land` then `new`.
3. Whether #661, #656, #657 and #653 are fixed in DevFlow before the move, or left for the move to remove.
   Recommended: fix only the three loss cases of #661 if the move is more than a few weeks away.

## Not checked

- wsx was not run against the DevFlow repository.
- Whether wsx's JSON covers every state DevFlow needs.
- The Git version in DevFlow's CI image.
- wsx's own repository was not changed; nothing about this is recorded there yet.

## Sources

wsx: `README.md`, `docs/worktree.md`, `docs/sync.md`, `docs/init.md`, `docs/status.md`, `docs/exit-codes.md`,
`.planning/PROJECT.md`, `.planning/ROADMAP.md`, `.planning/STATE.md`, Phase 13 `13-EXTERNAL-REVIEW.md`, at
`b514dcf`. DevFlow: `feature/phase-56` at `26f5c44`; issues #658, #659, #661.
