---
phase: 55-failover-generalized
plan: 13
subsystem: tooling
tags: [agent-hooks, bash-command-guard, pytest, d-19, process]

requires:
  - phase: 55-failover-generalized
    provides: "55-VALIDATION.md as it stands after the twelve Code plans (55-01..55-12), whose headings decide #434"
provides:
  - "denniyahh/agent-hooks PR #24 (open against main, CI passing): one commit 58f3528 removing the unused Before Code launch guard and its tests"
  - "a comment on denniyahh/devflow#434 with the result, the PR URL and what remains for the operator"
affects: [phase-55 verification, phase close-out, agent-hooks, "#434", "#441"]

actuals:
  tokens: 2000
  tasks: 1
  commits: 0
plan_head_before: 8813e90d704b31ad210b93d004ae7b4434d4663c
plan_head_after: 8813e90d704b31ad210b93d004ae7b4434d4663c

tech-stack:
  added: []
  patterns:
    - "a cross-repo change goes to a worktree of the development clone cut from origin/main, never the chezmoi-installed copy"
    - "commit, PR and issue bodies go through files (git commit -F, --body-file), never a heredoc (denniyahh/agent-hooks#18)"

key-files:
  created: []
  modified: []

key-decisions:
  - "#434 removal applied: 55-VALIDATION.md has no heading matching the guard's pattern, so the guard and its 7 tests are removed on agent-hooks branch refactor/remove-before-code-guard (PR #24); the merge and chezmoi refresh stay with the operator"
  - "The scratch directory was made with mktemp inside /tmp/gsd-exec-55/55-13/ (the orchestrator's scratch rule) instead of bare /tmp/p55-434.XXXXXX"

patterns-established: []

requirements-completed: [D-19]

coverage:
  - id: D1
    description: "The unused Before Code launch guard and its test file removed on agent-hooks branch refactor/remove-before-code-guard, one commit, pushed, one PR against main"
    requirement: "D-19"
    verification:
      - kind: other
        ref: "55-13 Task 1 <automated> gate 1 (PR shape, head-commit file listing, guard text at the head, #434 comment)"
        status: pass
      - kind: unit
        ref: "uv run --no-project --with pytest python -m pytest -q (agent-hooks worktree): 214 passed, 1 xfailed"
        status: pass
    human_judgment: false
  - id: D2
    description: "The PR's CI passes"
    requirement: "D-19"
    verification:
      - kind: other
        ref: "55-13 Task 1 <automated> gate 2 (gh pr checks 24: test pass, Graphify skipping)"
        status: pass
    human_judgment: false
  - id: D3
    description: "#434 carries the result and the PR URL and stays open"
    requirement: "D-19"
    verification:
      - kind: other
        ref: "gh issue view 434 --json comments,state (marker comment with the PR URL; state OPEN)"
        status: pass
    human_judgment: false

duration: 5min
completed: 2026-12-16
status: complete
---

# Phase 55 Plan 13: Remove the unused Before Code launch guard (#434) Summary

**The unused devflow "Before Code" launch guard and its 7 tests are removed from `bash-command-guard.py` in one deletions-only commit (58f3528) on agent-hooks branch `refactor/remove-before-code-guard`, pushed as PR #24 against `main` with CI green (214 passed, 1 xfailed); #434 has the result and the PR URL, and the merge and chezmoi refresh are left to the operator.**

## Performance

- **Duration:** about 5 min
- **Started:** 2026-12-16T14:38:41Z
- **Completed:** 2026-12-16T14:43Z
- **Tasks:** 1 of 1
- **Files modified:** 0 in this repository (only this SUMMARY is added); 2 in denniyahh/agent-hooks

## Accomplishments

