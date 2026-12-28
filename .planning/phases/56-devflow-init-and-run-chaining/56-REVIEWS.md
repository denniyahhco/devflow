---
phase: 56
reviewed_commit: a94d90c
lens: challenge
reviewers: [codex (gpt-6.3-astra, medium), agy (gemini-4-neon-high, high)]
date: 2026-12-28
round: 1 of 1
---

# Phase 56 plan review: challenge lens

Both lanes read all 18 plans and returned full reviews (Codex 20 KB, Antigravity 31 KB), each on its own `git archive` snapshot of a94d90c. Both snapshots were unchanged afterwards. Raw outputs are in Appendix A and B.

The orchestrating Claude session checked the findings against the plans and the source. Nothing was built or run. The directions are Claude's picks, marked **[auto]**, not operator decisions, except where a direction cites an operator decision.

## Directions for the replan

Revise the existing 18 plans in place. Keep the plan numbers and the plan-to-file ownership, and change only what the items below require. No two plans in one wave may edit the same file.

### R1. Discard refuses when the base is gone, flag or no flag (both lanes, verified)
- D-13.5 (`[review; operator 2026-12-28]`) says cleanup and discard "keep today's safeguards" when the recorded base is gone. D-24 says they "keep the branch and say the merge cannot be checked".
- Today `discard_items` refuses on an unreadable count before it looks at `--delete-unmerged-branch`. Plan 10 Task 3 removes that safeguard. Its source is Jev's answer (`18f4564fbe71fbf7`), not the operator, and it contradicts D-13.5.
- **Direction:** drop plan 10 Task 3. Task 2's refusal stands with the flag given too, and a test asserts that with unique commits and an uncommitted file present. The way on is to recreate the base with `git branch <base> <commit>` and run the same command again. No text in either verb offers `--delete-unmerged-branch` as a way past a missing base. Remove the Task 3 behaviour from every other plan and document that repeats it (plan 17, 56-VALIDATION.md).
- The operator has been asked about this behaviour and has not answered. Unless the operator changes D-13.5, it governs. Do not ask the question again.

### R2. Plan 10 must target the code a stateless worktree reaches (both lanes, verified)
- `cleanup` (commands.rs 1950 to 1984) sends a worktree no loaded state records to `run_ownership::unrecorded_worktree_keep_line`. It never reaches `cleanup_phase_worktree` or `cleanup_worktree_holds`, and it compares no branch.
- Plan 10's `cleanup_names_the_project_base_when_the_state_is_gone` therefore fails on a correct implementation of the plan's own action.
- **Direction:** a worktree without a state keeps today's line, because cleanup makes no comparison there and must not claim one. Apply "the project's base" text to a loaded state with `base_branch: None`, and to `sweep_recorded_merged_branches` (run_ownership.rs 129 onward), which does compare against the project's base when the state is gone: name the base it used, and say so when that base is gone instead of skipping silently. Add `run_ownership.rs` to plan 10's files.

### R3. init checks the planning config with the shared check (Antigravity, verified)
- Plan 14 Task 2 tests candidates with `cat-file -e`, which only proves the file exists. Plan 15's "already set up" needs only the ignore lines and the key. D-09 promises that a successful init leaves no failed check.
- **Direction:** before any write, and before "already set up", init runs `setup::base_config` on the chosen base and refuses a missing, unparsable or non-object file. "Already set up" also needs no tracked derived file. Add e2e cases for `[]` and `{bad`, with the unchanged-snapshot helper.

### R4. init's .gitignore write is computed once and is safe to repeat (both lanes, verified)
- Plan 14 appends the lines missing from the base's committed tree to the file on disk. After a rejected commit the file already holds them and the tree still lacks them, so a retry appends them twice. Plan 15's retry test counts commits and would pass.
- `commit_path` runs `git add` first, so a staged version that differs from the file on disk would be replaced.
- **Direction:** the target is the base's committed `.gitignore` bytes plus the missing lines. Accept the index and the file on disk only when each equals either the committed bytes or the target; refuse anything else as dirty. Write the target, never an append. The retry test asserts that each line appears exactly once, and a new case refuses a staged custom edit under a matching file on disk.

### R5. init proves the new rules work before it commits (Codex, verified in the plans)
- A nested `.planning/.gitignore` with a `!` rule beats a line in the root file. Plan 14 finds that out only after the commit, when "nothing was changed" is false.
- **Direction:** run plan 12's scratch check with the target `.gitignore` before writing. Refuse and name the check that still fails. A failure after the commit has its own text, saying what was committed. Add the nested case, with a control without the `!` rule.

### R6. Plan 11: the pinned line, the snapshot and the directory without git (Antigravity, verified)
- `dry_run_with_reviews_names_the_reviews_check_as_not_checked` (start_refusals_e2e.rs 1178) pins the whole line that plan 11 changes, and the plan does not name it.
- A real start claims the holder before it resolves the base, which creates files under `.devflow/`. `repo_snapshot` reads all of `.devflow/`, so it cannot be equal after a refused real start.
- For the same reason a refused start in a directory without git would leave a `.devflow/` there. D-11 asks for that refusal first.
- **Direction:** update that test and gate on it. Use the full snapshot for dry runs; for real starts compare refs, worktrees and `state-NN.json`. Ask `is_work_tree` before the holder is claimed, in both the real start and the dry run, and assert that no `.devflow/` exists afterwards.

### R7. A recorded review base does not skip D-13.4's stop (Codex, verified)
- Plan 08 returns `state.review_base` first. In round 2, with the base deleted and the phase branch rebased, the review would run from a stale commit, where D-13.4 says to stop.
- **Direction:** call `measure_start` first. Refused is the error even when a review base is recorded. In every other case a recorded review base is returned as today. Add a round 2 test with `review_base` set. `the_command_gets_the_round_contract` stays unedited.

### R8. Measure from a commit id, not from the branch name (Codex, verified; the race itself is not reproduced)
- `measure_start` returns `refs/heads/<base>`. If the branch is deleted before `rev-list` runs, the range is invalid and the count is `Some(0)`, which reads as no work.
- **Direction:** when the base exists, `measure_start` resolves it once and returns the commit id. Adjust `measure_start_prefers_the_base_branch_while_it_exists`. Keep the rule for a directory that is not a repository.

