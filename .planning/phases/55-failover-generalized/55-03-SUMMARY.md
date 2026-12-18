---
phase: 55-failover-generalized
plan: 03
subsystem: rate-limit classification
tags: [rust, serde_json, codex, claude, failover, rate-limit]

requires:
  - phase: 30
    provides: "is_top_level provenance predicate and the T-30-12 top-level-only rule on the stream path"
  - phase: 13
    provides: "parse_codex_event_result (Codex --json JSONL parser) and the single-document detect_claude_rate_limit"
provides:
  - "CODEX_QUOTA_PREFIXES and codex_quota_retry: a Codex quota turn.failed is RateLimited (D-07b, #571)"
  - "top-level-only detect_claude_rate_limit decision and retry text (D-15, #272)"
  - "removal of json_scan, json_has_str, json_has_i64, json_find_key"
affects: [failover, rotation, rate-limit gate, pipeline_launch RateLimited arm, 55-08 two-hop test]

actuals:
  tokens: 7955
  tasks: 2
  commits: 4
plan_head_before: 69b51d9a2715342ffd7e73050b183a6e5cf1bd56
plan_head_after: f2793a8207d437a594eda4a8f189640370ba2d01

tech-stack:
  added: []
  patterns:
    - "A quota denial is decided only from fields the agent CLI itself sets at the top level, on both the Codex JSONL and the Claude single-document paths"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/agent_result.rs

key-decisions:
  - "Codex quota match is a prefix match on the final turn.failed error.message after leading whitespace; a mid-sentence mention stays Failed"
  - "The 429 is matched only inside codex's retry-exhausted render `exceeded retry limit, last status: 429`; a bare `Too Many Requests` is not matched (no Codex render of it alone is known)"
  - "Empty `try again at` text falls back to `usage limit`, the same guard detect_codex_rate_limit applies"
  - "Single-document retry text order: top-level retry_after, message, scalar error, then the one-level error.message path, else usage limit; no recursive lookup"
  - "The deep-nesting test was renamed and flipped in the RED commit, since its old assertion pinned the nested match #272 removes"

patterns-established:
  - "Quota classification reads CLI-set top-level fields with a direct Value::get, never a recursive traversal"

requirements-completed: [FAIL-01]

coverage:
  - id: D1
    description: "A Codex JSONL capture whose final turn.failed message is a CLI quota denial (usage limit with U+2019 or ASCII apostrophe, out of credits, Quota exceeded, retry-limit 429) is RateLimited with the try-again text or `usage limit`"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::a_codex_usage_limit_turn_failed_is_rate_limited"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::evaluate_layer1_reports_a_codex_jsonl_quota_denial_as_rate_limited"
        status: pass
    human_judgment: false
  - id: D2
    description: "Controls: an ordinary Codex turn.failed, a status-500 retry limit and a mid-sentence quota phrase stay Failed; agent item text and an earlier error event never classify a quota"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::an_ordinary_codex_turn_failed_stays_failed"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::agent_authored_codex_item_text_never_classifies_a_quota"
        status: pass
    human_judgment: false
  - id: D3
    description: "The single-document classifier decides a rate limit on top-level fields only; a nested 429 and a subagent's quota result decide nothing; a top-level one still does"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::the_single_document_classifier_reads_top_level_fields_only"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::detect_rate_limit_ignores_a_deeply_nested_marker_without_overflow"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::an_error_rate_limit_result_is_rate_limited_on_both_paths"
        status: pass
    human_judgment: false
  - id: D4
    description: "The single-document retry text comes from top-level fields and the exact error.message path only; a nested retry_after never sets a relaunch time"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::the_single_document_retry_text_is_read_from_top_level_fields_only"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/agent_result.rs#agent_result::tests::detect_claude_json_rate_limit_by_429"
        status: pass
    human_judgment: false
  - id: D5
    description: "A real codex-cli 0.177.4 quota denial arrives as an `error` event then `turn.failed` with error.message, and its retry-limit render is `429 Too Many Requests`"
    verification: []
    human_judgment: true
    rationale: "RESEARCH A1: the message strings are in the installed binary, but no live Codex quota capture has been observed; 55-08's two-hop test uses a stub"

