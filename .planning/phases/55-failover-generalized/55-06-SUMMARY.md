---
phase: 55-failover-generalized
plan: 06
subsystem: failover
tags: [rust, serde, failover, handoff, prompt]

requires:
  - phase: 55-01
    provides: hand_off_agent's single rotation commit, HandoffReason, the after_failover_commit hold point
provides:
  - devflow_core::prompt::HandoffCause (RateLimited, Utilization, CanaryRefused, OperatorResume), non_exhaustive, snake_case serde
  - devflow_core::prompt::handoff_block(from, cause) and HANDOFF_KEEP_UNCOMMITTED_WORK
  - devflow_core::state::HandoffNote { from, cause } with HandoffNote::new, and State.handoff_note (skipped when None)
  - HandoffReason::cause (pipeline_launch.rs, private)
  - the handoff commit writes the note; every launch appends the block last; leaving the stage clears it
affects: [55-08, 55-10, 55-11]

actuals:
  tokens: 7947
  tasks: 2
  commits: 4
plan_head_before: d9db818a8225895b0180ec62febbfc44c35448c3
plan_head_after: 90abce38590c2b0d29f8b44cc20996e881308bef

tech-stack:
  added: []
  patterns:
    - "Prompt text from persisted types only: the state holds enums and the block is rendered at every launch, never stored as text"
    - "Handoff note lifetime is the stage: cleared beside every relaunch_note clear, kept across same-stage relaunches"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/prompt.rs
    - crates/devflow-core/src/state.rs
    - crates/devflow-cli/src/pipeline_launch.rs
    - crates/devflow-cli/src/pipeline_gate.rs

key-decisions:
  - "The restart control simulates the after_failover_commit hold: it calls hand_off_agent and record_runner_stop, then resume, because test_hold fires only inside a runner and no fixture drives a rate-limited runner with a codex fallback to that hold"
  - "a_first_launch_carries_no_handoff_block carries a positive control in the same test (a noted launch ends with the block, after the override block), so the absence can fail and T-55-13's order is asserted"
  - "The block for OperatorResume does not name the previous agent as the cause's subject, but the opening sentence still names it as the agent taken over from"

patterns-established:
  - "A new pub State field written by a handoff must be accounted for in resume_with_agent_preserves_every_state_field_except_agent"

requirements-completed: [FAIL-03]

coverage:
  - id: D1
    description: "handoff_block names the agent taken over from, the cause's reason and HANDOFF_KEEP_UNCOMMITTED_WORK for every cause, with no slash command, built from the two enums only"
    requirement: FAIL-03
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/prompt.rs#prompt::tests::the_handoff_block_names_the_agent_the_reason_and_the_uncommitted_work"
        status: pass
    human_judgment: false
  - id: D2
    description: "State.handoff_note is absent by default and writes no key; a note round-trips as {from, cause} with snake_case cause"
    requirement: FAIL-03
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/state.rs#state::tests::the_handoff_note_round_trips_and_is_absent_by_default"
        status: pass
    human_judgment: false
  - id: D3
    description: "After a rate-limit hop claude to codex at Code, the relaunched prompt ends with the block and the handoff commit holds the note; the gaps-only replay is followed by the block"
    requirement: FAIL-03
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_handoff_relaunch_prompt_carries_the_handoff_block"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_code_failover_during_a_gaps_only_pass_replays_gaps_only"
        status: pass
    human_judgment: false
  - id: D4
    description: "A first launch carries none of the block's text; control: a launch with a note ends with the block, after the override block"
    requirement: FAIL-03
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_first_launch_carries_no_handoff_block"
        status: pass
    human_judgment: false
  - id: D5
    description: "A stop between the handoff commit and the relaunch, then a plain resume, launches the replacement with the block"
    requirement: FAIL-03
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_resume_after_the_handoff_commit_keeps_the_handoff_block"
        status: pass
    human_judgment: false
  - id: D6
    description: "resume --agent codex writes HandoffNote(claude, OperatorResume) in the handoff commit and the codex prompt ends with that block"
    requirement: FAIL-03
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_agent_carries_the_operator_resume_cause"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_with_agent_preserves_every_state_field_except_agent"
        status: pass
    human_judgment: false
  - id: D7
    description: "transition (enter_stage), the loop-back to Code, finish_run and the --until halt clear the note; control: a same-stage stop and resume keeps it"
    requirement: FAIL-03
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_gate.rs#pipeline_gate::tests::entering_the_next_stage_clears_the_handoff_note"
        status: pass
    human_judgment: false
  - id: D8
    description: "Each agent CLI treats the block as an instruction not to discard the inherited uncommitted work"
    requirement: FAIL-03
    verification: []
    human_judgment: true
    rationale: "The tests prove only that the text reaches the prompt verbatim; whether claude, codex, pi and the others obey it is not testable offline (plan assumption, left unresolved)"

duration: 19min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 06: Handoff block for the agent taking over Summary

