---
phase: 55-failover-generalized
plan: 07
subsystem: agent_result
tags: [rust, rate-limit, capture, archive, fixtures, FAIL-05, "#274"]

requires:
  - phase: 55-02
    provides: "final stream capture including the torn tail the bounded close appends (finish_stream_threads, then the order-1 re-classification)"
  - phase: 55-03
    provides: "wave-1 base this plan builds on"
provides:
  - "two committed live rate_limit_event fixtures with provenance (phase 44 line 11; a newer line whose unifiedWindows carry status)"
  - "test_support::{LIVE_RATE_LIMIT_EVENT_PHASE44, LIVE_RATE_LIMIT_EVENT_WINDOW_STATUS, live_shape_denial_event} (test-support feature)"
  - "agent_result::rate_limit_events_dir and archive_first_denial_event (pub(crate))"
  - "run_stage archives each stream capture's first denial event after the stream threads finish"
  - "#[deprecated] on capture_shows_rate_limit_denial (#274)"
affects: [failover, rate-limit classification, .devflow/history layout, CLI e2e stubs]

actuals:
  tokens: 11045
  tasks: 3
  commits: 4
plan_head_before: 5690ade529cd39cacf29a4540e09750f4fff929d
plan_head_after: d65e5a0f5ac9e27442b55fd33e7dcda91826fdb4

tech-stack:
  added: []
  patterns:
    - "Denial fixtures are a committed live line with one field set through serde_json::Value, never a string replace"
    - "Evidence archive lives beside history/phase-NN/, never inside it, and is named per capture so dedup is exact-name"

key-files:
  created:
    - crates/devflow-core/tests/fixtures/rate-limit-events/phase44-allowed-warning.jsonl
    - crates/devflow-core/tests/fixtures/rate-limit-events/windows-with-status.jsonl
  modified:
    - crates/devflow-core/src/test_support.rs
    - crates/devflow-core/src/agent_result.rs
    - crates/devflow-core/src/monitor.rs

key-decisions:
  - "The newer-shape fixture is line 21 of the main checkout's .devflow/phase-53.2-stdout: top-level keys type, rate_limit_info, uuid, session_id (no written_at), copied verbatim"
  - "A missing capture archives nothing and returns Ok(None), not an error: there is no evidence to keep"
  - "capture_started_ms is taken immediately before spawn_stage_agent; a pre-epoch clock gives 0"
  - "The archive runs for the stream shape only, after finish_stream_threads and the order-1 re-classification; a failure is a warn!, never a stage failure"

patterns-established:
  - "Field-set check for a fixture: compare rate_limit_info keys, unifiedWindows window names and per-window keys against the live line; the error names every missing and extra key"

requirements-completed: [FAIL-05]

coverage:
  - id: D1
    description: "Both live rate_limit_event shapes are committed byte for byte with provenance, carry only the phase 44 line's top-level keys, and denial fixtures built from them keep the live field set with only rate_limit_info.status flipped; the old-shape fixture fails the field-set check"
    requirement: FAIL-05
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::denial_fixtures_carry_the_live_rate_limit_event_field_set"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::the_committed_live_lines_carry_only_rate_limit_fields"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::claude_stream_final_turn_denial_rate_limit_event_is_rate_limited"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::claude_stream_denial_without_resets_at_says_no_reset_time_was_given"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::an_ordinary_capture_is_not_mistaken_for_a_quota_denial"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::only_top_level_rate_limit_events_and_results_decide_a_denial"
        status: pass
    human_judgment: false
  - id: D2
    description: "Each stage capture's first top-level non-allowed rate_limit_event is archived verbatim once under .devflow/history/rate-limit-events/, per capture, with a safe file name, and survives capture pruning"
    requirement: FAIL-05
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::the_first_denial_event_of_a_capture_is_archived_once"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::two_captures_with_identical_denial_bytes_each_archive_their_own"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::a_denial_with_no_stage_is_archived_as_unstaged"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::allowed_and_allowed_warning_events_are_not_archived"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::an_unknown_non_allowed_status_is_archived_but_not_classified"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::a_subagent_denial_event_is_not_archived"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::an_unsafe_uuid_falls_back_to_the_line_hash"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::capture_pruning_keeps_archived_denial_events"
        status: pass
      - kind: integration
        ref: "crates/devflow-core/src/monitor.rs#monitor::tests::a_stage_capture_with_a_denial_is_archived_after_the_stage"
        status: pass
    human_judgment: false
  - id: D3
    description: "capture_shows_rate_limit_denial is #[deprecated] with a #274 note that does not name the crate-private capture_rate_limit_denial; the workspace clippy gate passes"
    verification:
      - kind: other
        ref: "scripts/check.sh clippy"
        status: pass
    human_judgment: false

