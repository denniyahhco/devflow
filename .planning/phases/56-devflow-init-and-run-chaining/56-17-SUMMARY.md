---
phase: 56-devflow-init-and-run-chaining
plan: 17
subsystem: docs
tags: [docs, operations, quickstart, changelog, init, base-branch, gates]

requires:
  - phase: 56-devflow-init-and-run-chaining
    provides: "56-02 to 56-16: the built behaviour these documents describe"
provides:
  - "OPERATIONS.md: start's refusals in the order the code makes them, a section on the run's base branch, and what approve runs at a verification gate"
  - "quickstart.md: devflow init as the setup step before the first start"
  - "CHANGELOG.md: this phase's entries under Unreleased"
affects: [phase-57]

actuals:
  tokens: 115000
  basis: touched
  tasks: 2
  commits: 3
plan_head_before: d9982d17743f81437645d86dbc4028a957d61cc0
plan_head_after: c8c03b43bc3d1f3a69af21bcaaf78b6186f0e929

tech-stack:
  added: []
  patterns:
    - "One section holds the rules of the run's base branch; the command rows link to it"

key-files:
  created: []
  modified:
    - OPERATIONS.md
    - README.md
    - ARCHITECTURE.md
    - CHANGELOG.md
    - docs/guides/quickstart.md
    - docs/guides/configuration.md
    - docs/guides/unattended-mode.md
    - crates/devflow-core/src/config.rs

key-decisions:
  - "[auto] The base branch has its own section in OPERATIONS.md, because start, cleanup, discard and the environment table all need the same rules"
  - "[auto] The changelog lists start's new refusals under Breaking, since a start that passed before can now be refused"

requirements-completed: ["#261", "#423", "#186", "#207", "#541", "#459", "#479", "#478", "#556"]

coverage:
  - id: D1
    description: "The commands, flags and variables the documents name exist in the source, and every one the source has is documented"
    requirement: "#261"
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/doc_check.rs#doc_check::doc_referenced_identifiers_exist_in_source"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/doc_check.rs#doc_check::source_devflow_env_vars_and_subcommands_are_documented"
        status: pass
    human_judgment: false
  - id: D2
    description: "The quickstart sets a project up with devflow init and doctor before its first devflow start"
    requirement: "#261"
    verification: []
    human_judgment: true
    rationale: "No test reads the order of the guide's steps, and whether a new user can follow them is a reading question. The same commands pass in init_e2e."
  - id: D3
    description: "OPERATIONS.md describes start's refusals, the dry run's read of the local base tip, a deleted base, and what approve runs per GSD status"
    requirement: "#186"
    verification: []
    human_judgment: true
    rationale: "The sentences were compared with the source by hand; no test pins this prose."
  - id: D4
    description: "The project's full gate passes on the finished phase"
    verification:
      - kind: other
        ref: "scripts/check.sh all"
        status: pass
      - kind: other
        ref: "cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor"
        status: pass
    human_judgment: false

duration: 35min
completed: 2026-12-28
status: complete
---

# Phase 56 Plan 17: Operator docs and the full gate Summary

**The operator docs now show `devflow init` first, list what `start` refuses, say what `approve` runs at each GSD status and what happens when a run's base branch is gone; `scripts/check.sh all` passes with 3815 tests**

## Performance

- **Duration:** about 35 min, 20 of them the full gate
- **Completed:** 2026-12-28
- **Tasks:** 2 of 2
- **Files:** 8 modified, one of them a Rust file where only a doc comment changed

## Accomplishments

- **quickstart.md** goes from GSD setup to `git switch -c develop main`, `devflow init`, `devflow doctor` and `devflow start`. It says that `init` makes one local commit and never pushes.
- **configuration.md** and **unattended-mode.md** no longer say that no setup is needed or that phase work merges back into the base. They give the order `--base`, `DEVFLOW_BASE_BRANCH`, `devflow.toml`, `develop`, and say what a run on another phase's branch does not get.
- **OPERATIONS.md** has the new `start` refusals in the order the code makes them, the supervise note, both heading forms, no `.gsd/` ignore line, and the dry run's read of the base's local tip.
- A new section, "The run's base branch", holds the rules for a deleted base. `cleanup` and `discard` keep the branch, `--delete-unmerged-branch` does not change that, and the way on is to recreate the base.
- The gate section says what approve runs for each status, that the read at pickup decides, and the words `status` and `wait` use.
- **README.md** has `--base`, `wait --json` and doctor's setup check.
- **CHANGELOG.md** has the phase's entries under Unreleased.

