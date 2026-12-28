---
phase: "56"
slug: "devflow-init-and-run-chaining"
# status lifecycle: draft (seeded by plan-phase) → validated (set by validate-phase §6)
# audit-milestone §5.5 distinguishes NOT-VALIDATED (draft) from PARTIAL (validated + nyquist_compliant: false) (#2117)
status: draft
nyquist_compliant: false
wave_0_complete: false
created: "2026-12-28"
---

# Phase 56 — Validation Strategy

> Per-phase validation contract for feedback sampling during execution.

---

## Test Infrastructure

| Property | Value |
|----------|-------|
| **Framework** | cargo-nextest (cargo test --doc for doctests), proptest, insta |
| **Config file** | .config/nextest.toml |
| **Quick run command** | `cargo nextest run -p devflow-core --lib && cargo nextest run -p devflow --bin devflow` |
| **Full suite command** | `scripts/check.sh all` |
| **Estimated runtime** | About 6 min for the full suite (Phase 55.2 measurement, loaded 4-core host) |

---

## Sampling Rate

- **After every task commit:** Run the task's `<automated>` command and check its `<fails_when>` condition
- **After every plan wave:** Run `scripts/check.sh all`
- **Before `/gsd-verify-work`:** Full suite must be green, plus `scripts/check-in-container.sh`
- **Max feedback latency:** 360 seconds

---

## Per-Task Verification Map

Task IDs and commands are filled from the plans once they exist. Until then, the map by requirement:

Test names are proposals. "New" means the file or test does not exist yet.

| Req | Behavior | Type | Where | Exists? |
|-----|----------|------|-------|---------|
| #261 D-01..D-04 | base choice, key insertion, refusals leave HEAD, index, tree and `devflow.toml` unchanged | e2e and unit | `tests/init_e2e.rs`, `init::tests` | New |
| #261 D-05..D-08 | commit of `.gitignore` only; hook rejection then retry; second run says set up | e2e | `tests/init_e2e.rs` | New |
| #261 D-09 | setup section: each failed check and its fix; none failed after `init`; topic checkout not reported as set up | unit and e2e | `setup::tests`, `tests/doctor_json_e2e.rs` | Extend |
| #261 D-10, D-11 | missing, unparsable and non-object config; no `develop`; not a work tree; nothing left behind | e2e | `tests/start_refusals_e2e.rs` | Extend |
| #261 D-25 | any accepted `devflow.toml` and any legal name round-trips; bytes come back | property | `init::tests` | New |
| #186 D-12 | flag order; no warning about a value it outranks; `--dry-run`, `--no-worktree` | e2e | `tests/start_refusals_e2e.rs` | Extend |
| #186 D-13.1-3 | base moved between resolution and fork; base held by another worktree; working advice in refusals | unit and e2e | `commands::tests`, `preflight::tests` | Extend |
| #186 D-13.4 | base deleted: counts, review base, orphan check, idle-timeout log use the fork commit with a notice; stop after a rebase | unit | `git::tests`, `agent_result::tests`, `monitor::tests`, `review::tests` | Extend |
| #186 D-13.5 | `cleanup` and `discard` keep the branch and say the merge cannot be checked | e2e | `tests/cleanup_rules_e2e.rs`, `tests/discard_debris_e2e.rs` | Extend |
| #207 D-14 | branch, HEAD and tag on three commits, for `@` and a tag, both fork modes; tag named like the phase branch | e2e and unit | new `tests/base_revision_e2e.rs` | New |
| #207 D-25 | generated collisions | property | `commands::tests` or `setup::tests` | New |
| #207 D-14 | no bare revision in production code, with a planted control | source scan | new `tests/bare_revision_scan.rs` | New |
| #423 D-15..D-17 | table over all sixteen kinds: code, key set, types, `runner_exiting` | unit | `wait::tests` | Extend |
| #423 D-24 | one history, five kinds, one JSON object each, empty stderr contract | e2e | `tests/wait_e2e.rs` | Extend |
| #541 D-20, D-21 | hand-written clause per status, pass-on-HEAD and review fact; old rule absent at `gaps_found` | unit | `pipeline_outcomes::tests` | Rewrite one test, add one |
| #541 D-22 | short form stored, read with the id, kept across a refused answer; older gate file leaves the line as today | unit | `gates::tests`, `wait::tests`, `pipeline_gate::tests` | Extend |
| #541 D-24 | evidence changes after opening: four surfaces keep the clause, approve routes on fresh evidence | e2e | `tests/supervisor_e2e.rs` | Extend |
| #459 | gate kind in the headline and after `gate: pending` | unit | `commands::tests` | Extend |
| #479 D-27 | no `.gsd/` ignore request; tracked file under `.gsd/` still named | e2e | `tests/phase7_cli.rs`, `tests/start_refusals_e2e.rs` | Change |
| #478, #556 D-28 | four heading forms found; three near misses refused | unit | `preflight::tests` | Extend |

Failing controls: write each new case first and watch it fail on its message. For D-14 the control is the tag on a different commit: with a tag on the
branch's own commit the test passes with the bug in place.

---

## Wave 0 Requirements

- [ ] `tests/init_e2e.rs`: fixture for a GSD project with only `main`
- [ ] `tests/base_revision_e2e.rs`: fixture with branch, HEAD and tag on three commits, and a phase branch held by its own worktree
- [ ] `tests/bare_revision_scan.rs`
- [ ] Shared fixtures gain `.planning/config.json` on the base (Pitfall 11)

Fixtures to reuse: `base_branch_fixture` (`commands.rs` 17753), `init_start_repo` (20322), `currency_fixture` (`preflight.rs` 2647), `init_repo` in
`start_refusals_e2e.rs` 43 (its base already has a config), `common::hermetic_devflow`, `common::fake_bin_dir`, `GsdStub` (`src/test_support.rs`
about 600) and `devflow_core::test_support::git_command`.

---

## Manual-Only Verifications

| Behavior | Requirement | Why Manual | Test Instructions |
|----------|-------------|------------|-------------------|
| The installed release binary sets up a `main`-only GSD project | #261 | `init` must be proven through the installed binary, outside this repository | In a throwaway GSD repository with only `main`: `devflow init` refuses, then `git switch -c develop main`, `devflow init`, `devflow doctor`, `devflow start --phase 1 --mode auto --dry-run` |

---

## Validation Sign-Off

- [ ] All tasks have `<automated>` verify or Wave 0 dependencies
- [ ] Sampling continuity: no 3 consecutive tasks without automated verify
- [ ] Wave 0 covers all MISSING references
- [ ] No watch-mode flags
- [ ] Feedback latency < 360s
- [ ] `nyquist_compliant: true` set in frontmatter

**Approval:** pending
