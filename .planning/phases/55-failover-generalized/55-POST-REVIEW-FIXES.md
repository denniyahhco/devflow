# Phase 55 post-review fixes: plan and handoff

Written 2026-12-16 (US Eastern) by the orchestrating session (Claude Fable 5.2, then Opus 5.5) so the operator
could clear context before the work starts. Nothing below is done yet unless it says so.

Source: the external code review of `feature/phase-55` at 6611128 (base 997aa31), challenge lens, lanes codex,
DeepSeek (pi) and Antigravity: `.planning/reviews/2026-12-17-phase-55-code/SUMMARY.md` (numbered items 1-15
used below) and the raw `review-*.md` files next to it.

## Operator decisions (2026-12-16)

The operator asked to "fix as much as reasonably possible now; only items which would explode scope should be filed
for later", then approved all three recommendations below and the plan in this file.

1. **Run's own agent in `fallback_agents` (item 5).** A member of the `devflow.toml` key that equals the run's
   agent is skipped with a printed note, not a refusal. An explicit `--fallback-agent` naming the run's agent is
   still refused. This relaxes D-02 for the config key only; record it as an operator amendment in the run notes.
2. **Utilization-exhausted gate wording (item 2).** Neutral wording that fits both a rate limit and a utilization
   stop (for example "waiting at its usage-limit gate"), exit code stays 1. No new `GateKind` variant: `GateKind`
   is a `pub enum` in published `devflow-core`.
3. **How the fixes run.** By hand in the phase worktree on `feature/phase-55`, not through DevFlow: the run is
   finished (`.devflow/state-55.json` `finished: true`) and `devflow resume` refuses a finished phase. This is a
   dogfooding exception and must be recorded as one in `55-RUN-NOTES.md`. The alternative, a Phase 55.1 run, was
   declined as a full plan and validate cycle for a review-fix batch.

Also approved: close #580 as a duplicate of #569 (same defect; #569 is older) and file the three deferred items as
issues.

## Reproduced before this handoff (scratch copy of 6611128, since deleted)

Each was a throwaway test that failed, or a command run against a scratch repo:

- **Item 1:** `prepare_loop_back_to_code` on a Code-stage state with a seeded `handoff_note`, `FixType::Quick`,
  then load state: `handoff_note` is `None` (want `Some`). Test shape: copy
  `pipeline_gate::tests::entering_the_next_stage_clears_the_handoff_note`'s `noted_state` + `seeded_handoff`
  helpers, stage `Stage::Code`, both `FixType::Quick` and `FixType::VerifyWork`.
- **Item 4:** `codex_quota_capture("You've hit your usage limit. Try again at 3:36 PM.")` written to
  `stdout_path`: `evaluate_layer1` returns `RateLimited` (control) and `capture_rate_limit_denial` returns
  `NotDenied`; after the test helper `write_idle_timeout_record(root, phase, &[])` `evaluate_layer1` returns
  `IdleTimeout`. So the idle watchdog's denial check cannot see a Codex denial and the idle record wins.
- **Torn JSON (SUMMARY "suspected" item 1, now confirmed):** a capture whose only or last line is the torn
  `{"type":"item.completed","item":{"text":"docs say try again at 17:00 when` makes `evaluate_layer1` return
  `RateLimited` with reason "rate limited until 17:00 when". `detect_codex_rate_limit` (agent_result.rs ~302)
  drops lines that parse as JSON objects but keeps torn ones as prose. The scan predates Phase 55 (c7added and
  earlier), so it is a pre-existing defect the operator chose to fix in this batch.
