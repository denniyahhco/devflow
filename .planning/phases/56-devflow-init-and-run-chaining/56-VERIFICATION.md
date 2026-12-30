---
phase: 56-devflow-init-and-run-chaining
verified: 2026-12-29T19:12:05Z
status: passed
score: 138/138 must-haves verified
covered_files:
  - ".planning/phases/56-devflow-init-and-run-chaining/56-01-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-01-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-02-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-02-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-03-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-03-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-04-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-04-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-05-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-05-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-06-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-06-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-07-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-07-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-08-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-08-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-09-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-09-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-10-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-10-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-11-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-11-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-12-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-12-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-13-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-13-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-14-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-14-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-15-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-15-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-16-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-16-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-17-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-17-SUMMARY.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-18-PLAN.md"
  - ".planning/phases/56-devflow-init-and-run-chaining/56-18-SUMMARY.md"
  - "ARCHITECTURE.md"
  - "CHANGELOG.md"
  - "OPERATIONS.md"
  - "README.md"
  - "crates/devflow-cli/src/code_gaps.rs"
  - "crates/devflow-cli/src/commands.rs"
  - "crates/devflow-cli/src/init.rs"
  - "crates/devflow-cli/src/main.rs"
  - "crates/devflow-cli/src/phase_worktree.rs"
  - "crates/devflow-cli/src/pipeline_gate.rs"
  - "crates/devflow-cli/src/pipeline_launch.rs"
  - "crates/devflow-cli/src/pipeline_launch/orphan_check.rs"
  - "crates/devflow-cli/src/pipeline_outcomes.rs"
  - "crates/devflow-cli/src/preflight.rs"
  - "crates/devflow-cli/src/review.rs"
  - "crates/devflow-cli/src/run_ownership.rs"
  - "crates/devflow-cli/src/setup.rs"
  - "crates/devflow-cli/src/wait.rs"
  - "crates/devflow-cli/tests/bare_revision_scan.rs"
  - "crates/devflow-cli/tests/base_revision_e2e.rs"
  - "crates/devflow-cli/tests/cleanup_rules_e2e.rs"
  - "crates/devflow-cli/tests/common/mod.rs"
  - "crates/devflow-cli/tests/discard_debris_e2e.rs"
  - "crates/devflow-cli/tests/doctor_json_e2e.rs"
  - "crates/devflow-cli/tests/gate_notify_persist_e2e.rs"
  - "crates/devflow-cli/tests/gate_wedge_e2e.rs"
  - "crates/devflow-cli/tests/init_e2e.rs"
  - "crates/devflow-cli/tests/phase7_cli.rs"
  - "crates/devflow-cli/tests/snapshots/devflow-help.txt"
  - "crates/devflow-cli/tests/start_reachability_e2e.rs"
  - "crates/devflow-cli/tests/start_refusals_e2e.rs"
  - "crates/devflow-cli/tests/stop_notify_e2e.rs"
  - "crates/devflow-cli/tests/supervisor_e2e.rs"
  - "crates/devflow-cli/tests/wait_e2e.rs"
  - "crates/devflow-core/src/agent_result.rs"
  - "crates/devflow-core/src/config.rs"
  - "crates/devflow-core/src/gates.rs"
  - "crates/devflow-core/src/git.rs"
  - "crates/devflow-core/src/gsd_runtime_files.rs"
  - "crates/devflow-core/src/monitor.rs"
  - "crates/devflow-core/src/state.rs"
  - "crates/devflow-core/src/test_support.rs"
  - "docs/guides/configuration.md"
  - "docs/guides/quickstart.md"
  - "docs/guides/unattended-mode.md"
covered_digest: "v5:sha256:fa74f021cf9eff2808ea599ebbfe22082b4c463c419018a3baa9e6fc53a533d9"
behavior_unverified: 0
overrides_applied: 2
overrides:
  - must_have: "D-01: devflow init finds the local branch that tracks .planning/config.json and writes it to devflow.toml as base_branch"
    reason: "Narrowed by D-02 as amended (#659, decision A): init finds the branch by itself only where it is develop, and otherwise lists the branches that have the file and asks for --base"
    accepted_by: "operator, as recorded in 56-CONTEXT.md D-02, 56-EXTERNAL-REVIEW-2.md and issue #659"
    accepted_at: "2026-12-29T10:16:01-05:00"
  - must_have: "D-02: the base is --base, else a base_branch already set that passes the checks, else develop when it tracks the file, else the only candidate; several candidates, or a lone one while develop is only at origin, are refused and listed; the checked-out branch gets no preference"
    reason: "The step 'else the only candidate' was removed on purpose (#659, decision A), because every topic branch cut from the trunk has the file too. All other parts hold"
    accepted_by: "operator, as recorded in 56-CONTEXT.md D-02, 56-EXTERNAL-REVIEW-2.md and issue #659"
    accepted_at: "2026-12-29T10:16:01-05:00"
re_verification:
  previous_status: passed
  previous_score: 138/138
  gaps_closed: []
  gaps_remaining: []
  regressions: []
decision_coverage:
  honored: 34
  total: 34
  not_honored: []
---

