# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp_

## Prior decisions
- `start` and `start --dry-run` share one base-resolution function, `resolve_start_base`; the dry run follows the real
  start's order and names the checks it skips (currency, reachability, CONTEXT/PLAN on base, staleness, launch
  preflights) — 52.1-15-PLAN (D-27), drawer_devflow_planning_407da1253d692201cead43c9. 56 D-10 and D-11 amend this.
- A base strictly behind its remote is fast-forwarded when safe, refused when checked out or diverged; the refusal
  names the repair — 25-05-PLAN, drawer_devflow_planning_f30c88fe418fa086d6ab3beb.
- `next_step` is the one router for approve; an approve reading `human_needed` at a non-Validate verification gate
  moves the run to Validate — 54.7-11-PLAN, drawer_devflow_planning_082907e656e57306698818c4.

## Patterns
- Each gate verb prints one line; suites assert the exact code and line, never a bare success — 54.3-06-PLAN,
  drawer_devflow_planning_a965346d69e50b2dce427fdd; 54.8-26-SUMMARY.
- Commands in tests that must see no configured base call `.env_remove("DEVFLOW_BASE_BRANCH")` — 52.1-15-PLAN,
  drawer_devflow_planning_79e3a278b0a882333edf8833.

## Surprises / gotchas
- The palace holds an OLD copy of 56-CONTEXT.md (filed 2026-12-27, before the review rounds): its D-02, D-04 and D-20
  differ from the file on disk. The file on disk wins.
- No knowledge-graph fact is filed for `base_branch`.
