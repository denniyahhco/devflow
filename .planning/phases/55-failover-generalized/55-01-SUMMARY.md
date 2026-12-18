---
phase: 55-failover-generalized
plan: 01
subsystem: failover
tags: [rust, clap, serde, failover, rotation, resume, status]

requires:
  - phase: 51
    provides: single-hop Code-only fallback (fallback_agent, fallback_consumed, hand_off_agent, agent_handoff)
provides:
  - State.fallback_agents and State.fallback_spent (pub, serde default, devflow-core)
  - next_rotation_member: the first unused rotation member, no stage term
  - repeatable --fallback-agent on start and resume
  - validate_fallback_rotation and RotationSource (duplicate and self refusal before per-member checks)
  - print_rotation_notice_to (replaces print_fallback_notice_to)
  - hand_off_agent rearm as Option<Vec<AgentKind>>, applied before the target is removed, in one commit
  - rotation_line for status; the far rate-limit gate names the last spent agent
affects: [55-05, 55-06, 55-08, 55-10, 55-11, 55-12]

actuals:
  tokens: 27756
  tasks: 3
  commits: 6
plan_head_before: bdce81d1e249b4d6364c794498806f2ba1a1658a
plan_head_after: 37436fd24b50305b194b969637adc3f5af3c6b57

tech-stack:
  added: []
  patterns:
    - "Rotation hop: one commit sets the agent, replaces the rotation on a re-arm, then removes the target for every reason"
    - "Resume re-arm written once: rearm_written set when a handoff commit carried it"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/state.rs
    - crates/devflow-cli/src/main.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/preflight.rs
    - crates/devflow-cli/src/pipeline_launch.rs
    - crates/devflow-cli/src/pipeline_outcomes.rs
    - crates/devflow-cli/tests/failover_e2e.rs
    - crates/devflow-cli/tests/fallback_agent_config.rs
    - crates/devflow-cli/tests/wait_e2e.rs

key-decisions:
  - "start prints the rotation notice only for a non-empty rotation; the none-left line appears when a resume's re-arm ends empty after its handoff removed the only member"
  - "validate_fallback_rotation reports a self member through the existing per-member check, which returns the run's-own-agent text before any binary or health check"
  - "other_agent_for_resume never names an unused rotation member, only a spent one"

patterns-established:
  - "Every handoff reason gets the target removal from fallback_agents without code of its own"

requirements-completed: [FAIL-01]

coverage:
  - id: D1
    description: "A denial at Plan with rotation [codex, pi] hands the run to codex and relaunches Plan; the commit pops codex and spends claude"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_denial_at_plan_hands_off_to_the_next_rotation_member"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::the_next_rotation_member_is_selected_at_every_stage"
        status: pass
    human_judgment: false
  - id: D2
    description: "Phase 51 controls: the single-hop e2e passes as a rotation of one; no rotation waits at the gate"
    requirement: FAIL-01
    verification:
      - kind: e2e
        ref: "crates/devflow-cli/tests/failover_e2e.rs#a_rate_limited_claude_run_hands_off_to_codex_and_completes_code"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/failover_e2e.rs#a_rate_limited_claude_run_without_a_fallback_waits_at_a_gate"
        status: pass
    human_judgment: false
  - id: D3
    description: "State persists the rotation and spent list under their own keys; older states load with both empty"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/state.rs#state::tests::rotation_fields_round_trip_and_tolerate_states_predating_them"
        status: pass
      - kind: integration
        ref: "crates/devflow-cli/tests/fallback_agent_config.rs#config_key_alone_is_persisted_in_the_run_state"
        status: pass
    human_judgment: false
  - id: D4
    description: "Repeatable --fallback-agent on start and resume, order kept"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/main.rs#tests::start_accepts_a_repeated_fallback_agent_flag"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/main.rs#tests::resume_accepts_a_repeated_fallback_agent_flag"
        status: pass
    human_judgment: false
  - id: D5
    description: "start and resume refuse a duplicate or self member before any write; resume replaces the unused rotation in one write, and --agent onto an unused member hands off and drops it"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::a_rotation_listing_an_agent_twice_is_refused_naming_it"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_fallback_agents_replace_the_unused_rotation"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::resume_agent_onto_an_unused_rotation_member_drops_it"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_resume_handoff_and_its_rotation_rearm_land_in_one_commit"
        status: pass
    human_judgment: false
  - id: D6
    description: "One rotation notice line on start and resume, read from the state after the last write"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/preflight.rs#preflight::tests::the_rotation_notice_names_the_members_in_order_or_none_left"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::start_persists_the_fallback_agent_in_the_run_state"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::a_fallback_dry_run_keeps_its_notices_on_stdout"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/wait_e2e.rs#a_resume_with_a_fallback_agent_prints_its_notice_on_stderr"
        status: pass
    human_judgment: false
  - id: D7
    description: "status shows the rotation on one line; the far gate names the last spent agent; an old-scalar state has no rotation"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::status_shows_the_unused_and_spent_rotation"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_outcomes.rs#pipeline_outcomes::tests::the_far_gate_names_the_last_spent_agent"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/pipeline_launch.rs#pipeline_launch::tests::a_state_with_only_the_old_scalar_fallback_has_no_rotation"
        status: pass
      - kind: e2e
        ref: "crates/devflow-cli/tests/failover_e2e.rs#a_far_rate_limit_gate_routes_to_another_agent_by_stop_then_resume"
        status: pass
    human_judgment: false

