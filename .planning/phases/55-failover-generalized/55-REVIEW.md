---
phase: 55-failover-generalized
reviewed: 2026-12-16T15:12:26Z
depth: deep
files_reviewed: 29
files_reviewed_list:
  - ARCHITECTURE.md
  - crates/devflow-cli/src/commands.rs
  - crates/devflow-cli/src/main.rs
  - crates/devflow-cli/src/pipeline_gate.rs
  - crates/devflow-cli/src/pipeline_launch.rs
  - crates/devflow-cli/src/pipeline_outcomes.rs
  - crates/devflow-cli/src/preflight.rs
  - crates/devflow-cli/src/test_support.rs
  - crates/devflow-cli/tests/architecture_wording.rs
  - crates/devflow-cli/tests/failover_e2e.rs
  - crates/devflow-cli/tests/fallback_agent_config.rs
  - crates/devflow-cli/tests/wait_e2e.rs
  - crates/devflow-core/src/agent_result.rs
  - crates/devflow-core/src/agents/hermes.rs
  - crates/devflow-core/src/agents/mod.rs
  - crates/devflow-core/src/agents/opencode.rs
  - crates/devflow-core/src/agents/pi.rs
  - crates/devflow-core/src/config.rs
  - crates/devflow-core/src/doc_check.rs
  - crates/devflow-core/src/monitor.rs
  - crates/devflow-core/src/prompt.rs
  - crates/devflow-core/src/state.rs
  - crates/devflow-core/src/test_support.rs
  - crates/devflow-core/tests/fixtures/rate-limit-events/phase44-allowed-warning.jsonl
  - crates/devflow-core/tests/fixtures/rate-limit-events/windows-with-status.jsonl
  - docs/guides/configuration.md
  - docs/guides/unattended-mode.md
  - OPERATIONS.md
  - README.md
findings:
  critical: 0
  warning: 4
  info: 6
  total: 10
  necessity: 0
status: issues_found
---

# Phase 55: Code Review Report

**Reviewed:** 2026-12-16T15:12:26Z
**Depth:** deep
**Files Reviewed:** 29
**Status:** issues_found

## Summary