## Task Commits

1. **Task 1: a new project's path through the docs (tracer)** - `f063698` (docs)
2. **Task 2: the full gate** - no file of its own; it ran on `a6bd318`

- `a6bd318` (docs) adds the changelog and corrects a doc comment, see Deviations.
- `c8c03b4` (docs) narrows two sentences about `doctor`, which has no repair to name for a check git could not answer.

## Verification

- `scripts/check.sh all` on the clean tree of `a6bd318`: exit 0. fmt and clippy are clean, 3815 tests passed, 61 were skipped. The crate has no doctests to run.
- After `c8c03b4`'s two sentences, not the whole gate again: `devflow-core --lib`, `doc_check` included, 1525 passed; `help_snapshot`, `removed_surface_scan` and `auto_answer_surface_scan`, 16 passed.
- `cargo semver-checks` against `origin/develop`, release type minor: 208 checks pass, no update required.
- `git diff origin/develop` over `Cargo.lock` and the three `Cargo.toml` files is empty (T-56-SC).
- The three commands of Task 1's `verify` block pass by exact name. They ran again after its last larger edit, as the tracer gate.
- Quoted messages were compared with their strings in `preflight.rs`, `commands.rs`, `run_ownership.rs`, `setup.rs`, `init.rs`, `pipeline_outcomes.rs` and `wait.rs`. In the documents a placeholder such as `<base>` stands where the source inserts a name.
- That DevFlow merges nothing into the base was checked in the source: the one function that would, `merge_feature_into_develop`, is called only by tests.

## For Validate

The installed-binary proof is not done here. In a throwaway GSD repository that has only `main`, with the reinstalled release binary:

1. `devflow init` refuses.
2. `git switch -c develop main`
3. `devflow init`
4. `devflow doctor`: the `setup` section has no problem.
5. `devflow start --phase 1 --mode auto --dry-run` is accepted.

Do not compare binary hashes: the build embeds the commit.

## Decisions Made

See `key-decisions`. They are recorded in STATE.md.

## Deviations from Plan

**1. [auto, decided by the orchestrator] CHANGELOG.md.** No plan of the phase listed it. The entries name `devflow-core`'s new public items, and #423 as part 1 only.

**2. [Rule 1 - Wrong text] The doc comment of `DevflowConfig::base_branch`** said that the lifecycle merges phase work back into the base (T-56-39). It is published documentation, so it was corrected in `config.rs`. No code changed.

**3. ARCHITECTURE.md** got a `--base` row in its flag table, which the plan does not list.

**4. Two older statements were wrong and are corrected.** The reachability row said that a missing phase directory refuses a start; only the heading does. `unattended-mode.md` said that the runner's config check needs a JSON object; only `start`'s own check does.

**5. The preflight table also has the base's currency check**, which it never named.

**Total deviations:** 5, all in documentation.

## Issues Encountered

- The first run of `scripts/check.sh all` was cut off by a 10 minute limit, with no failure up to test 2893 of 3815. The second run had a longer limit and finished.

## Known Limits

- `config::validate_base_branch` still tells the operator that DevFlow refuses to "merge phase work into" `main`. It is a message in the code, found by 56-06, and it promises no merge, so it was left.
- No test pins the new prose, except where `doc_check` and `wait_e2e` already did.

## Known Stubs

None.

## Next Phase Readiness

- All 18 plans of the phase are done. The nine issues are still open on GitHub, checked on 2026-12-28, and close with the merge; #423 stays open for part 2 in Phase 57.
- Phase 57 owns what "A run on another phase's branch" in OPERATIONS.md says is not covered.

---
*Phase: 56-devflow-init-and-run-chaining*
*Completed: 2026-12-28*

## Self-Check: PASSED

The eight files exist, the three commits are ancestors of HEAD, and the coverage block classifies without errors.