- **Condition (step 1):** `grep -E '^#+[[:space:]].*Before Code' .planning/phases/55-failover-generalized/55-VALIDATION.md` exited 1 (no heading the guard reads), so the removal branch applied.
- **Where (step 2):** worktree `/var/home/denniyahh/Github/agent-hooks/.worktrees/remove-before-code-guard`, branch `refactor/remove-before-code-guard`, cut from origin/main **7313d48** (main had moved past the planner's b385a9d by two commits, b453fbe and 7313d48; they touch only `hooks/pre-push-planning-guard.py` and its test; the guard and its test file were unchanged). The clone's main checkout (branch `fix/require-reviewed-integration-tip`, two modified files) was left alone.
- **Baseline (step 3):** `221 passed, 1 xfailed in 28.29s` for the full suite; `7 passed in 0.59s` for `hooks/test_devflow_launch_env_guard.py` alone.
- **Removal (step 4):** each name was grepped in `hooks/`, `bin/` and `git-hooks/` first. None is used by another check. Removed: `DEVFLOW_LAUNCH`, `PHASE_FLAG`, `ENV_ASSIGN`, `EXPORTED`, `BEFORE_CODE_HEADING`, `REQUIRED_ASSIGNMENT`, `_launch_assignments`, `_before_code_variables`, `devflow_launch_env_missing`, and the main-check `launch_env` block with its refusal text (86 lines). `shlex` and `SEGMENT_SPLIT` stay, and so does the DeepSeek comment, which now sits directly above `DEEPSEEK_TZ`. The file compiles (`py_compile`), and `ruff check --select F401,F811,F821` reports no unused or undefined names.
- **Control (step 5):** with the guard removed and the test file still present, the result was `2 failed, 5 passed in 0.65s`. The two failures were `test_a_resume_without_the_before_code_variable_is_blocked` and `test_a_start_in_a_chain_without_the_variable_is_blocked`, each failing on `AssertionError: assert 0 == 2`: the guard exits 0 where these tests expect a refusal. They failed for the intended reason.
- **Final (step 6):** after `git rm hooks/test_devflow_launch_env_guard.py`, the full suite gave `214 passed, 1 xfailed in 24.07s`, which is the baseline minus 7. `hooks/test_heavy_run_guard.py` is still present and ran.
- **Commit (step 7):** `58f3528eefd2df56de415218f2d448edec3d1257` `refactor(hooks): remove the unused Before Code launch guard`. Its message went through `git commit -F <scratch>/commit.txt`. It deletes 189 lines across 2 files and is one commit over origin/main. The repository's commit hooks ran, and gitleaks reported no leaks.
- **Push and PR (step 8):** `git push -u origin refactor/remove-before-code-guard` exited 0, creating a new branch without force. The PR is **https://github.com/denniyahh/agent-hooks/pull/24**, against `main`, with its body passed through `--body-file`. It was not merged, auto-merge was not enabled, and no reviewers were requested.
- **CI (step 9):** `gh pr checks 24 --watch` finished within the first 540 s call. `test` passed on both the push run (49822708849) and the pull_request run (49822758641), each at head 58f3528 and each printing `214 passed, 1 xfailed`. Graphify was skipped.
- **#434 comment (step 10):** https://github.com/denniyahhco/devflow/issues/434#issuecomment-7774575032. The first line is `Phase 55 D-19: launch guard (#434)`. The comment gives the condition result, the branch, SHA, worktree and PR URL, the baseline, control, final and CI lines, the operator's remaining steps (merge, `chezmoi apply --refresh-externals`, the RULES-CHANGELOG entry), and that the 2026-12-06 comment is superseded while #441 stays open. #434 is still `OPEN`.
- **Installed copy untouched:** `git -C /home/denniyahh/.local/share/agent-hooks status --short` printed nothing both before step 2 and after step 10. It is still at b385a9d.
- **Cleanup (step 12):** the scratch directory `/tmp/gsd-exec-55/55-13/p55-434.ECna41` was removed, and `test -e` on it exits 1. The agent-hooks worktree and branch were kept because they carry the open PR.

## Task Commits

1. **Task 1: remove the unused launch guard and its tests on an agent-hooks branch, run the hook suite, push and open its PR, report on #434.** Commit `58f3528` (refactor) in **denniyahh/agent-hooks**, not in this repository. This repository has no task commit; the plan says nothing changes here except the SUMMARY.

**Plan metadata:** the docs commit that adds this SUMMARY together with the STATE/ROADMAP update.

## Verification

- Task 1 gate 1 (PR shape, head-commit listing, guard text, #434 comment) exited 0.
- Task 1 gate 2 (PR checks) exited 0.
- `git status --porcelain -- crates/` in the phase worktree printed nothing.
- No crate suite was run for this plan, as the plan specifies: 55-12 ran `scripts/check.sh all` on the final Code tree. No mutation testing was run either, because #433 is handled at the diff review after Code.

## Files Created/Modified

In this repository:
- `.planning/phases/55-failover-generalized/55-13-SUMMARY.md` (this file)

In denniyahh/agent-hooks (branch `refactor/remove-before-code-guard`):
- `hooks/bash-command-guard.py`: the launch guard is removed (-86 lines)
- `hooks/test_devflow_launch_env_guard.py`: deleted (-103 lines)

## Decisions Made

- Applied the removal branch of D-19 (#434). This follows the 2026-12-13 triage rule and the operator's 2026-12-15 direction, and the plan's `push-and-pr` answer.
- The commit and PR text says "no phase since 54.2 has one (54.3, 54.4 and 55 do not)". It does not say "no phase has one", because `.planning/phases/54.2-per-class-idle-budgets/54.2-VALIDATION.md` does have a Before Code heading. That phase is where the guard came from. I checked this before committing.

## Deviations from Plan

**1. [Rule 3 - Blocking] Scratch directory location**
- **Found during:** Task 1, before step 1
- **Issue:** The plan says `mktemp -d /tmp/p55-434.XXXXXX`, but the orchestrator's instructions allow scratch files only under `/tmp/gsd-exec-55/55-13/`.
- **Fix:** Used `mktemp -d /tmp/gsd-exec-55/55-13/p55-434.XXXXXX`, which gave `/tmp/gsd-exec-55/55-13/p55-434.ECna41`. Every step that names `<scratch>` used that literal path, and step 12 removed it.
- **Files modified:** none

**2. [Fact drift, not a fix] agent-hooks main moved from b385a9d to 7313d48**
- **Found during:** Task 1, step 2
- **Issue:** The planner's expected counts were for b385a9d (216 → 209). Two later commits (b453fbe, 7313d48) added planning-guard tests and did not touch the launch guard or its test file.
- **Fix:** None needed. The plan's assumption already sets the bar as "baseline passed minus 7", and the result was 221 → 214.

**Total deviations:** 1 auto-adjusted (scratch path), plus 1 recorded fact drift. **Impact:** none on the outcome.

## Issues Encountered

- `gh` reports the devflow repository as `denniyahhco/devflow`, and the comment URL uses that owner. The gate's `gh issue view 434 --repo denniyahh/devflow` still resolves through the redirect, and gate 1 exited 0.
- The ruff unused-name check ran through `uvx ruff`, a tool run from uv. It added no dependency to any manifest. Whether ruff was already in uv's cache was not checked.

## User Setup Required

None. What remains for the operator: merge https://github.com/denniyahh/agent-hooks/pull/24, run `chezmoi apply --refresh-externals`, add a RULES-CHANGELOG entry, close #434, and then remove the agent-hooks worktree `.worktrees/remove-before-code-guard` and its branch. Until the merge and refresh, the installed guard keeps running. It does not fire on phase 55, because 55-VALIDATION.md has no Before Code heading.

## Next Phase Readiness

This is the last plan of phase 55 (13/13), so the phase is ready for verification. #433 (the cargo-mutants timing) is not covered here: as 55-RUN-NOTES.md and 55-VALIDATION.md record, it runs at the diff review after Code, in a Linux container on the Mac.

---
*Phase: 55-failover-generalized*
*Completed: 2026-12-16*

## Self-Check: PASSED

- 55-13-SUMMARY.md exists.
- Commit 58f3528 exists in denniyahh/agent-hooks and is the head of PR #24 (`gh pr view 24 --json headRefOid`, gate 1).
- Both Task 1 gates exited 0.
- The #434 comment is present and #434 is OPEN.
- The installed copy is clean.
- The scratch directory is gone.
- `crates/` is clean.
