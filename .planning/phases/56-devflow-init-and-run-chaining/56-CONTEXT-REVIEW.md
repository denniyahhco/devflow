# Phase 56 — CONTEXT review (challenge lens)

**Date:** 2026-12-27
**Target:** `56-CONTEXT.md` at `3d983d5` (git archive snapshot), with the six issues, ROADMAP § 56 and § 57, AGENTS.md and
the code the decisions rest on.
**Lanes:** codex `gpt-6.3-astra` medium — returned (10 findings, file:line cited). claude `claude-fable-5-2` medium —
returned (10 findings, file:line cited; same family as the driving agent, so not independent). agy
`gemini-4-neon-high` high — returned (8 findings, file:line cited). All read only.
**Verification:** Claude checked the claims below against the source, and the git claims in a throwaway repository
(git 2.56.1), before this summary. ✓ marks what was checked.

## Confirmed — fixed in CONTEXT
1. **Gate kind does not decide the approve route** (all three) ✓ `pipeline_outcomes.rs:961-964` "never from a gate's
   kind"; a `clean_pass` gate can route to Validate again or a review round (`:1040-1057`, `:2296`, `:2361`);
   `failure_cap` and `ambiguous_verdict` can sit over `gaps_found` (`:840-866`). D-20 now writes the clause from the
   opening evidence; D-24's test uses hand-written expectations; D-25's "finite kind-to-route set" is dropped.
2. **D-14 did not close #207** (all three) ✓ probed: with a tag of the same name, `git merge-base <name> HEAD` silently
   uses the tag, `rev-parse --symbolic-full-name` exits 0 with empty output, and `worktree add ... refs/heads/<name>`
   forks from the branch. D-14 now qualifies the ref at every consumer, as the issue asks.
3. **D-10 named the wrong place** (claude, agy, codex) ✓ `unattended_config_condition` runs in the runner preflight
   after the fork and blocks only in auto mode (`preflight.rs:1264-1304`); the dry run "reads no base tree"
   (`commands.rs:952`). So the old D-24 init proof passed with or without `.planning/config.json`. D-10 adds a check
   before the fork; D-24 adds the failing control.
4. **A stacked run breaks in several places** (all three) ✓ probed: `git checkout <base>` fails when a worktree holds
   the branch, which is what `feature_start` does (`git.rs:181`). ✓ `review_base_for` uses the raw name
   (`review.rs:835-839`). D-13 now records the fork commit and fixes the `--no-worktree` fork. Not checked line by
   line: the four deleted-base sites agy lists (orphan check, Validate failure count, two cleanup paths).
5. **`resolve_start_base` is not the only resolution** (codex, agy) ✓ `commands.rs:1641-1645`. D-12 threads one value.
6. **`init` could succeed and leave a failing `doctor`, or wedge after a failed commit** (all three). Logic of the old
   D-04, D-05, D-07, D-08 taken together. D-04, D-05, D-07 and D-08 now refuse what `init` cannot fix, order the
   changes, and let a plain rerun finish.
7. **D-02 preferred the checked-out branch** (claude, agy), so `init` on a topic branch would have set that branch as
   the base. New order in D-02.
8. **`--create-base` could branch from a commit without `.planning/`** (codex, agy). D-03 now requires `main` checked
   out; D-07 refuses a detached or unborn HEAD.
9. **D-11's account of today's behaviour** (claude) ✓ `preflight.rs:477-499`: with `origin/develop` present and no local
   `develop`, both ancestry checks fail and the start reports "diverged" before git is asked to fork. Read, not run.
   `config.rs:113-115` carries the same "fall-open" comment.
10. **D-15 against D-22** (codex, claude): "the plain line does not change" and "the wait line carries a short form".
    #541 asks for the wait line, so D-15 now says "changes only as D-22 says".
11. **wait schema left open** (agy, claude) ✓ `StopKind::ALL` is `[StopKind; 13]` (`wait.rs:83`); `superseded` is
    unreachable from `WaitFrom::Now` (`main.rs:981`); a stop can be reported while the runner still exits
    (`wait.rs:326-331`). D-16 and D-17 now fix the kind values and keys.
12. **`status` prints `gate: pending` only under `--verbose`** (agy) ✓ `commands.rs:4811-4829`. D-22 covers both places.
13. **Proofs that could not fail** (all three): "never reported as merged" with no merge field; byte preservation
    alone; the base-name property restating its own check. D-24 and D-25 rewritten.
14. **TOML insert** (agy) ✓ the workspace has `toml`, not `toml_edit`; prepending at byte 0 needs no scanner. D-04.

## Needs the operator
A. **`--create-base`: keep (tightened) or drop.** The claude lane proposes dropping it and printing
   `git switch -c develop`. Kept in CONTEXT because the roadmap goal says "one command".
B. **How far stacking goes in this phase.** CONTEXT takes: start and measure correctly; close-out of a stacked phase and
   cleanup protection go to Phase 57. `scripts/close-phase.sh:31` fixes the PR base to `develop` ✓.
C. **D-06 against `config.rs`'s comments** that a tracked `devflow.toml` is the standing source for fallback agents
   (claude). Not checked beyond the comment's presence.
D. **Scope additions** from the backlog check: #479, and #478 with #556.

## Not taken
- Launch id in the wait JSON (codex): left to Phase 57, which owns launch-bound chaining. D-17 states the object
  describes the current run.
- Serialising two concurrent `init` runs (codex): D-07 refuses while a run is live; two operators running `init` at once
  in one checkout is not covered.
- Shallow clones and a stale cached remote ref (codex): existing `start` behaviour, unchanged by this phase.

## Snapshot
Compared with a fresh `git archive` of `3d983d5` after the lanes ended (`diff -rq`): the only difference is the
`REVIEW-INPUT/` directory added for the reviewers. No lane changed a tracked file.

## Disposition (2026-12-28)
The operator decided the four open items in the discuss session:
- A: `--create-base` is dropped. `init` refuses a `main`-only repository and names `git switch -c develop`. That also
  retires item 8 and the branch-creation half of item 6.
- B: accepted as written in D-13. If the phase must be trimmed, D-13 is the part to narrow.
- C: `devflow.toml` stays ignored; the split of personal and project settings is left to #635 and #616.
- D: #479 and #478 with #556 are added (D-27, D-28).

The revised CONTEXT has not had its own review round.
