## CONFIRMED

1. **#592 is incomplete: a markerless Claude stream still becomes `RateLimited` from the stray Codex line, and now disagrees with the idle check.**
   `crates/devflow-core/src/agent_result.rs:2556` makes `capture_rate_limit_denial` return `NotDenied` for any `system/init` capture, but the Layer-1 cascade at `agent_result.rs:2756-2759` still falls from `parse_claude_event_result` into `parse_codex_event_result`:
   ```rust
   .or_else(|| parse_claude_event_result(&stdout))
   ...
   .or_else(|| parse_codex_event_result(&stdout))
   ```
   `parse_claude_event_result` returns `None` on a Claude stream whose last `result` has no marker and no `is_error` (or that has no `result` yet), because `classify_capture_denial` now says `NotDenied`. `parse_codex_event_result` then sees `turn.failed` via `is_codex_event_stream` (`agent_result.rs:635-640`) and returns `RateLimited` from the stray quota line. For the same bytes, `capture_rate_limit_denial` returns `NotDenied` while `evaluate_layer1` returns `RateLimited` — a D-16 disagreement and the #592 false positive surviving on the markerless path. The new test (`agent_result.rs:5641-5656`) only uses a success `result`, so `parse_claude_event_result` returns early and `parse_codex_event_result` is never exercised.

2. **An overlong line containing the only denial is silently dropped by the archive, while the classifier still reports `Denied`.**
   In `first_archivable_denial` (`agent_result.rs:3729-3738`), any line above `ARCHIVE_LINE_MAX_LEN` is skipped and the function returns `Ok(None)` if no later denial exists. The test itself constructs a valid denied event over the limit and asserts this loss:
   ```rust
   let overlong = padded(ARCHIVE_LINE_MAX_LEN + 1);
   ...
   assert_eq!(first_archivable_denial(overlong.as_bytes()).unwrap(), None, ...);
   ```
   (`agent_result.rs:9401`, `9420-9424`). That line is valid JSON with a `rejected` status, so `ParsedCapture::parse` / `classify_capture_denial` reads it as `Denied`, but both archive entry points (`archive_first_denial_event`, `archive_denial_before_rollover`) return `Ok(None)`, write no archive, no marker, and log nothing. D-13's "archive the first denial verbatim" silently loses a denial the classifier recognized; a padded/huge `rate_limit_event` is indistinguishable from no denial at the archive layer.

3. **CRLF line at the exact limit is misclassified as overlong (off-by-one on the newline allowance).**
   `ARCHIVE_LINE_MAX_LEN` is documented as the maximum line "without its newline" (`agent_result.rs:3627-3632`), and the read limit is `ARCHIVE_LINE_MAX_LEN + 1` (`3729`). With `\r\n`, `read_until(b'\n')` includes the `\r` as the `limit + 1`-th byte; the `\n` is not yet read, so for a line of exactly `ARCHIVE_LINE_MAX_LEN` JSON bytes followed by `\r\n`:
   ```rust
   if line.last() == Some(&b'\n') { line.pop(); }
   else if line.len() > ARCHIVE_LINE_MAX_LEN { capture.skip_until(b'\n')?; continue; }
   ```
   the `else` branch fires (`line.len() == ARCHIVE_LINE_MAX_LEN + 1`) and the line is skipped even though its payload is exactly the limit. Only CRLF at the boundary is affected, not LF, but it contradicts the stated "without its newline" limit and is untested.

## SUSPECTED

4. **The #592 guard is one-directional over two loose, non-exclusive stream predicates, so a mixed-shape capture can hide a real Codex denial and disagree with the verdict.**
   `is_claude_event_stream` (`agent_result.rs:1006-1011`) is true if any event is `type:"system", subtype:"init"`; `is_codex_event_stream` (`agent_result.rs:635-640`) is true if any event is `thread.started` or `turn.*`. Neither excludes the other. With the new arm at `agent_result.rs:2556`, a genuine Codex quota capture that also carries a stray `system/init`-shaped line (the same hook / nested-agent hazard #592 invokes for the Claude case) gets `CaptureDenial::NotDenied` in the monitor's idle path, so the idle timeout is recorded instead of suppressed; meanwhile `evaluate_layer1` reaches `parse_codex_event_result` and returns `RateLimited` — another D-16 split. Conversely, `detect_claude_stream_rate_limit` has no Claude-shape gate at all, so a raw Claude `rate_limit_event` line inside a Codex stream is still accepted as a denial. The fix picks Claude-shape precedence ad hoc inside the Codex fallback rather than making the stream-shape decision consistent across `classify_capture_denial` and `parse_codex_event_result`. (The trigger requires a mixed-shape capture; the asymmetry in the code path is certain, the real-world frequency is speculation.)
