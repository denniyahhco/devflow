## CONFIRMED

1. **A fresh run inherits an earlier run’s relaunch label.** `launch_label` scans back to the previous `stage_launched` and filters for rate-limit relaunches before choosing the last resolution. I reproduced this through the history reader with a persisted event log: the timer answers a Plan gate, the operator aborts at the relaunch’s preflight gate, and the next `start` prints `Plan, relaunch after rate limit`. Bound the search to the current run and select the latest applicable gate resolution before classifying it. [history_view.rs:555](crates/devflow-cli/src/history_view.rs:555) · [commands.rs:1328](crates/devflow-cli/src/commands.rs:1328)

2. **History gives the timer credit for the operator’s answer.** The producer emits `rate_limit_timer_fired` for `failed` and `operator_answered_first`. The gate renderer treats either outcome as a timer relaunch and can use the attempt timestamp as the end of the wait. Both fixtures printed `relaunched by the rate-limit timer` even though `gate_resolved` named the operator. Use the claimed answer for attribution and timing. When only the timer event is present, describe its recorded outcome. [pipeline_gate.rs:1024](crates/devflow-cli/src/pipeline_gate.rs:1024) · [history_view.rs:636](crates/devflow-cli/src/history_view.rs:636)

3. **Rollover moves a FIFO into history, where `logs --attempt` can block on it.** I put a FIFO at the stdout capture path and verified that rollover renamed it to `*-stdout` and the attempt index offered it as attempt 1. The log reader then calls `std::fs::read` on that path, which waits for a FIFO writer. Reject non-regular captures before publishing them as retained stdout, and validate the file again when opening a kept attempt. [agent_result.rs:3887](crates/devflow-core/src/agent_result.rs:3887) · [attempt_index.rs:16](crates/devflow-cli/src/history_view/attempt_index.rs:16) · [history_view.rs:160](crates/devflow-cli/src/history_view.rs:160)

4. **The rollover tests miss both round 6 guards.** All three existing rollover tests passed when I moved the marker check back after the read. All three also passed when I independently removed the regular-file check. A marked unreadable regular file and an unmarked directory make the reads observable. In scratch tests, each fixture passed on the snapshot and failed with its corresponding mutation. Add those controls at `archive_denial_before_rollover`, where the read error is observable. [agent_result.rs:3736](crates/devflow-core/src/agent_result.rs:3736) · [agent_result.rs:8965](crates/devflow-core/src/agent_result.rs:8965)

5. **The timed-out close test checks the flag and leaves the promised line behavior untested.** The test ends before the reader consumes another chunk. A scratch control fed a split JSON line after the timeout and asserted the captured bytes. Restoring the old flag write produced only the suffix. Add that byte assertion and qualify the architecture’s claim that the detached reader discards input. After a failed close, the reader still owns the capture and keeps writing. [monitor.rs:860](crates/devflow-core/src/monitor.rs:860) · [monitor.rs:7307](crates/devflow-core/src/monitor.rs:7307) · [ARCHITECTURE.md:338](ARCHITECTURE.md:338)

## SUSPECTED

- A concurrent replacement of the capture path between `symlink_metadata` and `fs::read` could still make rollover open a FIFO. I did not reproduce that race. A nonblocking, no-follow open where supported, followed by checking and reading the same handle, would close that window. [agent_result.rs:3746](crates/devflow-core/src/agent_result.rs:3746)

## RESIDUAL RISKS

No additional residual risks identified in the reviewed paths. Verification covered focused tests and scratch controls. The full workspace suite was outside this review.
