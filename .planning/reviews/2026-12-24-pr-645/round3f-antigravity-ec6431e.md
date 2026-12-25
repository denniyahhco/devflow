## CONFIRMED

### [A1] `blocking` — Moving or renaming a repository causes upfront `worktree::prune` + `cleanup_finished_state` to prune `.git/worktrees/phase-NN` and delete the finished run's branch and state while `.worktrees/phase-NN` is still on disk

- **Location:** [crates/devflow-cli/src/commands.rs:1948-1949](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L1948-L1949) and [crates/devflow-cli/src/commands.rs:2538-2574](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2538-L2574)
  ```rust
  worktree::prune(project_root)?;
  let worktrees = worktree::list(project_root)?;
  ```
  ```rust
  match recorded.symlink_metadata() {
      Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
      Ok(_) => {
          return keep(format!(
              "the worktree it recorded is no longer one git lists, and {} is still on \
               disk; remove that directory",
              recorded.display()
          ));
      }
  ```
- **Trigger:** Create a project at `/tmp/old/repo`, run phase `25` to `finished = true` with its branch `feature/phase-25` merged into `develop`, and leave uncommitted/untracked files (or a commit on a detached `HEAD`) inside `/tmp/old/repo/.worktrees/phase-25`. Both `.git/worktrees/phase-25/gitdir` and `.devflow/state-25.json`'s `worktree_path` record absolute paths under `/tmp/old/repo`. Move or rename the project directory (`mv /tmp/old/repo /tmp/new/repo`) without running `git worktree repair`, then run `devflow cleanup /tmp/new/repo`.
- **Wrong result:**
  1. `worktree::prune(project_root)?` runs before any scan, sees that `/tmp/old/repo/.worktrees/phase-25/.git` does not exist on disk (and is unlocked), and deletes `.git/worktrees/phase-25` — destroying the worktree's git administrative state (`HEAD`, `logs/HEAD`, and `index`, stripping any detached-`HEAD` commit of its reachability root).
  2. Because the registration was just pruned, `worktree::list` in both `cleanup` and `cleanup_finished_state` lists only `/tmp/new/repo` (which is excluded by `!same_path(project_root, &wt.path)`). Without the new upfront `prune`, `worktree::list` in `cleanup_finished_state` would still have seen `/tmp/old/repo/.worktrees/phase-25` and kept the phase on the first pass.
  3. `cleanup_finished_state` stats only the stale absolute `recorded` path (`/tmp/old/repo/.worktrees/phase-25`), gets `ErrorKind::NotFound`, never checks `worktree::phase_path(project_root, phase)` (`/tmp/new/repo/.worktrees/phase-25`), and proceeds to `git.delete_branch("feature/phase-25", true)` and `clear_run_state` ([crates/devflow-cli/src/commands.rs:2615-2623](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2615-L2623)), returning `CleanupOutcome::Removed` (exit `0`) while `/tmp/new/repo/.worktrees/phase-25` and its uncommitted work remain on disk with a broken `.git` pointer.

---

### [A2] `should-fix` — `wt.path.symlink_metadata()` errors other than `NotFound` return `Kept` (exit `0`) instead of `Unsettled`, and locked detached-`HEAD` worktrees whose directory is gone omit or invert the commit-preservation step before `unlock`

- **Location:** [crates/devflow-cli/src/commands.rs:2546-2562](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2546-L2562), [crates/devflow-cli/src/commands.rs:2281-2287](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2281-L2287), and [crates/devflow-cli/src/commands.rs:2407-2414](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2407-L2414)
  ```rust
  if matches!(wt.path.symlink_metadata(), Err(err) if err.kind() == std::io::ErrorKind::NotFound)
  {
      return keep(format!(
          "git still lists the worktree it recorded, at {path}, whose directory is \
           gone, as it does a locked worktree; run `git worktree unlock {path}`"
      ));
  }
  let detached = match wt.branch {
      Some(_) => "",
      None => {
          " (its HEAD is detached: put any commit made there on a branch of its own \
           first)"
      }
  };
  ```
