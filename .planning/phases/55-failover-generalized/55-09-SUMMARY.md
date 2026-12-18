---
phase: 55-failover-generalized
plan: 09
subsystem: failover
tags: [rust, serde_json, toml, failover, rate-limit, utilization, config]

requires:
  - phase: 55-failover-generalized
    provides: "55-05: the fail-hard devflow.toml key reader shape (fallback_agents / fallback_agents_to)"
  - phase: 55-failover-generalized
    provides: "55-07: test_support::LIVE_RATE_LIMIT_EVENT_PHASE44 and the live rate_limit_event shape"
provides:
  - "agent_result::capture_utilization(capture, now_epoch) -> Option<f64> (pub, additive)"
  - "agent_result::stage_utilization(project_root, phase, now_epoch) -> Option<f64> (pub, additive)"
  - "config::rotate_at_utilization(project_root) -> Result<Option<f64>, String> (pub, additive); devflow.toml key rotate_at_utilization"
affects: [55-11]

actuals:
  tokens: 4834
  tasks: 2
  commits: 4
plan_head_before: 7efeecc31c8f1b0fee2230b86af74969c80d00df
plan_head_after: e6a3009c903462cca946139b38045341cc1d5d86

tech-stack:
  added: []
  patterns:
    - "Utilization candidates: the last top-level rate_limit_event's rate_limit_info plus each unifiedWindows entry, filtered by one live_utilization predicate and reduced with f64::max"
    - "A present-but-malformed field drops its candidate (as_f64()? on resetsAt), never reads as absent"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/agent_result.rs
    - crates/devflow-core/src/config.rs

key-decisions:
  - "A null resetsAt drops its candidate like any other non-number, since only an absent key means no reset"
  - "nan and inf (valid TOML floats) are refused as rotate_at_utilization by the is_finite check, and tested"

patterns-established:
  - "Stage-boundary telemetry readers take now_epoch as a parameter so the answer is deterministic in tests"

requirements-completed: [FAIL-02]

coverage:
  - id: D1
    description: "A finished stage capture yields the highest live utilization of its last top-level rate_limit_event (top-level and every unifiedWindows entry), skipping reset, non-finite and out-of-range figures, or None when it carries no such telemetry"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::stage_utilization_takes_the_highest_window"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::stage_utilization_ignores_windows_that_have_reset"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::stage_utilization_reads_only_the_last_top_level_event"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::a_capture_without_telemetry_has_no_utilization"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::utilization_values_outside_zero_to_one_are_ignored"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::stage_utilization_reads_the_phase_capture"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::a_float_reset_expires_and_a_malformed_reset_drops_its_window"
        status: pass
    human_judgment: false
  - id: D2
    description: "devflow.toml rotate_at_utilization is off unless set; only a finite float strictly between 0 and 1 is accepted; every other value is refused naming the key and devflow.toml; an unreadable file warns and reads no threshold"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/config.rs#config::tests::rotate_at_utilization_key_resolves_and_out_of_range_is_refused"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/config.rs#config::tests::an_unreadable_devflow_toml_reads_no_rotation_threshold"
        status: pass
    human_judgment: false

duration: 9min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 09: Stage Utilization Reader and Threshold Key Summary

**`devflow-core` can now read one utilization number from a finished stage capture. `capture_utilization` and `stage_utilization` take the highest live figure from the last top-level `rate_limit_event`: its top-level value or any `unifiedWindows` entry, skipping windows that have reset. The new `rotate_at_utilization` key in `devflow.toml` is off unless set, and it only accepts a float strictly between 0 and 1. Plan 55-11 uses both to rotate early at stage boundaries.**

## Performance

- **Duration:** 9 min
- **Started:** 2026-12-16T12:02:06Z
- **Completed:** 2026-12-16T12:11:21Z
- **Tasks:** 2
- **Files modified:** 2

## Accomplishments

- `capture_utilization(capture, now_epoch)`:
  - It reads the LAST top-level `rate_limit_event` and nothing else. A subagent's event (`parent_tool_use_id` set) and earlier events never supply the figure.
  - Its candidates are `rate_limit_info.utilization` and every `unifiedWindows.<name>.utilization`, each paired with its own `resetsAt`. It returns the highest. The phase 44 live line reads 0.77.
  - A candidate is skipped when it is not a finite JSON number in `[0, 1]`. Skipped values are never clamped: a window at 1.5 beside one at 0.4 reads 0.4.
  - A candidate is also skipped when its reset is at or before `now`. `resetsAt` is read with `as_f64`, so a float reset still expires. A `resetsAt` that is present but not a number (string, bool, null) drops its candidate.
  - A capture with no such telemetry returns `None`: no event, the older event shape, or a Codex JSONL capture.
- `stage_utilization(project_root, phase, now_epoch)` runs the same read on `stdout_path(project_root, phase)`. A missing capture returns `None`.
- `rotate_at_utilization(project_root)`:
  - It uses the fail-hard key shape from 55-05. A missing file or key gives `Ok(None)`. An unreadable file warns and gives `Ok(None)`. An unparseable file is refused as `devflow.toml: <error>`.
  - It accepts only `toml::Value::Float(x)` with `x.is_finite() && 0.0 < x && x < 1.0`. Anything else is refused as `devflow.toml: rotate_at_utilization must be a number strictly between 0 and 1 (got …)`.
  - It has no flag, no environment variable and no `DevflowConfig` field.

