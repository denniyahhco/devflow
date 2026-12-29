---
phase: 56
review: 56-REVIEW.md
titles: json
findings:
  - id: WR-83
    severity: warning
    disposition: open
    title: "the \"move `devflow.toml` out\" advice drops the configured base, and the next `devflow start` forks from `develop` in silence"
  - id: WR-84
    severity: warning
    disposition: open
    title: "`init` still names a merge from `main` that cannot bring the planning files, and following it loops"
  - id: WR-85
    severity: warning
    disposition: open
    title: "`devflow start` now creates tags in the operator's repository"
  - id: WR-86
    severity: warning
    disposition: open
    title: "only `start` knows that `origin/<base>` can be a symbolic ref; `init` and `doctor` name a merge of a local branch as origin's"
  - id: WR-87
    severity: warning
    disposition: open
    title: "\"fetch the branch first\" does not work in the single-branch clone it is meant for"
  - id: IN-90
    severity: info
    disposition: open
    title: "a new test took the doc comment of the test below it"
  - id: WR-01
    severity: warning
    disposition: fixed
    title: "a `start --no-worktree` refused by a failing git hook leaves the phase branch behind and does not say so"
  - id: WR-02
    severity: warning
    disposition: fixed
    title: "at a `stale` or `missing` gate, approve promises a re-verify pass but can run the full execute pass"
  - id: WR-03
    severity: warning
    disposition: fixed
    title: "`start --base X` over a leftover names the wrong base for `discard`, so the command it gives is then refused"
  - id: WR-51
    severity: warning
    disposition: fixed
    title: "`init` commits on a base that is behind origin, makes it diverge, then names a push that git rejects"
  - id: WR-52
    severity: warning
    disposition: fixed
    title: "when another worktree has the base checked out, `init`'s two refusals point at each other"
  - id: WR-53
    severity: warning
    disposition: fixed
    title: "following the repair for a tracked `.gsd/` file can loop"
  - id: WR-54
    severity: warning
    disposition: fixed
    title: "the bare-revision scan silently passes common git forms, and its header names only one blind spot"
  - id: WR-81
    severity: warning
    disposition: deferred
    title: "when `develop` is behind origin and its planning files are only there, `init` says to start GSD again, or takes a topic branch as the base"
  - id: WR-82
    severity: warning
    disposition: fixed
    title: "on a base behind origin, `doctor`'s repairs still tell the operator to commit first, which makes the two diverge"
  - id: IN-01
    severity: info
    disposition: fixed
    title: "the undo of a refused start counts from the base's name, not from the commit it forked from"
  - id: IN-02
    severity: info
    disposition: fixed
    title: "suggested `git branch` commands do not quote the base name"
  - id: IN-03
    severity: info
    disposition: fixed
    title: "two range checks still use bare names (not from this phase)"
  - id: IN-51
    severity: info
    disposition: fixed
    title: "for a base set in `devflow.toml` that has no planning config, the repair never says the name may be wrong"
  - id: IN-52
    severity: info
    disposition: fixed
    title: "some commit failures that can be known beforehand are found only after `.gitignore` is written and staged"
  - id: IN-53
    severity: info
    disposition: fixed
    title: "a sparse checkout without `.gitignore` gets advice that cannot help"
  - id: IN-54
    severity: info
    disposition: fixed
    title: "printed commands leave out the project path and do not quote branch names"
  - id: IN-55
    severity: info
    disposition: fixed
    title: "`doctor` shows no problem for a base that is only behind origin"
  - id: IN-81
    severity: info
    disposition: fixed
    title: "with reflogs off, a failed fork leaves the branch and the worktree, and the worktree is not named"
  - id: IN-82
    severity: info
    disposition: deferred
    title: "`git worktree prune` does not forget a locked worktree"
  - id: IN-83
    severity: info
    disposition: fixed
    title: "the route for a base held by another worktree ends with a `doctor` warning to \"commit or remove\" what `init` wrote"
  - id: IN-84
    severity: info
    disposition: deferred
    title: "after a failed commit, the merge `init` names can be blocked by the `.gitignore` `init` left"
  - id: IN-85
    severity: info
    disposition: fixed
    title: "an unfinished `git am` is not seen as an operation in progress"
  - id: IN-86
    severity: info
    disposition: fixed
    title: "`doctor <PROJECT>` prints commands without saying which directory they are for"
  - id: IN-87
    severity: info
    disposition: fixed
    title: "some refusals of `init --base X` say to run `devflow init` again, without `--base`"
  - id: IN-88
    severity: info
    disposition: deferred
    title: "the scan still passes some bare names in silence, and its header does not name them all"
  - id: IN-89
    severity: info
    disposition: fixed
    title: "OPERATIONS.md still promises the re-verify pass in places the fix did not reach"
