## CONFIRMED

### 1. `monitor.rs:860-867` — the round-6 revert reopens unbounded `pending` growth on a timed-out close, and the docs still claim it is bounded

At `crates/devflow-core/src/monitor.rs:860-867` the timeout branch now leaves `closed` unset:

```rust
if started.elapsed() >= wait {
    // Re-review 5: the flag stays unset. ...
    return CaptureClose { closed: false, pending_bytes_appended: false };
}
```

The reader is already detached by `StreamThreads::join_within` (`monitor.rs:786-819`, dropping unfinished handles before calling this), still holds `capture: Arc<Mutex<Option<File>>>` with `Some(file)`, and runs for the lifetime of the `devflow __runner` process. After the timeout, every newline-less chunk from an escaped descendant goes through `publish_unterminated_bytes` (`monitor.rs:901-909`):

```rust
if closed.load(Ordering::Acquire) { return; }
pending.lock()...extend_from_slice(chunk);
```

With `closed == false` this grows `pending` forever. The failure scenario is the only way this timeout branch is reached: the reader holds the capture lock blocked in a write. Once it unblocks, an escaped process holding stdout can stream an unterminated line (or never-ending JSON) and the runner's memory grows without bound until the runner exits. This is distinct from the named item-7 tail-loss residual: it is the item-6 bounded-memory property, which round 5 satisfied on this path and round 6 removed.

The comment above `publish_unterminated_bytes` (`monitor.rs:893-900`) still says:

> `nothing reads pending after the close, so a detached reader that kept extending it would grow it for as long as an escaped process writes, as ARCHITECTURE.md says it does not. ... a chunk read as the close lands can still reach pending once, which bounds it.`

and `ARCHITECTURE.md:341` still says:

> `The detached reader keeps draining the pipe, discarding what it reads, until the runner exits.`

Both are false for the timed-out-close path restored here. Note also the round-6 code comment itself (`monitor.rs:861-863`) says the opposite of `ARCHITECTURE.md:341`: the reader “keeps writing whole lines”.

Fix shape: keep a close-succeeded/close-gave-up flag set on both exits of `close_shared_capture`, and give the reader a separate "line head lost" state so that after a timed-out close it stops extending `pending` and drops the remainder of the in-progress line through the next newline instead of writing a tail alone. Either bound or discard, but do not leave `pending` growing for the runner's life.

### 2. `monitor.rs:7332-7337` — the new test asserts the flag, not the behaviour the flag is supposed to protect

The round-6 test change is:

```rust
// #584 item 6, re-review 5: a close that gave up leaves the flag unset, so the
// reader, which still owns the capture, writes whole lines and never a tail.
assert!(
    !flag.load(Ordering::Acquire),
    "a timed-out close must not set the discard flag"
);
```

This only tests an internal `AtomicBool` value. It never runs the reader after the timed-out close: it joins the helper and returns. It would pass under any implementation that leaves the flag false, including one that still writes a tail alone or grows `pending` forever. It would also fail a correct alternative fix that sets the flag but makes the reader drop the whole partial line through its newline.

Fix shape: add a test that drives the real reader (or the publish/complete-line sequence) through a timed-out close and then feeds chunks `head`, `tail\n`, `head2`, `tail2\n`, asserting the capture contains complete lines (never `tail2\n` alone) and that `pending` stays bounded / does not accumulate after the close. That is the actual property round 6 claims to restore.

### 3. `agent_result.rs:3743-3751` — the rollover archive guard has no test or negative control

The two new guards in `archive_denial_before_rollover`:

```rust
if denial_archived_marker(capture).try_exists()? {
    return Ok(None);
}
match std::fs::symlink_metadata(capture) {
    Ok(meta) if meta.is_file() => {}
    Ok(_) => return Ok(None),
    ...
}
```

are covered by no test. Every existing rollover test uses a regular, readable capture: `a_denial_left_by_a_crashed_stage_is_archived_at_rollover` (`agent_result.rs:8965`), `identical_uuidless_denials_in_two_captures_are_both_archived` (`:9008`), and `a_retried_failed_rollover_archives_the_denial_once` (`:9047`) all return `None` under both the old and new ordering because the marker is checked eventually and the capture is regular. Deleting lines 3743-3751 and restoring the old read-then-marker order leaves the whole suite green. The handoff plan requires a named test failing before and passing after for every behaviour fix.

Fix shape: a test with a marker and a directory (or unreadable file) at the capture path calling `archive_denial_before_rollover` directly and asserting `Ok(None)` with no error/warning; before the fix `std::fs::read` returns `EISDIR`/`EACCES`. For the non-regular half, a FIFO test with a bounded thread timeout shows the old code blocks where the new code returns at once.

### 4. `agent_result.rs:3656` — the twin stage-end reader still reads a non-regular capture unconditionally

The guard was added only to the rollover helper. Its twin `archive_first_denial_event` still starts with:

```rust
let bytes = match std::fs::read(capture) {
```

