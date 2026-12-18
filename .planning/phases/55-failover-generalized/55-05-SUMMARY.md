---
phase: 55-failover-generalized
plan: 05
subsystem: failover
tags: [rust, toml, serde, failover, rotation, config]

requires:
  - phase: 55-failover-generalized
    provides: "55-01: FallbackSource::FlagOrConfig(Vec), validate_fallback_rotation, RotationSource, print_rotation_notice_to"
provides:
  - "config::fallback_agents(project_root) -> Result<Vec<AgentKind>, String> (pub, additive)"
  - "config::OLD_FALLBACK_KEY_REFUSAL (pub const, additive): one-line rename refusal for the old fallback_agent key"
  - "start resolves the rotation from the repeated flag or the fallback_agents key, always reading the key"
  - "key note naming fallback_agents and every member; config refusals prefixed devflow.toml's fallback_agents (member)"
affects: [55-12]

actuals:
  tokens: 7527
  tasks: 2
  commits: 4
plan_head_before: 977ed4f1a87ec083b22f1549fecc80447458565d
plan_head_after: 99fc900018939da12843135ea36c59ed55dd5559

tech-stack:
  added: []
  patterns:
    - "Old-key refusal: check the parsed toml::Table for the retired key before try_into, so an ignored unknown key cannot drop a configured value silently"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/config.rs
    - crates/devflow-cli/src/commands.rs
    - crates/devflow-cli/src/preflight.rs
    - crates/devflow-cli/src/main.rs
    - crates/devflow-cli/tests/fallback_agent_config.rs

key-decisions:
  - "A key-supplied duplicate is refused as devflow.toml's fallback_agents lists <member> twice, so the refusal names the key, not only the rotation"
  - "The config refusal's override hint reads remove <member> from fallback_agents in devflow.toml, since the old key it named is now refused"

patterns-established:
  - "A retired devflow.toml key is refused by name with a one-line rename message, never ignored"

requirements-completed: [FAIL-01]

coverage:
  - id: D1
    description: "devflow.toml's fallback_agents list resolves in order (case-insensitive members); a bad member, a non-list value or an unparseable file is refused; an unreadable file warns and reads no rotation"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/config.rs#config::tests::fallback_agents_key_resolves_and_the_old_key_is_refused"
        status: pass
      - kind: unit
        ref: "crates/devflow-core/src/config.rs#config::tests::an_unreadable_devflow_toml_reads_no_fallback_agents"
        status: pass
    human_judgment: false
  - id: D2
    description: "The old single-value fallback_agent key refuses start with the one-line rename message and writes no state"
    requirement: FAIL-01
    verification:
      - kind: integration
        ref: "crates/devflow-cli/tests/fallback_agent_config.rs#the_old_fallback_agent_key_refuses_start_with_the_rename_message"
        status: pass
    human_judgment: false
  - id: D3
    description: "A key-only start arms the rotation in the key's order, prints the rotation notice and a note naming fallback_agents and every member, and persists the rotation"
    requirement: FAIL-01
    verification:
      - kind: integration
        ref: "crates/devflow-cli/tests/fallback_agent_config.rs#config_key_alone_arms_the_rotation_in_order_and_names_its_source"
        status: pass
      - kind: integration
        ref: "crates/devflow-cli/tests/fallback_agent_config.rs#config_key_alone_is_persisted_in_the_run_state"
        status: pass
      - kind: unit
        ref: "crates/devflow-cli/src/commands.rs#commands::tests::a_fallback_dry_run_keeps_its_notices_on_stdout"
        status: pass
    human_judgment: false
  - id: D4
    description: "A non-empty flag list wins over the key without naming the key's members; a broken key still refuses start when the flag is given"
    requirement: FAIL-01
    verification:
      - kind: integration
        ref: "crates/devflow-cli/tests/fallback_agent_config.rs#fallback_flag_wins_over_the_config_key"
        status: pass
      - kind: integration
        ref: "crates/devflow-cli/tests/fallback_agent_config.rs#a_valid_flag_does_not_mask_an_invalid_config_key"
        status: pass
    human_judgment: false
  - id: D5
    description: "A key-supplied duplicate or self member is refused naming fallback_agents and the member"
    requirement: FAIL-01
    verification:
      - kind: integration
        ref: "crates/devflow-cli/tests/fallback_agent_config.rs#a_config_key_listing_an_agent_twice_is_refused_naming_the_key"
        status: pass
      - kind: integration
        ref: "crates/devflow-cli/tests/fallback_agent_config.rs#config_key_equal_to_the_agent_refuses_start_and_names_the_key"
        status: pass
    human_judgment: false

duration: 14min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 05: The fallback_agents config key Summary

