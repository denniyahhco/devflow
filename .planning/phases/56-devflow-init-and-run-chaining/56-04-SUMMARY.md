---
phase: 56-devflow-init-and-run-chaining
plan: 04
subsystem: cli
tags: [rust, cli, gates, validate, d-20, d-21, d-22, d-23, tdd]

requires: []
provides:
  - "gates::Gates::open_registered_with_approve_clause and gates::approve_clause_from_gate_text: a gate file's `approve_clause` key, written with the gate and read from text the caller holds"
  - "pipeline_gate::GatePrompt.approve_clause: the short form, written again on every reopen after a refused answer"
  - "pipeline_outcomes::approve_text (clause and short form from Evidence), approve_short_form and lead_with_way_on_over"
affects: [56-13, 56-17]

actuals:
  tokens: 115000
  basis: touched
  tasks: 3
  commits: 6
plan_head_before: e6fcabd4b8b58bdb2e70cd3a3771ea8d3880d149
plan_head_after: 3ff990fca50517bdd548bad820cfca4ddf8ca9b5

tech-stack:
  added: []
  patterns:
    - "The long and the short approve text come from one match over the router's step, so they cannot name different steps"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/gates.rs
    - crates/devflow-cli/src/pipeline_gate.rs
    - crates/devflow-cli/src/pipeline_outcomes.rs
    - crates/devflow-cli/src/code_gaps.rs
    - crates/devflow-cli/tests/supervisor_e2e.rs

key-decisions:
  - "[auto] At a failure_cap gate over a changed reviewer the clause says approve opens a new gate that lists the files, whose approve acknowledges them: that gate lists no file, so approve_route reopens (D-25), and the planned words would have been false there"
  - "[auto] The short form claims \"does not finish the run\" only for the gap-closure pass; a review round or a new Validate can end in a finish in auto mode"

patterns-established:
  - "A call that opens a verification gate sets GatePrompt.approve_clause; a source scan reports one that does not"

requirements-completed: ["#541"]

coverage:
  - id: D1
    description: "A verification gate's approve clause says what approve runs over the evidence it opened with, for every GSD status, PASS and review fact, and ends with the note that a changed status decides"
    requirement: "#541"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::the_approve_clause_is_right_for_every_evidence_row"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::the_approve_clause_names_the_step_the_router_takes"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::a_gaps_found_gate_says_approve_runs_gap_closure"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::no_verification_gate_shows_the_old_rule_at_gaps_found"
        status: pass
    human_judgment: false
  - id: D2
    description: "Every site that opens a verification gate carries the clause and the short form, the Code gate and the reopens included; the reviewer-change reopen is the one named exception"
    requirement: "#541"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::every_verification_gate_site_sets_a_short_form"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::a_code_stage_gaps_found_gate_says_approve_runs_gap_closure"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::a_reopened_human_needed_gate_carries_its_clause"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::every_gate_names_only_the_routes_its_answers_run"
        status: pass
    human_judgment: false
  - id: D3
    description: "The short form is stored under its own key in the gate file, by the gate's own write, and survives a refused answer"
    requirement: "#541"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/gates.rs#gates::tests::approve_clause_is_stored_beside_the_gate_and_read_back"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::the_short_form_survives_a_refused_answer"
        status: pass
    human_judgment: false
  - id: D4
    description: "The external-review gates' contexts are byte for byte what they were, and a reviewer-change gate still approves"
    requirement: "#541"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::review_gate_contexts_are_unchanged"
        status: pass
    human_judgment: false
  - id: D5
    description: "The whole clause and the start of the cause are inside the 450 characters status and gate list show"
    requirement: "#541"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::the_status_cause_starts_inside_the_display_bound"
        status: pass
    human_judgment: false
  - id: D6
    description: "No gate text tells the operator that approve accepts a result GSD reported as having gaps"
    requirement: "#541"
    verification: []
    human_judgment: true
    rationale: "The plan marks this prohibition as verified by judgment. The tests pin the exact words; whether they can still be misread is for a reader."

duration: 40min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 04: Approve clause from the opening evidence Summary

**A Validate gate now says what `approve` will run over the evidence it opened with (at `gaps_found`: a gap-closure pass that does not finish the run), and its gate file holds the same in a few words for `wait`**

## Performance

- **Duration:** about 40 min
- **Completed:** 2026-12-28
- **Tasks:** 3 of 3
- **Files modified:** 5

## Accomplishments

- At `gaps_found` the gate reads: "approve: GSD's status is `gaps_found` (gaps remain), so approve runs a gap-closure pass (Plan `--gaps`, Code `--gaps-only`, then Validate) and does not finish the run (approve reads GSD's status again; if it has changed, the new status decides)".
- Every other status has its own clause, taken from `next_step` over the opening evidence. Two gates of one kind with different evidence show different clauses.
- Where no status could be read, and at `no_gap_closure_plan`, the general rule stands as "does not accept this result; it reads GSD's status again and continues from what it finds, …".
- The gate file has an `approve_clause` key, written with the gate and again on every reopen after a refused answer. `GateFile`, `GateLabel` and `OpenGate` have no new field.
- No route, gate kind or answer changed: `next_step`, `review_row`, `approve_route`, `step_phrase` and `review_gate_context` are identical to the plan's first parent commit.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. `gaps_found` at Validate, and the stored short form | `4cd8ab7` | `17d0c29` |
| 2. Every evidence row | `a83b3cc` | `d4d9290` |
| 3. The sites that build their own context | `862c5dd` | `3ff990f` |

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for each run below, and each failure was read.

