# External review of PR 663 (container check takes a turn in buildq)

Lanes: Codex (gpt-6.3-astra, medium) and Antigravity (gemini-4-neon-high, high) on 6b4e0bc (the PR's commit 08d5cd6 rebased onto develop); Codex again on e845594. 38ca772 applies round 2's two findings and was not reviewed again.

## Confirmed and fixed

- The older `check-in-container.sh fmt` tests reached the host's real `buildq` through the inherited PATH (both lanes; reproduced: two records with the worktree's path in the real queue log, none after the fix). e845594: the script checks BUILDQ=off itself and Stub::command sets it.
- The queue test passed with the change broken (both lanes). e845594 and 38ca772: `all`, no argument, BUILDQ=off, a passing and a failing docker run, exactly one docker run after the turn, a stub that refuses a second turn. Controls: five mutations of the script each fail the test.
- BUILDQ=off was left to buildq while the docs promised it (Antigravity). Fixed with the first item.
- Comment said a campaign holds the container for hours; each row does (Codex round 2). 38ca772.

## Left, filed as a follow-up issue

- The build turn is taken before the script's own flock: during a flake campaign a check holds the machine's turn idle for up to 15 minutes, then fails (both lanes, High). The PR description states the trade-off; the script comment now does too.
- Preconditions such as a stopped Docker are reported only after the wait for a turn (Antigravity, Low).
- Any non-empty DEVFLOW_CI_QUEUED counts as queued (both, Low/Medium).

## Not verified

- A live run of the script under the real buildq was refused by the command guard for direct runs; the pre-push check of this branch's push is the live run.

## Codex, round 1

### High — A queued check can monopolize the machine while waiting for a flake campaign

**`scripts/check-in-container.sh:31,248–253`**

> `exec buildq run -- bash "$0" "$@"`

> `LOCK_TIMEOUT_SECS="${DEVFLOW_CONTAINER_LOCK_TIMEOUT:-900}"`

> `if ! flock -w "$LOCK_TIMEOUT_SECS" 9; then`

An `exec` campaign bypasses buildq but holds the container flock. A concurrent pre-push check acquires the machine-wide build turn, then spends up to 15 minutes waiting for that flock. Every unrelated queued build waits behind an idle process that may ultimately fail.

The two waits are additive. A check can spend 45 minutes waiting for buildq, then another 15 minutes waiting for flock. `DEVFLOW_CONTAINER_LOCK_TIMEOUT` only bounds the latter.

This is resource starvation. I found no confirmed circular deadlock under the supplied buildq semantics.

**Evidence:** Static inspection.

### High — Existing memory-cap tests can enter the real machine-wide queue

**`crates/devflow-cli/tests/flake_loop_harness.rs:103–110,1249–1250`**

> `path.push(inherited);`

> `.env_clear()`
>
> `.env("PATH", path)`

> `stub.write_binary("docker", "exit 0");`

`container_run_line` stubs Docker but leaves the real `buildq` discoverable. Clearing the environment also removes `BUILDQ=off`, `BUILDQ_DIR`, `BUILDQ_INSIDE` and `DEVFLOW_CI_QUEUED`. The temporary HOME hides the user's configuration without isolating the default queue directory.

Three existing `fmt` invocations at lines 1277, 1292 and 1297 can consequently depend on unrelated host activity. Cargo ancestry may mask this, but direct test execution or a runner without that ancestry can wait long enough to exceed nextest's 300-second termination limit (`.config/nextest.toml:26`).

The new test shadows buildq correctly. Campaign image rows bypass it through `exec`.

Stub buildq in the existing helper too. If using the logging stub, change line 1270's `starts_with("run ")` to `starts_with("run --rm ")`, otherwise it will select buildq's invocation.

**Evidence:** Confirmed a real buildq is on this machine's PATH. Queue interaction assessed statically.

### Medium — An inherited marker silently disables queueing

**`scripts/check-in-container.sh:28–30`**

> `[ -z "${DEVFLOW_CI_QUEUED:-}" ]`