# Phase 56: devflow init and run chaining Verification Report

**Phase Goal:** A new project can be bootstrapped for DevFlow with one command (base branch, `devflow.toml`, ignores,
clean tree, checked by `doctor`), a single run can fork from a named base, and a caller of `devflow wait` can tell a
waiting gate, a stopped or paused run and a finished phase apart. The Validate gate at `gaps_found` says in plain words
what each answer does. `--through` multi-phase chaining is Phase 57.
**Verified:** 2026-12-29T19:12:05Z, at `3575b42`
**Status:** passed, with six open review findings that do not decide a must-have (see Anti-Patterns)
**Re-verification:** Yes. The earlier report (`passed`, at `775c56c`) had no gaps and went stale when two rounds of review
fixes changed 20 covered files. Every row was checked again at this commit.

## How the evidence was obtained

- **Run here:** seven e2e files whole (`init_e2e`, `base_revision_e2e`, `bare_revision_scan`, `start_refusals_e2e`,
  `start_reachability_e2e`, `wait_e2e`, `doctor_json_e2e`): 148 passed, 0 failed, 6 skipped. Also `cargo fmt --check`,
  clippy with `-D warnings` on all targets, the doctests, and the semver checks: all exit 0.
- **Suite log:** `/tmp/gsd-regression-56.log`, run by the orchestrator on this commit's source: 3887 passed, 0 failed,
  61 skipped. Every test named below was looked up in it by name and passed.
- **Observed:** `devflow` run by hand in throwaway repositories with their own `HOME`: the debug build of `3575b42`, and
  for the G1 flow also a release build of it installed into a scratch root.
- **Read:** the source, for what no test shows.

## Goal Achievement

ROADMAP.md gives this phase no success criteria, so G1 to G4 are the four clauses of its goal.

| # | Truth | Status | Evidence |
|---|---|---|---|
| G1 | One command bootstraps a project, and `doctor` checks it | VERIFIED | Observed with the release build on a GSD project that has only `main`: `init` refuses, names `git switch -c develop refs/heads/main` and changes nothing. After that command `init` commits `.gitignore` alone and writes `base_branch = "develop"`; the tree is clean; all five `doctor` setup lines pass; `start --phase 1 --mode auto --dry-run` exits 0, and exited 1 before. A second `init` says "already set up" |
| G2 | A single run can fork from a named base | VERIFIED | `start_base_forks_from_the_named_branch`, `start_base_with_no_worktree_forks_from_the_named_branch`, `a_run_stacked_on_a_phase_branch_starts_in_both_fork_modes`: run here, on real starts. Observed: `--base` outranks `DEVFLOW_BASE_BRANCH=main`; `main`, an empty name, `HEAD` and a missing branch are refused |
| G3 | A caller of `wait` can tell a gate, a stopped or paused run and a finished phase apart | VERIFIED | `one_branch_history_gives_five_kinds`: run here. One unchanged history gives `question_open`, `paused`, `stopped`, `until_cap` and `finished`. This holds for `--json`; the plain exit code is the same for all five, which the operator accepted (D-15) |
| G4 | The gate at `gaps_found` says what each answer does | VERIFIED | `a_gaps_found_gate_says_approve_runs_gap_closure`, `four_surfaces_keep_the_opening_clause_and_approve_routes_on_fresh_evidence`: approve "runs a gap-closure pass" and "does not finish the run" |

### Plan truths

Numbered as in each plan's `must_haves.truths`. Every row is VERIFIED, except 14.1 and 14.2, which are PASSED (override).
The commands in 11.4, 12.3, 14.3 and 14.4 now name branches by full ref (`refs/remotes/origin/develop` for
`origin/develop`), as D-02, D-03 and D-11 were amended. They mean the same branch.