duration: 19min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 03: Codex Quota and Top-Level-Only Classifier Summary

**A Codex quota `turn.failed` (usage limit, out of credits, Quota exceeded, retry-exhausted 429) now classifies `RateLimited` from the final `error.message` alone, so a rotation can leave Codex (#571). The single-document Claude classifier decides a rate limit and its retry text from top-level fields only, so a nested 429 or `retry_after` can no longer spend a rotation member or set the relaunch time (#272). The recursive JSON scan helpers are gone.**

## Performance

- **Duration:** 19 min
- **Started:** 2026-12-16T00:30:34Z
- **Completed:** 2026-12-16T00:49:49Z
- **Tasks:** 2
- **Files modified:** 1

## Accomplishments

- **D-07b, Codex quota (#571).** `parse_codex_event_result` returned `Failed` on a final `turn.failed` whatever the message said. It now calls `codex_quota_retry(error.message)` and returns `rate_limited_result(retry)` on a match. `CODEX_QUOTA_PREFIXES` holds `You’ve hit your usage limit` (U+2019), `You've hit your usage limit`, `Your workspace is out of credits`, `Quota exceeded. Check your plan and billing details.` and `exceeded retry limit, last status: 429`. The retry text is what follows a case-insensitive `try again at `, trimmed of trailing `.`, `,` and `;`. It is used only when non-empty, otherwise the text is `usage limit`. Only that field on the final terminal event is read. Agent `item.*` text and the earlier `error` event are never read.
- **#272, single-document classifier.** `detect_claude_rate_limit` decides on top-level `subtype == "error_rate_limit"` or a top-level 429 in `api_error_status`, `status` or `status_code`, and requires `is_top_level` (no non-null `parent_tool_use_id`). The retry text is read with direct `get`s: `retry_after`, `message`, a scalar `error`, then `error.message`, else `usage limit`.
- **Dead code removed.** `json_scan`, `json_has_str`, `json_has_i64` and `json_find_key` had no other callers. The seven intra-doc links that named them are now plain code spans that say "the recursive scan removed in #272".
- **Assumption, carried in the doc comment (RESEARCH A1).** The message strings were found in the installed `codex-cli 0.177.4` binary (planner scan, 2026-12-15). The JSONL envelope (an `error` event, then `turn.failed` with `error.message`) and the exact retry-limit render (`429 Too Many Requests`) have not been observed in a live capture. A Codex reset is a local time with no zone, so `reset_time::parse_reset_time` reads nothing from it and the gate carries no `not_before`.

## Task Commits

1. **Task 1: A Codex usage-limit turn.failed is RateLimited (D-07b)**: `a2ff728` (test, RED), `cfa84ec` (fix, GREEN)
2. **Task 2: The single-document classifier reads top-level fields only (#272)**: `b780a8e` (test, RED), `f2793a8` (fix, GREEN)

No REFACTOR commits were needed.

## TDD Evidence

RED evidence is nextest JUnit from a `red` profile (a copy of `.config/nextest.toml` under `/tmp/gsd-exec-55/55-03/`). Each record was classified with `gsd_run check tdd-red-evidence` and returned `RED_EVIDENCE_OK` (records under `.gsd/tdd-evidence/55-03/`, which git ignores).

- **Task 1 RED.** Target: `a_codex_usage_limit_turn_failed_is_rate_limited`. It failed with `left: Some(Failed), right: Some(RateLimited)` on the first case (U+2019 usage limit). `evaluate_layer1_reports_a_codex_jsonl_quota_denial_as_rate_limited` failed the same way through `evaluate_layer1`. The two guard tests (`an_ordinary_codex_turn_failed_stays_failed`, `agent_authored_codex_item_text_never_classifies_a_quota`) passed at RED, as they should. Semantic assessment: the target ran and failed on the planned assertion for the intended reason, the `turn.failed` branch ignoring the message.
- **Task 1 controls, after GREEN, each reverted:** removing the U+2019 prefix failed the target on the first case (`Some(Failed)`). Removing the `!retry.is_empty()` filter failed it on `Try again at .` with reason `rate limited until `. Swapping the prefix match for `contains` failed `an_ordinary_codex_turn_failed_stays_failed` on the mid-sentence `out of credits` case.
- **Task 2 RED.** Targets: `the_single_document_classifier_reads_top_level_fields_only` failed on the nested `tool_result.status_code` 429 case (`left: Some("usage limit"), right: None`). `the_single_document_retry_text_is_read_from_top_level_fields_only` failed with `left: Some("1700000000"), right: Some("usage limit")`. The renamed `detect_rate_limit_ignores_a_deeply_nested_marker_without_overflow` failed with `Some("deep")`. Semantic assessment: each target ran and failed on its planned assertion, the recursive scan matching a nested field.
- **Task 2 controls, after GREEN, each reverted:** removing the `is_top_level` check failed the first target on the `parent_tool_use_id` case. Removing the `error.message` path failed `detect_claude_json_rate_limit_by_429` (`Some("usage limit")`).

## Verification

- All 11 named tests from both tasks' `<automated>` blocks pass, one `cargo nextest run --no-tests=fail -E 'test(=…)'` per test.
- `cargo nextest run -p devflow-core --lib`: 1488 passed.
- `scripts/check.sh clippy`: OK.
- `cargo nextest run -p devflow --bin devflow`: 1136 passed, 3 skipped. This was an extra regression check, because the classifier feeds the CLI's outcome handling.
- `cargo fmt --all -- --check`: clean. No `DEVFLOW_*` env read or `Command` variant was added, so doc_check is not affected.
- No `pub` item changed, so no semver-checks run was due.

## Files Created/Modified

- `crates/devflow-core/src/agent_result.rs`: `CODEX_QUOTA_PREFIXES`, `codex_quota_retry`, the `turn.failed` quota branch, the top-level-only `detect_claude_rate_limit`, the removal of the four recursive helpers, the doc-link rewrites, and the seven tests (six new and one renamed).

## Decisions Made

- The Codex quota tests check `reason` and `decided_by_layer: Some(1)` for every case, Quota exceeded included, which is stricter than the plan's "→ RateLimited" for that case.
- `agent_authored_codex_item_text_never_classifies_a_quota` also checks the item capture through `evaluate_layer1`. It adds one more case: a quota item and a quota `error` event, followed by an ordinary `turn.failed`, stays `Failed` with the ordinary reason. Together these cover T-30-12's "never the earlier `error` event".
- The renamed deep-nesting test went into the RED commit. Its old assertion pinned the nested match that #272 removes, so it is RED evidence too.
- The Task 2 GREEN commit also rewraps the `parse_codex_event_result` doc paragraph from Task 1. The change is only to line wrapping.

## Deviations from Plan

None. The plan was executed as written. The test additions above stay within the tasks' test scope.

## Issues Encountered

- **The commit guard needed an issue for the Task 1 fix commit.** `bash-command-guard.py` refuses a `fix` commit that names no issue, and D-07b had no GitHub issue. I filed #571 with `## Attribution` (introduced by db7d4f4, `feat(13-03)`; the parser was written against the documented schema with no quota payload, and the plain-text heuristic excludes JSON lines), Priority High and an Estimate. The fix commit references it.
- **#272 had no `## Attribution` section.** As the global rules require, I added a comment with one: introduced by 5900991 `feat: detect agent rate limits`. The WR-12 test later pinned the nested match as intended behaviour.
- **The Task 2 GREEN subject was 73 characters.** I amended the unpushed commit to `fix(55-03): decide single-document rate limits at top level (#272)`.
- **Pre-existing rustdoc broken links (not from this plan).** `cargo doc -p devflow-core --document-private-items` with broken links denied reports unresolved links in `agent.rs`, `agents/opencode.rs`, `gates.rs`, `gsd_reader.rs`, `phase_id.rs` and `prompt.rs`, and none in `agent_result.rs`. They are out of scope and were not fixed. The gate does not run rustdoc with these lints denied.

## User Setup Required

None. No external service configuration is required.

## Next Phase Readiness

- The 55-08 two-hop rotation test can rely on a Codex `turn.failed` quota message classifying as `RateLimited`. Per 55-08's ledger, its stub should use one of the prefixes above.
- Open assumption (D5): no live Codex quota capture has been observed. A real capture from a dogfood run would close RESEARCH A1.

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED
