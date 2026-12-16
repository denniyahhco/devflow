---
phase: 55-failover-generalized
verified: 2026-12-16T16:05:00Z
status: gaps_found
score: 13/15 must-haves verified
covered_files: [".planning/phases/55-failover-generalized/55-01-PLAN.md", ".planning/phases/55-failover-generalized/55-01-SUMMARY.md", ".planning/phases/55-failover-generalized/55-02-PLAN.md", ".planning/phases/55-failover-generalized/55-02-SUMMARY.md", ".planning/phases/55-failover-generalized/55-03-PLAN.md", ".planning/phases/55-failover-generalized/55-03-SUMMARY.md", ".planning/phases/55-failover-generalized/55-04-PLAN.md", ".planning/phases/55-failover-generalized/55-04-SUMMARY.md", ".planning/phases/55-failover-generalized/55-05-PLAN.md", ".planning/phases/55-failover-generalized/55-05-SUMMARY.md", ".planning/phases/55-failover-generalized/55-06-PLAN.md", ".planning/phases/55-failover-generalized/55-06-SUMMARY.md", ".planning/phases/55-failover-generalized/55-07-PLAN.md", ".planning/phases/55-failover-generalized/55-07-SUMMARY.md", ".planning/phases/55-failover-generalized/55-08-PLAN.md", ".planning/phases/55-failover-generalized/55-08-SUMMARY.md", ".planning/phases/55-failover-generalized/55-09-PLAN.md", ".planning/phases/55-failover-generalized/55-09-SUMMARY.md", ".planning/phases/55-failover-generalized/55-10-PLAN.md", ".planning/phases/55-failover-generalized/55-10-SUMMARY.md", ".planning/phases/55-failover-generalized/55-11-PLAN.md", ".planning/phases/55-failover-generalized/55-11-SUMMARY.md", ".planning/phases/55-failover-generalized/55-12-PLAN.md", ".planning/phases/55-failover-generalized/55-12-SUMMARY.md", ".planning/phases/55-failover-generalized/55-13-PLAN.md", ".planning/phases/55-failover-generalized/55-13-SUMMARY.md", "ARCHITECTURE.md", "OPERATIONS.md", "README.md", "crates/devflow-cli/src/commands.rs", "crates/devflow-cli/src/main.rs", "crates/devflow-cli/src/pipeline_gate.rs", "crates/devflow-cli/src/pipeline_launch.rs", "crates/devflow-cli/src/pipeline_outcomes.rs", "crates/devflow-cli/src/preflight.rs", "crates/devflow-cli/src/test_support.rs", "crates/devflow-cli/tests/architecture_wording.rs", "crates/devflow-cli/tests/failover_e2e.rs", "crates/devflow-cli/tests/fallback_agent_config.rs", "crates/devflow-cli/tests/wait_e2e.rs", "crates/devflow-core/src/agent_result.rs", "crates/devflow-core/src/agents/hermes.rs", "crates/devflow-core/src/agents/mod.rs", "crates/devflow-core/src/agents/opencode.rs", "crates/devflow-core/src/agents/pi.rs", "crates/devflow-core/src/config.rs", "crates/devflow-core/src/doc_check.rs", "crates/devflow-core/src/monitor.rs", "crates/devflow-core/src/prompt.rs", "crates/devflow-core/src/state.rs", "crates/devflow-core/src/test_support.rs", "crates/devflow-core/tests/fixtures/rate-limit-events/phase44-allowed-warning.jsonl", "crates/devflow-core/tests/fixtures/rate-limit-events/windows-with-status.jsonl", "docs/guides/configuration.md", "docs/guides/unattended-mode.md"]
covered_digest: "v4:sha256:3c1bcd24593d0c8f7b7e2888b978110b480c359782454abf854daf4cb2616d3a"
behavior_unverified: 0
overrides_applied: 0
gaps:
  - truth: "ROADMAP criterion 2 / D-08 [operator 2026-12-14]: when the current agent's utilization crosses rotate_at_utilization during a stage, the next stage launches on the next rotation member before any denial; the check runs when the next stage actually launches, including after a resume or a --until/pause stop"
    status: partial
    reason: "Verified at a stage transition, at the Validate->Code loop-back without a pause, and at an advancing resume (resume_advance is Some). Not met when a pause is pending at the Validate->Code loop-back (review WR-01, confirmed in code): prepare_loop_back_to_code halts with stage = Code and until_halt_target = None (pipeline_gate.rs:676-682), so resume_advance returns None for that halt (pipeline_launch.rs:3602-3603), and resume_loaded routes on utilization only for (None, Some(advance), Some(threshold)) (pipeline_launch.rs:3356). The resumed Code fix pass launches on the agent whose Validate capture read above the threshold, although the same loop-back without a pause routes it (pipeline_gate.rs:597). No test covers this path."
    artifacts:
      - path: "crates/devflow-cli/src/pipeline_launch.rs"
        issue: "resume_loaded's utilization_route requires advance = Some; a pause halt at the loop-back has none, so the boundary it resumes across is never routed"
      - path: "crates/devflow-cli/src/pipeline_gate.rs"
        issue: "prepare_loop_back_to_code's pause halt records no boundary the resume can recognise as crossing Validate->Code"
    missing:
      - "Route a resume (no --agent) that relaunches Code after a pause halt at the loop-back on the finished Validate capture's utilization, e.g. condition on 'halted at a boundary' (advance.is_some() || paused at the loop-back) rather than advance.is_some(), applying the stage advance only when there is one"
      - "Named test: Validate capture at 0.95 against rotate_at_utilization 0.9, pause pending at the loop-back, resume without --agent, assert Code launches on the next member with one agent_handoff reason utilization; control: below the threshold stays"
  - truth: "D-17 / #287 (55-08 truth): a health check that times out at a handoff is a named refusal with its own agent_health_check_timed_out event, and so is one in the start/resume preflight"
    status: partial
    reason: "Verified for the rotation walk (during: handoff, pipeline_launch.rs:2596-2606), the launch preflight (during: preflight) and a resume --fallback-agent member (during: resume, pipeline_launch.rs:3309-3320). Not met for the operator's own handoff `devflow resume --agent <other>` (review WR-03, confirmed in code): both refusal branches return resume_handoff_refused(...) (pipeline_launch.rs:3344 and 3463) without checking agents::health_check_timed_out(refusal.reason()). The run exists, so its log can take the event; the refusal text names the timeout but events.jsonl records nothing. OPERATIONS.md's events table (line 942) also leaves this case out."
    artifacts:
      - path: "crates/devflow-cli/src/pipeline_launch.rs"
        issue: "resume --agent <other> refusal branches (pre-check at 3338-3346 and hand_off_agent result at 3460-3465) emit no agent_health_check_timed_out"
      - path: "OPERATIONS.md"
        issue: "agent_health_check_timed_out `during: resume` description names only a --fallback-agent member"
    missing:
      - "Emit agent_health_check_timed_out (stage, agent = requested, during: resume) in both resume --agent refusal branches when the refusal's reason is a health-check timeout"
      - "Named test with a hanging stub for the --agent target: resume --agent <other> is refused, the event is written once, the state is unchanged; control: a non-timeout refusal writes no such event"
      - "OPERATIONS.md: add `devflow resume --agent` to the `during: resume` description"
