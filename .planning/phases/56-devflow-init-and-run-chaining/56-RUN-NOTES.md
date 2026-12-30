# Phase 56 run notes

- Review: the global Tier A/B rule was replaced on 2026-12-07; an external code review of the executed diff is required
  before develop, and plan or context reviews are optional. This project's run convention (AGENTS.md, Dogfooding) asks
  for one challenge-lens review of the plan set on codex and Antigravity before Code, so the plan set gets one round
  (what the old rule called Tier B). The CONTEXT review ran twice before Plan (`56-CONTEXT-REVIEW.md`).

## Plan stage (`devflow start --phase 56 --agent claude --mode supervise --until plan`, 2026-12-28)

- "Research before planning?": research first. Answered by the standing answer `research-first` (`18f5555eb5dd812a`).
- Discard when the recorded base branch is deleted: `--delete-unmerged-branch <phase branch>` proceeds with a warning;
  without the flag the branch is kept and discard says the merge cannot be checked. **Answered by Jev (auto-answer), not
  by the operator** (`18f4564fbe71fbf7`). It changes a destructive verb, so the operator should look at it before Code.
  It contradicts D-13.5 and D-24. [auto] The replan goes back to D-13.5 (`56-REVIEWS.md` R1) unless the operator
  changes that decision. Why Jev was allowed to answer it: devflow#652.
- [auto] Research Open Questions 2 and 3 taken as the research recommends: the runner's own config check keeps accepting
  any JSON value and only its message changes (56-11); `init` accepts an untracked, unignored `devflow.toml` (56-15).
- Plan check: three passes. The first found 3 blockers (a git that cannot answer read as a stop; tests that park a run
  on a missing config; `cleanup` naming `discard` for a finished run) and 4 warnings; the second 2 warnings; the third
  only 2 notes, both folded in. Result: 18 plans in 10 waves. Checks were static, no planned test exists yet.
- The codebase map (`.planning/codebase/`) is behind the source; GSD's drift check asks for `/gsd-map-codebase`.
- Plan review (2026-12-28): one challenge round on Codex and Antigravity against a94d90c, in `56-REVIEWS.md`. [auto] The
  directions R1 to R9 go to a replan through `devflow resume --phase 56 --reviews`. One finding predates the phase and is
  filed as devflow#653.

## Replan from the review (`/gsd-plan-phase 56 --reviews`, 2026-12-28)

- R1 to R9 of `56-REVIEWS.md` are in the plans; each changed plan has a Review Dispositions Ledger. Still 18 plans in 10
  waves. Plans 03, 07, 13, 16 and 18 did not change. No question was asked in this run.
- Jev's discard answer (`18f4564fbe71fbf7`) is dropped: discard refuses while the recorded base is gone, with
  `--delete-unmerged-branch` too (D-13.5). Research Open Question 1 now says so.
- Plan check: three passes: 3 warnings, then 2 warnings, then passed with 1 note. Static only; nothing was built.
- [auto] Two planners worked at once on separate plans, because one planner reading everything has died in this project.
  They ran in the foreground, not under GSD's stall watch, since a one-shot run can end while a background agent works.
- [auto] `init` picks a base by D-02 as written. In a clone where only origin has `develop` and one local topic branch
  holds the planning files, that topic branch becomes the base, while doctor and start name
  `git branch develop origin/develop`. Superseded by the operator's decision below.
- [auto] On a project that is already set up, `init` says so and exits 0 even with a live run, a dirty tree or another
  branch checked out (D-08), because it would commit nothing. A different `DEVFLOW_BASE_BRANCH` still refuses (D-07).
- [auto] A branch the merged-branch sweep keeps because the project's base is gone does not make `cleanup` fail.
- Accepted: a `start` or a second `init` can race with `init` (T-56-50). The base fast-forward race is #653.

## Hand edit before Code (2026-12-28)

- D-02, decided by the operator: when `develop` exists only at origin and one local branch holds the planning files,
  `init` refuses, lists that branch and names `git branch develop origin/develop` and `--base`. It no longer picks the
  branch by itself.
- Edited by hand in an agent session, outside DevFlow's Plan stage: D-02 in `56-CONTEXT.md`, and plan 14's truths,
  tests and action. A full replan was out of proportion for one rule. The plan checker was not run again.

## Before Code (2026-12-28, decided by the operator)

- PR #646 (8 GB memory cap for local container checks) was merged first and `develop` merged into this branch, so the
  phase's own checks run under the cap.
- Code runs with `--no-auto-answer`: this phase changes `discard` and `cleanup`, and Jev may still decide questions
  about destructive behaviour (#652). #652 is to be fixed right after this phase.
- #653 stays out of this phase and gets its own small branch afterwards.

## Code stage (2026-12-28 to 2026-12-29)

- All 18 plans ran one after another on the phase worktree. No question reached `devflow_ask` during the stage.
- Issues #207, #541 and #459 got an `## Attribution` comment first, because the commit guard refuses a `fix` that names an
  issue without one.
- The full suite failed once, after wave 7: init's two mode changes were missing from the core scan's list
  (`9911d9e`). Every other full run was green, apart from a first wave 1 run spoiled by the gate script itself.
- Exception to the working rules: the 56-12 executor ran the read-only `devflow doctor .` in this worktree, which resolves
  to the main checkout. The main checkout was unchanged and the run was not touched.
- The scope tool (`gsd_run check evaluation-scope`) resolved 12 of the phase's 45 files, because it could not read 16 of the
  summaries. The review used the phase's own diff from `1b078e4` instead.
- [auto] The review had two reviewers by area, and a third for the first round of fixes; the orchestrator read the second
  round. The Warnings were fixed in this stage (#655), as Phase 55.2 did, because most were advice that did not work in
  what this phase adds. Four findings are left in #656. One of them needs the operator: a lone topic branch is taken as
  the base while `develop` waits for a merge (D-02).
- `cargo mutants` was not run: it does not finish on this host and the Mac was unreachable. Executors made hand mutations.
- The container check (`scripts/check-in-container.sh`) was not run in this stage; the push runs it.
- `/gsd-ui-review` was not run: no frontend. `/gsd-mempalace-capture` was not run, because it files the whole shared stage
  again (#351); the phase close files the artifacts.