### R9. Smaller corrections (verified)
- **Plan 02 Task 3** (both lanes): `project_root` accepts an existing directory without a project, so that case is `no_run` with JSON on stdout. Use a path that does not exist for the error case, and add the empty directory as a `no_run` case.
- **Plan 12 Task 2** (both lanes): a fourth pinned test, `commands::tests::planning_doc_staleness::doctor_json_body_carries_planning_doc_staleness_as_a_third_key`, asserts five keys. Name it in the action and the gate, and update every caller of `doctor_json_body`.
- **Plan 15 Task 1** (Antigravity): D-07 refuses a base that is not checked out only when the base needs the ignore commit. State that condition, and add a passing case: a topic checkout, a base that has the rules, only devflow.toml written, no commit.
- **Plan 14 Task 1** (Antigravity): create `.devflow/` before the temp file. A new project has none, and the failure would come after the commit.
- **Plan 14 Task 3** (Antigravity): `config::base_branch` reads `DEVFLOW_BASE_BRANCH`. The plan says "with the variable unset" but not how. Isolate the test from the shell's value.
- **Plan 06 Task 1** (Antigravity): the start note is printed only when the base is not `develop`. Print it whenever `--base` was given.
- **Plan 04 Task 2** (Antigravity): `step_phrase` alone drops two facts that the research table has (56-RESEARCH.md 844 and 846): "overriding the findings" and "with the changed files acknowledged". The clause builder adds them; `step_phrase` stays as it is. Say what the 450-character test measures: the clause leads with the GSD status, so measure where the cause text after the way-on sentence starts. Antigravity's count that "GSD verification:" already starts past 450 today was not recomputed.

## Not adopted [auto]

- **A project-wide lock between init and start** (Codex, blocker 5). The race is real: a `start --no-worktree` could switch the checkout between init's checks and its commit. A new lock shared by every launch path is out of proportion for a setup verb that runs once. With R4, two inits at once compute the same bytes. Record it as an accepted risk in plan 15's threat model.
- **The base fast-forward race** (Codex, blocker 3). The source confirms it, but it predates this phase, and D-14 only changes how refs are named. Filed as #653.
- **Reading only four .gitignore paths in the scratch check** (Antigravity, note 10). Optional; the planner may take it if it is simpler.

## Appendix A: Codex, raw

### Phase 56 — Challenge review

**Verdict: Block before Code.** I found five blockers and five warnings. The highest-risk findings concern destructive Git operations, concurrent changes to the primary checkout, and an automatically answered decision that weakens an existing deletion safeguard.

I read all 18 plans in full, `56-01-PLAN.md` through `56-18-PLAN.md`, and checked them against the decisions, roadmap, supporting material, repository source and verification scripts.

All findings below are from static inspection. I did not modify files, run Cargo builds, or invoke DevFlow. The failure scenarios describe reproducible test cases for the implementation stage.

Plan and context filenames below are relative to `.planning/phases/56-devflow-init-and-run-chaining/`.

---

#### 1. Blocker — Discard gains permission to destroy work when Git cannot establish its merge status

**Evidence**

- `56-CONTEXT.md:171–175` — D-13.5 requires both verbs to “keep today's safeguards.”
- `56-CONTEXT.md:274–276` — D-24 explicitly requires that “`cleanup` and `discard` keep the branch and say the merge cannot be checked.”
- `56-10-PLAN.md:149,157–164` — Task 3 permits deletion with the exact branch name and describes the decision as reversible.
- `56-RUN-NOTES.md:11–13` — the answer came from Jev.
- `crates/devflow-cli/src/commands.rs:3942–3952,2867–2875` — today an unsuccessful merge check refuses before the deletion flag is evaluated.
- `crates/devflow-cli/src/commands.rs:4134–4149,4180–4182` — removal force-removes the worktree, clears state and force-deletes the branch.
- `crates/devflow-core/src/worktree.rs:81–85` — the force argument becomes `git worktree remove --force`.

**Failing scenario**

A stopped phase contains unique commits and uncommitted work. Its recorded base has been deleted. An operator follows the new command suggested by cleanup:

```sh
devflow discard --phase 8 --delete-unmerged-branch feature/phase-08
```

The proposed implementation deletes the worktree, including uncommitted changes, and the branch despite being unable to check the merge. The same command currently refuses.

The implementation choice can be reverted. The deleted working-tree contents may be unrecoverable.

**Smallest plan change**

Remove Task 3's destructive behavior and retain Task 2's refusal for `BaseGone`, including when the exact branch name is supplied. Add a regression case with unique commits, staged and unstaged changes, and an untracked file. Assert preservation of all of them.

If the operator wants the exception, obtain an explicit amendment to D-13.5 and D-24 before implementing it. Update Plan 17 and the validation matrix accordingly.

---

#### 2. Blocker — Plan 10 changes the wrong cleanup path for stateless worktrees

**Evidence**

- `56-10-PLAN.md:78,88–90,159,164` — the plan expects stateless cleanup to name the project base and provide specific recovery instructions through `cleanup_phase_worktree`.
- `56-10-PLAN.md:7–11` — `run_ownership.rs` is absent from the declared files.
- `crates/devflow-cli/src/commands.rs:1954–1983` — a worktree with no matching loaded state takes the `None` arm directly to `run_ownership::unrecorded_worktree_keep_line`.
- `crates/devflow-cli/src/run_ownership.rs:245–254` — that helper receives only the path and optional phase. It has no base or merge information.
- `crates/devflow-cli/src/run_ownership.rs:138–150,181–187` — the separate stateless branch sweep also makes a merge decision and prints a deletion without naming the comparison base.
- `crates/devflow-cli/tests/cleanup_rules_e2e.rs:1340–1363` — the existing stateless fixture exercises this distinction.

**Failing scenario**

Create `.worktrees/phase-90` on `feature/phase-90`, with no state file. Delete the project's base and invoke cleanup.

Even after implementing the specified changes to `cleanup_worktree_holds` and `cleanup_phase_worktree`, neither function handles this worktree. The unchanged helper prints the existing generic discard instruction. The proposed `cleanup_names_the_project_base_when_the_state_is_gone` test fails.

There is a second mismatch for incomplete runs. `commands.rs:2260–2269` returns before the planned `way_on` changes.

**Smallest plan change**

Add `run_ownership.rs` to Plan 10. Explicitly cover the unrecorded-worktree dispatch and the recorded-branch sweep. Preserve the existing rule that an unrecorded worktree is kept regardless of merge status.

Test three distinct paths with the project base present and absent:

- A derived worktree without state.
- A registry-recorded branch without state or worktree.
- An incomplete recorded run.

Require the output to describe the comparison actually made. Do not imply cleanup measured a branch it deliberately left unexamined.

---

#### 3. Blocker — The currency fast-forward can overwrite a concurrent local commit

**Evidence**

- `56-09-PLAN.md:71` instructs the executor to “Leave the already qualified fast-forward code alone.”
- `crates/devflow-cli/src/preflight.rs:486–502` — ancestry and currency are determined from mutable ref names.
- `crates/devflow-cli/src/preflight.rs:721–735` — after the `Behind` decision, both object IDs are resolved again.
- `crates/devflow-cli/src/preflight.rs:569–592` — `update-ref` uses the newly resolved local ID as its expected old value.

**Failing scenario**

This is a timing-dependent race, identifiable directly from the two reads.

1. The local base points to A. The remote-tracking branch points to B, a descendant.
2. The currency check reports `Behind`.
3. Another process advances the local base to C, a different descendant of A containing unique work.
4. The fast-forward code resolves the local ID again and obtains C.
5. It executes the equivalent of `git update-ref refs/heads/trunk B C`.

The compare-and-swap succeeds because C is the current value. No ancestry check established that C is an ancestor of B. The local branch loses its reference to the unique commit.

Plan 7's moving-base test starts after currency and cannot catch this race.

**Smallest plan change**

Extend Plan 9 to resolve both object IDs before the ancestry comparisons. Carry those exact IDs in the `Behind` result and use them for the conditional update. Refuse or repeat the currency check if the local ref has moved.

Add a deterministic test hook between classification and update. Advance the local branch to a divergent commit and assert its tip remains unchanged. Keep the ordinary fast-forward as the passing control.

---

#### 4. Blocker — The `.gitignore` retry exception can overwrite staged work and duplicate rules

**Evidence**

- `56-14-PLAN.md:90` — append missing lines calculated from the base's committed tree, then call `commit_path`.
- `56-15-PLAN.md:105–114` — accept staged or unstaged retry content by comparing with the base's committed file.
- `crates/devflow-core/src/git.rs:401–409` — `commit_path` executes `git add` on the path before committing it.
- `crates/devflow-cli/src/pipeline_outcomes.rs:1791–1814` — `raw_tree_entries` returns status columns and filenames. It does not return index contents.

**Failing scenarios**

**Staged work loss.** The operator stages a custom `.gitignore` edit, then changes the working copy so its contents exactly match what init would append to HEAD. Git reports `MM`. A retry check comparing only working-copy bytes with HEAD accepts it. `git add .gitignore` replaces the operator's staged version.

**Duplicate rules.** A rejecting hook leaves the intended lines staged. On retry, the committed base still lacks those lines. Repeating Plan 14's append operation adds them a second time. Plan 15's test counts commits, so one commit containing duplicate additions can pass.

**Smallest plan change**

Specify three independent byte sequences for the retry check: committed content, index content and working-copy content. Calculate the intended final content once.

Accept only clean or recognized retry combinations of those three versions. Reject unrelated index content, conflicts and deletions. When the working copy already contains the intended result, retry the commit without appending again.

Add tests for `MM` with unrelated staged content and for exact byte equality after a rejected hook followed by retry.

---

#### 5. Blocker — Init's liveness check cannot prevent a concurrent start or another init

**Evidence**

- `56-15-PLAN.md:23,28–29,81` — requires refusal during a live run and safe concurrent initialization, implemented by enumerating phases and probing liveness.
- `56-15-PLAN.md:150–151` — identifies the liveness check as the mitigation against committing under a live run.
- `crates/devflow-cli/src/commands.rs:4718–4735` — `status_phases` collects a point-in-time set of existing files.
- `crates/devflow-cli/src/commands.rs:591–609` — start claims a phase-specific foreground holder and then reserves the launch.
- `crates/devflow-cli/src/commands.rs:1327–1339` — the no-worktree path changes the primary checkout.
- `56-14-PLAN.md:88–90` — init checks, commits and renames in separate operations.

**Failing scenario**

Init finishes checking phase liveness and confirms that `develop` is checked out. Before it writes, another process starts a phase with `--no-worktree` and switches the primary checkout to the phase branch.

Init then appends and commits `.gitignore` on that phase branch. Its subsequent check of the original base may detect the failure, but the wrong commit already exists.

Two concurrent init processes can also calculate the same missing lines and both append them. The concurrency requirement is marked as a backstop, with no corresponding named test.

**Smallest plan change**

Introduce a project-wide setup/launch exclusion mechanism shared by init and the launch paths that can mutate the checkout. Claim it before gathering init's facts and hold it through the final write. Preserve existing phase-level locking and document lock acquisition order.

Add deterministic, synchronized subprocess tests for competing init calls and init racing a no-worktree start. Verify the branch receiving the commit, exact file bytes, commit count and final configuration.

A second liveness probe alone would leave the same race with a smaller window.

---

#### 6. Warning — Nested ignore rules can make init commit a change that cannot work

**Evidence**

- `56-CONTEXT.md:74–81,85,118–120` — setup is judged by effect on the committed base, and init must check everything before writing.
- `56-12-PLAN.md:67–75` — the scratch repository includes nested `.gitignore` files and tests effective ignore behavior.
- `56-14-PLAN.md:90` — missing rules are appended only to the root `.gitignore`. Their effect is checked again after committing.

**Failing scenario**

The base contains a tracked `.planning/.gitignore` with:

```gitignore
!state.json
```

The scratch check correctly determines that `.planning/state.json` is not ignored. Appending `.planning/state.json` to the root `.gitignore` cannot override the more specific nested rule.

Init creates its commit, discovers that the check still fails, and stops. Repeating init can create further ineffective changes. The proposed generic refusal wording, “nothing was changed,” would also be false.

**Smallest plan change**

Before modifying the primary checkout, apply the proposed root `.gitignore` content to Plan 12's scratch representation and repeat the effective checks. Refuse without writing if the proposed edit cannot satisfy them. Name the conflicting nested rule and leave its repair to the operator.

Add a nested-negation refusal fixture and a control with that negation removed.

Also distinguish a pre-write refusal from a failure after a successful commit in the error text.

---

#### 7. Warning — A cached review base bypasses the deleted-base ancestry safeguard

**Evidence**

- `56-CONTEXT.md:165–170` — D-13.4 requires the review base to stop after deletion and a rebase that removes fork ancestry.
- `56-08-PLAN.md:72–82` — the tests require that refusal, but the implementation explicitly returns `state.review_base` first.
- `crates/devflow-cli/src/review.rs:826–838` — the existing early return bypasses Git entirely.
- `crates/devflow-cli/src/review.rs:1247–1254,1288–1289` — the review runner uses this result and persists it on the first round.
- `crates/devflow-core/src/state.rs:546–552` — the existing review base is fixed for the rest of the run.

**Failing scenario**

Round one records the review base. Before round two, the original base branch is deleted and the phase branch is rebased onto unrelated history.

The proposed `review_base_for` immediately returns the cached ID. It never calls `measure_start`, emits no deleted-base notice and never issues the required refusal. A test that starts with `review_base = None` misses this.