duration: 12min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 07: First-Denial Archive and Live Fixtures Summary

**Each stage capture's first quota-denial `rate_limit_event` is now kept verbatim in `.devflow/history/rate-limit-events/`, where capture pruning cannot reach it. Every denial test fixture is now the committed live event shape (`utilization`, `unifiedWindows`), and only its status is flipped. `capture_shows_rate_limit_denial` is deprecated (#274).**

## Performance

- **Duration:** 12 min
- **Started:** 2026-12-16T01:54:01Z
- **Completed:** 2026-12-16T02:06:26Z
- **Tasks:** 3 (Task 3 changed no file, so it has no commit)
- **Files modified:** 5 (2 created)

## Accomplishments

- Two live fixtures committed byte for byte:
  - `phase44-allowed-warning.jsonl` is `cmp`-identical to line 11 of the phase 44 evidence file.
  - `windows-with-status.jsonl` holds a newer line whose `unifiedWindows` entries carry `status`.
  - `test_support` exposes both with provenance docs, plus `live_shape_denial_event(live, resets_at)`.
- `v3_rate_limit_event` now sets the status on the live phase 44 line through `serde_json::Value`. `V3_RATE_LIMIT_EVENT_ALLOWED` stays as the planted old-shape control and as the `overageStatus` trap for the three tests that use it directly.
- `archive_first_denial_event(project_root, phase, stage: Option<Stage>, capture, capture_started_ms)` archives the event and dedups per capture on the exact file name. `run_stage` takes `capture_started_ms` before spawn and calls the archive after `finish_stream_threads` and the order-1 re-classification, for the stream shape only.
- `#[deprecated]` on `capture_shows_rate_limit_denial`. Its two tests carry `#[allow(deprecated)] // #274: pinned until removal`. Its body is unchanged.

## Task Commits

1. **Task 1: commit both live fixture shapes and the field-set check (D-14, Q7)**: `66192ab` (test, RED), `2f8264c` (feat, GREEN)
2. **Task 2: archive the first denial event of each capture, idempotently, outside pruning (D-13)**: `4e27586` (test, RED), `d65e5a0` (feat, GREEN)
3. **Task 3: whole-crate gate under clippy -D warnings**: no commit. `scripts/check.sh clippy` passed with no finding, so nothing changed.

**Plan metadata:** recorded in the docs commit that carries this SUMMARY.

## Fixture Provenance (D-14, operator Q7)

| Fixture | Source | Top-level keys | `rate_limit_info.status` |
|---------|--------|----------------|--------------------------|
| `phase44-allowed-warning.jsonl` | `.planning/milestones/v2.8.0-phases/44-codex-end-to-end-verification/44-evidence/dogfood-run-01-define-stdout.jsonl` line 11 (`sed -n 11p`) | `type`, `rate_limit_info`, `uuid`, `session_id` | `allowed_warning` |
| `windows-with-status.jsonl` | main checkout `.devflow/phase-53.2-stdout` line 21 (`sed -n 21p`; gitignored, local only) | `type`, `rate_limit_info`, `uuid`, `session_id` | `allowed`; both windows `status: allowed`; carries `overageStatus: "rejected"` |

