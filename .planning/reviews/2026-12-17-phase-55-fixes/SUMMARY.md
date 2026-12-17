# External re-review of the Phase 55 post-review fixes

Delta under review: `6611128..52b0e60` on `feature/phase-55` (the fixes approved in
`55-POST-REVIEW-FIXES.md`). Lens: challenge. Each round ran on a `git archive` snapshot of the
commit it names; the prompt and every lane's output are kept here as `roundN-*`.

## Rounds

| Round | Reviewed | Lanes returned | Lanes not run | Outcome | Fixed in |
|---|---|---|---|---|---|
| 1 | 6611128..b3f0ac5 | codex, agy | pi: SKIPPED (DeepSeek peak hours) | findings | 70faba6 |
| 2 | ..70faba6 | codex, agy, pi | | findings | 096349d |
| 3 | ..096349d | codex, agy, pi | | findings | 2dbebe1 |
| 4 | ..2dbebe1 | codex, agy, pi | | findings | b4eeb25 |
| 5 | ..b4eeb25 | codex, agy, pi | | **regression** (all three lanes): b4eeb25 set the reader's discard flag on a timed-out close, so the reader wrote a line's tail alone | 3b903c4 (reverted) |
| 6 | ..3b903c4 | codex, agy, pi | | findings (test gaps, twin reader path, docs) | d455b35 |
| 7 | ..d455b35 | codex, agy | pi: SKIPPED (DeepSeek peak hours) | findings: the `resolution()` twin of the round-6 timer fix; test gaps | 4acd44c |
| 8 | ..4acd44c | codex, agy | pi: SKIPPED (DeepSeek peak hours) | findings: a set-aside timer answer still credited; test and doc gaps | 2049c39 |
| 9 | ..2049c39 | codex, agy | pi: SKIPPED (DeepSeek peak hours) | **regression in the round-8 fix**: the set-aside check matched any quarantine for the gate | 7b6061a |
| 10 | ..7b6061a | codex, agy | pi: SKIPPED (DeepSeek peak hours) | no production regression; test-guard and doc gaps | 52b0e60 |
| 11 | ..52b0e60 | codex, agy | pi: SKIPPED (DeepSeek peak hours) | no regression in its fix delta; new findings on the wider delta, not fixed (below) | open |

A first round-8 run is void: the round-7 fix commit was refused by a hook (its message named the
skipped lane's provider), HEAD stayed at d455b35, and both lanes reported an empty fix diff. Its output
was overwritten by the valid rerun on 4acd44c. Since then each round checks that the head moved and the
fix diff is non-empty before it launches.

## Verification of each fix

Every behaviour fix in rounds 5-10 has a named test and a red check by mutation; the outputs are in
`red-checks/` (`red-rereviewN.txt` holds the mutations for the round-N fixes). The item-9 marker-first
check under root was run in the pinned container (uid 0): green on the fix, red with the marker check
moved after the read (`container-r7-*.txt`, `container-r10-green.txt`). `scripts/check.sh all` passed
before each commit; last at 52b0e60: 3545 tests passed, 58 skipped.

## Open after round 11 (not fixed)

Operator decision, 2026-12-17: finding 1 is deferred to #591. Findings 2-6 are approved to fix and not started;
see "Round-11 follow-up batch" in `55-POST-REVIEW-FIXES.md`.

From codex on the wider delta. Neither was reproduced here.
1. **Infra failure counted twice on a utilization hop whose relaunch fails.** `settle_relaunch_error` →
   `handle_infra_outcome` counts one infra failure and opens a gate; if that gate times out, the runner's
   `recover_failed_advance` counts another. The rate-limit failover path already worked this way; #583
   extended it to utilization hops. It is reached only when that gate times out (72 h by default).
2. **#575 answer list beyond the 450-character display.** The utilization gate puts the resume commands
   before the answer list on purpose, so that a display cut keeps the commands. With two refused members, the
   answers fall past `GATE_CONTEXT_DISPLAY_CHARS` in `DEVFLOW_GATE_CONTEXT` and `gate list`. The stored
   context holds them all. This is an ordering choice for the operator.
3. Rollover reads the whole capture into memory before it scans for the first denial. On a huge capture under
   a memory limit the read fails, and the rollover goes on without the archive.
4. A directory already at the stage-end archive's file name reads as "already archived", so the marker
   is written without a saved denial.
5. agy: the `spawn_with_timeout` doc comment in `agents/opencode.rs` now sits on
   `ProbeLeftLiveGroupMember` (item 13 inserted the struct between them).
6. Root-only test fixture traps: a root `TMPDIR` of mode 0700, and `TempDir` cleanup after the
   hand-over to nobody under unusual capability sets.

## Residual risks (named in the prompts, not fixed)

- #585: the reader after a close that gave up (pending growth; a byte-level test of the reader after it).
- History orders events by timestamp, so a backward clock step between a timer answer and its set-aside
  can hide the set-aside. A stop whose quarantine directory sync fails emits no `gate_answer_quarantined`.
  Correlation is by gate id and order, not by publication id.
- A path swapped between the regular-file check and the read (no `O_NOFOLLOW`/`fstat`). The marker and
  the archive are not fsynced, so after a power cut the marker can survive without its archive.
- A crash between an archive and its marker, or a failed marker write, can leave a second copy.
- Non-Linux root skips the marker-first half. No capability-level test of the `setfsuid` readback.
- Item 2 by design (operator decision): a denial with no parseable reset reads as "usage limit" in
  history, the same as a utilization stop. `history --verbose` does not show a timer event's outcome.