| Test | How it failed |
|------|---------------|
| `approve_clause_is_stored_beside_the_gate_and_read_back` | read back `None` |
| `a_gaps_found_gate_says_approve_runs_gap_closure` | the generic rule was in the context |
| `the_short_form_survives_a_refused_answer` | `None` in the first gate file |
| `the_approve_clause_is_right_for_every_evidence_row` | the old rule over a failed read |
| `no_verification_gate_shows_the_old_rule_at_gaps_found` | the old rule where no evidence is given |
| `the_status_cause_starts_inside_the_display_bound` | the clause did not end with the D-21 note |
| `every_gate_names_only_the_routes_its_answers_run` (edited in Tasks 2 and 3) | the old rule at `clean_pass`; then the general rule on the reopened gate |
| `an_approve_at_the_failure_cap_acknowledges_no_undisclosed_reviewer_change` | the old rule at the failure cap |
| `the_approve_clause_names_the_step_the_router_takes` | the old rule over `passed` without a PASS |
| `a_code_stage_gaps_found_gate_says_approve_runs_gap_closure` | the general rule at Code |
| `a_reopened_human_needed_gate_carries_its_clause` | the general rule on the reopened gate |
| `every_verification_gate_site_sets_a_short_form` | four sites reported |

**Passed when first run:** `review_gate_contexts_are_unchanged`, by design. Its literals were captured from the unchanged code, and it fails when one word of a review context changes. The length half of the display-bound test also held before the change; its control, and a mutation that lengthens the `human_needed` clause, fail it.

## Verification

- Every test the plan names passes by exact name.
- `devflow` binary: 1278 passed. `supervisor_e2e`: 18 passed. The other `devflow` test binaries: 822 passed. `devflow-core --lib`: 1514 passed.
- `cargo semver-checks` against `origin/develop`: 208 checks, no update required.
- `scripts/check.sh clippy`, `cargo fmt --all --check`, `cargo machete` and `cargo deny check`: clean. No `too_many_arguments` allowance was added.
- `state_and_gate_modules_mutate_files_only_through_the_durable_helpers` passes unedited.
- Ten hand-made mutations, all caught: no "overriding the findings", acknowledging at the failure cap, reopening at every kind, the clause dropped at the open call, the clause dropped only after a refusal, no short form on the reopen, no D-21 note, an overlong clause, one word changed in a review context, the wrong status at the Code gate. `cargo mutants` was skipped: it does not finish on this host.

## Decisions Made

See `key-decisions`. Both are recorded in STATE.md.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 1 - Wrong text] A failure cap over a changed reviewer does not acknowledge the files**
- **Found during:** Task 2
- **Issue:** The plan and the research table say approve over a changed reviewer runs a round "with the changed files acknowledged". That holds at the review's own gate. The only verification gate that shows the clause over that evidence is `failure_cap`, whose context lists no file. `approve_route` compares the gate's context with the disclosure, finds no match and reopens.
- **Fix:** At `failure_cap` the clause says approve "opens a new gate that lists the changed reviewer files, whose approve runs the review round with the changed files acknowledged". The planned words stay for the disclosing gate, whose short form shows them. A test drives `approve_route` for both gates, and a property test holds the clause to the step the router takes.
- **Committed in:** `a83b3cc`, `d4d9290`

**2. [Rule 2 - Missing test] Two tests beyond the plan's list**
- `the_approve_clause_names_the_step_the_router_takes` is the property test for T-56-09, over the D-45 property's own inputs.
- `an_approve_at_the_failure_cap_acknowledges_no_undisclosed_reviewer_change` covers deviation 1.
- **Committed in:** `a83b3cc`

**3. [Order] `supervisor_e2e.rs` changed in Task 2, not Task 3**
- Task 2 changes the live `clean_pass` text that test compares, so the copy moved with it and the suite stays green at each GREEN commit. The live `gaps_found` gate is now also asserted to lead with its new sentence.
- **Committed in:** `d4d9290`

**Total deviations:** 3. **Impact:** no route or answer changed; one clause is worded as the router behaves.

## Known Stubs

None.

## Issues Encountered

None.

## Next Phase Readiness

- 56-13 reads the short form with `approve_clause_from_gate_text(&text)`. It is `None` for an older gate, a non-verification gate and the reviewer-change gate that `reopen_verification_gate` opens; the reviewer-change gate opened straight after a Validate or a round does have one.
- The text in the file is whatever the file holds, so 56-13 must escape it before printing (T-56-31).
- OPERATIONS.md, "What each answer runs", does not describe the clause or the key yet. That is in 56-17's scope.
- #541 stays open until 56-13 and 56-17: the `wait` line does not show the short form yet.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The five modified files exist, the six commits are ancestors of HEAD, and the coverage block classifies without errors.
