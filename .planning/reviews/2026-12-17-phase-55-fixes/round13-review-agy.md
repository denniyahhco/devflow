## CONFIRMED

### 1. Diff B (`#592`) is incomplete in `evaluate_layer1` and breaks D-16 agreement for marker-less or pre-`result` Claude streams
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L2556): `None if is_claude_event_stream(&capture.events) => (CaptureDenial::NotDenied, None),`
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L1692): `let last_result = last_top_level_result(&capture.events)?;` and [L1739](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L1739): `held_success`
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L2756-L2759): `.or_else(|| parse_claude_event_result(&stdout))` falls through to `.or_else(|| parse_codex_event_result(&stdout))`
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L735-L737): `parse_codex_event_result` gates only on `if !is_codex_event_stream(events)` — it has no `!is_claude_event_stream(events)` check.

**Failure mode:** Take a Claude stream (`system`/`init` present) containing a stray Codex `turn.failed` quota line and either (a) a marker-less final `result` (`is_error: false`, which `parse_claude_event_result` intentionally returns `None` on to defer to Layer 2) or (b) no `result` event yet (e.g., process exited/crashed mid-turn with no torn JSON line):
1. `parse_claude_event_result` returns `None`.
2. `evaluate_layer1` falls through to `parse_codex_event_result`, where `is_codex_event_stream` matches `"turn.failed"` ([L639](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L639)) and returns `Some(AgentStatus::RateLimited)`.
3. On those exact same bytes, `capture_rate_limit_denial` hits the new `is_claude_event_stream` guard at [L2556](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L2556) and returns `CaptureDenial::NotDenied`.

`#592` still reproduces whenever `parse_claude_event_result` defers (`None`), and the verdict (`RateLimited`) and idle check (`NotDenied`) disagree for the same bytes (violating D-16). The new test [a_codex_turn_failed_inside_a_claude_stream_is_not_a_denial](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L5640-L5677) missed this because it called `parse_claude_event_result` instead of `evaluate_layer1` and included `MARKER_SUCCESS`.

