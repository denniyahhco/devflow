---
phase: 55-failover-generalized
plan: 12
subsystem: failover
tags: [rust, semver, deprecation, docs, doc_check, failover, rotation, utilization]

requires:
  - phase: 55-failover-generalized
    provides: "the rotation, utilization routing, denial archive, canary re-run and new events built by plans 55-01..55-11"
provides:
  - "#[deprecated] on State.fallback_agent, State.fallback_consumed and config::fallback_agent"
  - "cargo semver-checks --release-type minor against origin/develop: 208 checks pass, exit 0"
  - "operator docs describing the rotation, utilization routing, denial archive, canary re-run and the Phase 55 events"
  - "doc_check test operator_docs_describe_a_rotation_not_a_code_only_fallback and updated fallback fragment lists"
  - "operator-directed: both canary ways out in status and the plain-resume refusal; the utilization gate's own opening line"
affects: [phase-55 verification, phase close-out, docs]

actuals:
  tokens: 17200
  tasks: 2
  commits: 7
plan_head_before: 2493dfdf47aaf81010079a8a70d88b5303b0e346
plan_head_after: d9cc37b618b28264a25ebb98aafb7726299a59d6

tech-stack:
  added: []
  patterns:
    - "stale-wording doc check: a phrase list matched on whitespace-normalized text, with a planted line-wrap control"
    - "a substring-trap fragment is backticked (`utilization`) or replaced by its longer form (fallback_agents)"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/state.rs
    - crates/devflow-core/src/config.rs
    - crates/devflow-core/src/doc_check.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/pipeline_launch.rs
    - crates/devflow-cli/src/pipeline_outcomes.rs
    - crates/devflow-cli/src/pipeline_gate.rs
    - crates/devflow-cli/tests/architecture_wording.rs
    - OPERATIONS.md
    - README.md
    - docs/guides/configuration.md
    - docs/guides/unattended-mode.md

key-decisions:
  - "D-01: the scalar fallback items stay public and carry #[deprecated]; #[allow(deprecated)] with a reason only at State::new and the two tests that pin the old surface; no crate-level allow"
  - "Operator decision (55-10, mention both): status and the plain-resume refusal name resume --agent <same> (runs the delivery canary again) and resume --agent <other> (hands off)"
  - "Operator decision (55-11, own opening line now): the plain utilization gate opens with 'Utilization reached rotate_at_utilization (<u> >= <t>) and every fallback member was refused.' and no longer uses the rate-limit way-on sentence; the RateLimit gate is unchanged"
  - "Operator decision (55-08): the far exhausted-rotation lead keeps devflow stop / resume --agent before the spent/refused lists, and OPERATIONS.md says so"
  - "D-14: no real denial was archived during the phase, so no real-denial fixture was added"

patterns-established:
  - "A doc that names a key whose old name is a substring of the new one is pinned on the new name, with a planted control that the old name alone fails"

requirements-completed: [FAIL-01, FAIL-02, FAIL-05, FAIL-06]

coverage:
  - id: D1
    description: "State.fallback_agent, State.fallback_consumed and config::fallback_agent are #[deprecated]; the workspace is clippy-clean with -D warnings"
    requirement: FAIL-01
    verification:
      - kind: other
        ref: "scripts/check.sh clippy (exit 0); control: removing State::new's allow fails clippy with 'use of deprecated field'"
        status: pass
    human_judgment: false
  - id: D2
    description: "devflow-core's change is additive: cargo semver-checks --release-type minor against origin/develop passes with a non-zero checks count"
    requirement: FAIL-01
    verification:
      - kind: other
        ref: "cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor (208 checks: 208 pass, 71 skip; exit 0)"
        status: pass
    human_judgment: false
  - id: D3
    description: "doc_check refuses the one-hop, Code-only wording in the four operator docs and pins fallback_agents, rotate_at_utilization, the utilization reason and the new events"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/doc_check.rs#doc_check::operator_docs_describe_a_rotation_not_a_code_only_fallback"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/doc_check.rs#doc_check::operations_md_documents_the_fallback_agent_and_its_events"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/doc_check.rs#doc_check::no_environment_variable_selects_the_fallback_agent"
        status: pass
    human_judgment: false
  - id: D4
    description: "Status and the plain-resume refusal name both canary ways out (operator-directed)"
    requirement: FAIL-06
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::recovery_hints_name_another_agent_when_the_recorded_canary_refuses_the_run"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_without_an_agent_still_refuses_a_refused_canary"
        status: pass
    human_judgment: false
  - id: D5
    description: "The plain utilization gate leads with its own line (operator-directed)"
    requirement: FAIL-02
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::utilization_with_every_member_refused_waits_at_a_plain_gate"
        status: pass
    human_judgment: false
  - id: D6
    description: "The operator docs read correctly and are accurate for an operator"
    verification: []
    human_judgment: true
    rationale: "doc_check pins names and refuses stale phrases; whether the prose reads well and matches the operator's intent for the new wording is a judgment"