**Smallest plan change**

Separate validation of the run's measurement history from selection of the fixed review baseline.

Preserve the first round's stored baseline where it remains valid. When the recorded branch is gone and a fork commit exists, perform the ancestry check before returning the cached baseline. Refuse if the fork is no longer an ancestor.

Extend both deleted-base review tests with a populated `state.review_base`, including a second-round invocation.

---

#### 8. Warning — Commit measurement still has a deletion race that converts real work to zero

**Evidence**

- `56-01-PLAN.md:147–155` — an existing branch produces `MeasureStart::At` containing its mutable full ref.
- `56-05-PLAN.md:81–85` — the new measurement functions preserve `Some(0)` for invalid ranges.
- `crates/devflow-core/src/agent_result.rs:2757–2766,2776–2786` — the phase branch probe and revision count are separate Git processes. An unsuccessful range returns zero.
- `56-CONTEXT.md:165–170` — D-13.4 specifically calls out the false-zero failure.

**Failing scenario**

`measure_start` sees the stacked base and returns `refs/heads/feature/phase-07`. Another process deletes that branch before `rev-list` runs.

The phase branch has commits and the recorded fork remains its ancestor. Nevertheless, `rev-list` fails and the proposed implementation produces `Some(0)`. The Code verdict can therefore report no work.

All planned deletion tests remove the base before entering `measure_start`. None exercises this interval.

**Smallest plan change**

For the new run-aware measurement path, capture the ID of the selected base while resolving the measurement start, or explicitly retry a failed range after confirming that the base disappeared. Preserve the existing public count functions' compatibility behavior separately.

Add a controlled deletion between successful base selection and counting. Require the actual count and fallback notice, with a rebased variant requiring the refusal.

---

#### 9. Warning — Plan 12 misses an existing exact-key doctor JSON test

**Evidence**

- `56-12-PLAN.md:95,108` — identifies three pinned JSON tests and instructs the executor to update those three.
- `crates/devflow-cli/src/commands.rs:19540,19918–19940` contains a fourth:
  `commands::tests::planning_doc_staleness::doctor_json_body_carries_planning_doc_staleness_as_a_third_key`.
- At `commands.rs:19928–19934` it calls the existing five-argument `doctor_json_body` and asserts `obj.len() == 5`.
- `commands.rs:15583` contains another existing call that must follow the new function signature.

**Failing scenario**

Implement the additive `setup` key and update exactly the three identified tests. The fourth test either fails compilation because the function signature changed, or fails its five-key assertion after the call is repaired.

The named-test chain at `56-12-PLAN.md:111` does not include this test. The full binary suite at line 114 will catch the omission later.

**Smallest plan change**

Add the fourth pinned test to Task 2's read list, explicit updates and named verification chain. Change its expected key count to six, assert the new key, and retain its existing planning-document assertions.

Update every `doctor_json_body` caller as part of the signature change.

---

#### 10. Warning — The proposed wait error fixture exercises `no_run`, not a pre-wait error

**Evidence**

- `56-02-PLAN.md:25,88` — an absent run produces a JSON outcome with `kind: no_run` and exit 1.
- `56-02-PLAN.md:140` — expects a directory with no project to produce stderr text and empty stdout.
- `crates/devflow-cli/src/main.rs:974–983` — the Wait arm passes the result of `project_root` directly to the wait path.
- `crates/devflow-cli/src/main.rs:1043–1049,1073–1076` — a nonexistent path errors, but an existing directory with no project ancestor returns `Ok(start)`.
- `crates/devflow-cli/src/wait.rs:576–590` — absent state and terminal record under normal liveness produce the exit-1 no-run outcome.

**Failing scenario**

Run the new JSON wait command against an existing empty temporary directory, using the hermetic manager fixture.

The directory resolves successfully. Wait begins, finds no run and returns the required JSON `no_run` object. Task 3 expects empty stdout and fails against that correct implementation.

An executor could make the test pass by introducing a new project-discovery refusal, which would expand the behavior change beyond the agreed JSON addition.

**Smallest plan change**

Use a nonexistent project path for the pre-wait error test. Add a separate existing-empty-directory case that expects `no_run`, exit 1 and the complete JSON schema.

Retain the malformed-phase test as the independent clap error control.

---

#### Ordering and verification assessment

I found no direct same-wave file collision in the 18 declared `files_modified` lists. The proposed corrections above should preserve that property. In particular, adding `run_ownership.rs` to Plan 10 does not conflict with Plan 7 because they occupy successive waves.

The concurrency correction needs an explicit dependency adjustment if shared launch coordination is introduced before Plan 15.

The repository's actual full gate is confirmed at `scripts/check.sh:39–43,47–53,78–79,144–148`. The final gate in Plan 17 remains necessary. The `[VALIDATED: bash -n exit 0]` annotations establish shell syntax only. They establish neither test selection nor compilation nor behavior.

#### Required disposition before Code

| Priority | Plans | Required change |
|---|---|---|
| Blocker | 10, 17 | Retain the deleted-base discard refusal unless the operator explicitly changes the decision. |
| Blocker | 10 | Cover the actual stateless cleanup dispatch and branch sweep. |
| Blocker | 09 | Bind fast-forward ancestry checks and conditional updates to the same object IDs. |
| Blocker | 14, 15 | Preserve staged content and make failed-commit retries byte-idempotent. |
| Blocker | 14, 15 | Coordinate initialization with concurrent initialization and launch operations. |
| Warning | 12, 14 | Prove the proposed ignore edit works before committing it. |
| Warning | 08 | Validate deleted-base ancestry even when a review baseline is cached. |
| Warning | 01, 05, 08 | Prevent deletion between measurement selection and counting from producing a false zero. |
| Warning | 12 | Update the omitted pinned doctor JSON test. |
| Warning | 02 | Separate nonexistent-path errors from existing-directory `no_run` outcomes. |

**Recommendation:** Replan before execution. The discard exception is the one issue requiring an operator decision if the proposed destructive behavior is to remain. The other findings can be addressed within the existing decisions and phase scope.


## Appendix B: Antigravity, raw (snapshot path prefix removed)

### Phase 56 Plan Review (Challenge Lens)

