## CONFIRMED

**1. HIGH — A failed OOM result rewrite can leave a campaign green.**

`scripts/run-noting-oom.sh:61–63`
```bash
echo "harness failure 3" >"$FLAKE_RUN_DIR/result"
fi
exit 3
```

`scripts/flake-campaign.sh:327`
```bash
[ -n "$result" ] || result="harness failure $rc"
```

I reproduced this with a read-only `result` containing a clean pass and a planted `oom_kill 1`. The wrapper printed `Permission denied`, exited 3, and left the clean result intact. The campaign trusts that nonempty result, and its measurement gate at lines 459–462 ignores the exit code.

**Smallest fix:** Have the campaign override the result with `harness failure 3` whenever the row exits 3. Add a regression test with a contradictory clean result and exit 3.

**2. MEDIUM — Backgrounding the command silently disconnects stdin.**

`scripts/run-noting-oom.sh:33`
```bash
env --default-signal=INT,QUIT "$@" &
```

Noninteractive Bash with job control disabled redirects an asynchronous command's stdin to `/dev/null` unless explicitly redirected. Resetting signal dispositions does nothing to restore stdin.

I reproduced both cases:

| Experiment | Direct command | Wrapped command |
|---|---|---|
| Pipe `hello` into `read` | Exit 0, prints `hello` | Exit 1 |
| `test -t 0` under a pseudo-terminal | True | False |

The ordinary gate requests `-t` at `scripts/check-in-container.sh:51`. Neither Docker mode requests `-i`, so host-piped input was already limited. The wrapper independently loses the input descriptor it receives.

**Smallest fix:** Add `<&0` before `&`. I verified that restores the pipe experiment. Add a stdin regression test.

**3. HIGH — Rootless Docker can ignore the cap entirely.**

`scripts/check-in-container.sh:189`
```bash
MEMORY_CAP=(--memory "$MEMORY" --memory-swap "$MEMORY")
```

`CONTRIBUTING.md:25–26`
> A `scripts/check-in-container.sh` container may use 8 GB of memory and no swap. A run that needs more is killed, and the output says `OUT OF MEMORY`.

Rootless Docker without cgroup v2 and systemd ignores these resource flags. The existing `docker info` check at line 101 only checks daemon reachability. The script still announces `memory: 8g` and proceeds without the promised protection.

This is documented [Docker rootless behavior](https://docs.docker.com/engine/security/rootless/tips/#limiting-resources). I did not run Docker.

**Smallest fix:** Reject a requested cap when Docker reports an unsupported cgroup configuration, with an actionable explanation and the explicit `none` escape hatch. Qualify the documentation and test an unsupported daemon using the stub.

**4. MEDIUM — The wrapper mistakes historical kills for kills during the command. The tests require that mistake.**

`scripts/run-noting-oom.sh:46–47`
```bash
kills="$(oom_kills)"
[ "$kills" -gt 0 ] || exit "$rc"
```

`crates/devflow-cli/tests/flake_loop_harness.rs:1373–1376`
```rust
fs::write(stub.path().join("memory.events"), kills).expect("plant memory.events");
let out = stub
    .command("scripts/run-noting-oom.sh")
    .arg("true")
```

The counter is cumulative. The test plants a kill **before** executing `true`, then expects exit 3. I reproduced that false failure. The nextest installer also runs before the wrapper in the same container at `scripts/check-in-container.sh:272`.

Additionally, Docker defaults to the host cgroup namespace on v1. Assuming the mount root always represents the current container needs verification against the actual mount layout. [Docker cgroup documentation](https://docs.docker.com/engine/containers/runmetrics/#running-docker-on-cgroup-v2)

**Smallest fix:** Read the relevant counter before and after execution and use its positive delta. Change positive fixtures to increment the counter during execution. Add an unchanged, nonzero-counter negative control.

**5. MEDIUM — OOM advice invents a cause and can recommend lowering the limit.**

`scripts/run-noting-oom.sh:51–53`
```bash
advice="It has no memory cap, so the host itself ran out."
else
    advice="Its memory cap is $memory; DEVFLOW_CI_MEMORY=12g raises it."
```

An uncapped container can still encounter an ancestor cgroup's limit. The kernel's `oom_kill` counter includes victims of any kind of OOM killer. It cannot establish that the host exhausted memory. [Kernel cgroup v2 documentation](https://docs.kernel.org/admin-guide/cgroup-v2.html#memory-interface-files)

I also reproduced this contradictory output with `DEVFLOW_CI_MEMORY=16g`:

> Its memory cap is 16g; DEVFLOW_CI_MEMORY=12g raises it.

**Smallest fix:** Report the requested limit and observed kill count. Remove the host-exhaustion inference and fixed `12g` recommendation from the runtime diagnostic.

## SUSPECTED

**6. MEDIUM — A killed wrapper can turn an OOM into a misleading timeout.**

`scripts/flake-campaign.sh:323–325`
```bash
# 124: timeout's TERM at the cap; 137: its KILL 30 s later.
if [ "$rc" -eq 124 ] || [ "$rc" -eq 137 ]; then
    result=$(capped_result "$row_dir" "$count" "$result")
```

`scripts/run-noting-oom.sh:46`
```bash
kills="$(oom_kills)"
```

If the kernel kills the wrapper itself or the entire container, the diagnostic cannot execute. An image row returning 137 before its deadline is then classified as capped. This also contradicts the unconditional OOM reporting promise in `CONTRIBUTING.md:25–26`.

**Speculation:** I verified the classification path by inspection. I did not induce a container OOM.

**Smallest fix:** Treat 137 before the deadline as an unexplained harness failure. Describe OOM reporting as best-effort. Add an immediate-137 campaign fixture.

### Other checks

- TERM, INT and HUP forwarding preserved a child-selected exit 130 in my shell experiments. I found no reproducible `wait` status corruption.
- Empty-array expansion under `set -u` passed on Bash 5.3.20. Older Bash compatibility remains unverified.
- Equal `--memory` and `--memory-swap` values are appropriate for disabling swap when supported.
- The signal test has a bounded fallback and can fail. The more consequential missing negative control is the unchanged historical OOM counter in finding 4.

No Docker, Cargo or full-suite execution. No existing files modified.
