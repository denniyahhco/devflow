# External review: fix/557-gate-answer-pickup-receipt (issues #557, #559, #560, #561)

Date: 2026-12-13. Lens: challenge. Lanes: codex (gpt-6.2-sol, high) and Antigravity (gemini-4-neon-high, high). The pi/DeepSeek lane was not run.
Target: `origin/develop...fix/557-gate-answer-pickup-receipt`. Each round reviewed a `git archive` snapshot. Every lane returned a review in every round (exit 0, non-empty output); none was dropped.

| Round | Reviewed | Outcome |
|---|---|---|
| 1 | whole branch at 96517ea | 2 blocking defects (both lanes), plus smaller ones. Fixed in d856eea, 225df19, b603197, 063ffc5 |
| 2 | delta 96517ea..063ffc5 | Round 1 fixes hold. New defects in the discard removal. Fixed in ee873a4, b6e997a, 706a10b, 15b6e23 |
| 3 | delta 063ffc5..15b6e23 | One regression (symlink_metadata on ordinary gate files), small test and doc gaps. Fixed in 1c712c7 |
| 4 | delta 15b6e23..1c712c7 | Two small points both lanes agreed on (cleanup report condition, ARCHITECTURE.md wording). Fixed in 4e7ce5e, which no lane has reviewed |

## Confirmed and fixed

- Round 1: `resolved_since` counted every `question_closed` naming the gate as taken, so a question that timed out without reading the answer made `gate answer` print "taken" (both lanes). Now only `aborted_by_operator` counts.
- Round 1: a receipt left by a failed append blocked `devflow start`, and `devflow discard` could not remove it (both lanes). Discard now removes it.
- Round 1: `write_pickup_receipt` returned a path after a failed write; the docs called the receipt durable.
- Round 2: discard could unlink a receipt while its question server was still closing (both lanes). Discard now refuses while the stage's ask lock is held or cannot be probed.
- Round 2: discard removed any `*.taken.json` (codex). It now removes only a name that rebuilds through `pickup_receipt_path`.
- Round 2: a failed receipt removal could exit 0 (Antigravity).
- Round 3: the `symlink_metadata` leftover check failed discards that used to succeed (codex). Reverted to `exists()`.
- Test gaps named in each round were closed where the behaviour is this branch's (see the commits).

## Residual risks, not fixed

- A question server killed between writing the receipt and replying to the agent: the answer reads as taken and the agent never got it. The claim file had the same property before this branch.
- A second writer confirmed by an earlier writer's receipt when the server is killed between removing the claim and unlinking the gate request (codex, round 1).
- An `events.jsonl` the CLI cannot read, or one that stays unwritable (then discard itself cannot record `run_discarded`).
- An event-log rewrite during the pickup re-checks; a gate-id collision reusing a stale receipt path.
- `devflow status` does not name a phase whose only leftover is a receipt; `devflow start` names it and points at discard.
- Discard scans the gates directory once: a receipt published after the scan, or a waiter registered after it, is not seen (codex, round 3). A FIFO at a lock path blocks the probe.
- A short receipt write followed by a failed append leaves no sign of the pickup. The runner's backstop records the abort `question_closed` even when its state write failed.
- `devflow cleanup`: no summary line after a sweep-only delete (by design, as for a per-phase removal), and none when the sweep errors.
- `exists()` reads a dangling symlink or an unreadable path as removed (unchanged from develop; codex round 4 reported it as the reverse of its round 3 finding).
- Test gaps left open: the stderr wording of the close is asserted on the formatter, not through `close_gate_recording`; the unprobeable-lock refusal and the failed-removal exit code have no test; the re-check loop is not counted through `pickup_after_write`.

Lane outputs: `review-codex.md`, `review-agy.md` and their `2`, `3`, `4` rounds beside this file, with each round's prompt.
