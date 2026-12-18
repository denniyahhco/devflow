---
phase: 55-failover-generalized
plan: 04
subsystem: agents
tags: [health-check, timeout, process-group, pi, hermes, opencode, failover]

requires:
  - phase: 43-opencode
    provides: "spawn_with_timeout bounded probe with process-group kill and hung-probe test harness"
provides:
  - "pub const HEALTH_CHECK_TIMED_OUT and pub fn health_check_timed_out (devflow-core agents)"
  - "bounded pi auth check and hermes --version health probes"
  - "guard test that every AgentKind's health returns within PROBE_TIMEOUT + 5 s"
affects: [55-08, failover, handoff, preflight]

actuals:
  tokens: 5006
  tasks: 2
  commits: 3
plan_head_before: 381eebd6181e1864a010999fa6516cf282c41d7f
plan_head_after: 6c2cbba7e3b33fbdfd2a9dcc20f9128f033ab032

tech-stack:
  added: []
  patterns:
    - "Every driver health probe runs through opencode::spawn_with_timeout; an expiry maps to a HEALTH_CHECK_TIMED_OUT-prefixed error through agents::health_probe_error"
    - "Shared #[cfg(test)] write_hanging_stub / hanging_stub_pid helpers in agents/mod.rs for hung-probe child tests"

key-files:
  created: []
  modified:
    - crates/devflow-core/src/agents/mod.rs
    - crates/devflow-core/src/agents/opencode.rs
    - crates/devflow-core/src/agents/pi.rs
    - crates/devflow-core/src/agents/hermes.rs

key-decisions:
  - "The timeout message is built in one private helper, agents::health_probe_error, shared by opencode, pi and hermes. It names only the command and the bound (T-55-09). Non-timeout spawn errors keep their pre-#287 text."
  - "pi and hermes probes set stdin to null, keeping what .output() gave them; spawn_with_timeout alone would inherit the caller's stdin"
  - "The GREEN commit says Refs #287, not Fixes, because plan 55-08 owns the CLI half (naming the refusal at a handoff and in the preflight)"

patterns-established:
  - "Health probe deadline: a new driver health that spawns a process must go through spawn_with_timeout, or every_driver_health_returns_within_the_probe_bound fails"

requirements-completed: [FAIL-01]

coverage:
  - id: D1
    description: "A hung pi auth check fails closed within the probe bound with a HEALTH_CHECK_TIMED_OUT error, and its sleep descendant is gone afterwards"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agents/pi.rs#agents::pi::tests::health_fails_closed_on_a_hung_probe"
        status: pass
    human_judgment: false
  - id: D2
    description: "A hung hermes --version fails closed within the probe bound with a HEALTH_CHECK_TIMED_OUT error, and its sleep descendant is gone afterwards"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agents/hermes.rs#agents::hermes::tests::health_fails_closed_on_a_hung_probe"
        status: pass
    human_judgment: false
  - id: D3
    description: "OpenCode's hung health probe error carries the HEALTH_CHECK_TIMED_OUT prefix"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agents/opencode.rs#agents::opencode::tests::health_fails_closed_on_a_hung_probe"
        status: pass
    human_judgment: false
  - id: D4
    description: "HEALTH_CHECK_TIMED_OUT and health_check_timed_out: a timeout is recognisable and a spawn failure is not"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agents/mod.rs#agents::tests::health_probe_error_names_a_timeout_and_keeps_spawn_errors"
        status: pass
    human_judgment: false
  - id: D5
    description: "Every AgentKind's driver health returns within PROBE_TIMEOUT + 5 s with a hanging stub of every agent program on PATH"
    requirement: FAIL-01
    verification:
      - kind: unit
        ref: "crates/devflow-core/src/agents/mod.rs#agents::tests::every_driver_health_returns_within_the_probe_bound"
        status: pass
    human_judgment: false

duration: 16min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 04: Bounded Driver Health Checks Summary