human_verification:
  - test: "Prohibition (55-01, FAIL-01 safety): a handoff never resets, stashes, cleans, checks out or otherwise discards the previous agent's uncommitted work"
    expected: "Non-authoritative judge verdict: holds. hand_off_agent runs only `git status --porcelain` (read-only); failover_e2e asserts staged, unstaged and untracked changes survive the hop"
    why_human: "judgment-tier prohibition (unverified-prohibition, human review recommended)"
  - test: "Prohibition (55-01, FAIL-01 transparency): the run is never handed to an agent the operator did not list; no wrap-around, no environment variable, no implicit default"
    expected: "Non-authoritative judge verdict: holds. walk_rotation walks a finite snapshot once; doc_check::no_environment_variable_selects_the_fallback_agent passes"
    why_human: "judgment-tier prohibition (unverified-prohibition, human review recommended)"
  - test: "Prohibition (55-05, FAIL-01 transparency): a configured fallback is never dropped silently"
    expected: "Non-authoritative judge verdict: holds. The old fallback_agent key refuses start; an unreadable devflow.toml warns naming fallback_agents (config::tests::an_unreadable_devflow_toml_reads_no_fallback_agents)"
    why_human: "judgment-tier prohibition (unverified-prohibition, human review recommended)"
  - test: "Prohibition (55-06, FAIL-03 safety): the agent taking over is never left uninformed that the tree holds another agent's uncommitted work"
    expected: "Non-authoritative judge verdict: holds. handoff_block always ends with HANDOFF_KEEP_UNCOMMITTED_WORK; the note is persisted in the handoff commit and rendered at launch, including after a restart"
    why_human: "judgment-tier prohibition (unverified-prohibition, human review recommended)"
  - test: "Prohibition (55-08, FAIL-01 transparency): a handoff or refused handoff is never silent; each hop and each refusal leaves an event naming the stage, both agents and the reason"
    expected: "Non-authoritative judge verdict: holds for every automatic hop and rotation refusal (agent_handoff, agent_handoff_refused). Exception: an operator `resume --agent <other>` refusal returns an error on stderr and writes no event; that behaviour predates the phase (checked at d84ae36^) and overlaps gap 2"
    why_human: "judgment-tier prohibition (unverified-prohibition, human review recommended)"
  - test: "Prohibition (55-11, FAIL-02 transparency): early routing never moves the run without an agent_handoff event whose reason is utilization and which names the reading and the threshold"
    expected: "Non-authoritative judge verdict: holds. pipeline_gate::tests::utilization_over_the_threshold_hands_the_next_stage_to_the_next_member asserts reason, utilization and threshold"
    why_human: "judgment-tier prohibition (unverified-prohibition, human review recommended)"
