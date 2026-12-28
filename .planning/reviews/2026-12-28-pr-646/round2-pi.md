## CONFIRMED

### 1. MEDIUM — The new `bash -c` layer swallows INT and orphans the install child on TERM
- `scripts/run-noting-oom.sh:27`: `[ -z "$child" ] || kill "-$signal" "$child" 2>/dev/null` only signals the direct child.
- `scripts/run-noting-oom.sh:34`: `env --default-signal=INT,QUIT "$@" <&0 &`
- `scripts/check-in-container.sh:273`: ``bash -c 'scripts/install-nextest.sh /ctarget/tools/bin && PATH="/ctarget/tools/bin:$PATH" exec "$@"' install-nextest``
- Test `crates/devflow-cli/tests/flake_loop_harness.rs:1381-1389` runs `run-noting-oom.sh sh -c ...` directly, not this wrapper shape, so it cannot catch this.

Scenario (reproduced with a stub install script, exact command shape): while `scripts/install-nextest.sh` is running in the foreground, `run-noting-oom.sh` gets SIGINT and forwards only to the `bash -c` PID. Non-interactive bash defers/ignores SIGINT while waiting for a foreground child and does not forward it, so the install finishes, `exec "$@"` runs the whole command, and `run-noting-oom.sh` exits 0 — a user interrupt or `kill -INT` was silently dropped and the run reports a pass. With SIGTERM, bash dies, `install-nextest.sh` (and its `sleep`/`curl`) keeps running, and the wrapper exits 143; the child only disappears when the container tears down. In gate mode `-t` masks the INT case because the tty signals the whole foreground process group; in exec mode (no `-t`, signals arrive only through the PID chain) it does not.

Smallest fix: put the wrapped command in its own process group and signal the group (`setsid`/`kill "-$signal" -- "-$child"`), or have the `bash -c` wrapper install traps that forward to its current foreground child. Extend `a_signal_reaches_the_command_and_its_exit_code_is_kept` to invoke the actual `bash -c '... exec "$@"' install-nextest ...` shape with a slow stub install.

