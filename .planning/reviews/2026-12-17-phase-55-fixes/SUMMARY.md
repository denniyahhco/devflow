# External re-review of the Phase 55 post-review fixes

Delta under review: `6611128..45e77b1` on `feature/phase-55` (the fixes approved in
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
| 11 | ..52b0e60 | codex, agy | pi: SKIPPED (DeepSeek peak hours) | no regression in its fix delta; new findings on the wider delta | 45e77b1 (five of six; the sixth is #591) |
| 12 | ..45e77b1 | codex, agy, pi | | **regression** (all three lanes): the line-by-line denial scan of 45e77b1 had no line limit, so a huge line aborted the process where the old read returned an error | 7e3b0bb (not re-reviewed) |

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

Rounds 11 and 12: `red-rereview11.txt` holds the failing runs from before the round-11 fixes and the scan's
mutations, `red-rereview12.txt` the line limit's mutations. The root-only guard ran in the pinned container as
uid 0 (`container-r12-*.txt`): under a private 0700 `TMPDIR` it failed before the fix and passes after; as a
root without `CAP_DAC_OVERRIDE` and `CAP_FOWNER` it leaves one temporary tree behind when `Drop` does not hand
ownership back, and none with the fix. `scripts/check.sh all` passed before 45e77b1 and before 7e3b0bb: 3548
tests passed, 58 skipped.

## #592 fix and rounds 13-16 (operator: "fix it", 2026-12-17)

The operator asked for #592 to be fixed. Each fix commit had a narrow re-review by codex, Antigravity and pi; all
three lanes returned every round. Red checks are in `red-checks/red-592.txt` and `red-rereview13.txt` to
`red-rereview15.txt`. `scripts/check.sh all` passed before each code commit (3549 passed, 58 skipped).

| Round | Reviewed | Found | Fixed in |
|---|---|---|---|
| 13 | 7e3b0bb, c97f454 | #592 incomplete: an unmarked or result-less Claude stream fell through to the Codex parser (all three); the Claude-only guard hid a Codex denial when a stray `system/init` followed `thread.started` (codex, agy); Antigravity and OpenCode streams still exposed (agy); a CRLF line of exactly 1 MiB skipped (all three) | 5956ae2 |
| 14 | 5956ae2 | the first-event rule was order-fragile: a live Claude stream opens with `system/hook_started` before `system/init`, so a hook's stray Codex line came first (agy, from archived captures; codex, pi); a lone CR at EOF passed the line limit (all three) | 8126044 |
| 15 | 8126044 | a Claude capture cut off before `system/init` still read as Codex (agy); stale comments and docs (pi, agy). codex replayed 106 saved captures: no change | 9366409 |
| 16 | 9366409 | no functional regression (codex and agy checked every archived Codex capture: no `system`/`user`/`assistant` events); docs overstated which foreign events count, stale rustdoc link (all three) | docs commit after 9366409 |

Rule at the end: a capture is Codex's only when it holds a Codex event and no Claude `system`/`user`/`assistant`
event, Antigravity `init` or OpenCode marker. The cost, accepted: a mixed Codex capture misses its Codex denial,
in the verdict and the idle check alike.

Filed rather than fixed: #598, reading captures by the launched agent. It covers the mixed-capture cases the lanes
reported in rounds 14 and 16 (plain-text pi/hermes captures, a raw marker before a Codex quota line, a Claude
`rate_limit_event` in a Codex capture, the prose fallback, including round 16's hook + quota + prose split).
pi's round-16 note that the new test covers only the `system` arm of the Claude marker is left as a test gap.

## Round 12 findings

The stop rule (operator, 2026-12-17) allows fixing only regressions caused by 45e77b1. 7e3b0bb fixes the scan's
missing line limit and drops the 1 TiB sparse-file test 45e77b1 added, which needed a filesystem that allows one.
Filed, each checked against the source first:

| Issue | Finding | Lane | Checked by |
|---|---|---|---|
| #592 | a stray raw Codex `turn.failed` in a Claude stream turns a success into `RateLimited` (from 0bb0110) | agy | throwaway test |
| #593 | a torn Codex `turn.completed` followed by a complete item event still reads as a denial | codex | throwaway test |
| #594 | an unreadable final capture withdraws a seen denial | pi | source; the missing-file answer by throwaway test |
| #595 | gate answers are still cut at a long phase id or with spent agents | codex, pi | computed lengths |
| #596 | an empty regular file at the archive name reads as a saved denial; rollover's name loop follows symlinks | codex, pi, agy | throwaway test; the symlink half by source only |
| #597 | unattended guide and `.gitignore` not updated | pi, agy | source |

Not filed: pi's finding that Codex denials are never archived. The archive is defined for `rate_limit_event` (D-13)
and OPERATIONS.md says so. agy's capability-set case for the root guard is a residual named below.

## Round 11 findings (closed: 2-6 fixed in 45e77b1, 1 filed as #591)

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
