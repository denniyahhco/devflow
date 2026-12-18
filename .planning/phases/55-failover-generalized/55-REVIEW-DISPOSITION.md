---
phase: 55
review: 55-REVIEW.md
titles: json
findings:
  - id: WR-05
    severity: warning
    disposition: fixed
    title: "After an advancing `resume --agent` is refused at the handoff's own check, the next plain resume launches the advanced stage without routing on utilization and reports the old stop"
  - id: IN-07
    severity: info
    disposition: fixed
    title: "The loop-back resume never clears `until_halt_target = Some(Code)`, so the predicate depends on every future halt writer overwriting it"
  - id: IN-08
    severity: info
    disposition: fixed
    title: "The `agent_handoff` row's `utilization` wording misdescribes the loop-back resume and makes \"whose reading\" ambiguous"
  - id: WR-01
    severity: warning
    disposition: fixed
    title: "A resume after a loop-back pause skips utilization routing (D-08 gap)"
  - id: WR-02
    severity: warning
    disposition: fixed
    title: "The far rate-limit gate tells the operator to move to an agent the run left because of a quota denial"
  - id: WR-03
    severity: warning
    disposition: fixed
    title: "A hung health check during `resume --agent <other>` records no `agent_health_check_timed_out` event"
  - id: WR-04
    severity: warning
    disposition: fixed
    title: "A relaunch that fails after a utilization handoff is not reported as `agent_handoff_relaunch_failed`"
  - id: IN-01
    severity: info
    disposition: fixed
    title: "`--agent <same>` prints \"changed nothing\" when it was used to skip utilization routing"
  - id: IN-02
    severity: info
    disposition: fixed
    title: "A suppressed idle timeout whose final capture reads `NotDenied` writes no idle-timeout record"
  - id: IN-03
    severity: info
    disposition: fixed
    title: "The denial archive does not use the crate's `.devflow` directory helper and can leave temp files behind"
  - id: IN-04
    severity: info
    disposition: fixed
    title: "The old-key refusal says \"rename\" even when `fallback_agents` is already present"
  - id: IN-05
    severity: info
    disposition: fixed
    title: "The utilization gate's context starts a sentence in lower case and repeats the reading"
  - id: IN-06
    severity: info
    disposition: fixed
    title: "`write_hanging_stub` hard-codes `/usr/bin/sleep`"
open: 0
total: 13
recorded: 2026-12-16T22:21:25.053Z
---

# Phase 55: Code Review Disposition

| Finding | Severity | Disposition | Source |
|---------|----------|-------------|--------|
| WR-05 | warning | fixed | 91b4e52 (#569) |
| IN-07 | info | fixed | 46a7393 |
| IN-08 | info | fixed | 46a7393 |
| WR-01 | warning | fixed | 55-14 (closed by its re-review; not in the current review) |
| WR-02 | warning | fixed | a612a2d (#582) |
| WR-03 | warning | fixed | 55-14 (closed by its re-review; not in the current review) |
| WR-04 | warning | fixed | b5a191b (#583) |
| IN-01 | info | fixed | 46a7393 |
| IN-02 | info | fixed | c4bb3a2 |
| IN-03 | info | fixed | ad660f0 |
| IN-04 | info | fixed | c4bb3a2 |
| IN-05 | info | fixed | bb84d34 (with #575) |
| IN-06 | info | fixed | c4bb3a2 |

Dispositions: `open` (recorded, not yet triaged), `fixed`, `skipped`, `deferred`.
Set `deferred` by hand and put the reason in the Source cell; both are preserved. A `|` in the reason is kept as prose and escaped on the next run.
Re-running the gate keeps every row it can. A row the current review no longer reports is kept and its Source cell flagged, so a finding does not leave this record silently. ONE exception: when a finding id is REUSED by a different finding, the earlier decision cannot keep a row — the id is taken — and it is dropped. A RECORDED decision (anything but `open`) is named on the console when that happens; a row still at `open` is replaced silently, because `open` records no decision to lose.


## Post-review fixes: re-review rounds (2026-12-17)

Every finding the external re-review confirmed on the fix delta (rounds 1-10) was fixed in `70faba6..52b0e60`.
SUMMARY.md lists each round with its fix commit. Not fixed:
- Round 11 findings on the wider delta: an infra failure counted twice on a timed-out gate after a failed
  utilization relaunch; the #575 answer list falling past the 450-character display; rollover reading a whole
  capture; a directory at the archive name read as archived; a misplaced doc comment in `agents/opencode.rs`;
  root-only test fixture traps. These are with the operator.
- Residuals named in SUMMARY.md, among them #585.

**Operator decision on the round-11 findings (2026-12-17):** the infra double count is deferred to #591. The other
five are approved to fix; see "Round-11 follow-up batch" in `55-POST-REVIEW-FIXES.md`.

**Outcome (2026-12-17):** the five are fixed in 45e77b1. Round 12 found one regression in that commit, fixed in
7e3b0bb, and the findings filed as #592 to #597.

**#592 (operator: "fix it", 2026-12-17):** fixed in c97f454, 5956ae2, 8126044 and 9366409 over re-review rounds
13 to 16, each recorded on the commit it reviewed. Round 16 found no functional regression; its doc findings are
fixed in the docs commit after 9366409. The wider mixed-capture problem is filed as #598.