**`devflow.toml`'s `fallback_agents = ["codex", "pi"]` now sets the rotation in that order when no `--fallback-agent` flag is given. The old single-value `fallback_agent` key refuses `start` with a one-line rename message instead of being silently ignored. Key-supplied refusals and the source note name `fallback_agents`.**

## Performance

- **Duration:** 14 min
- **Started:** 2026-12-16T01:13:02Z
- **Completed:** 2026-12-16T01:27:04Z
- **Tasks:** 2
- **Files modified:** 5

## Accomplishments

- `config::fallback_agents` reads the list key in order through `AgentKind::from_str`, so it accepts the same spellings as the flag. It refuses:
  - a member that names no agent, or a value that is not a list, naming `fallback_agents` and `devflow.toml`
  - an unparseable file, with the generic `devflow.toml: <error>` that does not blame the key
  - a file that still carries `fallback_agent`, with `OLD_FALLBACK_KEY_REFUSAL`

  An unreadable file warns, naming `fallback_agents`, and reads no rotation. No environment variable is read.
- `start` calls `config::fallback_agents` unconditionally. A non-empty flag list wins (`RotationSource::Flag`); otherwise the key's list is used (`RotationSource::Config`). Both are validated before `dry_run`. `config::fallback_agent(` is no longer called anywhere in the CLI.
- A key-only rotation prints `note: fallback rotation codex, pi set by devflow.toml (fallback_agents) — pass --fallback-agent to choose another` after 55-01's rotation notice.
- Key-supplied refusals read `devflow.toml's fallback_agents (<member>) is refused: ...`. A duplicate reads `devflow.toml's fallback_agents lists <member> twice; ...`.

## Task Commits

1. **Task 1: the `fallback_agents` key, and the old key refused with a rename message**: `d974370` (test, RED), `4e54bf2` (feat, GREEN)
2. **Task 2: start resolves the rotation from the flag or the key**: `6180aab` (test, RED), `99fc900` (feat, GREEN)

**Plan metadata:** recorded in the docs commit that carries this SUMMARY.

## TDD Gate Compliance

RED evidence was captured as nextest JUnit (a `--config-file` copy of `.config/nextest.toml` with a `red` profile that has a junit path). Each record was classified by `gsd_run check tdd-red-evidence`. Records are under `.gsd/tdd-evidence/55-05/`, which git ignores.

- **Task 1 RED.** The RED commit carries a stub `fallback_agents_to` returning `Ok(vec![])`, so the failures are assertions, not compile errors. Both targets returned RED_EVIDENCE_OK:
  - `fallback_agents_key_resolves_and_the_old_key_is_refused` failed on "the list resolves in the order written" (`Ok([])` vs `Ok([Codex, Pi])`).
  - `an_unreadable_devflow_toml_reads_no_fallback_agents` failed on "the operator must be told no rotation was read" (empty sink).

  Both are the planned assertions, failing for the intended reason. GREEN replaced the stub.
- **Task 2 RED.** No stub was needed, because `config::fallback_agents` already existed and `start` still read the old key. Four targets returned RED_EVIDENCE_OK:
  - `the_old_fallback_agent_key_refuses_start_with_the_rename_message`: the dry run succeeded, because the old key was read, not refused.
  - `config_key_alone_arms_the_rotation_in_order_and_names_its_source`: no rotation notice, because the list key was ignored.
  - `a_config_key_listing_an_agent_twice_is_refused_naming_the_key`: start stopped at the missing `claude` binary without naming `fallback_agents`, because the key was ignored.
  - `commands::tests::a_fallback_dry_run_keeps_its_notices_on_stdout`: the rotation notice was not on stdout.

  Each failure is the planned assertion. In the same RED run, eight updated tests failed. Three passed:
  - `fallback_flag_wins_over_the_config_key`: a characterization at RED, because the old code ignored the list key, so `pi` could never appear.
  - `no_flag_and_no_key_arms_no_fallback` and `a_missing_fallback_binary_from_flag_names_the_fallback_flag`: the change does not affect them.
- Every `test(55-05)` commit precedes its `feat(55-05)` commit.

## Files Created/Modified

- `crates/devflow-core/src/config.rs`: `FallbackAgentsKey`, `OLD_FALLBACK_KEY_REFUSAL`, `fallback_agents`, `fallback_agents_to`, two tests. `fallback_agent` and `FallbackAgentKey` are left in place for plan 55-12 to deprecate.
- `crates/devflow-cli/src/commands.rs`: `start` reads `config::fallback_agents`; the key note lists every member. `a_fallback_dry_run_keeps_its_notices_on_stdout` was moved to the list key and the new note.
- `crates/devflow-cli/src/preflight.rs`: the config refusal prefix and override hint name `fallback_agents`; the key duplicate message names the key.
- `crates/devflow-cli/src/main.rs`: the `--fallback-agent` help line names `fallback_agents`. This is outside the plan's files; see Deviations.
- `crates/devflow-cli/tests/fallback_agent_config.rs`: every key-writing test moved to `fallback_agents`, with the new note and prefix. Three new tests were added. The only `fallback_agent = ` line left is in the old-key test.

