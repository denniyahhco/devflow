## CONFIRMED

### 1. [critical] `devflow-core` semver-breaking removal of public items (`PlanState.committed` and `PhasePlans::with_uncommitted`)
- **Location:** [lib.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-core/src/lib.rs#L79), [plan_snapshot.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-core/src/plan_snapshot.rs#L28-L37) (removed in `PR-54.8.diff`, commit `6a79bd6`).
- **Quoted text (from [PR-54.8.diff](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/PR-54.8.diff)):**
  ```rust
  -    /// Whether the plan file is committed; `None` until read.
  -    pub committed: Option<bool>,
  ```
  ```rust
  -    #[must_use]
  -    pub fn with_uncommitted(mut self, uncommitted: &[String]) -> PhasePlans {
  ```
- **Failure scenario:** `plan_snapshot` is `pub mod plan_snapshot` in the published `devflow-core` crate. Removing a `pub` field on `pub struct PlanState` and a `pub` method on `pub struct PhasePlans` breaks compilation for any downstream caller constructing `PlanState`, reading `plan.committed`, or calling `PhasePlans::with_uncommitted`. It also violates `AGENTS.md` ("`devflow-core` is published on crates.io, so changing or removing a `pub` item or variant is a semver change. Prefer an additive change, and run `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` before committing one") and has no entry in `CHANGELOG.md`.
- **Fix shape:** Restore `pub committed: Option<bool>` and `pub fn with_uncommitted` (marking them `#[deprecated]` if unused) so the diff is additive, or explicitly record the intentional breaking removal in `CHANGELOG.md` if accepted for 4.0 alpha.

---

### 2. [critical] `devflow gate answer` falsely reports "no registered waiter will act on it" and exits 1 when the question server already consumed the answer (defeating #270 on question gates, and masked by its test)
- **Location:** [verb_line.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/verb_line.rs#L111-L131), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L5617-L5642), [ask_server.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/ask_server.rs#L1219-L1238), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L14353-L14394).
- **Quoted text:**
  - [verb_line.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/verb_line.rs#L117-L131):
    ```rust
    let taken = crate::commands::waiter_is_live(project_root, phase, stage, gate)
        || Gates::claim_path(project_root, phase, stage, gate).exists()
        || resolved(project_root, phase, gate);
    ...
    fn resolved(project_root: &Path, phase: PhaseId, gate: &GateId) -> bool {
        events::last_event_of_kind_for_phase(project_root, phase, "gate_resolved")
            .is_some_and(|event| event["gate_id"] == gate.as_str())
    }
    ```
  - [ask_server.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/ask_server.rs#L1219-L1228):
    ```rust
    registration.finish();
    if !keeps_gate_open(result)
        && let Err(error) = Gates::close_if_current(root, phase, stage, &gate_id)
    ...
    Ok(answer) => {
        emit_question_answered(args, &gate_id, answer);
    ```
- **Failure scenario:** When `devflow __ask` picks up the answer written by `devflow gate answer` before `gate_answer_report_by` reaches `written_pickup` (including every time #270's consumed-before-recheck race occurs), `close_gate` finishes the waiter registration (`waiter_is_live == false`), deletes the gate and `.ack.json` claim (`claim_path.exists() == false`), and emits `"question_answered"` — never `"gate_resolved"`. `Gates::answer_question` returns `Ok(path)` via #270, then `pickup_after_write` checks all three conditions, gets `false` for every one, and returns `Pickup::NoWaiter`. `verb_line::print_and_exit` prints `no registered waiter will act on it: ...` and **exits 1**, instructing the caller to run `devflow resume` even though the answer was already delivered to the running agent.
  - The #270 CLI test `gate_approve_reports_an_answer_its_waiter_consumed_as_applied` ([commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L14353-L14394)) did not catch this because it only tests `gate_respond_report` (not `gate_answer`), calls `registration.finish()` on line 14393 *after* the call returns (keeping `waiter_is_live == true`), and only asserts `report.is_ok()` without checking `Confirmation.pickup` or the report text.
- **Fix shape:** Check `events::QUESTION_ANSWERED` (matching `gate_id`) alongside `"gate_resolved"` in `verb_line::resolved` (or return from `Gates::answer` whether the answer was already consumed before re-check and treat that as `Pickup::Live`), and add a test for `gate_answer` where `registration.finish()`, `Gates::close_if_current`, and `question_answered` run inside `with_answer_after_publish`, asserting `Confirmation.pickup == Pickup::Live`.

---

### 3. [major] `cleanup`'s `sweep_recorded_merged_branches` bypasses foreground holder locks, liveness checks, and `OPERATIONS.md`'s "whose run state it removed" contract, and exits 0 when branch or state deletions fail
- **Location:** [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L1770-L1845), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L2070-L2089), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L2244-L2253), [run_ownership.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/run_ownership.rs#L72-L127), [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/OPERATIONS.md#L60).
- **Quoted text:**
  - [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/OPERATIONS.md#L60):
    > `Each phase is handled under its foreground holder, claimed first ... or a removal that fails also keeps that item and names why, the pass goes on to the next phase, and cleanup exits non-zero at the end. It then deletes the merged feature/phase-NN branches of recorded phases whose run state it removed, when no checkout has them checked out.`
  - [run_ownership.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/run_ownership.rs#L108-L126):
    ```rust
    for &phase in recorded {
        if workflow::state_path(project_root, phase).exists() {
            continue;
        }
        let branch = recorded_branch(phase);
        if !git.branch_exists(&branch)
            || checkouts.iter().any(|wt| wt.branch.as_deref() == Some(branch.as_str()))
            || !matches!(git.commits_not_in_develop(&branch), Ok(0))
        {
            continue;
        }
        match git.delete_branch(&branch, true) {
            Ok(()) => println!("deleted merged branch {branch}"),
            Err(err) => println!("warning: could not delete merged branch {branch}: {err}"),
        }
    }
    Ok(())
    ```
- **Failure scenario:**
  1. **Unprotected deletion of branches cleanup did not remove:** `recorded_phases` includes every phase in `registry::load_roots()` even when `state-NN.json` does not exist. `sweep_recorded_merged_branches` runs after the per-phase pass without claiming `.holder-NN`, without checking `cleanup_liveness`, and without checking whether `cleanup` actually removed the phase's state. If a registered phase has no `state-NN.json` yet/anymore and has a held `.runner-NN` (which `commands.rs:1816-1820` explicitly kept as live!) or another foreground verb holds `.holder-NN` (e.g. `start` or `discard` mid-flight), `sweep_recorded_merged_branches` deletes `feature/phase-NN` as soon as it has 0 commits beyond trunk and no worktree checked out on it. It also evaluates `commits_not_in_develop` against the project trunk rather than the run's recorded base.
  2. **Silent exit 0 on failed removals:** `sweep_recorded_merged_branches` prints `warning: ...` and returns `Ok(())` when `git.delete_branch` fails (`run_ownership.rs:123`). Likewise `cleanup_phase_worktree` prints `(branch ... kept: ...)` (`commands.rs:2076`) and `clear_run_state` prints `warning: could not remove the run state ...` (`commands.rs:2249`) while still returning `CleanupOutcome::Removed` (`commands.rs:2088`). In all three cases `unsettled` stays 0 and `devflow cleanup` exits 0 despite failed removals.
- **Fix shape:** Track the exact `(PhaseId, base)` pairs whose run state `cleanup` removed (or acquire the phase's foreground holder and run `cleanup_liveness` before sweeping a registry-only phase, and align `OPERATIONS.md` with whichever rule is intended), and propagate branch/state removal failures into `unsettled` so `cleanup` exits non-zero.

---

### 4. [major] `cleanup` compares `state.worktree_path != removed` without canonicalization (`same_path`), stranding `state-NN.json` after deleting the worktree on symlinked paths
- **Location:** [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L1782-L1785), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L2061-L2088), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L2232-L2241), [run_ownership.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/run_ownership.rs#L131-L150).
- **Quoted text:**
  - [run_ownership.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/run_ownership.rs#L140-L149):
    ```rust
    pub(crate) fn recorded_worktree_phase(states: &[State], path: &Path) -> Option<PhaseId> {
        states.iter().find(|state| {
            state.worktree_path.as_deref()
                .is_some_and(|recorded| same_path(recorded, path))
        }).map(|state| state.phase)
    }
    ```
  - [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L2232-L2241):
    ```rust
    fn remove_run_state_with_worktree(project_root: &Path, state: &State, removed: &Path) {
        if state
            .worktree_path
            .as_deref()
            .is_some_and(|recorded| recorded != removed)
        {
            return;
        }
        clear_run_state(project_root, state.phase);
    }
    ```
- **Failure scenario:** On any host with symlinked home/workspace paths (e.g. `/home/...` -> `/var/home/...` on Fedora Silverblue or `/tmp` -> `/private/tmp` on macOS), if `state.worktree_path` holds a non-canonical path while `git worktree list` reports the canonical path (or vice versa), `recorded_worktree_phase` matches them via `same_path` (which calls `canonicalize`). `cleanup_phase_worktree` then deletes the worktree and `feature/phase-NN`, and calls `remove_run_state_with_worktree`, which uses raw `recorded != removed` equality, evaluates `true`, and silently skips `clear_run_state` — leaving an orphaned finished `state-NN.json` on disk. (Note that calling `same_path` *after* `worktree::remove` would also fail to canonicalize the already-deleted directory.)
- **Fix shape:** Evaluate `same_path(recorded, &wt.path)` *before* `remove_worktree_with_retry` (while the worktree still exists on disk), and pass that boolean (or remove the state directly since `cleanup_phase` was already matched by `recorded_worktree_phase`).

---

### 5. [major] `#269` (`honour_a_recorded_stop`) runs too late: a stopped run still transitions state, runs preflight/canary, can open a new preflight gate, or finishes on Validate approval
- **Location:** [pipeline_launch.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L1370-L1372), [pipeline_launch.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L1396-L1406), [pipeline_launch.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L1446-L1455), [pipeline_gate.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/pipeline_gate.rs#L374-L403), [pipeline_gate.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/pipeline_gate.rs#L1399-L1446).
- **Quoted text:**
  - [pipeline_launch.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L1370-L1372):
    ```rust
    let mut state = workflow::load_state(project_root, phase)?;
    let first = runner_first_step(&mut state);
    let mut settled = settle_advance(project_root, phase, &token, first)?;
    ```
  - [pipeline_launch.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/pipeline_launch.rs#L1446-L1455):
    ```rust
    Some(launch) => {
        // #269 (D-32): a stop written into the state, not on the token, ends the run
        // here too; the handed-back launch is dropped.
        if let Some(code) = crate::stop_record::honour_a_recorded_stop(project_root, phase) {
            notify_operator_stop(project_root, phase);
            return Ok(Settled::Exit(code));
        }
        Settled::Next(Box::new(launch))
    }
    ```
- **Failure scenario:** Because `honour_a_recorded_stop` is only checked in `settle_advance` after `Some(launch)` is returned:
  1. **Validate gate approval on a stopped run:** If a runner parked at a Validate `clean_pass` gate has `state.stopped = true` on disk and receives `devflow gate approve`, `finish_run` (`pipeline_gate.rs:390-402`) overwrites `state.finished = true` and `state.stop_reason`, deregisters the phase, emits `workflow_finished`, and returns `Ok(None)`. `settled_by_finish_or_stop` sees `state.finished == true` and exits 0 — the stopped run finishes instead of stopping.
  2. **Plan/Code gate approval or `runner_first_step` on a stopped run:** Before `settle_advance` is reached, the gate route clears `gate_pending`, emits `gate_resolved`, advances `state.stage` on disk (or loops back to Code with `code_fix`), and calls `launch_stage` (`pipeline_launch.rs:2004-2037`). `launch_stage` runs `run_preflight` — which on any preflight failure **opens a new preflight gate, writes `gate_pending = true`, and blocks indefinitely**, never reaching `settle_advance`. Even when preflight passes, `prepare_stage_launch` spawns the delivery canary subprocess (`pipeline_launch.rs:185-187`), writes `.devflow/ask-NN.mcp.json`, and commits `state` before `settle_advance` finally drops the launch.
- **Fix shape:** Check `honour_a_recorded_stop` at the start of `run_runner` before `runner_first_step`, and inside `open_and_await` / before applying a gate answer (before transitioning state, calling `finish_run`, or calling `launch_stage`).

---

### 6. [major] `Gates::answer` (#270) fails *open* on `.devflow/gates` read errors and misreports a close-discarded claimed answer as "consumed"
- **Location:** [gates.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-core/src/gates.rs#L1111-L1121), [gates.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-core/src/gates.rs#L1325-L1381), [gates.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-core/src/gates.rs#L1546-L1565), [gates.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-core/src/gates.rs#L2711-L2731).
- **Quoted text:**
  - [gates.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-core/src/gates.rs#L2711-L2731):
    ```rust
    /// Whether the answer published as `publication` for `gate` was set aside: a
    /// quarantined answer for this phase, stage and gate id carries it, or one cannot
    /// be read or parsed (fail closed, so an answer is never reported applied on a
    /// body nobody can check). Read under the gate lock the caller's re-check holds.
    fn publication_set_aside(...) -> bool {
        Gates::quarantined(project_root)
            .into_iter()
            .filter(|entry| entry.phase == phase && entry.stage == stage && entry.label == gate)
            .any(|entry| { ... })
    }
    ```
  - [gates.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-core/src/gates.rs#L1111-L1114):
    ```rust
    pub fn quarantined(project_root: &Path) -> Vec<QuarantinedAnswer> {
        let Ok(entries) = std::fs::read_dir(Self::dir(project_root)) else {
            return Vec::new();
        };
    ```
- **Failure scenario:**
  1. **Fails open instead of closed:** `publication_set_aside`'s doc comment promises "fail closed, so an answer is never reported applied on a body nobody can check", yet it delegates to `Gates::quarantined`, which swallows any `std::fs::read_dir` error (e.g. `EMFILE`, `EACCES`, `EIO`) and returns `Vec::new()`, and also ignores per-entry `read_dir` errors via `.flatten()`. `.any(...)` on an empty list returns `false`, causing `Gates::answer` to return `Ok(path)` ("was consumed before its gate closed") when it could not read the directory at all.
  2. **Claimed-then-discarded answer reported as applied:** If a waiter claims an answer (`ack.json` written) and crashes before acting on it, and `resume`/`discard` runs `Gates::close` -> `remove_claimed_pair` (`gates.rs:1376`), the answer is **unlinked** (not quarantined). A publishing writer whose post-publish re-check runs after that close sees `publication_set_aside == false` and returns `Ok(path)` as if the waiter applied it.
- **Fix shape:** In `publication_set_aside`, iterate `std::fs::read_dir(Self::dir(project_root))` directly and return `true` (fail closed) on any `read_dir` or `entry` `Err`. Document clearly (or check `gate_claimed_answer_removed` / `gate_resolved`) that `Ok` from `Gates::answer` after close means "not quarantined" rather than proven applied.

---

### 7. [minor] `OPERATIONS.md` contradicts the implementation on `gate answer` lettered options, `status` default output / `--verbose`, `logs --attempt`, and `ledger` log order
- **Location:** [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/OPERATIONS.md#L43-L47), [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/OPERATIONS.md#L55), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L4447-L4493), [commands.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/commands.rs#L5601-L5614), [ledger_view.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/ledger_view.rs#L59-L76), [ledger_view.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/ledger_view.rs#L287-L300).
- **Quoted text:**
  - [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/OPERATIONS.md#L55):
    > `Exactly one of --option and --text is given, an option id must match an offered id exactly (no case folding)`
  - [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/OPERATIONS.md#L47):
    > `Then one section per way a question was settled, in log order, an empty one left out: Decided by Jev, Standing rule, Answered by you...`
  - [ledger_view.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/ledger_view.rs#L69-L74):
    ```rust
    for entry in ledger.audited.iter().chain(&ledger.escalated) {
        items.push(Item {
            entry,
            settled: sent_to_you(entry),
        });
    }
    ```
- **Failure scenario:**
  1. `gate answer` now accepts positional single-letter aliases (`a`, `b`, …) via `question_letters::resolve_choice`, directly contradicting `OPERATIONS.md:55` ("must match an offered id exactly").
  2. `OPERATIONS.md:43` still documents only the `--verbose` output of `devflow status` (`run: active`, `fallback: ... or none`, etc.) and never mentions `--verbose` or the new default brief view that omits those fields and hides non-notable branches and active run worktrees.
  3. `OPERATIONS.md:44` still lists `devflow logs [-f] [--phase N] [--stderr]` without `[--attempt K]`.
  4. `ledger_view::items` chains `ledger.audited` ahead of `ledger.escalated` and `render_ledger` never re-sorts sections by event order, so an audited question asked at `t=200` prints *before* an escalated question asked at `t=100` inside `Answered by you`, `Waiting for you`, and `Closed without an answer`, violating `OPERATIONS.md:47` ("in log order").
- **Fix shape:** Update `OPERATIONS.md` lines 43, 44, and 55 to match the CLI (`status [--verbose]`, `logs [--attempt K]`, lettered options); in `ledger_view.rs`, preserve original event order when combining `ledger.audited` and `ledger.escalated`.

---

### 8. [minor] Test `question_letters::tests::an_exact_id_wins_over_a_letter` cannot fail for reversed lookup order and does not test what its name claims
- **Location:** [question_letters.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/question_letters.rs#L15-L49), [question_letters.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/question_letters.rs#L151-L157).
- **Quoted text:**
  ```rust
  #[test]
  fn an_exact_id_wins_over_a_letter() {
      let spec = spec_of(&["keep", "a-plan"]);
      assert_eq!(resolve_choice(&spec, "a-plan").as_deref(), Some("a-plan"));
      assert_eq!(resolve_choice(&spec, "a").as_deref(), Some("keep"));
      assert_eq!(resolve_choice(&spec, "b").as_deref(), Some("a-plan"));
  }
  ```
- **Failure scenario:** `"a-plan"` is 6 characters long and can never be parsed as a single-letter alias (`matches!((chars.next(), chars.next()), (Some(_), None))`), while `letters_for` returns `None` whenever *any* option id is a single ASCII letter (`is_single_letter`). Therefore the two match spaces (exact option ids vs. offered letters) are disjoint whenever letters are offered: swapping exact-id lookup and letter lookup in `resolve_choice` would still pass `an_exact_id_wins_over_a_letter`.
- **Fix shape:** Either drop the misleading precedence test/comment (relying on `no_letters_when_an_option_id_is_a_single_letter` to pin disjointness), or—if single-letter ids are meant to coexist with letters—change `letters_for` and test a genuine collision such as `spec_of(&["keep", "a"])` with input `"a"`.

---

## SUSPECTED

### 1. [minor] Process-wide `static UNIT_RESULT: OnceLock` in `stop_record::classify_stop` can poison later unit tests under `cargo test` and suppresses retries after a transient timeout
- **Location:** [stop_record.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-cli/src/stop_record.rs#L416-L428).
- **Quoted text:**
  ```rust
  static UNIT_RESULT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
  let unit_result = UNIT_RESULT
      .get_or_init(|| {
          crate::service::unit_name(project_root, phase)
              .ok()
              .and_then(|unit| {
                  crate::service::unit_result_within(
                      &unit,
                      crate::service::UNIT_RESULT_READ_BOUND,
                  )
              })
      })
      .clone();
  ```
- **Failure scenario (speculation — not executed under `cargo test` here):** Under `cargo nextest` each test runs in its own process, so the `OnceLock` resets per test; under plain `cargo test` (which `AGENTS.md` states "still works locally"), every unit test in `devflow` shares this `OnceLock`. Once `an_unasked_sigint_is_recorded_as_sigint` (or any other test calling `classify_stop`) initializes `UNIT_RESULT`, any other test in the same process that exercises `classify_stop` with a different `DEVFLOW_TEST_UNIT_RESULT` or different phase inherits the cached value. In production, if a first `systemctl show` call hits the 500 ms `UNIT_RESULT_READ_BOUND` transiently during `record_advance_stop`, the cached `None` prevents `record_runner_stop` from trying again.
- **Fix shape:** Store the cached result on the runner's `StopToken` or per-run context (or pass it explicitly) rather than in a process-global `OnceLock`.

---

### 2. [minor] `plan_snapshot::read_summary` has a TOCTOU window between `std::fs::metadata` and `std::fs::File::open`
- **Location:** [plan_snapshot.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/rev548pr/snapshot/crates/devflow-core/src/plan_snapshot.rs#L392-L409).
- **Quoted text:**
  ```rust
  /// The bytes of the SUMMARY at `path`, which must be a regular file (a symlink
  /// to one counts) of at most [`SUMMARY_READ_CAP`] bytes, so a FIFO, a directory
  /// or a huge file is a failure, never a hang or an unbounded read (#519).
  fn read_summary(path: &Path) -> Result<Vec<u8>, String> {
      use std::io::Read as _;
      let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
      if !metadata.is_file() {
          return Err("not a regular file".to_owned());
      }
      let mut text = Vec::new();
      std::fs::File::open(path)
          .and_then(|file| file.take(SUMMARY_READ_CAP + 1).read_to_end(&mut text))
  ```
- **Failure scenario (speculation — requires concurrent filesystem swap):** Because `metadata(path)` and `File::open(path)` are two separate path lookups without `O_NONBLOCK`, replacing `path` with a FIFO between `metadata` and `open` blocks `File::open` indefinitely, contradicting "never a hang".
- **Fix shape:** On Unix, open with `OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)` and verify `file.metadata()?.is_file()` on the opened descriptor before reading.