duration: 38min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 12: Deprecation, semver and rotation docs Summary

**Scalar fallback items deprecated with semver-checks passing (208 checks), the operator docs rewritten for the rotation, utilization routing, denial archive and canary re-run under a doc_check that refuses the one-hop Code-only wording, plus the three operator-directed wording changes.**

## Performance

- **Duration:** about 38 min
- **Started:** 2026-12-16T13:35:29Z
- **Completed:** 2026-12-16T14:13:58Z
- **Tasks:** 2 (plus the operator-directed additions)
- **Files modified:** 12

## Accomplishments

- `#[deprecated]` on `State.fallback_agent`, `State.fallback_consumed` and `config::fallback_agent`. `#[allow(deprecated)]` with a reason comment sits only at `State::new`'s struct literal, `state::tests::fallback_fields_round_trip_and_tolerate_states_predating_them` and `config::tests::fallback_agent_key_resolves_from_devflow_toml`. There is no crate-level allow. Clippy found no other use.
- `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` (origin/develop = f673135, fetched first) printed `Checked [ 0.093s] 208 checks: 208 pass, 71 skip` and `Summary no semver update required`, exit 0. It was run after Task 1 and again at the plan's last commit, with the same result. The deprecation lints are not among the 208 run checks at `--release-type minor`. They are `required_update: Minor` (RESEARCH A2), so a minor release accepts them.
- OPERATIONS.md: the `start` row documents the repeatable `--fallback-agent`, `fallback_agents`, the member refusals, the old-key rename refusal and `rotate_at_utilization`. The `resume` row documents rotation replacement, `--agent` onto an unused member, both canary ways out, utilization routing on an advancing resume, and the resume-time refusal when every member is refused. The `status` row documents the `rotation:` line. The Rate-limit failover section now covers the walk at Plan, Code or Validate, the exhausted-rotation gate, routing on utilization and its plain gate, the handoff prompt block, Codex quota denials, the denial archive, the relaunch-failure gate for any stage, and five events table rows (`agent_health_check_timed_out` with `during` `handoff`, `preflight` and `resume`, `canary_cleared_by_resume`, `utilization_check_skipped`, the `utilization` reason with its `utilization` and `threshold` keys).
- README.md and the configuration and unattended-mode guides now describe the rotation. `configuration.md` shows `fallback_agents = ["codex", "pi"]` and documents `rotate_at_utilization`.
- doc_check: the new `operator_docs_describe_a_rotation_not_a_code_only_fallback` checks ten stale phrases on whitespace-normalized text, with three planted controls (one phrase, a phrase split across a line wrap, and new wording that must not be flagged). The fragment lists pin `fallback_agents` with a substring-trap control, plus `` `utilization` ``, the three new events, README's `fallback_agents` and configuration's `rotate_at_utilization`.

## Operator-directed additions (devflow_ask, answered by the operator)

1. **55-08, far-reset lead order.** The far exhausted-rotation lead already puts the `devflow stop` / `devflow resume --agent` commands before the spent and refused lists. The code was left as it is. OPERATIONS.md now states this order and says it keeps the commands inside a display cut.
2. **55-10, "mention both".**
   - `commands::resume_way_on` (new) gives `status` both ways out while a recorded canary refuses the run:
     - `` `devflow resume --phase N --agent <same>` (runs the delivery canary again) ``
     - `` `devflow resume --phase N --agent <other>` (hands off) ``
   - The plain-resume refusal now reads ``run `devflow resume --phase N --agent <agent>` to run the delivery canary once more, or `devflow resume --phase N --agent <other>` to continue on another agent (either clears the recorded canary)``.
   - The stale doc comment on `commands::resume_verb` ("only a handoff clears that canary") is corrected.
   - Pinning tests updated: `recovery_hints_name_another_agent_when_the_recorded_canary_refuses_the_run` and `resume_without_an_agent_still_refuses_a_refused_canary`.