### 2. MEDIUM — Stdin still does not reach `check-in-container.sh exec`, and the new test bypasses that path
- `scripts/check-in-container.sh:51`: `RUN_TTY=(-t)`; `:65` `RUN_TTY=()`; `:66` `RUN_EXTRA=(--init --name "$FLAKE_CONTAINER_NAME")`; `:260` `exec "${DOCKER[@]}" run --rm "${RUN_TTY[@]}" "${RUN_EXTRA[@]}" \`
- `crates/devflow-cli/tests/flake_loop_harness.rs:1355-1361`: invokes `scripts/run-noting-oom.sh` directly on the host with `.stdin(fs::File::open(&input)...)`.

No `docker run` invocation includes `-i`. Docker does not forward the caller's stdin without `-i`, so `printf 'y\n' | scripts/check-in-container.sh exec cat` still gives the container EOF/no input, `-t` merely allocates a pty in gate mode and exec mode has neither `-t` nor `-i`. `<&0` correctly preserves whatever Docker gave the container (verified directly: the wrapper does read a file stdin), but the test runs outside Docker and passes regardless of the missing `-i`.

Smallest fix: if host stdin forwarding is the intent, add `-i` (at least in the `exec` branch) and assert it in `container_run_line`; otherwise note in the commit/test that this only preserves stdin already provided to the wrapper, not host stdin through `check-in-container.sh`.

### 3. LOW — The container-argv test no longer checks that the CPU pin and command survive the wrapper change
- `crates/devflow-cli/tests/flake_loop_harness.rs:1283-1286`:
  ```rust
  assert!(
      line.contains(" scripts/run-noting-oom.sh bash -c "),
      "{args:?}: {line}"
  );
  ```

Before DELTA this asserted `" scripts/run-noting-oom.sh taskset "`, which tied the logged argv to the CPU pin. Now deleting `"${CPU_PIN[@]}" "${RUN_CMD[@]}"` from `scripts/check-in-container.sh:274`, dropping `taskset -c 0,1`, or passing the wrong target would still satisfy every test here (the other guard only checks that the literal `scripts/install-nextest.sh` appears in the script text).

Smallest fix: assert the tail of the logged line, e.g. for `fmt` it contains `install-nextest taskset -c 0,1 scripts/check.sh fmt`, and for `exec true` it ends with `install-nextest taskset -c 0,1 true`.

### 4. LOW — `oom_kills` reports 0 when neither cgroup counter is readable, so a kill becomes an ordinary failure with no note
- `scripts/run-noting-oom.sh:18-19`:
  ```bash
  cat "$CGROUP/memory.events" "$CGROUP/memory/memory.oom_control" 2>/dev/null \
      | awk '$1 == "oom_kill" && $2 + 0 > n { n = $2 + 0 } END { print n + 0 }'
  ```
- `CONTRIBUTING.md:25`: ``A run that needs more is killed, and the output says `OUT OF MEMORY`.``

Both `cat` failures and the missing-file case are discarded to `/dev/null`; awk always prints `0`, and because the script has no `-e` the non-zero pipeline status is ignored. On any layout where the expected paths are not present/readable (a cgroup v1 kernel without the `oom_kill` line in `memory.oom_control`, a nonstandard cgroup mount, permission denial), a real SIGKILL is reported as a plain failure/signal-9 with no `OUT OF MEMORY` note, contrary to the documented behavior.

Smallest fix: test whether at least one counter file is readable (`[ -r ... ] || [ -r ... ]`); if neither is, emit a one-line diagnostic on stderr that the OOM counters could not be read instead of silently treating the count as zero.

### 5. LOW — A memory kill before the flake result file exists leaves no result line
- `scripts/run-noting-oom.sh:61-63`:
  ```bash
  if [ -n "${FLAKE_RUN_DIR:-}" ] && [ -f "$FLAKE_RUN_DIR/result" ]; then
      echo "harness failure 3" >"$FLAKE_RUN_DIR/result"
  fi
  ```

Scenario: `run-noting-oom.sh` is invoked in flake mode (`FLAKE_CONTAINER_NAME` set) with `FLAKE_RUN_DIR`, and the OOM kill happens during `scripts/install-nextest.sh` or kills `scripts/flake-loop.sh` before its exit trap writes `result`. The wrapper knows `kills > 0` but skips writing because the file does not exist yet, then exits 3. `flake-campaign.sh:58` happens to synthesise `harness failure 3` from the exit code, but a direct `check-in-container.sh exec scripts/flake-loop.sh` caller sees exit 3 with no result file. The test at `flake_loop_harness.rs:1396-1416` pre-creates `result`, so it does not cover this branch.

Smallest fix: write the result whenever `FLAKE_RUN_DIR` is non-empty (drop the `-f` guard; the directory already exists for a valid run), and add a case with no pre-existing `result` file.

## SUSPECTED

### 6. MEDIUM — Rootless Docker / host cgroup namespace can make the cumulative counter host-wide (false `OUT OF MEMORY`), and `--memory` may hard-fail outside the doc's "where Docker can enforce it"
- `scripts/run-noting-oom.sh:16-19`: `CGROUP="${NOTE_OOM_CGROUP:-/sys/fs/cgroup}"` and unconditional `cat "$CGROUP/memory.events" ...`
- `scripts/check-in-container.sh:186-190`: `MEMORY="${DEVFLOW_CI_MEMORY:-8g}"` / `MEMORY_CAP=(--memory "$MEMORY" --memory-swap "$MEMORY")`
- `CONTRIBUTING.md:25`: `A scripts/check-in-container.sh container may use 8 GB of memory and no swap, where Docker can enforce it.`

Speculation (I could not run Docker here): if the container's `/sys/fs/cgroup` is not a private cgroup namespace (rootless Docker with host cgroupns, or cgroup v1 delegation quirks), `memory.events` is the host/root cgroup's cumulative counter. Then any host OOM kill ever recorded makes every nonzero-exit gate run print `OUT OF MEMORY` and turns every flake row (`FLAKE_CONTAINER_NAME` set) into `harness failure 3` even though the container was never near its cap. On a daemon that cannot enforce memory limits, passing `--memory` may also make `docker run` fail rather than degrade as "where Docker can enforce it" implies. The planted-file tests cannot observe either.

Smallest fix: verify the counter belongs to this container (for example check `/proc/self/cgroup`/the cgroup path or that the cgroup directory is the namespace root) before trusting it; detect unsupported memory limits and warn/skip the cap instead of failing or silently running uncapped, and document that requirement.

## Checked, no finding

- **Bash `wait`/trap loop** (`run-noting-oom.sh:40-45`): tested experimentally. An interrupted `wait` returns `143` for TERM and the next `wait` returns the child's real status (`5`), and bash remembers an already-reaped child's status on repeated `wait` (so the feared 127 fallback does not occur). The pre-child signal race is handled at line 37.
- **`set -u` with empty arrays**: `MEMORY_CAP=()` and `"${MEMORY_CAP[@]}"` are safe on bash 4.4+/image bash 5.x; existing `RUN_TTY=()`/`GITDIR_MOUNT=()` already rely on the same behavior.
- **awk max over cgroup v1/v2**: verified the expression prints the larger counter for both file orders, `0` on empty input, and ignores `oom_kill_disable`; the uninitialized `n` comparison works in gawk (mawk was not installed to test directly).
- **Exit codes/flake override**: the existing tests have real negative controls for the OOM note, stdin (`read` would fail without `<&0`), the flake kill/pass pair, and signals; no inherently vacuous test found beyond the gaps above.
- **PID 1**: in gate mode (no `--init`) `run-noting-oom.sh` is now PID 1 from container start and only waits for its one child, so reparented grandchildren are not reaped; the pre-change `check.sh`/`bash -c` PID 1 also did not reap them, so I could not establish a new regression beyond the signal delivery in finding 1.
