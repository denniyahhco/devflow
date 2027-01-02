# DevFlow and wsx: the boundary, and what it changes in both plans

**Date:** 2027-01-02. **Status:** decisions 1 to 5 of section 6 were made by the operator on 2027-01-02;
decisions 6 and 7 are open. The operator had already decided that the two projects stay separate.
DevFlow's roadmap carries the result as Phase 59. The wsx changes in section 5 are still only proposed.
**Supersedes:** the recommendation in `.planning/spikes/002-wsx-git-offload/README.md` to require wsx with no
fallback.

## 1. Sources

- DevFlow at `d6e644a` on `workspace/denniyahh`: an inventory of every git call by command (read from source; no
  command was run). Three claims were re-read by hand: cleanup's merged test (`devflow-core/src/git.rs:339`),
  `start`'s refusal of an existing branch or worktree (`devflow-cli/src/commands.rs:1792`,
  `phase_worktree.rs:34`), and `wsx new` on a branch that already has a worktree (wsx `src/worktree/new.rs:346`).
- wsx at `47112a0` (main checkout) and `feature/phase-15` at `4837d1b` (git objects only; the worktree of the live
  run was not read): docs, schemas, REQUIREMENTS, ROADMAP, PROJECT.
- wsx Phase 14's trial report, `~/Github/wsx/.planning/phases/14-release-gate/14-DEVFLOW.md`. It ran wsx against a
  disposable DevFlow clone, so spike 002 has in effect been run. wsx `15-CONTEXT.md` D-01 and D-02.

## 2. What was found

1. **DevFlow does not mention wsx anywhere in its code or docs.** It works alone today.
2. **DevFlow's necessary git writes are three.** `start` needs `git worktree add -b`; `cleanup` needs
   `git worktree remove` and `git branch -D`. The rest of its git code is reading, judging and advising.
3. **The Phase 56 cost sits in judging and advising.** Base choice is about 1,170 non-test lines, base currency
   about 1,000, and printed git commands about 570 (counted inside the other two). The open follow-ups #661, #662,
   #656 and #657 are mostly faults in printed commands.
4. **wsx works only in a repository with a workspace branch and a manifest.** In a plain repository `new`, `rm`,
   `land`, `sync`, `status` and `doctor` exit 3. Requiring wsx would therefore force every DevFlow user into the
   workspace-branch model.
5. **wsx has no single machine-readable answer to "is this repository configured".** Exit 3 covers three kinds, and
   only `status`, `check` and `doctor` carry a `configured` field.
6. **The two tools can already meet at a worktree, in one direction.** `wsx new <branch>` on a branch that already
   has a worktree reports `existing`, keeps the path, and writes its record. So a worktree DevFlow made can be
   registered with wsx, after which `update`, `land`, `cut` and `rm` apply. Read from the code, not run. wsx
   Phase 15 D-02 relies on this order ("stock DevFlow startup").
7. **The other direction is refused.** `devflow start` refuses a branch or worktree that exists, as leftover work.
   wsx Phase 14 showed an adapted runner working in a wsx-made worktree.
8. **DevFlow derives the branch name from the phase number** in about a dozen places and the worktree path in about
   thirteen, although the run state records the path. Running in a worktree made by anything else needs the branch
   recorded and read back too.
9. **DevFlow's cleanup reads "merged" as plain ancestry** against the local base. A squash or cherry-pick landing
   never reads as merged. This repository avoids it because the close-out merges the phase branch into the
   workspace branch. wsx `rm` judges "landed" by content, squash and patch matches.
10. **About 400 lines of `devflow-core/src/git.rs` have no caller** outside tests but are public API of a published
    crate.
11. **wsx has decided to refuse ignored-file collisions** in `sync`, `update` and `land` (Phase 15 D-01), which
    was the largest loss class DevFlow found.
12. **wsx's own documents disagree in three places:** who owns the off-worktree guard; `wsx hook <name>`, which the
    Rust CLI does not have; and agent hooks (wsx's) against agent sessions (DevFlow's), where session-start hooks
    fall under both.

## 3. The boundary

- **wsx decides where work lives and how it reaches a shared branch:** the workspace branch, its manifest, sync,
  worktrees it makes, PR cuts, landing, removal, commit and push guards. It is useful with no agent at all.
- **DevFlow decides who does the work and how it keeps going:** the detached run, agents and failover, the question
  channel and its ledger, gates, stop reporting, and the GSD commits a run makes. It is useful in a plain repository.
- **They meet at git state, not at an interface.** The shared object is a branch checked out in a worktree. Neither
  tool calls the other or names it in code. wsx already enforces its half with a source scan (`tests/if02_scan.rs`);
  DevFlow can carry the same scan.
- **Each removes only what it made,** and tolerates the other having removed a worktree or branch.
- **Composition belongs to the caller:** the operator, an agent session, or a repository's own close-out script.