| # | Truth, shortened | Evidence |
|---|---|---|
| 01.1 | Every revision in `git.rs` is a full ref | `no_production_code_passes_a_bare_branch_as_a_revision` |
| 01.2 | A tag or `refs/` name never replaces the branch | `feature_start_at_uses_the_branch_not_a_same_named_tag`, `merge_takes_the_phase_branch_not_a_same_named_tag`, `a_tag_named_like_the_phase_branch_does_not_read_as_merged` |
| 01.3 | Fork at a commit without checking the base out | `feature_start_at_works_while_a_worktree_holds_the_base` |
| 01.4 | `base_fork_commit` is additive | `base_fork_commit_is_skipped_when_unset_and_round_trips` |
| 01.5 | One function chooses the start, and refuses only after a rebase | `measure_start_prefers_the_base_branch_while_it_exists`, `measure_start_falls_back_to_the_fork_commit_with_a_notice`, `measure_start_refuses_after_a_rebase` |
| 01.6 | No answer from git is Unmeasured, not the refusal | `measure_start_is_unmeasured_when_git_cannot_run`, `measure_start_is_unmeasured_without_a_fork_commit` |
| 01.7 | The choice is a commit id | `measure_start_still_counts_after_the_base_is_deleted` |
| 02.1 | One JSON object; exit codes and plain line unchanged | `every_wait_outcome_reports_its_kind_and_exit_code`, `one_branch_history_gives_five_kinds` |
| 02.2 | Sixteen kinds, by construction | `every_wait_outcome_reports_its_kind_and_exit_code`; read: `WaitOutcome.kind` is neither optional nor defaulted |
| 02.3 | Eight keys with fixed types | `a_phase_like_7_1_and_a_whole_phase_are_both_json_strings`, `a_wait_object_never_guesses_an_absent_value`; observed |
| 02.4 | A stop with an exiting runner keeps its kind | `a_stop_whose_runner_is_still_exiting_keeps_its_kind` |
| 02.5 | No run is `no_run` with exit 1 | `wait_json_in_a_directory_without_a_project_says_no_run`; observed in a project without a run |
| 02.6 | `--json` adds no order of its own | Read: `wait_and_exit` in `main.rs` prints one `WaitOutcome` in either form |
| 02.7 | `finished` is documented as not merged | `the_wait_texts_name_every_kind_and_say_finished_is_not_merged` |
| 02.8 | Only `wait` gained this `--json` | Read: the variants of `Command` in `main.rs` |
| 03.1 | Both heading forms are found | `reachability_finds_both_heading_forms`, `start_accepts_a_zero_padded_heading` |
| 03.2 | Near misses are not | `reachability_rejects_near_miss_headings` |
| 03.3 | The refusal names both forms | `unreachable_message_names_both_heading_forms` |
| 03.4 | No `.gsd/` ignore request; tracked files still named | `a_tracked_gsd_file_is_named_without_an_ignore_request`; observed |
| 03.5 | Two lines are asked for, in order | `a_checkout_without_rules_is_asked_for_two_lines_and_not_gsd` |
| 03.6 | Two separate lists | `a_tracked_file_under_each_gsd_path_is_named`; read: `GSD_IGNORE_LINES`, `GSD_TRACKED_PATHS` |
| 03.7 | The check writes nothing | Read: `gsd_derived_paths_warning` runs `check-ignore` and `ls-files` only |
| 03.8 | A tracked path git would quote is named as git prints it (backstop) | `a_tracked_file_under_each_gsd_path_is_named` pins the form `git ls-files -z` prints; observed with a space. See Anti-Patterns for the command around it |
| 04.1 | Approve at `gaps_found` runs gap closure | `a_gaps_found_gate_says_approve_runs_gap_closure`, `a_code_stage_gaps_found_gate_says_approve_runs_gap_closure` |
| 04.2 | The clause comes from the evidence, not the kind | `the_approve_clause_is_right_for_every_evidence_row` |
| 04.3 | The general rule does not read as accepting | `no_verification_gate_shows_the_old_rule_at_gaps_found` |
| 04.4 | Each clause ends with the re-read note | `the_approve_clause_is_right_for_every_evidence_row` |
| 04.5 | The short form is stored with the gate and kept on reopen | `approve_clause_is_stored_beside_the_gate_and_read_back`, `the_short_form_survives_a_refused_answer`, and since the fixes `a_gate_reopened_for_changed_reviewers_has_a_short_form` |
| 04.6 | No new field on the public gate structs | Read: the diff of `gates.rs` since `1b078e4`; semver checks run here, 208 passed |
| 04.7 | Review gate contexts are unchanged | `review_gate_contexts_are_unchanged`; `review_gate_context` is identical to `1b078e4` |
| 04.8 | No route, kind or answer changes | `next_step`, `approve_route` and `approve_route_by_kind` are identical to `1b078e4`, compared here |
| 04.9 | A blocked review and a changed reviewer say so | `the_approve_clause_is_right_for_every_evidence_row`, `an_approve_at_the_failure_cap_acknowledges_no_undisclosed_reviewer_change` |
| 04.10 | Clause and cause fit the display bound | `the_status_cause_starts_inside_the_display_bound` |
| 05.1 | Commits are counted from the fork after the base is gone | `a_deleted_base_is_measured_from_the_fork_commit` |
| 05.2 | A rebase stops with the message | `a_rebased_phase_with_a_deleted_base_stops_with_the_message` |
| 05.3 | A failed commit log names the base | `a_failed_commit_log_names_the_base` |
| 05.4 | An unmeasured count is Unknown, not Failed | `a_deleted_base_with_no_fork_commit_is_unknown_and_not_failed` |
| 05.5 | Verdicts that need no count are unaffected | `a_verdict_that_reads_no_count_ignores_a_deleted_base` |
| 05.6 | The idle-timeout log degrades and keeps the verdict | `enumerate_phase_commits_uses_the_fork_commit_when_the_base_is_gone`, `enumerate_phase_commits_degrades_after_a_rebase` |
| 05.7 | Both ranges use full refs | `a_tag_named_like_the_base_does_not_change_the_count`, `enumerate_phase_commits_ignores_a_tag_named_like_the_base` |
| 06.1 | Order: flag, environment, file, `develop` | `start_base_outranks_the_environment_and_the_file` |
| 06.2 | A valid flag is silent about outranked values | `start_base_is_silent_about_bad_values_it_outranks`; observed |
| 06.3 | The flag passes a configured base's checks | `start_base_refuses_what_a_configured_base_refuses`; observed |
| 06.4 | Run guards refuse first | `run_guards_refuse_before_the_base_check` |
| 06.5 | Works with both modes, is not stored, not on `resume` | `dry_run_with_base_names_the_flags_branch`, `resume_has_no_base_flag`, `start_base_forks_from_the_named_branch` |
| 06.6 | The checked-out branch is never followed | `start_base_forks_from_the_named_branch` (its control) |
| 06.7 | The note names the base and its source | `start_base_develop_names_its_source` |
| 07.1 | One commit checked, forked and recorded | `the_config_is_read_from_the_forked_commit`; read: `start_reserved` resolves once |
| 07.2 | A base that moves later changes nothing | `a_base_that_moves_after_the_resolve_changes_nothing` |
| 07.3 | `--no-worktree` works while the base is held | `a_run_stacked_on_a_phase_branch_starts_in_both_fork_modes` |
| 07.4 | Fork and reads use the branch, not a tag, also for `@` | `the_fork_uses_the_branch_and_not_the_tag`, `reachability_reads_the_branch_and_not_the_tag`, `the_reviews_check_reads_the_branch_and_not_the_tag`; observed both ways round |
| 07.5 | A refused start returns to its branch | `current_checkout_names_the_branch_when_a_tag_shares_its_name` |
| 07.6 | A stacked run starts in both modes | `a_run_stacked_on_a_phase_branch_starts_in_both_fork_modes` |
| 08.1 | Review base and orphan check use the fork commit | `review_base_survives_a_deleted_base`, `the_orphan_check_uses_the_fork_commit_when_the_base_is_gone` |
| 08.2 | After a rebase they stop | `review_base_stops_after_a_rebase_with_a_deleted_base`, `the_orphan_check_opens_its_gate_after_a_rebase_with_a_deleted_base` |
| 08.3 | A recorded review base does not skip the stop | `a_recorded_review_base_does_not_skip_the_stop`, `a_recorded_review_base_is_returned_in_every_other_case` |
| 08.4 | A failed Validate stops only after a rebase | `a_validate_failure_stops_before_its_state_commit_after_a_rebase`, `a_validate_failure_with_a_deleted_base_and_no_fork_commit_is_counted` |
| 08.5 | A hand-off records null when the start is unknown | `a_hand_off_records_null_when_the_start_cannot_be_chosen` |
| 08.6 | A tag changes none of these | `review_base_ignores_a_tag_named_like_the_base`, `the_orphan_check_ignores_a_tag_named_like_the_base` |
| 08.7 | A failed read names the branch | `a_failed_merge_base_names_the_base_branch`, `an_agent_result_after_a_deleted_base_names_the_base` |
| 09.1 | The currency check uses full refs | `currency_ignores_a_local_tag_named_like_the_base`, `currency_sees_a_moved_remote_branch_behind_a_remote_tag`, `no_colliding_ref_changes_the_currency_answer` |
| 09.2 | The stale refusal names a working command | `the_stale_refusal_command_works_while_a_worktree_holds_the_base`. See WR-83 |
| 09.3 | So does the diverged one | `the_diverged_refusal_command_works_while_a_worktree_holds_the_base` |
| 09.4 | No absolute path in either | `currency_messages_contain_no_absolute_path` |
| 10.1 | `cleanup` keeps everything while the base is gone | `cleanup_keeps_a_run_whose_base_branch_is_gone` |
| 10.2 | A finished run is never sent to `discard`; the advice works | `cleanup_keeps_a_finished_state_only_run_whose_base_branch_is_gone`, `recreating_the_base_as_cleanup_says_lets_cleanup_finish` |
| 10.3 | Every printed step can be carried out | `discard_of_a_checked_out_branch_names_a_possible_switch_when_the_base_is_gone`, `cleanup_sends_a_dead_start_to_discard_after_the_base_is_recreated` |
| 10.4 | `discard` removes nothing, with the flag too | `discard_refuses_when_the_base_branch_is_gone_even_with_the_branch_named` |
| 10.5 | The way on is to recreate the base | `recreating_the_base_as_discard_says_lets_discard_go_on` |
| 10.6 | The fork commit never answers "merged" | Read: `unmerged_count` in `commands.rs` returns `None` before any count |
| 10.7 | Without state, the project's base is used and named | `discard_prints_the_project_base_when_the_state_is_gone`, `the_sweep_says_when_the_projects_base_is_gone` |
| 10.8 | A state without a base names the project's | `cleanup_names_the_project_base_when_the_state_records_none` |
| 10.9 | An unrecorded worktree claims no comparison | `cleanup_compares_nothing_for_a_worktree_without_a_state` |
| 10.10 | Other count failures still refuse | `cleanup_still_reports_an_unreadable_count`, `discard_still_refuses_on_an_unreadable_count` |
| 11.1 | Auto refuses an unusable config, leaving nothing | `start_auto_refuses_a_base_without_a_usable_config`; observed: no branch, worktree or state |
| 11.2 | The refusal names base, source and `init`; supervise notes | `every_unusable_config_names_the_base_its_source_and_the_fix`, `start_supervise_notes_an_unusable_config_and_starts`; observed |
| 11.3 | Real start reads the forked commit, dry run the local tip | `the_config_is_read_from_the_forked_commit`; observed: the dry run says so |
| 11.4 | A missing `develop` is refused first, with the right command | `start_refuses_a_missing_develop_before_anything_else`, `start_names_the_remote_develop_when_it_exists`; observed |
| 11.5 | Outside a work tree: its own refusal, no `.devflow/` | `start_refuses_a_directory_that_is_not_a_work_tree`; observed: the directory stays empty |
| 11.6 | The runner's check accepts what it did | `the_runner_check_still_accepts_any_json_value`, `the_runner_check_reads_the_worktree_and_not_the_primary_checkout` |
| 11.7 | Parked-run tests pass unedited by plan 11 | Git log: only the two 56-18 commits touch the three files; all pass in the suite log |
| 12.1 | Five checks, each with its source and its fix | `each_setup_check_fails_alone`; observed |
| 12.2 | A bad base value is a failed check | `doctor_exits_zero_with_a_failed_setup_check` |
| 12.3 | Every repair works, and the three verbs agree in the named cases | `the_git_repairs_clear_their_finding`, `doctor_start_and_init_name_the_same_way_out`; observed for a `develop` only at origin. Two repairs mislead outside the named cases: WR-83, WR-86 |
| 12.4 | Only the committed tree counts | `doctor_judges_the_base_and_not_the_topic_checkout`, `ignore_rules_are_judged_by_effect` |
| 12.5 | Nested files are read and proposed bytes can be judged | `the_ignore_files_that_decide_a_line_are_read`, `proposed_root_rules_are_judged_with_the_nested_files` |
| 12.6 | Ahead and dirty are warnings | `each_setup_check_fails_alone`; observed for an ahead base |
| 12.7 | Read-only, exit 0, one JSON key, null outside git | `doctor_exits_zero_with_a_failed_setup_check`, `doctor_setup_is_null_outside_a_git_project` |
| 12.8 | The five lines; a tracked `devflow.toml` is allowed | `exactly_the_absent_lines_are_missing`; read: `SETUP_IGNORE_LINES` |
| 13.1 | The `wait` line shows the short form | `the_wait_line_shows_the_stored_approve_clause`, `the_short_form_comes_from_the_read_that_gave_the_id` |
| 13.2 | Without the key the line is as before | `a_gate_without_the_key_leaves_the_wait_line_as_it_was`, `the_status_and_refusal_lines_do_not_carry_the_short_form` |
| 13.3 | `status` names the gate kind in both forms | `status_names_the_kind_of_every_verification_gate` |
| 13.4 | Surfaces keep the opening clause; approve reads afresh | `four_surfaces_keep_the_opening_clause_and_approve_routes_on_fresh_evidence` |
| 14.1 | `init` finds the branch and writes it | **PASSED (override)**: true for `develop`. Observed with one topic branch only: `init` refuses, lists it and names `--base`, and `init --base topic` then ends set up |
| 14.2 | The order of D-02, and its refusals | **PASSED (override)**: "else the only candidate" is gone by the operator's decision. The rest: `the_base_choice_follows_the_order`, `several_candidates_are_listed_and_refused` |
| 14.3 | `main` only, or an empty `develop`: its own message | `a_main_only_project_is_refused_then_set_up`, `a_develop_without_planning_files_is_named`; observed. See WR-84 |
| 14.4 | A base only at origin: all three name the same command | `doctor_start_and_init_name_the_same_way_out`; observed beside a topic branch with the files, and for a `base_branch` only at origin |
| 14.5 | That line only for a name that can be a base | `the_base_choice_follows_the_order` |
| 14.6 | The push line, and why | `init_prints_the_push_line_when_the_base_is_ahead`; observed |
| 14.7 | `devflow.toml` keeps its bytes, or is refused | `a_devflow_toml_init_cannot_edit_is_refused`, `an_inserted_base_branch_reads_back_and_comes_out_clean` |
| 14.8 | One commit, `.gitignore` only | `a_main_only_project_is_refused_then_set_up`; observed: one file, five lines |
| 14.9 | The target is computed once from the committed bytes | `the_target_is_the_committed_bytes_plus_the_missing_lines` |
| 14.10 | The new file is proven before any write | `a_nested_rule_that_beats_the_new_lines_is_refused_before_any_write` |
| 14.11 | An unusable config is refused before any write | `init_refuses_a_base_without_a_usable_planning_config` |
| 14.12 | `devflow.toml` last; every failure names the commit | `init_names_its_commit_when_a_later_step_fails`, `init_says_what_it_wrote_when_the_commit_fails` |
| 14.13 | After `init`, `doctor` has no failed check and `start` accepts | `a_main_only_project_is_refused_then_set_up`; observed with the release build |
| 14.14 | Round trip for any accepted file and legal name | `an_inserted_base_branch_reads_back_and_comes_out_clean` (property test) |
| 15.1 | A refusal changes nothing and names what to do | `init_refuses_a_dirty_tree_naming_the_files`; observed: refs, index, tree and files unchanged after two kinds of refusal. See WR-84 |
| 15.2 | Each wrong place has its message | `init_refuses_the_wrong_place` |
| 15.3 | Refused while a run is live or unreadable | `init_refuses_while_a_run_is_live`, `an_unreadable_liveness_is_a_refusal` |
| 15.4 | A base that is not checked out | `init_refuses_when_the_base_is_not_checked_out`, `init_on_a_topic_checkout_writes_only_the_config` |
| 15.5 | A tracked derived file is refused with its command | `init_refuses_a_derived_file_tracked_on_the_base`; observed, `.worktrees/` included |
| 15.6 | Broken inputs are refused before "set up" or a retry | `a_broken_planning_config_is_refused_before_set_up_and_before_a_retry` |
| 15.7 | `.gitignore` only at the committed bytes or the target | `only_the_committed_or_target_bytes_are_accepted`, `a_staged_custom_gitignore_is_refused_under_a_matching_file` |
| 15.8 | A hand-written `devflow.toml` is accepted | `a_hand_written_devflow_toml_is_accepted` |
| 15.9 | A rejected commit, then a second `init`, ends set up | `a_rejecting_hook_then_a_second_init_ends_set_up`; observed |
| 15.10 | A set-up project is left alone | `a_set_up_project_is_left_alone`; observed |
| 15.11 | A differing `DEVFLOW_BASE_BRANCH` is refused | `init_refuses_a_differing_environment_base` |
| 15.12 | Two at once leave one commit and one line (backstop) | `two_inits_at_once_leave_one_commit_and_one_line`; observed in 25 pairs of processes: one commit, one `base_branch` line, no line twice, and a rerun exits 0, every time. One of the two stopped with an error in all 25 |
| 16.1 | A bare name fails the scan | `no_production_code_passes_a_bare_branch_as_a_revision`, `the_scan_reports_what_it_does_not_know` |
| 16.2 | A new reader of the base must be classified | `every_reader_of_the_base_name_is_classified` |
| 16.3 | Generated collisions use the branch | `a_colliding_name_always_means_the_branch` |
| 16.4 | Names compare byte for byte | `a_colliding_name_always_means_the_branch` |
| 17.1 | The quickstart has `init` before `start` | Read: `docs/guides/quickstart.md` lines 29 and 45 |
| 17.2 | OPERATIONS.md lists the new refusals | Read: the table "Preflight refusals" and the dry-run note below it |
| 17.3 | The docs claim no merge by DevFlow | Read: "DevFlow does not merge a phase into its base"; the stacked-run limits are listed |
| 17.4 | The deleted-base behaviour is documented | Read: "`cleanup` and `discard` keep the branch while its base is gone" |
| 17.5 | Approve at `gaps_found` is documented | Read: OPERATIONS.md lines 677, 709 and 716 |
| 17.6 | The full check is green on the finished phase | The parts of `scripts/check.sh all`: fmt, clippy and doctests run here, exit 0; the workspace tests in the suite log |
| 17.7 | The review tier is stated and the review ran before Code | Read: `56-RUN-NOTES.md`, `56-REVIEWS.md` |
| 18.1 | No test parks a run on a missing config | `start_auto_refuses_a_base_without_a_usable_config`; read: the three files use the helper |
| 18.2 | Each still gets a parked run | The three files pass in the suite log |
| 18.3 | The reason for parking is asserted | Read: `assert_parked_on_a_human_only_plan` is called in all three |
| 18.4 | No later change was needed | Git log: `1520207` and `4a3d65a` only |

