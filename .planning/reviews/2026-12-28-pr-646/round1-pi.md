## CONFIRMED

### 1. HIGH — backgrounding the command silently discards stdin, including the gate’s `-t` TTY
`scripts/run-noting-oom.sh:33`
```bash
env --default-signal=INT,QUIT "$@" &
```
In a non-interactive bash script (job control off), an asynchronous command gets its stdin replaced with `/dev/null`, before explicit redirections. Reproduced in this directory:

```
$ printf 'hello\n' | scripts/run-noting-oom.sh sh -c 'read l; echo got:$l'
got:
```
versus `got:hello` without the wrapper. This breaks `check-in-container.sh exec <cmd>` for any command that reads stdin, and in normal gate mode `RUN_TTY=(-t)` still allocates a TTY (`scripts/check-in-container.sh:51`) but the command never sees it on stdin (`check.sh`, tests, and anything checking `isatty(0)`). It is also a changed stdin/TTY behaviour for every existing caller.

Smallest fix: restore the inherited fd explicitly, which outranks bash’s `/dev/null` redirection: `env --default-signal=INT,QUIT "$@" <&0 &` (verified: `printf 'hello\n' | bash -c 'cat <&0 & wait'` prints `hello`). Add a test piping stdin through `run-noting-oom.sh`.

### 2. MEDIUM — cgroup v1/v2 counts are merged with “last line wins”, so a nonzero kill count can be overwritten by `0`
`scripts/run-noting-oom.sh:17-20`
```bash
cat "$CGROUP/memory.events" "$CGROUP/memory/memory.oom_control" 2>/dev/null \
    | awk '$1 == "oom_kill" { n = $2 } END { print n + 0 }'
```
Both files are concatenated into one awk stream and `n` is assigned, not summed/maxed. If both paths exist and the v2 file has a kill while the v1 file has `oom_kill 0`, the final value is `0`. Reproduced:

```
memory.events:                 oom_kill 5
memory/memory.oom_control:     oom_kill 0
$ NOTE_OOM_CGROUP=$d ... run-noting-oom.sh sh -c 'exit 7'
rc=7   (no OUT OF MEMORY note)
```
The new tests (`flake_loop_harness.rs:1319-1332`) plant only one file per run, so this is not caught. Secondary problem: the count is cumulative with no baseline read before the command, so a repeated invocation inside one container keeps reporting old kills.

Smallest fix: take the maximum across files, e.g. `awk '$1 == "oom_kill" && $2+0 > n { n = $2+0 } END { print n+0 }'`, and record the pre-command count if the script can ever be invoked more than once per container.

### 3. MEDIUM — the OOM advice is wrong for any cap of 12g or above
`scripts/run-noting-oom.sh:53`
```bash
advice="Its memory cap is $memory; DEVFLOW_CI_MEMORY=12g raises it."
```
Reproduced with `DEVFLOW_CI_MEMORY=16g` and a planted `oom_kill 1`:

```
error: OUT OF MEMORY: the kernel killed 1 process(es) in this container. Its memory cap is 16g; DEVFLOW_CI_MEMORY=12g raises it.
```
For a 12g cap it suggests setting 12g; for 16g it suggests lowering the cap. This is a misleading out-of-memory message and contradicts the doc’s “Set `DEVFLOW_CI_MEMORY=12g` for a higher cap” (`CONTRIBUTING.md:26`) once the user has already done so.

Smallest fix: “raise `DEVFLOW_CI_MEMORY` above $memory”, or only mention 12g when `memory` is the default 8g. Test a value other than 8g/12g.

### 4. MEDIUM — flake mode converts the flake protocol’s capped/interrupted results into `harness failure 3`
`scripts/run-noting-oom.sh:56-63`
```bash
if [ -n "${FLAKE_CONTAINER_NAME:-}" ]; then
    ...
    if [ -n "${FLAKE_RUN_DIR:-}" ] && [ -f "$FLAKE_RUN_DIR/result" ]; then
        echo "harness failure 3" >"$FLAKE_RUN_DIR/result"
    fi
    exit 3
fi
```
This runs whenever `oom_kill > 0` regardless of `$rc`. `scripts/flake-loop.sh:232-239` already wrote a specific result and exit code for other outcomes: exit 4 `capped after I of N; ...` and exit 130 `interrupted after ...`. Scenario: a row suffers one OOM-killed process early (e.g. one load nextest iteration killed, which `load_script` ignores and continues), then hits the campaign’s wall-time cap; flake-loop writes `capped after ...` and exits 4, but this wrapper overwrites it with `harness failure 3` and exits 3. `flake-campaign.sh:322-329` then records a bare harness failure instead of the capped row, and `capped_result` never runs because `rc` is 3, not 124/137. It also makes image rows and host rows disagree for the same load-iteration kill (host rows can pass; image rows become harness failure).

Smallest fix: preserve protocol outcomes — if `$rc` is 4 or 130, or the existing result already starts with `capped`/`interrupted`/`harness failure`, do not rewrite it; only replace a pass/failure result when `$rc` is 0/1.

