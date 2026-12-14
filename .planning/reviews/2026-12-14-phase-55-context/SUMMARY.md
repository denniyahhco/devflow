# Phase 55 CONTEXT — challenge-lens review (2026-12-14)

Target: `.planning/phases/55-failover-generalized/55-CONTEXT.md` at workspace/denniyahh `be53d72` (git archive snapshot; diff -rq after the run: unchanged).
Lanes: codex (gpt-6.2-sol, high) exit 0, 11.6 KB; Antigravity (gemini-4-neon-high, high) exit 0, 37.7 KB; pi (deepseek-flash) exit 0. No lane dropped.

## Confirmed (all three lanes, or checked against source)
1. D-01: dropping `fallback_agent` with no read silently disarms a standing config (unknown toml keys are ignored, config.rs:484; contradicts config.rs:510-513 fail-hard rule). Replacing `State.fallback_agent` (state.rs:296, pub) is not additive.
2. D-02 vs D-03: "used at most once per run" contradicts the kept resume re-arm (pipeline_launch.rs test resume_with_a_fallback_agent_rearms_a_consumed_fallback). D-02 cites a launch-shape check removed in 54.3 (#393) — checked: preflight.rs:936-938.
3. D-08: "a fraction of the window" is undefined; real events carry top-level utilization plus several unifiedWindows (checked: phase 44 evidence dogfood-run-01-define-stdout.jsonl line 11). No range validation.
4. D-13: "first per run" narrows FAIL-05's "first in a stream capture". Real Claude streams emit status allowed_warning past 75% (checked, same file), so "first non-allowed" archives a warning, not a denial (Antigravity).
5. D-14: a committed live event exists (phase 44 evidence, checked); the field-set check need not wait for a live denial or an operator checkpoint.
6. D-06 + D-08 (pi): a rotation exhausted by utilization has no denial reset, so 52's gate gets no timer.

## Reviewer-confirmed, not re-checked by me
- codex: a Codex `turn.failed` carrying a 429 becomes Failed before any rate-limit check (agent_result.rs ~732), so a hop whose denying agent is Codex would not hand off.
- D-07a names a nonexistent audit-fix workflow; its Plan half shipped in 54.7 (#460) (Antigravity).
- D-15: #274 wrapper already exists; #548's group cleanup already runs (54.8 #317); an escaped (setsid) writer cannot be reached by it (codex, Antigravity).
- D-16: resume treats `--agent <same>` like no `--agent` (pipeline_launch.rs:3216); needs a three-way branch.
- D-17: deadline needed at start/resume preflight too, not only at handoff.

## Suspected
- Handoff explanation lost across a restart between handoff commit and relaunch (codex).
- D-13 archive naming/duplication on resume re-scan; D-10/D-11 reason for a plain `resume --agent`; "incomplete plan" undefined; gate text after an exhausted rotation.
