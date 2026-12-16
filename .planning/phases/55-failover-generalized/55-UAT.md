---
status: testing
phase: 55-failover-generalized
source: [55-VERIFICATION.md]
started: 2026-12-16T22:54:40Z
updated: 2026-12-16T22:54:40Z
---

## Current Test

number: 1
name: Operator decision on review WR-05 (D-08 residual edge): an advancing `devflow resume --agent <other>` (after an --until or pause halt at a transition) whose target passes the pre-check but is refused at hand_off_agent's identical second check keeps the advance and its transition (your decision of 2026-12-16, 55-14 assumptions). A later plain `devflow resume` then launches the advanced stage on the run's own agent without checking utilization, and `devflow wait` reports that stopped run as a failure with the old stop reason
expected: |
  Decide whether this is (a) a follow-up defect to file as a GitHub issue (verifier recommendation: it needs a refusal race between two identical health checks, the run stays on the agent the operator had chosen to leave, and FAIL-01 still fails over on a later denial), or (b) a gap that reopens Phase 55
awaiting: user response

## Tests

### 1. Operator decision on review WR-05 (D-08 residual edge): an advancing `devflow resume --agent <other>` (after an --until or pause halt at a transition) whose target passes the pre-check but is refused at hand_off_agent's identical second check keeps the advance and its transition (your decision of 2026-12-16, 55-14 assumptions). A later plain `devflow resume` then launches the advanced stage on the run's own agent without checking utilization, and `devflow wait` reports that stopped run as a failure with the old stop reason
expected: Decide whether this is (a) a follow-up defect to file as a GitHub issue (verifier recommendation: it needs a refusal race between two identical health checks, the run stays on the agent the operator had chosen to leave, and FAIL-01 still fails over on a later denial), or (b) a gap that reopens Phase 55
result: [pending]

### 2. Prohibition (55-01, FAIL-01 safety): a handoff never resets, stashes, cleans, checks out or otherwise discards the previous agent's uncommitted work
expected: Non-authoritative judge verdict: holds. hand_off_agent runs only `git status --porcelain` (read-only); failover_e2e asserts staged, unstaged and untracked changes survive the hop
result: [pending]

### 3. Prohibition (55-01, FAIL-01 transparency): the run is never handed to an agent the operator did not list; no wrap-around, no environment variable, no implicit default
expected: Non-authoritative judge verdict: holds. walk_rotation walks a finite snapshot once; doc_check::no_environment_variable_selects_the_fallback_agent passes
result: [pending]

### 4. Prohibition (55-05, FAIL-01 transparency): a configured fallback is never dropped silently
expected: Non-authoritative judge verdict: holds. The old fallback_agent key refuses start; an unreadable devflow.toml warns naming fallback_agents
result: [pending]

### 5. Prohibition (55-06, FAIL-03 safety): the agent taking over is never left uninformed that the tree holds another agent's uncommitted work
expected: Non-authoritative judge verdict: holds. handoff_block always ends with HANDOFF_KEEP_UNCOMMITTED_WORK; the note is persisted in the handoff commit and rendered at launch, including after a restart; the routed loop-back resume keeps it (assert_loop_back_resume_routed checks handoff_note)
result: [pending]

### 6. Prohibition (55-08, FAIL-01 transparency): a handoff or refused handoff is never silent; each hop and each refusal leaves an event naming the stage, both agents and the reason
expected: Non-authoritative judge verdict: holds for every automatic hop and rotation refusal. Exception kept from the first verification: an operator `resume --agent <other>` refusal for a non-timeout reason writes no event, and a timed-out one now writes agent_health_check_timed_out but no agent_handoff_refused; predates the phase (checked at d84ae36^) and is left unchanged by 55-14's assumptions
result: [pending]

### 7. Prohibition (55-11 and 55-14, FAIL-02 transparency): early routing, including a routed loop-back resume, never moves the run without an agent_handoff event whose reason is utilization and which names the reading and the threshold
expected: Non-authoritative judge verdict: holds. utilization_over_the_threshold_hands_the_next_stage_to_the_next_member and assert_loop_back_resume_routed (used by both routed loop-back resume tests) assert reason, 0.95 and 0.9
result: [pending]

### 8. Prohibition (55-14, FAIL-02 safety): a resume never routes on utilization when it relaunches a stage the run stopped in the middle of, or before a same-stage relaunch (operator stop, crash, failure or rate-limit gate, pause before a same-stage relaunch, resume --reviews)
expected: Non-authoritative judge verdict: holds. paused_at_a_loop_back_to_code needs pause_fired, stage Code and until_halt_target Some(Code); only prepare_loop_back_to_code writes that target, pause_before_relaunch writes None, and other stops are not pause_fired; a_same_stage_pause_resume_never_routes_on_utilization and a_same_stage_resume_never_routes_on_utilization pass. Note review IN-07: the loop-back resume leaves Some(Code) in place, so the guarantee rests on every future halt writer overwriting the target (all current ones do)
result: [pending]

### 9. Prohibition (55-14, FAIL-01 transparency): a refused `devflow resume --agent` never records a health-check timeout it did not observe
expected: Non-authoritative judge verdict: holds. refuse_resume_handoff emits only when agents::health_check_timed_out(refusal.reason()); an_unhealthy_resume_agent_target_emits_no_timeout_event passes, and the executor's forced-true mutation made it fail
result: [pending]

## Summary

total: 9
passed: 0
issues: 0
pending: 9
skipped: 0
blocked: 0

## Gaps