with no `symlink_metadata`/regular-file check, and it is called at stage end from `monitor.rs:1757-1764`:

```rust
if capture_final
    && let Err(err) = crate::agent_result::archive_first_denial_event(... &stdout_file, ...)
```

If the capture path `.devflow/phase-NN-stdout` is replaced by a FIFO (an escaped agent can unlink the path and `mkfifo` it; the runner's open descriptor survives on the old inode), `std::fs::read` opens the FIFO for reading and blocks indefinitely, hanging `run_stage` with no timeout. A symlink there is followed outside the project. The rollover guard does not help because the stage-end call happens first and the rollover only runs on the next launch. This is the "helper applied to one path but not its twin" gap.

Fix shape: factor the marker/regular-file dance into one helper and use it in both `archive_denial_before_rollover` and `archive_first_denial_event`.

### 5. `pipeline_launch.rs:1925` and `:1929` — the stale-doc fix is incomplete for the very struct it edited

Round 6 updated the struct and `StageLaunch` comments (`:1920-1922`, `:1964-1965`) to say the handoff is “a denial or a utilization hop”, but the field docs on the same struct still say:

```rust
/// The agent that hit the rate limit.
pub(crate) from: AgentKind,
...
/// The rate-limit reason the handoff followed, when the outcome gave one.
pub(crate) rate_limit: Option<String>,
```

`utilization_relaunch` (`pipeline_gate.rs:341-350`) constructs `HandoffRelaunch { from: left, to: new, rate_limit: None, reason: HandoffReason::Utilization }`. So for a utilization hop `from` is the agent whose stage reached the threshold, not one that hit a rate limit, and `rate_limit` is always `None`. `failed_start`'s own doc at `pipeline_launch.rs:1728` also still says the two paths share “the keys and reason text `fail_over_on_rate_limit` has always written”, which is false once the reason text branches on `HandoffReason::Utilization` (`:1744`).

Fix shape: reword the two field docs (e.g. “the agent the handoff left” / “the denial's reason when the handoff followed one, `None` for a utilization hop”) and correct the `failed_start` comment. The round-6 doc item is not done while these remain.

## SUSPECTED

### `history_view.rs:591` — the unscoped timer fallback survives the “another gate” fix

The round-6 same-gate restriction only applies inside the `if let Some(resolved)` branch (`:570-590`). Immediately after it, the fallback remains:

```rust
if any(&|event| name(event) == "rate_limit_timer_fired") {
    return format!("{stage}, relaunch after rate limit");
}
```

That still matches a timer from any gate in the window, with no `same_gate` and no resolution check. It is reached whenever the window has a `rate_limit_timer_fired` but no `gate_resolved` with `action == "relaunch"` and `gate_kind == "rate_limit"` — e.g. a resume after a runner died between the timer's answer write and the gate claim, or logs where the resolved event's `gate_kind` is absent. In those cases a later advance/handoff launch can still be labelled “relaunch after rate limit” from an older gate's timer. I did not construct a production event sequence where the label is wrong (a timer only comes from a reset-named rate-limit gate, so the label is often defensible), hence suspected rather than confirmed; scope the fallback to a gate that the launch's own events tie to it, or delete it if unreachable.

### `history_view.rs:1159-1162` — the negative control for the `Cause:` split is a synthetic context

The g8 context in `a_rate_limit_kind_gate_without_a_reset_reads_as_a_usage_limit` is

```
"... Utilization reached rotate_at_utilization (0.95 >= 0.90) and every fallback member was refused. Cause: the agent said the limit resets at 2026-12-09 03:20 UTC"
```

`handle_utilization_exhausted` (`pipeline_outcomes.rs:246-260`) emits no `Cause:` clause at all, and a real rate-limit gate's `Cause:` is normally `rate limited until <retry>` (`agent_result.rs:2766`). So the test guards a shape the utilization path does not produce. A Claude rate-limit `message` used raw as `retry` (`agent_result.rs:291`) could contain “the limit resets at”, so this is plausible but not the ordinary gate shape. Low confidence; the positive control in g9 (`history_view.rs:1296-1303`) is real-shape and does protect the reset-before-`Cause:` path.

## RESIDUAL RISKS

- No additional residual beyond the supplied list, except the pre-existing symlink/FIFO hazard on the stage-end archive path is now *asymmetric* (rollover guarded, stage end not) — reported as finding 4, not as a separate residual.
- `archive_denial_before_rollover` still has a TOCTOU window between `symlink_metadata` (`agent_result.rs:3746`) and `std::fs::read`/`std::fs::metadata` (`:3752`, `:3758`): a path swapped to a FIFO or symlink after the check is still followed. This is a narrow race, not introduced by round 6 except that the new check may create a false sense of protection.
- The marker-first reordering has no crash or deletion guard of its own: if a marker is left beside a path that is later reused by a new capture, the new capture's denial is skipped at rollover. I could not find a rollover sequence that leaves that marker next to a fresh capture without the line-3891 cleanup or line-3981 removal clearing it, so I am listing it only as a risk of the design, not a defect.
