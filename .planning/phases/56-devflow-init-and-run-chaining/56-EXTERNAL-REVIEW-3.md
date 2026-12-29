---
phase: 56
reviewed_commit: 26f5c44ed451bc5a39f2a8fca757a1e9a8d3af50
reviewed_range: 9b70652..26f5c44
lens: challenge
reviewers: [codex (gpt-6.3-astra, medium), agy (gemini-4-neon-high, high), pi (deepseek-flash, high)]
date: 2026-12-29
round: 3
---

# Phase 56 code review: external, round 3 (the fixes for #659)

All three lanes returned full reviews, each on its own snapshot: Codex 4 findings, DeepSeek 3, Antigravity 8, about 12
distinct. Merged and checked by the operator's agent session. Tracked in #661.

## Decision (operator, 2026-12-29)

Approve the Validate gate with these findings open and file them. Items 1 to 3 can lose work or settings, but each needs an
unusual repository state. No fix round followed, so no code changed after the reviewed commit.

## Findings

"Reproduced (build)" means the phase's debug build in a throwaway repository; "reproduced (git)" means the git behaviour
only, with DevFlow's part read from source by the reviewer.

### Can lose work or settings

1. **Rebase advice replays a commit that deletes an untracked `devflow.toml`.** `setup.rs` `settings_aside`/`place_to_join`, `preflight.rs` `diverged_base_message`. The base has diverged; its local commits added and later removed `devflow.toml`; another branch is checked out with an ignored `devflow.toml`. `git checkout develop && git rebase refs/remotes/origin/develop` is printed with no move-aside step, because only the two tips are checked. Found by Codex and Antigravity. Reproduced (git). Fix shape: also ask `git rev-list -n 1 origin..base -- devflow.toml`.
2. **`start`'s fetch moves an unrelated local branch through a second fetch rule.** `preflight.rs` `fetch_within`/`tracking_ref_kind`. With `remote.origin.fetch` also mapping `develop` to a symbolic ref that points at a local branch, the guarded fetch still updates that destination. Codex. Reproduced (git). Fix shape: pass `--refmap=` on the fetch and in the printed fetch.
3. **`init` on a detached HEAD names `git switch <branch>` with no warning.** `init.rs` `decide`, `local_branches`. Only local branches are checked; `git switch develop` creates `develop` from `origin/develop` and replaces an untracked `devflow.toml` when that tree tracks one. Antigravity. Reproduced (build): `mine = 7` became `theirs = 3`.

### Wrong result or wasted steps, nothing lost

4. **Whitelist `.gitignore` (`*` plus `!*/` exceptions) passes the ignore check.** `setup.rs` `scratch_repository`, `missing_in_scratch`, `ignored_paths`: the probed directories do not exist in the scratch repository. `init` leaves out `.worktrees/` and `.devflow/`, `doctor` reports the ignore rules as good, and a phase worktree's files show as untracked. Antigravity. Reproduced (build). Was there before this round.
5. **`init` names `git branch develop refs/remotes/origin/develop` when that tree lacks the planning files and `main` has them.** `init.rs` `no_base`. Setup is reached on the third `init`. Contradicts D-02 step 5 and OPERATIONS.md. DeepSeek. Reproduced (build). Was there before.
6. **`init` names `git merge refs/heads/main` where the merge brings nothing** (`develop` descends from `main` and deleted the planning files): "Already up to date", same refusal again. Codex. Reproduced (build). Was there before.
7. **A staged rename onto `.gitignore` hides its source path.** `pipeline_outcomes.rs` `exact_tree_entries`, `init.rs` `ensure_clean`. With different bytes `init` refuses and names only `.gitignore` (reproduced, build). With the same bytes as the target, Antigravity reads that `init` goes on over a dirty index; not reproduced. Introduced by `fcffdef`.

### Rare wording and edge cases (read or git only)

8. Base named `@`, no worktree: the merge advice names bare `origin/@`, which a tag can shadow (`preflight.rs` `join_in_a_worktree`). DeepSeek. Introduced by `ff8b1cc`.
9. Base named `@` with a gone worktree: the "keep" advice leaves out `git worktree prune` (`diverged_base_message`). DeepSeek and Antigravity. Introduced by `ff8b1cc`.
10. `discard`'s refusal checks `project_root` for the untracked `devflow.toml`, not the checkout it calls "there" (`commands.rs` `refuse_discard_of_a_checked_out_branch`). Antigravity. Introduced by `243f45a`.
11. `init` and `doctor` still take a symbolic `refs/remotes/origin/<base>` for origin's branch and name a merge of it (`setup.rs` `standing_to_origin`, `branch_from_origin`). Antigravity.
12. With `base_branch = "develop"` and only `main` holding the planning files, `init` says both to create `develop` and that `base_branch` has to change (`init.rs` `choose_base`). Antigravity. Introduced by `37a7f24`.

### Not confirmed

Codex reported that `.devflow/*` with `!.devflow/[a-z]*` exposes state files. In the build's run the state file stayed ignored through `.devflow/.gitignore`; not taken.

The run's own internal review (`56-REVIEW.md`) added three more, WR-83, WR-85 and WR-87: items 13 to 15 of #661.