- **Trigger & wrong result (two paths in the same block):**
  1. **Unreadable directory exits `0`:** When git still lists `wt` (e.g. a worktree under symlinked `.worktrees -> /elsewhere`) and `wt.path.symlink_metadata()` fails with an I/O error other than `NotFound` (e.g. `PermissionDenied` on `/elsewhere`), `cleanup_finished_state` falls through `if matches!(..., NotFound)` to `keep(...)` (`CleanupOutcome::Kept`, stdout, exit `0`) and tells the user `"the worktree it recorded is still there, at {path}"` — unlike `recorded.symlink_metadata()` ten lines below ([crates/devflow-cli/src/commands.rs:2574-2580](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2574-L2580)), which returns `CleanupOutcome::Unsettled` (non-zero exit), and contradicting [OPERATIONS.md:58](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/OPERATIONS.md#L58) (`"a list, a branch or a directory that cannot be read keeps everything and makes the exit non-zero"`).
  2. **Locked detached-`HEAD` worktree whose directory was deleted:**
     - In `cleanup_finished_state` (`2546-2559`), the `NotFound` check returns *before* `let detached = match wt.branch`, dropping the detached-`HEAD` warning completely (even in the exact detached+locked+removed setup of `phase7_cli.rs:2120, 2137-2138`). Git still holds the detached commit SHA in `.git/worktrees/<id>/HEAD` (`wt.head`), and running the instructed `git worktree unlock <path>` followed by `devflow cleanup` immediately prunes `.git/worktrees/<id>/HEAD` via `worktree::prune` at line `1948`, stranding any commit made on that detached `HEAD`.
     - In `cleanup_phase_worktree` (`2281-2287` + `2407-2413`), when `wt.branch` is `None` and the locked directory is gone, the joined line tells the operator `"run git worktree unlock <path> first; put any commit made on the detached HEAD on a branch of its own first ... cleanup removes the worktree once it has its branch feature/phase-NN checked out"` — ordering `unlock` before saving commits and instructing a branch checkout in a deleted directory.

---

### [A3] `minor` — A recorded worktree moved into a subdirectory under `.worktrees/` prints two contradictory keep lines and double-counts `Kept`; `.find(same_path || same_file_name)` prefers list position over an exact path match

- **Location:** [crates/devflow-cli/src/commands.rs:1949-1984](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L1949-L1984) and [crates/devflow-cli/src/commands.rs:2538-2562](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2538-L2562)
  ```rust
  if let Some(wt) = worktrees.iter().find(|wt| {
      crate::run_ownership::same_path(recorded, &wt.path)
          || (recorded.file_name().is_some()
              && recorded.file_name() == wt.path.file_name()
              && !crate::run_ownership::same_path(project_root, &wt.path))
  }) {
  ```
- **Trigger:**
  1. Finish phase `25` and run `git worktree move .worktrees/phase-25 .worktrees/hold/phase-25`, then `devflow cleanup`.
  2. Or have an unrelated earlier worktree `/other/phase-25` and the run's actual symlinked recorded worktree `/elsewhere/phase-25` (where `same_path(recorded, "/elsewhere/phase-25")` is `true`) both present in `git worktree list`.
- **Wrong result:**
  1. `.worktrees/hold/phase-25` satisfies `wt.path.starts_with(&worktrees_dir)` in Loop 1, where `recorded_worktree_phase` checks only `same_path` and prints `"keeping worktree .../hold/phase-25: no DevFlow run record names it"` (`CleanupOutcome::Kept`, without marking phase `25` seen). Loop 2 then runs `cleanup_finished_state` for phase `25`, matches the exact same worktree by `file_name()`, prints `"the worktree it recorded is still there, at .../hold/phase-25, a path cleanup removes no worktree from"`, and pushes a second `CleanupOutcome::Kept` (`kept 2`).
  2. Because `same_path` and `file_name() ==` share a single `.find(...)`, an earlier basename-only match in `worktrees` wins over a later exact `same_path` match, reporting the wrong path and lock/detached state.

---

### [B1] `should-fix` — Missing recorded worktree directory causes `sign_off_review_lines` to print an external-review read error even in repositories that do not use `refs/notes/external-review`

- **Location:** [crates/devflow-cli/src/commands.rs:5480-5486](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L5480-L5486), [crates/devflow-cli/src/pipeline_outcomes.rs:1647-1652](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L1647-L1652), and [crates/devflow-cli/src/review_cover.rs:39-44](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/review_cover.rs#L39-L44) / [review_cover.rs:138-143](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/review_cover.rs#L138-L143)
  ```rust
  let Ok(state) = workflow::load_state(project_root, gate.phase) else {
      return Vec::new();
  };
  let sentence = crate::review_cover::sentence(&crate::pipeline_outcomes::evidence_root(
      project_root,
      &state,
  ));
  ```
- **Trigger:** In a repository with **no** `refs/notes/external-review` ref, have an open `HumanNeeded` or `DisagreementOverHumanNeeded` gate whose phase `State` records `worktree_path: Some(...)` where that worktree directory has been deleted on disk (a state `status` explicitly handles via `missing_worktree(state)` at [crates/devflow-cli/src/commands.rs:4258](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L4258) and [5213](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L5213)). Run `devflow status` (or `devflow status --verbose`).
- **Wrong result:** `evidence_root(project_root, &state)` returns the non-existent `worktree_path`. `git_command(root)` sets `current_dir` to that missing directory, so spawning `git for-each-ref --format=%(refname) refs/notes/external-review` fails in the OS with `ENOENT` before git can check whether `refs/notes/external-review` exists. `review_cover::sentence` maps `Err(_)` to `" Whether an external review covers the current code could not be read from git."` (and emits a `tracing::warn!`), printing an external-review error under the gate in a repository that records no external reviews — violating both `sign_off_review_lines`'s doc comment ([crates/devflow-cli/src/commands.rs:5464-5465](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L5464-L5465)) and [OPERATIONS.md:1131-1132](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/OPERATIONS.md#L1131-L1132) (`"Without that ref the gate says nothing about it"`).

---

### [B2] `should-fix` — `sign_off_review_lines` ignores waiter liveness and phase/stage state, printing live sign-off cover guidance on dead `debris:` gates and orphaned gates after `resume`

- **Location:** [crates/devflow-cli/src/commands.rs:5272](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L5272), [crates/devflow-cli/src/commands.rs:5466-5492](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L5466-L5492), and [crates/devflow-cli/src/commands.rs:5524-5534](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L5524-L5534) (compare `banner_answer_lines` at [commands.rs:5544-5581](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L5544-L5581))
  ```rust
  let Ok(state) = workflow::load_state(project_root, gate.phase) else {
      return Vec::new();
  };
  let sentence = crate::review_cover::sentence(&crate::pipeline_outcomes::evidence_root(
      project_root,
      &state,
  ));
  ```
- **Trigger:** In a repository with `refs/notes/external-review`, kill (`SIGKILL`) a runner waiting on a `HumanNeeded` Validate gate so `.devflow/gates/12-validate.json` remains with `WaiterStatus::Absent` alongside `.devflow/state-12.json` — and optionally run `devflow resume --phase 12` (unlike `start`'s `launch_guards`, `resume_guards` at [commands.rs:1720-1739](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L1720-L1739) does not reject `orphan_gate_files`, so the run can move to `Stage::Code` or `finished = true` while the stale gate file remains). Run `devflow status`.
- **Wrong result:** Even though `banner_answer_lines` immediately prints `"debris: nothing waits on this gate, so an answer would reach no run; remove it with devflow discard --phase 12"`, `sign_off_review_lines` checks neither `WaiterStatus::Live` nor `state.stage == gate.stage` / `!state.finished` / `!state.stopped`. It spawns up to four `git` commands on `state`'s current checkout and prints live sign-off cover claims (`"The newest external review note, on ..., covers the code committed at HEAD"` or `"Warning: code changed... A live proof collected now may have to be repeated..."`) directly above the `debris:` refusal, or evaluates `HEAD` of an active `Code` stage or finished run as if a live sign-off gate were waiting on it.

*(Also checked in B: untrusted input and cost on other gates — read [commands.rs:5252-5284](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L5252-L5284), [5466-5538](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L5466-L5538), [review_cover.rs:85-145](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/review_cover.rs#L85-L145), and [pipeline_outcomes.rs:1468-1536](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L1468-L1536), [2240-2348](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L2240-L2348), [3168-3212](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L3168-L3212). Other gate kinds return `Vec::new()` after one local JSON parse with no state load or `git` process; note bodies are never read, `short(&commit)` formats only 12 chars of `git rev-list` hex output, `Err` details go only to `tracing::warn!`, and every `HumanNeeded` / `DisagreementOverHumanNeeded` gate opened or reopened by the pipeline has `>= 465` chars before the stored sentence so `GATE_CONTEXT_DISPLAY_CHARS` (`450`, cut at `411`) always drops the stored copy in `status`.)*

---

### [E1] `should-fix` — New detached-`HEAD` keep text is untested (`cleanup_phase_worktree`) or unasserted (`cleanup_finished_state`), and `OPERATIONS.md` overstates two `cleanup` guarantees

- **Location:**
  - [crates/devflow-cli/src/commands.rs:2281-2287](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2281-L2287) and [crates/devflow-cli/src/commands.rs:2553-2559](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2553-L2559)
  - [crates/devflow-cli/tests/phase7_cli.rs:2084-2103](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/tests/phase7_cli.rs#L2084-L2103) and [crates/devflow-cli/tests/phase7_cli.rs:2120-2135](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/tests/phase7_cli.rs#L2120-L2135)
  - [OPERATIONS.md:58](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/OPERATIONS.md#L58) and [OPERATIONS.md:545-547](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/OPERATIONS.md#L545-L547)
  ```rust
  None => format!(
      "put any commit made on the detached HEAD on a branch of its own first, \
       since nothing else keeps it; cleanup removes the worktree once it has its \
       branch {} checked out, that branch is merged into `{base}` and the \
       worktree is clean: run `devflow cleanup` again then",
      crate::run_ownership::recorded_branch(phase)
  ),
  ```
  ```markdown
  the rest it keeps names
  `devflow cleanup` again for a finished run, otherwise `devflow discard --phase N`,
  or `git worktree remove <path>` for a worktree no run record names that is not a
  phase's derived worktree.
  ```
- **Trigger & wrong result:**
  1. **Tests pass if new detached-`HEAD` code is wrong:** No test in the repository exercises a finished run with a detached `HEAD` on the `cleanup_phase_worktree` path (`commands.rs:2281-2287`); reverting `match wt.branch` to the old single-string branch message passes the entire suite. On the `cleanup_finished_state` path, both `cleanup_keeps_a_finished_run_whose_recorded_worktree_is_still_there` (`phase7_cli.rs:2084`) and `cleanup_keeps_a_finished_run_whose_recorded_path_no_longer_resolves` (`phase7_cli.rs:2120`) run `git checkout -q --detach`, yet neither asserts `"detached"` or `"put any commit"`, so replacing `detached` at `commands.rs:2553-2559` with `""` also passes every test. (Likewise `CleanupOutcome::PartlyRemoved` at [commands.rs:2624-2627](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2624-L2627) has no test distinguishing it from `Unsettled` via cleanup's `"removed nothing; kept ..."` summary suppression.)
  2. **Unsupported `OPERATIONS.md` statements:**
     - [OPERATIONS.md:545-547](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/OPERATIONS.md#L545-L547) was updated for finished runs but still claims `git worktree remove <path>` is named only for an unrecorded worktree `"that is not a phase's derived worktree"`, contradicting [commands.rs:1972-1978](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L1972-L1978) (and [OPERATIONS.md:58](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/OPERATIONS.md#L58)), where a phase's derived `.worktrees/phase-NN` on `feature/phase-NN` *also* names `git worktree remove <path>` when that phase has a finished run.
     - [OPERATIONS.md:58](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/OPERATIONS.md#L58) states that `cleanup_finished_state` matches a worktree git still lists `"at a path outside .worktrees/"` and that `"a directory that cannot be read keeps everything and makes the exit non-zero"`, neither of which holds in [commands.rs:2538-2562](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2538-L2562) (see [A2] and [A3]).

---

## SUSPECTED

None.

---

## Categories With No Findings

- **Category C (`review_cover.rs`):** Read [crates/devflow-cli/src/review_cover.rs:28-145](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/review_cover.rs#L28-L145), [crates/devflow-cli/src/review_cover.rs:294-405](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/review_cover.rs#L294-L405), and [crates/devflow-core/src/git.rs:27-115](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-core/src/git.rs#L27-L115). `read_cover` passes `&[]` into private `read_cover_in`, `git_command` scrubs `REPO_LOCAL_GIT_VARS` and `ALSO_REDIRECTING_GIT_VARS`, and `--no-literal-pathspecs` on git's command line overrides any `GIT_LITERAL_PATHSPECS=1` in the inherited or test-supplied environment. `git rev-parse --is-shallow-repository` runs after `for-each-ref` confirms `refs/notes/external-review` exists and checks `$GIT_COMMON_DIR/shallow` (so linked worktrees of a shallow clone also report `"true"` and return `Err`). Tracing all three new tests without `--no-literal-pathspecs`, `--ignore-submodules=none`, and `--topo-order` respectively confirms each fails if its flag is removed (without `--topo-order`, `git rev-list HEAD` orders `plan (2031)` then `base (2030)` ahead of `code (2020)` and returns `Changed(base)` instead of `Covered(code)`).
- **Category D (`discard` warning placement):** Read [crates/devflow-cli/src/commands.rs:2653-2664](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2653-L2664), [crates/devflow-cli/src/commands.rs:2738-2814](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L2738-L2814), [crates/devflow-cli/src/commands.rs:3829-4112](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L3829-L4112), [crates/devflow-cli/src/commands.rs:24758-24815](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/src/commands.rs#L24758-L24815), and [crates/devflow-cli/tests/phase7_cli.rs:2835-2905](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/r3/agy/crates/devflow-cli/tests/phase7_cli.rs#L2835-L2905). Every refusal gate in `discard` — including `record_run_discarded`'s write-ahead append to `.devflow/events.jsonl` — runs before `finished_discard_warning`. No refused discard prints the warning, and no loadable finished run (the only case that emits `run_discarded` and drops Jev results from the recalibration trigger) can reach `remove_discarded` without printing it (note only that if `record_run_discarded` succeeds and `workflow::clear_state` subsequently fails, `run_discarded` has already been committed to `events.jsonl`, and rerunning `discard` to finish removal will emit and warn a second time while `state-NN.json` remains).