### 2. Diff B regresses Codex captures that carry a `system`/`init`-shaped line: hides real Codex quota denials on the idle path and breaks D-16
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L1006-L1011): `is_claude_event_stream` returns `true` if *any* parsed JSON line anywhere in the capture has `"type": "system"` and `"subtype": "init"`.
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L2556): `None if is_claude_event_stream(&capture.events) => (CaptureDenial::NotDenied, None),`
- [monitor.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/monitor.rs#L343), [L1990-L2031](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/monitor.rs#L1990-L2031), [L2096-L2128](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/monitor.rs#L2096-L2128): Codex runs under `CAPTURE_IDLE_TIMEOUT_SECS`, and `fire_idle_timeout` / `withdraw_denial_suppression_unless_denied` suppress the `IdleTimeout` side-channel record only when `capture_rate_limit_denial` returns `CaptureDenial::Denied`.

**Failure mode:** Take a real Codex capture (`thread.started`, `turn.started`, ..., terminal `turn.failed` with `"You've hit your usage limit. Try again at 3:36 PM."`) that also contains one `{"type":"system","subtype":"init",...}` line (the exact symmetric mechanism `#592` cites: a hook or nested `claude -p --output-format stream-json` writing to stdout):
- Before `c97f454`: `classify_capture_denial` returned `CaptureDenial::Denied`, agreeing with `evaluate_layer1` (`RateLimited`).
- After `c97f454`: `classify_capture_denial` returns `CaptureDenial::NotDenied` at [L2556](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L2556). If Codex goes silent and hits `CAPTURE_IDLE_TIMEOUT_SECS`, the monitor writes an authoritative `IdleTimeout` record ([monitor.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/monitor.rs#L2031)), which `parse_idle_timeout_side_channel` ([agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L2748)) makes permanent and terminal — hiding the real Codex quota denial and preventing failover/auto-resume.
- Meanwhile, if Codex exits before the idle timeout, `parse_claude_event_result` returns `None` (no Claude `type: "result"` at [L1692](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L1692)) and `evaluate_layer1` falls through to `parse_codex_event_result` → `Some(AgentStatus::RateLimited)`. Verdict (`RateLimited`) and idle check (`NotDenied`) disagree on identical bytes (D-16).

### 3. Diff B excludes only Claude streams; Antigravity and OpenCode captures remain exposed to stray Codex `turn.failed` quota lines (with a stale-success wrong-advance hazard on Antigravity)
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L2556-L2560): only `is_claude_event_stream` is excluded before `codex_final_quota_denial`.
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L1776-L1780) (`is_antigravity_event_stream`, matches `"event": "init"`) and [L859-L871](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L859-L871) (`is_opencode_event_stream`, matches `"step_start"` / `"step_finish"` / `"error"` with `error.name`) both have `is_claude_event_stream == false`.
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L2757-L2760): `parse_antigravity_event_result` precedes `parse_codex_event_result`, while `parse_opencode_event_result` follows it.
- [monitor.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/monitor.rs#L340-L344): both Antigravity (`DEFAULT_IDLE_TIMEOUT_SECS`) and OpenCode (`CAPTURE_IDLE_TIMEOUT_SECS`) are supervised by the idle timeout monitor.

**Failure mode:**
- **Antigravity:** With a stray Codex quota `turn.failed` inside an Antigravity capture that already emitted an `event: "result"` `SUCCESS` turn, `capture_rate_limit_denial` returns `CaptureDenial::Denied` while `evaluate_layer1` returns `Some(AgentStatus::Success)` via `parse_antigravity_event_result` (D-16 disagreement). If Antigravity later stalls and trips idle timeout, `fire_idle_timeout` ([monitor.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/monitor.rs#L1990-L2003)) sees `Denied`, suppresses the `IdleTimeout` side-channel record, and kills the child; `withdraw_denial_suppression_unless_denied` ([L2096-L2099](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/monitor.rs#L2096-L2099)) also sees `Denied` and writes no record; `evaluate_layer1` then returns the earlier turn's `Success` (or falls through to Layer 2 partial commits), silently advancing a killed stage.
- **OpenCode:** Because `parse_codex_event_result` runs ahead of `parse_opencode_event_result` at [L2759-L2760](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L2759-L2760), a stray Codex quota `turn.failed` inside a successful OpenCode stream causes both `capture_rate_limit_denial` (`Denied`) and `evaluate_layer1` (`RateLimited`) to overturn the OpenCode stage.

### 4. Diff A has a 1-byte CRLF boundary off-by-one in `first_archivable_denial` (low severity)
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L3630-L3633): `/// The longest capture line, without its newline, the denial archive reads (round 12).` (`ARCHIVE_LINE_MAX_LEN = 1 << 20`).
- [agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L3729-L3738):
  ```rust
  let limit = ARCHIVE_LINE_MAX_LEN as u64 + 1;
  if capture.by_ref().take(limit).read_until(b'\n', &mut line)? == 0 {
      return Ok(None);
  }
  if line.last() == Some(&b'\n') {
      line.pop();
  } else if line.len() > ARCHIVE_LINE_MAX_LEN {
      capture.skip_until(b'\n')?;
      continue;
  }
  ```

**Failure mode:** On a CRLF-terminated (`\r\n`) line with exactly `ARCHIVE_LINE_MAX_LEN` (1,048,576) payload bytes, `\n` sits at byte 1,048,578. `take(1_048_577).read_until(b'\n', &mut line)` stops after `\r` with `line.last() == Some(&b'\r')` and `line.len() == ARCHIVE_LINE_MAX_LEN + 1`, so it enters the `else if` branch, skips `\n`, and drops the line instead of parsing it. (Shorter CRLF lines parse because `serde_json` ignores trailing `\r`, though `\r` remains in `line` and affects the FNV-1a key; that part predates `7e3b0bb`.)

## SUSPECTED

None.

---

**Other checks on Diff A (`45e77b1..7e3b0bb`) that found no bug:**
- **Exact 1 MiB LF and EOF boundaries** ([agent_result.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L3729-L3738)): `ARCHIVE_LINE_MAX_LEN` bytes + `\n` reads `1_048_577` bytes, pops `\n`, parses cleanly, and leaves `BufReader` at the next line; `ARCHIVE_LINE_MAX_LEN` bytes at EOF without `\n` reads `1_048_576` bytes, bypasses `else if`, and parses cleanly; `ARCHIVE_LINE_MAX_LEN + 1` bytes (with `\n` or at EOF) hits `else if`, invokes `capture.skip_until(b'\n')?` without allocating, and resumes cleanly at the next line or EOF.
- **Inventing a denial from a truncated overlong line:** Not possible — any line longer than `ARCHIVE_LINE_MAX_LEN` hits `else if` and `continue`s before `serde_json::from_slice`, and `skip_until(b'\n')` discards the entire remainder of that line through `\n`.
- **Skipped line holding the only denial:** If a `rate_limit_event` denial itself exceeds 1 MiB, `first_archivable_denial` returns `Ok(None)` silently (unarchived, unmarked) while `read_capture` still classifies it; given ~1 KiB `rate_limit_event` lines, this matches the documented trade-off ([L3630-L3633](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L3630-L3633)).
- **Test coverage note (non-bug):** Replacing `a_denial_at_the_start_of_a_huge_capture_is_archived` with [an_overlong_capture_line_is_skipped_by_the_denial_archive](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L9394-L9432) leaves the file-level wrappers (`archive_first_denial_event`, `archive_denial_before_rollover`) untested against regressing to a whole-file read (only `first_archivable_denial` is guarded by `FailingRead` at [L9453](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-core/src/agent_result.rs#L9453)), and `ARCHIVE_LINE_MAX_LEN + 1` only exercises `skip_until` over a single `\n` byte rather than across multiple `BufReader` buffer refills.
- [pipeline_outcomes.rs](file:///tmp/claude-1000/s/134088091976/scratchpad/r13/snapshot/crates/devflow-cli/src/pipeline_outcomes.rs#L206-L213) hunk in Diff A is comment-only.
