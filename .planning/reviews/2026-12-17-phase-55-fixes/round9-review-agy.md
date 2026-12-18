## CONFIRMED

1. **`answer_set_aside` over-matches pre-timer unbound-slot quarantines, and its test uses a nonexistent quarantine reason**
   - **Location:** [history_view.rs](file://crates/devflow-cli/src/history_view.rs#L600), [history_view.rs](file://crates/devflow-cli/src/history_view.rs#L631-L645), [history_view.rs](file://crates/devflow-cli/src/history_view.rs#L1287-L1288); cross-checked against [gates.rs](file://crates/devflow-core/src/gates.rs#L1503), [gates.rs](file://crates/devflow-core/src/gates.rs#L1604-L1623), [gates.rs](file://crates/devflow-core/src/gates.rs#L2428-L2439), [gates.rs](file://crates/devflow-core/src/gates.rs#L2546-L2555), [gates.rs](file://crates/devflow-core/src/gates.rs#L2586-L2595), [gates.rs](file://crates/devflow-core/src/gates.rs#L2661-L2669), [gates.rs](file://crates/devflow-core/src/gates.rs#L2745-L2755).
   - **Failing scenario:**
     - `answer_set_aside` checks `self.events.iter().any(|event| name(event) == "gate_answer_quarantined" && field(event, "gate_id") == Some(gate))` with no ordering check relative to `rate_limit_timer_fired` and no `reason` filter.
     - While a rate-limit gate `G` is still open, if a malformed JSON file carrying `{"gate_id": "<G>", ...}` (valid `GateId`, failing `GateAnswer` deserialization) lands in `G`'s answer slot, either the waiter (`Gates::set_aside_unbound`) or the timer itself (`Gates::rate_limit_timer_answer` -> `publish_answer_with_hook` -> `set_aside_slot_if_unbound`) runs `classify_answer` -> `Err("unparsable")` and `body_label` -> `G`, emitting `gate_answer_quarantined { "gate_id": "<G>", "reason": "unparsable" }` while leaving the gate open. The timer then publishes its valid answer and emits `rate_limit_timer_fired { "gate_id": "<G>", "outcome": "answered" }`.
     - Whenever the timer-only fallback path is read (before `gate_resolved` is emitted, or in a log without `gate_resolved`), `answer_set_aside` matches that earlier `"unparsable"` quarantine and returns `true`, causing `resolution()` to return `None` (`(not answered)`) and `launch_label()` to drop `"relaunch after rate limit"`.
     - Separately, the new test fixture at `history_view.rs:1287-1288` emits `"reason": "stopped"`, which `gates.rs` never produces: `set_aside_unclaimed` (`gates.rs:2549`) and `publish_answer_with_hook` (`gates.rs:1555`) both emit `"reason": "gate_closed"` (`REASON_GATE_CLOSED`).
   - **Fix shape:** Scope `answer_set_aside` to events **after** the matching `rate_limit_timer_fired` event and require `field(event, "reason") == Some("gate_closed")`. Change the test at `history_view.rs:1288` to `"reason": "gate_closed"` and add a positive control where an earlier `gate_answer_quarantined` with the same `gate_id` and `"reason": "unparsable"` precedes `rate_limit_timer_fired { "outcome": "answered" }` and still renders as a timer relaunch.

2. **`FsuidNobody::engage` ignores silent failure of `libc::setfsuid(NOBODY)`**
   - **Location:** [agent_result.rs](file://crates/devflow-core/src/agent_result.rs#L9151-L9162), [agent_result.rs](file://crates/devflow-core/src/agent_result.rs#L9188-L9205).
   - **Failing scenario:** Round 9 made `FsuidNobody::engage` return `None` when `chown` fails, so root without `CAP_CHOWN` (or without `nobody` mapped) skips the marker-first half instead of panicking. However, line 9203 calls `unsafe { libc::setfsuid(NOBODY) };` and unconditionally returns `Some(Self)`. Per Linux `setfsuid(2)`, `setfsuid` always returns the *previous* fsuid and silently leaves `fsuid == 0` on failure (for example, root with `CAP_CHOWN` and `CAP_DAC_OVERRIDE` but without `CAP_SETUID`). In that environment, `chown` succeeds, `engage` returns `Some(Self)` (`root_unguarded == false`), `std::fs::read(&capture)` succeeds as `fsuid 0` (`unreadable == false`), and `assert!(unreadable || root_unguarded)` at line 9158 panics.
   - **Fix shape:** Immediately after `unsafe { libc::setfsuid(NOBODY) };`, query the active fsuid with `unsafe { libc::setfsuid(u32::MAX) }`; if the returned value is not `NOBODY as libc::c_int`, return `None` (no restore needed since `fsuid` did not change).

3. **Timestamp inversion in `a_failed_rate_limit_timer_labels_no_relaunch` after Round 9's spacing edit**
   - **Location:** [history_view.rs](file://crates/devflow-cli/src/history_view.rs#L1224), [history_view.rs](file://crates/devflow-cli/src/history_view.rs#L1242).
   - **Failing scenario:** Round 9 moved `timer`'s timestamp from `DAY + 30` to `DAY + 60` (`line 1224`) to separate the timer from the abort at `DAY + 260`, but left the four-case loop's trailing `launched(DAY + 40, "plan")` (`line 1242`) unchanged. That places the relaunch 20 s *before* the `rate_limit_timer_fired` event that precedes it in the log, rendering `00:01` for the timer relaunch followed by a `00:00` launch and `last event 00:00` in the header. The assertions only pass because `View` scans by slice order and `duration` clamps negatives to zero.
   - **Fix shape:** Update `launched(DAY + 40, "plan")` at line 1242 to `launched(DAY + 70, "plan")` (or later than `DAY + 60`).

## SUSPECTED

Nothing suspected beyond the confirmed items above.

## RESIDUAL RISKS

- **[OPERATIONS.md](file://OPERATIONS.md#L923-L924):** "The warning it logs is a tracing event, shown only when `RUST_LOG` names a filter" is accurate for the default (`RUST_LOG` unset/empty), though a filter stricter than `warn` (such as `RUST_LOG=error` or `RUST_LOG=off`) also names a filter and suppresses the `tracing::warn!` event. Matches `main.rs:688`'s phrasing, so low impact.