- Selection: `rg -n --no-ignore '"type":"rate_limit_event"'` over the `.devflow/` stdout captures. The candidates were narrowed to lines with a `"status"` inside `"five_hour":{` and no `written_at`. The line was copied verbatim, and no key was removed.
- Secrets and PII check: a case-insensitive grep of both files for `home`, the username, `@`, `token`, `secret`, `key`, `/var`, `password`, `bearer` and `sk-` matched nothing (exit 1). The only identifiers are the event `uuid` and `session_id`, which are opaque UUIDs.
- `agent_result::tests::the_committed_live_lines_carry_only_rate_limit_fields` passes on both lines. Its planted control adds a top-level `written_at` and fails with text that names `written_at`.
- **Every denial fixture is still synthetic in its status.** The local captures hold no real `rejected` event (RESEARCH "Live rate_limit_event shapes": rejected 0), so the shape of a real Claude `rejected` event is still unverified. The new archive is how the first real one will be kept.

## TDD Gate Compliance

RED evidence is nextest JUnit, written by a `--config-file` copy of `.config/nextest.toml` that adds a `red` profile. Each record was classified by `gsd_run check tdd-red-evidence`. The records are under `.gsd/tdd-evidence/55-07/` (ignored).

- Task 1 RED, both `RED_EVIDENCE_OK`:
  - `denial_fixtures_carry_the_live_rate_limit_event_field_set` failed on `the denial's status must be flipped to rejected`, getting `allowed_warning`, because the scaffold `live_shape_denial_event` returned the line unchanged.
  - `claude_stream_final_turn_denial_rate_limit_event_is_rate_limited` expected `rate limited until 1788037200`, the reset read from the parsed live line, and got `rate limited until 1785645600` from the old-shape fixture.
  - `the_committed_live_lines_carry_only_rate_limit_fields` is a guard on committed data and has no implementation to wait for, so it passed at RED. Its in-test `written_at` control is the failing arm.
  - `claude_stream_denial_without_resets_at_says_no_reset_time_was_given` was a refactor of the test (parsed JSON instead of a string replace) and passed before and after.
- Task 2 RED: seven `RED_EVIDENCE_OK`. Six `agent_result` tests failed on their planned "is archived" expectation, because the scaffold returned `Ok(None)`. The `monitor` test failed on `exactly one archive expected: []`.
- The two controls, `allowed_and_allowed_warning_events_are_not_archived` and `a_subagent_denial_event_is_not_archived`, pass vacuously against a stub that archives nothing. Mutations against the GREEN code showed that each guard is load-bearing. Each mutation failed its test, and the file was restored and confirmed with `cmp`:

  | Mutation against the GREEN code | Test that failed |
  |---|---|
  | Drop the `is_top_level` filter | `a_subagent_denial_event_is_not_archived` |
  | Archive every status | `allowed_and_allowed_warning_events_are_not_archived` |
  | Write the archive into `history/phase-88` | `capture_pruning_keeps_archived_denial_events` |
  | Leave `capture_started_ms` out of the name | `two_captures_with_identical_denial_bytes_each_archive_their_own` |
- Gate order: each `test(55-07)` commit comes before its `feat(55-07)` commit. No REFACTOR commit was needed.

## Verification

- Semver gate before Task 1's commits and again before Task 2's GREEN commit: `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` (with `origin/develop` fetched, at f673135) exited 0 both times. Output: `Checked [   0.121s] 208 checks: 208 pass, 71 skip` (Task 1) and `Checked [   0.120s] 208 checks: 208 pass, 71 skip` (Task 2), each followed by `Summary no semver update required`.
- Task 1's `<automated>` chain (six named tests): exit 0. Task 2's `<automated>` chain (nine named tests): exit 0.
- Plan `<verification>`:
  - `cargo nextest run -p devflow-core --lib`: 1509 passed, 0 skipped. This ran on the exact tree committed as `d65e5a0`.
  - `scripts/check.sh clippy`: `clippy OK`. Its output has no `use of deprecated` and no `error:`.
