---
phase: 55
review: 55-REVIEW.md
titles: json
findings:
  - id: WR-01
    severity: warning
    disposition: open
    title: "A resume after a loop-back pause skips utilization routing (D-08 gap)"
  - id: WR-02
    severity: warning
    disposition: open
    title: "The far rate-limit gate tells the operator to move to an agent the run left because of a quota denial"
  - id: WR-03
    severity: warning
    disposition: open
    title: "A hung health check during `resume --agent <other>` records no `agent_health_check_timed_out` event"
  - id: WR-04
    severity: warning
    disposition: open
    title: "A relaunch that fails after a utilization handoff is not reported as `agent_handoff_relaunch_failed`"
  - id: IN-01
    severity: info
    disposition: open
    title: "`--agent <same>` prints \"changed nothing\" when it was used to skip utilization routing"
  - id: IN-02
    severity: info
    disposition: open
    title: "A suppressed idle timeout whose final capture reads `NotDenied` writes no idle-timeout record"
  - id: IN-03
    severity: info
    disposition: open
    title: "The denial archive does not use the crate's `.devflow` directory helper and can leave temp files behind"
  - id: IN-04
    severity: info
    disposition: open
    title: "The old-key refusal says \"rename\" even when `fallback_agents` is already present"
  - id: IN-05
    severity: info
    disposition: open
    title: "The utilization gate's context starts a sentence in lower case and repeats the reading"
  - id: IN-06
    severity: info
    disposition: open
    title: "`write_hanging_stub` hard-codes `/usr/bin/sleep`"
open: 10
total: 10
recorded: 2026-12-16T15:13:54.629Z
---

# Phase 55: Code Review Disposition

| Finding | Severity | Disposition | Source |
|---------|----------|-------------|--------|
| WR-01 | warning | open | - |
| WR-02 | warning | open | - |
| WR-03 | warning | open | - |
| WR-04 | warning | open | - |
| IN-01 | info | open | - |
| IN-02 | info | open | - |
| IN-03 | info | open | - |
| IN-04 | info | open | - |
| IN-05 | info | open | - |
| IN-06 | info | open | - |

Dispositions: `open` (recorded, not yet triaged), `fixed`, `skipped`, `deferred`.
Set `deferred` by hand and put the reason in the Source cell; both are preserved. A `|` in the reason is kept as prose and escaped on the next run.
Re-running the gate keeps every row it can. A row the current review no longer reports is kept and its Source cell flagged, so a finding does not leave this record silently. ONE exception: when a finding id is REUSED by a different finding, the earlier decision cannot keep a row — the id is taken — and it is dropped. A RECORDED decision (anything but `open`) is named on the console when that happens; a row still at `open` is replaced silently, because `open` records no decision to lose.