**Score:** 138/138 truths verified, 2 of them by override (0 present, behavior-unverified)

**About the overrides.** The code differs from plan 14 on purpose. The decision is in three project records as the
operator's. This verifier took those records as they are and did not ask the operator.

### Advisory (New Scope, Unevidenced)

None. Every new finding below was reproduced, so none is advisory. They are Warnings by effect, not for lack of evidence.

### Prohibitions

All six are marked for judgment. Each has a test or an observation that would show a breach. The verdicts are this
verifier's and are not the operator's sign-off.

| Plan | Must not | Verdict | Evidence |
|---|---|---|---|
| 02 | `wait` says a finished run is merged | Holds | `the_wait_texts_name_every_kind_and_say_finished_is_not_merged` |
| 04 | Gate text says approve accepts a result with gaps | Holds | `no_verification_gate_shows_the_old_rule_at_gaps_found` |
| 06 | `--base` changes `devflow.toml` or another checkout-wide setting | Holds | `start_base_forks_from_the_named_branch` compares the file. The tags of WR-85 are not a setting, and come with or without `--base` |
| 10 | `cleanup` deletes a branch it could not check | Holds | `cleanup_keeps_a_run_whose_base_branch_is_gone`, `cleanup_still_reports_an_unreadable_count` |
| 10 | `discard` deletes a branch it could not check | Holds | `discard_refuses_when_the_base_branch_is_gone_even_with_the_branch_named`, `discard_passes_a_branch_only_on_a_merge_it_could_read` |
| 14 | `init` pushes, creates or switches a branch, runs GSD, or asks | Holds | Observed with a `git` that logs its arguments and stdin closed: no `push`, `branch`, `switch` or `checkout`; only `refs/heads/develop` moved |

