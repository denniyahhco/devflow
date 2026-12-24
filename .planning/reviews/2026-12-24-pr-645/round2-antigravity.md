## CONFIRMED Findings

### 1. Regressions & `cleanup_finished_state`

#### [blocking] `cleanup_finished_state` never checks `state.worktree_path`, so a finished run whose recorded worktree sits outside lexical `.worktrees/` (e.g. symlinked `.worktrees`) has its state and branch deleted while its dirty worktree is still on disk
- **Location:** [commands.rs:1946-1948](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L1946-L1948) and [commands.rs:2435-2437](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2435-L2437), [commands.rs:2469-2528](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2469-L2528)
  > ```rust
  > for wt in worktrees
  >     .iter()
  >     .filter(|wt| wt.path.starts_with(&worktrees_dir))
  > ```
  > ```rust
  > workflow::Existing::Loaded(state) if state.finished => {
  >     return cleanup_finished_state(project_root, phase, existing, worktrees);
  > }
  > ```
- **Trigger:** `<project_root>/.worktrees` is a symlink to `/scratch/wt` (or `state.worktree_path` records any path whose git-canonicalized `wt.path` does not lexically `starts_with` `project_root.join(".worktrees")`). Phase 5 finishes with `state.worktree_path = Some("/repo/.worktrees/phase-05")`, `feature/phase-05` merged into `develop`, and uncommitted files in `/scratch/wt/phase-05` (with detached `HEAD` or another branch checked out there, or after switching `/scratch/wt/phase-05` away from `feature/phase-05` as `cleanup_finished_state` itself instructs).
- **Wrong result:** Before this commit, skipping `wt` in the first loop fell through to `cleanup_state_only`, which unconditionally kept every finished state (`CleanupOutcome::Kept`). Now `cleanup_state_only` dispatches to `cleanup_finished_state`, which assumes no worktree remains without checking `state.worktree_path` against `worktrees` or disk:
  1. While `/scratch/wt/phase-05` still has `feature/phase-05` checked out, `cleanup_finished_state` falsely reports `(the run finished, ..., with no worktree): its merged branch feature/phase-05 is checked out at /scratch/wt/phase-05; switch that checkout to another branch, then run devflow cleanup again`.
  2. Once `/scratch/wt/phase-05` is on another branch or detached `HEAD`, `cleanup_finished_state` deletes `feature/phase-05` and deletes `.devflow/state-05.json`, orphaning the run's recorded dirty worktree on disk without checking `uncommitted_changes`.

---

#### [should-fix] `cleanup_finished_state` uses the pre-holder `worktrees` snapshot and runs before `worktree::prune`, breaking both concurrent checkout changes (`#560`) and hand-deleted worktree directories
- **Location:** [commands.rs:1945](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L1945), [commands.rs:1998](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L1998), and [commands.rs:2503-2520](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2503-L2520)
  > ```rust
  > if let Some(checkout) = worktrees
  >     .iter()
  >     .find(|wt| wt.branch.as_deref() == Some(branch.as_str()))
  > {
  >     return keep(format!(
  >         "its merged branch {branch} is checked out at {}; switch that checkout to \
  >          another branch",
  >         checkout.path.display()
  >     ));
  > }
  > if let Err(err) = git.delete_branch(&branch, true) {
  >     ...
  >     return CleanupOutcome::Unsettled;
  > }
  > ```