> `export DEVFLOW_CI_QUEUED=1`

Any nonempty inherited value, including `0` or `false`, bypasses buildq regardless of whether a turn exists. The marker is never consumed or unset.

This permits an independent invocation from an environment carrying a stale marker to bypass scheduling. Ordinary execution does not export the marker back into the calling shell, so I would classify the exposure as conditional.

**Evidence:** Static inspection.

### Medium — The regression test can pass with broken production queueing and status propagation

**`crates/devflow-cli/tests/flake_loop_harness.rs:1305–1309,1323–1329`**

> `for (args, queued) in [(&["test"][..], true), (&["exec", "true"][..], false)]`

> `stub.write_binary("docker", "exit 0");`

> `assert_eq!(out.status.code(), Some(0), "{}", describe(&out));`

A change that queues only `test` would pass while bypassing the actual pre-push `all` invocation and the no-argument default. A wrapper that swallows Docker failures would also pass.

The asserted argument preservation covers one simple argument, and the logger at line 88 flattens argv through `"$*"`. Removing the recursion guard could instead produce an unbounded re-exec loop until the external test timeout.

Cover `all`, default invocation, nonzero exit propagation and a stub that fails immediately on a second queue entry.

**Evidence:** Static mutation analysis. No mutations executed.

### Low — Documentation promises stronger scheduling than buildq provides

**`CONTRIBUTING.md:31`**

> “the check waits there for its turn among the machine's other builds first”

**`scripts/check-in-container.sh:22–23`**

> “so that it does not compete with another repository's builds.”

`exec` bypasses scheduling entirely. Buildq also runs without a turn after its timeout or an internal failure. Describe scheduling as best-effort and explicitly identify the `exec` exception.

**Evidence:** Static inspection against the supplied buildq behavior.

---

I found no demonstrated argument or exit-status loss in the current `exec buildq run -- bash "$0" "$@"` implementation. The subsequent host service check (`scripts/hooks/pre-push:267`) can independently queue through the cargo shim after the container turn ends.

`bash -n scripts/check-in-container.sh` passed. No files edited, builds started, or test suites run.


## Antigravity

### 1. High — Existing `flake_loop_harness` tests lose hermeticity and can block/time out on a host with `buildq` on `PATH`

