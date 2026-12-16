---
phase: "55"
slug: "failover-generalized"
status: verified
# threats_open = count of OPEN threats at or above workflow.security_block_on severity (the blocking gate)
threats_open: 0
asvs_level: 1
created: "2026-12-16"
---

# Phase 55 — Security

> Per-phase security contract: threat register, accepted risks, and audit trail.

Register source: the `<threat_model>` blocks of 55-01..55-14-PLAN.md (authored at plan time). SUMMARY threat flags (55-07, 55-08, 55-11) report no new surface beyond the register. 55-14 (gap closure) added T-55-38..T-55-43, verified at L1 at HEAD `7951421`. Verification depth: ASVS L1 (grep-level evidence in code at HEAD `32f05b6`, plus SUMMARY evidence for the process threats of 55-12 and 55-13). `block_on: high`. T-55-31, T-55-35 and T-55-37 were retired with the removed #433 tasks (55-REVIEWS.md item 13) and are not in the register.

---

## Trust Boundaries

| Boundary | Description | Data Crossing |
|----------|-------------|---------------|
| operator CLI flags → run state | `--fallback-agent` values become the persisted rotation | agent names (typed `AgentKind`) |
| state file → runner | each launch reads the rotation from `.devflow/state-NN.json` | operator-owned local state |
| agent stdout → capture file | untrusted agent bytes become the verdict's evidence | untrusted agent output |
| agent output → classifier | agent text and subagent events share the capture with CLI-set fields | untrusted agent output |
| supervisor → agent CLI health probe | external binaries the supervisor waits on | process exit / stdout |
| devflow.toml → start | a repository file sets a standing rotation and the utilization threshold | repository config |
| persisted state → agent prompt | text built from state reaches a new agent's instructions | enum-derived text only |
| capture line → archive file | an agent-influenced JSON line becomes a file under `.devflow/history/` | file name and content |
| classifier verdict → agent switch | a RateLimited verdict spends a rotation member | run control |
| capture telemetry → routing | agent-stream numbers decide whether the next stage changes agent | untrusted numbers |
| operator resume → canary evidence | an operator action clears recorded delivery evidence | run control |
| published crate API → downstream | `devflow-core` is on crates.io | public API |
| agent → shared hook source / agent-hooks remote / GitHub issues | 55-13's guard removal, branch push, PR and #434 comment | hook source, remote refs, comment text |

---

## Threat Register