Reviewed the diff `a331674..HEAD` for the 29 scoped files. The review covered the rotation walk
(`walk_rotation`, `hand_off_agent`, `fail_over_on_rate_limit`), utilization routing at
`transition`, `loop_back_to_code` and `resume_loaded`, the exhausted-rotation and utilization gates,
the handoff note, the Codex quota classifier, the top-level-only Claude detector (#272), the
stream reader's pending-line buffer and suppression withdrawal (FAIL-04), the denial archive
(D-13), the bounded health probes (#287), the `fallback_agents`/`rotate_at_utilization` config
readers, and the operator docs. I traced call chains across `pipeline_gate` → `pipeline_launch` →
`pipeline_outcomes` → `devflow-core::{agent_result, config, monitor}`.

No blockers. The commit ordering is sound: the advance and the switch go in one commit, every
refusal comes before any state write, and the handoff note is cleared at every stage exit
(`enter_stage`, `apply_boundary_halt`, `prepare_loop_back_to_code` and `finish_run` are the only
places that set `stage`). The reader's lock order (capture, then pending) is consistent, so it
cannot deadlock.

Four warnings:
- A pause during the Validate→Code loop-back skips utilization routing on resume, against D-08.
- The far rate-limit gate now recommends an agent that was itself denied.
- A hung health check during `resume --agent <other>` records no timeout event, against D-17.
- A relaunch that fails after a utilization handoff is not reported as a handoff relaunch failure.

The remaining items are Info. Some external-crate claims were not checked: the real Codex quota
envelope and the shape of a live Claude denial (the code documents both as unverified, RESEARCH A1
and D-14).

Necessity: the rubric (`necessity-review.md`) was read. The `RotationWalk::Empty` arms in
`fail_over_on_rate_limit` (pipeline_launch.rs:2500) and the resume path (pipeline_launch.rs:3426)
can't be reached, but they are exhaustive-match arms with a safe default, not guards against
something that can't happen. The self-agent filters read deserialized state, which is a trust
boundary. No necessity findings.

## Narrative Findings (AI reviewer)

## Warnings

### WR-01: A resume after a loop-back pause skips utilization routing (D-08 gap)

**File:** `crates/devflow-cli/src/pipeline_gate.rs:678-683`, `crates/devflow-cli/src/pipeline_launch.rs:3592-3606`
**Issue:** D-08 says the utilization check runs "when the next stage actually launches, including
after a `resume` or a `--until`/pause stop". `loop_back_to_code` routes Code on the finished
Validate's utilization (pipeline_gate.rs:595). When a pause is pending at the loop-back,
`prepare_loop_back_to_code` does something different. It halts with `stage = Code` and
`until_halt_target = None` (pipeline_gate.rs:678-683). So `resume_advance` returns `None` for that
halt (pipeline_launch.rs:3602-3603), and `resume_loaded` only routes when `advance` is `Some`
(`(None, Some(stages), Some(threshold))`, pipeline_launch.rs:3357). The resumed Code fix pass
therefore launches on Claude even when the Validate capture read above `rotate_at_utilization`.
The same loop-back without a pause would have moved to the next member. The capture is still in
place at that point: `resume_with_fallback` archives it only after `resume_loaded` returns.
**Fix:** Route a resume that relaunches Code after a loop-back pause as well. Either record the
loop-back as a boundary the resume crosses, or make the routing condition "the run halted at a
boundary" rather than "`advance` is `Some`":
```rust
let at_boundary = advance.is_some() || crate::pipeline_gate::pause_fired(&state);
let utilization_route = match (agent, at_boundary, threshold) {
    (None, true, Some(threshold)) => { /* walk; apply `advance` only when Some */ }
    _ => None,
};
```
Then add a named test: Validate capture at 0.95, a pause pending at the loop-back, resume, and
assert that Code launches on the next member.

### WR-02: The far rate-limit gate tells the operator to move to an agent the run left because of a quota denial

**File:** `crates/devflow-cli/src/pipeline_outcomes.rs:340-347` (used at 293-312)
**Issue:** `other_agent_for_resume` now names the most recent `fallback_spent` agent as the
"for another agent now" route. But `fallback_spent` holds agents the run left because of a
**denial** or a **utilization** hop (pipeline_launch.rs `hand_off_agent`, the
`RateLimited | Utilization` push). Example: claude is denied, the run hops to codex, and codex is
denied with a reset more than 6 h away. The gate then says
`devflow stop …, then devflow resume --phase N --agent claude`. Claude's reset is not tracked
(D-06 rejected exactly that: "needs every member's reset time tracked"), so it is likely still
limited. Following the advice stops a waiting run and relaunches it into a known-denied quota. Under
51 the agent named here was the fallback that had taken over, not the one that hit the limit, so
this is a change in meaning. The test `the_far_gate_names_the_last_spent_agent` pins the new
behaviour, so passing tests do not show it is correct.
**Fix:** Only name an agent with no known denial. Either name a spent agent only when it was left
for `Utilization`, which means recording the cause per spent entry (e.g.
`fallback_spent: Vec<(AgentKind, HandoffCause)>`, or a parallel list), or go back to `<other>`
once the rotation is exhausted:
```rust
fn other_agent_for_resume(state: &State) -> String {
    "<other>".to_string() // a spent agent's reset is unknown (D-06)
}
```

### WR-03: A hung health check during `resume --agent <other>` records no `agent_health_check_timed_out` event

**File:** `crates/devflow-cli/src/pipeline_launch.rs:3338-3346` (and 3434-3465)
**Issue:** D-17 says a hung check, "at a handoff and in the `start`/`resume` preflight alike", is
"a refusal with its own event". The event is emitted for a rotation walk (`during: handoff`,
pipeline_launch.rs:2600), for the launch preflight (preflight.rs:1488) and for a resume
`--fallback-agent` member (`during: resume`, pipeline_launch.rs:3315). The operator's own
`resume --agent <other>` path goes through `handoff_refusal` twice, as a pre-check and again inside
`hand_off_agent`. It returns `resume_handoff_refused(...)` without checking
`agents::health_check_timed_out(refusal.reason())`. The run exists, so its log can take the event,
but none is written. The refusal text names the timeout, but nothing in `events.jsonl` does, and
an operator reading events cannot tell a hung probe from an unhealthy one. The OPERATIONS events
table (line 942) also leaves this case out.
**Fix:** Emit the event in both `--agent` refusal branches before returning:
```rust
if let Some(refusal) = refusal {
    if agents::health_check_timed_out(refusal.reason()) {
        events::emit(project_root, phase, "agent_health_check_timed_out",
            serde_json::json!({ "stage": judged.stage.to_string(),
                                "agent": requested.to_string(), "during": "resume" }));
    }
    return Err(resume_handoff_refused(requested, judged.stage, refusal));
}
```
Add `resume --agent` to the `during: resume` description in OPERATIONS.md.

### WR-04: A relaunch that fails after a utilization handoff is not reported as `agent_handoff_relaunch_failed`

**File:** `crates/devflow-cli/src/pipeline_gate.rs:310-312`, `crates/devflow-cli/src/pipeline_gate.rs:599`
**Issue:** D-07 carries 51 D-04 to every handoff: "a relaunch that fails after the handoff is never
silent". OPERATIONS.md:946 defines `agent_handoff_relaunch_failed` as "The handoff happened, but
the stage could not be relaunched under the new agent". After the rate-limit hop,
`fail_over_on_rate_limit` sets `launch.relaunch = Some(HandoffRelaunch {..})`. On a launch error it
emits `failed_start(.., Some(&relaunch), ..)` and calls `handle_infra_outcome`
(pipeline_launch.rs:2512-2532). After a **utilization** handoff, `transition` and
`loop_back_to_code` instead call `launch_stage(state, None, Some(from))` directly:
- the returned `StageLaunch` has `relaunch: None`, so a runner that cannot start it records
  `stage_launch_failed`, which does not name the handoff;
- an `Err` from `launch_stage` propagates with `?` as a plain advance failure.

The `agent_handoff` was already committed and emitted, so the event log shows a completed handoff
followed by an unattributed launch failure. That contradicts the documented contract.
**Fix:** Have `route_on_utilization` return the `(from, to)` of a hop, and give the boundary launch
the same tail as the rate-limit relaunch. Factor that tail out of `fail_over_on_rate_limit`:
```rust
UtilizationRoute::HandedOff { from: left, to } => relaunch_after_handoff(
    project_root, state, phase, to_stage, left, to, None /* no rate-limit reason */, prompt_or_none),
```
`relaunch_after_handoff` sets `launch.relaunch` and maps an `Err` to `failed_start(.., Some(..))`
plus `handle_infra_outcome`. Change the `failed_start` text "(after the rate limit: …)" to name
the utilization reading when there was no denial.

## Info

### IN-01: `--agent <same>` prints "changed nothing" when it was used to skip utilization routing

**File:** `crates/devflow-cli/src/pipeline_launch.rs:3697-3706` (message), `:3412-3424` (the refusal that recommends it)
**Issue:** When every member is refused at an advancing resume, the refusal tells the operator to
run `devflow resume --phase N --agent <agent>` to continue on the same agent. That works only
because `agent.is_some()` turns routing off (`(None, Some(..), Some(..))`). The same resume then
prints `resume: the run is already on claude; --agent claude changed nothing`, which is false: it
skipped the utilization route.
**Fix:** Pass whether routing was skipped into `same_agent_resume_note`, and say so when it was
(e.g. "…; --agent claude kept the run on claude past the utilization check").

### IN-02: A suppressed idle timeout whose final capture reads `NotDenied` writes no idle-timeout record

**File:** `crates/devflow-core/src/monitor.rs:2026-2033`
**Issue:** `withdraw_denial_suppression_if_torn` writes the record only when the final answer is
`Torn`. The capture can move from `Denied` to `NotDenied` after the idle check, for example when a
later complete top-level `rate_limit_event` with `status: allowed` is flushed when the agent is
killed. In that case the kill is never recorded as an idle timeout. The verdict then sees a
SIGKILLed agent with no denial and no idle record, and the gate loses the idle-timeout cause.
Before this phase the behaviour was the same, but the re-judge step added here only covers one of
the two transitions.
**Fix:** Write the record whenever the final answer is no longer `Denied`, passing
`torn = (answer == CaptureDenial::Torn)`.

### IN-03: The denial archive does not use the crate's `.devflow` directory helper and can leave temp files behind

**File:** `crates/devflow-core/src/agent_result.rs:3645-3650`
**Issue:** `archive_first_denial_event` creates `.devflow/history/rate-limit-events` with
`std::fs::create_dir_all` instead of `crate::workflow::ensure_devflow_dir`, which is the
convention for `.devflow` paths and is what `archive_phase_files` uses (agent_result.rs:3760). It
writes `.{name}.tmp` and renames it with no cleanup when the write or the rename fails, so a dot
temp can stay in a directory that is never pruned. It is evidence-only and the existing history
archive is not durable either, so this is Info.
**Fix:** Use `crate::workflow::ensure_devflow_dir(&dir)?`, and remove `temp` on any error after it
is created (or use `crate::durable::publish_exclusive_durably`, which also gives the
"write once if absent" semantics the `try_exists` check approximates).

### IN-04: The old-key refusal says "rename" even when `fallback_agents` is already present

**File:** `crates/devflow-core/src/config.rs:580`, `:630-632`
**Issue:** A `devflow.toml` with both `fallback_agent = "codex"` and `fallback_agents = ["pi"]` is
refused with "rename `fallback_agent` to `fallback_agents`". Following that literally produces a
duplicate key, which TOML refuses to parse.
**Fix:** When both keys are present, say "remove the old `fallback_agent` key; `fallback_agents`
is already set". This is a separate message, so the one-line constant can stay as it is.

### IN-05: The utilization gate's context starts a sentence in lower case and repeats the reading

**File:** `crates/devflow-cli/src/pipeline_outcomes.rs:206-215`
**Issue:** The format joins "…every fallback member was refused. " with
`rotation_exhausted_clause(..)`, which starts with lower-case "the fallback rotation is exhausted",
and then repeats "after rate-limit utilization {u} reached rotate_at_utilization {t}". The notify
hook shows only the start of the context, so the repeated text takes space that the commands later
in the sentence need.
**Fix:** Drop the second "after rate-limit utilization … reached …" phrase and start the clause
with a capital letter. Then check that the two `devflow resume` commands still fit in the display
cut.

### IN-06: `write_hanging_stub` hard-codes `/usr/bin/sleep`

**File:** `crates/devflow-core/src/agents/mod.rs:370-380` (test-only)
**Issue:** The core helper symlinks `/usr/bin/sleep` unconditionally. The CLI's
`path_dir_with_a_hung_pi` (preflight.rs) already falls back to `/bin/sleep`. On a host or
container without `/usr/bin/sleep`, the `#287` health tests (`every_driver_health_returns_within_the_probe_bound`,
`hermes`/`pi` `health_fails_closed_on_a_hung_probe`) fail during setup rather than on the
behaviour they test.
**Fix:** Pick the first existing path of `["/usr/bin/sleep", "/bin/sleep"]`, as preflight.rs does.

---

_Reviewed: 2026-12-16T15:12:26Z_
_Reviewer: Claude (gsd-code-reviewer)_
_Depth: deep_