---

# Phase 55: Failover Generalized Verification Report

**Phase Goal:** A quota denial at any stage — or rate-limit telemetry crossing a configured threshold before a denial — hands the run to the next agent in a configured rotation, as many times as the rotation allows; the agent taking over is told whose work it inherits and why; and the capture classifier never mistakes a torn line for a rate limit. Phase 51's single hop at Code (R-2) becomes the degenerate case of a rotation of length one.
**Verified:** 2026-12-16T16:05:00Z
**Status:** gaps_found
**Re-verification:** No — initial verification

Work root `/var/home/denniyahh/Github/devflow/.worktrees/phase-55`, branch `feature/phase-55`, HEAD `fb62e94`. The code is identical to the gate commit `c56b602`: `git diff --name-only c56b602 HEAD` lists only `.planning/` files.

## Goal Achievement

### Observable Truths

| # | Truth | Status | Evidence |
|---|-------|--------|----------|
| 1 | SC1 / FAIL-01: a denial at Plan, Code or Validate hands the run to the next rotation member in the same worktree and branch; a second denial hands it on again; an exhausted rotation ends at 52's gate with the reset time and resume command, and the timer relaunches once. Controls: no rotation means a gate; 51's single hop passes as a rotation of length one | ✓ VERIFIED | `next_rotation_member` has no stage term; e2e `a_two_hop_rotation_leaves_codex_on_its_jsonl_quota_denial` (claude→codex→pi, cwd and branch recorded per agent, `fallback_spent == [Claude, Codex]`); unit tests `a_denial_at_plan_hands_off_to_the_next_rotation_member`, `a_denial_at_validate_hands_off_and_reruns_validation`, `an_exhausted_rotation_with_a_known_reset_arms_the_timer` (not_before = reset + margin); controls `a_rate_limited_claude_run_without_a_fallback_waits_at_a_gate`, `a_rate_limited_claude_run_hands_off_to_codex_and_completes_code`, `a_rotation_exhausted_on_codex_waits_at_a_plain_gate` all pass |
| 2 | SC2 / FAIL-02 / D-08: utilization at or above the threshold routes the next stage to the next member before a denial, logged with reason `utilization`; including after a resume or a `--until`/pause stop. Control: below the threshold stays | ✗ FAILED (partial) | Passes at a transition, at the loop-back without a pause, and at an advancing resume (`utilization_over_the_threshold_hands_the_next_stage_to_the_next_member` asserts reason, reading 0.95, threshold 0.9; `utilization_below_the_threshold_keeps_the_agent`; `resume_routes_on_utilization_when_no_agent_is_given`). Missing for a resume after a pause halt at the Validate→Code loop-back (gap 1) |
| 3 | SC3 / FAIL-03: the relaunched agent's prompt names the agent it takes over from, why, and that the uncommitted work must not be discarded, verbatim. Control: a first launch carries none of it | ✓ VERIFIED | `prompt::handoff_block` builds the block from `AgentKind` and `HandoffCause` only and always ends with `HANDOFF_KEEP_UNCOMMITTED_WORK`; the e2e asserts the recorded codex and pi prompts end with the block naming claude and codex; `a_first_launch_carries_no_handoff_block`, `a_resume_after_the_handoff_commit_keeps_the_handoff_block`, `resume_agent_after_a_canary_refusal_carries_the_canary_cause` pass |
| 4 | SC4 / FAIL-04 (#169, #548): both torn-line orders classify as torn, never `RateLimited`, each with its own test and complete-line control | ✓ VERIFIED | `monitor::tests::a_partial_line_held_by_an_escaped_process_is_torn` drives a real escaped holder and asserts `CaptureDenial::Torn`, a non-RateLimited verdict and `pending_bytes_appended: true`; controls `a_complete_denial_held_by_an_escaped_process_is_rate_limited`, `a_complete_denial_at_the_idle_check_is_rate_limited`; order 1 `a_partial_line_read_at_eof_after_the_idle_check_is_torn`; empty case and `a_same_group_leftover_holding_stdout_is_killed_before_the_bounded_wait` pass |
| 5 | SC5 / FAIL-05, FAIL-06: the first denial event of each capture is archived under `.devflow/history/`; fixtures match the live field set; a canary refusal can be re-run with `resume --agent <same>`, which says what it did. Controls: `allowed` not archived; old-shape fixture fails; a second refusal ends at a gate | ✓ VERIFIED | `archive_first_denial_event` is called from `monitor::run_stage` after `finish_stream_threads` (monitor.rs:1697), into `history/rate-limit-events/`; `capture_pruning_keeps_archived_denial_events`, `allowed_and_allowed_warning_events_are_not_archived`, `denial_fixtures_carry_the_live_rate_limit_event_field_set`, `resume_with_the_same_agent_reruns_a_refused_canary_once`, `resume_without_an_agent_still_refuses_a_refused_canary`, e2e `a_second_canary_refusal_for_the_same_agent_ends_at_a_gate` pass |
| 6 | D-07b: a Codex `turn.failed` quota message classifies as `RateLimited`; an ordinary `turn.failed` stays Failed; agent-authored item text never classifies | ✓ VERIFIED | `a_codex_usage_limit_turn_failed_is_rate_limited`, `an_ordinary_codex_turn_failed_stays_failed`, `agent_authored_codex_item_text_never_classifies_a_quota`, `a_codex_primary_hands_off_on_a_rate_limit` pass |
| 7 | #272: the single-document classifier and its retry text read top-level fields only | ✓ VERIFIED | `the_single_document_classifier_reads_top_level_fields_only`, `the_single_document_retry_text_is_read_from_top_level_fields_only`, `an_error_rate_limit_result_is_rate_limited_on_both_paths` pass |
| 8 | #274: `capture_shows_rate_limit_denial` is `#[deprecated]` with a note naming the torn answer | ✓ VERIFIED | agent_result.rs:2403-2406 |
| 9 | #287 / D-17: every driver's health check is bounded; a hung check is a refusal with its own event at a handoff and in the start/resume preflight | ✗ FAILED (partial) | Bounded probes and events pass for the rotation walk, the launch preflight and resume `--fallback-agent` (`every_driver_health_returns_within_the_probe_bound`, `a_hung_member_health_check_is_a_refused_handoff`, `a_hung_health_check_in_preflight_emits_its_own_event`, `resume_with_a_hung_fallback_member_emits_the_timeout_event`). No event for `resume --agent <other>` (gap 2) |
| 10 | #323: a non-Claude primary hop, the production gate-context render, a failed relaunch one short of the infra ceiling | ✓ VERIFIED | `a_codex_primary_hands_off_on_a_rate_limit`, `the_rate_limit_gate_context_is_the_production_render`, `a_failed_relaunch_one_short_of_the_infra_ceiling_gates` pass |
| 11 | D-07: a hop does not count toward the infra ceiling, clears the recorded canary, and a failed relaunch after a handoff is never silent | ✓ VERIFIED | `a_rotation_hop_leaves_infra_failures_unchanged`, `a_rotation_hop_clears_the_recorded_canary`; after a utilization handoff a launch failure is recorded as `stage_launch_failed` or `runner_advance_failed` and followed by `handle_infra_outcome` (pipeline_launch.rs:1674-1702), so not silent, but see warning WR-04 on its attribution |
| 12 | D-01 to D-04 surface: repeatable `--fallback-agent` on start and resume, `fallback_agents` toml list key (flag wins), old key refused with the rename message, duplicate and self refused, one rotation notice, status rotation line, old scalar state ignored | ✓ VERIFIED | `start_accepts_a_repeated_fallback_agent_flag`, `resume_accepts_a_repeated_fallback_agent_flag`, `fallback_flag_wins_over_the_config_key`, `the_old_fallback_agent_key_refuses_start_with_the_rename_message`, `a_rotation_listing_an_agent_twice_is_refused_naming_it`, `the_rotation_notice_names_the_members_in_order_or_none_left`, `status_shows_the_unused_and_spent_rotation`, `a_state_with_only_the_old_scalar_fallback_has_no_rotation` pass |
| 13 | D-01 semver: devflow-core changes are additive; the old scalar items are deprecated and read only under `#[allow(deprecated)]` with a reason | ✓ VERIFIED | `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor`: exit 0, `Checked 208 checks: 208 pass, 71 skip`; `#[deprecated]` on state.rs:304, 318 and config.rs:525; each `allow(deprecated)` site carries a reason comment |
| 14 | 55-12 docs: OPERATIONS, README and the guides describe the rotation, utilization routing and the new events; doc_check pins them | ✓ VERIFIED | `doc_check::operations_md_documents_the_fallback_agent_and_its_events`, `operator_docs_describe_a_rotation_not_a_code_only_fallback`, `no_environment_variable_selects_the_fallback_agent` pass |
| 15 | D-19 / #434: with no "Before Code" heading in 55-VALIDATION.md, the launch guard and its tests are removed in one agent-hooks commit on a PR against main with CI passing; #434 is commented | ✓ VERIFIED | `grep -E '^#+\s.*\bBefore Code\b' 55-VALIDATION.md` exit 1; `gh pr view 24 -R denniyahh/agent-hooks`: OPEN, base main, head `refactor/remove-before-code-guard`, one commit 58f3528, files `hooks/bash-command-guard.py` and `hooks/test_devflow_launch_env_guard.py`, checks `test` SUCCESS ×2, Graphify NEUTRAL; #434 last comment is the D-19 result. Merge is the operator's |

**Score:** 13/15 truths verified (0 present but behavior-unverified)

### Required Artifacts

| Artifact | Expected | Status | Details |
|----------|----------|--------|---------|
| `crates/devflow-core/src/state.rs` | `fallback_agents`, `fallback_spent`, `handoff_note`, all `#[serde(default)]` | ✓ VERIFIED | round-trip tests pass |
| `crates/devflow-core/src/config.rs` | `fallback_agents`, `rotate_at_utilization`, old-key refusal | ✓ VERIFIED | config tests pass; called from `start` and `resume_loaded` |
| `crates/devflow-core/src/agent_result.rs` | Codex quota matcher, top-level classifier, `stage_utilization`, archive, fixtures | ✓ VERIFIED | wired from monitor.rs and pipeline_launch.rs `utilization_trigger` |
| `crates/devflow-core/src/monitor.rs` | pending bytes appended at the bounded close; torn suppression withdrawal; archive call | ✓ VERIFIED | monitor.rs:1688-1704 |
| `crates/devflow-core/src/prompt.rs` | `HandoffCause`, `handoff_block`, `HANDOFF_KEEP_UNCOMMITTED_WORK` | ✓ VERIFIED | appended in `prepare_stage_launch` |
| `crates/devflow-core/src/agents/{mod,pi,hermes,opencode}.rs` | bounded health probes, `HEALTH_CHECK_TIMED_OUT` | ✓ VERIFIED | hung-probe tests pass for each |
| `crates/devflow-cli/src/pipeline_launch.rs` | rotation walk, `walk_rotation`, `utilization_trigger`, resume three-way `--agent` split | ✓ VERIFIED (with gaps 1 and 2 in its resume path) | |
| `crates/devflow-cli/src/pipeline_gate.rs` | utilization routing at transition and loop-back | ✓ VERIFIED | `route_on_utilization` at :309 and :597 |
| `crates/devflow-cli/src/pipeline_outcomes.rs` | exhausted-rotation clause, plain utilization gate | ✓ VERIFIED | |
| `crates/devflow-cli/src/preflight.rs` | `validate_fallback_rotation`, `print_rotation_notice_to`, timeout-named refusal | ✓ VERIFIED | |
| `crates/devflow-core/tests/fixtures/rate-limit-events/*.jsonl` | committed live lines | ✓ VERIFIED | `the_committed_live_lines_carry_only_rate_limit_fields` passes |

### Key Link Verification

| From | To | Via | Status |
|------|----|-----|--------|
| main.rs `Command::Start/Resume` | commands.rs / pipeline_launch.rs | `fallback_agents: Vec<AgentKind>` | ✓ WIRED |
| pipeline_launch.rs RateLimited arm | `walk_rotation` → `hand_off_agent` → state commit | `next_rotation_member`, else `handle_rate_limited_outcome` | ✓ WIRED |
| monitor.rs `run_stage` | agent_result.rs `archive_first_denial_event` | after `finish_stream_threads` | ✓ WIRED |
| pipeline_gate.rs `transition` / `loop_back_to_code` | agent_result.rs `stage_utilization` via `utilization_trigger` | `route_on_utilization` | ✓ WIRED |
| pipeline_launch.rs `resume_loaded` | `walk_rotation(.., Utilization, ..)` | only when `resume_advance` is `Some` | ⚠️ PARTIAL (gap 1: the loop-back pause halt has no advance) |
| pipeline_launch.rs `prepare_stage_launch` | prompt.rs `handoff_block` | persisted `HandoffNote` | ✓ WIRED |
| agents/pi.rs, hermes.rs | opencode.rs `spawn_with_timeout` | bounded probe | ✓ WIRED |

### Behavioral Spot-Checks

| Behavior | Command | Result | Status |
|----------|---------|--------|--------|
| Every test named in the 13 plans' `<automated>` gates exists | `cargo nextest list --workspace`, compared with the 128 plan-named filters | 127 present; `a_code_failover_during_a_gaps_only_pass_replays_gaps_only` was renamed by 55-08 (dc08ed0) to `a_handoff_in_a_gaps_pass_reruns_the_gaps_pass` plus its control `a_plain_code_handoff_runs_execute_phase`, both present | ✓ PASS |
| The plan-named tests pass | one `cargo nextest run --workspace --no-tests=fail --retries 0 -E '<union of the exact names>'` | 127 tests run: 127 passed (log `/tmp/gsd-exec-55/verify/named-run.log`) | ✓ PASS |
| devflow-core change is additive | `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` | exit 0, `Checked 208 checks: 208 pass, 71 skip` | ✓ PASS |
| Full workspace (orchestrator, not re-run) | `cargo nextest run --workspace` at c56b602 | `/tmp/gsd-exec-55/test.log`: 3499 run, 3499 passed, 58 skipped, `TEST_EXIT=0`; my `nextest list` also counts 3499 | ✓ PASS (log read, not re-run) |

### Probe Execution

Step 7c: not applicable. The plans declare no `probe-*.sh`, and this phase's evidence is named Rust tests.

### Requirements Coverage

| Requirement | Source Plan | Description | Status | Evidence |
|-------------|-------------|-------------|--------|----------|
| FAIL-01 | 55-01, 03, 04, 05, 08, 12 | Rotation at any stage, as many hops as the rotation allows | ✓ SATISFIED | Truths 1, 6, 12 |
| FAIL-02 | 55-09, 11, 12 | Utilization-aware routing | ✗ PARTIAL | Truth 2, gap 1 |
| FAIL-03 | 55-06, 08, 10 | Handoff prompt block | ✓ SATISFIED | Truth 3 |
| FAIL-04 | 55-02 | Both torn-line orders, each with a test and a control | ✓ SATISFIED | Truth 4 |
| FAIL-05 | 55-07, 12 | Denial archive and live-shape fixtures | ✓ SATISFIED | Truth 5 |
| FAIL-06 | 55-10, 12 | Canary re-run for the same agent | ✓ SATISFIED | Truth 5 |
| D-19 (#434; no REQUIREMENTS row) | 55-13 | Remove the unused launch guard | ✓ SATISFIED | Truth 15 |
| Folded #169, #272, #274, #287, #323, #548 | 55-02, 03, 04, 07, 08 | | ✓ except #287 partial | Truths 4, 7, 8, 9, 10 |

Every FAIL ID in the plans' `requirements:` appears in REQUIREMENTS.md and maps to this phase. No orphaned requirement: REQUIREMENTS.md maps FAIL-01..06 to Phase 55 and nothing else. REQUIREMENTS.md marks FAIL-02 `[x] Complete`, which overstates it while gap 1 is open.

### Anti-Patterns Found

| File | Line | Pattern | Severity | Impact |
|------|------|---------|----------|--------|
| (phase diff d84ae36^..HEAD, added lines) | — | TBD / FIXME / XXX / TODO / HACK / `todo!` / `unimplemented!` | — | none found |

### Code review warnings weighed (55-REVIEW.md, all `open`)

| Finding | Decision | Why |
|---------|----------|-----|
| WR-01 resume after a loop-back pause skips utilization routing | **Gap 1 (blocker)** | Confirmed in code. D-08 (operator-approved) puts the check at every next-stage launch "including after a resume or a --until/pause stop", and the code's own `loop_back_to_code` routes this boundary when there is no pause |
| WR-03 no `agent_health_check_timed_out` at `resume --agent <other>` | **Gap 2 (blocker)** | Confirmed in code. `resume --agent` is a handoff (`agent_handoff` reason `resume --agent`), and the 55-08 truth requires a timed-out check at a handoff to emit its own event. Small fix |
| WR-04 relaunch failure after a utilization handoff not reported as `agent_handoff_relaunch_failed` | Warning, not a gap | The must-have "never silent" holds: the failure is recorded as `stage_launch_failed`/`runner_advance_failed` and gated by `handle_infra_outcome`. The event does not name the handoff, contrary to OPERATIONS.md:946 and :949 |
| WR-02 the far gate names a spent (denied) agent | Warning, not a gap | The planned behaviour (55-01 truth, `the_far_gate_names_the_last_spent_agent`), but the advice can send the run back into a known-denied quota. Needs an operator decision |
| IN-01..IN-06 | Info | No must-have affected |

### Human Verification Required

Six judgment-tier prohibitions (no `verification:` tier is declared, so they are treated as judgment-tier). Each has a non-authoritative judge verdict in the frontmatter; all hold, with one noted exception for the 55-08 "never silent" prohibition (operator `resume --agent` refusals write no event; that behaviour predates the phase and overlaps gap 2). They are flagged `unverified-prohibition — human review recommended`.

### Gaps Summary

The rotation, the handoff prompt, the torn-line classifier, the archive, the fixtures and the canary re-run are built, wired and covered by named tests that pass. Two narrow paths in `resume_loaded` miss what the phase promised:

1. **Utilization routing after a pause at the Validate→Code loop-back (FAIL-02, D-08).** The pause halt records no advance target, so the resume treats the Code launch as a same-stage relaunch and never checks utilization.
2. **`resume --agent <other>` with a hung health check (D-17, #287).** The refusal names the timeout but writes no `agent_health_check_timed_out` event, unlike every other handoff path.

Both are in `pipeline_launch.rs::resume_loaded` and each fix is small. One gap-closure plan with a named test per gap (and the OPERATIONS.md line for gap 2) closes them. No later milestone phase covers either: Phase 56 is `devflow init` and run chaining.

---

_Verified: 2026-12-16T16:05:00Z_
_Verifier: Claude (gsd-verifier)_
