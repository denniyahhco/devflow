---
created: 2026-12-19T12:00:51.534Z
title: Review the CLI flag audit and decide findings 1-5
area: planning
severity: minor
files:
  - .planning/audits/2026-12-19-cli-flag-audit.md
  - crates/devflow-cli/src/main.rs:77-640
  - crates/devflow-cli/src/commands.rs:349
  - crates/devflow-cli/src/commands.rs:469
  - crates/devflow-cli/src/commands.rs:874
  - crates/devflow-cli/src/pipeline_launch.rs:858
  - crates/devflow-cli/src/pipeline_launch.rs:3756
  - crates/devflow-cli/src/pipeline_launch.rs:3770
  - crates/devflow-cli/src/preflight.rs:1275
---

## Problem

On 2026-12-19 the operator asked for an audit of devflow's CLI flags for logical inconsistencies, after noticing that
auto mode accepts `--no-auto-answer`. The audit found five, written up with evidence in
`.planning/audits/2026-12-19-cli-flag-audit.md`:

1. Auto mode accepts `--no-auto-answer`, and nothing ties "unattended" to who answers questions (the chain flag
   still lets the agent approve its own GSD checkpoints at Code).
2. `--until validate` is accepted with a note that it does nothing, while `--no-auto-answer` is refused where it
   would do nothing.
3. `resume` can change the agent and rotation, can turn auto-answer off but not on, and cannot change the mode
   (denniyahh/devflow#540) or set an `--until` cap.
4. `--no-worktree` with auto has no check behind its own "not recommended for unattended runs" warning.
5. Phase and project are a flag in some commands and positional in others; `gate signoff --stage` is required with
   one legal value; an empty `--text` means different things in `gate answer` and `ledger override`.

The operator had no time to decide on the day and asked to review these later with Claude. Nothing was changed and no
GitHub issue was filed. Findings 1 to 4 change how DevFlow operates and finding 5 changes the CLI surface, so each
needs the operator's word first (operator rule 2026-12-07).

Severity `minor` was set by Claude without asking ([auto]: the operator was short on time and the value is a
one-word edit): nothing here breaks a run, each is a surprise or an awkward step.

## Solution

Walk the audit's "Decisions wanted" list (six questions) with the operator. For each finding decided as a change,
file a GitHub issue (Priority, Estimate, Attribution) and name the phase or fix branch that takes it; finding 3's
auto-answer and cap gaps can go on #540 as a comment. The audit's untraced points should be checked before any issue
is filed: which checkpoint kinds skip `devflow_ask` under the chain flag, what a failing Validate does under
`--until validate`, and the empty `--text` handling. Re-read the cited lines first: Phase 55.1 is changing
`commands.rs` and `pipeline_launch.rs`, so line numbers will have moved.
