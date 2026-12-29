---
phase: 56
review: 56-REVIEW.md
titles: json
findings:
  - id: WR-01
    severity: warning
    disposition: open
    title: "a `start --no-worktree` refused by a failing git hook leaves the phase branch behind and does not say so"
  - id: WR-02
    severity: warning
    disposition: open
    title: "at a `stale` or `missing` gate, approve promises a re-verify pass but can run the full execute pass"
  - id: WR-03
    severity: warning
    disposition: open
    title: "`start --base X` over a leftover names the wrong base for `discard`, so the command it gives is then refused"
  - id: WR-51
    severity: warning
    disposition: open
    title: "`init` commits on a base that is behind origin, makes it diverge, then names a push that git rejects"
  - id: WR-52
    severity: warning
    disposition: open
    title: "when another worktree has the base checked out, `init`'s two refusals point at each other"
  - id: WR-53
    severity: warning
    disposition: open
    title: "following the repair for a tracked `.gsd/` file can loop"
  - id: WR-54
    severity: warning
    disposition: open
    title: "the bare-revision scan silently passes common git forms, and its header names only one blind spot"
  - id: WR-81
    severity: warning
    disposition: open
    title: "when `develop` is behind origin and its planning files are only there, `init` says to start GSD again, or takes a topic branch as the base"
  - id: WR-82
    severity: warning
    disposition: open
    title: "on a base behind origin, `doctor`'s repairs still tell the operator to commit first, which makes the two diverge"
  - id: IN-01
    severity: info
    disposition: open
    title: "the undo of a refused start counts from the base's name, not from the commit it forked from"
  - id: IN-02
    severity: info
    disposition: open
    title: "suggested `git branch` commands do not quote the base name"
  - id: IN-03
    severity: info
    disposition: open
    title: "two range checks still use bare names (not from this phase)"
  - id: IN-51
    severity: info
    disposition: open
    title: "for a base set in `devflow.toml` that has no planning config, the repair never says the name may be wrong"
  - id: IN-52
    severity: info
    disposition: open
    title: "some commit failures that can be known beforehand are found only after `.gitignore` is written and staged"
  - id: IN-53
    severity: info
    disposition: open
    title: "a sparse checkout without `.gitignore` gets advice that cannot help"
  - id: IN-54
    severity: info
    disposition: open
    title: "printed commands leave out the project path and do not quote branch names"
  - id: IN-55
    severity: info
    disposition: open
    title: "`doctor` shows no problem for a base that is only behind origin"
  - id: IN-81
    severity: info
    disposition: open
    title: "with reflogs off, a failed fork leaves the branch and the worktree, and the worktree is not named"
  - id: IN-82
    severity: info
    disposition: open
    title: "`git worktree prune` does not forget a locked worktree"
  - id: IN-83
    severity: info
    disposition: open
    title: "the route for a base held by another worktree ends with a `doctor` warning to \"commit or remove\" what `init` wrote"
  - id: IN-84
    severity: info
    disposition: open
    title: "after a failed commit, the merge `init` names can be blocked by the `.gitignore` `init` left"
  - id: IN-85
    severity: info
    disposition: open
    title: "an unfinished `git am` is not seen as an operation in progress"
  - id: IN-86
    severity: info
    disposition: open
    title: "`doctor <PROJECT>` prints commands without saying which directory they are for"
  - id: IN-87
    severity: info
    disposition: open
    title: "some refusals of `init --base X` say to run `devflow init` again, without `--base`"
  - id: IN-88
    severity: info
    disposition: open
    title: "the scan still passes some bare names in silence, and its header does not name them all"
  - id: IN-89
    severity: info
    disposition: open
    title: "OPERATIONS.md still promises the re-verify pass in places the fix did not reach"
open: 26
total: 26
recorded: 2026-12-29T04:36:00.430Z
---

# Phase 56: Code Review Disposition

| Finding | Severity | Disposition | Source |
|---------|----------|-------------|--------|
| WR-01 | warning | open | - |
| WR-02 | warning | open | - |
| WR-03 | warning | open | - |
| WR-51 | warning | open | - |
| WR-52 | warning | open | - |
| WR-53 | warning | open | - |
| WR-54 | warning | open | - |
| WR-81 | warning | open | - |
| WR-82 | warning | open | - |
| IN-01 | info | open | - |
| IN-02 | info | open | - |
| IN-03 | info | open | - |
| IN-51 | info | open | - |
| IN-52 | info | open | - |
| IN-53 | info | open | - |
| IN-54 | info | open | - |
| IN-55 | info | open | - |
| IN-81 | info | open | - |
| IN-82 | info | open | - |
| IN-83 | info | open | - |
| IN-84 | info | open | - |
| IN-85 | info | open | - |
| IN-86 | info | open | - |
| IN-87 | info | open | - |
| IN-88 | info | open | - |
| IN-89 | info | open | - |

Dispositions: `open` (recorded, not yet triaged), `fixed`, `skipped`, `deferred`.
Set `deferred` by hand and put the reason in the Source cell; both are preserved. A `|` in the reason is kept as prose and escaped on the next run.
Re-running the gate keeps every row it can. A row the current review no longer reports is kept and its Source cell flagged, so a finding does not leave this record silently. ONE exception: when a finding id is REUSED by a different finding, the earlier decision cannot keep a row — the id is taken — and it is dropped. A RECORDED decision (anything but `open`) is named on the console when that happens; a row still at `open` is replaced silently, because `open` records no decision to lose.