**pi's `pi auth check` and hermes's `hermes --version` health probes now run under opencode's process-group-killing `spawn_with_timeout` with the 5 s `PROBE_TIMEOUT`. An expired probe returns an error that starts with the new `pub const HEALTH_CHECK_TIMED_OUT` ("health check timed out"), which callers test with `pub fn health_check_timed_out`. A guard test requires every `AgentKind`'s `health` to return within the bound (#287, D-17 core half).**

## Performance

- **Duration:** 16 min
- **Started:** 2026-12-16T00:53:03Z
- **Completed:** 2026-12-16T01:09:00Z
- **Tasks:** 2
- **Files modified:** 4

## Accomplishments

- A hung pi or hermes health check returns `Err("health check timed out: `<command>` did not finish within 5s")` in about 5 s. Before, it waited on the stub's 60 s `sleep` (RED: pi returned an unrelated "no provider credential resolves" error after 60 s, and hermes returned `Ok` after 60 s).
- The probe's `sleep` descendant is gone after each timed-out check: each hung-probe test waits until `agent_running(pid)` is false.
- OpenCode's timeout error now carries the same prefix. Its other errors are unchanged.
- `every_driver_health_returns_within_the_probe_bound` puts a 60 s hanging stub of every driver's launch program (`claude`, `codex`, `opencode`, `pi`, `agy`, `hermes`) on `PATH`. Each `AgentKind` is covered through an exhaustive match with no wildcard arm. It passed in 15.08 s, three bounded probes at 5 s each.

## Task Commits

1. **Task 1: pi and hermes health run under the bounded probe, with a named timeout**: `d4675a9` (test, RED), `2614645` (fix, GREEN)
2. **Task 2: every driver's health returns within the bound**: `6c2cbba` (test, guard plus failing control)

**Plan metadata:** recorded in the docs commit that adds this SUMMARY

## TDD Evidence

RED evidence is nextest JUnit from a `red` profile (a copy of `.config/nextest.toml` at `/tmp/gsd-exec-55/55-04/nextest-red.toml`). Each record was classified with `gsd_run check tdd-red-evidence` and got `RED_EVIDENCE_OK` / `target_test_failed`. The records are `.gsd/tdd-evidence/55-04/task1-red-{pi,hermes,opencode}.json`, which git ignores.

- **Task 1 RED** (exit 100, 3 failed, 4 passed):
  - `agents::pi::tests::health_fails_closed_on_a_hung_probe` failed at 60.1 s on the prefix assertion (pi.rs:406). The error was `no provider credential resolves for provider `google` …`, with no timeout prefix.
  - `agents::hermes::tests::health_fails_closed_on_a_hung_probe` failed at 60.1 s on `expect_err` (hermes.rs:258): `health` returned `Ok` once the stub's sleep finished.
  - `agents::opencode::tests::health_fails_closed_on_a_hung_probe` failed at 5.2 s on the prefix assertion. The error was `could not run `opencode providers list`: probe did not exit within 5s`.
  - The four controls passed at RED: `hermes::tests::health_accepts_a_working_hermes`, `hermes::tests::health_rejects_a_failing_hermes`, `pi::tests::preflight_invokes_pi_auth_check_and_accepts_ready` and `pi::tests::preflight_reports_credentialless_when_auth_check_says_not_ready`.
  - Semantic assessment: each target ran and failed on its planned assertion for the intended reason. The probe was unbounded (pi and hermes) or its timeout was unnamed (opencode). None of the failures came from compile, load or fixture errors.
- **Task 1 GREEN:** all 101 `agents::` tests passed. The plan's three named verify commands each showed `1 passed` (pi 5.06 s, hermes 5.06 s, opencode 5.04 s).
- **Task 2:** no production change was expected, and the guard passed on first run, because Task 1 had already bounded every spawning `health`. Failing control: hermes `health` was put back on `cmd.output()`. The guard then failed at 70.1 s with `Hermes health (`hermes`) must return within 10s, took 60.013380979s`. The file was restored from a copy (`git diff` empty), and the guard passed again in 15.07 s.

## Semver Gate

`cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` was run after `git fetch origin develop`, before the RED commit (which adds the `pub` constant) and again before the GREEN commit (which adds the `pub fn`). Both runs exited 0:

```
     Checked [   0.208s] 208 checks: 208 pass, 71 skip
     Summary no semver update required
```

## Files Created/Modified

- `crates/devflow-core/src/agents/mod.rs`: `HEALTH_CHECK_TIMED_OUT` and `health_check_timed_out`, plus the private `health_probe_error` helper (timeout → prefixed message naming the command and the bound; anything else → `could not run `<command>`: <error>`). Also the `#[cfg(test)]` helpers `write_hanging_stub` and `hanging_stub_pid`, the predicate unit test and the every-driver guard test.
- `crates/devflow-core/src/agents/opencode.rs`: `PROBE_TIMEOUT` and `spawn_with_timeout` widened to `pub(super)` (not moved). `health` maps errors through `health_probe_error`, and the hung-probe test asserts the prefix.
- `crates/devflow-core/src/agents/pi.rs`: `health` builds the same `pi auth check --json --provider <p> --no-refresh` command with stdin null and runs it under `spawn_with_timeout`. `classify_auth_check` is unchanged. Adds the hung-probe test.
- `crates/devflow-core/src/agents/hermes.rs`: `health` runs `hermes --version` (stdin null) under `spawn_with_timeout`, with success and failure handling unchanged. Adds the hung-probe test and two controls (working and failing binary).

## Decisions Made

- One shared message builder (`agents::health_probe_error`) instead of three inline `format!`s, so the three drivers cannot drift on the prefix. It is private, so the `pub` surface grows only by the constant and the predicate.
- pi and hermes now pass stdin null explicitly. `Command::output()` gave them a null stdin, while `spawn_with_timeout` (which calls `spawn()`) would inherit the supervisor's stdin. OpenCode's probe is unchanged.
- The GREEN commit references `Refs #287` rather than `Fixes #287`. Plan 55-08 owns naming the refusal at a handoff and in the preflight, so the issue should stay open.

## Deviations from Plan

### Auto-fixed Issues

**1. [Rule 2 - Missing critical] Explicit null stdin for the pi and hermes probes**
- **Found during:** Task 1 (GREEN)
- **Issue:** Swapping `.output()` for `spawn_with_timeout` would have switched these probes' stdin from null to inherited. A probe that reads stdin could then block on the supervisor's terminal until the deadline.
- **Fix:** `.stdin(std::process::Stdio::null())` on both commands.
- **Files modified:** crates/devflow-core/src/agents/pi.rs, crates/devflow-core/src/agents/hermes.rs
- **Verification:** the existing pi health tests and the new hermes controls pass.
- **Committed in:** `2614645`

**2. [Rule 2 - Missing controls] Added hermes healthy/failing health controls**
- **Found during:** Task 1 (RED)
- **Issue:** The plan's behavior block names "the existing … hermes health tests for a healthy and an unhealthy stub" as controls, but hermes.rs had no `health` tests.
- **Fix:** Added `health_accepts_a_working_hermes` and `health_rejects_a_failing_hermes`. The failing control also asserts that its error is not a timeout.
- **Files modified:** crates/devflow-core/src/agents/hermes.rs
- **Verification:** both pass at RED and at GREEN.
- **Committed in:** `d4675a9`

**3. [Scope note] `PROBE_TIMEOUT` visibility widened in the RED commit**
- **Found during:** Task 1 (RED)
- **Issue:** The RED tests assert the `PROBE_TIMEOUT + 5 s` bound and the `HEALTH_CHECK_TIMED_OUT` prefix, so both must exist for the tests to compile. A compile failure is not valid RED evidence.
- **Fix:** The RED commit carries the constant and the `pub(super)` on `PROBE_TIMEOUT`. Neither changes behavior. The bounded probes, `spawn_with_timeout`'s visibility and the predicate came in GREEN.
- **Committed in:** `d4675a9`

---

**Total deviations:** 2 auto-fixed (Rule 2), plus 1 scope note
**Impact on plan:** None changes the planned behavior or the `pub` surface.

## Issues Encountered

- The first GREEN commit was refused by `bash-command-guard.py` because #287 had no `## Attribution` section. Attribution was posted on the issue (https://github.com/denniyahhco/devflow/issues/287#issuecomment-7755288400): pi's unbounded probe came from `0e2e9cd` / `2002578` (Phase 36/37, whose comment already said `.output()` has no timeout), hermes's from `6b67cb1` (Phase 42). The missed safeguard was that only OpenCode got the bounded probe (`823cc58`, Phase 43 WR-02), and no rule or test required it for every driver. The commit then went through. Its message was amended once before any push, from `Fixes #287` to `Refs #287`.
- Out of scope, filed as #572: pi's `pi list --no-approve` and hermes's `hermes tools list` `capabilities()` probes still use `.output()` with no deadline. The only non-test caller found is `devflow doctor`. Priority low, estimate about 1 hour.

## Verification

- `cargo nextest run -p devflow-core --lib --no-tests=fail --retries 0`: 1494 tests run, 1494 passed.
- `scripts/check.sh clippy`: `==> check.sh: clippy OK`.
- Extra check: `cargo nextest run -p devflow --bin devflow -E 'test(/preflight|health|hand_off|doctor/)'`: 113 passed.
- `cargo fmt -p devflow-core -- --check`: clean.
- No new `DEVFLOW_*` env read and no `Command` variant, so `doc_check` is not affected.

## User Setup Required

None. No external service configuration is required.

## Next Phase Readiness

- Plan 55-08 can name a timed-out health check at a handoff and in the start/resume preflight with `devflow_core::agents::health_check_timed_out(&reason)` or the `HEALTH_CHECK_TIMED_OUT` prefix.
- No blockers.

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED

- Commits found on HEAD: d4675a9, 2614645, 6c2cbba.
- Files found: the four agents/*.rs files and this SUMMARY.
- evaluation-scope (commits-only) reports 4 commits for 55-04 on this branch.
