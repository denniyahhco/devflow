## CONFIRMED

1. **The user-facing docs now state the opposite of the new rule for Codex captures.** `OPERATIONS.md:897-904` says without qualification: “A Codex stage whose final `turn.failed` carries one of Codex's quota messages … is rate-limited, not failed”, and `README.md:117` says “A Codex `turn.failed` that carries one of Codex's quota messages counts as a rate limit too.” After `codex_owns_capture` (`crates/devflow-core/src/agent_result.rs:650-655`), a Codex capture holding any Claude `system/init`, Antigravity `event:"init"` or OpenCode marker no longer reaches either the verdict or the idle denial check. The accepted cost is silent in both docs. The source doc at `agent_result.rs:2588` is also stale: “`None` for a capture Codex did not open” — ownership is no longer “opened first”; it is now exclusivity.

## SUSPECTED

None beyond the filed issues.

## What I checked

- **Single-agent captures:** compared `codex_owns_capture` against native event shapes for Codex, Claude, Antigravity, OpenCode, pi and hermes. The only predicate change from `5956ae2` is codex-event-first plus a later foreign marker flipping ownership `true → false`; nothing native to any single agent carries another agent's marker. Live `codex-cli 0.178.0` emitted `{"type":"error","message":"…"}` (no nested `error.name`), so it does not trip `is_opencode_stream_event`; archived Codex captures contain only `thread.started`/`turn.*`/`item.*`; OpenCode errors carry `error.name`; Antigravity uses `event`; Claude stream uses `system/init`. No real single-agent capture changes classification versus `7e3b0bb`.
- **D-16 agreement:** `parse_codex_event_result` and `codex_final_quota_denial` both gate on the same `codex_owns_capture`, and `parse_claude_event_result` and the idle check share `classify_capture_denial`. New disagreements trace only to the prose fallback or a Claude `rate_limit_event` inside a Codex capture (#598, filed). The `system/hook_started`-before-`init` partial-slice case is also mixed-capture shape guessing (#598, filed); complete captures containing `system/init` are fixed.
- **Archive arithmetic:** walked `first_archivable_denial` (`agent_result.rs:3741-3775`) at the boundaries: `MAX`/`MAX+1` content with LF and CRLF, `take(MAX+2)` truncation before LF, `terminated` vs unterminated lone CR, and `skip_until` after an overlong unterminated line. The `terminated && line.last() == \r` test makes the lone-CR case skip correctly, and an exactly-limit CRLF line is still accepted without letting a `MAX+1` line through. No arithmetic defect found.