| Threat ID | Category | Component | Severity | Disposition | Mitigation | Status |
|-----------|----------|-----------|----------|-------------|------------|--------|
| T-55-01 | Elevation | rotation selection | medium | mitigate | `doc_check::no_environment_variable_selects_the_fallback_agent` (crates/devflow-core/src/doc_check.rs:1992) | closed |
| T-55-02 | Denial of service | rotation walk | medium | mitigate | `hand_off_agent` pops the target (pipeline_launch.rs); test `the_next_rotation_member_is_selected_at_every_stage` | closed |
| T-55-03 | Tampering | `.devflow/state-NN.json` | low | accept | Accepted risk AR-55-01; typed serde `AgentKind` parsing | closed |
| T-55-04 | Spoofing | capture classification | high | mitigate | `append_pending_bytes`, `withdraw_denial_suppression_if_torn` (monitor.rs:866, :2026); tests `a_denial_followed_by_a_torn_line_at_the_idle_timeout_is_recorded_not_suppressed`, `a_partial_line_held_by_an_escaped_process_is_torn` | closed |
| T-55-05 | Denial of service | reader thread / bounded close | medium | mitigate | `READER_DRAIN_WAIT`, `write_capture_line` (monitor.rs); test `a_capture_lock_held_past_the_deadline_appends_nothing_and_returns_on_time` | closed |
| T-55-06 | Spoofing | Codex quota match | high | mitigate | test `agent_authored_codex_item_text_never_classifies_a_quota` (agent_result.rs) | closed |
| T-55-07 | Spoofing | single-document classifier | high | mitigate | `is_top_level` gate (agent_result.rs:285, :1255); test `subagent_result_event_never_decides_the_verdict` | closed |
| T-55-29 | Spoofing | retry text → gate `not_before` | medium | mitigate | test `the_single_document_retry_text_is_read_from_top_level_fields_only` (agent_result.rs) | closed |
| T-55-08 | Denial of service | pi/hermes health probes | high | mitigate | `opencode::spawn_with_timeout` in pi.rs:145, hermes.rs:61; tests `health_fails_closed_on_a_hung_probe` (pi, hermes) | closed |
| T-55-09 | Information disclosure | health error text | low | mitigate | message is `"{HEALTH_CHECK_TIMED_OUT}: `{command}` did not finish within {}s"` (agents/mod.rs:330): command and bound only | closed |
| T-55-10 | Tampering | `fallback_agents` parsing | medium | mitigate | typed `AgentKind` parse per member, `FallbackAgentsKey` deserialization refuses non-lists (config.rs:630-640) | closed |
| T-55-11 | Repudiation | old `fallback_agent` key | medium | mitigate | `OLD_FALLBACK_KEY_REFUSAL` returned when the old key is present (config.rs:630) | closed |
| T-55-12 | Tampering | handoff block | medium | mitigate | `handoff_block(from: AgentKind, cause: HandoffCause)` formats only the two enums (prompt.rs:384) | closed |
| T-55-13 | Tampering | prompt order | low | mitigate | handoff block pushed after the override block (pipeline_launch.rs:197-208) | closed |
| T-55-14 | Tampering | archive file name | high | mitigate | test `an_unsafe_uuid_falls_back_to_the_line_hash` (agent_result.rs) | closed |
| T-55-15 | Spoofing | archive selection | medium | mitigate | `is_top_level` filter; test `a_subagent_denial_event_is_not_archived` (agent_result.rs:8934) | closed |
| T-55-16 | Information disclosure | committed newer-shape fixture | medium | mitigate | test `the_committed_live_lines_carry_only_rate_limit_fields` (agent_result.rs) | closed |
| T-55-17 | Denial of service | rotation walk | high | mitigate | `handle_exhausted_rotation_outcome` ends at a gate (pipeline_outcomes.rs:157); tests `a_resume_whose_every_member_is_refused_is_refused_before_any_write`, `utilization_with_every_member_refused_waits_at_a_plain_gate` | closed |
| T-55-18 | Repudiation | hops and refusals | medium | mitigate | `agent_handoff_refused`, `agent_health_check_timed_out` events emitted in pipeline_launch.rs / preflight.rs, pinned by doc_check | closed |
| T-55-19 | Denial of service | member health check at a handoff | high | mitigate | bounded probe (T-55-08); test `a_hung_rotation_member_is_refused_as_a_timeout` (preflight.rs:3919) | closed |
| T-55-20 | Spoofing | utilization reader | medium | mitigate | top-level `rate_limit_event` only; threshold tests in pipeline_gate.rs:3890-4072 | closed |
| T-55-21 | Tampering | `rotate_at_utilization` | low | mitigate | `x.is_finite() && 0.0 < x && x < 1.0` (config.rs:700); test `rotate_at_utilization_key_resolves_and_out_of_range_is_refused` | closed |
| T-55-22 | Denial of service | canary re-run | medium | mitigate | `refuse_recorded_canary_for_resume` (pipeline_launch.rs:3672); e2e `a_second_canary_refusal_for_the_same_agent_ends_at_a_gate` (tests/failover_e2e.rs:1181) | closed |
| T-55-23 | Repudiation | canary clear | low | mitigate | `canary_cleared_by_resume` event (pipeline_launch.rs, failover_e2e.rs, doc_check) | closed |
| T-55-24 | Spoofing | foreign capture | medium | mitigate | test `a_capture_left_by_another_agent_never_routes` (pipeline_gate.rs) | closed |
| T-55-25 | Tampering | loop-back prompt | medium | mitigate | test `a_utilization_handoff_at_the_loop_back_renders_the_new_drivers_prompt` (pipeline_gate.rs:4181) | closed |
| T-55-26 | Repudiation | early routing | medium | mitigate | `utilization_check_skipped` event (pipeline_launch.rs, doc_check) | closed |
| T-55-30 | Denial of service | resume advance + utilization handoff | medium | mitigate | tests `a_utilization_handoff_on_resume_advances_and_hands_off_in_one_write`, `a_same_stage_resume_never_routes_on_utilization` (pipeline_launch.rs) | closed |
| T-55-27 | Tampering | devflow-core public API | medium | mitigate | 55-12-SUMMARY: `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor`, 208 checks pass, exit 0; `#[deprecated]` items kept (config.rs:522, state.rs:301, :315, agent_result.rs:2403) | closed |
| T-55-28 | Repudiation | operator docs | low | mitigate | doc_check tests `operator_docs_describe_a_rotation_not_a_code_only_fallback` (doc_check.rs:936), `operations_md_documents_the_fallback_agent_and_its_events` (:987) | closed |
| T-55-32 | Tampering | shared bash-command-guard | medium | mitigate | 55-13-SUMMARY: step-5 control failed exactly the two launch must-trip tests; one commit 58f3528 on PR denniyahh/agent-hooks#24, CI green, not merged | closed |
| T-55-33 | Information disclosure | #434 comment, PR body, commit message | low | mitigate | 55-13-SUMMARY: bodies via `--body-file` / `commit -F`, built from check, pytest, CI, branch, SHA, URL; gitleaks clean | closed |
| T-55-34 | Tampering | scratch-directory deletion | low | mitigate | 55-13-SUMMARY: literal mktemp path removed (`/tmp/gsd-exec-55/55-13/p55-434.ECna41`), agent-hooks worktree kept | closed |
| T-55-36 | Tampering | agent-hooks remote refs | medium | mitigate | 55-13-SUMMARY: `git push -u origin refactor/remove-before-code-guard` without force; one PR against main; no merge, auto-merge or reviewers | closed |
| T-55-38 | Repudiation | `resume --agent <other>` refusal branches | medium | mitigate | both branches return `refuse_resume_handoff(...)` (pipeline_launch.rs:3374, :3511; fn at :2452); tests `resume_agent_with_a_hung_target_emits_the_timeout_event`, `a_resume_agent_target_hung_at_its_handoff_check_emits_the_timeout_event` | closed |
| T-55-39 | Repudiation | `refuse_resume_handoff` | low | mitigate | event keyed on `agents::health_check_timed_out(refusal.reason())` (pipeline_launch.rs:2459); control `an_unhealthy_resume_agent_target_emits_no_timeout_event` | closed |
| T-55-40 | Tampering | `resume_loaded` utilization routing | medium | mitigate | `crosses_boundary = advance.is_some() \|\| paused_at_a_loop_back_to_code(&state)` (pipeline_launch.rs:3395); controls `a_same_stage_pause_resume_never_routes_on_utilization`, `a_same_stage_resume_never_routes_on_utilization` | closed |
| T-55-41 | Denial of service | loop-back resume, every member refused | low | mitigate | test `a_loop_back_pause_resume_with_every_member_refused_changes_nothing` | closed |
| T-55-42 | Tampering | `resume_advance` reading the loop-back Code target | medium | mitigate | `.filter(\|to\| *to != state.stage)` under `pause_fired` (pipeline_launch.rs:3658-3662); test `resume_after_a_loop_back_pause_relaunches_code_with_its_fix` | closed |
| T-55-43 | Tampering | Code target left after the loop-back resume | low | mitigate | target read only under `pause_fired`/`until_cap_fired`; `prepare_loop_back_to_code` writes `Some(Stage::Code)` with the pause halt (pipeline_gate.rs:689); control `a_same_stage_pause_resume_never_routes_on_utilization` | closed |
| T-55-SC | Tampering | npm/pip/cargo installs | low | accept | Accepted risk AR-55-02; no package installed, no manifest dependency change in any plan | closed |

