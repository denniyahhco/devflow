---
phase: "55"
slug: "failover-generalized"
# status lifecycle: draft (seeded by plan-phase) → validated (set by validate-phase §6)
# audit-milestone §5.5 distinguishes NOT-VALIDATED (draft) from PARTIAL (validated + nyquist_compliant: false) (#2117)
status: draft
nyquist_compliant: false
wave_0_complete: false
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
| `cargo mutants --list` and a tracer run over one listed position per package through mac-run (tracer capped at 3000 s); `cargo mutants --in-diff` through mac-run on the tracer's host (capped at 6300 s); the agent-hooks pytest suite (about 25 s) and the PR's CI | 55-13 T1, T3, T2 | D-19 (#433, #434), added by the 2026-12-15 replan and revised after its plan checks (iterations 1 and 2): the mutation listing, tracer and run and the hook suite run in the task's action as its deliverable, the long runs in the background with foreground polls of at most 540 s (a refused poll leaves the run to its cap and is recorded); each task's `<automated>` gate only reads the record they leave (55-MUTANTS.md, the agent-hooks PR and its CI checks on GitHub, the issue comments) |

---

## Per-Task Verification Map

Filled in from the PLAN.md task `<automated>` commands. Requirement-level map (from research):

| Requirement | Behavior | Test Type | Automated Command (proposed) | File Exists | Status |
|-------------|----------|-----------|------------------------------|-------------|--------|
| FAIL-01 | Rotation of length one = Phase 51 single hop (control) | e2e | `cargo nextest run -p devflow --test failover_e2e --no-tests=fail -E 'test(=a_rate_limited_claude_run_hands_off_to_codex_and_completes_code)'` | ✅ (adjust) | ⬜ pending |
| FAIL-01 | No rotation → first denial ends at the gate (control) | e2e | `… --test failover_e2e … -E 'test(=a_rate_limited_claude_run_without_a_fallback_waits_at_a_gate)'` | ✅ | ⬜ pending |
| FAIL-01 | Denial at Plan / Validate hands off; two hops; exhausted rotation gate; refused member falls through | unit + e2e | `pipeline_launch::tests::*`, `pipeline_outcomes::tests::*`, `failover_e2e` two-hop test | ❌ W0 | ⬜ pending |
| FAIL-01 / D-07b | Codex `turn.failed` usage limit → `RateLimited`; ordinary `turn.failed` stays `Failed` | unit | `cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=agent_result::tests::a_codex_usage_limit_turn_failed_is_rate_limited)'` | ❌ W0 | ⬜ pending |
| FAIL-02 | Utilization over threshold hands next stage on; below keeps agent; stale windows (`resetsAt <= now`) ignored | unit | `pipeline_gate::tests::*`, `agent_result::tests::stage_utilization_*` | ❌ W0 | ⬜ pending |
| FAIL-03 | Handoff prompt block verbatim; none on first launch; survives restart after handoff commit | unit + e2e | `prompt::tests::the_handoff_block_*`, `pipeline_launch::tests::a_resume_after_the_handoff_commit_*` | ❌ W0 | ⬜ pending |
| FAIL-04 | Both torn orders → torn; paired complete-line controls → `RateLimited` | integration | `monitor::tests::a_partial_line_*`, `monitor::tests::a_complete_denial_*` | ❌ W0 | ⬜ pending |
| FAIL-05 | First non-allowed event archived once; `allowed` not; survives prune; fixtures match live field set (both shapes) | unit | `agent_result::tests::the_first_denial_event_*`, `…denial_fixtures_carry_the_live_rate_limit_event_field_set` | ❌ W0 | ⬜ pending |
| FAIL-06 | `resume --agent <same>` reruns a refused canary once and says so; second refusal ends at a gate | unit + e2e | `pipeline_launch::tests::resume_with_the_same_agent_*`, `failover_e2e` second-refusal test | ❌ W0 | ⬜ pending |
| #272 / #274 / #287 / #323 / #548 | Classifier top-level only; wrapper deprecated; hung health probe fails closed; test gaps; #548 confirm | unit | see 55-RESEARCH.md map | ❌ W0 | ⬜ pending |
| D-01 | `devflow-core` change additive | tool | `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` | n/a | ⬜ pending |
| D-19 (#433, #434) | One timed `cargo mutants --in-diff` run on the phase diff, after a tracer proved on the same host the baseline of every package the run baselines, recorded with its survivors for the diff review; the unused launch guard removed from the agent-hooks source on a pushed branch with a PR (operator answer `push-and-pr`, 2026-12-15), since this file has no heading the guard reads | process | the four `<automated>` gates of 55-13 (55-MUTANTS.md tracer fields, `listed_packages` equal to `tracer_packages`, and code_head; the agent-hooks PR's shape and head files and the #434 comment; the PR's CI checks; the measured run and the #433 comment) | ❌ (55-13) | ⬜ pending |

*Status: ⬜ pending · ✅ green · ❌ red · ⚠️ flaky*

---

## Wave 0 Requirements

- [ ] Committed live-shape fixtures under `crates/` (phase 44 line and one newer `unifiedWindows.*.status` line, with provenance; operator approved 2026-12-14)
- [ ] Codex JSONL stub turn in `failover_e2e.rs` printing `error` + `turn.failed` with the U+2019 usage-limit message
- [ ] A third rotation-member stub in `failover_e2e.rs`
- [ ] Hanging-stub helper for health probes (reuse opencode's hung-probe pattern) and a shared bounded-probe helper

---

## Manual-Only Verifications

| Behavior | Requirement | Why Manual | Test Instructions |
|----------|-------------|------------|-------------------|
| Real (not synthetic) quota denial hands off live | FAIL-01 / FAIL-05 | Needs an actual exhausted quota | During dogfood, confirm a `.devflow/history/` denial archive and an `agent_handoff` event appear. Plan 55-12 Task 1 lists `.devflow/history/rate-limit-events/` and adds a real denial found there as a further fixture (D-14), or records that none was archived |

---

## Validation Sign-Off

- [ ] All tasks have `<automated>` verify or Wave 0 dependencies
- [ ] Sampling continuity: no 3 consecutive tasks without automated verify
- [ ] Wave 0 covers all MISSING references
- [ ] No watch-mode flags
- [ ] Feedback latency < 60s
- [ ] `nyquist_compliant: true` set in frontmatter

**Approval:** pending