open: 6
total: 32
recorded: 2026-12-29T18:51:26.820Z
---

# Phase 56: Code Review Disposition

| Finding | Severity | Disposition | Source |
|---------|----------|-------------|--------|
| WR-83 | warning | open | - |
| WR-84 | warning | open | - |
| WR-85 | warning | open | - |
| WR-86 | warning | open | - |
| WR-87 | warning | open | - |
| IN-90 | info | open | - |
| WR-01 | warning | fixed | c4c1b76 (#655) (not in the current review) |
| WR-02 | warning | fixed | de8d5e5 (#655) (not in the current review) |
| WR-03 | warning | fixed | aad2a58 (#655) (not in the current review) |
| WR-51 | warning | fixed | 4769020, 24b1959 (#655) (not in the current review) |
| WR-52 | warning | fixed | a785bea (#655) (not in the current review) |
| WR-53 | warning | fixed | 8a34417 (#655) (not in the current review) |
| WR-54 | warning | fixed | f89ea13 (#655) (not in the current review) |
| WR-81 | warning | deferred | [auto] #656: the first case is fixed in 24b1959; the topic-branch case follows the letter of D-02 and needs the operator (not in the current review) |
| WR-82 | warning | fixed | 24b1959 (#655) (not in the current review) |
| IN-01 | info | fixed | f8819d5 (#655) (not in the current review) |
| IN-02 | info | fixed | f8819d5 (#655) (not in the current review) |
| IN-03 | info | fixed | f8819d5 (#655) (not in the current review) |
| IN-51 | info | fixed | f62cf13 (#655) (not in the current review) |
| IN-52 | info | fixed | f62cf13, 1b856a8; the autocrlf with safecrlf case is documented, not fixed (#655) (not in the current review) |
| IN-53 | info | fixed | f62cf13 (#655) (not in the current review) |
| IN-54 | info | fixed | f62cf13, 1b856a8 (#655) (not in the current review) |
| IN-55 | info | fixed | 4769020 (#655) (not in the current review) |
| IN-81 | info | fixed | 1b856a8 (#655) (not in the current review) |
| IN-82 | info | deferred | [auto] #656: needs a locked worktree whose directory is gone (not in the current review) |
| IN-83 | info | fixed | 1b856a8 (#655) (not in the current review) |
| IN-84 | info | deferred | [auto] #656: needs a refused commit and then a change at origin (not in the current review) |
| IN-85 | info | fixed | 1b856a8 (#655) (not in the current review) |
| IN-86 | info | fixed | 1b856a8 (#655) (not in the current review) |
| IN-87 | info | fixed | 1b856a8 (#655) (not in the current review) |
| IN-88 | info | deferred | [auto] #656: scan forms; no production use found for the builder form, the others not searched (not in the current review) |
| IN-89 | info | fixed | 1b856a8 (#655) (not in the current review) |

Dispositions: `open` (recorded, not yet triaged), `fixed`, `skipped`, `deferred`.
Set `deferred` by hand and put the reason in the Source cell; both are preserved. A `|` in the reason is kept as prose and escaped on the next run.
Re-running the gate keeps every row it can. A row the current review no longer reports is kept and its Source cell flagged, so a finding does not leave this record silently. ONE exception: when a finding id is REUSED by a different finding, the earlier decision cannot keep a row — the id is taken — and it is dropped. A RECORDED decision (anything but `open`) is named on the console when that happens; a row still at `open` is replaced silently, because `open` records no decision to lose.
