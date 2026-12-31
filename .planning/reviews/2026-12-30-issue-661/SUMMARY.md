# External review of the #661 items 1 and 3 and #653 fix

Lanes: Codex (gpt-6.3-astra, medium) and Antigravity (gemini-4-neon-high, high) on the uncommitted first version; Codex again on 567ef3b.

## Confirmed and fixed before 567ef3b

- init on a detached HEAD listed refs and missed a branch named `topic/HEAD` and fetch rules outside refs/remotes (both; reproduced with git). The move is now named whenever devflow.toml is untracked there.
- The rebase warning also appeared for a base whose worktree is gone, where the refusal names a merge (Antigravity).
- The race test never moved origin's ref (both). Added; the mutation fails it.
- Stale comments and the allow list of bare_revision_scan.rs (Antigravity).

## Accepted

- The rebase warning can name commits that git skips because origin has them too (Codex, Medium). A needless move, nothing lost.
- (Fixed in ac96e7d, see rounds 3 and 4.) A base that is a symbolic ref to a checked-out branch was fast-forwarded together with that branch.
- The success line names `origin/<base>` also when that ref moved in the same moment (Codex round 2, Low).

## Codex, round 1

**High — Detached `init` still misses two remote-only branches that overwrite the operator’s file.**

- `crates/devflow-cli/src/setup.rs:407` — `name.ends_with("/HEAD")`. This excludes a real branch named `feature/HEAD`. The comment at line 406, “The pointer to a remote's default branch,” is false for this case.
- `crates/devflow-cli/src/setup.rs:400` — `"refs/heads", "refs/remotes"`. A configured fetch refspec can store remote-tracking branches elsewhere. I used `+refs/heads/develop:refs/cache/origin/develop`.

I reproduced both with Git 2.98.0 in throwaway repositories. From detached HEAD, the proposed enumeration omitted the relevant commit after filtering. `git switch feature/HEAD` and `git switch develop` each created a tracking branch and replaced the ignored file’s contents from `mine` to `theirs`. A conventional `refs/remotes/origin/develop` control appeared in the enumeration.

**Medium — The rebase warning claims commits will replay when Git skips them.**

`crates/devflow-cli/src/setup.rs:453–456` — `"--full-history"` and `"the rebase replays commits of `{local}` that can have their own"`. The same overstatement appears in `CHANGELOG.md:73–74`, “which the rebase that `devflow start` names would replay over yours”.

I created a diverged `develop` that added and removed `devflow.toml`, with both changes independently cherry-picked onto origin. The proposed `rev-list` returned a commit, triggering the warning. The printed checkout and rebase succeeded, Git reported both commits as “skipped previously applied commit”, and the ignored file retained `mine`. This is an unnecessary warning on an ordinary branch.

**Medium — The race regression test would pass with half the fix broken.**

`crates/devflow-cli/src/preflight.rs:4956–4971` — `match moved_to` changes only the local ref, and the success control compares against `tip_of(root, &Revision::origin_branch("develop"))`.

By inspection, replacing the captured remote SHA at line 1172 with a fresh resolution of origin would pass every new case. If origin were force-updated to an unrelated commit after comparison, that implementation could discard local history despite the local CAS succeeding. The test needs a remote-only movement case asserting that the written SHA is the originally compared one.

I found no changed currency classification for ordinary, stable bases by inspection. Rust execution remains unverified as requested.


## Antigravity, round 1

### 1. `bare_revision_scan` test suite breaks on stale `ALLOWED` entries and 5 unallowed new sites

`CHANGE.diff` did not update [bare_revision_scan.rs](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/tests/bare_revision_scan.rs). `no_production_code_passes_a_bare_branch_as_a_revision` fails on two assertions:

