---
phase: 56
reviewed_commit: 58eb1a1ed70ab1d34cd24dfd79410ea4573c09e2
reviewed_range: 861c48e..58eb1a1
lens: challenge
reviewers: [codex (gpt-6.3-astra, medium), agy (gemini-4-neon-high, high), pi (deepseek-flash, high)]
date: 2026-12-29
round: 2
---

# Phase 56 code review: external, round 2 (the fixes for #658)

All three lanes returned full reviews, each on its own snapshot. Merged and checked by the operator's agent session.
Tracked in #659.

## Findings

"Binary" means run with the phase's own build in a throwaway repository; "git" means the git behaviour was run (git 2.56.1) and the DevFlow path read; "read" means source only.

### Decided by the operator (2026-12-29)
A. **D-02: `init` no longer takes a branch on its own, except `develop`.** Order: `--base <branch>`; a `base_branch` in `devflow.toml` that passes the checks; local `develop` when it has the planning files; otherwise refuse, list the local branches that have the files, say whether `origin/develop` has them, and name `devflow init --base <branch>`. The "only local branch that tracks it" rule and its two exceptions go. A `base_branch` that is only at origin keeps its own refusal, ahead of everything else, with any number of other candidates.
B. **No printed command may replace an untracked `devflow.toml` in silence.** Where `init`, `doctor` or `start` names a merge, rebase, checkout or switch, and `devflow.toml` is untracked in the checkout the command runs in while the incoming commit tracks it, the text says so and says to move the file aside first.

### Findings
1. **The suggested merge can replace an ignored `devflow.toml`** (Codex; git). `git merge --ff-only refs/remotes/origin/develop` replaced it. `--no-overwrite-ignore` protects a fast-forward only: a merge of diverged branches with that flag still replaced the file (run here). Sites: `setup.rs` `merge_step`, `preflight.rs` stale and diverged texts, `init.rs`. The D-02 test removes `devflow.toml` before it follows the repair, so it cannot see this. Fixed by B.
2. **The merge `init` names may not bring the planning files** (Codex; git). When local `develop` deleted them and origin only has other commits, the merge succeeds and the files stay deleted. Under A the refusal names the merge only when `develop` is strictly behind `origin/develop` and that tree has the file; otherwise it describes where the files are.
3. **The new fetch can move an unrelated local branch** (Codex; git). `fetch_within` (`preflight.rs:555`) runs `git fetch origin +refs/heads/<base>:refs/remotes/origin/<base>`. When that tracking ref is a symbolic ref to a local branch, the forced fetch moved the branch, dropped its unpushed commit and left its worktree out of step. Introduced by ec2504c. Fix shape: refuse a symbolic destination before the fetch, or fetch into a ref of DevFlow's own and compare with that.
4. **Commands for a base named `@`** (Codex, DeepSeek; git). `git checkout @` exits 0 without switching, so the `git rebase` or `git merge` after it changes the branch that is checked out; `git switch @` fails. Sites: `preflight.rs` stale and diverged texts, `commands.rs` discard refusal, `setup.rs`, `init.rs`. Fix shape: for such a name print only a command that names the branch without checking it out (`git branch -f` where a move is enough), or none.
5. **An ignore rule that matches the probe name `x` reads as the run-file rules** (DeepSeek; binary). With a `.gitignore` of only `x`, `init` left out `.worktrees/` and `.devflow/`. With `x` beside root-anchored rules, an untracked `sub/.devflow/notes` was not seen by `init` or `doctor`. `setup.rs:32-33` and `init.rs` `questions` (bbd9729). Fix shape: ask git about the real path, and for the rules ask in a way a rule for another name cannot satisfy.
6. **A nested `.planning/state.json` or `milestone.lock` gets no question** (DeepSeek; read), so a file the base's nested rule covers counts as untracked. `init.rs:583`. Same fix as 5.
7. **Escaped paths are not unescaped** (Antigravity; reproduced by the reviewer). With `core.quotePath`, `"caf\303\251/.devflow/x.txt"` is asked literally and no rule matches. bbd9729. Fix shape: read `git status -z`, and add such a prefix to the property test.
8. **`wait --json` still gives `stage: null`** for a finished run whose state is gone and for `resume_launch_failed` (Antigravity; payloads read here). `pipeline_gate.rs:486`, `pipeline_launch.rs:3192`.
9. **`init` names `git switch develop` when another worktree holds `develop`** (Antigravity; reproduced by the reviewer, source read here). `init.rs:761`. Use `base_holder` as the other texts do.
10. **`git_read` names `--literal-pathspecs` as the verb in its error** (Antigravity; read). `setup.rs:207`.

Superseded by A: Antigravity's finding that an origin-only `base_branch` is dropped when one local candidate exists (`init.rs:730`, test `the_base_choice_follows_the_order`).
