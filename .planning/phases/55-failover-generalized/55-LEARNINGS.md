---
phase: 55
phase_name: "failover-generalized"
project: "DevFlow"
generated: "2026-12-18T02:04:28Z"
counts:
  decisions: 11
  lessons: 10
  patterns: 9
  surprises: 9
missing_artifacts: []
---

# Phase 55 Learnings: failover-generalized

## Decisions

### The rotation is the ordered list after the starting agent, walked once with no wrap-around
`--fallback-agent` became repeatable (order given = rotation order) and `devflow.toml` gained `fallback_agents = [...]`; the flag wins when given, and there is no environment variable. An armed rotation is walked once, in order; an agent appears in it at most once. A list that includes the starting agent was rejected because it can contradict `--agent`.

**Rationale:** Keeps the start on `--agent`, keeps Phase 51's R-3 precedence, and makes every hop traceable to an operator-listed member (the UAT "never handed to an agent the operator did not list" prohibition passed on this).
**Source:** 55-CONTEXT.md (D-01, D-02); 55-UAT.md (test 3)

### The old `fallback_agent` key is refused by name, and the scalar `pub` items are deprecated rather than removed
A `devflow.toml` still carrying `fallback_agent` refuses `start` with a one-line rename message. In `devflow-core` the scalar `State.fallback_agent`, `State.fallback_consumed` and `config::fallback_agent` stay public with `#[deprecated]`, and `#[allow(deprecated)]` appears only at `State::new` and the two tests that pin the old surface.

**Rationale:** Unknown keys are otherwise ignored, so a silently dropped fallback would break the loader's fail-hard rule; `devflow-core` is published, so removal would be a semver break (semver-checks `--release-type minor`: 208 pass).
**Source:** 55-CONTEXT.md (D-01); 55-05-SUMMARY.md; 55-12-SUMMARY.md