- Also run: `cargo fmt --check` (clean) and the `doc_check::` tests (22 passed). This plan adds no `DEVFLOW_*` env read and no `Command` variant.
- Acceptance greps:
  - Neither updated test contains `1785645600`.
  - `V3_RATE_LIMIT_EVENT_ALLOWED` is still defined.
  - `pub fn live_shape_denial_event(` is at test_support.rs:980.
  - `archive_first_denial_event` takes `stage: Option<Stage>`.
  - There is no `ends_with(` in the archive function.
  - The `#[deprecated(` note contains `#274` and does not contain `capture_rate_limit_denial`.
  - No `#![allow(deprecated)]` exists under `crates/`.

## Files Created/Modified

- `crates/devflow-core/tests/fixtures/rate-limit-events/phase44-allowed-warning.jsonl`: phase 44 evidence line 11, byte-identical.
- `crates/devflow-core/tests/fixtures/rate-limit-events/windows-with-status.jsonl`: the newer live line whose windows carry `status`.
- `crates/devflow-core/src/test_support.rs`: the two `include_str!` constants with provenance docs, and `live_shape_denial_event`.
- `crates/devflow-core/src/agent_result.rs`:
  - New items: `rate_limit_events_dir`, `archive_first_denial_event`, `is_archivable_denial`, `is_safe_archive_uuid`, `fnv1a_64` and `RATE_LIMIT_ALLOWED_STATUSES`.
  - `#[deprecated]` on `capture_shows_rate_limit_denial`.
  - The rewritten `v3_rate_limit_event`, the field-set and live-lines tests, the eight archive tests, and the two updated tests.
- `crates/devflow-core/src/monitor.rs`: `epoch_millis_now`, the `capture_started_ms` capture before spawn, the archive call after the stream threads finish, and the `run_stage` archive test.

## Decisions Made

- The newer fixture comes from `.devflow/phase-53.2-stdout` line 21. Its four top-level keys match the phase 44 line exactly, and it was taken verbatim.
- A missing capture returns `Ok(None)`. There is nothing to archive, and an error would only add a warning to stages that never captured.
- In the field-set test, `rate_limit_info.status` is removed with `shift_remove`, which keeps key order, and the rest is compared as JSON values. The no-reset test uses `remove("resetsAt")`, as the plan says (serde_json `preserve_order` is on). Key order does not affect its assertion.

## Deviations from Plan

None. The plan was executed as written. Task 3 found nothing to fix, so it has no commit.

## Issues Encountered

None.

## Known Stubs

None. The RED scaffolds in `66192ab` and `4e27586` were replaced by `2f8264c` and `d65e5a0`.

## Threat Flags

None. The new file write is T-55-14 in the plan's register. It is mitigated: the name uses only the phase id, the stage, an epoch and a validated uuid or hash, and `an_unsafe_uuid_falls_back_to_the_line_hash` covers it.

## User Setup Required

None. No external service configuration is required.

## Next Phase Readiness

- The CLI e2e stubs can build live-shape denials with `devflow_core::test_support::live_shape_denial_event` (test-support feature).
- Still open (RESEARCH A4, unverified): `devflow discard` or `cleanup` deleting `.devflow/history/` would also remove the archives. D-13 requires them to survive capture pruning only.

## Self-Check: PASSED

- All five key files exist on disk.
- Commits `66192ab`, `2f8264c`, `4e27586` and `d65e5a0` are ancestors of HEAD.
- `gsd_run check evaluation-scope --plan 55-07 --commits-only` resolves all four on this branch.

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*
