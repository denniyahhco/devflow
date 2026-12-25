## Outcome

I found no behavioural defect in the two changed test assertions. The setsid `Ok` assertion is sound on a correct build, and the setpgid assertion is neither too loose nor too strict for the fixture. I did find stale/contradictory comments left in `probe.rs`, plus a documentation inconsistency in `docs/architecture/agent-model.md`.

## Assertions

### `setsid`: `Ok` on both calls — no defect

`crates/devflow-core/src/agents/probe.rs:983-990`; stub at lines 458-475.

Trace on a correct Linux x86-64 build:

1. The stub shell is the probe leader. `setsid sleep 60 &` forks a child; the seccomp filter returns `EPERM` for `setsid(2)`, so the utility exits non-zero before exec'ing `sleep`.
2. The shell runs `wait "$child"`, so it only continues after that denied child has terminated and been reaped. It then publishes status (via `.tmp` + `mv`) and exits.
3. `spawn_with_timeout` observes the leader with `waitid(... WNOWAIT)`, scans `/proc` for a non-zombie process in the leader's group (`linux_group_has_live_member`), finds none, kills the already-empty group (`ESRCH` is handled as `Ok(false)`), reaps the leader, drains the pipes, and returns `Ok(Output)`.

There is no lingering child to race with, so the assertion does not depend on scheduling luck. On the second call the setsid stub does not remove the stale status file, but it never reads that file either; it overwrites it via `.tmp`/`mv` after its own `wait`. So the second call is fine.

The only ways this new assertion can fail on a correct build are machine-level: `spawn()` itself failing under resource exhaustion, or a call exceeding the 5 s `PROBE_TIMEOUT`. In the latter case the pre-existing `< 2s` assertion at line 991 would already fail; under heavy load two calls can exceed 2 s even when both return `Ok`. That timing risk pre-dates this commit.

### `setpgid`: `Ok` or `ProbeLeftLiveGroupMember` — not too loose or too strict

`crates/devflow-core/src/agents/probe.rs:1038-1049`; stub at lines 487-505.

The Python child publishes its `setpgid` errno atomically, then raises and exits; the shell busy-waits only on the status file and then exits without waiting for Python. Therefore, when the leader has exited:

- if Python is still live in the leader's group, `spawn_with_timeout` kills the group and returns `Err(io::Error::other(ProbeLeftLiveGroupMember))`;
- if Python has already exited or is a zombie, the live-member scan returns false and the probe drains the pipes and returns `Ok`.

Both are correct outcomes, so accepting both is right, not too strict.

It is also not too loose: a guard regression makes `setpgid` succeed, so Python publishes `"0"` and sleeps 60 s in its new group. That yields `TimedOut` / misses the `< 2s` bound and fails the outer `child_status_checked` at lines 1072-1086, which requires a non-zero errno. The `rm -f` at the top of the stub also prevents a stale status from the first call being read on the second. I checked `ProbeLeftLiveGroupMember` construction and the `health_probe_error` wrapping path; this test calls `spawn_with_timeout` directly, so the `is::<ProbeLeftLiveGroupMember>()` check matches the actual error type.

## Findings

### 1. should-fix — `probe.rs` test comments still claim a capability probe runs through `spawn_with_timeout`

`crates/devflow-core/src/agents/probe.rs:983`, `1038`; and the unchanged doc comment at `975`.

The corrected lines say “as a driver's health probe and its capability probe each ran it”, and line 975 says “as a driver's health and capability probes run it”. Against the source, no current driver's capability probe calls `spawn_with_timeout`: `PiDriver::capabilities` calls `pi_subagent_dispatch_available()`, which uses unbounded `std::process::Command::new("pi").args(["list", "--no-approve"]).output()` (`crates/devflow-core/src/agents/pi.rs:228-241`). `PiDriver::health` is the only production caller (`pi.rs:145`). This also directly contradicts the new module doc at `probe.rs:3-4`, which says Pi's capability probe does not run through it yet.

Scenario: a maintainer reads the test rationale and assumes capability probes are bounded by this guard and that the second call models a live capability caller; neither is true today. The past tense “ran” does not name any removed agent, so it does not resolve the contradiction.

