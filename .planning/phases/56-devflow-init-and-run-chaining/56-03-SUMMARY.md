---
phase: 56-devflow-init-and-run-chaining
plan: 03
subsystem: cli
tags: [rust, cli, start, roadmap, gitignore, d-27, d-28, tdd]

requires: []
provides:
  - "preflight::phase_headings and roadmap_names_phase: a phase is found under `### Phase 7:` or `### Phase 07:`"
  - "commands::GSD_IGNORE_LINES (probe path, ignore line) and commands::GSD_TRACKED_PATHS, both pub(crate)"
affects: [56-06, 56-11, 56-14, 56-17]

actuals:
  tokens: 25000
  basis: touched
  tasks: 2
  commits: 5
plan_head_before: 9a3b469d3e75fbe5bd04f7233378f2459dd2d72b
plan_head_after: 3e7291d233a6a0e0e94070853a82a02eb696f41f

tech-stack:
  added: []
  patterns:
    - "The refusal text and the match read the same list of headings, so they cannot name different forms"

key-files:
  created: []
  modified:
    - crates/devflow-cli/src/preflight.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-core/src/gsd_runtime_files.rs
    - crates/devflow-cli/tests/start_reachability_e2e.rs
    - crates/devflow-cli/tests/start_refusals_e2e.rs
    - crates/devflow-cli/tests/phase7_cli.rs

key-decisions:
  - "[auto] The heading property test sits in preflight.rs's test module, as wait.rs's does: the devflow package is binary-only, so a tests/*_properties.rs file cannot call the private match"

patterns-established:
  - "The ignore request and the tracked-file check each have their own path list; init reuses only GSD_IGNORE_LINES"

requirements-completed: ["#478", "#556", "#479"]

coverage:
  - id: D1
    description: "start finds a phase under a plain or a zero-padded ROADMAP heading and not under a neighbouring phase's heading"
    requirement: "#478"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::reachability_finds_both_heading_forms"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::reachability_rejects_near_miss_headings"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::a_heading_in_either_form_names_only_its_own_phase"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_reachability_e2e.rs#start_accepts_a_zero_padded_heading"
        status: pass
    human_judgment: false
  - id: D2
    description: "The not-reachable refusal names both heading forms, or one where they are equal"
    requirement: "#556"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::unreachable_message_names_both_heading_forms"
        status: pass
    human_judgment: false
  - id: D3
    description: "start asks for the two .planning/ ignore lines only and never for .gsd/"
    requirement: "#479"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::a_checkout_without_rules_is_asked_for_two_lines_and_not_gsd"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/start_refusals_e2e.rs#start_warns_about_gsd_derived_files_from_the_run_checkout"
        status: pass
    human_judgment: false
  - id: D4
    description: "A file git tracks under .gsd/ or at either .planning/ path is still named with its git rm --cached line"
    requirement: "#479"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::a_tracked_gsd_file_is_named_without_an_ignore_request"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::a_tracked_file_under_each_gsd_path_is_named"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/phase7_cli.rs#start_dry_run_tells_to_untrack_any_tracked_file_under_gsd"
        status: pass
    human_judgment: false

duration: 28min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 03: Zero-padded headings and the .gsd/ ignore request Summary

**`devflow start` finds phase 7 under `### Phase 07:` as well as `### Phase 7:`, and asks for the two `.planning/` ignore lines without `.gsd/`, while a tracked file under `.gsd/` is still named**

## Performance

- **Duration:** about 28 min
- **Completed:** 2026-12-28
- **Tasks:** 2 of 2
- **Files modified:** 6

## Accomplishments

- A roadmap that pads the phase number no longer stops `start`. The whole id is matched up to its colon, so 7 is not found under `07.1` or `70`, nor 7.1 under `07.10`.
- The refusal names both forms (`### Phase 7:` or `### Phase 07:`), and one for phase 12.
- `start` no longer asks for a `.gsd/` ignore rule. One list drove the ignore request and the tracked-file check; they are now two.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. Zero-padded ROADMAP heading | `d7f0059` | `b259049` |
| 2. Two GSD path lists | `30edc3d` | `d3e9963` |