**A handoff commit now records `HandoffNote {from, cause}`, and every launch at that stage ends with one agent-neutral block. The block names the agent being taken over from and why (quota denial, utilization threshold, refused canary, or `devflow resume --agent`), and says not to discard that agent's uncommitted work. The note survives a restart and is cleared when the run leaves the stage.**

## Performance

- **Duration:** 19 min
- **Started:** 2026-12-16T01:31:49Z
- **Completed:** 2026-12-16T01:51:02Z
- **Tasks:** 2
- **Files modified:** 4

## Accomplishments

- `prompt::handoff_block(from, cause)` builds the block from `AgentKind` and `HandoffCause` alone. No capture, note or event text reaches it (T-55-12). The block contains `HANDOFF_KEEP_UNCOMMITTED_WORK` verbatim.
- `State.handoff_note: Option<HandoffNote>` is written in `hand_off_agent`'s single commit. `HandoffReason::cause` maps `RateLimited` to `RateLimited` and `ResumeAgent` to `OperatorResume`. `Utilization` and `CanaryRefused` are defined here so plans 55-11 and 55-10 can write them.
- `prepare_stage_launch` appends the block after the operator-override block, as the last part of the prompt (T-55-13). It reads the persisted note, so a resume after the handoff commit still carries the block.
- `pipeline_gate.rs` clears the note at the four `relaunch_note` sites: `apply_boundary_halt` (the `--until` and pause halts), `enter_stage`, `finish_run` and `prepare_loop_back_to_code`. A same-stage relaunch keeps it.

## Task Commits

1. **Task 1: the handoff block and the persisted note type (core)**: `83849a6` (test, RED), `f5feec4` (feat, GREEN)
2. **Task 2: the handoff commit writes the note; every launch renders it; leaving the stage clears it**: `4f2d422` (test, RED), `90abce3` (feat, GREEN)

**Plan metadata:** recorded in the docs commit that carries this SUMMARY.

## TDD Gate Compliance

RED evidence is nextest JUnit, written by a `--config-file` copy of `.config/nextest.toml` with a `red` profile. Each record was classified by `gsd_run check tdd-red-evidence`. The records are under `.gsd/tdd-evidence/55-06/` (ignored).

- Task 1 RED, both `RED_EVIDENCE_OK`:
  - `the_handoff_block_names_the_agent_the_reason_and_the_uncommitted_work` failed on `the keep-uncommitted-work sentence must say something`, because the scaffold constant was empty.
  - `the_handoff_note_round_trips_and_is_absent_by_default` failed on `no handoff means no key`. The scaffold field had no `skip_serializing_if`, so a new state wrote `"handoff_note":null`.
- Task 2 RED, all five `RED_EVIDENCE_OK`, each on its planned assertion:
  - relaunch: no argv element ended with the block.
  - first launch: the absence held, as a characterization, and the in-test control failed (`control: a launch with a handoff note ends with the block`).
  - restart: codex's argv had no element ending with the block.
  - resume `--agent`: the handoff commit left `handoff_note` `None`.
  - lifecycle: `plan -> code` kept `Some(HandoffNote { from: Claude, cause: RateLimited })`.
- To make RED compile, Task 1's RED commit carries scaffolding: `HandoffCause`, an empty constant, a stub `handoff_block`, `HandoffNote`, and the field without `skip_serializing_if`. `f5feec4` replaced all of it. Task 2 needed no scaffolding.
- Gate check: each `test(55-06)` commit precedes its `feat(55-06)` commit. No REFACTOR commit was needed.

## Updated Test: the old expectation failed first

Before the gaps-only test was updated, it was run against its unchanged expectation with Task 2's implementation in place. It failed at its first positive assertion, because the bare rendering is no longer an argv element:

```
panicked at crates/devflow-cli/src/pipeline_launch.rs:10152:9:
the fallback receives the gaps-only pass in Codex's own rendering: ["-a", "never", "exec", ...]
```

It now uses `with_block = |p| format!("{p}\n\n{block}")`, with `block` = `handoff_block(Claude, RateLimited)`. Both positive asserts expect the block-appended renderings. Both negative asserts compare against the block-appended form of the other rendering, so each negative still tells gaps-only and plain apart.

## Files Created/Modified

- `crates/devflow-core/src/prompt.rs`: `HandoffCause`, `HANDOFF_KEEP_UNCOMMITTED_WORK`, `handoff_block`, and the block test
- `crates/devflow-core/src/state.rs`: `HandoffNote` with `new`, `State.handoff_note` (serde default, skipped when `None`), init in `State::new`, and the round-trip test
- `crates/devflow-cli/src/pipeline_launch.rs`: `HandoffReason::cause`, the note in `hand_off_agent`'s commit, the block appended in `prepare_stage_launch`, four new tests, and two updated tests
- `crates/devflow-cli/src/pipeline_gate.rs`: `handoff_note = None` at four sites, plus the lifecycle test

