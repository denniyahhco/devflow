**Blocking findings remain.** The follow-up closes several specific interruption windows, but the push still permits an unapproved local commit, and replay can approve a tree that violates the cutter’s exclusion rules.

## Blocking findings

[MAJOR] **`scripts/close-phase.sh:590–606,648–651` — The commit approved, pushed and recorded can be three different things.** Reproduced with local Git refs and a simulated push. Start with `cut.ok=B`, `cut.pushed=A`, and local PR tip `B`. Run `scripts/close-phase.sh pr 56`. After `cut_step` validates `B`, advance the local PR branch with `git update-ref refs/heads/feature/phase-56-pr "$foreign" "$B"`, where `$foreign` descends from `B`. Lines 603–605 push the branch by name, so Git offers `$foreign`. Line 606 records `B`. `ensure_pr` subsequently compares the GitHub head against the mutable local branch, allowing `$foreign` to pass. My experiment offered `7d10d4c` while recording `ac83237`. The compare-and-swap at line 455 protects replay but leaves publication exposed.

[MAJOR] **`scripts/close-phase.sh:375–378,598–606` — An interrupted publication still permits overwriting a deliberate remote rollback.** Reproduced with simulated remote tips. Publish `A`, replay `B`, successfully push `B`, and kill the process before line 606. Have another operator restore the remote branch to `A`. Rerun `scripts/close-phase.sh pr 56` without changing the phase. `cut.ok=B`, `cut.pushed=A`, and remote `A` satisfy the new ownership check. The script offers `B` again. This is the secondary failure explicitly described in `.review/earlier-agy.md`. The new test at `crates/devflow-cli/tests/close_phase_script.rs:1287–1299` starts with an up-to-date push record and cannot detect it. The persisted state is indistinguishable from an ordinary failed push.

[MAJOR] **`scripts/close-phase.sh:397–406,424–438,458` — Changing the manifest after publication leaves newly forbidden files in the approved PR.** Reproduced. Publish a cut containing `Private/code`. On the phase branch, add `only Private/` to `.workspace-divergence`, commit it, and rerun `scripts/close-phase.sh pr 56`. Replay reports zero commits, advances `cut.ok.source`, and retains `Private/code` on the PR. I confirmed this with `git ls-tree -r --name-only pr`. A fresh cutter evaluates the current manifest against the entire selected history and audits every resulting commit at `scripts/cut-pr-branch.sh:143–152,349–365`. Replay evaluates only new patches. A newly declared workspace-only file can therefore survive into the merge without warning.

[MAJOR] **`scripts/close-phase.sh:397–399,424–425,483,490` — Replay reads exclusion rules from a different revision than the commits it approves.** Reproduced by advancing the phase branch between source capture and manifest lookup. Start with phase tip `C` adding `second`, then commit a manifest change declaring `only second` before `read_never_upstream` runs. Replay reads the newer manifest, processes the range ending at `C`, reports zero commits, and records `C` as approved while omitting `second`. Removing the concurrent manifest change restores the replay. The inverse ordering can expose a workspace-only path if the newer manifest removes its exclusion. Both manifest reads need to use the captured source revision.

[MINOR] **`scripts/close-phase.sh:593–596,603–607,839` — A kill after a successful push leaves the temporary worktree indefinitely attached.** Reproduced by leaving the push worktree registered at the published tip and rerunning the unchanged cut. Kill the original process after line 605 with `SIGKILL`, then run `scripts/close-phase.sh pr 56`. The remote-equals-tip path returns before `remove_push_worktree`. `git worktree list` still shows `.worktrees/_close-out-push` holding the PR branch. The eventual printed `git branch -d feature/phase-56-pr` consequently fails. Repeating `pr` does not repair it.

## Round 2 dispositions

### Codex follow-up findings