### Required Artifacts

`verify.artifacts` passes for all 18 plans (exit 0). The files with new behaviour:

| Artifact | Expected | Status | Details |
|---|---|---|---|
| `crates/devflow-cli/src/init.rs` | The `init` verb | VERIFIED | 2215 lines, called from `Command::Init` |
| `crates/devflow-cli/src/setup.rs` | Checks shared by `start`, `doctor` and `init` | VERIFIED | 2345 lines, used by `commands.rs`, `preflight.rs` and `init.rs` |
| `crates/devflow-core/src/git.rs` | `Revision`, `measure_start`, `feature_start_at` | VERIFIED | Six production callers of `measure_start` |
| `crates/devflow-cli/src/wait.rs` | `WaitKind` and the JSON form | VERIFIED | Printed by the `Wait` arm |
| `crates/devflow-cli/src/pipeline_outcomes.rs` | The approve clause and its short form | VERIFIED | Used by the Validate and Code gates, and now by the reopened one |
| `crates/devflow-cli/tests/init_e2e.rs`, `base_revision_e2e.rs`, `bare_revision_scan.rs` | New test files | VERIFIED | All run here |

### Key Link Verification

The `verify.key-links` query reports all of them as "Target not referenced in source". It looks for the target's path as
text, which Rust code does not contain, so the source and the behaviour were used instead.

