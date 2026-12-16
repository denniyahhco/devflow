---
phase: "55"
slug: "failover-generalized"
# status lifecycle: draft (seeded by plan-phase) → validated (set by validate-phase §6)
# audit-milestone §5.5 distinguishes NOT-VALIDATED (draft) from PARTIAL (validated + nyquist_compliant: false) (#2117)
status: validated
nyquist_compliant: true
wave_0_complete: true
created: "2026-12-14"
---

# Phase 55 — Validation Strategy

> Per-phase validation contract for feedback sampling during execution.
> Source: 55-RESEARCH.md § Validation Architecture (test names there are proposals until the plans fix them).

---

## Test Infrastructure

| Property | Value |
|----------|-------|
| **Framework** | Rust built-in test harness run by cargo-nextest 0.9.152 |
| **Config file** | `.config/nextest.toml` (`--retries 0`) |
| **Quick run command** | `cargo nextest run -p <devflow-core --lib \| devflow --bin devflow \| devflow --test failover_e2e> --no-tests=fail -E 'test(=<full::path::name>)'` (one named test per command, chained with `&&`) |
| **Full suite command** | `scripts/check.sh all` (fmt, clippy `-D warnings`, `cargo nextest run --workspace`, doctests); container parity `scripts/check-in-container.sh` |
| **Estimated runtime** | ~5-30 s per named test; ~300-600 s full suite |

---

## Sampling Rate