| Step | Plain repository (DevFlow alone) | wsx-configured repository |
|---|---|---|
| Make branch and worktree | `devflow start` | `wsx new`, then `devflow start` uses it (needs decision 2); until then `devflow start`, then `wsx new` registers it |
| Base choice and currency | DevFlow: names the state, refuses when unsafe | wsx: `sync` |
| The run, gates, questions, failover | DevFlow | DevFlow |
| Commits GSD makes, commit accounting, review diff base | DevFlow | DevFlow |
| Bring the work home | the user's PR | `wsx land`, `wsx cut`, the user's PR |
| Remove | `devflow cleanup` | `wsx rm`; `devflow cleanup` drops only its run record |
| Keep personal files off shared branches | not needed | wsx guards |
| Report stops | DevFlow | DevFlow |

The DevFlow repository itself uses wsx as any repository would (wsx Phase 15 criterion 3). That is the repository's
tooling, not the product calling wsx.

## 4. Changes to DevFlow's plan

- **Phase 57 and Phase 58:** scope unchanged. The stop observer stays in DevFlow as a per-project command.
- **New phase, proposed as Phase 59, "Git floor and shared worktrees":**
  1. Record the branch in the run state and read it back everywhere the name is derived today.
  2. `cleanup` and `resume` give a plain answer when another tool removed the worktree or branch. What they do
     today is not established.
  3. `start` uses an existing worktree (decision 2).
  4. Printed git repair commands are removed; a refusal names the state (decision 3).
  5. The uncalled public git API is removed while 4.0.0 is still a pre-release.
  6. A source scan that keeps wsx out of DevFlow's code, and the boundary stated in README and ARCHITECTURE.
- **Issues:** #661, #662, #656 and #657 no longer wait for wsx. With decision 3 most of their items are deleted with
  the advice; the rest are re-triaged in Phase 59.
- **Chaining (#423 part 2):** no longer waits for wsx. In a plain repository it is stacking on the previous phase's
  branch, which `start --base` already allows. In a wsx repository the caller composes `wsx land`, `wsx new` and
  `devflow start` (decision 4).
- **Spike 002:** closed as answered by wsx Phase 14 and by this boundary.
- **Left as it is:** cleanup's ancestry test. A squash-merging plain repository keeps needing
  `discard --delete-unmerged-branch`. Growing a content test in DevFlow would rebuild what wsx `rm` has.

## 5. Changes to wsx's plan (proposed; not made from this session, a run is live there)

- **Phase 15:** unchanged. D-02 already matches the boundary.
- **Boundary text in PROJECT.md and REQUIREMENTS.md:** rule 2 ("devflow uses wsx for repo operations through
  IF-01") becomes "the tools meet at a worktree; neither calls the other". The out-of-scope line about changing
  DevFlow's code to call wsx goes. `14-DEVFLOW.md`'s pending "mandatory WSX" is answered: not mandatory.
- **No longer needed for DevFlow:** a named base for `wsx new`, and a caller-chosen worktree path rule.
- **Needed instead, small:** one machine-readable answer to "is this repository configured"; and registering a
  worktree another tool made (`wsx new` on an existing branch) documented and tested as a supported use.
- **wsx #159** ("cover the git cases DevFlow leaves to wsx"): re-scope to the cases that apply to wsx's own commands.
  Phase 14's ledger already gives each one a verdict.
- **The three disagreements in finding 12** are corrected in the same edit (decision 5 for hooks).

## 6. Decisions for the operator

Decided 2027-01-02, as recommended: 1 (neither tool calls the other), 2 (`start` uses an existing worktree when
asked explicitly), 3 (no printed git repair commands), 4 (chaining decided after Phase 59). Decision 5, also
2027-01-02: the operator withdrew the requirement that wsx owns agent hooks; they stay in the separate agent-hooks
project and neither DevFlow nor wsx owns them. The wsx document changes are queued as https://github.com/denniyahhco/wsx/issues/168 for after
wsx's Phase 15 run. Open: 6, 7.

1. **The boundary rule.** Neither tool calls or names the other; they meet at a worktree. Alternative: DevFlow calls
   wsx when the repository is configured. Recommended: neither calls.
2. **`devflow start` uses an existing worktree.** New behaviour, and a flag or an automatic rule. Recommended: yes,
   asked for explicitly, so a leftover branch is still refused.
3. **DevFlow stops printing git repair commands.** It keeps the base checks, names the state and refuses.
   Alternative: keep the Phase 56 advice frozen. Recommended: remove.
4. **Chaining.** Redefine #423 part 2 as stacking in DevFlow alone, and decide whether it belongs in v4.0.
   Recommended: decide after Phase 59.
5. **Agent hooks.** wsx owns them by the decision of 2026-11-15, marked not to be reopened. It is the one exception
   to "wsx knows no agent runtime". Recommended only if the operator wants to reopen it: neither project owns them;
   they stay in the operator's agent-hooks configuration.
6. **Where Phase 59 sits.** Recommended: after Phase 58, inside v4.0, because removing public API is a major change.
7. **Still open from before:** the stop observer's form, and shipping the Phase 57 defect fixes on fix branches now.

## 7. Not checked

- `wsx new` registering a DevFlow-made worktree was not run.
- What `devflow cleanup` and `resume` do when the worktree or branch is gone.
- Whether the installed wsx 0.2.0 matches the Phase 15 branch tip.
- The line counts are a script's estimate by function name.
- How many items of #661, #662, #656 and #657 are about printed commands; read from their titles and bodies, not
  counted.
