# Phase 55 code review — challenge lens, 2026-12-17

Reviewed: `feature/phase-55` at 6611128 against base 997aa31 (crates/, OPERATIONS.md, README.md, ARCHITECTURE.md, docs/; 29 files, +11210 −3125), in a `git archive` snapshot.
Lanes: codex (gpt-6.2-sol, high), DeepSeek (pi, deepseek-flash), Antigravity (agy, gemini-4-neon-high, high). All three returned; none dropped. Started 19:23 ET, before DeepSeek peak hours.
Excluded as known: WR-05 (#580), #581, WR-02 (#582), WR-04 (#583), #574, #575, IN-07, and everything in 55-REVIEW.md.

Each item below was checked against the cited source by the orchestrating session (Claude Opus 5.5) unless marked "not reproduced".

## Confirmed — Phase 55 behaviour contradicts its own contract

1. **FAIL-03: a Code→Code loop-back clears the handoff note** (DeepSeek 1). `prepare_loop_back_to_code` sets `s.handoff_note = None` for every loop-back (pipeline_gate.rs:679), including a Code-gate quick/verify-work fix that stays in Code. state.rs:415-423 and 55-06-PLAN ("Do not clear it on a same-stage relaunch") say a same-stage relaunch keeps it. After claude→codex at Code and a Code-gate reject, codex's fix pass runs with no "do not discard the previous agent's uncommitted work" block. Contradicts the 55-06 safety prohibition signed off at the Validate gate.
2. **The utilization-exhausted gate reads as a rate limit** (Antigravity 3). `handle_utilization_exhausted` opens it with `GateLabel::rate_limit(None)` (pipeline_outcomes.rs:220), so `devflow wait` prints "rate-limited in <stage>" and exits 1 (wait.rs:774) and `devflow status` says "rate limited" (commands.rs:4491-4494), although no denial happened.
3. **`resume --agent <same>` clears the canary refusal before the launch, with no rollback** (Antigravity 5). The final commit sets `canary = None` (pipeline_launch.rs:3590-3604); a later launch failure goes through `re_mark_stopped_after_failed_launch` (:2931-2962), which restores the stop but not `canary`, so a later plain `resume` is no longer refused.
4. **A Codex quota denial loses to the Codex idle watchdog** (codex 2). Codex is the only `capture_idle_enabled` agent (pipeline_launch.rs:813); the idle check's denial test `classify_capture_denial` reads only Claude events (agent_result.rs:2535), so a Codex `turn.failed` quota denial followed by a hang writes an idle-timeout record, which `evaluate_layer1` returns first (:2707). Not reproduced.
5. **A `fallback_agents` member cannot be started as the run's agent** (Antigravity 7). With no `--fallback-agent`, `start` always loads the key (commands.rs:386-400) and `validate_fallback_reason` refuses a member equal to `--agent` (preflight.rs:947-952); there is no flag to start with no rotation. With this repo's `fallback_agents = ["codex"]`, `devflow start --agent codex` is refused.

## Confirmed — capture and monitor edges (FAIL-04 area)

6. **After the bounded close, the detached reader accumulates instead of discarding** (DeepSeek 2). monitor.rs:1175-1182 keeps extending `pending` with no check that the capture closed; ARCHITECTURE.md:341 says it discards. A no-newline stream from an escaped process grows memory for the runner's life.
7. **Close/reader interleaving can lose the torn tail or a complete line** (DeepSeek 3, schedule-dependent). Bytes returned by `fill_buf` but not yet published to `pending` when `close_shared_capture` runs (monitor.rs:843-856) never reach the capture; a line completed after the close is dropped by `complete_stream_line` (slot `None`). Not reproduced.
8. **Stage finalization reads the capture even when the close failed** (DeepSeek 5). monitor.rs:1689-1703 runs the torn-suppression withdrawal and the denial archive unconditionally, also on `closed: false`.
9. **The first denial is archived only at stage finalization** (codex 3). The only production call is monitor.rs:1697; a runner crash, then a resume, archives the capture via `archive_prior_capture` and `prune_history` without extracting the denial (D-13).

## Confirmed — lower severity

10. **Double health check on `resume --fallback-agent`** (DeepSeek 4, Antigravity 6.2): `refuse_fallback_for_resume` → `validate_fallback_reason` → `health()`, then `walk_rotation` → `hand_off_agent` → `health()` again, contradicting pipeline_launch.rs:2583 ("checked once"). The covering test passes `fallback_agents: vec![]`.
11. **A committed hop whose relaunch preflight fails is not `agent_handoff_relaunch_failed`** (Antigravity 2, 6.1): `begin_runner_stage` errors (pipeline_launch.rs:1603-1605) and `run_preflight` refusals after the hop (:2047, :2556) bypass `failed_start`. Related to #583.
12. **An approved external verification probe preempts failover** (codex 1): Layer 0 returns `Failed` before Layer 1 sees a denial (agent_result.rs:3446). Layer order predates the phase.
13. **A probe whose leader exits with a live group member is logged as a timeout** (codex 4): opencode.rs:411-428 returns `TimedOut` on the first poll, which becomes `agent_health_check_timed_out` ("did not finish within its 5 s bound").
14. **Event order contradicts OPERATIONS.md:944** (DeepSeek 6): the walk emits `agent_handoff_refused` before `agent_health_check_timed_out` (pipeline_launch.rs:2615-2636); the doc says the timeout is "followed by its agent_handoff_refused".
15. **Tests without a working control**: `a_complete_denial_held_by_an_escaped_process_is_rate_limited` writes the denial twice, so deleting the line under test still passes (codex 5, monitor.rs:6930); `every_driver_health_returns_within_the_probe_bound` discards `health()`'s result and `continue`s when no stub ran (Antigravity 4, agents/mod.rs:471, :493-495).

## Suspected / not verified

- Torn JSON reaching `detect_codex_rate_limit` (Antigravity 1): the last fallback in `evaluate_layer1` (agent_result.rs:2720) matches "usage limit"/"rate limit"/429 in any line, torn JSON included, when every parser above returned `None` (for example a Claude capture whose init line tore). Plausible from the code; not reproduced.
- A stalled capture filesystem defeating the bounded close (codex, speculation); Codex ISO-style reset text parsed as UTC (DeepSeek, speculation); archive de-duplication keyed on the start millisecond (DeepSeek, speculation); seccomp/`/proc` false timeouts (Antigravity, speculation).

## Triage (operator, 2026-12-16)

Reproduced in a scratch copy of 6611128: items 1, 4 and 5, and the torn-JSON scan (moved from suspected to
confirmed; it predates the phase). The operator chose to fix everything except item 7, item 12 and the unverified
Codex denial prefixes, which are filed as issues. Plan and status:
`.planning/phases/55-failover-generalized/55-POST-REVIEW-FIXES.md`.

## Agreement
Items 10 and 11 were reported by two lanes. Every other confirmed item came from one lane; the lanes overlapped little, which matches the skill's note that they are complementary.