`3e7291d` adds one more test for Task 2 after a mutation survived (see Deviations).

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for each run below, and each failure was read.

| Test | How it failed |
|------|---------------|
| `reachability_finds_both_heading_forms` | phase 7 not found under `### Phase 07:` |
| `a_heading_in_either_form_names_only_its_own_phase` | phase 0 not found under `### Phase 00:` |
| `unreachable_message_names_both_heading_forms` | the text named the plain form only |
| `start_accepts_a_zero_padded_heading` | the real start printed "is not reachable from" |
| `a_checkout_without_rules_is_asked_for_two_lines_and_not_gsd` | the text had a third line, `.gsd/` |
| `a_tracked_gsd_file_is_named_without_an_ignore_request` | the text also asked to ignore `.gsd/` |
| `start_warns_about_gsd_derived_files_from_the_run_checkout` (edited) | three lines, not two |
| `start_dry_run_warns_when_gsd_derived_files_are_not_ignored` (edited list) | three lines, not two |
| `start_dry_run_is_silent_when_gsd_derived_files_are_ignored` (edited list) | asked for `.gsd/` |

**Passed when first run:** `reachability_rejects_near_miss_headings`. It guards the wider match, and the old code matched the plain form only, so the classifier called it `unexpected_green`. It fails when the colon is dropped from either form.

## Verification

- Every test the plan names passes by exact name with `--no-tests=fail`, the control `start_refuses_a_phase_promoted_only_on_the_working_branch_and_scaffolds_nothing` included. `phase7_cli`: 70 passed.
- The `devflow` package: 2107 passed, 59 skipped. `devflow-core --lib`: 1513 passed.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete` and `cargo deny check`: clean.
- Seven hand-made mutations: no colon on the padded form, none on the plain form, no dedup, a match anywhere in the line, `.gsd/` dropped from the tracked list, `.gsd/` added to the ignore list, `.planning/milestone.lock` dropped from the tracked list. The first six were caught at once; the seventh is caught since `3e7291d`. `cargo mutants` was skipped: it does not finish on this host.
- `GSD_DERIVED_PATHS` no longer occurs in `crates/`, `scripts/`, `docs/` or the root documents.
- The ignore check writes nothing: read from the source, it runs only `rev-parse`, `check-ignore` and `ls-files`.

## Decisions Made

- The property test is in `preflight.rs`, not in a `tests/*_properties.rs` file, because the package has no library to call. The CI job that runs `*_properties` files alone does not run it; the ordinary test gate does.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 2 - Missing test] Two tests beyond the plan's list**
- `a_heading_in_either_form_names_only_its_own_phase` is the property test for T-56-07: over any two phases, a heading in either form names only its own.
- `a_tracked_file_under_each_gsd_path_is_named` covers a gap the split opened. With two lists, `.planning/milestone.lock` could leave the tracked one with every test green.
- **Committed in:** `d7f0059`, `3e7291d`

**Total deviations:** 1, tests only. **Impact:** none on behaviour.

## Known Stubs

None.

## Issues Encountered

- A write to `/tmp` failed once with "Disk quota exceeded" after the last test run. `/tmp` was at 13 GB of 16 GB, most of it other sessions' files, and fell to 8.8 GB without action here. No test was affected.

## Next Phase Readiness

- 56-14 can reuse `commands::GSD_IGNORE_LINES`; it keeps the (probe path, ignore line) shape.
- A tracked path that git would quote (`.gsd/café.json`) is named as `git ls-files -z` gives it: unquoted, as before this plan.
- OPERATIONS.md still says start asks for `.gsd/` and names one heading form. Both are in 56-17's scope, and neither is right until then.
- The doc comment of the unedited `start_dry_run_tells_to_untrack_any_tracked_file_under_gsd` still speaks of "the sentinel the ignore check probes"; that probe is gone.
- No plan of this phase lists CHANGELOG.md, so these two fixes have no entry there.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The six modified files exist, the five commits are ancestors of HEAD, and the coverage block classifies without errors.
