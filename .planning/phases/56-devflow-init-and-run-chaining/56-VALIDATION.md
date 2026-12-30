---
phase: "56"
slug: "devflow-init-and-run-chaining"
# status lifecycle: draft (seeded by plan-phase) → validated (set by validate-phase §6)
# audit-milestone §5.5 distinguishes NOT-VALIDATED (draft) from PARTIAL (validated + nyquist_compliant: false) (#2117)
status: validated
nyquist_compliant: true
wave_0_complete: true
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

The commands live in each task's `<verify>` block, each with its `<fails_when>`; they are not copied here.

| Task ID | Plan | Wave | Requirement | Threat Ref | Test Type | Automated Command | Status |
|---------|------|------|-------------|------------|-----------|-------------------|--------|
| 56-01-01 | 01 | 1 | #207, #186 | T-56-01, T-56-02, T-56-03 (plan) | unit | 1 command(s) in 56-01-PLAN.md Task 1 | ✅ green |
| 56-01-02 | 01 | 1 | #207, #186 | T-56-01, T-56-02, T-56-03 (plan) | unit | 1 command(s) in 56-01-PLAN.md Task 2 | ✅ green |
| 56-01-03 | 01 | 1 | #207, #186 | T-56-01, T-56-02, T-56-03, T-56-44 (plan) | unit, semver | 2 command(s) in 56-01-PLAN.md Task 3 | ✅ green |
| 56-02-01 | 02 | 1 | #423 | T-56-04, T-56-05, T-56-06 (plan) | e2e / integration | 1 command(s) in 56-02-PLAN.md Task 1 | ✅ green |
| 56-02-02 | 02 | 1 | #423 | T-56-04, T-56-05, T-56-06 (plan) | unit | 1 command(s) in 56-02-PLAN.md Task 2 | ✅ green |
| 56-02-03 | 02 | 1 | #423 | T-56-04, T-56-05, T-56-06 (plan) | e2e / integration | 2 command(s) in 56-02-PLAN.md Task 3 | ✅ green |
| 56-03-01 | 03 | 1 | #478, #556, #479 | T-56-07, T-56-08 (plan) | unit, e2e / integration | 2 command(s) in 56-03-PLAN.md Task 1 | ✅ green |
| 56-03-02 | 03 | 1 | #478, #556, #479 | T-56-07, T-56-08 (plan) | unit, e2e / integration | 2 command(s) in 56-03-PLAN.md Task 2 | ✅ green |
| 56-04-01 | 04 | 1 | #541 | T-56-09, T-56-10, T-56-11 (plan) | unit, semver | 2 command(s) in 56-04-PLAN.md Task 1 | ✅ green |
| 56-04-02 | 04 | 1 | #541 | T-56-09, T-56-10, T-56-11 (plan) | unit | 1 command(s) in 56-04-PLAN.md Task 2 | ✅ green |
| 56-04-03 | 04 | 1 | #541 | T-56-09, T-56-10, T-56-11 (plan) | unit, e2e / integration, full suite | 3 command(s) in 56-04-PLAN.md Task 3 | ✅ green |
| 56-18-01 | 18 | 1 | #261 | T-56-41 (plan) | e2e / integration | 2 command(s) in 56-18-PLAN.md Task 1 | ✅ green |
| 56-18-02 | 18 | 1 | #261 | T-56-41 (plan) | e2e / integration | 2 command(s) in 56-18-PLAN.md Task 2 | ✅ green |
| 56-05-01 | 05 | 2 | #186, #207 | T-56-12, T-56-13 (plan) | unit | 2 command(s) in 56-05-PLAN.md Task 1 | ✅ green |
| 56-05-02 | 05 | 2 | #186, #207 | T-56-12, T-56-13 (plan) | unit, semver | 3 command(s) in 56-05-PLAN.md Task 2 | ✅ green |
| 56-06-01 | 06 | 2 | #186 | T-56-14, T-56-15, T-56-16 (plan) | e2e / integration | 1 command(s) in 56-06-PLAN.md Task 1 | ✅ green |
| 56-06-02 | 06 | 2 | #186 | T-56-14, T-56-15, T-56-16 (plan) | unit, e2e / integration | 2 command(s) in 56-06-PLAN.md Task 2 | ✅ green |
| 56-07-01 | 07 | 3 | #207, #186 | T-56-17, T-56-18, T-56-19 (plan) | unit, e2e / integration | 1 command(s) in 56-07-PLAN.md Task 1 | ✅ green |
| 56-07-02 | 07 | 3 | #207, #186 | T-56-17, T-56-18, T-56-19 (plan) | unit, e2e / integration | 1 command(s) in 56-07-PLAN.md Task 2 | ✅ green |
| 56-07-03 | 07 | 3 | #207, #186 | T-56-17, T-56-18, T-56-19 (plan) | unit, e2e / integration | 2 command(s) in 56-07-PLAN.md Task 3 | ✅ green |
| 56-08-01 | 08 | 3 | #186, #207 | T-56-20, T-56-21, T-56-40, T-56-45 (plan) | unit | 1 command(s) in 56-08-PLAN.md Task 1 | ✅ green |
| 56-08-02 | 08 | 3 | #186, #207 | T-56-20, T-56-21, T-56-40 (plan) | unit | 2 command(s) in 56-08-PLAN.md Task 2 | ✅ green |
| 56-09-01 | 09 | 4 | #207, #186 | T-56-22, T-56-23 (plan) | unit, e2e / integration | 1 command(s) in 56-09-PLAN.md Task 1 | ✅ green |
| 56-09-02 | 09 | 4 | #207, #186 | T-56-22, T-56-23 (plan) | unit, e2e / integration | 2 command(s) in 56-09-PLAN.md Task 2 | ✅ green |
| 56-10-01 | 10 | 4 | #186 | T-56-24, T-56-42 (plan) | e2e / integration | 1 command(s) in 56-10-PLAN.md Task 1 | ✅ green |
| 56-10-02 | 10 | 4 | #186 | T-56-24, T-56-42 (plan) | e2e / integration | 1 command(s) in 56-10-PLAN.md Task 2 | ✅ green |
| 56-10-03 | 10 | 4 | #186 | T-56-24, T-56-43 (plan) | unit, e2e / integration | 2 command(s) in 56-10-PLAN.md Task 3 | ✅ green |
| 56-11-01 | 11 | 5 | #261 | T-56-26, T-56-27, T-56-28 (plan) | unit, e2e / integration | 1 command(s) in 56-11-PLAN.md Task 1 | ✅ green |
| 56-11-02 | 11 | 5 | #261 | T-56-26, T-56-27, T-56-28 (plan) | unit, e2e / integration | 1 command(s) in 56-11-PLAN.md Task 2 | ✅ green |
| 56-11-03 | 11 | 5 | #261 | T-56-26, T-56-27, T-56-28 (plan) | unit | 2 command(s) in 56-11-PLAN.md Task 3 | ✅ green |
| 56-12-01 | 12 | 6 | #261 | T-56-29, T-56-30 (plan) | unit, e2e / integration | 1 command(s) in 56-12-PLAN.md Task 1 | ✅ green |
| 56-12-02 | 12 | 6 | #261 | T-56-29, T-56-30 (plan) | unit, e2e / integration | 2 command(s) in 56-12-PLAN.md Task 2 | ✅ green |
| 56-13-01 | 13 | 7 | #541, #459 | T-56-31, T-56-32 (plan) | unit | 1 command(s) in 56-13-PLAN.md Task 1 | ✅ green |
| 56-13-02 | 13 | 7 | #541, #459 | T-56-31, T-56-32 (plan) | unit, e2e / integration | 2 command(s) in 56-13-PLAN.md Task 2 | ✅ green |
| 56-14-01 | 14 | 7 | #261 | T-56-33, T-56-34, T-56-35, T-56-51, T-56-52, T-56-53 (plan) | unit, e2e / integration | 1 command(s) in 56-14-PLAN.md Task 1 | ✅ green |
| 56-14-02 | 14 | 7 | #261 | T-56-33, T-56-34, T-56-35, T-56-51, T-56-52, T-56-53 (plan) | unit, e2e / integration | 1 command(s) in 56-14-PLAN.md Task 2 | ✅ green |
| 56-14-03 | 14 | 7 | #261 | T-56-33, T-56-34, T-56-35, T-56-51, T-56-52, T-56-53 (plan) | unit, property, e2e / integration | 1 command(s) in 56-14-PLAN.md Task 3 | ✅ green |
| 56-15-01 | 15 | 8 | #261 | T-56-36, T-56-37, T-56-50 (plan) | unit, e2e / integration | 1 command(s) in 56-15-PLAN.md Task 1 | ✅ green |
| 56-15-02 | 15 | 8 | #261 | T-56-36, T-56-37, T-56-50 (plan) | unit, e2e / integration | 2 command(s) in 56-15-PLAN.md Task 2 | ✅ green |
| 56-16-01 | 16 | 9 | #207 | T-56-38 (plan) | e2e / integration | 1 command(s) in 56-16-PLAN.md Task 1 | ✅ green |
| 56-16-02 | 16 | 9 | #207 | T-56-38 (plan) | unit | 1 command(s) in 56-16-PLAN.md Task 2 | ✅ green |
| 56-17-01 | 17 | 10 | #261, #423, #186, #207, #541, #459, #479, #478, #556 | T-56-39 (plan) | unit, e2e / integration | 1 command(s) in 56-17-PLAN.md Task 1 | ✅ green |
| 56-17-02 | 17 | 10 | #261, #423, #186, #207, #541, #459, #479, #478, #556 | T-56-39 (plan) | semver, full suite | 2 command(s) in 56-17-PLAN.md Task 2 | ✅ green |

