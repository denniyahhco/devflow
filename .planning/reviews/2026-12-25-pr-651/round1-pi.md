## Outcome

No must-fix defect found. The remaining agents (Claude, Codex, pi, Antigravity) keep their previous behavior; the probe move is mechanical; the two rewired seccomp tests still discriminate a missing guard; and no deleted test covered shared behavior without a surviving equivalent. The remaining findings are documentation/comment inaccuracies, plus one pre-existing unbounded pi capability probe that the new `probe.rs` module doc now claims is covered.

I did not build or run tests (per instruction); everything below is from reading the diff and surrounding source. `archive/opencode-hermes` could not be verified because the snapshot has no `.git` metadata.

## Findings

### 1. should-fix — `DEPENDENCIES.md:27-30` (with `README.md:190`, `DEPENDENCIES.md:43-52`, `scripts/install.sh:100-102`)

What is wrong: The PR replaces OpenCode with Pi in README/quickstart/index, and `README.md:190` now says "Agents (Claude Code, Codex, Pi) must be installed separately. See `DEPENDENCIES.md` for the full matrix." But `DEPENDENCIES.md`'s optional-agents table lists only Claude Code and Codex, and its sample `devflow doctor` output has no `pi` row. `scripts/install.sh` likewise checks only `gh`, `claude` and `codex` after removing OpenCode. Pi has no install command documented anywhere (checked with grep).

Concrete scenario: an operator reading README's supported-agent table looks up how to install Pi in `DEPENDENCIES.md` ("the full matrix") and finds no Pi row; the installer also never warns that Pi is missing even though `devflow doctor` checks for it.

How checked: read `README.md`, `DEPENDENCIES.md`, `scripts/install.sh`, `docs/guides/quickstart.md` and grep for Pi install guidance. The omission of Pi predates this PR, but the PR's edit to README makes the "full matrix" claim directly false.

### 2. minor — `crates/devflow-core/src/config.rs:488`

What is wrong: The doc comment on `FallbackAgentKey` still says the key accepts `any case, and open-code`. `FromStr for AgentKind` no longer accepts `open-code` (verified in `state.rs:665-671`, and `state.rs:780-782` now explicitly asserts `"open-code"` is rejected).

Concrete scenario: a reader of the public `fallback_agent`/`fallback_agents` docs writes `fallback_agents = ["open-code"]` and gets the unsupported-agent refusal even though the comment says that spelling is accepted.

How checked: read the comment and the `FromStr` implementation; grepped for remaining `open-code` references (this comment is the only non-test one).

### 3. minor — `crates/devflow-core/src/agents/mod.rs:690-694`

What is wrong: The comment on `every_driver_declares_its_ask_registration` still says "claude and codex register the server; the other four refuse". Now there are four drivers total, pi also registers the server, and only Antigravity refuses (the body of the test reflects this: `matches!(kind, AgentKind::Claude | AgentKind::Codex | AgentKind::Pi)`). The "other four" phrasing is also left over from the six-driver era.

Concrete scenario: none in production; misleading test documentation for the next agent change.

How checked: read the test and compared with the three registering drivers.

### 4. minor — `crates/devflow-core/src/agents/probe.rs:1-3` and `crates/devflow-core/src/agents/pi.rs:227-238`