| From | To | Via | Status |
|---|---|---|---|
| `commands.rs` `start_reserved` | `git.rs`, `state.rs` | `resolve_local_branch` once, then `base_fork_commit`, both forks and every check | WIRED |
| `agent_result.rs`, `monitor.rs`, `review.rs`, `orphan_check.rs`, `pipeline_outcomes.rs`, `pipeline_launch.rs` | `git.rs` | `measure_start` with the recorded fork commit | WIRED |
| `main.rs` | `init.rs`, `wait.rs`, `preflight.rs` | `Init`, `Wait { json }`, `Start { base }` | WIRED |
| `commands.rs` `start`, `doctor` | `setup.rs` | `is_work_tree`, `base_config`, `setup_findings`, `branch_from_origin` | WIRED |
| `init.rs` | `setup.rs`, `commands.rs` | The checks of `doctor`; the live-run check | WIRED |
| `pipeline_gate.rs`, `code_gaps.rs` | `gates.rs`, `pipeline_outcomes.rs` | `open_registered_with_approve_clause`, `approve_short_form` | WIRED |
| `commands.rs`, `run_ownership.rs` | `git.rs` | `local_branch_exists` is asked before any count | WIRED |
| `preflight.rs` | `worktree.rs` | `base_checkout` reads `worktree::list` | WIRED |
| Tests of plans 16 and 18 | Both `src` trees; `common/mod.rs` | The scan walks both; the helpers are called in all three files | WIRED |
| `quickstart.md` | `main.rs` | The commands shown exist; `doc_check` passes | WIRED |

