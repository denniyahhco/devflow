---
phase: "56"
slug: "devflow-init-and-run-chaining"
status: verified
threats_open: 0
asvs_level: 1
created: "2026-12-29"
---

# Phase 56 — Security

The auditor (gsd-security-auditor) checked the plan-authored register at `811c766`, ASVS level 1, blocking threshold
high. It read each mitigation in the code and ran 83 named tests, all passing. The review fixes that followed
(`103d480` to `1b856a8`, #655) were not audited again as a whole; 48 of the tests that prove these mitigations were looked up by name
in the full suite run at `1b856a8`, and all passed there.

## Trust Boundaries

| Boundary | Data crossing |
| --- | --- |
| Operator and repository to git | branch and tag names reach git as arguments; a tag can carry a branch's name |
| `--base`, `DEVFLOW_BASE_BRANCH`, devflow.toml to a run | an untrusted name chooses what a run forks from |
| Remote-tracking refs to `start`, `init` and `doctor` | the last fetched state decides currency and advice |
| `init` to the operator's checkout | `init` writes `.gitignore` and devflow.toml and makes one commit |
| Gate file to operator views | stored gate text is shown on several surfaces |
| `wait --json` to callers | scripts act on `kind` |

## Threat Register

The mitigation column is the plan's text; 49 distinct ids, `T-56-SC` being the same threat in every plan.

| Threat ID | Category | Component | Severity | Disposition | Mitigation | Status |
| --- | --- | --- | --- | --- | --- | --- |
| T-56-01 | Tampering | git.rs revision arguments | high | mitigate | `Revision` spells refs/heads/ for every range and merge test (Tasks 1 and 2); the tag controls prove it | closed |
| T-56-02 | Tampering | a branch name starting with `-` read as an option | medium | mitigate | A full ref never starts with `-`; `validate_base_branch` still refuses the name | closed |
| T-56-03 | Spoofing | a fork commit read as "merged" | high | mitigate | `commits_not_in_develop` and `is_merged_into_develop` take no fork commit (D-13.5) | closed |
| T-56-04 | Tampering | gate text that breaks the JSON | medium | mitigate | The object is built with `serde_json`, never by string joins (Task 1) | closed |
| T-56-05 | Spoofing | a stop read as "phase done" | high | mitigate | Required `kind`, five-kind e2e test and the D-18 text (Tasks 2 and 3) | closed |
| T-56-06 | Information disclosure | absolute paths in `message` | low | accept | AR-56-01 | closed |
| T-56-07 | Spoofing | a near-miss heading accepted as the phase | medium | mitigate | Whole-id match up to the colon, with three rejected near misses (Task 1) | closed |
| T-56-08 | Information disclosure | a committed runtime file under .gsd/ going unnamed | medium | mitigate | The tracked-file list keeps .gsd/ (Task 2) | closed |
| T-56-09 | Spoofing | a clause that misstates what approve does | high | mitigate | Clause taken from the router; hand-written expectations per row (Task 2) | closed |
| T-56-10 | Spoofing | control characters in gate text | medium | mitigate | The clause is fixed text plus a status name; display stays behind `render_gate_context` | closed |
| T-56-11 | Tampering | a changed review-gate context breaking approve's comparison | high | mitigate | Byte-equality test and a reviewer-change approve (Task 2) | closed |
| T-56-12 | Tampering | commit count range | high | mitigate | A commit id from `measure_start` and the full ref of the phase branch; a stale fork commit is refused by the ancestor test (Task 1) | closed |
| T-56-13 | Denial of service | a deleted base, or a git that cannot run, discarding a valid verdict | medium | mitigate | Only a refused fork commit stops, and only where the count decides; an unmeasured count is Unknown (Task 1); the timeout path degrades (Task 2) | closed |
| T-56-14 | Elevation of privilege | `--base` naming production by another spelling | high | mitigate | Same two checks as a configured base; `main`, `refs/heads/main` and a commit id refused (Task 2) | closed |
| T-56-15 | Tampering | a base that starts with `-` | medium | mitigate | `validate_base_branch` refuses it before any git call | closed |
| T-56-16 | Repudiation | a run whose base has no visible source | low | mitigate | The start note names base and source, and the state records the base | closed |
| T-56-17 | Tampering | a tag chosen as the fork point | high | mitigate | One resolve of refs/heads/<base>, four fork cases proven (Task 1) | closed |
| T-56-18 | Tampering | a base moved between check and fork | medium | mitigate | One commit for check, fork and record (Task 2) | closed |
| T-56-19 | Tampering | HEAD detached by the rollback of a refused start | medium | mitigate | Full symbolic ref with the prefix stripped (Task 3) | closed |
| T-56-20 | Tampering | a review range narrowed by a same-named tag | high | mitigate | `review_base_for` measures from the branch's own commit; tag control in the test (Task 1) | closed |
| T-56-21 | Repudiation | a fallback nobody sees | low | mitigate | The notice names the deleted base at each site | closed |
| T-56-22 | Tampering | a remote tag hiding a moved branch | high | mitigate | Fetch and compare full refs; real-clone test with its control (Task 1) | closed |
| T-56-23 | Information disclosure | a username in a refusal's path | low | mitigate | Paths relative to the project root only; tested on both messages (Task 2) | closed |
| T-56-24 | Tampering | deletion of unmerged work after the base is gone | high | mitigate | No fork-commit shortcut; cleanup, its sweep and discard all keep the branch while the base is gone, discard with the flag given too; the test has a commit and an uncommitted file to lose (Tasks 1 to 3) | closed |
| T-56-26 | Tampering | config read from the working tree or a tag | high | mitigate | Read at the forked commit only; e2e test with a tag and a dirty tree (Task 1) | closed |
| T-56-27 | Denial of service | a crash on malformed JSON | low | mitigate | Four outcomes, each with a message (Task 1) | closed |
| T-56-28 | Information disclosure | absolute paths in refusals | low | mitigate | Texts are pure functions of base name and source | closed |
| T-56-29 | Tampering | scratch directory in a shared temp directory | medium | mitigate | Unique name made with `create_dir` (fails if present), no template, removed by a guard (Task 1) | closed |
| T-56-30 | Information disclosure | paths in doctor's JSON | low | mitigate | T-18-01 convention: no absolute path or username | closed |
| T-56-31 | Spoofing | an edited `approve_clause` with control characters | medium | mitigate | Shown through the same escaping as other gate text (Task 1) | closed |
| T-56-32 | Spoofing | a stale clause taken as a promise | medium | mitigate | The D-21 note in the context; cross-process proof that a fresh read decides (Task 2) | closed |
| T-56-33 | Tampering | a branch name that injects TOML | high | mitigate | Value rendered by `toml::Value`; property test with a control (Task 3) | closed |
| T-56-34 | Tampering | a half-written devflow.toml | medium | mitigate | Temp file and rename, written last (Task 1) | closed |
| T-56-35 | Elevation of privilege | `main` chosen as the base | high | mitigate | Never a candidate; `--base main` refused (Task 2) | closed |
| T-56-36 | Tampering | staged work swept into init's commit | high | mitigate | Clean-tree refusal, the committed-or-target rule for `.gitignore` in index and on disk, and a one-path commit (Tasks 1 and 2) | closed |
| T-56-37 | Tampering | a commit under a live run | high | mitigate | Live or unreadable liveness refuses (Task 1) | closed |
| T-56-38 | Tampering | a reintroduced bare revision | high | mitigate | Scan with planted controls (Task 1) and the collision property (Task 2) | closed |
| T-56-39 | Repudiation | docs that promise a merge or a push DevFlow does not do | medium | mitigate | Merge-back wording removed; init's "never pushes" stated (Task 1) | closed |
| T-56-40 | Denial of service | a Validate failure dropped from the ceiling because git could not answer | medium | mitigate | An unmeasured start is counted; the no-git and no-fork-commit tests prove it (Task 2) | closed |
| T-56-41 | Repudiation | a parked-run test that passes for the wrong reason | medium | mitigate | One shared assertion on the gate's text, seen failing on the old fixture (Tasks 1 and 2) | closed |
| T-56-42 | Spoofing | advice that presents `--delete-unmerged-branch` as the way past a missing base | medium | mitigate | No text of either verb names the flag while the base is gone, asserted on the output; the advice is to recreate the base (Tasks 1 and 2) | closed |
| T-56-43 | Repudiation | a branch deleted against a base nobody named | low | mitigate | The sweep's delete line names the project's base (Task 3) | closed |
| T-56-44 | Tampering | a base branch deleted between the choice and the count, read as "no work" | high | mitigate | `measure_start` resolves the branch once and returns the commit id; the deletion test has its control (Task 3) | closed |
| T-56-45 | Tampering | a later review round run from a stale recorded commit after a rebase | high | mitigate | `measure_start` is asked before the recorded base is used, and its refusal wins (Task 1) | closed |
| T-56-50 | Tampering | a `start --no-worktree`, or another process, switches the checkout between init's checks and its commit | low | accept | AR-56-02 | closed |
| T-56-51 | Tampering | an operator's staged, unstaged or hidden `.gitignore` edit replaced by the target | high | mitigate | Written only when index and disk are as the base has them, tag included (Task 1); plan 15 adds the target as the only other accepted content | closed |
| T-56-52 | Tampering | a symlinked `.gitignore` followed to a file outside the project | medium | mitigate | A base entry that is not a regular file refuses (Task 1); on disk or in the index it is a difference and refuses | closed |
| T-56-53 | Repudiation | a failure text that says nothing was changed after init has committed | medium | mitigate | Three texts by how far init got, with an e2e that fails after the commit (Task 1) | closed |
| T-56-SC | Tampering | cargo dependencies | high | mitigate | No package is added in this phase: `Cargo.toml` and `Cargo.lock` stay unchanged, so there is no install to vet. | closed |

## Accepted Risks Log

| Risk ID | Threat Ref | Rationale | Accepted By | Date |
| --- | --- | --- | --- | --- |
| AR-56-01 | T-56-06 | `message` holds the line the plain form already prints to the same user. | Plan-time disposition in 56-02-PLAN.md; no separate operator acceptance is recorded | 2026-12-28 |
| AR-56-02 | T-56-50 | The gap is a few git calls in a verb that runs once per project. The commit holds only `.gitignore`, and `init` checks the base again after it. | Plan-time disposition in 56-15-PLAN.md; no separate operator acceptance is recorded | 2026-12-28 |

## Residual notes

- **T-56-42:** when `discard` is given the wrong branch name, that refusal comes first and names the flag. It does not offer
  the flag as a way past a missing base, and nothing is removed.
- **T-56-43:** only the sweep's delete line names the base. The finished-run line prints `deleted merged branch X` without
  it.
- **T-56-21:** a fifth fallback site, in `agent_result.rs` (plan 05, outside this threat's four), only logs through
  `tracing::warn!`, which is off by default.
- **T-56-39:** docs only, no test. `config::validate_base_branch` still says "merge phase work into" `main` in its refusal.
- **T-56-38:** the scan's remaining blind spots are in its header and in #656.

## Security Audit Trail

| Audit Date | Threats Total | Closed | Open | Run By |
| --- | --- | --- | --- | --- |
| 2026-12-29 | 49 | 49 | 0 | gsd-security-auditor (47 verified, 2 accepted) |

## Sign-Off

- [x] All threats have a disposition (mitigate / accept / transfer)
- [x] Accepted risks documented in Accepted Risks Log
- [x] `threats_open: 0` confirmed
- [x] `status: verified` set in frontmatter

**Approval:** verified 2026-12-29 by the audit, not by the operator