duration: 29min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 01: Fallback rotation walked at every stage Summary

**The scalar, Code-only fallback is now an ordered rotation (`fallback_agents`, `fallback_spent`). A rate limit at any stage hands the run to the next unused member in one commit. `resume` replaces the rotation and hands off along it, and `status` shows the rotation on one line.**

## Performance

- **Duration:** 29 min
- **Started:** 2026-12-15T23:34:39Z
- **Completed:** 2026-12-16T00:04:20Z
- **Tasks:** 3 (tracer + 2)
- **Files modified:** 9

## Accomplishments

- A denial at Plan with `--fallback-agent codex --fallback-agent pi` hands the run to codex and relaunches Plan. The handoff commit pops codex and records claude as spent (D-02, D-05, D-07).
- `next_rotation_member` replaces `failover_target` and has no stage term. Every handoff commit removes its target from the rotation, whatever the reason.
- `start` and `resume` take a repeatable `--fallback-agent`. `validate_fallback_rotation` refuses a member listed twice or equal to the run's agent before any per-member check.
- `resume --fallback-agent` replaces the unused rotation in the commit that carries any handoff. The final commit writes it only when no handoff did (`rearm_written`, #299). `resume --agent X` onto an unused member hands off and drops X (Q4).
- `print_rotation_notice_to` writes one line, built from the state after the command's last write.
- `status` shows `rotation: unused ...; spent ...` or `rotation: none`. The far rate-limit gate names the last spent agent. No CLI code reads `fallback_agent` or `fallback_consumed`; only the `config::fallback_agent(` call in `start` remains, which plan 55-05 replaces.

## Task Commits

1. **Task 1 (tracer): a denial at Plan hands off to the next rotation member**: `d84ae36` (test, RED), `9fa49e9` (feat, GREEN)
2. **Task 2: resume arms, replaces and hands off along the rotation; one notice**: `688d8d1` (test, RED), `92682bf` (feat, GREEN)
3. **Task 3: status, the gate's other agent and old states read the rotation only**: `c341d97` (test, RED), `37436fd` (feat, GREEN)

**Plan metadata:** recorded in the docs commit that carries this SUMMARY.

## TDD Gate Compliance

RED evidence was captured as nextest JUnit (`--config-file` copy of `.config/nextest.toml` plus a `red` profile with a junit path). Each record was classified by `gsd_run check tdd-red-evidence`.

- Task 1 RED: `a_denial_at_plan_hands_off_to_the_next_rotation_member` returned RED_EVIDENCE_OK. It failed on its first assertion: the run waited at the Plan gate because `failover_target` was Code-only. The planned behavior failed for the intended reason.
- Task 2 RED: six targets returned RED_EVIDENCE_OK, each failing on its planned assertion:
  - duplicate refusal: the stub returned Ok
  - notice: the stub wrote nothing
  - replace: the rotation stayed `[pi]`
  - one-commit re-arm: the handoff commit left `[]`
  - start notice and dry-run notice: the old line was printed
  
  Three tests passed at RED, as characterization tests:
  - `resume_accepts_a_repeated_fallback_agent_flag`: the clap field changed in the RED scaffold so the tests could compile.
  - `start_writes_no_stdout_line_before_its_follow`: the scan target was the stub.
  - `resume_agent_onto_an_unused_rotation_member_drops_it`: Task 1's reason-independent removal already dropped the member, and the old refusal read the scalar, which was unset.
- Task 3 RED: `status_shows_the_unused_and_spent_rotation` and `the_far_gate_names_the_last_spent_agent` returned RED_EVIDENCE_OK. `a_state_with_only_the_old_scalar_fallback_has_no_rotation` passed at RED, because Task 1 had already made the selector read only the rotation. Its failing control: a temporary selector that also read the scalar made the test fail with "the handler returned without opening the code gate". The control was reverted before the commit.
- To make RED compile in Rust, the RED commits carry minimal scaffolding: the new `State` fields (Task 1), stub `validate_fallback_rotation` / `print_rotation_notice_to` / `rotation_line` and the Vec signatures (Tasks 2 and 3). Each GREEN commit replaced the stubs. No stub remains (diff scan).
- Every RED `test(55-01)` commit precedes its GREEN `feat(55-01)` commit.

## Files Created/Modified

- `crates/devflow-core/src/state.rs`: `fallback_agents`, `fallback_spent` (serde default), init in `State::new`, round-trip test
- `crates/devflow-cli/src/main.rs`: repeatable `--fallback-agent` on `Start` and `Resume` (`fallback_agents: Vec<AgentKind>`), flag tests
- `crates/devflow-cli/src/commands.rs`: `FallbackSource::FlagOrConfig(Vec<AgentKind>)`, start resolution through `validate_fallback_rotation` and one notice, `rotation_line`, status tests
- `crates/devflow-cli/src/preflight.rs`: `RotationSource`, `validate_fallback_rotation`, `print_rotation_notice_to`; `print_fallback_notice_to` removed
- `crates/devflow-cli/src/pipeline_launch.rs`: `next_rotation_member`, rotation-aware `hand_off_agent`, resume re-arm/refusal/notice, test migration
- `crates/devflow-cli/src/pipeline_outcomes.rs`: `other_agent_for_resume` reads `fallback_spent`
- `crates/devflow-cli/tests/failover_e2e.rs`, `fallback_agent_config.rs`, `wait_e2e.rs`: asserts and notice text moved to the rotation

## Verification

- Per-task `<automated>` chains: Task 1 (8 tests), Task 2 (11), Task 3 (4) all exit 0, one test per command with `--no-tests=fail`. The Task 1 chain was rerun end to end as the tracer gate (auto chain active) and exited 0 before expansion.
- Plan `<verification>`:
  - `cargo nextest run -p devflow --bin devflow`: 1136 passed, 3 skipped. The skipped tests are pre-existing ignored harness and evidence entries.
  - `failover_e2e`: 15 passed.
  - `fallback_agent_config`: 11 passed.
  - `wait_e2e`: 21 passed.
  - `cargo nextest run -p devflow-core --lib`: 1475 passed, including `doc_check` and `no_environment_variable_selects_the_fallback_agent`.
  - `scripts/check.sh clippy`: OK.
- Semver gate before Task 1's commit: `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` exited 0 with `Checked [   0.102s] 208 checks: 208 pass, 71 skip` and "no semver update required".
- Acceptance greps:
  - No `fn failover_target(` or `fn print_fallback_notice_to(` remains.
  - No `takes over the Code stage once` under `crates/`.
  - No `is this run's saved unused fallback` outside `mod tests`.
  - No `\.fallback_agent\b` or `.fallback_consumed` in the four named files.
- Not run: `cargo machete` and `cargo deny`, because no dependency changed; also the container parity check and the full `scripts/check.sh all`.

## Decisions Made

- The `start` notice is printed only for a non-empty rotation. The old code printed nothing without a fallback, and an unconditional line would change every start's output. The `none left` form appears when a resume's re-arm ends empty.
- In the failover_e2e single-hop test, the first state assert now checks the post-hop state (`[]`, `[claude]`). The `--until code` follow returns after the hop, so "start persisted `[codex]`" cannot be observed there. The hop and its event prove that `start` persisted the rotation.
- In the one-commit re-arm test, the after-handoff hook clears the rotation on disk. The final commit not restoring it is the observable proof of `rearm_written`. This stands in for plan 55-11's later write.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 3 - Blocking] Task 1 e2e assert at line 693 could not hold as written**
- **Found during:** Task 1
- **Issue:** The assert reads the state after the `--until code` follow returns, which is after the hop. The rotation of one is already popped there.
- **Fix:** It asserts the post-hop pair (`fallback_agents == []`, `fallback_spent == [claude]`), and line 739 keeps the full post-hop check.
- **Files modified:** crates/devflow-cli/tests/failover_e2e.rs
- **Committed in:** 9fa49e9

**2. [Rule 3 - Blocking] Resume tests broken by Task 2 were migrated in Task 2, not Task 3**
- **Found during:** Task 2
- **Issue:** `save_stopped_code_run` and the four resume re-arm tests (lines 6795-7075) pin the scalar re-arm that Task 2 replaces.
- **Fix:** They now use the rotation in Task 2's RED commit, with a ready-pi child helper (`parent_of_a_claude_codex_and_pi_child`) for the replace test.
- **Files modified:** crates/devflow-cli/src/pipeline_launch.rs
- **Committed in:** 688d8d1

---

**Total deviations:** 2 auto-fixed (2 blocking)
**Impact on plan:** Both keep the plan's intent and the "update the tests your change breaks" rule. No scope creep.

## Issues Encountered

- Between Task 1 and Task 3, the pipeline_launch tests that drove failover through the scalar fallback would have waited at a gate. The plan scopes their migration to Task 3, so the full bin suite was green only at the end of the plan (verified: 1136 passed).

## User Setup Required

None. No external service configuration is required.

## Next Phase Readiness

- Plan 55-05 can replace `config::fallback_agent` with the list key and change the `note:` line. `RotationSource::Config` and the `from_config` path are ready for it.
- Plans 55-06, 55-08, 55-10 and 55-11 can rely on the following: `hand_off_agent` removes its target for every reason, `fallback_spent` records rate-limit hops, and resume's final commit never rewrites a re-arm that a handoff commit carried.
- The docs (README, OPERATIONS, guides) still describe the single Code-only fallback. They are not in this plan's files; plan 55-12 or the docs plan should update them.

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED

- All six task commits are ancestors of HEAD; all nine modified files exist.
