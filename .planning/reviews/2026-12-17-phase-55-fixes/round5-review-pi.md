## CONFIRMED

### 1. The give-up branch's new `closed` flag corrupts lines in the capture the reader is still writing

- `crates/devflow-core/src/monitor.rs:860-867` — `close_shared_capture` now sets `closed.store(true)` when the capture lock was held for the whole `wait`, and returns `CaptureClose { closed: false, ... }`. No `*slot = None`: the capture file stays `Some(file)` in `SharedCapture`.
- The reader is detached and keeps running. `complete_stream_line` (`monitor.rs:987-1012`) still locks that slot and calls `write_capture_line(&mut slot, &line)` (`monitor.rs:1010`); nothing there checks `closed`.
- Meanwhile `publish_unterminated_bytes` (`monitor.rs:901-909`) now drops every no-newline chunk because `closed` is true. `drive_stream_io` reads via `BufReader::new(child_stdout)` (8 KiB buffer, `monitor.rs:1184-1195`), so a line longer than one `fill_buf` (or written in several writes) and arriving after the timeout has its first chunks silently dropped. When the chunk containing `\n` arrives, `complete_stream_line` writes only that suffix as a line (`pending` was emptied by the reader's own blocked `complete_stream_line` at the moment the close timed out, so it is empty here).

Failing scenario: the capture write blocks > `wait` (the exact condition this branch exists for), the close gives up and sets `closed`, the escaped process keeps emitting a >8 KiB JSONL line (an assistant message or tool result). Before this delta the whole line was accumulated in `pending` and written whole; now the capture receives only its tail — an invalid JSON line. This capture is not merely "growing": `advance_with` immediately evaluates it after `run_stage` returns (`pipeline_launch.rs:4149-4150`), and the next launch's rollover reads it (`agent_result.rs:3877`, `archive_denial_before_rollover`). A truncated denial line fails `first_archivable_denial`'s parse, so the denial is dropped; a truncated verdict/assistant line can flip Layer 1's verdict fail-closed.

The stated rationale is also false: `monitor.rs:861` says "nothing drains `pending` after a close that gave up", but the reader drains it at EOF (`monitor.rs:1235-1246`) and on every newline via `complete_stream_line`. And `monitor.rs:738-741` ("Set by `close_shared_capture` once it has taken the capture") and `monitor.rs:892-896` ("Once the close has taken the capture (`closed`)") now describe the opposite of the code.

The test added in this diff (`monitor.rs:7326-7339`) only asserts the flag is set; it does not have a reader run after the give-up, so it cannot see the truncation.

Fix shape: either keep `closed` meaning "capture taken" and bound only that path (leave pending intact on give-up), or — matching `ARCHITECTURE.md:341` ("The detached reader keeps draining the pipe, discarding what it reads") — make the give-up reader discard *complete* lines too by passing `closed` into `complete_stream_line`/skipping `write_capture_line` when the capture was not taken, so no half line is ever committed. Either way, empty `pending` at the timeout and update the three doc comments.

### 2. The `named_reset` fix has no positive control for a real generated context, so a wrong fix passes the suite

- `crates/devflow-cli/src/history_view.rs:412-417`: `let generated = context.split(" Cause: ").next().unwrap_or(context);`
- Every real rate-limit gate context DevFlow writes ends its lead with ` Cause: ` (`crates/devflow-cli/src/pipeline_outcomes.rs:331` and `:344`; far/near leads at `:325-345`). So the generated reset clause is *always* in the text before the separator in production.
- Yet no test in `history_view.rs` feeds such a context: `a_rate_limit_gate_fired_line_names_its_cause` (`history_view.rs:1179-1207`) uses a hand-written context with the reset and **no** ` Cause: `; the round-5 test (`history_view.rs:1140-1160`) has g8 only as the negative case.
- Therefore a mutation like `if context.contains(" Cause: ") { return None; }` (or splitting at the wrong boundary) passes both tests: g8 still yields `None` → "usage limit", g7 and g9 have no ` Cause: ` → still `Some`. Every real rate-limit gate that named a reset would then display "usage limit" / "relaunch after usage limit" in history, and nothing would fail.

Fix shape: add a `gate_fired` event with a context of the real shape (`"...; the limit resets at 2026-12-09 03:20 UTC. Cause: rate limited until 179..."`, built via `rate_limit_gate_context`/literal) and assert both the gate line `rate limited, resets 03:20` and the launch label `relaunch after rate limit`, alongside the negative `Cause:`-quoted case.

### 3. `find` → `rfind` (`history_view.rs:572`) is an unverified behaviour change

The round-5 test has exactly one matching `gate_resolved` (`history_view.rs:1152`) in the window between `launched(DAY + 10, "plan")` (`:1140`) and `launched(gate_at + 600, "code")` (`:1156`). `find` and `rfind` return the same event; reverting `rfind` to `find` leaves the entire test unchanged and green. Yet the line changes which gate labels a launch whenever two `gate_resolved` (`action=relaunch`, `gate_kind=rate_limit`) events fall in one window (e.g., a relaunch deferred by a pause/stop that emitted no `stage_launched`, then a second relaunch): the earlier gate naming a reset and the later naming none now flips the label from "rate limit" to "usage limit" (or vice versa).

Fix shape: either drop the unrequested change or add a case with two relaunch resolutions in one window (first naming a reset, second not) asserting the label follows the one that caused the launch, plus the reverse-order control.

### 4. The round-5 doc-comment fix is wrong and contradicts the same comment and the test

`crates/devflow-cli/src/pipeline_outcomes.rs:189-190` says "The context leads with its own line"; `:193-194` (changed in round 5) says "this context leads with the two resume commands, then its own answer list (#575), so a display cut keeps the commands." The actual context (`:212-220`) starts with `[never-silent] Utilization reached rotate_at_utilization ...`, then the rotation clause, then `Nothing relaunches by itself; once this runner has ended, ...` before the two commands; `pipeline_gate.rs:4288-4295` asserts `gate.context.starts_with("[never-silent] Utilization reached ...")`. So the new sentence is false about what leads, and "so a display cut keeps the commands" is not implied by ordering: the reading and clause precede the commands inside the cut; what actually keeps them is the length assertion at `pipeline_gate.rs:4320-4330`. The round-4 "stale doc comment" item is therefore still stale in a new way. Fix shape: say "the two resume commands precede its own answer list" (not "leads with"), and cite the display-budget test for the cut claim.

### 5. Missed stale doc on `StageLaunch.relaunch` after the utilization hop was added

`crates/devflow-cli/src/pipeline_launch.rs:1961-1963`: "The rate-limit handoff this launch relaunches the stage after, set only by [`fail_over_on_rate_limit`]." (and `:1919-1922` "The rate-limit handoff ... (SUPV-02)"). Since #583, `relaunch_after_handoff` (`pipeline_launch.rs:2630-2656`) sets it for utilization hops too, called from `pipeline_gate.rs:321` (transition) and `:630` (loop-back) with `utilization_relaunch` (`pipeline_gate.rs:341-352`); the round-5 test at `pipeline_gate.rs:4421-4433` exists precisely because those launches now carry it. Fix shape: update both doc comments to name `relaunch_after_handoff` and both `HandoffReason`s.

## SUSPECTED

- **`pipeline_gate.rs:4421-4433` asserts only `(relaunch.from, relaunch.to)`, not `relaunch.reason`.** The comment says the point is that "a start the runner cannot make names the hop", but `failed_start` (`pipeline_launch.rs:1737-1755`) chooses the wording "after a utilization handoff" vs "after the rate limit: …" from `HandoffReason`. If `utilization_relaunch` (`pipeline_gate.rs:341-352`) were changed to `HandoffReason::RateLimited` with `rate_limit: None`, this test still passes and a failed loop-back launch would report "after the rate limit: no reason given". Add `assert_eq!(relaunch.reason, HandoffReason::Utilization)` (or drive a failing spawn through the loop-back path).
- **`a_capture_create_that_fails_keeps_the_marker` (`monitor.rs:3715-3743`) asserts only `is_err()`.** It does not assert the error is the capture-create failure, so if `run_stage` grew an earlier failure (or `ensure_devflow_dir` failed) the test would pass with the marker untouched even if the remove-before-create order returned. The fixture makes `.devflow` first, so today the path reaches `spawn_stage_agent`, but the test would be stronger matching the `EISDIR`/path in the error. Not verified by running.
- **Speculation:** two `gate_resolved` relaunch events in one window could include a later one that was *not* the cause of the launch (e.g., a duplicated or post-failure answer); `rfind` would then label from the wrong gate. Without the intended semantics written down, the switch from `find` is unjustified.

## RESIDUAL RISKS

- The give-up reader still appends complete lines to the kept capture indefinitely (nothing in this delta bounds the capture file, only `pending`); this is adjacent to the known item-8 / detached-reader residuals, and `ARCHITECTURE.md:341` already claims the reader discards what it reads, which the code only does once the capture was actually taken (`write_capture_line` is a no-op only when `slot` is `None`).
- The reader/writer coupling on the literal `" Cause: "` separator (`pipeline_outcomes.rs:331,344` vs `history_view.rs:413`) is textual with no shared constant; any future change to the writer's separator silently turns every resetting rate-limit gate's history label into "usage limit". Not a defect in this diff (all current writers use the exact string), but a fragility introduced by keying the parse on prose.
- No other residual beyond the known list was found. Verification was by source reading (no `cargo` run; the workspace had no build cache).