- **Stale `ALLOWED` entries** ([bare_revision_scan.rs:1039-1056](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/tests/bare_revision_scan.rs#L1039-L1056)): `"rref"`, `"&local_sha"`, and `"&remote_sha"` under `ensure_base_ref_current_to` remain in `ALLOWED`, but `CHANGE.diff` removed `resolve`, `local_sha`, and `remote_sha` from `ensure_base_ref_current_to` ([preflight.rs:1118-1129](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L1118-L1129)). [bare_revision_scan.rs:1319](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/tests/bare_revision_scan.rs#L1319) fails with `"stale entries in ALLOWED"`.
- **Unallowed sink and git-list findings** (`SINKS` at [bare_revision_scan.rs:79-89](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/tests/bare_revision_scan.rs#L79-L89) includes `("Revision::commit", &[0])` and `("fast_forward_base_ref", &[2, 3])`):
  - [preflight.rs:543-545](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L543-L545) (`tip_of`): `Revision::commit(String::from_utf8_lossy(&out.stdout).trim())` — arg 0 is not traced to a `Revision` by `is_revision`.
  - [preflight.rs:1170-1172](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L1170-L1172) (`settle_base_ref`): `fast_forward_base_ref(project_root, base, local.as_str(), remote.as_str())` — `local` and `remote` are bound in the pattern `if let Some(ComparedTips { local, remote }) = tips`, where `is_in_a_pattern` ([bare_revision_scan.rs:641-655](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/tests/bare_revision_scan.rs#L641-L655)) causes `is_bound_to_a_revision` to return `false` for both.
  - [setup.rs:408](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/setup.rs#L408) (`settings_aside_for_any_branch`): `.find(|(id, _)| has_settings(root, &Revision::commit(id)).unwrap_or(false))` — `id` is bound in closure parameters (`is_in_closure_parameters` returns `true`).
  - [setup.rs:454](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/setup.rs#L454) (`place_to_rebase`): `let touches = git_read(root, &[&args[..], &["--", DEVFLOW_TOML]].concat());` — the outer `[` is directly enclosed by `git_read(`, so `starts_a_git_call` ([bare_revision_scan.rs:482-520](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/tests/bare_revision_scan.rs#L482-L520)) returns `true`, `verb` is `&args[..]` (`literal: None`), and [bare_revision_scan.rs:883-887](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/tests/bare_revision_scan.rs#L883-L887) reports `&args[..]` as an unknown git verb.

**How checked:** Static trace of `Production::git_lists`, `is_revision`, `is_bound_to_a_revision`, `bare_revisions`, and `ALLOWED` in [bare_revision_scan.rs](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/tests/bare_revision_scan.rs) against the diff (without running `cargo`).

---

### 2. `place_to_rebase` treats `BaseHolder::Gone` as a rebase, emitting a false warning about a nonexistent rebase

In [setup.rs:443-444](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/setup.rs#L443-L444) and [setup.rs:456](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/setup.rs#L456):
```rust
    let rebases =
        matches!(holder, BaseHolder::Nowhere | BaseHolder::Gone) && switches_by_name(base);
...
        let theirs = format!("the rebase replays commits of `{local}` that can have their own");
```

For `BaseHolder::Gone` (when `switches_by_name(base)` is true), `BaseHolder::run_there` ([preflight.rs:766-769](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L766-L769)) returns `Some(...)` with `git worktree prune`, `git switch <base>`, and `git merge refs/remotes/origin/<base>`. `diverged_base_message` ([preflight.rs:940-945](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L940-L945)) therefore prints a **merge**, never a rebase.

When a diverged base whose worktree directory was deleted once had and removed `devflow.toml` (neither tip has it), `place_to_rebase` fires anyway and inserts `"the rebase replays commits of \`refs/heads/<base>\` that can have their own"` before `git worktree prune` / `git switch` / `git merge` — naming a rebase that is not in the message and asking for an unnecessary move. Only `BaseHolder::Nowhere` reaches the `rebase` branch in `diverged_base_message`.

The new test `the_rebase_of_start_does_not_replace_a_devflow_toml_through_an_older_commit` ([preflight.rs:4873-4931](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L4873-L4931)) only tests `held = false` (`Nowhere`) and `held = true` (`UnderRoot(".")`), missing `Gone`.

**How checked:** Code trace of `place_to_rebase` -> `diverged_base_message` -> `BaseHolder::run_there`, plus a throwaway git repository where `develop` added and removed `devflow.toml`, diverged from `origin/develop`, was held in a deleted linked worktree, and `git worktree prune && git switch develop && git merge refs/remotes/origin/develop` preserved the ignored untracked `devflow.toml`.

---

### 3. `settings_aside_for_any_branch` misses remote branches ending in `/HEAD` (and custom fetch refspecs), and has an untrue comment

In [setup.rs:399-408](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/setup.rs#L399-L408):
```rust
    let refs = git_read(
        root,
        &["for-each-ref", format, "refs/heads", "refs/remotes"],
    )?;
    let refs = String::from_utf8_lossy(&refs);
    let theirs = refs
        .lines()
        .filter_map(|line| line.split_once(' '))
        // The pointer to a remote's default branch, which is in the list itself.
        .filter(|(_, name)| !(name.starts_with("refs/remotes/") && name.ends_with("/HEAD")))
        .find(|(id, _)| has_settings(root, &Revision::commit(id)).unwrap_or(false));
```

- **Missed case (`*/HEAD` branch):** A real remote branch named `foo/HEAD` is stored at `refs/remotes/origin/foo/HEAD`. It is not a symbolic ref (`%(symref)` is empty), so the comment on line 406 is not true, and line 407 filters it out. From a detached `HEAD`, `git switch foo/HEAD` DWIM-creates local `foo/HEAD` from `refs/remotes/origin/foo/HEAD` and silently replaces an ignored untracked `devflow.toml`. Using `%(symref)` in `for-each-ref` distinguishes symbolic refs like `refs/remotes/origin/HEAD` from real branches.
- **Missed case (custom fetch refspec):** If `remote.<name>.fetch` stores remote-tracking refs outside `refs/remotes/` (e.g. `+refs/heads/*:refs/custom/origin/*`), `for-each-ref ... refs/heads refs/remotes` skips them, but `git switch <branch>` still DWIM-creates the local branch from `refs/custom/origin/<branch>` and replaces `devflow.toml`.
- **Test gap:** `a_switch_from_a_detached_head_keeps_an_untracked_devflow_toml` ([init_e2e.rs:1403-1439](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/tests/init_e2e.rs#L1403-L1439)) never puts `devflow.toml` on the remote's default branch (`HEAD` target) or on a `*/HEAD` branch, so deleting line 407 still passes the test and the `foo/HEAD` miss is untested.

**How checked:** Throwaway git repositories: (1) remote branch `foo/HEAD` with `devflow.toml`: `for-each-ref` printed `refs/remotes/origin/foo/HEAD` with empty `%(symref)`, and `git switch foo/HEAD` from detached `HEAD` created local `foo/HEAD` and replaced `devflow.toml`; (2) `remote.origin.fetch=+refs/heads/*:refs/custom/origin/*`: `git switch develop` created local `develop` and replaced `devflow.toml`.

---

### 4. `settings_aside_for_any_branch` false-positives when a local branch shadows a remote-tracking branch

In [setup.rs:399-409](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/setup.rs#L399-L409), all refs under `refs/remotes` are checked without excluding branch names that already exist under `refs/heads`.

If local `main` exists without `devflow.toml` while `refs/remotes/origin/main` has `devflow.toml` (e.g. fetched from upstream but not merged locally), `devflow init` on a detached `HEAD` tells the operator to move `devflow.toml` aside because `` `refs/remotes/origin/main` has its own ``. Yet `git switch main` switches to local `main` (leaving `devflow.toml` intact) and `git switch origin/main` is rejected by git (`fatal: a branch is expected, got remote branch 'origin/main'`), so no `git switch <branch>` can check out `refs/remotes/origin/main`. This also makes [CHANGELOG.md:74-75](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/CHANGELOG.md#L74-L75) (`"when only a remote's branch has one, which git switch <branch> would check out"`) inaccurate in that case.

**How checked:** Throwaway git repository with `refs/heads/main` (no `devflow.toml`), `refs/remotes/origin/main` (with `devflow.toml`), detached `HEAD`, and ignored `devflow.toml`: `git switch main` preserved `devflow.toml` and `git switch origin/main` exited non-zero.

---

### 5. `a_base_that_moves_after_the_comparison_is_left_alone` would still pass if `settle_base_ref` re-read `origin/<base>` instead of using `ComparedTips.remote`

In [preflight.rs:4937-4982](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L4937-L4982), the test mutates only `refs/heads/develop` between `base_ref_currency_to` and `settle_base_ref` (`"nowhere"`, `"a commit of its own"`, `"an older commit"`, `"deleted"`). It never mutates `refs/remotes/origin/develop`.

If `settle_base_ref` ([preflight.rs:1172](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L1172)) kept `local.as_str()` as `expected_old` but broke rule 3 by re-resolving `refs/remotes/origin/<base>` for `new`, every case in this test would still pass — even though another process rewriting `refs/remotes/origin/<base>` (e.g. fetching a force-pushed remote branch) between comparison and `update-ref` would then pass the CAS (`expected_old` still matches `refs/heads/<base>`) and overwrite `<base>` with a non-descendant commit, dropping commits.

**How checked:** Read [preflight.rs:4937-4982](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L4937-L4982) and verified in a throwaway git repo that `git update-ref refs/heads/develop <new> <old>` succeeds unconditionally when `<old>` matches `refs/heads/develop` regardless of ancestry to `<new>`.

---

### 6. Stale / contradictory comments in `preflight.rs`

- [preflight.rs:1102-1105](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L1102-L1105) (doc comment on `ensure_base_ref_current`):
  > `/// On ANY failure (checked out anywhere, either endpoint unresolvable, the`
  > `/// compare-and-swap refusing, spawn error, non-zero exit) this falls`
  > `/// through to the same refusal — never proceed silently after a failed`
  > `/// fast-forward.`

  Directly contradicts both the updated paragraph above it ([preflight.rs:1091-1092](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L1091-L1092)) and `settle_base_ref` ([preflight.rs:1180-1182](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L1180-L1182)): when the CAS refuses because `base` moved (or when `tip_of` fails to resolve `base`), it returns `moved_base_message`, not `stale_base_message`; and endpoints are already resolved in `base_ref_currency_within` before `Behind` is produced.

- [preflight.rs:3947-3949](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs#L3947-L3949) (comment in `fast_forward_base_ref_never_writes_into_a_hostile_git_dir`):
  > `// production: \`ensure_base_ref_current\`'s own \`resolve\` closure`
  > `// (migrated by this same task) would, under a real hostile`
  > `// \`GIT_DIR\`, resolve \`local_sha\`/\`remote_sha\` from that same`

  `ensure_base_ref_current_to` no longer has a `resolve` closure or `local_sha`/`remote_sha` (replaced by `tip_of` and `ComparedTips`).

**How checked:** Direct comparison of those comments against `base_ref_currency_within`, `ensure_base_ref_current_to`, and `settle_base_ref` in [preflight.rs](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev661/agy/crates/devflow-cli/src/preflight.rs).


## Codex, round 2

Two defects remain.

1. **High — `crates/devflow-cli/src/preflight.rs:1172`**
   > `&& fast_forward_base_ref(project_root, base, local.as_str(), remote.as_str())`

   The compare-and-swap checks the commit ID but still follows a symbolic ref. If another process replaces `develop` with a symbolic ref to the checked-out `other` branch at the same commit, the fast-forward moves `other` too.

   **Verified** in a throwaway repository. `git worktree list --porcelain` listed only `other`, and `git update-ref` succeeded and advanced both refs. With the symbolic ref removed, the same update left `other` unchanged.

2. **Low — `crates/devflow-cli/src/preflight.rs:1176`**
   > `"advanced \`{base}\` to \`{remote_ref}\` ({count} commit(s) fast-forwarded)"`

   When the remote-tracking ref changes after comparison, the success message can incorrectly report that the local base now matches it.

   **Checked** against the new race test at lines 4975–4995. The `"nowhere, origin's did"` case rewinds `origin/develop` and expects the local branch to advance to the previously compared commit. The test never checks the success message.

No other defects identified in the requested scope. Cargo was not run.


## Rounds 3 and 4: Codex on the follow-up ac96e7d

Claude Fable 5.2 read 567ef3b in between and named four small points; ac96e7d addresses them. Round 3 showed that following the pointer of a symbolic base opens more holes, so start refuses such a base instead. After round 4 one line of text changed (a pointer's target need not be a local branch); that line was not reviewed again.

Accepted from rounds 3 and 4: a pointer made between the check and the write is replaced (no commit lost); a cyclic graft, a hand-made root ref or a fetch rule into FETCH_HEAD hides a commit from `rev-list --all`; a base that points to origin's own remote-tracking ref follows the fetch.

### Round 3

Five defects reproduced with Git 2.98.0 in throwaway repositories.

1. **High — The suggested recovery command can still move a checked-out branch.** `crates/devflow-cli/src/preflight.rs:1208,869`
   > `place_to_join(project_root, base, &origin)`  
   > `git checkout {base_word} && git merge --ff-only {remote_word}`

   The refusal looks up the alias instead of its target. I checked out `other` in a linked worktree, pointed `develop` at `other`, then ran the suggested checkout and merge in the primary worktree. Both commands succeeded. The linked worktree subsequently reported `D  devflow.toml`. The new test at line 5051 uses the primary checkout and misses this case.

2. **High — Retargeting the alias can advance the wrong branch.** `crates/devflow-cli/src/preflight.rs:1187–1195`
   > `let branch = branch_behind(project_root, base);`

   I resolved `develop → a`, changed it to `develop → b`, then performed the exact conditional `update-ref --no-deref` against `a`. It succeeded, advancing `a` while `develop` remained stale. The function would report success. The late-pointer test at lines 5061–5066 creates the pointer before `settle_base_ref`, leaving this interval untested.

3. **High — Lossy UTF-8 conversion can select an unrelated branch for writing.** `crates/devflow-cli/src/preflight.rs:637,1011`
   > `String::from_utf8_lossy(&out.stdout)`  
   > `target.strip_prefix("refs/heads/").map(str::to_string)`

   I created distinct branches named `bad\xff` and `bad�` at the same commit, with `develop` pointing to the former. Git returned the raw `ff` byte. Updating the converted name succeeded and advanced only `bad�`. The actual base remained stale.

4. **High — Neither tip containing the file does not guarantee a successful rebase leaves it absent.** `crates/devflow-cli/src/setup.rs:474–475`
   > `// Neither tip has the file, so nothing is in its place after the rebase.`

   I constructed a merge whose side branch added `devflow.toml` and whose merge result omitted it. Both tips lacked the file. Ordinary `git rebase` succeeded, replayed the addition, dropped the merge resolution, and left a tracked `devflow.toml`. Following “move it back afterwards” would overwrite that file. The test at `preflight.rs:4966–4969` accepts the saved copy as proof without checking the restoration destination.

5. **Medium — An empty history query does not universally establish that switching is safe.** `crates/devflow-cli/src/setup.rs:395–396,415–417`
   > `without one no branch can have it.`

   I reproduced two counterexamples. A self-parent graft on the commit containing the file made the exact `rev-list` exit successfully with empty output. Separately, a remote fetch mapping to a manually populated `ALT_HEAD` root ref allowed `git switch mine` to discover a commit outside `--all`. In both cases switching replaced the ignored operator file. The graft case requires cyclic history, and the root-ref case requires unusual configuration.

No snapshot edits or Cargo runs.


### Round 4

**Four defects reproduced with Git 2.98.0.**

1. **High — `preflight.rs:1198–1199`**  
   > `&& fast_forward_base_ref(project_root, base, local.as_str(), remote.as_str())`

   A pointer created after the symbolic-ref check can still be overwritten. I made `develop` symbolic to `other` at the expected old commit, then ran `update-ref --no-deref` with that commit as the guard. Git succeeded, replacing the pointer with a direct ref. With `develop` checked out, `worktree list` reported `other`, and the update left a staged deletion. The test at `preflight.rs:5074–5079` creates the pointer **before** `settle_base_ref`, missing this race.

2. **High — `setup.rs:408–417`**  
   > `"--all"`  
   > `.map_or(true, |commit| !commit.is_empty())`

   A Git-generated `FETCH_HEAD` can supply a switchable branch that `--all` misses. I fetched an otherwise unreachable commit containing `devflow.toml` and configured `+refs/heads/foo:FETCH_HEAD`. The exact history query succeeded with empty output. `git switch foo` created the branch and overwrote my ignored settings. Adding a conventional remote-tracking ref made the query return the commit. This requires no hand-made root ref.

3. **High — `preflight.rs:658,1156–1161`**  
   > `TrackingRef::Plain => fetch_within(project_root, base, bound)`

   The local symbolic-ref check happens after fetching. I pointed `develop` at `refs/remotes/origin/develop`, with origin one commit ahead. The exact fetch advanced the effective local base before comparison. Both tips then matched, bypassing the refusal entirely.

4. **Medium — `preflight.rs:922`**  
   > `Start from the branch it points to, with its name after --base`

   The target need not be a local branch. I pointed `develop` at `refs/tags/old`. Git accepted it, `show-ref --verify refs/heads/develop` succeeded, and `symbolic-ref` returned the tag. The suggested target cannot pass the local-branch requirement in `commands.rs:151–159` when no corresponding branch exists.

