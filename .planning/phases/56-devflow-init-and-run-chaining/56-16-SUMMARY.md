---
phase: 56-devflow-init-and-run-chaining
plan: 16
subsystem: testing
tags: [rust, git, revision, source-scan, proptest, d-14, d-25, tdd]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-01: Revision, resolve_local_branch, feature_start_at and measure_start; 56-05, 56-07, 56-08, 56-09: every call site moved onto them"
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-15: the last change to init.rs and commands.rs, so the scan reads the finished tree"
provides:
  - "tests/bare_revision_scan.rs: a scan of both crates that reports a git revision argument it cannot trace to a Revision"
  - "READERS: the 33 production functions that read a base name or the phase branch prefix, each with its use"
  - "a_colliding_name_always_means_the_branch: the branch wins over a tag and a ref under refs/ of the same generated name, in both fork modes"
affects: [56-17]

actuals:
  tokens: 70000
  basis: touched
  tasks: 2
  commits: 5
plan_head_before: 5caa79f70b65f8562567e566e0d77d44ea470cc7
plan_head_after: 91e495bdb18f07127401ad692ce538596b3f9c43

tech-stack:
  added: []
  patterns:
    - "A source scan asks for proof that an argument is safe and does not look for known bad names, so an unknown spelling is reported"
    - "A function that passes a string on to git is a sink: its callers are scanned too"
    - "Allowlist entries name the argument and give a reason, and an entry that matches nothing fails"

key-files:
  created:
    - crates/devflow-cli/tests/bare_revision_scan.rs
  modified:
    - crates/devflow-cli/src/commands.rs

key-decisions:
  - "[auto] The scan reports every revision argument it cannot trace to a Revision, not only the three base names, because a parameter called base hides where it came from"
  - "[auto] The allowlist names file, function and argument, not the function alone, so another bare name in an allowed function is still reported"
  - "[auto] The fork control resolves the bare name first, because git worktree add refuses some ambiguous names instead of forking from the wrong commit"

patterns-established:
  - "One shared repository for a git-backed property, with the refs of each case removed whether it passed or not"

requirements-completed: ["#207"]

coverage:
  - id: D1
    description: "A bare base or phase branch handed to git as a revision fails the suite; the tree has none"
    requirement: "#207"
    verification:
      - kind: integration
        ref: "crates/devflow-cli/tests/bare_revision_scan.rs#no_production_code_passes_a_bare_branch_as_a_revision"
        status: pass
    human_judgment: false
  - id: D2
    description: "A new production function that reads the base name fails the suite until it is classified as name or helper"
    requirement: "#207"
    verification:
      - kind: integration
        ref: "crates/devflow-cli/tests/bare_revision_scan.rs#every_reader_of_the_base_name_is_classified"
        status: pass
    human_judgment: false
  - id: D3
    description: "For generated collisions of a branch name with a tag and a ref directly under refs/, both fork modes start on the branch's commit and the run's commits are counted from it"
    requirement: "#207"
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::a_colliding_name_always_means_the_branch"
        status: pass
    human_judgment: false

duration: 35min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 16: Bare-revision source scan and collision property Summary

**A source scan of both crates now fails on any git revision argument it cannot trace to `Revision`, and a property test shows the branch winning over a tag and a direct ref of the same generated name**

## Performance

- **Duration:** about 35 min
- **Completed:** 2026-12-28
- **Tasks:** 2 of 2
- **Files:** 1 created, 1 modified (tests only; no production code changed)

## Accomplishments

- A bare base or phase branch in a git revision argument fails the suite. The scan covers verb argument lists, chained and pushed arguments, formatted ranges, shortened ref listings, and functions that pass a string on to git.
- The 33 production functions that read a base name or the phase branch prefix are pinned with their use. A new one fails until it is listed.
- The branch wins every generated collision, for the fork in both modes and for the count.
- **The scan found no missed site.** The earlier plans moved every call it can see. The `origin <base>` and `origin/<base>` texts that 56-09 named are operator text, and the scan does not report them.

## Task Commits