### Data-Flow Trace (Level 4)

| Artifact | Data | Source | Status |
|---|---|---|---|
| `doctor` setup section | `setup_findings` | Git reads of the base's committed tree | FLOWING |
| `wait --json` | `WaitOutcome` | State file, gate file, event log, runner lock. The stage of a finish, an abort and a failed resume now also comes from its event | FLOWING |
| Gate text and `wait` short form | `approve_clause` | The evidence read when the gate opens, stored in the gate file | FLOWING |

### Behavioral Spot-Checks

| Behavior | Command | Result | Status |
|---|---|---|---|
| Release build, `main`-only project | `init`, `git switch -c develop main`, `init`, `doctor`, `start --mode auto --dry-run` | Refused, set up, five passes, accepted | PASS |
| Clone with `develop` only at origin | `init`, `doctor`, `start` | All name `git branch develop refs/remotes/origin/develop`; nothing changed | PASS |
| Tag named like the base, on another commit | `start --base <name>`, both ways round | The branch was read each time | PASS |
| `init` under a failing hook | `init`, remove the hook, `init` | Not committed and said so, then set up | PASS |
| Public API of `devflow-core` | `cargo semver-checks` against `origin/develop`, minor | 208 passed, no update required | PASS |

### Probe Execution

No plan declares a probe, and the repository has no `probe-*.sh`.

### Requirements Coverage

The requirement ids of this phase are GitHub issues. None has a row in REQUIREMENTS.md, which also maps nothing to
Phase 56, so there are no orphans. Every id is claimed by a plan. All nine issues are still open, as expected before
the merge.

| Issue | Plans | Status | Evidence |
|---|---|---|---|
| #261 | 11, 12, 14, 15, 17, 18 | SATISFIED | G1 |
| #423 part 1 | 02, 17 | SATISFIED | G3. Part 2 (`--through`) is Phase 57, so the issue must stay open |
| #186 | 01, 05, 06, 07, 08, 09, 10, 17 | SATISFIED | G2; rows 05 to 10 |
| #207 | 01, 05, 07, 08, 09, 16, 17 | SATISFIED | 01.2, 07.4, 09.1, 16.1 to 16.4 |
| #541 | 04, 13, 17 | SATISFIED | G4; 04.1 to 04.10, 13.1 |
| #459 | 13, 17 | SATISFIED | 13.3; G4 |
| #479 | 03, 17 | SATISFIED | 03.4, 03.5 |
| #478 | 03, 17 | SATISFIED | 03.1 to 03.3 |
| #556 | 03, 17 | SATISFIED | Duplicate of #478, same evidence |