Checked by reading `pi.rs`, grepping `spawn_with_timeout`/`PROBE_TIMEOUT` across both crates, and inspecting the moved OpenCode diff in `FULL-PR.diff`.

### 2. minor — other `probe.rs` docs still describe bounding `capabilities()`

`crates/devflow-core/src/agents/probe.rs:6-9` and `269-286`.

`PROBE_TIMEOUT` is described as the bound on a “`health`/`capabilities` probe subprocess”, and `spawn_with_timeout` says an escaped pipe holder fails closed “rather than hanging `health()` or `capabilities()`”, with a rationale specifically about `capabilities()`. Since the OpenCode removal, Pi's capability probe bypasses this helper entirely and is unbounded. Likewise “Every driver's `health` probe runs through here” is broader than the code: only `PiDriver` overrides `health`; the other drivers inherit the trait's no-op default (`agents/mod.rs:199-201`).

Scenario: a reader concludes a hung `pi list` capability probe is bounded here; it is not. Checked by reading `pi.rs:228-241` and `agents/mod.rs`. No runtime impact; comment-only.

### 3. minor — `probe.rs:886-887` says “drivers' `health()` call sites”, singular in fact

The production `PROBE_TIMEOUT` constant is currently used by one driver's health path (`PiDriver::health`, `pi.rs:145`). The plural is harmless but slightly overstates coverage; the test comment can say “the Pi health probe” or “the driver `health()` call site”. Checked with `rg PROBE_TIMEOUT`.

### 4. minor — `docs/architecture/agent-model.md` lists four agents under “Supported Agents” while line 3 says three

`docs/architecture/agent-model.md:3` versus `22-29`.

The commit adds the Antigravity row, and the row itself is accurate (`agy`, `AgentKind::Antigravity`, parser accepts `antigravity`, launch refused until `devflow_ask` registration — checked `state.rs:618-677`, `agents/antigravity.rs`, `agents/mod.rs` ask declarations). But the intro still says “supports three agents today (Claude Code, Codex, Pi)” while the table now has four rows under “Supported Agents”. This is consistent with `ARCHITECTURE.md:63-67` (which lists Antigravity as an accepted `AgentKind`) only if the intro is read as “three launchable agents”. Consider adding a parenthetical to line 3 or separating Antigravity out; no behaviour issue.

## Other checks

- `scripts/install.sh:103`: correct shell and consistent with neighbours. `check_opt` takes three positional args, the URL is inside double quotes, `command -v "$cmd"` handles `pi`, and there is no expansion hazard in the hint. I did not run the script or shellcheck.
- `DEPENDENCIES.md:31`: Pi row is accurate and its URL matches the doctor install hint (`commands.rs:8643-8646`). The added `pi ✓` line at line 54 follows the file's existing illustrative style but not current `doctor` formatting (marks lead lines and installed rows include version; there is also a separate `pi subagent dispatch` row) — a pre-existing sample inaccuracy, not introduced by this commit.
- `config.rs:488`: “flag (any case)” is now true. `AgentKind::from_str` only lowercases and accepts `claude`, `codex`, `pi`, `antigravity`; no `open-code` alias remains (`state.rs:661-682`).
- `agents/mod.rs:692-694`: true; matches the assertions in `every_driver_declares_its_ask_registration` (`mod.rs:717-735`).
- `OPERATIONS.md:143`: “Its registration is backlog 999.248” is now singular and true for the code (only Antigravity lacks an ask registration); the backlog number itself is unverified.
- `probe.rs:483-484` and `538-540`: true — the setpgid stub removes the old status and waits for its own child's status; the guard test invokes the stub twice.

## Not verified

Per instructions I did not run builds, tests or shell commands against the runtime environment. I did not compile the new `is_err_and` / `Error::is` expressions, execute the shell/Python/`setsid` fixtures, or verify the external URL, issue numbers `#572`/`#584`, or backlog item `999.248`. Host behaviour of `/usr/bin/setsid` and `/usr/bin/python3` under the seccomp filter is reasoned from the scripts and standard util-linux/Python behaviour, not observed.
