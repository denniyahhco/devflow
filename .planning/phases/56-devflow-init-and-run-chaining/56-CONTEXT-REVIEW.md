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

## Round 2 (2026-12-28, revised CONTEXT at `81f659d`)
**Lanes:** codex `gpt-6.3-astra` medium — returned (8 findings). claude `claude-fable-5-2` medium — returned (8 findings;
same family as the driving agent). agy `gemini-4-neon-high` high — returned (8 findings). All read only; the snapshot
differs from a fresh archive only by the added `REVIEW-INPUT/` directory.
**Verification:** ✓ marks what Claude checked in the source before folding it in.

Folded into CONTEXT, none needing an operator decision:
1. **D-13's fork commit cannot answer "is it merged"** (all three) ✓ `git.rs:232-240` reads zero commits in
   `<base>..<branch>` as merged; a fixed commit never reaches zero. ✓ `agent_result.rs:2783` returns a plain zero for
   an invalid range. ✓ abort, cleanup and discard delete the state (`commands.rs:227-229`), and `discard_base` falls
   back to the project base (`:3265-3271`). D-13 now uses the fork commit only for "the phase's own commits", only
   while it is an ancestor of the phase branch, and leaves the merge checks with today's safeguards.
2. **The checked, forked and recorded commit could be three different ones** (codex, claude) ✓ the currency step can
   fast-forward the base before the fork (`commands.rs:1230-1244`). D-13 item 1 resolves once.
3. **D-10 ran before the fast-forward, and its control was unreachable** (all three) ✓ same lines; ✓ supervise returns
   early in the runner check (`preflight.rs:1301`). D-10 now runs after the currency step, tests for a JSON object,
   amends 52.1 D-27 for the dry run, and D-24 splits the control in two.
4. **"Every consumer" missed sites, and the other side of the range** (all three) ✓ `GitFlowConfig.develop` is used as
   a name (`git.rs:261`) and as a revision (`:218`, `:233`). D-14 qualifies inside the functions, on both operands
   and for remote refs, lists the known sites and adds a source-scan test. The site list was not checked line by line.
5. **No place to store the clause without a semver break** (all three) ✓ `GateFile` is public and exhaustive
   (`gates.rs:44-45`); ✓ `WithQuestion` already writes extra keys beside it (`gates.rs:2717-2728`). D-22 decides the
   storage and keeps review-gate contexts unchanged.
6. **Setup checks read the checked-out tree, not the base** (all three) ✓ `check-ignore --no-index` in the primary
   checkout (`commands.rs:707-709`). D-05, D-07 and D-09 now judge the base's committed tree.
7. **`.devflow/` is ignored by nothing** (claude) ✓ no production code writes a rule; this repository lists the files
   by hand. Added to D-05's lines.
8. **`init`'s local commit leads to a "diverged" refusal once the remote moves** (claude) ✓ by the currency code read
   in round 1. D-03 prints the push line whenever the base is ahead; D-09 gains a warning.
9. **The `git switch -c develop` hint could branch from the wrong commit** (codex). D-03 names `main` as start point.
10. **No refusal exists outside a git work tree** (agy) ✓ `main.rs:1043-1076`. D-11 adds one.
11. **A second configuration read in `gather_guard_facts`** (agy): `GitFlow::for_project` near `commands.rs:1638`. Not
    checked beyond the call's presence. D-12 covers it and keeps the refusal order.
12. **JSON types** (agy) ✓ `PhaseId` serializes as a number or a string (`phase_id.rs:189-191`). D-17 fixes the types.
13. **Proofs with false greens** (all three): D-24, D-25, D-27 and D-28 rewritten. ✓ the `### Phase 70:` control
    already passes today (`preflight.rs:206-209`). ✓ the CLI crate has no library target.

Not taken: a launch id in the wait JSON (Phase 57); serialising two concurrent `init` runs.

The CONTEXT as revised after round 2 has not had a third round. The plans get their own review before Code (D-26).
