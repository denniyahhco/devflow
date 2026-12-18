## CONFIRMED

### 1. Torn JSON lines still classify as `RateLimited` via `detect_codex_rate_limit`
- **Files:** [agent_result.rs:315-323](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agent_result.rs#L315-L323), [agent_result.rs:357-368](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agent_result.rs#L357-L368), [agent_result.rs:1001-1006](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agent_result.rs#L1001-L1006), [agent_result.rs:1658-1677](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agent_result.rs#L1658-L1677), [agent_result.rs:2711-2721](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agent_result.rs#L2711-L2721)
- **Contradiction:** `55-CONTEXT.md` (Phase Boundary, D-12) and [OPERATIONS.md:924](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/OPERATIONS.md#L924) claim `"The capture classifier never mistakes a torn line for a rate limit"` / `"the stage is never classified as rate-limited"`.
- **Quoted code:**
  - `parse_claude_event_result` (`:1660`) gates on `is_claude_event_stream(&capture.events)` (`:1001-1006`), which requires a parsed `{"type":"system","subtype":"init"}` line, ignoring `classify()`'s `LineShape::TornJson` detection (`:1178-1225`).
  - `evaluate_layer1` (`:2720`) falls through to `detect_codex_rate_limit(&stdout)`:
    ```rust
    let stdout: String = stdout
        .lines()
        .filter(|line| {
            serde_json::from_str::<serde_json::Value>(strip_corruption_padding(line))
                .map(|v| !v.is_object())
                .unwrap_or(true)
        })
        .collect::<Vec<_>>()
        .join("\n");
    ```
    Because a torn JSON object fails `serde_json::from_str`, `.unwrap_or(true)` keeps it as plain text; `:326` (`"try again at "`) and `:357` (`"usage limit"`, `"rate limit"`, `standalone_429`) then match it.
- **Concrete failure scenario:** A capture whose `init`/`thread.started` line tore or was never flushed—or a torn single-document Claude envelope such as `{"type":"result","subtype":"error_rate_limit","message":"rate limit` or a torn `{"type":"error","message":"You've hit your usage limit` or a torn `item.completed` echoing `429`—returns `None` from `detect_claude_rate_limit`, `parse_claude_event_result`, and `parse_codex_event_result`, then hits `detect_codex_rate_limit` and returns `Some(AgentResult { status: AgentStatus::RateLimited, ... })`, triggering an automatic failover hop or rate-limit gate on a torn JSON line.

### 2. `run_one_stage` drops `agent_handoff_relaunch_failed` when `begin_runner_stage` fails after a rate-limit handoff
- **Files:** [pipeline_launch.rs:1603-1605](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L1603-L1605), [pipeline_launch.rs:1650-1661](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L1650-L1661), [pipeline_launch.rs:1674-1702](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L1674-L1702), [pipeline_launch.rs:1786-1810](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L1786-L1810), [pipeline_launch.rs:2548-2563](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L2548-L2563)
- **Quoted code:**
  - `fail_over_on_rate_limit` (`:2553`) sets `launch.relaunch = Some(relaunch)` so `"a start the runner cannot make names it (failed_start)"`.
  - In `run_one_stage` (`:1603-1605`):
    ```rust
    if let Err(err) = begin_runner_stage(&launch) {
        return Ok(Err(err));
    }
    ```
    `launch.relaunch` is not extracted until `:1610` and `failed_start` is only called on `monitor::run_stage` errors (`:1650-1661`).
- **Concrete failure scenario:** After a rate-limit handoff commits (`claude -> codex`) and returns `StageLaunch` with `relaunch: Some(...)`, `begin_runner_stage` fails on `archive_prior_capture` (`:1788`, e.g., I/O error or unwritable `.devflow/history/phase-NN`) or `launch_cache_dir()` (`:1789`). `run_one_stage` returns `Ok(Err(err))` directly to `settle_advance` (`:1446-1447`) -> `recover_failed_advance` (`:1699`), which emits `runner_advance_failed` instead of `agent_handoff_relaunch_failed` and loses `from_agent`, `to_agent`, and the originating rate-limit reason in both `events.jsonl` and the infra gate context. (Distinct from WR-04, which is the utilization handoff path.)

### 3. The utilization-exhausted gate reuses `GateKind::RateLimit`, making `devflow wait` and `devflow status` falsely report a rate-limit denial
- **Files:** [pipeline_outcomes.rs:189-224](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_outcomes.rs#L189-L224), [wait.rs:105](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/wait.rs#L105), [wait.rs:774](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/wait.rs#L774), [commands.rs:4489-4494](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/commands.rs#L4489-L4494)
- **Contradiction:** `handle_utilization_exhausted` (`:189-195`) deliberately removes rate-limit wording from `gate.context` `"since no limit was hit (operator decision 2026-12-16, 55-11)"`, yet opens the gate with `GateLabel::rate_limit(None)` (`:220`), i.e. `GateKind::RateLimit`.
- **Quoted code:**
  - `wait.rs:774`: `StopKind::RateLimitGate => format!("rate-limited in {stage}, waiting at its gate")`
  - `commands.rs:4491-4494`: `PendingGate::Read { kind: Some(GateKind::RateLimit), .. } => "rate limited"`
- **Concrete failure scenario:** Plan finishes cleanly on Claude with utilization `0.95 >= 0.90` and every rotation member (`codex`, `pi`) is refused at the Code boundary. `handle_utilization_exhausted` opens the blocking gate. `devflow wait` (and the follow tail of `devflow start`/`resume`/`gate approve`) prints `"phase N: rate-limited in code, waiting at its gate — ..."` and exits `1`, and `devflow status` headlines the run as `"rate limited"`, even though no quota denial occurred.

### 4. Non-falsifiable test `every_driver_health_returns_within_the_probe_bound` ignores `health()` outcomes and skips unexecuted stubs
- **File:** [agents/mod.rs:435-503](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agents/mod.rs#L435-L503)
- **Quoted code:**
  - Line `:471`: `let _ = driver_for(kind).health(&state);`
  - Lines `:493-495`:
    ```rust
    let Some(pid) = hanging_stub_pid(stub_dir.path(), program(kind)) else {
        continue;
    };
    ```
- **Concrete falsifiability failure:** The test has no assertion that probing drivers (`OpenCode`, `Pi`, `Hermes`) actually invoked their stub, timed out, or returned `Err` with `HEALTH_CHECK_TIMED_OUT`. If a driver's `health()` override is accidentally deleted (falling back to the trait default `Ok(())`), or if `spawn_with_timeout` immediately fails with `ENOENT`/`EPERM` before launching the stub, `started.elapsed() < bound` passes in <1 ms, `let _ = ...` discards the result, and `hanging_stub_pid(...)` returns `None` and silently `continue`s.

### 5. `resume --agent <same>` erases `state.canary` before launch checks, with no rollback if launch fails
- **Files:** [pipeline_launch.rs:2840-2885](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L2840-L2885), [pipeline_launch.rs:2931-2959](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L2931-L2959), [pipeline_launch.rs:3590-3604](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L3590-L3604), [pipeline_launch.rs:3747-3767](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L3747-L3767)
- **Quoted code:**
  - `resume_loaded` commits `if rerun_canary { s.canary = None; }` (`:3590-3592`) and emits `canary_cleared_by_resume` (`:3594-3604`) *before* returning to `resume_with_fallback`.
  - `resume_with_fallback` only then runs `ensure_agent_binary`, `ensure_ask_registration`, `archive_prior_capture`, and `launch_runner_unit` (`:2865-2870`).
  - On failure, `re_mark_stopped_after_failed_launch` (`:2942-2959`) rolls back `s.reviews_pass = false` (`:2954`) but never restores `s.canary`.
- **Concrete failure scenario:** A run stops with `canary: Some(CanaryOutcome::Absent)`. The operator runs `devflow resume --phase N --agent claude` from a shell where `claude` is missing from `PATH` or `systemd-run` fails transiently. The launch fails, `state.stopped` is re-set, and `state.canary` remains `None` permanently. A subsequent *plain* `devflow resume --phase N` (no `--agent`) is no longer refused by `refuse_recorded_canary_for_resume` (`:3754`), and `devflow status` (`commands.rs:3264`) drops the canary-refusal recovery hint.

### 6. Double `driver.health()` probing creates a TOCTOU failure window on failover and contradicts the single-check invariant on `resume --fallback-agent`
- **Files:** [pipeline_launch.rs:2047](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L2047), [pipeline_launch.rs:2398-2401](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L2398-L2401), [pipeline_launch.rs:2510-2556](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L2510-L2556), [pipeline_launch.rs:3338](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L3338), [pipeline_launch.rs:3411-3431](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L3411-L3431), [pipeline_launch.rs:8066-8117](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L8066-L8117), [preflight.rs:960-968](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/preflight.rs#L960-L968), [preflight.rs:1480](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/preflight.rs#L1480)
- **Contradiction & TOCTOU hazard:**
  1. On a live rate-limit failover (`fail_over_on_rate_limit`, `:2510` -> `hand_off_agent` -> `:2398`) or boundary utilization hop (`pipeline_gate.rs:311` / `:599`), `hand_off_agent` runs `driver.health(&candidate)` and commits the hop (spending the previous agent and popping the target from `fallback_agents`). Immediately afterwards, `launch_stage` (`:2548` / `pipeline_gate.rs:313`) calls `run_preflight` (`:2047`), which invokes `driver.health(state)` a **second** time (`preflight.rs:1480`). If that second check fails or hits the 5 s timeout, the run cannot fall through to the next rotation member—the hop is already committed—so `run_preflight` opens a preflight gate (or aborts at `MAX_PREFLIGHT_RETRIES`) and `launch_stage` returns `Ok(None)`, hitting `:2556` (`Ok(None) => Ok(None)`) with no `agent_handoff_relaunch_failed` event.
  2. On `devflow resume --phase N --fallback-agent pi` across a high-utilization boundary, `resume_loaded` calls `refuse_fallback_for_resume` -> `validate_fallback_rotation` -> `PiDriver::health` (`:3338`), and then calls `walk_rotation` -> `hand_off_agent` -> `PiDriver::health` (`:3417`) a second time—contradicting the comment at `:3411-3412` (`"no pre-check. Each member is checked once, inside hand_off_agent"`). Test `a_utilization_handoff_on_resume_advances_and_hands_off_in_one_write` (`:8066-8117`) misses this because `:8090` passes `fallback_agents = vec![]`.

### 7. `devflow start` has no CLI opt-out from `devflow.toml`'s `fallback_agents` when starting on a listed agent, and prints armed-rotation notices before later refusals
- **Files:** [commands.rs:386-458](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/commands.rs#L386-L458), [main.rs:138-139](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/main.rs#L138-L139), [preflight.rs:947-952](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/preflight.rs#L947-L952), [preflight.rs:995-999](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-cli/src/preflight.rs#L995-L999)
- **Concrete failure scenarios:**
  1. **Unusable team config when switching primary agent:** A repo tracks `fallback_agents = ["codex"]` in `devflow.toml` (the documented single-fallback shape). When Claude is out of quota and only Claude and Codex are installed, the operator runs `devflow start --phase N --agent codex` with no `--fallback-agent`. Because `flags.is_empty()` (`commands.rs:390`) always loads `devflow.toml`'s list and `--fallback-agent` accepts only `AgentKind` (`main.rs:139`, no empty/none override), `validate_fallback_rotation` refuses the start (`codex cannot be the run's own agent (codex)`). The operator cannot launch Codex with no rotation without dirtying the tracked `devflow.toml`.
  2. **Premature output on refused starts:** `commands.rs:410-426` writes `fallback rotation after ...` and `note: fallback rotation ... set by devflow.toml` to `out` (`stdout` on `--dry-run`, `stderr` on real start) *before* validating `--no-auto-answer` (`:431`), `rotate_at_utilization` (`:440`), user-manager presence (`:447`), or existing-run guards (`:458`). A refused `start` (e.g., invalid `rotate_at_utilization = 1.5`) still prints the armed-rotation notice before returning the refusal error.

## SUSPECTED

### 1. [Speculation] `opencode::spawn_with_timeout`'s seccomp filter and instant `/proc` descendant kill may false-timeout real `pi` and `hermes` binaries
- **Files:** [pi.rs:145](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agents/pi.rs#L145), [hermes.rs:61](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agents/hermes.rs#L61), [opencode.rs:182-277](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agents/opencode.rs#L182-L277), [opencode.rs:411-430](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agents/opencode.rs#L411-L430), [agents/mod.rs:327-332](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agents/mod.rs#L327-L332)
- **Concern:** Routing `PiDriver::health` and `HermesDriver::health` through `opencode::spawn_with_timeout` applies a Linux x86-64 seccomp filter blocking `setsid`/`setpgid` (`EPERM`) and returns `ErrorKind::TimedOut` whenever `linux_group_has_live_member` sees *any* live process-group descendant at the moment the leader exits (`:424-429`), which `health_probe_error` misreports as `"health check timed out: ... did not finish within 5s"` even if the probe exited 0 in 50 ms. All Phase 55 tests exercise `/bin/sh` stubs only; if the real Node/Bun (`pi`) or Python (`hermes`) runtime invokes `setpgid` or leaves a transient worker shutting down at exit, healthy installations will be refused as 5 s health-check timeouts.

### 2. [Speculation] Strict `starts_with` matching in `codex_quota_retry` is fragile against unverified live Codex 429 payloads
- **Files:** [agent_result.rs:647-703](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agent_result.rs#L647-L703), [agent_result.rs:774-790](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/agent_result.rs#L774-L790)
- **Concern:** `codex_quota_retry` checks only `message.trim_start().starts_with(prefix)` on five unverified strings extracted from `codex-cli 0.177.4`, and only on `turn.failed.error.message` (ignoring the preceding `error` event and any structured code). If live Codex prefixes a transport error (e.g., `"stream disconnected before completion: exceeded retry limit, last status: 429..."`), capitalizes `"Exceeded..."`, or surfaces a bare 429 when retries are disabled, the denial will silently classify as `AgentStatus::Failed` and stop at the failure gate instead of rotating to the next agent.

### 3. [Speculation] Unbounded `PendingLine` memory growth in a detached stream reader across a multi-stage runner
- **Files:** [monitor.rs:845-847](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/monitor.rs#L845-L847), [monitor.rs:1175-1184](file:///tmp/claude-1000/s/325922555148/scratchpad/xr55/snapshot/crates/devflow-core/src/monitor.rs#L1175-L1184)
- **Concern:** After `close_shared_capture` sets `*slot = None` and detaches the reader thread, the reader keeps draining stdout for the lifetime of the `devflow __runner` process (which persists across Plan -> Code -> Validate). Because `:1178-1181` appends every non-newline chunk to `reader_pending` without checking whether the capture is already closed, an escaped background process emitting output without newlines will grow `reader_pending` without bound until the runner exits.

7 confirmed, 3 suspected.
