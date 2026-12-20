# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp_

Note: the palace already holds an older copy of 55.1-CONTEXT.md (filed 2026-12-18 before the amendments). Its D-10
says "base is the commit the phase branch started from on develop"; the committed CONTEXT.md amended that to the fork
point from `base_branch` (`workspace/denniyahh`). Plan from the file on disk, not the palace copy.

## Prior decisions
- Phase 54.3-09: a reject at a `human_needed` Validate gate routes `Step::Quick` at Validate; the reject route is
  carried as `RejectRoute::Verification { step, kind }` from the `GateFile`, `next_step` unchanged; the mark is set
  where the reject is routed, evaluated before the failure counter and cap gates, consumed in one commit —
  drawer_devflow_milestones_a37183e62470fda32dca2268, drawer_devflow_planning_f3f299f67f53756c25268b12
- Rule-6 property `workflow_finished_is_reached_only_when_can_finish_holds` guards every finish path; a new route
  must not reach Finish around it — drawer_devflow_planning_c3ff04c05ee1dcc5af442569
- Phase 55: no new `GateKind` variant for a new gate (pub enum in published devflow-core); use neutral wording on an
  existing kind instead — kg fact DevFlow Phase 55 decided, 2026-12-17
- Phase 55: new behaviour off by default behind a config key (`rotate_at_utilization` precedent) — kg 2026-12-17
- Phase 55: stop rule after one re-review round on a batch: fix only that batch's regressions, file the rest — kg
  2026-12-17

## Patterns
- Gate answers are positional `devflow gate approve|reject N [--note]|abort N`; a permitted finish goes through
  `finish_run` — drawer_devflow_planning_90bba949dcfe24996682292c (52.2-02)
- Gate context: put fixed lead words and commands before variable lists, or the 450-char cut drops them — kg
  Phase 55 learned, 2026-12-17
- Every new `DEVFLOW_*` env read and `Command` variant must be named in scoped docs or the allowlist (doc_check)

## Surprises / gotchas
- Phase 55 review-driven fixes regressed in rounds 5, 9, 12, 13-16; only the next external round caught each — the
  reason this phase exists and why each later round must re-review the fix delta — kg 2026-12-17
- Verifier 15/15 green still left real defects for external review — kg 2026-12-17
- A planned control can be unable to fail; only evidence once seen failing for the intended reason counts — kg
  2026-12-17
- Missing-RED gates are path-based and miss Rust inline `#[cfg(test)]` tests (gsd-core #4379) — kg 2026-12-17

_Re-run 2026-12-19 for the --reviews replan: a search since 2026-12-18T20:00 found only this phase's own filed PLAN.md drawers (pre-review plans; plan from disk). No new prior decisions._
