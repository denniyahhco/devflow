# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp_

Supplementary to native memory (`.planning/graphs/`, STATE.md). The palace also holds a filed copy of an earlier
55-CONTEXT.md draft (drawer_devflow_decisions_e9383fdfe736669664961bdd, 2026-12-13); the revised file in this
directory supersedes it.

## Prior decisions
- Phase 51 failover is Code-only, one hop, in the same tree and branch under the fallback's own supervisor; refusal
  is a value (`HandoffOutcome::Refused(HandoffRefusal::{Preflight, Unavailable})`), not a state-write error —
  51-01-SUMMARY (drawer_devflow_milestones_4c277e67de782e2efac72735, 2026-11-08)
- `--fallback-agent` on start/resume and `fallback_agent` in devflow.toml: flag wins, a broken key refuses start, no
  env var — KG fact "DevFlow Phase 51 delivered", valid_from 2026-11-07
- A handoff clears the canary/session id; a failed relaunch emits `agent_handoff_relaunch_failed` and stops at the
  never-silent Code gate — KG fact, valid_from 2026-11-07
- `State.code_fix` makes failover/resume/re-drive relaunch the in-flight audit-fix, gaps-only or full-execute pass —
  KG fact, valid_from 2026-11-07
- A torn final capture line is a third rate-limit answer; only top-level events decide a quota denial (999.71) —
  KG fact, valid_from 2026-11-07

## Patterns
- Failover is reachable only from an explicit `AgentStatus::RateLimited` arm; the AutoResume wildcard still calls
  `handle_rate_limited_outcome` and nothing else — 51-01-SUMMARY (drawer_devflow_milestones_a826447259e400e187682b3e)
- Operator docs for the fallback are pinned by `doc_check::operations_md_documents_the_fallback_agent_and_its_events`;
  any rename of the key/flag/events must update those fragments in the same change — 51-11-SUMMARY
  (drawer_devflow_milestones_fd78f223403d73b105576fcf)
- E2E "no successor" proofs wait for the supervisor socket to read Gone and count `stage_launched` events instead of
  sleeping the full step wait — 51-01-SUMMARY key decisions

## Surprises / gotchas
- A control asserting a hop did NOT happen must check the zero-handoff condition before any later check, so the
  hop is the failure it reports — 51-01-SUMMARY key decisions

## D-19 recall (added 2026-12-15 for the D-19 replan)
- cargo-mutants was kept out of required PR checks because it rebuilds and retests for every mutant. It was meant to
  run on a schedule or by hand, with surviving mutants tracked (backlog 999.17,
  drawer_devflow_decisions_cc3b0526b22f13b74ffd833b, 2026-08-04).
- Gotcha: cargo-mutants copies and builds the workspace under `TMPDIR`. On this host `/tmp` is RAM-backed, so give it
  a disk `TMPDIR` and remove it afterwards. Some mutants are reported "unviable" (e.g. a type with no `Default`), and
  those count as not built, not as caught (50-05/50-07 SUMMARY, drawer_devflow_milestones_29a9c7e21f998e5e946e5b38,
  drawer_devflow_milestones_6654bcc68750b74670ea8f5c).
- Gotcha: bash-command-guard has false positives (it read a subshell's `)` as a cargo test name filter). Keep each
  gated command to one `cargo nextest run ... --no-tests=fail` per invocation (54-05 SUMMARY,
  drawer_devflow_milestones_c90b9c5a2ac693a210d79063).
- The palace has nothing on the "Before Code" launch guard (#434).

## Item 13 recall (added 2026-12-15 for the #433 move-out replan)
- Search "bash-command-guard Before Code guard removal agent-hooks #434" (wing devflow, MCP) returned only drawers
  filed from the current 55-13-PLAN.md (2026-12-15T20:22Z). No new prior decision; the plan's #434 Task 2 is the
  palace's latest record.

## Gap-closure recall (2026-12-16, `/gsd-plan-phase 55 --gaps`)
- 55-11 limited resume-time utilization routing to an advancing resume (`resume_advance` is `Some`) and pinned
  `a_same_stage_resume_never_routes_on_utilization` (review round 1 item 6); a gap-1 fix must keep that control green
  and still not route at a same-stage resume — 55-11-PLAN (drawer_devflow_planning_4ef37d5fcd8323fc55813f1b, 2026-12-15)
- T-55-30: the advance and the utilization handoff are one commit, each member checked once immediately before it
  (`a_utilization_handoff_on_resume_advances_and_hands_off_in_one_write`) — 55-11-PLAN
  (drawer_devflow_planning_e7adc3cf29248987f796ad36)
- Phase 54.1-03: resume after a pause continues at the stage the halted move was going to, including Code with its
  kept fix after the auto loop-back; that pause halt is what gap 1's resume crosses — 54.1-03-SUMMARY
  (drawer_devflow_milestones_7f6a25c8f063800a3d3e7f01, 2026-11-30)