*Status: ⬜ pending · ✅ green · ❌ red · ⚠️ flaky*

### By requirement (from research; the plans' test names win where they differ)

Test names are proposals. "New" means the file or test does not exist yet.

| Req | Behavior | Type | Where | Exists? |
|-----|----------|------|-------|---------|
| #261 D-01..D-04 | base choice, key insertion, refusals leave HEAD, index, tree and `devflow.toml` unchanged; a base with a broken planning config refused before "already set up" and before a retry, and a `devflow.toml` with a wrong-typed key before "already set up"; doctor, start and init name the same way out, for a base that only origin has too (56-14, 56-15) | e2e and unit | `tests/init_e2e.rs`, `init::tests` | New |
| #261 D-05..D-08 | commit of `.gitignore` only; hook rejection then retry, each added line once; second run says set up; staged, deleted, unmerged, symlinked, mode-changed and hidden `.gitignore` edits refused; a nested `!` rule refused before any write; a failure after the commit names it; a topic checkout with a set-up base gets devflow.toml only; a differing `DEVFLOW_BASE_BRANCH` refused on a set-up project too | e2e and unit | `tests/init_e2e.rs`, `init::tests`, `setup::tests` | New |
| #261 D-09 | setup section: each failed check and a fix that works, chosen by finding and by where the base came from; none failed after `init`; topic checkout not reported as set up | unit and e2e | `setup::tests`, `tests/doctor_json_e2e.rs` | Extend |
| #261 D-10, D-11 | missing, unparsable and non-object config; no `develop`; not a work tree, with no `.devflow/` left there; no branch, worktree or state left behind | e2e | `tests/start_refusals_e2e.rs` | Extend |
| #261 D-25 | any accepted `devflow.toml` and any legal name round-trips; bytes come back | property | `init::tests` | New |
| #186 D-12 | flag order; no warning about a value it outranks; `--dry-run`, `--no-worktree` | e2e | `tests/start_refusals_e2e.rs` | Extend |
| #186 D-13.1-3 | base moved between resolution and fork; base held by another worktree; working advice in refusals | unit and e2e | `commands::tests`, `preflight::tests` | Extend |
| #186 D-13.4 | base deleted: counts, review base, orphan check, idle-timeout log use the fork commit with a notice; stop after a rebase, also with a review base recorded; a base deleted after the choice changes no count | unit | `git::tests`, `agent_result::tests`, `monitor::tests`, `review::tests` | Extend |
| #186 D-13.5 | `cleanup` and `discard` keep the branch and say the merge cannot be checked, `discard` with `--delete-unmerged-branch` too; the merged-branch sweep names the project's base and says when it is gone | e2e and unit | `tests/cleanup_rules_e2e.rs`, `tests/discard_debris_e2e.rs`, `run_ownership::tests` | Extend |
| #207 D-14 | branch, HEAD and tag on three commits, for `@` and a tag, both fork modes; tag named like the phase branch | e2e and unit | new `tests/base_revision_e2e.rs` | New |
| #207 D-25 | generated collisions | property | `commands::tests` or `setup::tests` | New |
| #207 D-14 | no bare revision in production code, with a planted control | source scan | new `tests/bare_revision_scan.rs` | New |
| #423 D-15..D-17 | table over all sixteen kinds: code, key set, types, `runner_exiting` | unit | `wait::tests` | Extend |
| #423 D-24 | one history, five kinds, one JSON object each, empty stderr contract; a directory without a project is `no_run`, a missing path an error | e2e | `tests/wait_e2e.rs` | Extend |
| #541 D-20, D-21 | hand-written clause per status, pass-on-HEAD and review fact; old rule absent at `gaps_found` | unit | `pipeline_outcomes::tests` | Rewrite one test, add one |
| #541 D-22 | short form stored, read with the id, kept across a refused answer; older gate file leaves the line as today | unit | `gates::tests`, `wait::tests`, `pipeline_gate::tests` | Extend |
| #541 D-24 | evidence changes after opening: four surfaces keep the clause, approve routes on fresh evidence | e2e | `tests/supervisor_e2e.rs` | Extend |
| #459 | gate kind in the headline and after `gate: pending` | unit | `commands::tests` | Extend |
| #479 D-27 | no `.gsd/` ignore request; tracked file under `.gsd/` still named | e2e | `tests/phase7_cli.rs`, `tests/start_refusals_e2e.rs` | Change |
| #478, #556 D-28 | four heading forms found; three near misses refused | unit | `preflight::tests` | Extend |