## Verification

- Task 1 `<automated>` chain (two named tests, `--no-tests=fail`): exit 0, each `1 passed`.
- Task 2 `<automated>` chain (six named tests, `--no-tests=fail`): exit 0, each `1 passed`.
- Semver gate before Task 1's GREEN commit (`git fetch origin develop` first, `origin/develop` at f673135). `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` exited 0 with `Checked [   0.194s] 208 checks: 208 pass, 71 skip` and `Summary no semver update required`.
- Plan `<verification>`:
  - `cargo nextest run -p devflow-core --lib`: 1496 passed, 0 skipped. This includes `doc_check` and `no_environment_variable_selects_the_fallback_agent`.
  - `cargo nextest run -p devflow --bin devflow`: 1136 passed, 3 skipped. The skipped tests are pre-existing ignored entries.
  - `cargo nextest run -p devflow --test fallback_agent_config`: 14 passed, 1 skipped. The skipped test is the pre-existing ignored `common` harness entry.
  - `scripts/check.sh clippy`: OK.
- Acceptance greps:
  - `commands.rs` contains one `config::fallback_agents(` and no `config::fallback_agent(`.
  - Outside `mod tests`, it has one `set by devflow.toml (fallback_agents)` and no `(fallback_agent)`.
  - `preflight.rs` contains `devflow.toml's fallback_agents (`.
  - `fallback_agent = ` appears only in the old-key test (line 308).
- Not run: the full `scripts/check.sh all` and the container parity check. The full workspace suite and the other integration test binaries (`failover_e2e`, `wait_e2e`) were not rerun either; neither writes a devflow.toml fallback key (grep).

## Decisions Made

- The key-supplied duplicate message now names `fallback_agents`. The plan's new test requires the refusal to name the key, and 55-01's text said only "fallback rotation".
- The override hint in the config refusal changed from `remove fallback_agent from devflow.toml` to `remove <member> from fallback_agents in devflow.toml`, because the old wording sends the operator to a key that is now refused. `config_key_equal_to_the_agent_refuses_start_and_names_the_key` pins the new hint.
- The new rotation test runs a real launch, not a dry run, so it can read back the persisted `fallback_agents == [codex, pi]`, as the plan's behavior asks. A dry run persists nothing.
- I did not add the old key as a case to `a_valid_flag_does_not_mask_an_invalid_config_key`. The acceptance criterion allows a `fallback_agent = ` line only in the old-key test.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 1 - Bug] `--fallback-agent` help text named the refused key**
- **Found during:** Task 2
- **Issue:** `main.rs:136` said the flag "Replaces the `fallback_agent` key in `devflow.toml`". After this plan, that key refuses `start`, so `devflow start --help` would point operators at a key that no longer works.
- **Fix:** One word: `fallback_agents`.
- **Files modified:** crates/devflow-cli/src/main.rs (not in the plan's `files_modified`)
- **Verification:** bin suite 1136 passed; clippy OK
- **Committed in:** 99fc900

**2. [Rule 1 - Bug] Config refusal hint named the retired key**
- **Found during:** Task 2
- **Issue:** The plan changed only the prefix. The refusal's tail, `remove fallback_agent from devflow.toml`, would still name the retired key.
- **Fix:** The tail now reads `remove <member> from fallback_agents in devflow.toml`, and the test asserts it.
- **Files modified:** crates/devflow-cli/src/preflight.rs, crates/devflow-cli/tests/fallback_agent_config.rs
- **Committed in:** 6180aab (test), 99fc900 (code)

---

**Total deviations:** 2 auto-fixed (2 Rule 1)
**Impact on plan:** Both keep operator-facing text consistent with the renamed key. No scope creep.

## Issues Encountered

None.

## User Setup Required

None. No external service configuration is required.

## Next Phase Readiness

- Plan 55-12 can deprecate `config::fallback_agent`, `FallbackAgentKey` and the state scalars. No CLI code calls `config::fallback_agent` any more; only its own tests in `config.rs` and the `a_valid_config_writes_no_warning` control use it.
- The docs still show `fallback_agent = "antigravity"`: `docs/guides/configuration.md:10`, plus the OPERATIONS/README rows. A project that copies that example will now be refused at `start` with the rename message. Plan 55-12 owns those docs and their doc_check fragments.

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED

- All four task commits (`d974370`, `4e54bf2`, `6180aab`, `99fc900`) are ancestors of HEAD. All five modified files exist.
