# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp_

## Prior decisions
- Phase 54.7: `devflow-core` changes stay additive, new types only, no new fields on `GateResponse`/`StageIntent` — kg fact "DevFlow Phase 54.7 decided", valid_from 2026-12-08 (answered by Jev, not the operator).
- Phase 54.7: gate verbs keep one output line that carries the confirmation (#475, D-13), operator 2026-12-08 — kg fact, valid_from 2026-12-08. Binds #512 and #513.
- Phase 54.7: `gate reject` has one meaning (the quick fix with the note) and `gate signoff` is its own verb (#484) — kg fact "delivered", valid_from 2026-12-09.
- Phase 54.7: `wait --for <seconds>` bounds one wait at 1-600 s; other follow callers keep the fixed bound (#477) — kg fact "delivered", valid_from 2026-12-09. Relevant to #499's help text.
- Phase 48: `gate approve`/`gate reject`/`stop` were found to claim a waiting process without checking; `resume` never reads a pending answer, it relaunches the saved stage — drawer_devflow_decisions_57a2a3beecdd18ffe0fe21f2 (48-CONTEXT.md, 2026-09-14). Line numbers there predate Phases 52-54.7.
- Phase 52.2 plan 10: `recover::inspect_all`, `inspect_state` and `RecoveryStatus` were removed; repair text names `discard`/`resume`; `discard_debris_e2e.rs` holds the gate-only and hold-temp discard tests with a live-waiter control — drawer_devflow_planning_2f75cb268cdef4963002f4db (2026-11-16).

- For D-41 (#531), recalled 2026-12-11. Phase 52.2 plan 06 (D-05): `devflow stop --phase N` stops the phase's unit with `service::stop_unit` (`systemctl --user stop <unit>`, blocking up to TimeoutStopSec), then reports from the state: stopped, finished, `stopped during launch`, unloadable, else crashed. The runner learns of an operator stop only as the SIGTERM systemd delivers, the same signal an `OOMPolicy=stop` unit stop delivers — drawer_devflow_planning_640657955c560dcc560f475d (52.2-06-PLAN.md, 2026-11-17). Line numbers and symbol names there predate Phases 54.1-54.7.
- For D-41. Phase 52.2 plan 06 (D-07b): no CLI unit test reaches a real tool; `launch_runner_unit`, `stop_unit` and `lingering_enabled` go through 52.2-04's test double under `cfg(test)`, host tests build with `common::host_service_devflow`, container tests get the fake `systemd-run` — drawer_devflow_planning_9336d113fbd4c3f6ff2eb5c1 (2026-11-17). A unit property such as `OOMPolicy=` is set where `launch_runner_unit` builds the `systemd-run` arguments.
- For D-41. Phase 54.1 plan 02: the stop e2e signals the runner itself because it runs outside systemd; `stop_report`'s unit stop is pinned by `stop_holds_the_phase_holder_across_the_unit_stop_and_reload`; a pause records stop_reason `paused after plan completed (devflow pause)` — drawer_devflow_planning_563eda1e0c7eef80fb7500da (2026-11-30).
- The palace KG holds no facts for "DevFlow Phase 54.8" (queried 2026-12-11).

## Patterns
- A fix plan's verify gate is a chain of single named nextest tests (`--no-tests=fail -E 'test(=path)'`), followed by the `doc_check` tests when an env read or `Command` variant is added — drawer_devflow_planning_85f452e308a8947eec819a64 (54.5-02-PLAN.md, 2026-12-05).
- A product fix found during a test plan carries its regression test shown failing on the parent, then `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` with a non-zero `Checked N checks` count — drawer_devflow_planning_6cfb2efe5b03603d2afaaebb (54.5-10-PLAN.md, 2026-12-05).
- A plan that cannot reproduce a defect records "not reproduced, not edited" with the rate ruled out, and asserts an empty diff on the test file — drawer_devflow_planning_628bed915e838202854e2454 (54.5-11-PLAN.md, 2026-12-05).

## Surprises / gotchas
- The TDD gate refuses a compile failure as RED (`INVALID_RED`, it asserts nothing). RED commits add stand-in functions so the tests compile and fail on their assertions; GREEN replaces every stand-in — drawer_devflow_milestones_e8c0f6a7ad8a0dc9bf4ebcca (54.4-08-SUMMARY.md, 2026-12-04). Plan 54.4-07 hit the same problem.
- Phase 54.7 needed a replan to 14 plans after review round 1 found 4 critical and 13 major issues; the checker passed on iteration 2 — kg fact "replanned", valid_from 2026-12-08.
- A full-workspace run can surface a pre-existing `doc_check::doc_referenced_identifiers_exist_in_source` failure that no plan in the wave caused; confirm with a scoped `git diff --stat` before treating it as the plan's own — drawer_devflow_milestones_fb645848944169666e5290b3 (25-07-SUMMARY.md, 2026-08-04).