*Status: open · closed · open — below high threshold (non-blocking)*
*Severity: critical > high > medium > low — only open threats at or above workflow.security_block_on count toward threats_open*
*Disposition: mitigate (implementation required) · accept (documented risk) · transfer (third-party)*

---

## Accepted Risks Log

| Risk ID | Threat Ref | Rationale | Accepted By | Date |
|---------|------------|-----------|-------------|------|
| AR-55-01 | T-55-03 | Local state is operator-owned (operator rule: local access is already trusted); typed serde parsing of `AgentKind` rejects unknown agents | plan-time disposition, 55-01-PLAN.md threat model | 2026-12-16 |
| AR-55-02 | T-55-SC | No plan installs a package or adds a manifest dependency; 55-13 resolves pytest through uv's cache as the agent-hooks README prescribes | plan-time disposition, every 55-NN-PLAN.md threat model | 2026-12-16 |

*Accepted risks do not resurface in future audit runs.*

---

## Security Audit Trail

| Audit Date | Threats Total | Closed | Open | Run By |
|------------|---------------|--------|------|--------|
| 2026-12-16 | 35 | 35 | 0 | /gsd-secure-phase 55 (verify:post hook, L1 grep short-circuit; auditor not spawned per workflow Step 3) |
| 2026-12-16 | 41 | 41 | 0 | /gsd-secure-phase 55 re-run after gap closure 55-14 (verify:post hook, L1 grep short-circuit; T-55-38..T-55-43 added) |

---

## Sign-Off

- [x] All threats have a disposition (mitigate / accept / transfer)
- [x] Accepted risks documented in Accepted Risks Log
- [x] `threats_open: 0` confirmed
- [x] `status: verified` set in frontmatter

**Approval:** verified 2026-12-16

## Security Audit 2026-12-16

| Metric | Count |
|---|---|
| Threats found | 41 |
| Closed | 41 |
| Open | 0 |