## Verification

- Task 1 `<automated>`: both named tests passed (`1 passed` each, `--no-tests=fail`, gated with `pipefail`).
- Task 2 `<automated>`: all seven named tests passed, one per command, each `1 passed`.
- Semver gate before Task 1's GREEN commit: `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` (with `origin/develop` fetched, at f673135) exited 0. Output: `Checked [   0.209s] 208 checks: 208 pass, 71 skip` and `Summary no semver update required`.
- Plan `<verification>`:
  - `cargo nextest run -p devflow-core --lib`: 1498 passed.
  - `cargo nextest run -p devflow --bin devflow --no-fail-fast`: 1141 passed, 3 skipped. The 3 skipped tests are pre-existing ignored entries.
  - `scripts/check.sh clippy`: OK.
- Also run, because prompts after a handoff changed: `failover_e2e` and `fallback_agent_config`, 29 passed and 2 skipped.
- Acceptance greps:
  - `prompt.rs` holds the three pub items; `state.rs` holds `pub struct HandoffNote` and `pub handoff_note: Option<HandoffNote>`.
  - `prompt::handoff_block(note.from, note.cause)` (line 206) follows `prompt::override_block(` (line 196) in `prepare_stage_launch`.
  - `pipeline_gate.rs` has four `handoff_note = None` sites.
- Not run: `scripts/check.sh all`, the container parity check, `cargo machete` and `cargo deny`. No dependency changed. `doc_check` ran inside the core lib suite. This plan adds no environment-variable read and no `Command` variant.

## Decisions Made

- The restart control simulates the hold rather than holding a runner (see Deviation 2).
- The first-launch test carries a positive control, so its absence assertion can fail. The control also asserts that the block follows the override block.
- The `OperatorResume` reason reads "the operator moved the run with devflow resume --agent". The opening sentence still names the agent taken over from.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] `resume_with_agent_preserves_every_state_field_except_agent` broke on the new note**
- **Found during:** Task 2, in the full bin suite
- **Issue:** The test compares the whole state before and after `resume --agent codex`, and expects only `agent` and `launch_id` to change. The handoff commit now also writes `handoff_note`, which is the intended change. The plan's list of tests this change breaks covered argv-recording tests only.
- **Fix:** The test removes `handoff_note` from the after-state and asserts it equals `{"from":"claude","cause":"operator_resume"}`. It then compares the rest as before.
- **Files modified:** crates/devflow-cli/src/pipeline_launch.rs
- **Verification:** the full bin suite passed (1141 passed).
- **Committed in:** 90abce3

**2. [Rule 3 - Blocking] The restart test simulates the `after_failover_commit` hold**
- **Found during:** Task 2, while designing the test
- **Issue:** The plan says to hold at `after_failover_commit`, stop, and resume. `test_hold` fires only inside a runner that holds a stop token. The one existing harness (`run_runner_stop_child_with`) runs a claude-only PATH, writes its own state with no rotation, and resumes nothing. Driving a rate-limited runner with a codex fallback to that hold, then resuming in a second hermetic child, would need a new multi-process fixture.
- **Fix:** `a_resume_after_the_handoff_commit_keeps_the_handoff_block` calls `hand_off_agent(.., RateLimited, ..)`, which is the exact commit `fail_over_on_rate_limit` makes before the hold. It then calls `crate::stop_record::record_runner_stop`, the stop a runner records when its token fires, and asserts that codex was never launched. Finally it runs a plain `resume` and asserts that codex's recorded argv ends with the block.
- **Not established:** that a real runner SIGTERMed at that hold reaches the same on-disk state. By reading its source, `record_runner_stop` writes only `stopped` and `stop_reason`.
- **Files modified:** crates/devflow-cli/src/pipeline_launch.rs
- **Committed in:** 4f2d422

---

**Total deviations:** 2 auto-fixed (2 blocking)
**Impact on plan:** Both keep the plan's intent. Deviation 2 tests the restart property through the same functions but not through a live runner. No scope creep.

## Issues Encountered

- My first full bin suite run stopped at the first failure (Deviation 1), after 713 of 1141 tests. A `--no-fail-fast` rerun after the fix passed in full.

## User Setup Required

None. No external service configuration is required.

## Next Phase Readiness

- Plans 55-10 and 55-11 can call `hand_off_agent` with a reason that maps to `CanaryRefused` or `Utilization`. Each needs a `HandoffReason` variant and an arm in `HandoffReason::cause`; the block rendering and its lifecycle are already in place.
- Plan 55-08 no longer needs to update `a_code_failover_during_a_gaps_only_pass_replays_gaps_only`, because this plan did.
- Unverified: whether each agent CLI follows the block's instruction not to discard the work (D8, human judgment).

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED

- All four task commits (83849a6, f5feec4, 4f2d422, 90abce3) are ancestors of HEAD, and all four modified files exist.
