---
phase: 56-devflow-init-and-run-chaining
plan: 13
subsystem: cli
tags: [rust, cli, gates, wait, status, d-21, d-22, d-23, d-24, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-04: the approve_clause key of a gate file and approve_clause_from_gate_text"
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-02: wait --json, whose message is the wait line"
provides:
  - "devflow wait: the short form of the approve clause before the answer commands, in the plain line and in the --json message"
  - "devflow status: the kind of a verification gate in the headline (gate: gaps found) and after gate: pending in --verbose"
  - "commands::PendingGate::Read.approve_clause, from the same read as the gate's id"
affects: [56-17]

actuals:
  tokens: 80000
  basis: touched
  tasks: 2
  commits: 3
plan_head_before: e1538e18a934e026b0b36de93311553f7ed87967
plan_head_after: 709cfec87f0aae1e630e977d3ee5fd6ddc7114d6

tech-stack:
  added: []
  patterns:
    - "An e2e test reads each surface as its own process and compares it with words written by hand"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/wait.rs
    - crates/devflow-cli/tests/supervisor_e2e.rs

key-decisions:
  - "[auto] The wait line has the short form after its dash and before the answer commands, cut at 300 characters; a blank one counts as none"
  - "[auto] A verification kind reads as its recorded name with spaces, so it matches gate_kind in the JSON"
  - "[auto] status --verbose also names a usage limit, a failed stage and a question after gate: pending; a preflight gate stays plain"

patterns-established: []

requirements-completed: ["#541", "#459"]

coverage:
  - id: D1
    description: "The wait line at a verification gate shows the stored short form beside the approve command, from the read that gave the gate's id; --json carries it in message"
    requirement: "#541"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/wait.rs#wait::tests::the_wait_line_shows_the_stored_approve_clause"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::the_short_form_comes_from_the_read_that_gave_the_id"
        status: pass
    human_judgment: false
  - id: D2
    description: "A gate file without the key leaves the wait line as it was, and status and the refusals do not carry the short form"
    requirement: "#541"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/wait.rs#wait::tests::a_gate_without_the_key_leaves_the_wait_line_as_it_was"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::the_status_and_refusal_lines_do_not_carry_the_short_form"
        status: pass
    human_judgment: false
  - id: D3
    description: "Any stored text prints as one bounded line without control characters, ending with the gate's own answers (T-56-31)"
    requirement: "#541"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/wait.rs#wait::tests::any_stored_approve_clause_prints_as_one_bounded_line"
        status: pass
    human_judgment: false
  - id: D4
    description: "status names the kind of all ten verification gates in its headline and after gate: pending in --verbose"
    requirement: "#459"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::status_names_the_kind_of_every_verification_gate"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::status_reports_an_open_question_gate"
        status: pass
    human_judgment: false
  - id: D5
    description: "After the evidence changed, gate show, gate list, status and wait keep the opening words for that gate id, and approve routes on a fresh read"
    requirement: "#541"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/supervisor_e2e.rs#four_surfaces_keep_the_opening_clause_and_approve_routes_on_fresh_evidence"
        status: pass
    human_judgment: false
  - id: D6
    description: "A reviewer-change gate keeps its context, and its approve runs the review round"
    requirement: "#541"
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/supervisor_e2e.rs#a_reviewer_change_gate_still_approves"
        status: pass
    human_judgment: false

duration: 30min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 13: Approve clause on wait, gate kind on status Summary

**`devflow wait` now says what approve does right before the approve command, and `devflow status` says which gate a run waits at; a cross-process test shows those words stay put while the approve reads GSD again**

## Performance

- **Duration:** about 30 min
- **Completed:** 2026-12-28
- **Tasks:** 2 of 2
- **Files modified:** 3

## Accomplishments

- At a `gaps_found` gate `wait` prints: "waiting at its validate gate — approve runs a gap-closure pass; it does not finish the run; answer it with `devflow gate approve …`". The verbs that follow a run (`start`, `resume`, the gate answers) report a gate stop with the same line, and `wait --json` has it as `message`.
- The short form comes from the text that gave the gate's id; the file is not read twice. It is sanitised like other gate text and cut at 300 characters.
- `status` says "waiting for you: gate: gaps found", and `--verbose` says "gate: pending (gaps found)". Each of the ten verification kinds has its words.
- With GSD's status changed from `gaps_found` to `passed` after the gate opened, all four surfaces kept the opening words and asked GSD nothing, and the approve finished the run. With the status unchanged, the approve started the gap-closure Plan.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. The wait line and status (tracer) | `f70bc86` | `5d27431` (feat) |
| 2. The cross-process proof | `709cfec` (test only) | none needed |

Task 1's named tests were run again on `5d27431` before Task 2 began, and passed.

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for these seven, and each failure was read.

| Test | How it failed |
|------|---------------|
| `the_wait_line_shows_the_stored_approve_clause` | the line had no short form |
| `any_stored_approve_clause_prints_as_one_bounded_line` | the same, for the smallest generated text |
| `the_short_form_comes_from_the_read_that_gave_the_id` | `None` in place of the stored text |
| `status_names_the_kind_of_every_verification_gate` | the headline said only "gate" |
| `the_status_and_refusal_lines_do_not_carry_the_short_form` | its control: `wait` did not show the short form |
| `four_surfaces_keep_the_opening_clause_and_approve_routes_on_fresh_evidence` | the headline said only "gate" |
| `a_reviewer_change_gate_still_approves` | the `wait` line had no short form |

The last two are Task 2's. They pass on Task 1's code, so their RED run used the source files of `f70bc86`. Task 2 changed no production code.

`a_gate_without_the_key_leaves_the_wait_line_as_it_was` passed when first run (`unexpected_green`), by design: it holds the line as it was. Three of the mutations below make it fail.

## Verification

- Every test the plan names passes by exact name or in its suite, with `--no-tests=fail`.
- The `devflow` unit suite on Task 1's code: 1337 passed. One doc comment was rewrapped after that run.
- 213 passed on `709cfec`: `supervisor_e2e`, `wait_e2e`, `status_logs_e2e` and nine more suites that print or parse gate lines. The two new e2e tests also passed six times in a row. The other integration suites and the doctests are left to the orchestrator's workspace run.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete`, `cargo deny check` and core's `doc_check` are clean. `Cargo.toml`, `Cargo.lock` (T-56-SC) and `devflow-core` did not change.
- Nine hand mutations, all caught: a blank clause kept, no sanitising, a clause invented for a gate without one, the clause dropped in `live_stop`, no kind in `--verbose`, a word for preflight, the clause put in `gate_answer_clause`, an approve that always reads `gaps_found`, and an approve that never matches the shown reviewer files. `cargo mutants` was skipped, since it does not finish on this host.

## Decisions Made

See `key-decisions`. They are recorded in STATE.md.

## Deviations from Plan

**1. [Rule 2 - Missing test] Two tests beyond the plan's list:** `the_short_form_comes_from_the_read_that_gave_the_id` and the property test `any_stored_approve_clause_prints_as_one_bounded_line` (T-56-31).

**2. `status --verbose` reads the gate file in `status_state_lines`.** The row above that line has read it already. The row's line shows no kind, so the two reads cannot contradict each other on screen, and a run whose runner is gone gets its gate's kind too.

**Total deviations:** 2. No route, gate kind or answer changed (D-23).

## Issues Encountered

The first run of the control in Task 2 reopened the gate. An approve reads GSD twice, once in the verb and once in the runner, and the stub had one reply too few. The fixture was corrected.

## Known Limits

- The short form is file text. Control characters are removed, but text that looks like a command would be printed as it is, as with every other gate text.

## Known Stubs

None.

## Next Phase Readiness

- **56-17:** OPERATIONS.md ("Answering gates") still says `devflow status` shows `gate: pending`. That is true of `--verbose`, now with the kind after it; the default headline says "waiting for you: gate: gaps found". The `wait` row does not mention the short form.
- #541 and #459 are done in code. Both GitHub issues stay open until the phase merges.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The three files exist, the three commits are ancestors of HEAD, and the coverage block classifies without errors.