### By external review finding (#658, quick task 261229-az5)

These fixes came after the plans, so the map above does not list them. All are automated and ✅ green.

| Finding | Test |
|---------|------|
| 1 | `git::tests::a_checkout_keeps_an_ignored_file_the_target_tracks`, `a_no_worktree_start_keeps_the_ignored_settings_its_base_tracks` |
| 2 | `init::tests::settings_are_replaced_only_while_they_are_as_they_were_read` (property), `an_edit_made_while_init_commits_is_kept`, `init::tests::a_changed_devflow_toml_without_a_commit_says_so` |
| 3 | `preflight::tests::the_diverged_refusal_moves_only_the_base_while_nothing_holds_it` |
| 4 | `preflight::tests::a_moved_base_is_seen_when_the_fetch_refspec_leaves_it_out` |
| 5 | `preflight::tests::printed_start_repairs_work_beside_tags_of_the_same_name`, `setup::tests::printed_setup_repairs_work_beside_tags_of_the_same_name`, `init_repairs_work_beside_tags_of_the_same_name` |
| 6, 16 | `run_ownership::tests::a_refused_start_from_a_branch_named_at_is_not_called_restored`, `run_ownership::tests::a_fork_that_never_moved_head_restores_nothing` |
| 7 | `discard_of_a_stacked_run_names_a_switch_git_accepts` |
| 8 | `a_named_base_that_origin_lacks_gets_no_command_that_fails` |
| 9 | `the_gsd_ignore_command_works_without_a_closing_newline` |
| 10 | `a_base_that_tracks_a_file_under_worktrees_is_refused` |
| 11 | `init::tests::a_path_is_covered_exactly_when_git_would_ignore_it` (property), `nested_run_files_that_an_anchored_rule_misses_are_named`, `setup::tests::a_nested_ignore_file_decides_for_its_directory` |
| 12 | `doctor_in_a_linked_worktree_checks_the_primary_checkout` |
| 13 | `agent_result::tests::a_deleted_base_is_named_when_the_verdict_counts_commits`, `monitor::tests::an_idle_timeout_records_what_its_commits_were_measured_from` |
| 14 | `pipeline_outcomes::tests::every_verification_gate_site_sets_a_short_form`, `pipeline_outcomes::tests::a_gate_reopened_for_changed_reviewers_has_a_short_form` |
| 15 | `pipeline_gate::tests::an_aborted_run_records_its_stage` |
| 17 | `init::tests::a_branch_name_is_read_back_as_git_has_it` (property), `init_takes_a_base_whose_name_ends_in_a_no_break_space` |
| D-02 (#656, WR-81) | `init::tests::the_base_choice_follows_the_order`, `planning_files_that_wait_at_origin_are_merged_and_not_made_again` |

### By finding of the second external review (#659, quick task 261229-ea1)

All automated and ✅ green. Decision A replaces the base choice that #656 and #658 had, and the D-02 tests above were
changed to it.

| Finding | Test |
|---------|------|
| A (D-02) | `init::tests::the_base_choice_follows_the_order`, `init_takes_no_branch_but_develop_on_its_own` |
| B, 1 | `setup::tests::an_untracked_devflow_toml_is_named_exactly_when_git_would_replace_it`, `no_command_of_init_or_doctor_replaces_an_untracked_devflow_toml`, `preflight::tests::no_command_of_start_replaces_an_untracked_devflow_toml`, `discard_names_the_devflow_toml_its_switch_would_replace` |
| 2 | `a_merge_that_would_not_bring_the_planning_files_is_not_named` |
| 3 | `preflight::tests::a_symbolic_tracking_ref_is_not_fetched_into` |
| 4 | `preflight::tests::the_currency_commands_for_a_base_named_at_move_only_that_base`, `setup::tests::a_merge_is_named_exactly_when_the_base_is_behind` (property), `no_command_switches_to_a_base_named_at`, `discard_names_no_switch_to_a_base_named_at` |
| 5 | `setup::tests::a_rule_for_another_name_covers_no_run_directory`, `a_rule_named_x_hides_no_run_file` |
| 6, 7 | `nested_and_unusual_names_are_judged_by_the_bases_rules`, `init::tests::a_path_is_covered_exactly_when_git_would_ignore_it` (property), `pipeline_outcomes::tests::the_exact_read_names_paths_as_git_has_them` |
| 8 | `pipeline_gate::tests::a_finished_run_records_its_stage`, `pipeline_launch::tests::a_failed_resume_launch_records_its_stage` |
| 9 | `the_merge_from_main_runs_where_develop_is_checked_out` |
| 10 | `setup::tests::a_git_error_names_the_verb` |

Failing controls: write each new case first and watch it fail on its message. For D-14 the control is the tag on a different commit: with a tag on the
branch's own commit the test passes with the bug in place. For the nested ignore file the control is the same file without its `!` rule, and for the
retry it is the count of each line, not the count of commits.

---

## Wave 0 Requirements

- [x] `tests/init_e2e.rs`: fixture for a GSD project with only `main`
- [x] `tests/base_revision_e2e.rs`: fixture with branch, HEAD and tag on three commits, and a phase branch held by its own worktree
- [x] `tests/bare_revision_scan.rs`
- [x] Shared fixtures gain `.planning/config.json` on the base (Pitfall 11)
- [x] `stop_notify_e2e`, `gate_wedge_e2e`, `gate_notify_persist_e2e` park on a human-only plan instead of a missing config (56-18)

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

- [x] All tasks have `<automated>` verify or Wave 0 dependencies
- [x] Sampling continuity: no 3 consecutive tasks without automated verify
- [x] Wave 0 covers all MISSING references
- [x] No watch-mode flags
- [x] Feedback latency < 360s for the task commands; the full suite took about 450 s on this host
- [x] `nyquist_compliant: true` set in frontmatter

**Approval:** validated 2026-12-29 by the Code stage's audit, and again by the Validate stage. The verifier ran the
manual check above with a release binary installed to a scratch root (`56-VERIFICATION.md`, G1). It was not repeated
with the operator's own installed `devflow`.

## Validation Audit 2026-12-29

| Metric | Count |
|--------|-------|
| Gaps found | 0 |
| Resolved | 0 |
| Escalated | 0 |

The plans name 194 distinct tests by exact path. 193 of them passed in the full suite at `1b856a8`. The other,
`run_ownership::tests::a_branch_with_commits_is_kept_when_a_tag_shares_the_base_name`, was replaced in `f8819d5` by
`a_branch_with_commits_is_kept_when_a_tag_shares_its_name`, because the undo now counts from the fork commit and not from
the base's name (IN-01). That suite: 3844 passed, 0 failed, with fmt, clippy and the doctests clean. The semver checks were run by the executors (208 checks, additive).

## Validation Audit 2026-12-29 (Validate stage)

| Metric | Count |
|--------|-------|
| Gaps found | 0 |
| Resolved | 0 |
| Escalated | 0 |

Checked at `4f2e707`, whose source is that of `1b856a8`:

- **Plan tests:** 193 of the 194 named tests exist; the other is the replaced one named above.
- **Review fixes (#655), which the plans' map does not list:** the behaviour fixes for WR-01 to WR-03, WR-51 to WR-54 and
  WR-82 each have a test. Most were committed first as a failing `test(56): ... (red)` commit.
- **Full suite (`scripts/check.sh all`): exit 100.** fmt and clippy were clean; 3843 passed, 1 failed, 61 skipped. The
  script stops there, so the doctests were run separately (exit 0). The full suite was not run again.
- **The failure:** `gates::tests::a_notify_hook_that_never_exits_is_killed_at_its_bound`, a known flaky test (#408) from
  Phase 53. This phase changed neither it nor the hook runner. It passed 20 of 20 alone. Likely cause: its probe
  takes a process in state `X` (dead) for a live one; a separate probe saw `X` after `Z` in 988 of about 38,900 deaths. The
  cause and a fix are on #408. It covers no requirement of this phase, so it is not counted as a gap.
- **Not run in this stage:** the semver checks and `scripts/check-in-container.sh` (the push runs the latter).
- **Open for the operator, not a test gap:** WR-81's second case in #656. When `develop` lacks the planning files that
  origin's has, `init` takes a lone topic branch as the base. `planning_files_that_wait_at_origin_are_merged_and_not_made_again`
  pins that as D-02 is written, so a change to D-02 must change that test.

## Validation Audit 2026-12-29 (Validate stage, after the external review fixes)

| Metric | Count |
|--------|-------|
| Gaps found | 0 |
| Resolved | 0 |
| Escalated | 0 |

Checked at `eb234b9`, which has the 17 fixes of #658 and the new D-02 case:

- **Full suite (`scripts/check.sh all`): exit 0.** 3869 passed, 0 failed, 61 skipped; fmt, clippy and the doctests passed.
- **Plan tests:** 193 of the 194 named tests passed in that run; the other is the replaced one named above.
- **Fix tests:** all 27 tests that the fix plan names passed in that run. The table "By external review finding" maps them.
- **Closed:** the D-02 item that the audit before this one left open. The operator decided it and its test was changed.
- **Not run in this stage:** the semver checks (208 of 208 passed on `58eb1a1`, with only docs since, per the fix summary),
  `scripts/check-in-container.sh` (the push runs it), and the manual check, which was last run before these fixes.
- **Known limits, not counted as gaps:** the fix summary lists what each fix leaves out. One can still give a wrong result:
  a rule that takes back a single file in a nested run directory (`.devflow/*` with `!.devflow/keep`) leaves that file
  counted as covered.

## Validation Audit 2026-12-29 (Validate stage, after the second review's fixes)

| Metric | Count |
|--------|-------|
| Gaps found | 0 |
| Resolved | 0 |
| Escalated | 0 |

Checked at `5bf7fb7`, which has decisions A and B and the ten fixes of #659:

- **Full suite (`scripts/check.sh all`): exit 0.** 3887 passed, 0 failed, 61 skipped; fmt, clippy and the doctests passed.
- **Plan tests:** 193 of the 194 named tests passed in that run; the other is the replaced one named above.
- **Fix tests:** all 21 tests in the table for the second review passed in that run.
- **Manual check, repeated because `init` changed:** in a throwaway repository with only `main`, `init` refused and named
  `git switch -c develop refs/heads/main`; after it, `init`, `doctor` (every setup check ok) and
  `start --phase 1 --mode auto --dry-run` exited 0. This used the debug build of `5bf7fb7`, not an installed release binary.
- **Not run in this stage:** the semver checks (the fix summary has 208 of 208 passed; `crates/devflow-core` has not
  changed since `58eb1a1`) and `scripts/check-in-container.sh` (the push runs it).
- **Known limits, not counted as gaps:** the fix summary lists what each fix leaves out.
