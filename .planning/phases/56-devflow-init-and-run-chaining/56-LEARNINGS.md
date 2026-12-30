---
phase: 56
phase_name: "devflow init and run chaining"
project: "DevFlow"
generated: "2026-12-30T00:28:28Z"
counts:
  decisions: 11
  lessons: 11
  patterns: 8
  surprises: 7
missing_artifacts:
  - "56-UAT.md"
---

# Phase 56 Learnings: devflow init and run chaining

## Decisions

### `init` takes no branch but `develop` without being told
The order is `--base`, then a valid local `base_branch` in `devflow.toml`, then local `develop` when it tracks `.planning/config.json`. Otherwise `init` refuses, lists the branches that have the file and names `--base`. A `base_branch` that is only at origin gets its own refusal.

**Rationale:** Every topic branch cut from the trunk has the planning files too, so "the only branch that tracks them" is no evidence that it is the base. The operator decided this after the second external review.
**Source:** 56-CONTEXT.md (D-02); 56-EXTERNAL-REVIEW-2.md (A); #659; 37a7f24

### `init` creates and switches no branch, and never pushes
A `main`-only repository is refused with the `git switch -c develop` command to run first. A planned `--create-base` flag was dropped.

**Rationale:** Most of `init`'s failure cases came from that flag, and it made a setup verb change the repository's branching model.
**Source:** 56-CONTEXT.md (D-03); 56-CONTEXT-REVIEW.md (item A, Disposition)

### `init` commits `.gitignore` alone and writes `devflow.toml` last
The target file is the base's committed `.gitignore` plus the missing lines, computed once and checked before any write. `devflow.toml` is ignored and per checkout.

**Rationale:** Phase worktrees only get rules that the base has committed. A computed target makes a second `init` after a refused commit safe; appending would have written the lines twice.
**Source:** 56-CONTEXT.md (D-05, D-06, D-08); 56-REVIEWS.md (R4, R5); 56-14-SUMMARY.md; 56-15-SUMMARY.md

### One commit is checked, forked from and recorded
`start` resolves `refs/heads/<base>` once, after the currency step. The config check, both fork modes and the new state field `base_fork_commit` all use that commit.

**Rationale:** The currency step can fast-forward the base, so separate reads could check, fork and record three different commits.
**Source:** 56-CONTEXT.md (D-13.1); 56-CONTEXT-REVIEW.md (Round 2, item 2); 56-07-SUMMARY.md

### The fork commit measures a phase's own work but never answers "is it merged"
After the base is deleted, commit counts, the review base and the orphan check use the fork commit, unless a rebase took it out of the phase branch's history. `cleanup` and `discard` keep the branch and name `git branch <base> <commit>` as the way on.

**Rationale:** Merge checks read zero commits in `<base>..<branch>` as merged. A fork commit never moves, so that count could never reach zero.
**Source:** 56-CONTEXT.md (D-13.4, D-13.5); 56-CONTEXT-REVIEW.md (Round 2, item 1); 56-10-SUMMARY.md

### `discard` refuses while the base is gone, with `--delete-unmerged-branch` too
Jev had answered that the flag should proceed (`18f4564fbe71fbf7`). The replan dropped that answer and went back to D-13.5.

**Rationale:** The answer contradicted a decision the operator had confirmed, and would have removed a safeguard on a destructive verb.
**Source:** 56-REVIEWS.md (R1); 56-RUN-NOTES.md (Plan stage, Replan); #652

### Branch names reach git as full refs through one type
`Revision` spells branches as `refs/heads/<name>` or `refs/remotes/origin/<name>` in every git call that takes a revision. The plain name stays where git wants a branch name.

**Rationale:** #207 cannot be closed by a check at `start`: with a tag of the same name, later git calls such as `merge-base` silently use the tag.
**Source:** 56-CONTEXT.md (D-14); 56-01-SUMMARY.md; 56-16-SUMMARY.md; #207

### `wait --json` names the kind of stop, and the exit codes stay
One object with eight keys and one of sixteen kinds. `finished` is documented as not meaning merged, and there is no merge field.

**Rationale:** Agents already loop on the exit codes. DevFlow keeps no record of a merge, and guessing one from branch history is the mistake #423 reports.
**Source:** 56-CONTEXT.md (D-15 to D-18); 56-02-SUMMARY.md; #423

### A gate's approve text comes from the evidence it opened with, not from its kind
The clause is written once, when the gate opens, and says that approve reads GSD's status again. A short form for `wait` sits in the gate file under its own key.

**Rationale:** One gate kind can lead to several routes. The public gate structs take no new field without a semver break.
**Source:** 56-CONTEXT.md (D-20 to D-22); 56-04-SUMMARY.md; 56-13-SUMMARY.md