- **Item 5:** scratch repo with `fallback_agents = ["codex"]`, phase-55 build: `devflow start --phase 1 --agent codex
  --mode supervise --dry-run` exits 1 ("devflow.toml's fallback_agents (codex) is refused: codex is the run's own
  agent"); control `--agent claude` exits 0. The main checkout's `devflow.toml` has had `fallback_agents =
  ["codex"]` since 4cca8c0, so this bites as soon as the Phase 55 binary is installed.

Everything else was sized by reading code only.

## The fix list

Every behaviour fix gets a named test that fails before the fix and passes after, with a control, run as
`cargo nextest run -p <devflow-core --lib | devflow --bin devflow> --no-tests=fail -E 'test(=module::path::name)'`.
Save the failing output before fixing. Line numbers are at 6611128.

### A. Failover correctness
- **1 (FAIL-03):** in `prepare_loop_back_to_code` (pipeline_gate.rs ~679) clear `handoff_note` only when the gate
  stage is not Code (`gate_stage != Stage::Code`). Keep the existing Validate→Code clear as the control.
- **4:** make the idle check's denial classification read Codex: `classify_capture_denial` (agent_result.rs ~2535)
  should return `Denied` for a final top-level `turn.failed` whose message `codex_quota_retry` accepts, so the
  monitor suppresses the idle record exactly as for Claude. Control: a non-quota `turn.failed` stays `NotDenied`.
  Check the torn-withdrawal path (`withdraw_denial_suppression_if_torn`, monitor.rs ~2026) still behaves.
- **Torn JSON:** in `detect_codex_rate_limit` also drop lines that start with `{` (after
  `strip_corruption_padding`) but do not parse. Control: prose "Rate limit exceeded. Try again at 17:00." still
  detected; existing tests at agent_result.rs ~4994-5015 stay green.
- **3:** `resume --agent <same>` commits `canary = None` before launch (pipeline_launch.rs ~3590-3604) and
  `re_mark_stopped_after_failed_launch` (~2931-2962) does not restore it. Restore the prior canary on a failed
  launch (or clear it only after a successful launch). Test: refused canary, launch fails, a plain resume is still
  refused.
- **5:** per decision 1. `start` (commands.rs ~386-410): when the rotation came from config, drop members equal to
  `state.agent` and print one note naming the dropped member; `validate_fallback_rotation` then sees the rest.
  Tests: key `["codex"]` + `--agent codex` starts with no rotation and the note; key `["codex","pi"]` gives
  `[pi]`; control: `--fallback-agent codex --agent codex` still refused. Update OPERATIONS.md / config docs.

### B. Resume and handoff
- **#569** (and close **#580** as its duplicate): pass `advance` through `HandoffExtras` into the `--agent`
  path's `hand_off_agent` call and drop the separate advance commit; test with `PI_READY_ONCE_THEN_HUNG_STUB`,
  state byte-identical after refusal, no `transition` event; fix the OPERATIONS.md "during" cell. Fix shape is in
  both issue bodies.
- **#581:** emit `agent_handoff_refused` in `refuse_resume_handoff`.
- **#582:** the far rate-limit gate must not suggest an agent the rotation already spent on a denial
  (`other_agent_for_resume`, pipeline_outcomes.rs ~330). Read the issue for the agreed shape.
- **11 + #583:** route `begin_runner_stage` errors (pipeline_launch.rs ~1603) and preflight refusals after a hop
  (~2047, ~2556) through `failed_start` with the relaunch, so they record `agent_handoff_relaunch_failed`.
- **10:** `resume --fallback-agent` health-checks a member twice (`refuse_fallback_for_resume` then the walk's
  `hand_off_agent`), against the "checked once" comment near ~2583. Make it once, or correct the comment if a
  second check is the intended race guard (#569's design prefers one check inside the commit). Fix the covering
  test, which passes `fallback_agents: vec![]`; count stub invocations.
- **14:** emit `agent_health_check_timed_out` before `agent_handoff_refused` (pipeline_launch.rs ~2615-2636), as
  OPERATIONS.md:944 documents; assert the order in a test.
- **#574:** `wait`/`pause` after a canary refusal name both ways on (same agent and `--agent <other>`).
- **#575:** the utilization gate context names reject and abort again.

### C. Capture and denial archive
- **6:** after the bounded close the reader keeps extending `pending` (monitor.rs ~1175-1182). Discard once the
  capture is closed (a shared closed flag set in `close_shared_capture`), as ARCHITECTURE.md:341 says.
- **8:** run the torn withdrawal and `archive_first_denial_event` (monitor.rs ~1689-1703) only when the capture was
  closed or the threads joined; `finish_stream_threads` must return what the close did.
- **9:** call `archive_first_denial_event` from `archive_prior_capture` (pipeline_launch.rs ~1964) before the
  capture rolls over, best effort, so a crash and resume keeps the denial (D-13). Control: a capture with no denial
  archives nothing.

### D. Wording, docs, tests
- **2:** decision 2. wait.rs:774 (`StopKind::RateLimitGate` line) and commands.rs ~4492 (`pending_gate_word`),
  plus their tests/snapshots. Exit code unchanged.
- **13:** opencode.rs ~411-428: a leader that exits with a live group member is not a timeout; return a distinct
  error so `health_probe_error` reports "not ready" with that reason. Check the opencode tests at ~1386-1431.
- **15:** `a_complete_denial_held_by_an_escaped_process_is_rate_limited` (monitor.rs ~6930) writes the denial
  twice, so removing the line under test still passes: write it once and prove the control fails.
  `every_driver_health_returns_within_the_probe_bound` (agents/mod.rs ~435-503) discards `health()`'s result and
  `continue`s when a stub never ran: assert the timeout error and fail when no stub pid exists.
- **IN-01 … IN-08** from `55-REVIEW.md` (fix text is in each entry): IN-01 `same_agent_resume_note` wording, IN-02
  write the idle record when the final capture reads `NotDenied`, IN-03 `ensure_devflow_dir` and temp cleanup in
  `archive_first_denial_event`, IN-04 old-key message when both keys exist, IN-05 utilization context capital and
  repetition (do with #575 and item 2), IN-06 `/bin/sleep` fallback in `write_hanging_stub`, IN-07 clear
  `until_halt_target` in the loop-back resume commit, IN-08 OPERATIONS.md:942 wording.
- `55-REVIEW-DISPOSITION.md`: mark each row fixed as it lands; WR-01 and WR-03 are already closed by 55-14 (its
  re-review) and still read `open`.

### Deferred: file as issues (Priority, Estimate, Attribution each)
- **Item 7:** close/reader interleaving can lose the torn tail or a complete line (monitor.rs ~829-858, ~946-970,
  ~1166-1183). Schedule-dependent; a real fix redesigns the reader/close handover.
- **Item 12:** an approved Layer 0 external verification returns `Failed` before Layer 1 sees a denial
  (agent_result.rs ~3446); the order dates from Phase 16 (c620fb3) and changes every stage verdict.
- **Codex denial wording:** `codex_quota_retry` matches five prefixes taken from codex-cli 0.177.4 source, not from
  a live denial (Antigravity "speculation" 2); needs a captured live sample.
- Leave the remaining speculation (stalled filesystem, ISO reset text as UTC, archive millisecond de-dup,
  seccomp/`/proc` probe timeouts) as notes in the review SUMMARY, not issues.

## Procedure

1. **Worktree:** `cd /var/home/denniyahh/Github/devflow/.worktrees/phase-55`, check `git rev-parse --abbrev-ref
   HEAD` is `feature/phase-55`. Never touch the main checkout's git state while working here.
2. **Tracking (global rule: defects in GitHub Issues with Attribution before the fix):** file one tracking issue
   "Phase 55 code review fixes" listing items 1-6, 8-11, 13-15 and the torn-JSON scan, each with its introducing
   commit (`git log -S`/blame), author and missed safeguard, plus Priority and Estimate; file the three deferred
   issues; comment and close #580 as a duplicate of #569. Repo `denniyahh/devflow`. Reference the issue numbers
   in fix commits.
3. **Run notes:** add a "Post-review fixes (hand-run exception)" section to `55-RUN-NOTES.md` with decision 3, the
   decision-1 amendment to D-02 and the issue numbers.
4. **Fix** group by group (A, B, C, D), failing test first. Commit per group or per item, Conventional Commits,
   trailer `Co-Authored-By` with the session's exact model.
5. **Checks:** if a `pub` item of `devflow-core` changes, `cargo semver-checks check-release -p devflow-core
   --baseline-rev origin/develop --release-type minor`. Any new `DEVFLOW_*` env read or `Command` variant must be
   documented (doc_check). Then `cargo nextest run -p devflow-core --lib`, `cargo nextest run -p devflow --bin
   devflow`, `scripts/check.sh all`.
6. **Re-review the fix delta** (6611128..new head) with the external-review skill, challenge lens, codex + pi +
   agy (no DeepSeek 20:00-23:00 or 01:00-05:00 ET), `--snapshot`. Then `record-external-review <new head> --lanes
   ...`. Fix and re-review again if it finds a regression.
7. **Records:** append a post-review section to `55-VERIFICATION.md` (what changed, tests, hand-run), update
   `55-REVIEW-DISPOSITION.md` and the review SUMMARY with outcomes.
8. **Stop and report to the operator.** Not approved yet: `scripts/close-phase.sh pr 55`, `devflow discard --phase
   55`, reinstalling the binary. Also due at the next pause (session-start hooks): `/gsd-extract-learnings 55`,
   the MemPalace curator, and the harness retro for Phase 55.

## Round-11 follow-up batch (approved 2026-12-17, DONE 2026-12-17)

**Done.** All five fixes are in 45e77b1. Re-review round 12 (codex, agy, pi, recorded on 45e77b1) found one
regression in it, fixed in 7e3b0bb; the other findings are #592 to #597. 7e3b0bb itself has had no external
review. What is left is the operator's: see "Still not approved" below. The text that follows is the plan as approved.

The earlier batch above is done through 52b0e60. The operator approved fixing five of the six
round-11 findings by hand on `feature/phase-55`, and filing the sixth as #591. 
The findings' full text is in `.planning/reviews/2026-12-17-phase-55-fixes/round11-review-codex.md` and
`round11-review-agy.md`.

1. **Rollover and stage-end archive read the whole capture** (`read_regular_capture`, `first_archivable_denial`,
   agent_result.rs ~3700-3790). Read line by line and stop at the first archivable denial. Keep: regular files
   only, the marker checked first, `modified_ms` from the same metadata, the raw line bytes and the key unchanged.
   Test that reading stops at the first denial, plus a denial on the last line with no newline.
2. **A directory at the stage-end archive's file name reads as already archived** (`path.try_exists()` in
   `archive_first_denial_event`, ~3668). Accept only a regular file (no symlink follow). Otherwise return an error
   and leave the capture unmarked, so rollover writes its `unstaged` copy. Control: an existing regular archive still
   dedups and marks.
3. **#575 answers cut from the display** (`handle_utilization_exhausted`, pipeline_outcomes.rs ~209). Shorten the
   wording so both resume commands and approve, reject and abort fit in `GATE_CONTEXT_DISPLAY_CHARS` (450) with two
   refused members (501 characters now, measured by codex). Commands stay first. The operator approved shorter
   wording. Extend the test in pipeline_gate.rs ~4323 to assert all three answers in the bounded output. A much longer
   agent list can still be cut.
4. **Misplaced doc comment** (agents/opencode.rs ~362-394). Move `ProbeLeftLiveGroupMember` and its impls above the
   `spawn_with_timeout` doc comment.
5. **Root-only fixture traps** (`FsuidNobody`, agent_result.rs ~9189). After the switch to nobody, check that the
   capture's parent is reachable and writable; if not, switch back, return ownership to 0:0 and return `None`. `Drop`
   also returns ownership after `setfsuid(0)`. Run the test as uid 0 in the pinned container, with the default
   `TMPDIR` and with a root-owned 0700 one.

**Then:** a red check for each behaviour fix, `scripts/check.sh all`, one commit, one external re-review round on the
new head, `record-external-review`, and the records (SUMMARY, 55-VERIFICATION, 55-REVIEW-DISPOSITION, 55-RUN-NOTES).

**Stop rule (operator-approved):** after that round, fix only regressions this commit causes. File anything else.

**#592 (operator: "fix it", 2026-12-17):** done in c97f454, 5956ae2, 8126044, 9366409 and the docs commit after
them; rounds 13 to 16 recorded. Follow-up: #598.

**Still not approved:** `scripts/close-phase.sh pr 55`, `devflow discard --phase 55`, reinstalling the binary. Still
due at the next pause: `/gsd-extract-learnings 55`, the MemPalace curator, and the harness retro for Phase 55.