## Task Commits

1. **Task 1: the stage utilization reader (D-08, Q3)**
   - `a8bc794` (test, RED)
   - `2e91bea` (feat, GREEN)
2. **Task 2: the `rotate_at_utilization` key (D-08)**
   - `e3c332d` (test, RED)
   - `e6a3009` (feat, GREEN)

No REFACTOR commits: the GREEN code needed no cleanup.

## TDD Evidence

RED evidence is nextest JUnit, written with the same `--config-file` `red` profile copy as 55-07 and 55-08. Each record was classified by `gsd_run check tdd-red-evidence`. The records are under `.gsd/tdd-evidence/55-09/`, which is ignored.

- **Task 1 RED:** six `RED_EVIDENCE_OK` / `target_test_failed`.
  - Semantic assessment: each of the six failed a `left == right` assertion. The stub returned `None` where the test expected `Some(..)`:
    - `stage_utilization_takes_the_highest_window`: `None` vs `Some(0.77)`, the plan's required RED.
    - Reset windows: `None` vs `Some(0.5)`.
    - Last event: `None` vs `Some(0.3)`.
    - Range: `None` vs `Some(0.0)`.
    - Phase capture: `None` vs `Some(0.77)`.
    - Float reset: `None` vs `Some(0.95)`.
  - None of the failures was a compile, load or fixture failure.
  - `a_capture_without_telemetry_has_no_utilization` passed against the stub. It only asserts `None`, so it cannot fail before the reader exists. It has no RED record.
- **Task 2 RED:** two `RED_EVIDENCE_OK` / `target_test_failed`.
  - The key test failed on `Ok(None)` vs `Ok(Some(0.9))`.
  - The unreadable-file test failed on the empty warning sink.
- **Failing controls (GREEN):**
  - Replacing the `resetsAt` read with an `as_i64` read, where a float counts as absent, fails `a_float_reset_expires_and_a_malformed_reset_drops_its_window` on `Some(0.95)` vs `Some(0.4)` ("a float reset half a second past has expired").
  - Widening the accepted range to `0.0 <= x <= 1.0` fails the key test on `Some(0.0)`, i.e. `0.0` accepted.
  - Both files were restored to the tested GREEN bytes afterwards.

## Pre-commit Gates

`cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` was run after `git fetch origin develop`, before each GREEN commit:

- Task 1: exit 0, `Checked [   0.125s] 208 checks: 208 pass, 71 skip`, `Summary no semver update required`
- Task 2: exit 0, `Checked [   0.189s] 208 checks: 208 pass, 71 skip`, `Summary no semver update required`

`cargo clippy -p devflow-core --all-targets -- -D warnings` and `cargo fmt --check -p devflow-core` passed before each GREEN commit.

## Plan Verification

- All seven Task 1 named tests and both Task 2 named tests pass. Each ran as its own `--no-tests=fail -E 'test(=…)'` command and reported `1 passed`.
- `cargo nextest run -p devflow-core --lib`: `1518 tests run: 1518 passed, 0 skipped`
- `scripts/check.sh clippy`: `==> check.sh: clippy OK`
- `doc_check::` tests: 22 passed. No `DEVFLOW_*` read or `Command` variant was added.
- Acceptance checks:
  - `pub fn capture_utilization(`, `pub fn stage_utilization(` and `pub fn rotate_at_utilization(` are defined.
  - `capture_utilization` reads `resetsAt` only through `as_f64`, with no `as_i64` read of it.
  - No `std::env::var` read names `rotate_at_utilization`.

## Files Created/Modified

- `crates/devflow-core/src/agent_result.rs`:
  - `capture_utilization`, the private `live_utilization` predicate and `stage_utilization`
  - Seven tests and their helpers (`utilization_event`, `windows_only`, `PHASE44_FIVE_HOUR_RESET`)
- `crates/devflow-core/src/config.rs`:
  - `RotateAtUtilizationKey`, `rotate_at_utilization` and `rotate_at_utilization_to`
  - Two tests

## Decisions Made

- A `resetsAt` of JSON `null` drops its candidate, like any other non-number. Only a missing key means "no reset". This follows the plan's "string, bool, null, object" list and is tested.
- TOML `nan` and `inf` parse as floats. Both are refused by the `is_finite` check, and both are in the refusal test.

## Deviations from Plan

None - plan executed exactly as written.

## Issues Encountered

None.

## User Setup Required

None - no external service configuration required.

## Next Phase Readiness

Plan 55-11 can call `stage_utilization(project_root, phase, now)` and `rotate_at_utilization(project_root)` at stage boundaries to decide early rotation. Neither function is wired into the pipeline yet; that is 55-11's job.

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED

- Commits a8bc794, 2e91bea, e3c332d and e6a3009 are ancestors of HEAD.
- `55-09-SUMMARY.md` exists. Both modified source files carry the planned `pub fn` items.
- `requirements.ready-ids` reports FAIL-02 blocked by a sibling plan that still has no SUMMARY, so it is not marked complete yet.
