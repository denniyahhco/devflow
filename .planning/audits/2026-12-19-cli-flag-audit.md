# CLI flag audit: logical inconsistencies between devflow flags

- Date: 2026-12-19
- Asked by: operator, after noticing that auto mode accepts `--no-auto-answer`
- Source read: `workspace/denniyahh` at cc728c6 (the installed binary is 4.0.0-alpha.4 built at 2c5a202; the commits
  since are docs only)
- Method: read the clap definitions (`crates/devflow-cli/src/main.rs:77-640`) and the handling of each flag in
  source. No combination was run. Line numbers are as of cc728c6.
- Status: **undecided.** Findings 1 to 4 change how DevFlow operates, so each needs the operator's word before any
  change (operator rule 2026-12-07). No GitHub issue was filed from this audit. Review reminder:
  `.planning/todos/pending/`.

## Background: what the mode changes

`Mode::should_gate` (`crates/devflow-core/src/mode.rs:234`) is false for every stage except Validate.

| | auto | supervise |
|---|---|---|
| Validate | Code and Validate loop on their own; a passing Validate finishes the run with no gate; a gate opens after 3 failures in a row or 10 in the phase | always opens a gate before the run finishes |
| Plan preflight | refuses when the phase has no CONTEXT.md on the base (`preflight.rs:798`) | not checked |
| Unattended-launch check (Plan and Code) | refuses on a failed condition (`preflight.rs:1301`); the run parks at a preflight gate | prints the same report, never refuses |
| GSD checkpoint auto-approval (chain flag) | on at Code only (`pipeline_launch.rs:858`) | forced off |
| Question gates (`devflow_ask`) | same in both modes | same |

With `--until plan` the two modes differ only in the two preflight checks. With `--until code` they also differ
in the chain flag. `--until validate` halts nothing (see finding 2). Not traced: what a failing Validate does under
`--until validate` (believed to loop back to Code as without the flag).

## Findings

### 1. Auto mode accepts `--no-auto-answer`, and nothing ties "unattended" to who answers questions

- `start` refuses `--no-auto-answer` only when `devflow.toml` does not enable auto-answer
  (`commands.rs:469`, `no_auto_answer_refusal` at `commands.rs:874`). The mode is not read. `resume
  --no-auto-answer` on an auto run is accepted the same way (`pipeline_launch.rs:3770`).
- The unattended-launch check has two conditions: the GSD config can hold the chain flag, and no plan declares a
  human-only checkpoint (`preflight.rs:1275`). Neither asks who will answer a question.
- In auto at Code, DevFlow turns GSD's chain flag on from stage and mode alone (`auto_chain_flag_eligible`,
  `pipeline_launch.rs:858`); `auto_answer_off` is not an input. So one run can promise that every question goes to
  the operator while the agent approves its own GSD checkpoints. Not traced: which checkpoint kinds skip
  `devflow_ask` under the chain flag.
- Same gap, wider: auto with auto-answer disabled in `devflow.toml`, or still calibrating (the case on 2026-12-19:
  "every question comes to you while calibration runs"). The help text calls auto unattended, yet every question
  waits for the operator (72 h by default) and `start` says nothing.
- Recommendation: refuse auto with `--no-auto-answer`; print a note at `start` when the mode is auto and
  auto-answer is off or calibrating.

### 2. Two flags that do nothing are treated in opposite ways

- `--until validate` is accepted with a note that it halts nothing (`UNTIL_VALIDATE_NOTICE`, `commands.rs:349`;
  printed at `commands.rs:1337`).
- `--no-auto-answer` is refused where it would change nothing, citing restrictive verbs (`commands.rs:871`).
- Recommendation: pick one rule. Restrictive verbs (operator 2026-11-11) points to refusing `--until validate`.

### 3. `resume` can change some of what `start` sets, not all

| Set at start | Changeable on resume |
|---|---|
| `--agent` | yes (`resume --agent`) |
| `--fallback-agent` | yes (replaces the unused rotation) |
| `--no-auto-answer` | one way: off only (`pipeline_launch.rs:3770` only ever sets it true) |
| `--mode` | no (denniyahh/devflow#540, open) |
| `--until` | no. A plain resume clears a cap that fired (`pipeline_launch.rs:3756`); the only substitute is `devflow pause` on a live run |
| `--no-worktree` | no (reasonable: the checkout is fixed once the run exists) |

- Seen live on 2026-12-19: phase 55.1 was started in auto and needed supervise for D-26's hand review. With no
  `--mode` on resume, the mode was changed by a hand edit of `.devflow/state-55.1.json`, operator-approved, recorded
  in `55.1-RUN-NOTES.md` (feature/phase-55.1, 29a4922).

### 4. `--no-worktree` with auto has no check behind its own warning

- The flag's help text says it is not recommended for unattended runs (`main.rs:108`). No refusal or note was found
  in the `start` path, and the unattended-launch check does not consider it. Evidence is a search for the flag in
  `commands.rs` and `pipeline_launch.rs`, not a run.

### 5. Argument shapes differ between commands

| Argument | Shape | Commands |
|---|---|---|
| Phase | `--phase` flag | start, resume, wait, logs (optional), discard, pause, stop |
| Phase | positional | history, ledger, ledger override, gate approve/reject/signoff/abort/answer/show |
| Phase | not accepted | status, gate list, cleanup, doctor |
| Project | positional | most commands, including gate list and gate show |
| Project | `--project` flag | gate approve/reject/signoff/abort/answer, ledger override, calibration approve |
| Project | `--root` plus positional | pause, stop |
| Project | `--root` only | gate sweep |

- `gate signoff` requires `--stage` although only `validate` is legal; the other gate verbs resolve the stage
  themselves.
- An empty `--text` is an answer in `gate answer` and refused in `ledger override` (from the help text; not
  traced).
- Hit twice in the 2026-12-19 session: `devflow status --phase 55.1` and `devflow gate list --phase 55.1` both
  fail with "unexpected argument '--phase'".

## Checked and consistent

- `pause` at Validate under supervise is refused with the reason (`commands.rs:6606`).
- `resume --reviews` is refused unless an `--until plan` cap halted the run; it keeps the cap.
- `--reviews` needs the phase's REVIEWS.md (on the base for `start`, in the run's checkout for `resume`).
- `logs --attempt` conflicts with `--follow`.
- A fallback agent equal to the run's agent, or listed twice, is refused.
- `--dry-run` runs the same flag refusals as a real start and names the checks it skips.

## Not covered

- State-field combinations inside `state-NN.json` (for example `stopped` with `gate_pending`); only CLI flags
  were audited.
- The hidden commands (`__runner`, `__ask`, `__auto-answer-score`).
- `devflow.toml` keys against flags, beyond `fallback_agents` and `[auto_answer] enabled`.

## Decisions wanted

1. Finding 1: refuse auto with `--no-auto-answer`? Note at start when auto runs without a working auto-answer?
2. Finding 2: refuse `--until validate`, or keep the note?
3. Finding 3: beyond #540, should resume be able to turn auto-answer back on, or set a cap?
4. Finding 4: refuse, note, or leave `--no-worktree` with auto?
5. Finding 5: one shape for phase and project across commands? This changes the CLI surface.
6. Which of these become GitHub issues, and which phase takes them.