### Decision Coverage

All trackable CONTEXT.md decisions are honored by shipped artifacts (34 of 34).

### Test Quality Audit

| Test file | Issue | Skipped | Circular | Assertion level | Verdict |
|---|---|---|---|---|---|
| `init_e2e.rs`, `init::tests`, `setup::tests` | #261 | 0 | No | Behavioral, with before and after snapshots | Good, but the `devflow.toml` advice is only tested with `develop` as the base, so WR-83 passes it |
| `start_refusals_e2e.rs`, `base_revision_e2e.rs` | #186, #207 | 0 | No | Behavioral, real starts | Good; no test looks at tags after the fetch (WR-85) |
| `bare_revision_scan.rs` | #207 | 0 | No | Value, with planted controls | Good; blind spots in its header and #656 |
| `wait_e2e.rs`, `wait::tests` | #423 | 0 | No | Value and types | Good |
| `pipeline_outcomes::tests`, `supervisor_e2e.rs` | #541, #459 | 0 | No, wording by hand | Behavioral, across processes | Good |
| `cleanup_rules_e2e.rs`, `discard_debris_e2e.rs` | #186 | 0 | No | Behavioral | Good |

The phase adds no `#[ignore]`. The plans name 194 tests by full path; 193 pass and the other was replaced in `f8819d5`
by `a_branch_with_commits_is_kept_when_a_tag_shares_its_name`, which passes. The assertions the review fixes changed are
new command forms, the added `stage` key and the amended D-02. **Disabled tests on requirements:** 0. **Circular
patterns:** 0. **Insufficient assertions:** 0.

### Anti-Patterns Found

No `TBD`, `FIXME`, `XXX`, `TODO` or stub was added. The five Warnings of `56-REVIEW.md` were all reproduced here with the
build of this commit.

| Finding | Reproduced here | Bears on | Severity and why |
|---|---|---|---|
| WR-83: "move `devflow.toml` out" also moves away the name of the base | Yes. After the printed steps, `start --dry-run` passes against `develop` instead of `trunk`, without a note | 09.2, 12.3, G2 | Warning, and the most serious: the run would fork from the wrong branch. The command itself works, and `doctor` names the base it falls back to. It takes a base other than `develop` set in an ignored `devflow.toml`, plus a new commit at origin that starts to track one without `base_branch` |
| WR-84: `init` names `git merge refs/heads/main` where it cannot help | Yes. "Already up to date", then the same refusal | 14.3, 15.1 | Warning. The refusal is right and changes nothing. The advice fails only when `develop` deleted the planning files |
| WR-85: `start` creates origin's tags locally | Yes. A clone with no tag had `v9` after a refused start; a fetch in the old form made none, a plain `git fetch origin` does | None | Warning. A new side effect that nothing announces, and the comment above `base_ref_currency` in `preflight.rs` denies it. D-14 keeps tags out of every answer |
| WR-86: `init` and `doctor` compare with a symbolic `origin/<base>` | Yes. Both name a merge that would bring in an unpushed local branch | 12.3 | Warning. It takes a tracking ref that someone made symbolic by hand; the disagreement is outside the cases 12.3 names |
| WR-87: "fetch the branch first" does not help in a `--single-branch` clone | Yes. The same refusal after `git fetch origin there` | None | Warning. The refusal is right, the way on is incomplete |
| IN-90: a doc comment sits on the wrong test | Yes, read | None | Info |
| `start` prints `git rm --cached <path>` with the path unquoted (`commands.rs` 751) | Yes, with `.gsd/a b` | 03.8 | Warning, not from this phase. `doctor` and `init` name the directory instead |

**Why none is a blocker.** In each case the main path of the goal works, nothing is deleted, and the wrong part is advice
or a side effect in a setup that is not the usual one. The strictest reading of 12.3 ("every repair works") would count
WR-83 and WR-86 against it. This verifier reads the row with the cases it lists. All six are still `open` in
`56-REVIEW-DISPOSITION.md` and need a decision (fix now, or an issue) before the merge.

**Not checked here.** `scripts/check-in-container.sh` was not run; the push runs it. The other findings in #656 were not
reproduced. The host-only service tests are among the 61 skipped. No run was launched by hand: the real starts are those
of the tests.

### Human Verification Required

None. The one manual-only check of `56-VALIDATION.md`, a release build on a `main`-only project, was repeated here at this
commit from a scratch install root, and every step gave the expected result. The operator's own `~/.cargo/bin/devflow` is
still `766562f`, which has no `init`; reinstalling it does not decide whether the goal is met.

### Gaps Summary

No gaps. The four parts of the goal work when run, not only in tests. Six review findings are open and are listed above.

---

_Verified: 2026-12-29T19:12:05Z_
_Verifier: Claude (gsd-verifier)_
