## CONFIRMED

### 1. HIGH — SIGINT during installation can be swallowed and the gate can pass

**`scripts/run-noting-oom.sh:27,34`**
```bash
[ -z "$child" ] || kill "-$signal" "$child" 2>/dev/null
env --default-signal=INT,QUIT "$@" <&0 &
```

**`scripts/check-in-container.sh:273`**
```bash
bash -c 'scripts/install-nextest.sh /ctarget/tools/bin && PATH="/ctarget/tools/bin:$PATH" exec "$@"' install-nextest \
```

During installation, `$child` is Bash, whose foreground command is the installer. Forwarding SIGINT exclusively to Bash leaves the installer running. Bash can subsequently disregard that interrupt when the installer exits successfully.

I reproduced this with a short simulated installer and a command that announces its execution.

| Signal | During installation | After `exec`, with child trap |
|---|---|---|
| INT | Command ran, exit **0** | Exit 5 |
| TERM | Exit 143 | Exit 5 |
| HUP | Exit 129 | Exit 5 |

The existing signal test at `crates/devflow-cli/tests/flake_loop_harness.rs:1381–1388` bypasses the installation layer entirely.

**Smallest fix:** Install an explicit INT trap in the `bash -c` script that exits 130 before proceeding to the command. Add an installation-stage regression test using a readiness handshake. If prompt cancellation of a stalled installer is required, forward to its isolated process group too.

### 2. HIGH — A failed result overwrite can leave an OOM row eligible to pass

**`scripts/run-noting-oom.sh:61–64`**
```bash
if [ -n "${FLAKE_RUN_DIR:-}" ] && [ -f "$FLAKE_RUN_DIR/result" ]; then
    echo "harness failure 3" >"$FLAKE_RUN_DIR/result"
fi
exit 3
```

**`scripts/flake-campaign.sh:327–328`**
```bash
[ -n "$result" ] || result="harness failure $rc"
write_result "$row_dir" "$result"
```

The wrapper ignores the overwrite failure. The campaign accepts any existing nonempty result regardless of exit 3. Its measurement gate at `scripts/flake-campaign.sh:459–462` subsequently evaluates the result text alone.

I reproduced the wrapper returning 3 while leaving a read-only passing result unchanged. The new test at `flake_loop_harness.rs:1403–1414` covers only a writable file.

**Smallest fix:** Make exit 3 authoritative in the campaign before accepting an existing passing result. Add a regression test with a passing result and a runner returning 3.

### 3. MEDIUM — A timeout overwrites an explicitly recorded OOM harness failure

**`scripts/flake-campaign.sh:324–325`**
```bash
if [ "$rc" -eq 124 ] || [ "$rc" -eq 137 ]; then
    result=$(capped_result "$row_dir" "$count" "$result")
```

**`scripts/flake-campaign.sh:212–215`**
```bash
"capped "*) echo "$3" ;;
"interrupted during setup") echo "capped during setup" ;;
"interrupted after "*) echo "capped after ${3#interrupted after }" ;;
*)
```

If an OOM kill occurs and the row reaches its timeout, GNU `timeout` can return 124 even though the wrapper recorded `harness failure 3`. The fallback replaces that result.

I reproduced the following using the actual wrapper and `capped_result` function.

```text
rc=124 wrapper=harness failure 3 campaign=capped during setup
```

The campaign still rejects the row, but loses the failure classification.

**Smallest fix:** Preserve `"harness failure "*` in `capped_result` before its fallback. Test an OOM result combined with exit 124.

### 4. MEDIUM — The supposedly neutral advice still asserts an unverified memory cap

**`scripts/run-noting-oom.sh:54`**
```bash
advice="Its memory cap is $memory; set DEVFLOW_CI_MEMORY to a higher value to raise it."
```

**`scripts/check-in-container.sh:270`**
```bash
-e DEVFLOW_CI_MEMORY="$MEMORY" \
```

This passes the requested configuration into the container. It establishes nothing about enforcement. [Docker’s rootless documentation](https://docs.docker.com/engine/security/rootless/tips/) explicitly states that unsupported configurations ignore resource flags. Additionally, the [kernel’s `oom_kill` counter](https://docs.kernel.org/admin-guide/cgroup-v2.html) includes victims of any OOM killer, including host-wide pressure.

The revised message can therefore recommend increasing an unenforced cap following a host-wide OOM.

**Smallest fix:** Say `Requested container memory limit: $memory` and make increasing it conditional on that limit being responsible. Update the assertion at `flake_loop_harness.rs:1344`, which currently requires the unconditional advice.

### 5. LOW — The new counter test does not establish that the larger count is selected

**`crates/devflow-cli/tests/flake_loop_harness.rs:1336–1344`**
```rust
("memory.events", "oom_kill 2\n"),
("memory/memory.oom_control", "oom_kill 0\n"),
```
```rust
assert!(err.contains("OUT OF MEMORY"), "{}", describe(&out));
```

An implementation that returns the first nonzero counter, adds the two counters, or always reports one kill passes this test. The separate single-file tests do not distinguish those implementations either.

**Smallest fix:** Test `(2, 7)`, `(7, 2)`, `(2, 2)` and `(0, 0)`. Assert the exact reported count and retained exit status, with no message for the zero pair.

## SUSPECTED

### 6. MEDIUM — Killing the reporting wrapper itself makes the documented OOM message impossible

**`CONTRIBUTING.md:25–26`**
> A run that needs more is killed, and the output says `OUT OF MEMORY`.

**`scripts/run-noting-oom.sh:47–48`**
```bash
kills="$(oom_kills)"
[ "$kills" -gt 0 ] || exit "$rc"
```

The diagnostic requires the wrapper to survive until after its child exits. If the kernel kills the wrapper or the entire cgroup, no process remains to produce that message. Gate mode also lacks the `--init` used by exec mode at `scripts/check-in-container.sh:66`.

The failure mechanism is inherent in the design. Whether the pinned image and deployed Docker configuration encounter it is unverified.

**Smallest fix:** Qualify the documentation as best-effort reporting when the wrapper survives and the counter is readable. Do not promise a diagnostic for every kill.

## Other checks

- **Stdin:** Reproduced the original failure without `<&0` and successful delivery with it. Neither Docker mode adds `-i`, so host stdin remains unattached as before.
- **TTY and PID 1:** The existing `-t` versus `--init` distinction remains. Explicit traps address the ordinary PID 1 default-signal concern. Actual Docker delivery remains unverified.
- **Wait and signals:** After `exec`, all three tested signals preserved the child’s trap exit code. The installation window is the exception described above.
- **Empty arrays:** Confirmed empty-array expansion under `set -u` on Bash 5.3.20. Older Bash versions were not tested.
- **Cgroup parsing:** No defect found in the new numeric maximum expression for ordinary integer counters. Actual v1/v2 mount visibility was not exercised.

No Docker, Cargo, or full-suite execution. Existing files were untouched.