- **After every task commit:** Run the task's named tests, one `--no-tests=fail -E 'test(=…)'` command each
- **After every plan wave:** `cargo nextest run -p devflow-core --lib`, `cargo nextest run -p devflow --bin devflow`, `cargo nextest run -p devflow --test failover_e2e`, `cargo nextest run -p devflow --test fallback_agent_config`
- **Before `/gsd-verify-work`:** `scripts/check.sh all` must be green
- **Max feedback latency:** 60 seconds per task-level check
- **Where the whole suites run:** each plan's `<verification>` block (once, at the end of the plan) and the per-wave list above. No task's `<automated>` block runs a whole suite (revision round 1, 2026-12-14, after the plan checker's Nyquist 8b warning).

### Latency waivers

Recorded by the planner in revision round 1 (2026-12-14) after the plan checker's Nyquist 8b warning. Each item is outside the 60 s per-task feedback bound on purpose.

| Item | Tasks | Why it is waived |
|------|-------|------------------|
| Pre-commit `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` | 55-01 T1, 55-04 T1, 55-05 T1, 55-06 T1, 55-07 T1 and T2, 55-09 T1 and T2 | CLAUDE.md requires it before every commit that changes devflow-core's `pub` surface. It runs in the task's action as a gate before the commit (exit 0 with a non-zero `Checked N checks` count, quoted in the SUMMARY), not as the task's feedback check |
| `scripts/check.sh clippy` | 55-07 T3 | A gate-only task: its deliverable is the workspace clippy result under `-D warnings` after the `#[deprecated]` on `capture_shows_rate_limit_denial` |
| `scripts/check.sh clippy` and the semver-checks command | 55-12 T1 | A gate task: its deliverable is the deprecation of the scalar items, proven clippy-clean and additive |
| The agent-hooks pytest suite (about 25 s) and the PR's CI (two foreground `gh pr checks --watch` calls of at most 540 s) | 55-13 T1 | D-19 (#434), added by the 2026-12-15 replan and cut to #434 by the item-13 replan (55-REVIEWS.md item 13, 2026-12-15): the hook suite and the CI wait run in the task's action as its deliverable; the task's two `<automated>` gates only read the record they leave (the agent-hooks PR, its CI checks and the #434 comment on GitHub). The mutation-timing waivers this row carried went with #433, which is measured at the diff review after Code, not in Code (see the D-19 row below) |

---

## Per-Task Verification Map

Requirement-level map, filled in by validate-phase on 2026-12-16 from the tests the plans added:

| Requirement | Behavior | Test Type | Test(s) | File Exists | Status |
|-------------|----------|-----------|---------|-------------|--------|
| FAIL-01 | Rotation of length one = Phase 51 single hop (control) | e2e | `devflow --test failover_e2e`: `a_rate_limited_claude_run_hands_off_to_codex_and_completes_code` | ✅ | ✅ green |
| FAIL-01 | No rotation: first denial ends at the gate (control) | e2e | `devflow --test failover_e2e`: `a_rate_limited_claude_run_without_a_fallback_waits_at_a_gate` | ✅ | ✅ green |
| FAIL-01 | Denial at Plan hands off | unit | `devflow --bin devflow`: `pipeline_launch::tests::a_denial_at_plan_hands_off_to_the_next_rotation_member` | ✅ | ✅ green |
| FAIL-01 | Denial at Validate hands off and reruns validation | unit | `pipeline_launch::tests::a_denial_at_validate_hands_off_and_reruns_validation` | ✅ | ✅ green |
| FAIL-01 | Gaps pass vs plain Code handoff (55-08 replaced `a_code_failover_during_a_gaps_only_pass_replays_gaps_only`, commit dc08ed0) | unit | `pipeline_launch::tests::a_handoff_in_a_gaps_pass_reruns_the_gaps_pass`, `pipeline_launch::tests::a_plain_code_handoff_runs_execute_phase` | ✅ | ✅ green |
| FAIL-01 | Two hops | e2e | `failover_e2e`: `a_two_hop_rotation_leaves_codex_on_its_jsonl_quota_denial` | ✅ | ✅ green |
| FAIL-01 | Exhausted rotation gate | unit + e2e | `pipeline_launch::tests::an_exhausted_rotation_with_a_known_reset_arms_the_timer`, `pipeline_outcomes::tests::an_exhausted_rotation_gate_names_the_spent_agents_and_the_reset`, `failover_e2e`: `a_rotation_exhausted_on_codex_waits_at_a_plain_gate` | ✅ | ✅ green |
| FAIL-01 | Refused member falls through | unit | `pipeline_launch::tests::a_refused_rotation_member_falls_through_to_the_next` | ✅ | ✅ green |
| FAIL-01 / D-07b | Codex usage-limit `turn.failed` → `RateLimited`; ordinary stays `Failed` | unit | `devflow-core --lib`: `agent_result::tests::a_codex_usage_limit_turn_failed_is_rate_limited`, `agent_result::tests::an_ordinary_codex_turn_failed_stays_failed`, `agent_result::tests::agent_authored_codex_item_text_never_classifies_a_quota` | ✅ | ✅ green |
| FAIL-02 | Over threshold hands on; below keeps agent; reset windows ignored | unit | `pipeline_gate::tests::utilization_over_the_threshold_hands_the_next_stage_to_the_next_member`, `pipeline_gate::tests::utilization_below_the_threshold_keeps_the_agent`, `pipeline_gate::tests::a_utilization_handoff_at_the_loop_back_renders_the_new_drivers_prompt`, `agent_result::tests::stage_utilization_takes_the_highest_window`, `agent_result::tests::stage_utilization_ignores_windows_that_have_reset`, `agent_result::tests::a_capture_without_telemetry_has_no_utilization`, `config::tests::rotate_at_utilization_key_resolves_and_out_of_range_is_refused` | ✅ | ✅ green |
| FAIL-03 | Handoff block verbatim; none on first launch; survives restart | unit + e2e | `prompt::tests::the_handoff_block_names_the_agent_the_reason_and_the_uncommitted_work`, `pipeline_launch::tests::a_handoff_relaunch_prompt_carries_the_handoff_block`, `pipeline_launch::tests::a_first_launch_carries_no_handoff_block`, `pipeline_launch::tests::a_resume_after_the_handoff_commit_keeps_the_handoff_block`; two-hop e2e checks the prompt files | ✅ | ✅ green |
| FAIL-04 | Both torn orders → torn; complete-line controls → `RateLimited` | integration | `monitor::tests::a_partial_line_read_at_eof_after_the_idle_check_is_torn`, `monitor::tests::a_complete_denial_at_the_idle_check_is_rate_limited`, `monitor::tests::a_partial_line_held_by_an_escaped_process_is_torn`, `monitor::tests::a_complete_denial_held_by_an_escaped_process_is_rate_limited`, `monitor::tests::an_escaped_holder_with_no_partial_bytes_changes_nothing` | ✅ | ✅ green |
| FAIL-05 | First denial archived once; `allowed` not; survives prune; fixtures match live fields | unit | `agent_result::tests::the_first_denial_event_of_a_capture_is_archived_once`, `agent_result::tests::allowed_and_allowed_warning_events_are_not_archived`, `agent_result::tests::capture_pruning_keeps_archived_denial_events`, `agent_result::tests::denial_fixtures_carry_the_live_rate_limit_event_field_set`, `agent_result::tests::the_committed_live_lines_carry_only_rate_limit_fields` | ✅ | ✅ green |
| FAIL-06 | `resume --agent <same>` reruns a refused canary once; second refusal gates | unit + e2e | `pipeline_launch::tests::resume_with_the_same_agent_reruns_a_refused_canary_once`, `pipeline_launch::tests::resume_without_an_agent_still_refuses_a_refused_canary`, `failover_e2e`: `a_second_canary_refusal_for_the_same_agent_ends_at_a_gate` | ✅ | ✅ green |
| #272 | Classifier reads top-level fields only | unit | `agent_result::tests::the_single_document_classifier_reads_top_level_fields_only`, `agent_result::tests::only_top_level_rate_limit_events_and_results_decide_a_denial`, `agent_result::tests::the_single_document_retry_text_is_read_from_top_level_fields_only` | ✅ | ✅ green |
| #274 | Wrapper deprecated and still agrees with the classifier | unit + lint | `agent_result::tests::a_quota_denial_in_the_capture_is_visible_to_the_monitor`, `agent_result::tests::an_ordinary_capture_is_not_mistaken_for_a_quota_denial`; the `#[deprecated]` itself rests on the clippy gate (55-07 T3, 55-12) | ✅ | ✅ green |
| #287 | Hung health probe fails closed | unit | `agents::pi::tests::health_fails_closed_on_a_hung_probe`, `agents::hermes::tests::health_fails_closed_on_a_hung_probe`, `agents::tests::every_driver_health_returns_within_the_probe_bound`, `pipeline_launch::tests::a_hung_member_health_check_is_a_refused_handoff`, `preflight::tests::a_hung_health_check_in_preflight_emits_its_own_event` | ✅ | ✅ green |
| #323 | Codex primary hop; production gate render; infra ceiling | unit | `pipeline_launch::tests::a_codex_primary_hands_off_on_a_rate_limit`, `pipeline_outcomes::tests::the_rate_limit_gate_context_is_the_production_render`, `pipeline_launch::tests::a_failed_relaunch_one_short_of_the_infra_ceiling_gates` | ✅ | ✅ green |
| #548 | Same-group leftover killed before the bounded wait | integration | `monitor::tests::a_same_group_leftover_holding_stdout_is_killed_before_the_bounded_wait` | ✅ | ✅ green |
| D-01 (config) | Rotation list key and repeated flag; old key refused | unit + integration | `config::tests::fallback_agents_key_resolves_and_the_old_key_is_refused`, `commands::tests::status_shows_the_unused_and_spent_rotation`, `tests::start_accepts_a_repeated_fallback_agent_flag`, `devflow --test fallback_agent_config`: `fallback_flag_wins_over_the_config_key`, `the_old_fallback_agent_key_refuses_start_with_the_rename_message` | ✅ | ✅ green |
| D-01 | `devflow-core` change additive | tool | `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor`: exit 0, 208 checks pass, quoted in 55-01/05/06/07/09/12 SUMMARYs | n/a | ✅ green |
| FAIL-02 / D-08 (B1, 55-14) | A resume without `--agent` after a pause at a loop-back to Code routes the Code fix pass on utilization; below the threshold and after a same-stage pause it stays; all refused changes nothing | unit | `pipeline_launch::tests::a_resume_after_a_loop_back_pause_routes_code_on_utilization`, `pipeline_launch::tests::a_resume_after_a_code_gate_loop_back_pause_routes_code_on_utilization`, `pipeline_launch::tests::a_loop_back_pause_resume_below_the_threshold_stays`, `pipeline_launch::tests::a_same_stage_pause_resume_never_routes_on_utilization`, `pipeline_launch::tests::a_loop_back_pause_resume_with_every_member_refused_changes_nothing`, `pipeline_launch::tests::resume_after_a_loop_back_pause_relaunches_code_with_its_fix` | ✅ | ✅ green |
| D-17 / #287 (B2, 55-14) | A hung `resume --agent <other>` target writes one `agent_health_check_timed_out` (`during: resume`) at the pre-check and at the handoff check; an unhealthy target writes none; OPERATIONS.md names the case | unit | `pipeline_launch::tests::resume_agent_with_a_hung_target_emits_the_timeout_event`, `pipeline_launch::tests::a_resume_agent_target_hung_at_its_handoff_check_emits_the_timeout_event`, `pipeline_launch::tests::an_unhealthy_resume_agent_target_emits_no_timeout_event`, `devflow-core --lib`: `doc_check::operations_md_documents_the_fallback_agent_and_its_events` | ✅ | ✅ green |
| D-19 (#434) | Unused launch guard removed on a pushed agent-hooks branch with a PR | process | 55-13 Task 1 gates: denniyahh/agent-hooks PR #24 open at `58f3528`, `test` check passed; #434 comment posted. Merge, `chezmoi apply` and closing #434 are operator steps | n/a | ✅ green |

Targets: `pipeline_launch`, `pipeline_outcomes`, `pipeline_gate`, `commands`, `preflight` and `tests::` (main.rs) run under `-p devflow --bin devflow`; `agent_result`, `monitor`, `prompt`, `config` and `agents::*` under `-p devflow-core --lib`; `failover_e2e` and `fallback_agent_config` are `-p devflow --test <file>`. Each is run as `cargo nextest run -p <pkg> <target> --no-tests=fail -E 'test(=<path>)'`. Run 2026-12-16 by validate-phase: devflow-core lib 28/28, devflow bin 22/22, failover_e2e 5/5, fallback_agent_config 2/2. Re-audit 2026-12-16 at 6ed3b29 (after 55-14): the 10 B1/B2 tests one named command each, 1 passed each; whole targets `-p devflow-core --lib` 1519/1519, `-p devflow --bin devflow` 1185/1185 (3 ignored, none in this map), `failover_e2e` + `fallback_agent_config` 32/32 (2 ignored harness entries). Re-audit 2026-12-16 at 91221a5 (DevFlow Validate stage; no `crates/` change since 6ed3b29): `-p devflow-core --lib` 1519/1519, `failover_e2e` + `fallback_agent_config` 32/32, `-p devflow --bin devflow` 1184/1185 with every test in this map green. The one red, `pipeline_outcomes::tests::the_approve_path_takes_the_route_approve_route_names` (Phase 52 test, not in this map), hit `GateClosedAfterPublish` under whole-target load and passed 2/2 alone; filed as #579, outside Phase 55's requirements. Re-audit 2026-12-16 at c16c778 (DevFlow Validate stage; no `crates/` change since 91221a5): `-p devflow-core --lib` 1519/1519, `failover_e2e` + `fallback_agent_config` 32/32 (2 skipped), `-p devflow --bin devflow` 1185/1185 (3 skipped); #579 did not recur. Review WR-05 was settled in 55-UAT.md test 1 as a follow-up defect (#580), not a Phase 55 gap and not a missing test.

**#433 is measured at the diff review, not in Code** (55-REVIEWS.md item 13, operator 2026-12-15). The one timed
cargo-mutants run on the phase diff (D-19) belongs to the diff review after Code, run in a Linux container (the
project's pinned image) on the Mac. It is not a plan task, so it has no row in this map, no gate and no waiver here.
The hand-off and its reasons are in 55-RUN-NOTES.md (entry "#433 moved to the diff review").

*Status: ⬜ pending · ✅ green · ❌ red · ⚠️ flaky*

---

## Wave 0 Requirements

- [x] Committed live-shape fixtures under `crates/` (phase 44 line and one newer `unifiedWindows.*.status` line, with provenance; operator approved 2026-12-14)
- [x] Codex JSONL stub turn in `failover_e2e.rs` printing `error` + `turn.failed` with the U+2019 usage-limit message
- [x] A third rotation-member stub in `failover_e2e.rs`
- [x] Hanging-stub helper for health probes (reuse opencode's hung-probe pattern) and a shared bounded-probe helper

---

## Manual-Only Verifications

| Behavior | Requirement | Why Manual | Test Instructions |
|----------|-------------|------------|-------------------|
| Real (not synthetic) quota denial hands off live | FAIL-01 / FAIL-05 | Needs an actual exhausted quota | During dogfood, confirm a `.devflow/history/` denial archive and an `agent_handoff` event appear. Plan 55-12 Task 1 lists `.devflow/history/rate-limit-events/` and adds a real denial found there as a further fixture (D-14), or records that none was archived |

---

## Blocked on Missing Implementation

**Resolved 2026-12-16 by plan 55-14** (commits 0067992..eea7e27); both rows moved to the Per-Task Verification Map as green. Kept below as the record.

Verification (`55-VERIFICATION.md`, b2970dc, 13/15) found two implementation gaps after the first audit. Both are confirmed in code at 32f05b6..HEAD (no `crates/` change since). They are not Manual-Only: no human verified them, and the behaviour is not built. A test for either would be red until a gap-closure plan changes the implementation, so no nyquist auditor was spawned (operator decision 2026-12-16 via devflow_ask, option `blocked`, answered by denniyahh). Each row is the acceptance test for the `--gaps` replan.

| # | Requirement | Behaviour missing | Blocked by | Acceptance test (to add with the fix) | Status |
|---|-------------|-------------------|------------|----------------------------------------|--------|
| B1 | FAIL-02 / D-08 | A resume without `--agent` after a pause halt at the Validate→Code loop-back routes the Code fix pass on the finished Validate capture's utilization | `resume_loaded` routes only on `(None, Some(advance), Some(threshold))` (`pipeline_launch.rs:3356`); the loop-back pause halt sets no `until_halt_target`, so `resume_advance` returns `None` | Validate capture at 0.95 vs `rotate_at_utilization` 0.9, pause pending at the loop-back, resume without `--agent`: Code launches on the next member with one `agent_handoff` reason `utilization`; control: below the threshold stays | ✅ resolved (55-14) |
| B2 | D-17 / #287 (55-08) | `resume --agent <other>` refused on a health-check timeout writes one `agent_health_check_timed_out` (`during: resume`) event; OPERATIONS.md names that case | Both refusal branches return `resume_handoff_refused(...)` with no timeout check (`pipeline_launch.rs:3344`, `:3463`) | Hanging stub as the `--agent` target: refused, event written once, state unchanged; control: a non-timeout refusal writes no such event | ✅ resolved (55-14) |

---

## Validation Sign-Off

- [x] All tasks have `<automated>` verify or Wave 0 dependencies
- [x] Sampling continuity: no 3 consecutive tasks without automated verify
- [x] Wave 0 covers all MISSING references
- [x] No watch-mode flags
- [x] Feedback latency < 60s
- [x] `nyquist_compliant: true` set in frontmatter (B1, B2 closed by 55-14)

**Approval:** approved 2026-12-16 (validate-phase, no gaps found). Re-audit 2026-12-16 after verification: PARTIAL, 2 rows blocked on implementation (B1, B2). Re-audit 2026-12-16 after 55-14: compliant, 0 gaps. Re-audit 2026-12-16 at 91221a5: compliant, 0 gaps. Re-audit 2026-12-16 at c16c778: compliant, 0 gaps

## Validation Audit 2026-12-16

| Metric | Count |
|---|---|
| Gaps found | 0 |
| Resolved | 0 |
| Escalated | 0 |

## Validation Audit 2026-12-16

| Metric | Count |
|---|---|
| Gaps found | 2 |
| Resolved | 0 |
| Escalated | 0 |
| Blocked on implementation | 2 |

## Validation Audit 2026-12-16

| Metric | Count |
|---|---|
| Gaps found | 0 |
| Resolved | 2 |
| Escalated | 0 |

## Validation Audit 2026-12-16

| Metric | Count |
|---|---|
| Gaps found | 0 |
| Resolved | 0 |
| Escalated | 0 |