### 5. MEDIUM — OOM during `install-nextest.sh` bypasses the wrapper, contrary to CONTRIBUTING
`scripts/check-in-container.sh:271-273`
```bash
"$IMAGE" \
bash -c 'scripts/install-nextest.sh /ctarget/tools/bin && PATH="/ctarget/tools/bin:$PATH" exec "$@"' install-nextest \
scripts/run-noting-oom.sh "${CPU_PIN[@]}" "${RUN_CMD[@]}"
```
`run-noting-oom.sh` only starts after `install-nextest.sh` succeeds. If the kernel kills `install-nextest.sh` (or any of its children) under the new cap, the bash wrapper exits 137 and the container exits 137 with no `OUT OF MEMORY` line, contradicting `CONTRIBUTING.md:25-26` (“A run that needs more is killed, and the output says `OUT OF MEMORY`”). Related: in gate mode, `scripts/run-noting-oom.sh:65-68` prints nothing when `rc == 0` even if `kills > 0`, so a test process silently OOM-killed without failing the suite also has no output.

Smallest fix: put the wrapper outermost: `scripts/run-noting-oom.sh bash -c 'scripts/install-nextest.sh /ctarget/tools/bin && PATH="/ctarget/tools/bin:$PATH" exec "$@"' install-nextest "${CPU_PIN[@]}" "${RUN_CMD[@]}"`. Decide and document whether an OOM kill with exit 0 is silent.

### 6. LOW — no-argument invocation prints the whole environment and exits 0
`scripts/run-noting-oom.sh:7,33` documents `<command> [args...]` but never validates `$#`. With no args, `env --default-signal=INT,QUIT "$@"` runs `env` with no command, which prints the entire environment and exits 0; `run-noting-oom.sh` then exits 0. Reproduced here: `scripts/run-noting-oom.sh` returned `rc=0` and 209 lines of environment on stdout (a secret-leak risk if invoked by a broken caller). Smallest fix: `[ "$#" -gt 0 ] || { echo "usage: scripts/run-noting-oom.sh <command> [args...]" >&2; exit 2; }`.

### Test gaps (category 4)
- `crates/devflow-cli/tests/flake_loop_harness.rs:1350-1358` (`a_signal_reaches_the_command_and_its_exit_code_is_kept`) only uses a child that traps the signal and exits 5. It never tests a child that dies by the forwarded signal (default disposition, exit >128), so the repeat-`wait` branch at `run-noting-oom.sh:39-44` is never exercised, and it asserts nothing about timely forwarding (a broken forward makes the child sleep the full 10 s loop, 30 s total across TERM/INT/HUP). It also never tests a signal delivered to the process group / pty.
- No test pipes stdin through `run-noting-oom.sh`, which is why #1 passes.
- `flake_loop_harness.rs:1303-1316` always sets `DEVFLOW_CI_MEMORY=8g`, and `1319-1332` plant only one cgroup file at a time; no test covers #2 or #3. `1276-1299` assert substring presence in the flattened `$*` argv log and never assert `-e DEVFLOW_CI_MEMORY=...` is forwarded, so a container whose env says `none` while Docker caps 8g would pass.

## SUSPECTED

- **`--memory` on rootless Docker / non-delegated cgroup v1 (no Docker run available to confirm).** `scripts/check-in-container.sh:186-190` adds `--memory`/`--memory-swap` unconditionally for every run; the header only excludes rootless *podman*, and the `docker info` check (`:109`) passes under rootless Docker. On rootless Docker without cgroup v2 memory delegation, setting memory limits fails at container creation (or is ignored), so this would break every existing `check-in-container.sh` caller on those hosts. Fix: detect `docker info` support / document rootless Docker as unsupported, or fall back with a clear error. Relatedly, on cgroup v1 hosts with `swapaccount=0`, Docker warns that swap limits are unsupported and ignores `--memory-swap`, so the “no swap” guarantee in `check-in-container.sh:182` / `CONTRIBUTING.md:25` does not hold there.
- **`/sys/fs/cgroup` is assumed to be the container’s own cgroup.** `scripts/run-noting-oom.sh:16` uses `/sys/fs/cgroup` blindly. With `--cgroupns=host` (common default on older Docker/cgroup v1 hosts) or a rootless setup where `/sys/fs/cgroup` is the host hierarchy, cgroup v2 `memory.events` is the host root’s cumulative hierarchical counter; any unrelated OOM kill on the host would then produce “in this container” and, with `FLAKE_CONTAINER_NAME` set, turn a valid row into `harness failure 3`. Fix: resolve the container’s memory cgroup from `/proc/self/cgroup` and fail/warn if the cgroup files are absent rather than silently returning 0.
- **Interactive Ctrl-C double delivery (unconfirmed beyond a synthetic pgrp test).** With `-t` (`check-in-container.sh:51`) the container pty delivers SIGINT to the foreground process group, which now contains both `run-noting-oom.sh` and its backgrounded child; `pass_on` then forwards a second SIGINT to the child (`run-noting-oom.sh:27`). My pgrp experiment delivered one observed trap hit (the child exited on the first), so I could not confirm the duplicate reaches a long-running program as two signals.

Checked and found sound: `set -u` with `MEMORY_CAP=()` (`check-in-container.sh:187,261`) is safe on bash 4.4+ (host 5.3 and the bookworm image’s 5.2); the pre-existing empty `RUN_EXTRA`/`RUN_TTY` arrays already require that version. `wait`/trap handling in `run-noting-oom.sh:39-44` preserved exit codes 143, 137, 130 and 5 in shell experiments on bash 5.3 (a second `wait $child` on an already-reaped child returned the cached status, not 127). The `--memory-swap` equal to `--memory` no-swap semantics are correct where swap accounting is supported.