| Task | RED | GREEN |
|------|-----|-------|
| 1. Source scan for bare revisions (tracer) | `c109472` | `b6159a6` (feat) |
| 2. The branch wins every generated collision | `253c04d` | `217f128` (feat) |

`91e495b` (test) repairs Task 2's control, see Issues Encountered. Task 1's checks passed again before Task 2 began.

### RED evidence

`check tdd-red-evidence` gave `RED_EVIDENCE_OK` for all three tests, and each failure was read:

- **Both scans** ran against stubs that report nothing. Each failed on its first plant: the list was empty where the planted argument was expected.
- **The property** ran against helpers that pass the bare name. It failed on its own assertion with the counterexample `@`: "the worktree fork is not on the branch's commit".

The production behaviour under the property already existed (56-01, 56-05, 56-07), so its RED run shows that the test detects the old behaviour, not that a feature was missing.

## Verification

- The three tests the plan names pass by exact name with `--no-tests=fail`.
- `cargo nextest run -p devflow --bin devflow`: 1346 passed, 3 skipped, on `91e495b`.
- `cargo nextest run -p devflow-core --lib`: 1525 passed. Eight further integration files that scan the source or test the base revision, with the new scan: 26 passed, 2 skipped. Both ran on `217f128`; only the property's control changed after that. The other suites and the doctests are left to the orchestrator's workspace run.
- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`, `cargo machete` and `cargo deny check` are clean. `Cargo.toml` and `Cargo.lock` did not change (T-56-SC).
- **Time of the property:** 4 to 5 s alone, 7.9 s inside the whole unit suite. The limit in the plan is 60 s.
- `cargo mutants` was skipped, since it does not finish on this host. Hand mutations instead:
  - 13 real call sites turned bare, in `git.rs`, `agent_result.rs`, `monitor.rs`, `preflight.rs`, `setup.rs`, `phase_worktree.rs`, `orphan_check.rs`, `run_ownership.rs` and `review.rs`. The scan reported each one, at its line.
  - 4 changes to the fork and the count. The property failed on each.

## Decisions Made

See `key-decisions`. They are recorded in STATE.md.

## Deviations from Plan

**1. The scan asks for more than the plan's three names.** The plan reports an argument built from `.develop`, `base_branch` or `feature_prefix`. The scan reports any revision argument it cannot trace to a `Revision`, because eight CLI sites take `base: &str` (56-RESEARCH.md). The price is an allowlist of 32 arguments, not only `tag_exists_and_reachable`. They are commit and blob ids, parameters of functions whose callers are scanned, and a few that are no revision, such as the name given to `branch -D`. None is a base or phase branch used as a revision.

**2. The two helpers were not copied.** `strip_line_comments` works line by line and `function_body` counts braces inside strings, which is too weak for argument lists. The scan has a small lexer of its own that knows strings, raw strings, character literals and `//` comments.

**3. Four files that are compiled for tests only are left out whole:** both `test_support.rs`, `doc_check.rs` and `fixture_scan.rs`.

**Total deviations:** 3. None changes the scope.

## Issues Encountered

**The property's fork control was flaky at first.** With the bare name, `git worktree add -b` sometimes refuses it as ambiguous, so the control failed for another reason than the one it asserts: 4 of the 23 runs made on `217f128`. The property itself never failed. The control now resolves the bare name first, as the old code did. After that, 75 of 75 runs passed, three at a time.

## Known Limits

- The scan reads text, not types. It does not see a range joined without `format!`, or a verb held in a variable.
- It covers `crates/devflow-core/src` and `crates/devflow-cli/src`. `tools/release-preflight` also calls git and is outside D-14.
- Four names are fixed cases in every run (`@`, `heads/x` and two with non-ASCII letters), and so is `é` in both Unicode forms at once. The other names differ from run to run.

## Known Stubs

None.

## Next Phase Readiness

- **56-17:** nothing in the operator docs depends on this plan. A change there that adds a git call or a reader of the base name has to pass the scan.
- With this plan the code and test part of #207 is in place. 56-17 has its docs, so GSD keeps the requirement open until that plan is done.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The files exist, the five commits are ancestors of HEAD, and the coverage block classifies without errors.
