## CONFIRMED

### 1. Intent mismatches, surviving `discard` advice on finished runs, and states where `cleanup` keeps the run

#### F1 — `blocking`: Finished `--no-worktree` runs (and finished runs whose worktree is already gone) are told to run `devflow cleanup`, which unconditionally keeps them and directs the operator back to `devflow discard`

- **Where:**
  - [crates/devflow-cli/src/commands.rs:1707-1709](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L1707-L1709): `"To end it, close the phase out, then remove its run with \`devflow cleanup\`"` (also [commands.rs:1725-1726](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L1725-L1726), [commands.rs:3401](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L3401), [crates/devflow-cli/src/wait.rs:663](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/wait.rs#L663))
  - [crates/devflow-cli/src/commands.rs:2419-2425](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L2419-L2425):
    ```rust
    workflow::Existing::Loaded(_) | workflow::Existing::Unloadable(_) => {
        crate::run_ownership::kept_state_keep_reason(
            project_root,
            phase,
            worktrees,
            &run_description(existing),
        )
    }
    ```
  - [crates/devflow-cli/src/run_ownership.rs:303-305](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/run_ownership.rs#L303-L305): `"{reason}; run \`devflow discard --phase {phase}\` to remove the run's state and the branch"`
- **Trigger:** Finish a phase started with `devflow start --phase N --no-worktree ...` (`state.worktree_path == None`), or finish a normal worktree run and remove `.worktrees/phase-NN` with `git worktree remove` during close-out. Merge `feature/phase-NN` into `develop`, leave the checkout clean on `develop`, and run `devflow cleanup` as `wait`, `status`, `start`, `resume`, and `pause` now instruct.
- **Wrong result:** `cleanup` routes the phase through `cleanup_state_only` ([commands.rs:1975-1982](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L1975-L1982), [commands.rs:2140](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L2140)), which removes only `dead_reservation` states and keeps every finished state without a recorded worktree (`CleanupOutcome::Kept`). That also inserts `phase` into `kept_phases` ([commands.rs:1942](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L1942)), blocking `sweep_recorded_merged_branches` ([run_ownership.rs:138](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/run_ownership.rs#L138)), and prints `keeping run state ... finished (...), with no worktree; run \`devflow discard --phase N\` to remove the run's state and the branch`. The operator has no `cleanup` path that removes a finished `--no-worktree` run and is sent straight to `devflow discard`, dropping the run's recalibration results. (Separately, on a finished worktree run before close-out, `cleanup_phase_worktree` at [commands.rs:2262-2268](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L2262-L2268) also still advises `run \`devflow discard --phase {phase}\`` on `finished` without mentioning close-out or recalibration loss.)

#### F2 — `should-fix`: `devflow start` and `devflow resume` still tell the operator to run `devflow discard --phase N` when a finished run's runner still holds the runner lock

- **Where:** [crates/devflow-cli/src/commands.rs:1755-1757](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L1755-L1757):
  ```rust
  StateFact::Finished | StateFact::Unloadable { .. } => {
      format!("devflow discard --phase {phase}")
  }
  ```
- **Trigger:** `finish_run` ([crates/devflow-cli/src/pipeline_gate.rs:463-496](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_gate.rs#L463-L496)) commits `state.finished = true` to disk *before* running `record_gsd_phase_complete` (up to four 60 s GSD subprocesses) and `notify_run_end` while still holding `.runner-NN`. Invoke `devflow start --phase N ...` or `devflow resume --phase N` during that post-commit window (`live_runner: Some(_)`, `state: StateFact::Finished`).
- **Wrong result:** `refuse_a_live_runner` prints `Run \`devflow stop --phase N\` or wait for it to finish, then run \`devflow discard --phase N\`.` — naming `devflow discard` for a finished run (whereas `pause` at [commands.rs:6674](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L6674) and `wait` at [wait.rs:661](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/wait.rs#L661) report `devflow cleanup` in the same window).

---

### 2. Wrong results from the git reads (`#644`)

#### F3 — `blocking`: `git rev-list HEAD` is neither bounded to the branch (`base..HEAD`) nor topologically ordered (`--topo-order`)

- **Where:** [crates/devflow-cli/src/review_cover.rs:66-69](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/review_cover.rs#L66-L69):
  ```rust
  let (_, commits) = git(root, &["rev-list", "HEAD"], &[0])?;
  let Some(newest) = commits.lines().find(|commit| reviewed.contains(commit)) else {
      return Ok(ReviewCover::NoneOnBranch);
  };
  ```
- **Trigger & wrong result (base-branch notes):** In any repository that has already merged at least one externally reviewed commit `B` into `develop`, cut a new `feature/phase-N` branch from `develop` with **no** review notes on `feature/phase-N`. `git rev-list HEAD` walks past the fork point through all of `develop`:
  1. If `feature/phase-N` has code commits, `read_cover` matches `develop`'s old commit `B` and returns `Changed(B)` (`"Warning: code changed after the newest external review note, on <B>..."`) instead of `NoneOnBranch` (`"Warning: no commit on this branch has an external review note..."`). Once any trunk commit in repo history has a note, `ReviewCover::NoneOnBranch` is permanently unreachable on branches cut from trunk.
  2. If `feature/phase-N` has only `.planning/` commits (or reverts back to `B`'s tree), `git diff B HEAD` exits `0` and `read_cover` returns `Covered(B)` (`"The newest external review note, on <B>, covers the current code."`) on an unreviewed branch (even if an unreviewed commit `B2` landed on `develop` after `B` and `feature/phase-N` reverted it).
- **Trigger & wrong result (merge commit order):** `git rev-list` without `--topo-order` walks a commit-date priority queue (FIFO tie-break on equal-second timestamps). Given diamond `A -> C1 -> C2` and `A -> D` merged as `M(D, C2)` (`HEAD = M`) within one second (or with 1 s clock skew where `committerdate(A) >= committerdate(C2)`), where `A` is reviewed (`src/a.rs = "v1"`), descendant `C1` is also reviewed (`src/a.rs = "v2"`), and `C2`, `D`, `M` touch only `.planning/` (`HEAD` has `src/a.rs = "v2"`): popping `M` enqueues `[D, C2]`, popping `D` enqueues `A` ahead of `C1` (enqueued when `C2` pops), so `rev-list HEAD` outputs ancestor `A` *before* its own descendant `C1`. `.find(...)` selects `A` and `git diff A HEAD` falsely warns `Changed(A)` even though descendant `C1` covers `HEAD`.

#### F4 — `blocking`: `git diff newest HEAD` reports false `Covered` over dirty/untracked worktrees, inherited `GIT_LITERAL_PATHSPECS=1`, `textconv` filters, and `ignore = all` submodules

- **Where:** [crates/devflow-cli/src/review_cover.rs:70-83](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/review_cover.rs#L70-L83) and [review_cover.rs:98-101](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/review_cover.rs#L98-L101):
  ```rust
  let (code, _) = git(
      root,
      &[
          "diff",
          "--quiet",
          "--no-ext-diff",
          newest,
          "HEAD",
          "--",
          ":(top)",
          ":(top,exclude).planning",
      ],
      &[0, 1],
  )?;
  ```
- **Triggers & wrong results:**
  1. **Uncommitted or untracked code in the worktree:** Attach a review note to `HEAD`, then leave unstaged, staged, or untracked edits in `src/` when opening `DisagreementOverHumanNeeded` (`verdict == Fail`, where `read_tree` does not run at [pipeline_outcomes.rs:2624-2627](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L2624-L2627)), `HumanNeeded` (`verdict == Pass` over a dirty tree), or `reopen_verification_gate` ([pipeline_outcomes.rs:3166-3173](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L3166-L3173)). `git diff newest HEAD` compares committed trees only, exits `0`, and prints `"covers the current code"` — even though building a scratch binary from the worktree compiles the unreviewed dirty/untracked files (and on `HumanNeeded` with a dirty tree, contradicts `evidence.no_pass_cause` in the same gate message).
  2. **Inherited `GIT_LITERAL_PATHSPECS=1`:** `git_command` ([crates/devflow-core/src/git.rs:27-57](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-core/src/git.rs#L27-L57)) does not scrub `GIT_LITERAL_PATHSPECS` (or `GIT_ICASE_PATHSPECS`), and `review_cover.rs` does not pass `--no-literal-pathspecs`. With `GIT_LITERAL_PATHSPECS=1` in the runner's environment, git treats `":(top)"` and `":(top,exclude).planning"` as two literal filenames, finds neither in `newest` or `HEAD`, exits `0`, and returns `Covered(newest)` after arbitrary committed changes to `src/`.
  3. **`textconv` and submodule ignore config in porcelain `git diff`:** Unlike `git diff-tree` or [crates/devflow-cli/src/review.rs:931-935](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/review.rs#L931-L935) (which passes `--no-textconv`), porcelain `git diff` runs `diff.<driver>.textconv` by default and honors `diff.ignoreSubmodules = all` / `.gitmodules` `ignore = all` unless `--ignore-submodules=none` is passed. Either a `textconv` command that normalizes two distinct committed blobs to identical output or an `ignore = all` submodule whose committed gitlink changed after `newest` causes `git diff --quiet` to exit `0` (`Covered`).

#### F5 — `should-fix`: `validate_gate_context` uses `&state.project_root` instead of `project_root`; `for-each-ref` prefix-matches child refs; shallow clones silently report `NoneOnBranch`

- **Where:**
  - [crates/devflow-cli/src/pipeline_outcomes.rs:2321-2324](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L2321-L2324): `evidence_root(&state.project_root, state)` vs [pipeline_outcomes.rs:3171](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L3171): `evidence_root(project_root, state)`
  - [crates/devflow-cli/src/review_cover.rs:52-58](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/review_cover.rs#L52-L58): `git(root, &["for-each-ref", "--format=%(objectname)", NOTES_REF], &[0])`
- **Triggers & wrong results:**
  1. **Stale `state.project_root`:** Every other caller of `evidence_root` in the workspace ([pipeline_outcomes.rs:3171](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L3171), [code_gaps.rs:29](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/code_gaps.rs#L29), [gate_signoff.rs:144](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/gate_signoff.rs#L144), [review.rs:857](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/review.rs#L857)) passes the live `project_root` argument. On a `--no-worktree` run (`state.worktree_path == None`) whose repo directory was moved or opened via a different path, `validate_gate_context` queries the stale persisted `state.project_root` (failing with `"could not be read from git"`, or reading a different tree left at the old path) while `reopen_verification_gate` queries the live `project_root`.
  2. **Child ref under `refs/notes/external-review/*`:** `git for-each-ref <pattern>` matches prefix path components (`refs/notes/external-review/*`). In a repository that has `refs/notes/external-review/codex` and **no** `refs/notes/external-review`, `for-each-ref` returns non-empty output, `git notes --ref=refs/notes/external-review list` exits `0` with empty stdout, and the gate warns `"no commit on this branch has an external review note"` instead of emitting nothing.
  3. **Shallow clone (`--depth`):** In a shallow clone with `refs/notes/external-review` fetched where the reviewed commit lies beyond `.git/shallow`, `git rev-list HEAD` stops at the shallow boundary and exits `0`, returning `Ok(ReviewCover::NoneOnBranch)` instead of unknown.
- *(Checked locale in [review_cover.rs:52-83](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/review_cover.rs#L52-L83): `for-each-ref --format=%(objectname)`, `notes list`, `rev-list HEAD`, and `diff --quiet` exit codes emit OIDs/status codes only, so `LC_ALL`/`LANG` cannot alter parsing.)*

---

### 3. Control flow, gate delay/failure, context parsers/comparisons, and display truncation

#### F6 — `should-fix`: Four unbounded synchronous `git` spawns run before the gate opens (can stall gate creation), and 0 characters of the new sentence survive any shortened gate context despite the placement comment

- **Where:**
  - [crates/devflow-cli/src/review_cover.rs:31-35](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/review_cover.rs#L31-L35): `let output = git_command(root).args(args).output()...`
  - [crates/devflow-cli/src/pipeline_outcomes.rs:2316-2325](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L2316-L2325):
    ```rust
    // #644: ahead of the long route text, so a shortened context keeps more of it.
    if matches!(
        kind,
        GateKind::HumanNeeded | GateKind::DisagreementOverHumanNeeded
    ) {
        message.push_str(&crate::review_cover::sentence(&evidence_root(
            &state.project_root,
            state,
        )));
    }
    ```
- **Triggers & wrong results:**
  1. **Gate opening delayed/hung indefinitely:** `review_cover::sentence` executes synchronously *before* `open_verification_gate` writes `.devflow/gates/NN-validate.json`, sets `state.gate_pending = true`, or fires the notify hook. `Command::output()` has no timeout (unlike `GSD_READER_TIMEOUT` or `review::run_command`), inherits `stdin`, runs `diff.<driver>.textconv` shell commands, and leaves `GIT_NO_LAZY_FETCH` unset (so in a `--filter=blob:none` partial clone, `git diff newest HEAD` attempts live network fetches from the promisor remote and hangs on an unreachable host or credential prompt). Additionally, `git rev-list HEAD` buffers every commit SHA in repo history into memory before checking whether `HEAD` itself is in `reviewed`.
  2. **Truncated out of every shortened display:** Every shortened context surface — `devflow status` ([commands.rs:5030, 5239](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L5030)), `devflow gate list` ([commands.rs:5342, 5398](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L5342)), and `DEVFLOW_GATE_CONTEXT` ([crates/devflow-core/src/gates.rs:2142, 2274](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-core/src/gates.rs#L2142)) — cuts at `GATE_CONTEXT_DISPLAY_CHARS` (`450`, keeping `450 - 39 = 411` chars before `"… [truncated; full output in .devflow/]"`). Because `lead_with_way_on` prepends the 386-char `way_on_sentence` plus 78–212+ chars of status/cause text (464 chars on reopen, 480 chars on `HumanNeeded`, 598+ chars on `DisagreementOverHumanNeeded`), `review_cover::sentence` starts well past char 411 on all three gates and is completely absent from `status`, `gate list`, and notifications.
- *(Checked control flow, context comparisons/parsers, and duplication across `approve_route` at [pipeline_outcomes.rs:1291-1305](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L1291-L1305), `route_answer` at [pipeline_outcomes.rs:1663-1715](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L1663-L1715), `rate_limit_view::live_context` at [rate_limit_view.rs:37-62](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands/rate_limit_view.rs#L37-L62), `ANSWER_WORDS` / `leads_with_only` at [pipeline_outcomes.rs:13651-13709](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L13651-L13709), and `validate_gate_opening` / `reopen_verification_gate` at [pipeline_outcomes.rs:2464-2508, 3141-3197](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L2464-L2508): `approve_route` compares `disclosed_context` only on `CleanPass` reviewer-change gates over `GsdStatus::Passed`; none of `sentence()`'s outputs match `ANSWER_WORDS` or `RESET_CLAUSE`; `sentence()` cannot panic or return `Err`; and each gate opening formats a fresh context string so the sentence is never duplicated.)*

---

### 4. Tests that pass when the code is wrong, and missing cases

#### F7 — `should-fix`: `DisagreementOverHumanNeeded` and worktree `evidence_root` resolution in `#644` can both be broken with 100% of tests still passing, and 4 of 5 `#643` verbs do not assert absence of `"discard"`

- **Where:**
  - [crates/devflow-cli/src/pipeline_outcomes.rs:10954-11025](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L10954-L11025):
    ```rust
    let mut state = validate_state(root, phase, mode);
    ...
    let _ = handle_validate_outcome(root, &mut state, ValidateOutcome::Passed);
    ```
  - [crates/devflow-cli/src/commands.rs:11461, 20640-20641, 20660, 20668, 20798, 24386](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L20660), [crates/devflow-cli/src/wait.rs:1896-1900](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/wait.rs#L1896-L1900), [crates/devflow-cli/tests/start_refusals_e2e.rs:368, 565](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/tests/start_refusals_e2e.rs#L368), [crates/devflow-cli/tests/supervisor_e2e.rs:1538](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/tests/supervisor_e2e.rs#L1538)
  - [crates/devflow-cli/src/review_cover.rs:172-197](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/review_cover.rs#L172-L197)
- **Concrete mutations that still pass:**
  1. **Delete `| GateKind::DisagreementOverHumanNeeded` at [pipeline_outcomes.rs:2319](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L2319):** `a_sign_off_gate_warns_when_code_changed_after_the_review` only exercises `ValidateOutcome::Passed` (`GateKind::HumanNeeded`), and no other test creates `refs/notes/external-review`.
  2. **Pass `project_root` instead of `&evidence_root(...)` at [pipeline_outcomes.rs:2321](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L2321) and [pipeline_outcomes.rs:3171](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L3171):** `validate_state` ([pipeline_outcomes.rs:8427-8433](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/pipeline_outcomes.rs#L8427-L8433)) sets `worktree_path: None`, so `project_root == evidence_root` in the test; reading `develop`'s `HEAD` in `project_root` instead of `feature/phase-NN`'s `HEAD` in `.worktrees/phase-NN` goes completely uncaught.
  3. **Match *any* reviewed commit instead of the *newest* reviewed commit in `read_cover`:** In `only_planning_changes_keep_the_cover` ([review_cover.rs:195-196](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/review_cover.rs#L195-L196)), no commit is added after `review(root, &second)`; a bug that returned `Covered` when `HEAD` matched an *older* reviewed commit `first` after reverting `second` would pass.
  4. **Keep `"discard"` alongside `"cleanup"` in `wait`, `start`, `resume`, or `pause`:** Only `status` ([commands.rs:11701](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L11701)) asserts `!line.contains("discard")`. The table tests at [commands.rs:20660, 20668, 20798](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L20660) use `refuse(...)` (`absent: Vec::new()`) instead of `refuse_without(..., &["discard"])`, and `(TableVerb::Start | TableVerb::Resume, TableLock::RunnerHeld)` at [commands.rs:20640-20641](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L20640-L20641) already passes over F2's actual `devflow discard` output on `S::Finished`.
- **Missing test cases:** Review notes on `develop` prior to branching; merge commits / non-monotonic commit dates; dirty or untracked worktree files; child refs under `refs/notes/external-review/*`; and `gate_fired` event-log output on git read failure (verifying no filesystem paths or git stderr leak into `events.jsonl`).

---

### 5. Statements in `OPERATIONS.md` that the code does not support

#### F8 — `should-fix`: `OPERATIONS.md` still documents `devflow start` naming `devflow discard --phase N` on a finished run, and makes unsupported claims for `cleanup` and `#644`

- **Where & contradictions:**
  1. [OPERATIONS.md:40](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/OPERATIONS.md#L40): `"refusing in this order: a live run (its runner lock is held), naming \`devflow stop --phase N\`; a finished run, naming the close-out and \`devflow discard --phase N\`;"` — directly contradicted by [commands.rs:1706-1710](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L1706-L1710), which names `devflow cleanup` and not `devflow discard --phase N` (unless F2's `live_runner` path fires, where it doesn't name close-out). Adjacent [OPERATIONS.md:41](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/OPERATIONS.md#L41) also still claims `"A finished run is refused, naming \`devflow start\`, and nothing is launched"`, contradicting [commands.rs:1723-1727](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L1723-L1727).
  2. [OPERATIONS.md:521](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/OPERATIONS.md#L521): `"| \`finished\` | The run finished after Validate and met any review requirement | Close the phase out, then remove the run with \`devflow cleanup\`, which keeps its results for [recalibration](#tests-and-recalibration) |"` — unsupported whenever the finished run used `--no-worktree` (or has no recorded worktree left), because `cleanup` refuses to remove it ([commands.rs:2419-2425](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/crates/devflow-cli/src/commands.rs#L2419-L2425), matching [OPERATIONS.md:58](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/OPERATIONS.md#L58)'s own rule that `"a run state with no worktree, other than a dead start's reservation, names \`devflow discard --phase N\`"`).
  3. [OPERATIONS.md:1119-1122](file:///tmp/claude-1000/s/119188945011/scratchpad/review-645/agy/OPERATIONS.md#L1119-L1122): `"a gate that takes a sign-off also says whether the newest such note on the branch covers the code at HEAD, \`.planning/\` aside, and warns when code changed after it: a proof collected then may have to be repeated (#644). It changes no answer or route. Without that ref the gate says nothing about it."` — unsupported in three ways:
     - `review_cover.rs:66` searches `git rev-list HEAD` across all reachable history (including `develop`), not notes *"on the branch"* (see F3);
     - *"Without that ref the gate says nothing about it"* is violated both when a child ref `refs/notes/external-review/*` exists (emits the `NoneOnBranch` warning; see F5) and when `git for-each-ref` fails (emits `"Whether an external review covers the current code could not be read from git."`);
     - `OPERATIONS.md` omits both the failed-read sentence and the no-note-on-branch warning when the ref exists without a matching commit note.

---

## SUSPECTED

None — every finding above was traced directly in the source.