**Plans read in full:** [56-01-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-01-PLAN.md) through [56-18-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-18-PLAN.md) (all 18 plans), plus [56-CONTEXT.md](.planning/phases/56-devflow-init-and-run-chaining/56-CONTEXT.md), [56-CONTEXT-REVIEW.md](.planning/phases/56-devflow-init-and-run-chaining/56-CONTEXT-REVIEW.md), [56-RESEARCH.md](.planning/phases/56-devflow-init-and-run-chaining/56-RESEARCH.md), [56-PATTERNS.md](.planning/phases/56-devflow-init-and-run-chaining/56-PATTERNS.md), [56-VALIDATION.md](.planning/phases/56-devflow-init-and-run-chaining/56-VALIDATION.md), [56-RUN-NOTES.md](.planning/phases/56-devflow-init-and-run-chaining/56-RUN-NOTES.md), and [ROADMAP.md](.planning/ROADMAP.md#L1254-L1325).

**Wave / file-conflict check:** No two plans in the same wave edit the same file across Waves 1–10.

---

#### Findings

##### 1. [blocker] Plan 10 Tasks 1 and 3 assume a stateless worktree enters `cleanup_phase_worktree`, which has been untrue since #177

- **Severity:** `blocker`
- **Evidence:**
  - In [commands.rs](crates/devflow-cli/src/commands.rs#L1954-L1988) (`cleanup`), every worktree under `.worktrees/` is dispatched through `recorded_worktree_phase(&states, &wt.path)` ([run_ownership.rs](crates/devflow-cli/src/run_ownership.rs#L195-L204)), which matches only a loaded `State` whose `worktree_path` equals `wt.path`. Any stateless worktree (no `.devflow/state-NN.json`) hits the `None` branch at `commands.rs:1968-1984` and prints `unrecorded_worktree_keep_line` ([run_ownership.rs](crates/devflow-cli/src/run_ownership.rs#L235-L248)). It never calls `cleanup_phase`, `cleanup_phase_worktree`, `cleanup_worktree_holds`, or `discard_base`, and never compares its branch against any base.
  - [56-10-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-10-PLAN.md#L71-L97) Task 1 cites `cleanup_keeps_a_stateless_worktree_on_an_unmerged_branch` ([cleanup_rules_e2e.rs](crates/devflow-cli/tests/cleanup_rules_e2e.rs#L1343), a truly stateless worktree) and specifies `cleanup_names_the_project_base_when_the_state_is_gone`: *"a stateless worktree's line names the project's base it was compared against; with that base gone the line says to recreate it before it names `devflow discard --phase N`"*, while editing only `cleanup_worktree_holds`, `cleanup_finished_state`, and `cleanup_phase_worktree`.
  - [56-10-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-10-PLAN.md#L159-L166) Task 3 repeats this in `the_command_cleanup_names_for_a_stateless_worktree_works_when_the_base_is_gone`: *"cleanup's line for a stateless worktree whose base is gone names `devflow discard --phase N --delete-unmerged-branch <branch>`"*, editing only `cleanup_phase_worktree`.
  - Note: `phase_on_other_base(&case, PhaseId::new(97), None)` in [cleanup_rules_e2e.rs](crates/devflow-cli/tests/cleanup_rules_e2e.rs#L1787-L1819) is *not* stateless — it saves a finished `State` with `base_branch: None`. Meanwhile, the one place `cleanup` actually checks merge state for a phase whose state file is gone — `sweep_recorded_merged_branches` ([run_ownership.rs](crates/devflow-cli/src/run_ownership.rs#L129-L151), driven by the roots registry) — silently skips the branch when `commits_not_in_develop` returns `Err` (`matches!(..., Ok(0))`), printing nothing about the missing base.
- **Concrete failing scenario:** Implementing Plan 10 Tasks 1 and 3 in `cleanup_phase_worktree` / `cleanup_worktree_holds` and creating a stateless worktree (no `state-NN.json`) makes `devflow cleanup` print `keeping worktree ...: no DevFlow run record names it, so cleanup leaves it; run devflow discard --phase N to remove the worktree and its branch` — naming no base, no recreate step, and no `--delete-unmerged-branch`. Both planned tests fail on their own assertions.
- **Smallest plan change:** Rewrite Plan 10 Tasks 1 and 3 to target the actual paths in `cleanup`: (a) a loaded legacy `State` with `base_branch: None` (finished or dead-reservation) in `cleanup_worktree_holds` / `cleanup_finished_state` / `cleanup_phase_worktree`, where "the project's base" applies; (b) state explicitly that truly stateless worktrees take `unrecorded_worktree_keep_line` and perform no base comparison (so `cleanup` does not claim one); and (c) decide whether `sweep_recorded_merged_branches` should emit a notice when the project's base is gone instead of silently skipping.

---

##### 2. [blocker] Plan 10 Task 3 (Jev's auto-answer `18f4564fbe71fbf7`) contradicts D-13.5 and turns `--delete-unmerged-branch` into an unmeasured blind delete

- **Severity:** `blocker`
- **Evidence:**
  - [56-CONTEXT.md](.planning/phases/56-devflow-init-and-run-chaining/56-CONTEXT.md#L171-L176) D-13.5: *"When the recorded base is gone these two **keep today's safeguards**, say that the merge cannot be checked because the base branch no longer exists, and name it."*
  - Today's safeguard in [commands.rs](crates/devflow-cli/src/commands.rs#L3941-L3952) (`discard_items`), pinned by [phase7_cli.rs](crates/devflow-cli/tests/phase7_cli.rs#L3391-L3409) and [OPERATIONS.md](OPERATIONS.md#L59), refuses **unconditionally** when a branch's merge state cannot be read — before `refuse_discard_of_branch` ([commands.rs](crates/devflow-cli/src/commands.rs#L4099-L4121)) ever looks at `--delete-unmerged-branch`. `OPERATIONS.md:59` lists *"A branch with commits not merged into the base, unless `--delete-unmerged-branch` names it"* and *"A branch whose merge state cannot be read"* as two distinct refusal rules.
  - [56-10-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-10-PLAN.md#L150-L166) Task 3 overrides this from an automatic answerer (`18f4564fbe71fbf7`), letting `--delete-unmerged-branch <phase branch>` delete the worktree, state, and branch when `BaseGone` holds — for finished runs too — and prints that exact copy-pasteable `--delete-unmerged-branch <branch>` command inside both `discard`'s refusal and `cleanup`'s keep line.
- **Concrete failing scenario (data loss):** Phase 56 (`feature/phase-56`) was stacked via `--base feature/phase-55`. Phase 55 merges into `develop` and `feature/phase-55` is deleted. Phase 56 holds 12 unmerged commits (and may even have finished Validate). Normally, `--delete-unmerged-branch` requires informed consent after `print_discard_listing` ([commands.rs](crates/devflow-cli/src/commands.rs#L4044-L4051)) displays `branch feature/phase-56 (12 commits not merged into develop)`. Under Plan 10 Task 3, the listing shows no commit count at all (neither against `develop` nor against `base_fork_commit`), and the refusal prints `devflow discard --phase 56 --delete-unmerged-branch feature/phase-56` as the way on. An operator or agent who thinks the stacked phase was merged along with `feature/phase-55` copies the printed command and permanently deletes 12 unmerged commits (and for a finished run, drops its Jev recalibration results behind a stderr warning).
- **Smallest plan change:** Drop Plan 10 Task 3 so `discard` keeps today's unconditional refusal when the merge cannot be checked and points only to recreating the base (`git branch <base> <commit>`), matching D-13.5. If the operator explicitly decides before Code to allow `--delete-unmerged-branch` on `BaseGone`, gate Task 3 on operator approval, print the commit count beyond the project's base (or `base_fork_commit`) in `print_discard_listing` so deletion is never blind, and do not print `--delete-unmerged-branch` in `cleanup`'s keep line.

---

##### 3. [blocker] `devflow init` (Plans 14 and 15) never validates `.planning/config.json` with `setup::base_config`, violating D-09 and trapping the operator in a loop

- **Severity:** `blocker`
- **Evidence:**
  - [56-CONTEXT.md](.planning/phases/56-devflow-init-and-run-chaining/56-CONTEXT.md#L107-L122) D-09: check 1 requires that the resolved base's tip holds *"a `.planning/config.json` that parses as a JSON object"*, and states *"`init` and `doctor` use the same check functions, and D-04, D-05 and D-07 refuse every case `init` cannot fix, so a successful `init` is followed by a setup section with no failed check."*
  - [56-14-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-14-PLAN.md#L121) Task 2 checks only `cat-file -e <full ref>:.planning/config.json` (file existence). Neither Plan 14 nor Plan 15 ever calls `setup::base_config` or refuses an unparsable or non-object `.planning/config.json`.
  - [56-15-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-15-PLAN.md#L116) Task 2 defines `"Already set up"` as *"needs both facts: no missing line on the base's tree and the key set to the chosen base"*, also omitting `base_config == BaseConfig::Object` and `tracked_derived_files.is_empty()`.
- **Concrete failing scenario:** A repository on `develop` has `.planning/config.json` containing `[]` or malformed JSON `{`. `cat-file -e refs/heads/develop:.planning/config.json` exits 0. `devflow init` commits `.gitignore`, writes `base_branch = "develop"` into `devflow.toml`, and exits 0. Immediately afterward, `devflow doctor` reports a `Problem` in check 1 and `devflow start --mode auto` refuses with D-10's message telling the user to run `devflow init` — while running `devflow init` again prints `"already set up"` and exits 0.
- **Smallest plan change:** In Plan 14 Task 2, call `setup::base_config(root, &Revision::local_branch(base))` before any write and before the `"already set up"` return, refusing `Missing`, `Unparsable`, `NotAnObject`, or `Err` with `setup::base_config_problem`. In Plan 15 Task 2, ensure both `base_config` and `tracked_derived_files` are checked ahead of `"already set up"`. Add an `init_e2e` test with `.planning/config.json` set to `[]` and `{bad`, asserting refusal and an unchanged snapshot.

---

##### 4. [blocker] Plan 14 Task 1 and Plan 15 Task 2 duplicate every added `.gitignore` line on retry after a failed commit

- **Severity:** `blocker`
- **Evidence:**
  - [56-14-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-14-PLAN.md#L90) Task 1: *"append the lines `missing_ignore_lines` reports for the base's tree to `.gitignore`, keeping its bytes and adding a final newline first when it has none. Commit with `GitFlow::commit_path(".gitignore", "chore: ignore DevFlow and GSD run files")`."*
  - `GitFlow::commit_path` ([git.rs](crates/devflow-core/src/git.rs#L401-L421)) runs `git add .gitignore` first, then `git commit -m ... -- .gitignore`.
  - [56-15-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-15-PLAN.md#L114) Task 2 allows a retry when on-disk `.gitignore` (staged or unstaged) already contains the lines `init` would add.
  - Because `missing_ignore_lines` inspects `HEAD` (the base's committed tree, unchanged by the failed commit), it returns the exact same missing lines on the second run.
- **Concrete failing scenario:** A rejecting pre-commit hook aborts the first `devflow init` after the 5 lines are appended to `.gitignore` and staged. The operator removes the hook and reruns `devflow init`. `missing_ignore_lines` inspects `HEAD` and returns all 5 lines again; the retry check accepts the staged `.gitignore`; Plan 14's write step **appends the same 5 lines a second time** to on-disk `.gitignore` and commits 10 lines (every added rule duplicated). Plan 15 Task 2's test `a_rejecting_hook_then_a_second_init_ends_set_up` ([56-15-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-15-PLAN.md#L105)) only checks commit count and exit 0, so it passes on the duplicated `.gitignore`.
- **Smallest plan change:** In Plan 14 Task 1, compute the target `.gitignore` bytes from the **base's committed `.gitignore`** (`git show refs/heads/<base>:.gitignore`, or empty if absent) plus `missing_ignore_lines`, and write that exact target (or skip writing if on-disk `.gitignore` already equals it) instead of appending to the working-tree file. In Plan 15 Task 2's `a_rejecting_hook_then_a_second_init_ends_set_up`, assert each added line appears exactly once in `.gitignore`.

---

##### 5. [blocker] Plan 11 breaks an unmentioned exact-equality e2e test, misuses `repo_snapshot` for real starts, and pollutes non-git directories with `.devflow/`

- **Severity:** `blocker`
- **Evidence:**
  - [start_refusals_e2e.rs](crates/devflow-cli/tests/start_refusals_e2e.rs#L1178-L1208) (`dry_run_with_reviews_names_the_reviews_check_as_not_checked`) asserts **`assert_eq!`** against the exact string returned by `dry_run_not_checked_line` ([commands.rs](crates/devflow-cli/src/commands.rs#L968-L979)). [56-11-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-11-PLAN.md#L73-L95) Task 1 changes `dry_run_not_checked_line`, checks only `a_dry_run_names_every_check_it_skipped`, and never mentions updating `dry_run_with_reviews_names_the_reviews_check_as_not_checked` — causing Plan 11 Task 3's `cargo nextest run -p devflow` to fail.
  - [56-11-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-11-PLAN.md#L73-L95) Task 1 points to `repo_snapshot` ([start_refusals_e2e.rs](crates/devflow-cli/tests/start_refusals_e2e.rs#L661-L664)) to verify an unchanged snapshot on all six refusals (three bases × real and dry). `repo_snapshot` walks **every file under `.devflow/`**. On a real `start`, `claim_foreground_holder` ([commands.rs](crates/devflow-cli/src/commands.rs#L593), [commands.rs](crates/devflow-cli/src/commands.rs#L7394-L7419)) runs *before* `start_reserved` (`commands.rs:609`) and `resolve_start_base` (`commands.rs:1206`), creating `.devflow/`, `.devflow/.gitignore`, `.devflow/.holder-NN`, and `.devflow/.state-NN.lock`; `abandon_reservation` ([pipeline_launch.rs](crates/devflow-cli/src/pipeline_launch.rs#L1948-L1956)) removes only `state-NN.json`.
  - For the same reason, placing `setup::is_work_tree` inside `resolve_start_base` ([56-11-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-11-PLAN.md#L119) Task 2) means a real `devflow start --phase 1 /tmp/not-a-repo` creates `.devflow/`, `.devflow/.gitignore`, `.devflow/.holder-01`, and `.devflow/.state-01.lock` inside an arbitrary non-git directory before refusing it as "not a git work tree".
- **Concrete failing scenario:** (1) Plan 11 Task 3's full CLI suite fails on `dry_run_with_reviews_names_the_reviews_check_as_not_checked`. (2) Using `repo_snapshot` on the real-start arms of `start_auto_refuses_a_base_without_a_usable_config` fails because `.devflow/.holder-12` and `.devflow/.state-12.lock` exist afterward. (3) Running `devflow start --phase 1 /tmp/plain-dir` leaves a `.devflow/` directory behind in `/tmp/plain-dir`.
- **Smallest plan change:** In Plan 11 Task 1, update `dry_run_with_reviews_names_the_reviews_check_as_not_checked` alongside `dry_run_not_checked_line` (and include it in Task 1's `<verify>`), and assert `repo_snapshot` on dry runs while asserting unchanged refs, no worktree, and no `state-NN.json` on real starts. In Plan 11 Task 2, check `setup::is_work_tree` before `claim_foreground_holder` (in `start_with_review` and `start_dry_run`) so a non-git directory is refused before `.devflow/` is created.

---

##### 6. [warning] Plan 15 Task 1 omits D-07's condition on the "base not checked out" refusal and leaves the allowed topic-branch case untested

- **Severity:** `warning`
- **Evidence:**
  - [56-CONTEXT.md](.planning/phases/56-devflow-init-and-run-chaining/56-CONTEXT.md#L88-L90) D-07: refuse when *"the base's committed tree **needs `init`'s `.gitignore` commit** and the base is not the checked-out branch, naming `git switch <base>`"*.
  - [56-15-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-15-PLAN.md#L73-L84) Task 1 lists `init_refuses_when_the_base_is_not_checked_out` without specifying in `<action>` that this refusal applies only when `!missing_ignore_lines.is_empty()`, and neither Plan 14 nor Plan 15 tests running `devflow init` while checked out on a topic branch when the base already has all ignore lines.
- **Concrete failing scenario:** A second clone (D-06) checks out a topic branch from a `develop` that already has `init`'s `.gitignore` commit and runs `devflow init` solely to write its local `devflow.toml`. An unconditional `current_branch != base` check wrongly refuses and forces a branch switch when no commit is needed.
- **Smallest plan change:** State explicitly in Plan 15 Task 1 `<action>` that `current_branch != base` refuses only when `!missing_ignore_lines.is_empty()`, and add a test case in `init_e2e.rs` proving `devflow init` on a topic branch succeeds (writing only `devflow.toml`, zero commits) when the base already has the ignore rules.

---

##### 7. [warning] Plan 02 Task 3's pre-wait error test ("a directory with no project") contradicts `project_root()` and Plan 02's own `no_run` contract

- **Severity:** `warning`
- **Evidence:**
  - [main.rs](crates/devflow-cli/src/main.rs#L1043-L1077) (`project_root`) returns `Err` only when `!project.exists()` (or `canonicalize` fails). For an existing directory with no `.git` and no `.devflow`, it walks to `/` and returns `Ok(start)` (`main.rs:1074`).
  - [56-02-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-02-PLAN.md#L25) requires: *"a phase with no run gives kind `no_run` and exit 1, not an empty output"*.
  - [56-02-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-02-PLAN.md#L140) Task 3 specifies `wait_json_errors_before_the_wait_leave_stdout_empty`: *"a bad phase argument and a directory with no project give text on stderr, nothing on stdout."*
- **Concrete failing scenario:** Passing an existing empty `TempDir` ("a directory with no project") to `devflow wait --phase 7 --json` succeeds in `project_root()`, runs `wait`, and prints `{"kind":"no_run",...}` on stdout — failing the test. Conversely, changing `wait` or `project_root()` to error on directories without `.git`/`.devflow` would break `no_run` on non-git directories.
- **Smallest plan change:** Change Plan 02 Task 3 `<behavior>` from *"a directory with no project"* to *"a project path that does not exist"* (triggering `main.rs:1044-1049`) or `--for 0`.

---

##### 8. [warning] Plan 04 Task 2's 450-character display-bound check and `FailureCap` review rows conflict with `validate_gate_context` and `step_phrase`

- **Severity:** `warning`
- **Evidence:**
  - `validate_gate_context` ([pipeline_outcomes.rs](crates/devflow-cli/src/pipeline_outcomes.rs#L2238-L2346)) prepends `way_on_sentence_for` ([pipeline_outcomes.rs](crates/devflow-cli/src/pipeline_outcomes.rs#L1467-L1522)) before `"Validation has failed N time(s) for this phase (M in the current consecutive streak) — human review needed. The validate agent reported fail. "` (142 chars) and only *then* appends `"GSD verification: ..."`. On `DisagreementOverHumanNeeded`, `way_on_sentence_for` also appends the 99-char `; signoff with a note: ...` clause — so even with today's 178-char `VERIFICATION_APPROVE_RULE`, `"GSD verification:"` starts past character 520, already exceeding `GATE_CONTEXT_DISPLAY_CHARS` (450). [56-04-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-04-PLAN.md#L30) and [line 122](.planning/phases/56-devflow-init-and-run-chaining/56-04-PLAN.md#L122) require *"for the longest clause, the GSD status cause begins before character 450"* without clarifying whether that measures the start of `cause` (right after `way_on_sentence`) or the `"GSD verification:"` substring inside `validate_gate_context`.
  - [56-04-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-04-PLAN.md#L94) Task 1 builds the approve clause from `step_phrase(&next_step(Trigger::Approve(evidence)))` and forbids changing `step_phrase` ([line 141](.planning/phases/56-devflow-init-and-run-chaining/56-04-PLAN.md#L141)), while Task 2 ([lines 120, 128](.planning/phases/56-devflow-init-and-run-chaining/56-04-PLAN.md#L120-L128)) extends it to `FailureCap` over `passed` with `BlockingAtCap` and `ReviewerChanged` (`review_gate_context` is skipped at `pipeline_outcomes.rs:2474`). In `review_row` ([pipeline_outcomes.rs](crates/devflow-cli/src/pipeline_outcomes.rs#L1062-L1069)) and `step_phrase` ([pipeline_outcomes.rs](crates/devflow-cli/src/pipeline_outcomes.rs#L1376-L1399)), `BlockingAtCap` maps to `Step::Finish(_)` → `"finishes the run"` (omitting *"overriding the findings"* from [56-RESEARCH.md](.planning/phases/56-devflow-init-and-run-chaining/56-RESEARCH.md#L902)) and `ReviewerChanged` maps to `Step::Review { acknowledge }` → `"runs the external review round ..."` (omitting *"with the changed files acknowledged"* from `56-RESEARCH.md:904`).
- **Concrete failing scenario:** A test asserting `"GSD verification:"` starts before char 450 on `DisagreementOverHumanNeeded` or `FailureCap` fails on correct code; and a `FailureCap` gate over `BlockingAtCap` or `ReviewerChanged` either hides the override/acknowledgment semantics or mismatches hand-written expectations derived from the research table.
- **Smallest plan change:** In Plan 04 Task 2, (a) define the 450-char test against the start of `cause` (right after `way_on_sentence`, or pin the approve-clause length itself ≤ ~180 chars), and (b) explicitly append the override / changed-files acknowledgment qualifiers in the clause builder for `ReviewFact::BlockingAtCap` and `ReviewFact::ReviewerChanged` without modifying `step_phrase`.

---

##### 9. [warning] Plan 14 Task 1's `.devflow/` temp file fails with `ENOENT` on fresh repos, and Plan 14 Task 3's property test is not isolated from host `DEVFLOW_BASE_BRANCH`

- **Severity:** `warning`
- **Evidence:**
  - [56-14-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-14-PLAN.md#L90) Task 1: *"Then write devflow.toml last, through a temp file in `.devflow/` and a rename."* In `#261`'s target scenario (a new GSD project right after `/gsd-new-project` and `git switch -c develop main`), `.devflow/` does not exist yet; the analog `write_stop_intent` ([stop_record.rs](crates/devflow-cli/src/stop_record.rs#L535-L560)) calls `File::create(&temp)` without creating parent directories.
  - [56-14-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-14-PLAN.md#L143) Task 3 runs `an_inserted_base_branch_reads_back_and_comes_out_clean` against public `config::base_branch` ([config.rs](crates/devflow-core/src/config.rs#L354-L356)), which reads `DEVFLOW_BASE_BRANCH` from the process environment ([56-PATTERNS.md](.planning/phases/56-devflow-init-and-run-chaining/56-PATTERNS.md#L20) fact 7), without instructing the test to clear or isolate `DEVFLOW_BASE_BRANCH` (e.g. via `run_hermetic_test_in_child`).
- **Concrete failing scenario:** (1) On a fresh repo without `.devflow/`, `File::create(root.join(".devflow/..."))` fails with `ENOENT` right after `.gitignore` has already been committed. (2) Running `cargo nextest run` or `scripts/check.sh all` from a shell with `DEVFLOW_BASE_BRANCH=workspace/foo` exported fails `an_inserted_base_branch_reads_back_and_comes_out_clean` on the first generated branch name `!= "workspace/foo"`.
- **Smallest plan change:** In Plan 14 Task 1, state explicitly to create `.devflow/` (`create_dir_all` — or `ensure_devflow_dir` — and optionally remove `.devflow/` if empty when `init` created it, or keep it since `.gitignore` now ignores `.devflow/`) before creating the temp file. In Plan 14 Task 3, run the property test through a hermetic child with `DEVFLOW_BASE_BRANCH` removed (matching `run_hermetic_test_in_child` in `commands.rs` / `pipeline_outcomes.rs`).

---

##### 10. [note] Missed existing call/test sites and edge details in Plans 06 and 12

- **Severity:** `note`
- **Evidence:**
  - **Plan 06 Task 1 (`--base develop` suppresses the start note):** [commands.rs](crates/devflow-cli/src/commands.rs#L1218) guards the base note with `if base != DEVELOP`. [56-06-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-06-PLAN.md#L28) states *"the start note says the run forks from the base and is measured against it, and names `--base` as the source when it was used"*, but Task 1 never instructs changing the `if base != DEVELOP` guard. When `devflow.toml` sets `base_branch = "workspace/example"` and the operator passes `--base develop`, no note is printed.
  - **Plan 12 Task 2 (fourth pinned `doctor_json_body` test):** [56-12-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-12-PLAN.md#L108) says *"Update the three pinned JSON tests for the new key only"*, omitting a fourth `assert_eq!(obj.len(), 5, ...)` test in the same file: `doctor_json_body_carries_planning_doc_staleness_as_a_third_key` ([commands.rs](crates/devflow-cli/src/commands.rs#L19918-L19935)), plus `doctor_json_body` at `commands.rs:15583` and `doctor_text` at `commands.rs:20034, 20159, 20178`.
  - **Plan 12 Task 1 (`.gitignore` fan-out in scratch repo):** [56-12-PLAN.md](.planning/phases/56-devflow-init-and-run-chaining/56-12-PLAN.md#L73) says *"writes the base's committed `.gitignore` files (nested ones under `.planning/` included)"*. Only four paths in the tree can affect `SETUP_IGNORE_LINES`'s five probes (`.gitignore`, `.planning/.gitignore`, `.worktrees/.gitignore`, `.devflow/.gitignore`). Extracting every `.gitignore` in a large monorepo spawns unnecessary `git show` subprocesses on every `doctor` and `init` call; checking only those four blob paths (and skipping or reporting non-blob/symlink entries) avoids both cost and symlink pitfalls.
- **Concrete failing scenario:** `--base develop` overriding a configured planning branch prints no source note; Plan 12 Task 2's full CLI unit test run fails on `doctor_json_body_carries_planning_doc_staleness_as_a_third_key`; a monorepo with hundreds of nested `.gitignore` files slows down `doctor` and `init`.
- **Smallest plan change:** In Plan 06 Task 1, widen the note guard to `if base != DEVELOP || resolved_base.source == StartBaseSource::Flag`. In Plan 12 Task 1, limit scratch-repo `.gitignore` extraction to `.gitignore`, `.planning/.gitignore`, `.worktrees/.gitignore`, and `.devflow/.gitignore` (blobs only). In Plan 12 Task 2, add `doctor_json_body_carries_planning_doc_staleness_as_a_third_key` and the other `doctor_json_body`/`doctor_text` callers to `<read_first>` and `<action>`.