- **Where:** [crates/devflow-cli/tests/flake_loop_harness.rs:97-106](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/crates/devflow-cli/tests/flake_loop_harness.rs#L97-L106), [crates/devflow-cli/tests/flake_loop_harness.rs:1248-1299](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/crates/devflow-cli/tests/flake_loop_harness.rs#L1248-L1299), [scripts/check-in-container.sh:28-32](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L28-L32), [.config/nextest.toml:23](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/.config/nextest.toml#L23)
- **Quoted text:**
  > `let inherited = std::env::var_os("PATH").unwrap_or_default();`
  > `let mut path = std::ffi::OsString::from(root.join("bin"));`
  > `path.push(":");`
  > `path.push(inherited);`
  > `command.env_clear().env("PATH", path)`
  >
  > `fn container_run_line(args: &[&str], memory: Option<&str>) -> String {`
  > `    let stub = Stub::new("exit 0");`
  > `    stub.write_binary("docker", "exit 0");`
- **Defect:** `Stub::command` clears the entire environment (stripping `BUILDQ`, `BUILDQ_INSIDE`, and `BUILDQ_DIR`) while keeping the host's inherited `PATH` after `stub/bin`. `container_run_line` stubs only `docker` — not `buildq` — and sets neither `BUILDQ=off` nor `DEVFLOW_CI_QUEUED=1`. The three non-`exec` (`"fmt"`) invocations in `container_gate_caps_memory_and_swap_in_both_modes` (line 1278) and `container_gate_memory_cap_can_be_raised_or_turned_off` (lines 1292, 1297) therefore find and `exec` the real host `buildq` against the real machine queue `/var/tmp/agents-<uid>/.buildq` (while `HOME` points to an empty tempdir, so `~/.config/agents/buildq.toml` is not read).
  - Under `cargo test`, `cargo` is an ancestor process, masking this via `buildq`'s `cargo`-ancestor bypass.
  - Under `cargo nextest`, `cargo` `exec`-replaces itself with `cargo-nextest`, so **no ancestor is named `cargo`**. Consequently, running `BUILDQ=off cargo nextest run ...` (ironically: `BUILDQ=off` stops the `cargo` shim from holding a turn, and `.env_clear()` strips `BUILDQ=off` from the child), running `cargo-nextest` directly, or running the test binary directly (e.g., `flake-loop.sh` `direct` mode) causes these tests to enter the real machine-wide `buildq` queue and wait behind unrelated builds or low memory — risking `.config/nextest.toml:23`'s 300 s `slow-timeout` (`slow-timeout = { period = "60s", terminate-after = 5 }`).
  - By contrast, the new test (`container_gate_takes_a_turn_in_the_build_queue`, line 1309) shadows `buildq` in `stub/bin/buildq`, `campaign_replaces_an_image_row_result_left_by_a_rootful_container` (line 1129) invokes `exec` (skipped at line 28), and `pre_push_divergence_e2e.rs:127` replaces `check-in-container.sh` with a stub.
- **Verification:** Ran an external-subcommand probe (`PATH="$d:$PATH" cargo probe` printing `ps -o pid=,ppid=,comm= -p $$ $PPID`), confirming `cargo` `exec`-replaces itself (`cargo-probe`'s parent was `bash`, not `cargo`); all test and script code read only.

---

### 2. High — Acquiring `buildq` before `flock` stalls the entire machine's build queue during a flake campaign, defeats `DEVFLOW_CONTAINER_LOCK_TIMEOUT`, and can wait twice

- **Where:** [scripts/check-in-container.sh:26-32](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L26-L32), [scripts/check-in-container.sh:246-254](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L246-L254)
- **Quoted text:**
  > `# \`buildq run\` becomes this script again once it is its turn. Not for \`exec\`: a`
  > `# flake campaign runs for hours and would keep every other build waiting.`
  > `if [ "${1:-}" != exec ] && [ -z "${DEVFLOW_CI_QUEUED:-}" ] \`
  > `    && command -v buildq >/dev/null 2>&1; then`
  > `    export DEVFLOW_CI_QUEUED=1`
  > `    exec buildq run -- bash "$0" "$@"`
  > `fi`
  >
  > `LOCK_FILE="${XDG_RUNTIME_DIR:-/tmp}/devflow-check-in-container.lock"`
  > `LOCK_TIMEOUT_SECS="${DEVFLOW_CONTAINER_LOCK_TIMEOUT:-900}"`
  > `exec 9>>"$LOCK_FILE"`
  > `if ! flock -n 9; then`
  > `    ...`
  > `    if ! flock -w "$LOCK_TIMEOUT_SECS" 9; then`
- **Defect:**
  1. **Machine-wide stall defeating the `exec` exemption:** `check-in-container.sh exec` (flake campaign image rows) skips `buildq` at line 28, **but still acquires and holds `flock` on `LOCK_FILE`** for the row's lifetime. If any normal `check-in-container.sh` (e.g., `pre-push` or manual check) runs during an image row — or while another worktree holds `flock` with `BUILDQ=off` — it immediately takes the sole machine-wide `buildq` turn at line 31, then blocks idle in `flock -w "$LOCK_TIMEOUT_SECS" 9` for up to 15 minutes (or whatever `DEVFLOW_CONTAINER_LOCK_TIMEOUT` is set to). Because the `buildq` turn ends only when that PID exits, every other repository's `cargo`/`buildq` job on the machine is stalled for the full `flock` wait while this process does no work.
  2. **`DEVFLOW_CONTAINER_LOCK_TIMEOUT` no longer bounds wait time, and double-wait:** Two normal `check-in-container.sh` runs now serialize in `buildq` (up to 45 minutes) before `DEVFLOW_CONTAINER_LOCK_TIMEOUT` is ever read; a caller setting a short `DEVFLOW_CONTAINER_LOCK_TIMEOUT` to fail fast still waits up to 45 minutes. If `buildq` hits its 45-minute timeout and starts the second run without a turn while the first is still running, the second run then waits a second time in `flock` (up to 60 minutes total).
- **Verification:** Read only.

---

### 3. Medium — The new test passes with critical breakages (`exec` removed, exit status dropped, wrong call order, broken argument forwarding)

- **Where:** [crates/devflow-cli/tests/flake_loop_harness.rs:1303-1332](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/crates/devflow-cli/tests/flake_loop_harness.rs#L1303-L1332)
- **Quoted text:**
  > `stub.write_binary("docker", "exit 0");`
  > `// Runs what follows \`run --\`, as buildq does.`
  > `stub.write_binary("buildq", "shift 2; exec \"$@\"");`
  > `...`
  > `assert_eq!(out.status.code(), Some(0), "{}", describe(&out));`
  > `let log = stub.argv_log();`
  > `assert!(log.contains("run --rm "), "{args:?}: {log}");`
  > `let turns: Vec<_> = log.lines().filter(|l| l.starts_with("run -- ")).collect();`
  > `assert_eq!(turns.len(), usize::from(queued), "{args:?}: {log}");`
  > `if let [turn] = turns[..] {`
  > `    assert!(turn.ends_with("check-in-container.sh test"), "{turn}");`
  > `}`
- **Defect:** The test stays green under several broken implementations of `scripts/check-in-container.sh:28-32`:
  - **Missing `exec` on line 31:** Changing `exec buildq run -- bash "$0" "$@"` to `buildq run -- bash "$0" "$@"` causes the script to run `docker run --rm` inside `buildq` and then fall through and run `docker run --rm` a **second time outside `buildq`**. `log.contains("run --rm ")` only asserts presence (`>= 1`), and `turns.len()` is still `1`, so the test passes.
  - **Swallowed exit status:** `docker` always exits `0`; a regression that drops a non-zero exit status across the `buildq` handoff is never checked.
  - **Ordering and `docker` argument verification:** The test never asserts that the `run -- ` line precedes `docker` calls in `argv.log`, nor that `"test"` reached `docker run`'s `scripts/check.sh test`. Passing only a single token `"test"` also cannot distinguish `"$@"` from `$*` or `"$1"`, and does not cover the documented zero-argument invocation (`./scripts/check-in-container.sh`, [CONTRIBUTING.md:263](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/CONTRIBUTING.md#L263)).
  - **`BUILDQ=off` and absent-`buildq` paths are not tested.**
- **Verification:** Read only.

---

### 4. Medium — `CONTRIBUTING.md` and script comments claim `BUILDQ=off` skips queuing, but the script does not check `BUILDQ=off`

- **Where:** [CONTRIBUTING.md:30-31](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/CONTRIBUTING.md#L30-L31), [scripts/check-in-container.sh:22-23](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L22-L23), [scripts/check-in-container.sh:28-32](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L28-L32)
- **Quoted text:**
  > `If a \`buildq\` command is on \`PATH\`, the check waits there for its turn among the machine's other builds first; \`BUILDQ=off\` skips that.` ([CONTRIBUTING.md:30-31](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/CONTRIBUTING.md#L30-L31))
  >
  > `# Where a \`buildq\` command is on PATH, a run waits for its turn there first, so`
  > `# that it does not compete with another repository's builds. BUILDQ=off skips it.` ([scripts/check-in-container.sh:22-23](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L22-L23))
  >
  > `if [ "${1:-}" != exec ] && [ -z "${DEVFLOW_CI_QUEUED:-}" ] \`
  > `    && command -v buildq >/dev/null 2>&1; then`
- **Defect:** `check-in-container.sh` never checks `[ "${BUILDQ:-}" != off ]`; it still exports `DEVFLOW_CI_QUEUED=1` and `exec`s `buildq run -- bash "$0" "$@"` even when `BUILDQ=off` is set, delegating the bypass completely to the external `buildq` binary. If `buildq` on `PATH` is broken, is an unrelated binary with the same name, or is a test stub, the documented `BUILDQ=off` escape hatch fails to skip `buildq`. (Minor documentation mismatch as well: [CONTRIBUTING.md:30-31](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/CONTRIBUTING.md#L30-L31) does not mention that `exec` skips `buildq`, despite describing `check-in-container.sh exec` in the immediately preceding paragraph.)
- **Verification:** Read only (attempted stub execution of `scripts/check-in-container.sh` was blocked by the workspace `bash-command-guard` hook).

---

### 5. Low — Host fast-fail checks run after `buildq`, delaying immediate errors up to 45 minutes

- **Where:** [scripts/check-in-container.sh:28-32](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L28-L32), [scripts/check-in-container.sh:46](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L46), [scripts/check-in-container.sh:97-102](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L97-L102), [scripts/check-in-container.sh:112-123](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L112-L123)
- **Quoted text:**
  > `REPO_ROOT="$(git rev-parse --show-toplevel)"`
  > `if ! "${DOCKER[@]}" info >/dev/null 2>&1; then`
- **Defect:** Because `exec buildq run -- ...` executes before checking `git rev-parse`, `.devcontainer/devcontainer.json`, and `docker info`, a caller with Docker stopped or outside a git checkout now waits up to 45 minutes in `buildq` before getting an immediate precondition error.
- **Verification:** Read only.

---

### 6. Low — `pre-push` can wait twice in `buildq` per push, and `DEVFLOW_CI_QUEUED` treats any non-empty value as queued

- **Where:** [scripts/hooks/pre-push:259-267](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/hooks/pre-push#L259-L267), [scripts/check.sh:159](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check.sh#L159), [scripts/check-in-container.sh:28-30](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L28-L30)
- **Quoted text:**
  > `scripts/check-in-container.sh all`
  > `...`
  > `scripts/check.sh service` ([scripts/hooks/pre-push:260-267](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/hooks/pre-push#L260-L267))
  >
  > `if [ "${1:-}" != exec ] && [ -z "${DEVFLOW_CI_QUEUED:-}" ] \` ([scripts/check-in-container.sh:28](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev663/agy/scripts/check-in-container.sh#L28))
- **Defect:**
  - `pre-push` runs `scripts/check-in-container.sh all` (taking and releasing a `buildq` turn) and immediately runs `scripts/check.sh service`, whose `cargo nextest run` goes through the host `cargo` shim and enters `buildq` a second time behind any other waiting repository.
  - `[ -z "${DEVFLOW_CI_QUEUED:-}" ]` treats any non-empty inherited value (e.g., `DEVFLOW_CI_QUEUED=0`) as already queued and skips `buildq`; `DEVFLOW_CI_QUEUED=1` also stays exported in the post-re-exec environment (speculation: benign today since `docker run` does not pass `-e DEVFLOW_CI_QUEUED`, but would silently disable queuing if any host-side wrapper re-invoked `check-in-container.sh`).
- **Verification:** Read only (`shellcheck scripts/check-in-container.sh` was also run and exited 0).


## Codex, round 2

Two defects remain.

- **`crates/devflow-cli/tests/flake_loop_harness.rs:1364`** — `let (runs, turns) = (at("run --rm "), at("run -- "));` counts only Docker runs whose first option is `--rm`. An additional `docker run --init --rm …` goes undetected. The test therefore does not establish exactly one Docker run.
- **`scripts/check-in-container.sh:26–27`** — “a flake campaign runs for hours and would keep every other build waiting.” The campaign invokes `exec` separately for each image row (`scripts/flake-campaign.sh:274–307`). Queueing would hold a turn per row, not continuously across the campaign.

I found no remaining host `buildq` invocation from these tests, no change to what the other tests prove, and no inaccurate queue guidance in `CONTRIBUTING.md`.

**Ran:** `bash -n`, reverse-application checks for both diffs, an in-memory shell simulation of all ten queue cases, and duplicate-run controls. All ten original cases passed. The alternate-option duplicate escaped the counting check. I did not run the Rust harness or full suite. No files edited.