- **Trigger & wrong result (three concrete cases):**
  1. **Checkout taken during liveness wait:** `worktrees` is read once at line 1945 before any phase holder or 15 s `UNIT_STOP_WAIT` (`cleanup_liveness`). Unlike `sweep_recorded_merged_branches` ([run_ownership.rs:173-184](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/run_ownership.rs#L173-L184)), `cleanup_finished_state` never re-reads `worktree::list` under the phase holder. If another checkout switches onto `feature/phase-NN` during an earlier phase's pass or this phase's stopping-unit wait, lines 2503–2512 miss it, `git.delete_branch` fails on git's checked-out-branch refusal, and `cleanup_finished_state` returns `CleanupOutcome::Unsettled` (**non-zero exit** and stderr failure) instead of `CleanupOutcome::Kept` (**exit 0**).
  2. **Checkout freed earlier in the same `cleanup` run:** Phase 1's recorded worktree `.worktrees/phase-01` (clean, finished) holds merged `feature/phase-02`; loop 1 removes `.worktrees/phase-01` and leaves `feature/phase-02` ([commands.rs:2310](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2310)). Loop 2 then runs `cleanup_finished_state` for finished state-only phase 2 against the stale `worktrees` slice, sees `feature/phase-02` still at `.worktrees/phase-01`, keeps phase 2, and tells the operator to switch a directory `cleanup` just removed.
  3. **Worktree directory removed by hand (`rm -rf .worktrees/phase-NN`):** [OPERATIONS.md:58](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L58) claims `cleanup` removes a merged finished run `"whose worktree was removed by hand"`. Because `worktree::prune(project_root)` runs at line 1998 *after* `worktree::list` (line 1945) and both per-phase loops, `git worktree list --porcelain` still lists the prunable `.worktrees/phase-NN` entry on the first `devflow cleanup`, routing the phase to `cleanup_phase_worktree` instead of `cleanup_finished_state`. `uncommitted_changes` fails with `ENOENT`, `cleanup` prints `"its uncommitted changes could not be counted ... once its branch is merged into develop and the worktree is clean: run devflow cleanup again then"` and keeps both branch and state on the first invocation.

---

#### [should-fix] `cleanup_finished_state` returns `CleanupOutcome::Unsettled` instead of `CleanupOutcome::PartlyRemoved` when branch deletion succeeds and state removal fails, causing `cleanup` to print `"removed nothing"` right after `"deleted merged branch"`
- **Location:** [commands.rs:2521-2527](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2521-L2527) and [commands.rs:2013-2029](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2013-L2029)
  > ```rust
  >     println!("deleted merged branch {branch}");
  > }
  > if clear_run_state(project_root, phase) {
  >     CleanupOutcome::Removed
  > } else {
  >     CleanupOutcome::Unsettled
  > }
  > ```
- **Trigger:** Single finished state-only phase with merged `feature/phase-NN` (not checked out), while `.devflow/` is `0o500` (unlinking `state-NN.json` fails with `EACCES`).
- **Wrong result:** `git.delete_branch` deletes `feature/phase-NN` and prints `deleted merged branch feature/phase-NN` on stdout; `clear_run_state` fails and prints its stderr warning; `cleanup_finished_state` returns `CleanupOutcome::Unsettled` (unlike `cleanup_phase_worktree` at [commands.rs:2350-2354](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2350-L2354), which returns `CleanupOutcome::PartlyRemoved`). In `cleanup()`, `removed_any` evaluates to `false`, so stdout prints `removed nothing; kept 1 (each listed above with its reason)` immediately beneath `deleted merged branch feature/phase-NN`.
- **Other Category 1 checks verified clean:** Liveness (`cleanup_phase` holds `claim_foreground_holder` and requires `cleanup_liveness` `NotLive` before `cleanup_state_only`), unmerged commits (`commits_not_in_develop` > 0 or `Err` keeps both branch and state), non-default recorded base (`discard_base` prefers `state.base_branch`, and branch deletion precedes `clear_run_state` so a failed branch delete preserves `state.base_branch`), branch ownership (`recorded_branch(phase)` only), and the `#553` sweep (`kept_phases` excludes `Kept`/`Unsettled`/`PartlyRemoved`, while `Removed` already deleted the branch and state). Note one minor WR-01 regression in [commands.rs:2478-2485](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2478-L2485): `cleanup_finished_state` hardcodes `, with no worktree` instead of `kept_worktree_note` when an unrecorded derived `.worktrees/phase-NN` is on disk, leaving the doc comment at [commands.rs:2400-2401](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2400-L2401) false and `workflow::Existing::Loaded(_)` at [commands.rs:2438](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2438) dead code.

---

### 2. Remaining Places Telling a Finished Run to `discard` (or Missing `discard` on Non-Finished Runs)

#### [should-fix] Timed-out launch recovery and three places in `OPERATIONS.md` / CLI `--help` still tell the user to run `devflow discard` for a finished run
- **Locations & quoted text:**
  1. [commands.rs:819-821](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L819-L821) and [commands.rs:846-851](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L846-L851) (`not_live_after_timed_out_launch`, plus [commands.rs:906-910](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L906-L910) `unconfirmed_launch_message`):
     > ```rust
     > let inspect = format!(
     >     "run `devflow status` to inspect it, and `devflow discard --phase {phase}` to remove it"
     > );
     > ...
     > if now.as_ref() != Some(written) {
     >     return CliError::Message(format!(
     >         "{unconfirmed}, and its run state changed after start wrote it, so it was kept: \
     >          {inspect}"
     >     ));
     > }
     > ```
     **Trigger & wrong result:** `systemd-run` times out (`LaunchError::Unknown`) after starting the unit, and by the time `read_timed_out_launch` runs, the runner has already finished (`state.finished == true`) and exited (`TimedOutLaunch::NotLive`). `workflow::load_state` loads a finished state, sees `now != written`, and instructs the operator to run `devflow discard --phase N`.
  2. [OPERATIONS.md:58](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L58) (`devflow cleanup` row):
     > `(when the worktree was already removed and its branch then fails to go, the branch and the run state are both kept and named, so devflow discard --phase N, once the branch can be deleted, still reads the run's base; a run state that fails to go is named, #552)`
     **Trigger & wrong result:** Only a finished run ever has a recorded worktree removed by `cleanup_phase_worktree` (`incomplete_run` returns `Kept` at line 2257; `dead_reservation` never records `worktree_path`). When branch deletion fails after worktree removal ([commands.rs:2335-2344](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2335-L2344)), the code now prints ``run `devflow cleanup` again once the branch can be deleted``, not `devflow discard --phase N`. (Stale comment at [commands.rs:2327](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2327) says the same.)
  3. [OPERATIONS.md:543-546](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L543-L546) and [main.rs:356-362](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/main.rs#L356-L362) (`devflow cleanup --help`):
     > ``What it removes from a phase no run holds is the `devflow cleanup` row's rule; the rest it keeps names `devflow discard --phase N`, or `git worktree remove <path>` for a worktree no run record names that is not a phase's derived worktree.``
     > ```rust
     > /// keeps the rest, naming `devflow discard` (or `git worktree remove`, or
     > /// `devflow resume` for an incomplete run).
     > ```
     **Trigger & wrong result:** Running `devflow cleanup --help` or reading the `Run liveness` cleanup bullet tells the operator kept items name `devflow discard`, omitting `devflow cleanup` for kept finished runs (and `main.rs` also omits state-only finished-run removal).
  4. [OPERATIONS.md:1281-1288](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L1281-L1288) (`How a run ends`):
     > `` `devflow start` removes nothing an earlier run left: over the kept worktree (or, with `--no-worktree`, the kept branch) it refuses with "phase N: the phase worktree PATH is left from an earlier run, and `start` removes nothing. Run `devflow discard --phase N` to remove the phase's worktree, branch and run state (it lists them first, and refuses a branch with commits not merged into `BASE` unless you name it), then run this start again". ``
     **Trigger & wrong result:** In this paragraph about a finished run (whose `state-NN.json` is kept alongside its worktree/branch), running `devflow start` hits `refuse_an_existing_run` (`StateFact::Finished`, [commands.rs:1667](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L1667)) *before* `leftover_worktree` / `leftover_branch`, printing `close the phase out, then remove its run with devflow cleanup` — never `leftover_refusal` naming `devflow discard --phase N`. (Line 1278 in the same paragraph also says `then it removes the worktree and the state`, omitting deletion of the merged `feature/phase-NN` branch.)
- **Non-finished `discard` advice verified intact:** Checked `refuse_an_existing_run`, `resume_guards`, `refuse_a_live_runner`, `cleanup_phase_worktree`, `cleanup_state_only`, `incomplete_run_keep`, `RunStatus::line_reviewing`, `stop_outcome`, `no_waiter_repair`, `banner_answer_lines`, `restart_verb`, `kept_state_keep_reason`, `unrecorded_worktree_keep_line`, and `wait.rs` (`unloadable`, `terminal_stop`, `runner_dead`). None lost `devflow discard`.

---

### 3. The `discard` Warning

#### [minor] `discard` prints `finished_discard_warning` before `record_run_discarded`, so a discard refused by an event-log write failure warns that Jev results are dropped when nothing was discarded
- **Location:** [commands.rs:2659-2663](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2659-L2663)
  > ```rust
  > if let Some(warning) = finished_discard_warning(phase, &existing) {
  >     eprintln!("{warning}");
  > }
  > let recorded = record_run_discarded(project_root, phase, &existing)?;
  > ```
- **Trigger:** Run `devflow discard --phase N` on a finished, merged run when `.devflow/events.jsonl` cannot be appended to (e.g. read-only `.devflow/events.jsonl`, the `T-54-35` fixture).
- **Wrong result:** `record_run_discarded` is a pre-removal refusal (`"discard refused: the run_discarded record could not be written ...; nothing was removed"`), and `run_discarded` is the exact record that causes the recalibration trigger to drop the run's results. Printing the warning before `record_run_discarded` emits `"warning: phase N's run finished, and discarding it drops its Jev results from the recalibration trigger..."` on a refused `discard` that neither removed anything nor dropped the run's Jev results. (In all other respects — firing only for `Existing::Loaded(s) if s.finished`, not blocking or prompting, using `eprintln!` which never panics on `EPIPE`, and leaving removals and exit status unchanged — the warning is sound.)

---

### 4. `review_cover.rs` Hardening

#### [blocking] The shallow-clone check in `read_cover` produces wrong answers in both directions: bypassed when an older reviewed commit is reachable across a shallow graft, and false `Err` when `reviewed` is empty or `HEAD` itself is un-grafted
- **Location:** [review_cover.rs:73-81](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/review_cover.rs#L73-L81) and [OPERATIONS.md:1122-1124](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L1122-L1124)
  > ```rust
  > let (_, commits) = git(root, &["rev-list", "--topo-order", "HEAD"], &[0])?;
  > let Some(newest) = commits.lines().find(|commit| reviewed.contains(commit)) else {
  >     // A shallow clone's history stops short, so "none" is not known there.
  >     let (_, shallow) = git(root, &["rev-parse", "--is-shallow-repository"], &[0])?;
  >     if shallow.trim() != "false" {
  >         return Err("the clone is shallow, so its history is not all here".to_string());
  >     }
  >     return Ok(ReviewCover::NoneOnBranch);
  > };
  > ```
- **Trigger & wrong result (Direction 1 — false `Changed` / stale `Covered` instead of unknown `Err`):**
  - Commit `A0` (`src/a.rs = "v1"`) has a note under `refs/notes/external-review`. On a branch, `B1` updates `src/a.rs = "v2"` and is reviewed (`refs/notes/external-review` note on `B1`), followed by `B2` touching only `.planning/STATE.md`. In a clone where `B2` is a `.git/shallow` boundary (e.g. `git fetch --depth=1` of `B2` merged with a local branch containing `A0`, so `HEAD = M(B2, A0)`), `rev-list --topo-order HEAD` cannot walk past `B2` to `B1`, but continues down the second parent to `A0`.
  - `commits.lines().find(...)` matches `Some(A0)`, completely bypassing the `else` shallow check, and `git diff A0 HEAD` returns `Ok(ReviewCover::Changed(A0))` (`"Warning: code changed after the newest external review note, on <A0>..."`) when the actual newest reviewed commit `B1` covered `HEAD`'s committed code and was simply missing behind the shallow boundary.
- **Trigger & wrong result (Direction 2 — false `Err` instead of `Ok(ReviewCover::NoneOnBranch)`):**
  1. In a `--depth 1` clone where `refs/notes/external-review` exists with **zero notes** (e.g. after `git notes --ref=refs/notes/external-review remove`, which leaves the ref pointing at an empty notes tree so `reviewed` is empty), no commit anywhere has a note; `NoneOnBranch` is certain. Yet `find` returns `None`, `--is-shallow-repository` prints `"true"`, and `read_cover` returns `Err` (`"Whether an external review covers the current code could not be read from git."`) instead of the `NoneOnBranch` warning — contradicting [OPERATIONS.md:1123](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L1123) (`"or a shallow clone that lacks the reviewed commit"`).
  2. `--is-shallow-repository` is repository-wide (`.git/shallow` non-empty), not `HEAD`-specific: if another fetched ref is shallow while `HEAD`'s own ancestry reaches its root commit with no shallow boundary, `read_cover` still returns `Err` instead of `Ok(ReviewCover::NoneOnBranch)`.

---

#### [should-fix] `for-each-ref` silently treats a corrupt loose `refs/notes/external-review` or dangling symref as `ReviewCover::NotUsed` (empty sentence) instead of `Err`
- **Location:** [review_cover.rs:55-62](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/review_cover.rs#L55-L62)
  > ```rust
  > let (_, refs) = git(
  >     root,
  >     &["for-each-ref", "--format=%(refname)", NOTES_REF],
  >     &[0],
  > )?;
  > if !refs.lines().any(|name| name == NOTES_REF) {
  >     return Ok(ReviewCover::NotUsed);
  > }
  > ```
- **Trigger:** `.git/refs/notes/external-review` exists on disk and contains non-OID bytes (e.g. `""` or `"corrupt\n"` from a torn write, as opposed to `"1".repeat(40)` at line 315) or a dangling symref (`"ref: refs/notes/missing\n"`).
- **Wrong result:** `git for-each-ref` prints `warning: ignoring broken ref refs/notes/external-review` on stderr, emits nothing on stdout, and exits `0`. `git(..., &[0])` discards stderr on exit `0`, `!refs.lines().any(...)` is `true`, and `read_cover` returns `Ok(ReviewCover::NotUsed)` (`sentence(root) == ""`), violating the module's fail-loud rule (`"A read git refuses is unknown, never covered and never silent"`, [review_cover.rs:300](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/review_cover.rs#L300)).
- **Other hardenings in `review_cover.rs` verified:** `--no-literal-pathspecs` before the subcommand overrides `GIT_LITERAL_PATHSPECS=1`; `--ignore-submodules=none` between two commit tree-ishes overrides `diff.ignoreSubmodules=all` / `.gitmodules` `ignore=all` without inspecting submodule working trees; `rev-list --topo-order` prevents a clock-skewed diamond merge from listing an ancestor ahead of a reviewed descendant; and `ReviewCover::Covered`'s sentence accurately states `covers the code committed at HEAD (uncommitted changes are not compared)`.

---

### 5. Tests That Still Pass When New Code Is Wrong & Unsupported `OPERATIONS.md` Claims

#### [should-fix] `a_textconv_filter_does_not_hide_a_change` tests the wrong git mechanism, and four new behaviors have zero regression coverage
- **Locations:**
  1. **`a_textconv_filter_does_not_hide_a_change` passes even if `--no-ext-diff` is deleted:** [review_cover.rs:259-273](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/review_cover.rs#L259-L273)
     > ```rust
     > /// A textconv filter that renders two blobs alike does not hide the change: with
     > /// `--no-ext-diff` the comparison is by object id, never by filtered content.
     > #[test]
     > fn a_textconv_filter_does_not_hide_a_change() {
     >     ...
     >     run(root, &["config", "diff.same.textconv", "echo same #"]);
     > ```
     `--no-ext-diff` disables external diff drivers (`diff.external` / `diff.<driver>.command` when `diff.trustExitCode=true` or `GIT_EXTERNAL_DIFF_TRUST_EXIT_CODE=1`), **not** `textconv` (`--no-textconv`). `git diff --quiet` (`DIFF_OPT_QUICK`) already compares blob OIDs without invoking `textconv`, so deleting `"--no-ext-diff"` from [review_cover.rs:87](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/review_cover.rs#L87) leaves this test green, while no test configures a trusted external diff driver (`diff.external = "true"` + `diff.trustExitCode = "true"`).
  2. **Three `review_cover.rs` hardenings have no test at all:** Deleting `.arg("--no-literal-pathspecs")` ([review_cover.rs:35](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/review_cover.rs#L35)), `"--topo-order"` ([review_cover.rs:73](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/review_cover.rs#L73)), and `"--ignore-submodules=none"` ([review_cover.rs:88](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/review_cover.rs#L88)) simultaneously leaves every test in the repository passing. Likewise, `a_shallow_clone_without_the_reviewed_commit_is_unknown` ([review_cover.rs:277-298](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/review_cover.rs#L277-L298)) has no positive control for a shallow clone *with* the reviewed commit (e.g. a note on `HEAD`), so rejecting all shallow clones unconditionally would pass while breaking [OPERATIONS.md:1123](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L1123).
  3. **`cleanup_finished_state`'s checked-out-branch guard has no test:** Deleting [commands.rs:2503-2512](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L2503-L2512) (the normal state of a `--no-worktree` finished run whose merged `feature/phase-NN` is still checked out in the primary checkout) causes `git.delete_branch` to fail and flips `cleanup` from `CleanupOutcome::Kept` (exit 0) to `CleanupOutcome::Unsettled` (non-zero exit), yet every test in [phase7_cli.rs:2018-2051](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/tests/phase7_cli.rs#L2018-L2051) and [cleanup_rules_e2e.rs](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/tests/cleanup_rules_e2e.rs) still passes.
  4. **`discard` warning integration test lacks refusal/non-finished controls:** [phase7_cli.rs:2585-2592](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/tests/phase7_cli.rs#L2585-L2592) only checks `text.contains("drops its Jev results...")` on a succeeding finished-run discard, and [commands.rs:24501-24523](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L24501-L24523) only tests `finished_discard_warning` in isolation. Moving `eprintln!("{warning}")` to the top of `discard()` (printing on every refused discard of a finished run — live runner, checked-out branch, unmerged branch without `--delete-unmerged-branch`) would still pass all tests. (Also, `pause_on_a_finished_run_is_refused` at [commands.rs:24559-24569](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L24559-L24569) and `d32_expectation` at [commands.rs:20919](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/crates/devflow-cli/src/commands.rs#L20919) assert `refuse(&["`devflow cleanup`"])` without `absent: &[&discard]`.)
  5. **Unsupported `OPERATIONS.md` statements:** See Finding 1 (`"whose worktree was removed by hand"` in [OPERATIONS.md:58](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L58)), Finding 2 (`#552` `devflow discard` claim in [OPERATIONS.md:58](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L58), kept-items `devflow discard` claim in [OPERATIONS.md:543-546](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L543-L546), and `devflow start` over a finished run's kept worktree/branch in [OPERATIONS.md:1281-1288](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L1281-L1288)), and Finding 4 (`"a shallow clone that lacks the reviewed commit"` in [OPERATIONS.md:1123](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r2/agy/OPERATIONS.md#L1123)).

---

## SUSPECTED Findings

None — every finding above was traced directly in the snapshot's source.
