---
phase: 56
reviewed_commit: 29afc15c2d915f734e1022b65ab2f0de8e722158
lens: challenge
reviewers: [codex (gpt-6.3-astra, medium), agy (gemini-4-neon-high, high), pi (deepseek-flash, high)]
date: 2026-12-29
round: 1
---

# Phase 56 code review: external, challenge lens

All three lanes returned full reviews, each on its own snapshot without `.planning/` apart from the phase's CONTEXT.md. The
diff also held workspace-only scripts that are not part of the phase; no finding is about them. The findings below were
merged and checked by the operator's agent session. Tracked in #658.

## Findings

Severity is mine after checking, not the reviewer's. "Binary" means run with the phase's own build (4f2e707, same source as 29afc15) in a throwaway repository; "git" means the git behaviour was run and the DevFlow path read; "read" means source only.

### Settings or work can be lost
1. **`start --no-worktree` replaces an ignored `devflow.toml`** (Codex; binary). `feature_start_at` (`git.rs:242`) runs `git checkout -b`, which overwrites ignored files. With `--base alternate`, where `alternate` tracks its own `devflow.toml`, the operator's file is replaced, and after a refused start it is gone. Fix shape: refuse before anything is overwritten (`--no-overwrite-ignore`), on the fork and on the restore.
2. **`init` overwrites an edit to `devflow.toml` made during its commit** (Codex; binary). The new text is prepared before the commit and renamed over the file after it (`init.rs`, `write` and `replace_settings`). A `post-commit` hook that appended a line lost it, and `init` exited 0. Fix shape: compare the file's existence, type and bytes with what was read, and keep the newer file with a message that the commit was made and `init` must run again. A file that appears where there was none counts too.
3. **The diverged-base advice names a bare `git reset --hard origin/<base>`** (Antigravity; binary for the text, git by the reviewer for the effect). That branch of `diverged_base_message` (`preflight.rs:749-758`) is used when no worktree has the base checked out, so the command resets whatever branch is checked out. Fix shape: name a command that moves only the base.

### A command or check gives the wrong result
4. **`start` can miss new commits on origin** (Codex; git). `fetch_within` (`preflight.rs:549`) names no destination. With a `remote.origin.fetch` that leaves the base out, the fetch succeeds, `refs/remotes/origin/<base>` stays old and the base reads as current. Fix shape: give the fetch an explicit destination.
5. **Printed commands use short names that a tag can shadow** (Codex, DeepSeek, Antigravity; git). With a tag `origin/develop`, `git merge --ff-only origin/develop` says "Already up to date" and `develop` stays behind; `git branch develop origin/develop` fails or starts at the wrong commit. With a tag `develop`, `git push -u origin develop` fails. With a remote tag, `git fetch origin develop` does not move the tracking ref. Sites: `preflight.rs:203-216, 720-760`, `setup.rs:413-432, 650-658`, `init.rs:1036`, `commands.rs:175-186`; look for others. Fix shape: full refs in every printed command that takes a revision or a refspec (D-14 for the commands the operator runs).
6. **A refused start from a branch named `@` stays on the phase branch** and says the checkout was restored (Codex, Antigravity; git). `git checkout @` exits 0 without moving. `undo_checkout_start` (`run_ownership.rs:487`) looks at `HEAD` only after an error. Fix shape: check `HEAD` after a success too.
7. **`discard` suggests `git switch <base>` when another worktree has the base** (Antigravity; reproduced by the reviewer, source read here). `refuse_discard_of_a_checked_out_branch` (`commands.rs:4319`) asks only whether the base is gone. It happens with a run stacked on a phase branch.
8. **A missing base named by `--base`, the variable or `devflow.toml` gets `git branch X origin/X` even when origin has no X** (DeepSeek; git). `ensure_base_is_a_local_branch` (`commands.rs:175`).
9. **`echo '*' >> .gsd/.gitignore` loops when that file has no closing newline** (Antigravity; the text by binary, the loop by the reviewer). The line becomes `foo*`. `init.rs:455`.

### Setup checks that pass or fail wrongly
10. **A tracked file under `.worktrees/` passes `init` and `doctor`** (DeepSeek; binary). `derived_paths` (`setup.rs:344`) leaves `.worktrees/` out, against D-05 and D-09. `doctor` says "ignored and untracked".
11. **An untracked file under a nested `.worktrees/` or `.devflow/`, or a nested `devflow.toml`, counts as covered when the base's rules are anchored to the root** (Antigravity; binary). `git status` showed `?? sub/`; `init` exited 0 and `doctor` said "nothing is uncommitted". `is_covered` (`init.rs:530`). Also when the base tracks `devflow.toml` (read).
12. **`doctor` in a linked worktree of a project that is not set up checks that worktree, calls it "the primary checkout", and says to run `devflow init`, which refuses there** (Antigravity; binary).

### What DevFlow says
13. **The deleted-base notice (D-13.4) is not printed at one site** (DeepSeek, Antigravity; read). `agent_result.rs:3461` only logs it, and logging is off unless `RUST_LOG` is set. The other consumers print it. The idle-timeout log line in `monitor.rs` is a log by design (D-13.4 names it a log); check the notice reaches its record.
14. **A gate reopened for changed reviewers has no short approve form for `wait`** (Antigravity; read). `reopen_verification_gate` (`pipeline_outcomes.rs:3290`), and `every_verification_gate_site_sets_a_short_form` lists it as an exception. D-22 names this site as covered; only the gate's *context* must stay byte for byte, and the short form has its own key.
15. **`wait --json` gives `stage: null` after an abort** (DeepSeek; read). `workflow_aborted` records no stage, although `abort_started` just before it does.
16. **A start that fails before git moved `HEAD` still runs a checkout and says it restored it** (Antigravity; read). `run_ownership.rs:487`.
17. **`init` refuses a base whose name ends in U+00A0** and says another worktree has it (Antigravity; binary). `checked_out` (`init.rs:942`) trims all Unicode white space, not the newline.

## Decided by the operator with this review

D-02 gets one more case (#656, WR-81): when a local `develop` exists without the planning files and `origin/develop` has
them, `init` refuses and names the merge, also when exactly one other local branch has the files. `--base` still selects
that branch.

## Not taken

`GitFlow::merge_feature_into_develop` with a base named `@`: no production caller, older than the phase. The other three
findings of #656 and #657 stay for later (P3).