| Finding | Verdict | Current evidence |
|---|---|---|
| Unchanged source bypasses remote ownership | **FIXED** for a current push record | `scripts/close-phase.sh:592–600`. The stale-record rollback above remains. |
| Two interruptions lose the published head | **FIXED** | `scripts/close-phase.sh:454–458` persists the recovered published head before replacing approval. |
| Rollback discards a concurrent local commit | **FIXED** for the original rollback | `scripts/close-phase.sh:379–382,455–457` uses the previously validated tip. The later push race remains. |
| Literal pathspec mode silently drops fixes | **FIXED** | `scripts/close-phase.sh:34–35`; regression assertion at `crates/devflow-cli/tests/close_phase_script.rs:1342–1355`. |
| Failed remote query permits push | **FIXED** | `scripts/close-phase.sh:592,803` uses standalone assignments. |
| Final PR record is truncated on interruption | **FIXED** for partial writes | `scripts/close-phase.sh:741–742`. A kill before replacement still preserves the previous verified record. |

### Agy follow-up findings

| Finding | Verdict | Current evidence |
|---|---|---|
| Missing or stale `cut.pushed` strands subsequent replay | **FIXED** for recovery | `scripts/close-phase.sh:375–382,454–458`. The separate deliberate rollback case remains **NOT FIXED** at `:598–605`. |
| Unchanged rerun overwrites a rolled-back branch | **FIXED** for a current push record | `scripts/close-phase.sh:598–600`. |
| Remote-query failure falls through to push | **FIXED** | `scripts/close-phase.sh:592,803`. |
| Non-atomic `pr` replacement | **FIXED** | `scripts/close-phase.sh:741–742`. |
| Recovery, rollback and manifest test gaps | **NOT FIXED** in full | `crates/devflow-cli/tests/close_phase_script.rs:1287–1338` adds the first two scenarios, but `:1147–1184` still lacks directory, manifest-read failure and base-diverged replay coverage. `:923–928` still accepts any run that creates `cut.ok`. |

### Earlier findings carried into round 2

| Finding | Verdict | Current evidence |
|---|---|---|
| Unterminated manifest and suppressed manifest reads | **FIXED** | `scripts/close-phase.sh:397–403` |
| Arbitrary remote ancestor accepted | **FIXED** for an unrecorded ancestor | `scripts/close-phase.sh:375–382,598–600` |
| Kill between replay ref advancement and approval | **FIXED** | `scripts/close-phase.sh:454–458` |
| Failed merge and cached-diff queries swallowed | **FIXED** | `scripts/close-phase.sh:420–422,441–443` |
| Existing checkout of PR branch overwritten | **FIXED** for an existing holder | `scripts/close-phase.sh:427–432` |
| Amended unpushed fix wedges recovery | **FIXED** | `scripts/close-phase.sh:375–382,454–458` |
| Early workspace merge hides skipped phase work | **NOT FIXED**, intentional | `scripts/close-phase.sh:353`; `scripts/cut-pr-branch.sh:202` |
| Later review note never carried | **NOT FIXED**, intentional | `scripts/close-phase.sh:553–559` |
| Base-diverged replay and full-run #664 coverage | **NOT FIXED** | `crates/devflow-cli/tests/close_phase_script.rs:923–928,1170–1183` |

## Remaining test weakness

[MINOR] **`crates/devflow-cli/tests/close_phase_script.rs:1316–1318` — The amended-fix recovery test accepts the original bad fix.** Run `pr_recovers_when_the_push_was_never_recorded_and_the_next_one_fails`. The assertions require success and a remote tip whose parent is `first`. Both the original `bad\n` commit and the amended `good\n` commit satisfy that condition. A regression that republishes the rejected content passes this test. Assert the remote blob with `git show <tip>:one.txt` and require `good\n`.

## Verification limits

[auto] Used disposable repositories beneath the supplied snapshot, sourced the reviewed shell functions, and simulated remote reads and publication to avoid contacting any remote. Removed the scratch repositories afterward.

The replay state-write sequence at `scripts/close-phase.sh:454–458` survives the individual interruption points by inspection, assuming one writer and an unchanged remote. Actual network publication, Rust test execution and concurrent process scheduling remain unverified. No reviewed files were edited or workspace build run.