What is wrong: The new module doc says "The bounded probe subprocess every driver's `health` and capability check runs through". `PiDriver::capabilities()` still calls `std::process::Command::new("pi").args(["list", "--no-approve"]).output()` directly, with no `spawn_with_timeout` bound. This is pre-existing behavior, not a regression from the move (and pi's `health` is bounded via `super::probe::spawn_with_timeout`), but the new shared-module doc overstates the coverage: `devflow doctor`'s `pi_subagent_dispatch_check()` calls `capabilities()`, so that probe can still hang indefinitely despite the doc.

Concrete scenario: a `pi` stub or install whose `pi list --no-approve` hangs makes `devflow doctor` hang, while `probe.rs` claims every capability probe is bounded.

How checked: read `pi.rs:227-238`, `commands.rs:8882-8886` and `probe.rs:1-9`; confirmed `spawn_with_timeout` call sites with grep (`pi.rs:145` only, plus tests).

### 5. minor — `crates/devflow-core/src/agents/probe.rs:479-483, 537-539, 884-888`

What is wrong: Comments in the moved probe tests still describe `health()` and `capabilities()` as the callers running the stub. After the rewiring, the guard tests call `spawn_with_timeout` directly twice, and the only production caller is pi's `health()`; `capabilities()` no longer goes through `spawn_with_timeout` at all.

Concrete scenario: stale test documentation about what the fixture is protecting.

How checked: read the comments and the call sites in the current file.

### 6. minor — `docs/architecture/agent-model.md:22-38`

What is wrong: The Supported Agents table and Drivers list omit Antigravity and `antigravity.rs`, even though `ARCHITECTURE.md:60-66` (edited in this PR) now lists `Antigravity` as a supported `AgentKind` and `AntigravityDriver` as a driver, and `agents/antigravity.rs` exists. The omission predates the PR, but the PR edited the same table/list (removing OpenCode) and added Antigravity to the architecture summary.

Concrete scenario: a reader of `docs/architecture/agent-model.md` sees three drivers and no `antigravity.rs`, contradicting `ARCHITECTURE.md` and `agents/mod.rs:driver_for`.

How checked: read both docs and the driver module.

### 7. minor — `OPERATIONS.md:139-141`

What is wrong: After changing the subject to singular `antigravity`, the next sentence still says "Their registrations are backlog 999.248". Only one agent remains with a missing registration.

Concrete scenario: none; wording only.

How checked: read the paragraph.

## Checked and found correct

- **`agent_result.rs` remaining-agent behavior.** `codex_owns_capture` still excludes Claude typed events and Antigravity `event:"init"` streams; the only removed exclusion was the OpenCode marker. `evaluate_layer1`'s remaining order is unchanged. A capture now judged differently must already have a Codex stream marker and no Claude/Antigravity marker; the change makes a Codex quota `turn.failed` count where a stray generic `{"type":"error","error":{"name":...}}` line used to divert it to the deleted parser. I found no remaining agent that emits the OpenCode marker, and no path where removing the parser makes a remaining agent's capture worse. The changelog line matches the code.
- **Probe helper behavior.** The `spawn_with_timeout`, `ProbeLeftLiveGroupMember`, `PROBE_TIMEOUT`, Linux seccomp guard, pipe readers, and kill paths are unchanged (only module/comment text and test labels changed in the rename hunk). `pi.rs` and `agents/mod.rs::health_probe_error` keep the same timeout/error type checks and messages; only the module path changed.
- **Rewired seccomp guard tests.** Both still fail if the guard is removed: for `setsid`, the escape succeeds and the probe hits the 5 s `PROBE_TIMEOUT` (> the 2 s assertion), and the status file is `0`/absent; for `setpgid`, Python publishes `"0"` and holds the pipes past the 2 s assertion, and the outer `child_status_checked` rejects `"0"`. They do now discard `spawn_with_timeout`'s return value, so they no longer assert the probe returns `Err` on a denied escape (the comment explains why an `Ok` can be legitimate), but the syscall-denial assertion — the thing the test is for — remains through the status file and elapsed-time bound.
- **Tests switched to Antigravity/pi.** `preflight`'s ask-registration refusal and fallback refusal tests, `commands.rs`'s auto-fallback refusal test, `ask_launch_e2e`'s unregistered-agent test, `start_refusals_e2e`'s unregistered-agent test, and `test_home_isolation`'s agent-program guard all still exercise the intended refusal/isolation and are not vacuous. `every_driver_health_returns_within_the_probe_bound` still runs the hung-probe assertion for the one remaining driver whose health probes its CLI (pi).
- **Deleted tests.** All deleted tests were OpenCode/Hermes-specific (parser/health/capability/doctor-enrollment/snapshots/fixtures). Shared behavior retains coverage: pi's hung-probe test, `health_probe_error` mapping test, the probe kill/containment tests, the Antigravity doctor-seam test, the pi subagent-dispatch mapping test, and the prompt conformance/snapshot tests now covering all four remaining drivers.
- **Old state/events/config naming removed agents.** `AgentKind` is `#[serde(rename_all = "lowercase")]` with no alias, so a state file naming `opencode`/`hermes` in `agent`, `fallback_agent`, `fallback_agents`, `fallback_spent` or `handoff_note` fails to deserialize; `start`/`resume` already refuse unloadable state naming `devflow discard`, and `discard` handles `Existing::Unloadable` without requiring a load (checked `commands.rs:2838-2908`). Event logs are read as `serde_json::Value` (`events.rs`) and are not deserialized into `AgentKind`, so old event logs remain readable. `devflow.toml`'s `fallback_agents` naming a removed agent now refuses `start` through the `AgentKind` parser.
- **Leftover name references.** Grep found no remaining production references to removed agent names or removed APIs. The remaining mentions are historical review-attribution comments, the `hermes_cron` removed-surface token in `doc_check.rs` (intentional historical check), ledger example text, and personal-artifact path guards (`.opencode` in `.gitignore`/hooks), none of which depends on the removed agents. The CLI parse error is updated to list `claude, codex, pi, or antigravity`.