### Code ran with `--no-auto-answer`
The operator turned Jev off for this phase's Code stage.

**Rationale:** The phase changes `discard` and `cleanup`, and #652 shows that Jev may decide questions about destructive behaviour.
**Source:** 56-RUN-NOTES.md (Before Code); #652

### The phase finished with the third external review's findings open
The operator approved with about 12 findings unfixed and filed. Items 1 to 3 can lose work or settings, but each needs an unusual repository state. After the run, and before the merge, items 2, 13 and 14 (WR-83 and WR-85 of #662) were fixed in PR #665 and reviewed in a fourth round.

**Rationale:** The review rates the cases as rare. The internal review's open findings are recorded as well, in #661 and #662.
**Source:** 56-EXTERNAL-REVIEW-3.md (Decision); 56-EXTERNAL-REVIEW-4.md; 0aeb53b; b4cc3a7; #661; #662; gates `18f7c990e8372a29` and `18f6cf6a6aa2bcde` in the main checkout's `.devflow/events.jsonl`

---

## Lessons

### A fix made after review needs its own review
One line shows it. ec2504c gave `start`'s fetch a destination, to fix finding 4 of round 1. Round 2 found that the new form can move an unrelated local branch. After c9ceff0 fixed that, round 3 found a second way to do the same, and the internal review found that the fetch now creates origin's tags.

**Context:** Rounds 1 and 2 were each followed by a fix pass with a green suite. Five items of round 3 name a commit of the round 2 fix pass as their origin.
**Source:** 56-EXTERNAL-REVIEW.md (4); 56-EXTERNAL-REVIEW-2.md (3); 56-EXTERNAL-REVIEW-3.md (2, 7 to 10, 12); 56-REVIEW.md (WR-85)

### A command printed as advice is behaviour and needs the same tests as code
Many findings in all three external rounds were about repairs that failed, looped, moved the wrong branch or replaced `devflow.toml`, while the refusal itself was right.

**Context:** Tests that take the command out of the message and run it caught several. #661 notes that they run only backticked `git` commands, so advice in prose is never tried.
**Source:** 56-EXTERNAL-REVIEW.md (3, 5, 7 to 9); 56-EXTERNAL-REVIEW-2.md (1, 2, 4, 9); 56-REVIEW.md (WR-83, WR-84, WR-87); #661 (Attribution)

### Fixtures that only use the usual setup hide the failing case
The tests for the "move `devflow.toml` aside" advice use only `develop` as the base. With `base_branch = "trunk"` the advice also moves away the base's name, and the next `start` would fork from `develop` without a word.

**Context:** For advice about a base, vary the base's name, where its value came from, the kind of clone and what the remote's history contains.
**Source:** 56-REVIEW.md (WR-83); 56-VERIFICATION.md (Test Quality Audit); #662

### When a rule needs a second exception, question the rule
"Take the only branch with the planning files" got an exception for a `develop` that is only at origin, then one for a `develop` that is behind. Round 2 showed the second one naming a merge that brings no files. The operator then removed the rule.

**Context:** The changes came on 2026-12-28 and 2026-12-29, and each one also changed code or plans, tests and documents.
**Source:** 56-CONTEXT.md (D-02); 56-RUN-NOTES.md (Hand edit before Code); 56-EXTERNAL-REVIEW.md (Decided by the operator); 56-EXTERNAL-REVIEW-2.md (A, 2); #656

### A passing suite and a full must-have score did not mean the review would be clean
The first Validate audit found 0 gaps, and the verifier passed. The external review of the same source then found 17 defects, three of which could lose settings or work.

**Context:** The checks compare the code with what the plans thought of. The external reviewers looked for repository states that no plan named.
**Source:** 56-VALIDATION.md (Validate stage audit at 4f2e707); 56-VERIFICATION.md (re_verification); 56-EXTERNAL-REVIEW.md

### Reviewing the plans against earlier decisions paid off before Code
The one plan round led to directions R1 to R9. It caught the answer that contradicted D-13.5, a `cleanup` path the plan's code would never reach, `init` accepting a broken planning config, and `.gitignore` lines written twice on a retry.

**Context:** Codex and Antigravity read all 18 plans on a94d90c. Two CONTEXT rounds before that had already rewritten most decisions.
**Source:** 56-REVIEWS.md (R1 to R4); 56-CONTEXT-REVIEW.md

### A commit must stop on the check's own exit status
d9ad72c went in with a clippy error because the check was read through `tail`, which hid the exit status. In the second fix pass a commit was made while a test failed, and had to be amended.

**Context:** After that, the second pass committed through a script that stops on a failed test. In the first pass a source scan was not among the suites run per commit, so `bare_revision_scan` fails from bbd9729 to c194f5d and passes from 58eb1a1.
**Source:** 56-14-SUMMARY.md (Deviation 5); .planning/quick/261229-ea1-phase-56-external-review-round-2-659-ope/261229-ea1-SUMMARY.md (Deviations from Plan); 261229-az5-SUMMARY.md (Deviations from Plan, Task 3)

### Time limits near ten minutes cut off full test runs three times
Plan 17's first full check, the second fix pass's first full check and one of plan 18's integration runs were stopped by the agent's own limit of 580 to 600 s.

**Context:** `nextest` alone took 608 s in the second fix pass. The complete repeats of the two full checks passed; plan 18's remaining tests passed in further runs.
**Source:** 56-17-SUMMARY.md (Issues Encountered); 56-18-SUMMARY.md (Issues Encountered); 261229-ea1-SUMMARY.md (Closing checks)

### Issues need their `## Attribution` section before a `fix` commit names them
The commit guard refused plan 01's fix because #207 had none. The executor may not comment on issues, so it stopped until the orchestrator added it, and the next task was committed first.

**Context:** The changed order leaves five tests failing at f7ab6f7 and 1a01011, which matters to a bisect. Add the section to every issue of a phase before Code starts.
**Source:** 56-01-SUMMARY.md (Process deviations); 56-RUN-NOTES.md (Code stage)

### `devflow doctor .` in a phase worktree reads the main checkout
The plan 12 executor ran the built binary in the worktree to look at its text. DevFlow maps a linked worktree to its main checkout, which the executor was told not to touch.

**Context:** `doctor` only reads, so nothing changed. Try built commands in a throwaway repository.
**Source:** 56-12-SUMMARY.md (Issues Encountered); 56-RUN-NOTES.md (Code stage)

### A control can fail for a reason other than the one it claims
The control of the branch-and-tag property failed in 4 of 23 runs, because `git worktree add` sometimes refuses an ambiguous name instead of forking from the tag. One RED test in plan 07 had also failed for git's refusal and not for the missing behaviour.

**Context:** The control now resolves the bare name first, as the old code did; 75 of 75 runs then passed.
**Source:** 56-16-SUMMARY.md (Issues Encountered); 56-07-SUMMARY.md (Deviation 1); 91e495b; 1a4e623

---

## Patterns

### Take the command out of the message, run it, and check that the verb then finishes
The test does what the operator would do and checks the end state, not the wording.

**When to use:** Any refusal or warning that names a repair. Run it from each checkout the message can be read in, beside a tag of the same name, and with an untracked `devflow.toml` present.
**Source:** 56-09-SUMMARY.md; 56-10-SUMMARY.md; 261229-ea1-SUMMARY.md (B and finding 1)

### Report every argument that cannot be traced to the safe type
The bare-revision scan does not look for known bad names. It reports any revision argument it cannot trace to `Revision`, with an allowlist by file, function and argument.

**When to use:** A rule that every call site must follow. A list of bad names misses a parameter called `base`. State the blind spots: the scan reads text, not types (#656, IN-88).
**Source:** 56-16-SUMMARY.md; crates/devflow-cli/tests/bare_revision_scan.rs

### Let git judge the ignore rules in a scratch repository
The setup checks give the base's committed `.gitignore` files to `git check-ignore` in a scratch directory, so nested files and `!` rules count. `init` uses the same check on the file it is about to write.

**When to use:** Judging rules on a branch that is not checked out. Ask about the real path: the probe name `x` was matched by a rule for `x`. A directory that does not exist in the scratch repository can still give a wrong answer (#661, item 4).
**Source:** 56-12-SUMMARY.md; 56-REVIEWS.md (R5); 56-EXTERNAL-REVIEW-2.md (5); 56-EXTERNAL-REVIEW-3.md (4)

### Three answers from a git question: yes, no, and could not ask
`measure_start` returns a revision, `Unmeasured` or `Refused`, and only a rebase gives the refusal. A git that cannot answer never reads as zero commits or as a stop.

**When to use:** Any decision based on a git command that can fail. Return a commit id, so a branch deleted later cannot change the answer.
**Source:** 56-01-SUMMARY.md; 56-05-SUMMARY.md; 56-REVIEWS.md (R8)

### Compare everything before and after a refusal
`refused()` compares every file, ref and the index. For commands that claim to write nothing, include `.git` and turn `maintenance.auto` off in the fixture.

**When to use:** Refusals and read-only commands. A real `start` claims a reservation first, so compare refs, worktrees and the state file there.
**Source:** 56-14-SUMMARY.md; 56-12-SUMMARY.md; 56-11-SUMMARY.md

### Share one check between the command that sets up and the one that inspects
`start`, `doctor` and `init` use the functions in `setup.rs`, and `init` refuses what it cannot fix.

**When to use:** Two commands that judge the same state. Keep all of the check shared: WR-86 arose because only `start` knows about a symbolic `origin/<base>`.
**Source:** 56-11-SUMMARY.md; 56-12-SUMMARY.md; 56-REVIEW.md (WR-86); crates/devflow-cli/src/setup.rs

### Break the code by hand where `cargo mutants` does not finish
Most plans tried between 7 and 26 small breakages. Survivors led to stronger tests: seven at first in plan 14, four in plan 15, two in plan 10.

**When to use:** After the tests are green, on decisions, call sites and the order of checks. Check whether a survivor changes any result at all; plan 15 had one that does not.
**Source:** 56-10-SUMMARY.md; 56-14-SUMMARY.md; 56-15-SUMMARY.md

### Move fixtures off a condition before the phase makes it a refusal
Three test files parked runs by leaving out the planning config, which D-10 now refuses. Plan 18 moved them to a human-only plan and asserts the reason for parking, before plan 11 added the refusal.

**When to use:** A new refusal for a state that existing tests rely on. Plan 11 then needed no change in those files.
**Source:** 56-18-SUMMARY.md; 56-11-SUMMARY.md; 56-VERIFICATION.md (11.7, 18.4)

---

## Surprises

### Approving a stale gate started another pass, which found new defects
The operator approved gate `18f7c990e8372a29` while GSD's status was `stale`. As designed, that relaunched Code for a re-verify pass. Its code review found five more warnings and one info after the approval, and a second approve finished the run.

**Impact:** No code changed in the run; three of the findings were fixed after it, in PR #665. The findings are in two issues: #662, filed during that pass as P2, and #661, filed after it as P3. Five of them are in both.
**Source:** Main checkout `.devflow/events.jsonl` (gates `18f7c990e8372a29`, `18f6cf6a6aa2bcde`); 56-REVIEW.md; #661; #662

### Git fetches tags once a refspec has a destination
`git fetch origin <branch>` in its old form made no tag. With `+refs/heads/<base>:refs/remotes/origin/<base>`, git also creates the tags that point into the fetched history.

**Impact:** `devflow start` created origin's tags in the clone, also when it then refused. 0aeb53b fixed it with `--no-tags` before the merge (#661 item 13, #662 WR-85).
**Source:** 56-REVIEW.md (WR-85); 56-VERIFICATION.md (Anti-Patterns)

### `--no-overwrite-ignore` does not protect a real merge
Git replaces ignored files on checkout by default. The flag stops that for a checkout and a fast-forward, but a merge of diverged branches still replaced the file.

**Impact:** `start --no-worktree` could replace the operator's `devflow.toml` until 6b0ac37. Printed merges now say to move the file aside first (243f45a).
**Source:** 56-EXTERNAL-REVIEW.md (1); 56-EXTERNAL-REVIEW-2.md (1); .planning/quick/261229-az5-fix-phase-56-external-code-review-findin/261229-az5-SUMMARY.md (finding 1)

### A branch named `@` makes `git checkout` succeed without switching
`git checkout @` exits 0 and stays where it is, so the merge or rebase printed after it would change another branch. `git switch @` fails.

**Impact:** The undo of a refused start claimed "restored" (fixed in dfad344), and the printed commands needed a form of their own (ff8b1cc). Round 3 still found two gaps.
**Source:** 56-EXTERNAL-REVIEW.md (6); 56-EXTERNAL-REVIEW-2.md (4); 56-EXTERNAL-REVIEW-3.md (8, 9)

### A background `git maintenance` made a read-only test flaky
A `doctor` test failed in about one run of 25, because `git commit` in the fixture starts maintenance and its lock file looked like a write by `doctor`.

**Impact:** With `maintenance.auto` off, 150 runs passed. Naming the changed files in the assertion showed the cause.
**Source:** 56-12-SUMMARY.md (Issues Encountered)

### A dead process can still be listed after its zombie state
The one failure in the Validate stage's full run was a known flaky test. Its probe accepts only state `Z`, but a process can pass through `X` before it disappears: 988 of about 38,900 deaths in a separate probe.

**Impact:** The likely cause and a fix are on #408. The state in the failing run itself was not recorded. The phase did not change that test.
**Source:** 56-VALIDATION.md (Validate stage audit at 4f2e707); #408

### GSD's scope tool saw 12 of the phase's 45 files
`check evaluation-scope` could not read 16 of the 18 summaries. The review used the phase's own diff from 1b078e4 instead.

**Impact:** A review that trusted the tool would have missed most of the phase. Compare its count with `git diff --stat` first. The artifacts name no cause.
**Source:** 56-RUN-NOTES.md (Code stage)