### The run's own agent in the `fallback_agents` config key is skipped with a note, not refused (operator amendment to D-02)
After the code review found that `fallback_agents = ["codex"]` with `--agent codex` refused `start` (and the main checkout's `devflow.toml` had carried that key since 4cca8c0), the operator relaxed D-02 for the config key only. An explicit `--fallback-agent` naming the run's agent is still refused.

**Rationale:** The refusal would bite as soon as the Phase 55 binary was installed; an explicit flag is a deliberate operator statement, a standing config key is not.
**Source:** 55-POST-REVIEW-FIXES.md (operator decision 1, item 5); 55-RUN-NOTES.md (Post-review fixes)

### `resume --agent X` with X still unused in the rotation is allowed and drops X from the remaining rotation
Answered by the operator through `devflow_ask` during Plan; it amends D-02, which had refused a rotation member equal to the run's agent at `resume`.

**Rationale:** Operator decision at plan time; it lets the operator jump ahead in the rotation without re-arming it.
**Source:** 55-RUN-NOTES.md (Questions asked through devflow_ask)

### An exhausted rotation ends at Phase 52's gate unchanged; a utilization-exhausted rotation ends at a plain gate with no timer
The denial case names the reset time and resume command of the last agent denied, with one automatic relaunch per run (#547 left open). A rotation exhausted by utilization has no denial and no reset time, so it ends at a plain blocking gate; at a resume, every member refused refuses the resume with nothing written.

**Rationale:** "Nothing is guessed" (52-CONTEXT); relaunching on whichever member resets first would need every member's reset time tracked.
**Source:** 55-CONTEXT.md (D-06); 55-RUN-NOTES.md; 55-11-SUMMARY.md

### Utilization routing is off by default and keyed on the stage actually launching
`rotate_at_utilization` must be in `0 < x < 1` (nan/inf refused via `is_finite`). The predicate takes the highest utilization over the top-level field and every `unifiedWindows.*` window of the last top-level `rate_limit_event`. It routes only at a transition, a loop-back, or a resume whose `resume_advance` is `Some` with no `--agent` (55-14 widened this to a resume after a loop-back pause); a same-stage resume never routes. `utilization_trigger` returns `None` unless the run is on Claude.

**Rationale:** Never mid-stage (ROADMAP criterion 2), and a capture another agent left must never route (T-55-24).
**Source:** 55-CONTEXT.md (D-08); 55-09-SUMMARY.md; 55-11-SUMMARY.md; 55-14-SUMMARY.md

### Codex quota is classified from a prefix of the final top-level `turn.failed` `error.message` only
Matches "usage limit", "out of credits", "Quota exceeded" and the retry-exhausted 429 render; a mid-sentence mention, agent-authored item text, or an earlier `error` event stays `Failed`. The single-document classifier reads top-level fields only, and the recursive `json_scan` helpers were removed (#272).

**Rationale:** Before this, any Codex `turn.failed` became `Failed`, so a Codex 429 took the failure gate and a hop could never leave Codex (D-07b). The prefixes come from codex-cli source, not a live denial, so they were filed as unverified (#587).
**Source:** 55-03-SUMMARY.md; 55-CONTEXT.md (D-07b, D-15); 55-POST-REVIEW-FIXES.md (deferred items)

### Archive only the first non-`allowed`, non-`allowed_warning` denial event per capture
The first top-level denial in each stream capture is written verbatim under `.devflow/history/` where pruning cannot delete it; a missing capture returns `Ok(None)`; a failure is a warning, never a stage failure.

**Rationale:** Real Claude streams emit `allowed_warning` on every turn past 75% utilization, which would otherwise archive a warning and never the denial; this narrows FAIL-05's "non-allowed" wording (operator 2026-12-14).
**Source:** 55-CONTEXT.md (D-13); 55-07-SUMMARY.md

### No new `GateKind` variant for the utilization gate; neutral usage-limit wording instead
The utilization-exhausted gate is opened as `GateKind::RateLimit`; `wait` and `status` use neutral wording that fits both a rate limit and a utilization stop, with exit code unchanged. The gate later got its own opening line, and its wording was shortened so both resume commands and approve/reject/abort fit the 450-character display.

**Rationale:** `GateKind` is a `pub enum` in published `devflow-core`.
**Source:** 55-POST-REVIEW-FIXES.md (operator decision 2, Round-11 item 3); 55-12-SUMMARY.md

### The post-review fixes ran by hand on `feature/phase-55` as a recorded dogfooding exception
The run was finished (`state-55.json` `finished: true`) and `devflow resume` refuses a finished phase; a Phase 55.1 run was declined as a full plan-and-validate cycle for a review-fix batch. The same exception covered the round-11 batch and the #592 fix.

**Rationale:** Operator decision 3; the CLAUDE.md dogfooding rule requires such an exception to be named in the run notes.
**Source:** 55-POST-REVIEW-FIXES.md (operator decision 3); 55-RUN-NOTES.md (Post-review fixes)

### A stop rule ends the re-review loop: after one round on a batch, fix only regressions that batch causes
Approved for the round-11 batch: one commit, one external re-review round, then file everything that is not a regression of that commit (#592-#597; the infra double count went to #591). When classifying by line shape kept opening new edges in the #592 fix, the general fix (read each capture by the launched agent) was filed as #598 instead of being patched again.

**Rationale:** Eleven rounds had already run; findings on the wider delta were scope growth, not regressions.
**Source:** 55-POST-REVIEW-FIXES.md (Round-11 follow-up batch, #592); 55-RUN-NOTES.md; 55-REVIEW-DISPOSITION.md

---

## Lessons

### Review-driven fixes regress, and only the next external round catches it
Rounds 5 and 9 each found a regression in an earlier fix; round 12 found one in the round-11 batch (45e77b1, fixed in 7e3b0bb); and in the #592 fix "two of my fixes regressed and the next round caught each" over rounds 13-16. Every one of those commits had passed `scripts/check.sh all` and had a red check.

**Context:** The gate and the red checks prove the targeted behaviour, not the absence of a new edge. A fix delta needs its own review; 7e3b0bb and the final docs commit were recorded as not externally reviewed.
**Source:** 55-VERIFICATION.md (Post-review fixes); 55-RUN-NOTES.md; 55-POST-REVIEW-FIXES.md

### Classifying capture lines by their shape is fragile
The torn-JSON defect (a torn `{"type":"item.completed",...try again at 17:00 when` line read as prose and returned `RateLimited`), the idle check unable to see a Codex denial, and the #592 mixed-capture fixes all came from deciding what a line is by how it looks. Each shape rule opened a new edge, so the general fix (classify by the agent that was launched) was filed as #598.

**Context:** The torn-line scan predates Phase 55; the operator chose to fix it in the batch.
**Source:** 55-POST-REVIEW-FIXES.md (Reproduced before this handoff; #592); 55-RUN-NOTES.md

### A green verification with 15/15 truths still left real defects for the external code review
The verifier passed 15/15 with failing controls, yet the external review at 6611128 found that `prepare_loop_back_to_code` cleared the handoff note on a Code→Code loop-back (FAIL-03), the idle check could not see a Codex denial, the config key refused the user's own `devflow.toml`, and a failed same-agent resume lost the canary.

**Context:** Each was reproduced with a throwaway failing test before the handoff; most others were sized by reading.
**Source:** 55-VERIFICATION.md; 55-POST-REVIEW-FIXES.md (Reproduced; fix list A)

### A planned control can be unable to fail
55-02's lock-held control held the lock for 900 ms against a 1.3 s bound, so a blocking close would still pass; it was raised to 3 s and then failed on timing. Review item 15 found `a_complete_denial_held_by_an_escaped_process_is_rate_limited` wrote the denial twice (removing the line under test still passed) and `every_driver_health_returns_within_the_probe_bound` discarded `health()`'s result.

**Context:** A control is only evidence once it has been seen failing for the intended reason.
**Source:** 55-02-SUMMARY.md (Deviation 1); 55-POST-REVIEW-FIXES.md (item 15)

### A test that passes at HEAD cannot be RED evidence; run it against the pre-GREEN file
55-10 Task 2's e2e test would have passed because Task 1's GREEN already built the behaviour, so RED was run once with `pipeline_launch.rs` from ebb7bed and the file restored by sha256. 55-08 Task 3 passed on first run for the same reason, and its failing controls were planted mutations.

**Context:** Later plans in a wave often find the behaviour already built by earlier ones.
**Source:** 55-10-SUMMARY.md (Deviation 2); 55-08-SUMMARY.md (Deviation 4)

### Wording placed before the commands in a gate context can be cut by the display limit
55-08's planned far exhausted-rotation lead put variable-length spent/refused lists ahead of the stop and resume commands and overflowed the 450-character cut at Validate with the longest phase id. The round-11 review found the #575 answers falling past the same limit (501 characters with two refused members).

**Context:** Fixed lead words and commands first, lists after; the test asserts all answers appear in the bounded output.
**Source:** 55-08-SUMMARY.md; 55-POST-REVIEW-FIXES.md (Round-11 item 3)

### Missing-RED gates are path-based and cannot see Rust inline tests
55-03's RED commits touched only `src/agent_result.rs` (inline `#[cfg(test)]`), which the path-based RED gate does not count; the deviation was accepted by the operator through `devflow_ask` (gsd-core #4379).

**Context:** Any Rust plan whose tests live in the module will trip this.
**Source:** TDD-DEVIATIONS.md; 55-03-SUMMARY.md

### A new `pub State` field breaks whole-state equality tests the plan did not list
55-06's `handoff_note` broke `resume_with_agent_preserves_every_state_field_except_agent`, which the plan's list of affected tests missed; the first suite run stopped after 713 of 1141 tests.

**Context:** Account for every new handoff-written field in that test; run with `--no-fail-fast`.
**Source:** 55-06-SUMMARY.md

### Changing a call signature can break a source-pin test elsewhere
55-02 changed `close_shared_capture(&capture, wait)` to take `&pending`, which broke `architecture_wording::architecture_states_the_stream_reader_drain_bound`; it surfaced only in 55-12's full run (#573).

**Context:** Literal source pins in `tests/` are not in any plan's `files_modified`.
**Source:** 55-12-SUMMARY.md (Deviation 1)

### Swapping `.output()` for a spawn-with-timeout changes stdin
Moving pi and hermes health probes to `spawn_with_timeout` would have switched their stdin from null to inherited, letting a probe block on the supervisor's terminal; both now pass `Stdio::null()` explicitly.

**Context:** Only OpenCode had a bounded probe before #287; no rule required it for every driver.
**Source:** 55-04-SUMMARY.md

---

## Patterns

### Failing test first, with a control, for every review-driven fix
Each fix gets a named test run as `cargo nextest run ... --no-tests=fail -E 'test(=path)'`, saved failing before the fix, plus a control; outputs kept under `.planning/reviews/2026-12-17-phase-55-fixes/red-checks/`.

**When to use:** Any behaviour fix from a review, especially when the fix will itself be re-reviewed.
**Source:** 55-POST-REVIEW-FIXES.md (The fix list); 55-VERIFICATION.md (Post-review fixes)

### Failing controls by temporary mutation
Weaken or force the guard (e.g. `paused_at_a_loop_back_to_code` forced `false`, the emit guard forced off), run the named control, confirm it fails for the intended reason, restore from a scratch copy and check `git diff` is clean.

**When to use:** Proving a guard or prohibition test can fail.
**Source:** 55-14-SUMMARY.md; 55-VERIFICATION.md (truths 2, 9); 55-10-SUMMARY.md

### Pair every absence assertion with a positive control in the same test
`a_first_launch_carries_no_handoff_block` also launches a noted run and asserts the block appears (after the override block), so the absence check can fail.

**When to use:** Any "X does not appear" test.
**Source:** 55-06-SUMMARY.md

### Every handoff reason reuses one substitution and one commit
`hand_off_agent` serves failover, utilization and `resume --agent`; the target's removal from `fallback_agents` comes for free, and a resume's advance, re-arm, spend and switch go in one state commit (`HandoffExtras.advance`).

**When to use:** Adding any new reason to move a run between agents.
**Source:** 55-01-SUMMARY.md; 55-11-SUMMARY.md; 55-POST-REVIEW-FIXES.md (#569)

### Telemetry readers take `now_epoch` as a parameter
Stage-boundary utilization readers receive the current time so expired `resetsAt` windows are handled deterministically in tests.

**When to use:** Any reader whose answer depends on wall-clock time.
**Source:** 55-09-SUMMARY.md

### Fixture field-set check against a live line
Compare `rate_limit_info` keys, `unifiedWindows` names and per-window keys against a committed live event, flipping only `status`; the error names every missing and extra key.

**When to use:** Synthetic fixtures standing in for a live payload no one has captured.
**Source:** 55-07-SUMMARY.md; 55-CONTEXT.md (D-14)

### Pin a renamed key on the new name with a planted control
When the old name is a substring of the new one (`fallback_agent` / `fallback_agents`, `utilization` / `rotate_at_utilization`), pin docs on the distinctive form and show the old name alone fails.

**When to use:** doc_check pins after a rename.
**Source:** 55-12-SUMMARY.md

### A retired config key is refused by name, never ignored
One-line rename message; every hint and help text updated so nothing points at the refused key.

**When to use:** Renaming any `devflow.toml` key.
**Source:** 55-05-SUMMARY.md

### Every driver health probe goes through `spawn_with_timeout`
`every_driver_health_returns_within_the_probe_bound` fails if a new driver's `health` spawns without a deadline; the timeout error is built by one private helper so drivers cannot drift.

**When to use:** Adding or changing an agent driver.
**Source:** 55-04-SUMMARY.md

---

## Surprises

### Re-review took 16 external rounds after the code review
Rounds 1-11 on the first fix batch, round 12 on the round-11 batch, and rounds 13-16 on #592, with codex and Antigravity throughout and pi when not blocked by DeepSeek peak hours.

**Impact:** Post-review work ran 2026-12-16 to 2026-12-17 before close-out; the operator-approved stop rule and the #598 filing were the response.
**Source:** 55-RUN-NOTES.md; 55-VERIFICATION.md; 55-REVIEW-DISPOSITION.md

### The main checkout's own config would have broken `start` on install
`fallback_agents = ["codex"]` had been in the main `devflow.toml` since 4cca8c0; with `--agent codex` the phase-55 build refused it.

**Impact:** Led to the operator's D-02 amendment for the config key.
**Source:** 55-POST-REVIEW-FIXES.md (Reproduced, item 5)

### #548 needed no code change
CONTEXT treated it as a stop-path ordering change; `wait_owned_agent`'s group SIGKILL already ran before the bounded stdout wait, and the test passed on the unchanged ordering.

**Impact:** One folded issue closed by test only.
**Source:** 55-02-SUMMARY.md; 55-CONTEXT.md (D-15)

### No real denial occurred during the phase
D-14 planned to add a real archived denial as a fixture if one appeared; none did, so fixtures remain synthetic against the live field set, and the Codex quota prefixes remain unverified against a live sample (#587).

**Impact:** FAIL-05 and D-07b rest on synthetic evidence.
**Source:** 55-12-SUMMARY.md; 55-POST-REVIEW-FIXES.md (deferred)

### The #433 mutants timing could not run in Code
A native macOS baseline cannot pass (a devflow-core test reads `/proc/self/stat` ungated) and the Mac's pinned toolchain had no `cargo`; #433 was moved out of 55-13 to the diff review in a Linux container.

**Impact:** 55-13 shrank to #434 only; a gate that could not measure would have stopped Code.
**Source:** 55-RUN-NOTES.md (#433 moved to the diff review)

### Hook guards read commit-message and heredoc text as commands
bash-command-guard refused a `git commit` heredoc whose body line began `cargo mutants` (agent-hooks#18), a heredoc whose Python body contained `git commit` strings (55-08), and a commit whose message named the DeepSeek provider during peak hours, which voided a review round.

**Impact:** Rewording or writing scripts to files was needed; one re-review round was rerun.
**Source:** 55-RUN-NOTES.md; 55-08-SUMMARY.md

### The "fix" commit guard forced issue attribution mid-plan
Commits were refused until an issue with `## Attribution` existed: #571 was filed for D-07b, and Attribution was added to #272, #287, #302 and #255 before their fix commits.

**Impact:** Unplanned issue-filing work inside executor runs; also fixed the Refs/Fixes choice for #287.
**Source:** 55-03-SUMMARY.md; 55-04-SUMMARY.md; 55-02-SUMMARY.md

### Plan-stage questions waited long and stall alarms recurred
One `devflow_ask` answer came about 11 hours after it was asked; GSD planner stall alarms fired at 10-11 minutes several times while the transcript was still being written (one answered "retry planner", later ones "keep waiting").

**Impact:** Plan stage wall time; the operator rule of 2026-12-14 let the orchestrator answer stall alarms after checking the transcript.
**Source:** 55-RUN-NOTES.md

### The executors' planned test fixtures could not reach the state they named
55-06 could not hold a real runner at `after_failover_commit` (`test_hold` fires only inside a runner) and simulated it; 55-10's `LAUNCH_PROBE` saw nothing because resume launches through a runner child.

**Impact:** Restart-after-handoff is tested through the same functions, not a live runner (recorded as not established).
**Source:** 55-06-SUMMARY.md; 55-10-SUMMARY.md