3. **55-11, "own opening line now".** The plain utilization gate's context now starts with `[never-silent] Utilization reached rotate_at_utilization (0.95 >= 0.90) and every fallback member was refused.`, followed by the existing utilization detail and resume commands. It no longer uses the rate-limit way-on sentence. The RateLimit gate's own text is unchanged. Test: `utilization_with_every_member_refused_waits_at_a_plain_gate` asserts the lead and that `into the same limit until it resets` is absent.

## Task Commits

1. **Task 1: deprecate the scalar fallback items, D-14, semver** – `b5755f4` (feat), `d9cc37b` (refactor: attribute order)
2. **Operator additions 2 and 3** – `7bbf4b2` (test, RED), `4648f24` (feat, GREEN)
3. **Stale source-pin test (#573)** – `a4acad7` (test)
4. **Task 2: operator docs and doc_check** – `3ec8329` (test, RED), `ab85312` (docs, GREEN)

**Plan metadata:** recorded in the docs commit that carries this SUMMARY.

## D-14 conditional fixture

No real denial was archived during the phase. The listing (read only):

```
main: "/var/home/denniyahh/Github/devflow/.devflow/history/rate-limit-events": No such file or directory (os error 2)
wt: ".devflow/history/rate-limit-events": No such file or directory (os error 2)
```

No `real-denial.jsonl` was created and no `test_support` const was added. `agent_result::tests::denial_fixtures_carry_the_live_rate_limit_event_field_set` passes unchanged.

## TDD Gate Compliance

The RED evidence is nextest JUnit from a `--config-file` copy of `.config/nextest.toml` with a `red` profile. Each record was classified by `gsd_run check tdd-red-evidence`. The records are under `.gsd/tdd-evidence/55-12/` (ignored).

- **Operator additions RED (`7bbf4b2`):** three tests, each `RED_EVIDENCE_OK target_test_failed`:
  - The status row named only `` `devflow resume --phase 7 --agent <other>` ``.
  - The refusal named only `--agent <other>`.
  - The gate context began `[never-silent] Answers — approve: relaunches the code stage now on the same agent, into the same limit until it resets`.
  - Each test failed on its planned assertion. The `test_support.rs:242` line in two of them is the isolated child's re-raise, not a separate fault.
- **Operator additions GREEN (`4648f24`):** all three pass. The `failover_e2e` status and resume tests also pass.
- **Task 2 RED (`3ec8329`):** both doc_check tests failed after their planted controls passed, each `RED_EVIDENCE_OK`:
  - The stale-wording test listed 8 phrases in OPERATIONS.md, 1 in README.md and the guides' phrases.
  - The fragment test listed the missing `fallback_agents`, `` `utilization` ``, the three events and `rotate_at_utilization`.
- **Task 2 GREEN:** committed as `docs(55-12)` (`ab85312`), because the change is documentation. The plan's `feat(55-12)` commit `4648f24` descends from the `test(55-12)` commit `7bbf4b2`, so the plan-level RED, then GREEN, ancestry holds.
- **Task 1** is `type="auto"` with no `tdd`. Its failing control: removing `State::new`'s `#[allow(deprecated)]` made `cargo clippy -p devflow-core --lib -- -D warnings` fail with `use of deprecated field state::State::fallback_agent` and `...fallback_consumed`. The file was restored afterwards.

## Decisions Made

- `` `utilization` `` (backticked) is the fragment for the handoff reason. The plan says `utilization`, but the bare word is a substring of `rotate_at_utilization` and `utilization_check_skipped`, which is the substring trap RESEARCH Pitfall 6 warns about.
- The utilization gate no longer carries the "Answers — …" sentence. The operator asked for its own opening line followed by the utilization detail and the way-on commands. That sentence's approve clause is the "into the same limit until it resets" wording the decision removes. The detail already says that approving continues the stage on the same agent and names both resume commands. Reject and abort are no longer listed in this gate's context.
- `status` gets the new `resume_way_on`. `resume_verb` stays as it was for `devflow wait`'s lines, which still name only `--agent <other>`. See Follow-ups.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] Stale source-pin test from plan 55-02 (#573)**
- **Found during:** the full `cargo nextest run -p devflow` after the operator-addition GREEN: 1950 tests run, 1949 passed, 1 failed.
- **Issue:** `architecture_wording::architecture_states_the_stream_reader_drain_bound` pinned `capture_closed: close_shared_capture(&capture, wait),`. Commit 6dd38de (55-02) changed that call to `close_shared_capture(&capture, &pending, wait)`. This blocked `scripts/check.sh all`, which this plan's verification runs.
- **Fix:** filed issue #573 with an Attribution section, then changed the pinned literal to the current call. The drain bound is unchanged.
- **Files modified:** `crates/devflow-cli/tests/architecture_wording.rs`
- **Verification:** the named test passes, and `scripts/check.sh all` exits 0.
- **Committed in:** `a4acad7`

**2. [Process] Attribute order**
- **Issue:** the acceptance criterion asks for `#[deprecated(` directly above the fields. `#[serde(default)]` sat between them.
- **Fix:** reordered the attributes. Clippy, the round-trip test and semver-checks were rerun.
- **Committed in:** `d9cc37b`

**3. [Operator-directed scope] Three wording decisions.** Listed above. They touch `commands.rs`, `pipeline_launch.rs`, `pipeline_outcomes.rs` and `pipeline_gate.rs`, which are outside the plan's `files_modified`.

---

**Total deviations:** 2 auto-fixed (1 blocking, 1 process), plus the operator-directed scope.
**Impact on plan:** No scope creep beyond the operator's decisions and the blocking test fix.

## Issues Encountered

None beyond #573.

## Verification

- `scripts/check.sh all`: exit 0, `==> check.sh: all OK`. nextest: `3499 tests run: 3499 passed (2 slow), 58 skipped`. The doctests passed.
- `cargo semver-checks ... --release-type minor`: `208 checks: 208 pass, 71 skip`, exit 0, at the final code commit.
- `cargo machete`: no unused dependencies. `cargo deny check`: advisories, bans, licenses and sources ok.
- The three named Task 2 tests and the D-14 field-set test pass, one test per `cargo nextest ... --no-tests=fail -E 'test(=...)'` command.
- No environment variable or `Command` variant was added. `doc_check::no_environment_variable_selects_the_fallback_agent` stays green.

## Known Stubs

None.

## Follow-ups (not in this plan's files)

- `devflow wait` and `devflow pause` lines still name only `devflow resume --phase N --agent <other>` (through `resume_verb`) while a recorded canary refuses the run. The operator's decision covered `status` and the plain-resume refusal. Recommendation: give `wait` the same two-way text. The one complication is its `{resume}{reviews}` launch-failure line, which appends ` --reviews` to a single command.
- Issue #573 (stale source-pin test) is fixed here by `a4acad7`. Close it when the phase merges.
- Whether the new operator-facing wording reads well is the operator's call (coverage D6).

## User Setup Required

None.

## Next Phase Readiness

Ready for 55-13 (#434, the agent-hooks launch-guard removal), the phase's last plan. FAIL-01, FAIL-02, FAIL-05 and FAIL-06 have no open sibling plan after this one.

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED

- All nine modified files and this SUMMARY exist.
- Commits b5755f4, 7bbf4b2, 4648f24, a4acad7, 3ec8329, ab85312, d9cc37b and a02b2f5 are ancestors of HEAD. `gsd_run check evaluation-scope --plan 55-12 --commits-only` resolves the plan's commits on this branch.
- Acceptance re-run: `#[deprecated(` is directly above `pub fallback_agent:`, `pub fallback_consumed:` and `pub fn fallback_agent(`. There is no `#![allow(deprecated)]`. `FALLBACK_ROW_FRAGMENTS` holds `fallback_agents` and no entry that is exactly `fallback_agent`. The stale list holds all ten literals.
