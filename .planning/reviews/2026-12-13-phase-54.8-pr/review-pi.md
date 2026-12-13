## CONFIRMED

**C1 · major · `cleanup` reports success for removals that failed and skipped**
`OPERATIONS.md:60` (cleanup row, contract): *"…or a removal that fails also keeps that item and names why, the pass goes on to the next phase, and cleanup exits non-zero at the end."*
`crates/devflow-cli/src/commands.rs:2076`, `:2084`, `:2088`, `:2244-2254`:

```rust
Err(err) => println!(" (branch {branch} kept: {err})"),          // 2076
...
    Err(err) => println!(                                        // 2249
        "warning: could not remove the run state {} for phase {phase}: {err}", ...
...
CleanupOutcome::Removed                                          // 2088
```

Failure scenario: a finished merged run. `cleanup_phase_worktree` deletes the worktree, `git branch -D` fails (branch checked out in a secondary checkout that git sees as removable-but-locked, ref lock held by another process, packed-refs write denied), and `clear_run_state` fails (`.devflow` read-only, EXDEV, ENOSPC) — cleanup prints two `println!` notes and returns `Removed`. `cleanup()` then exits **0**. The operator's automation reads exit 0 as "everything removable is gone", but the run's state file (the only copy of what `resume` continues from) is still there and the branch may still exist. Same hole in `sweep_recorded_merged_branches` (`run_ownership.rs:122-124`: `Err(err) => println!("warning: could not delete merged branch …")` then `Ok(())`).
Fix shape: make `clear_run_state` and `delete_branch` return `Result`, thread a failed-removal outcome into `CleanupOutcome::Unsettled`, and correct the OPERATIONS sentence — the item is *not* kept once its worktree is already gone, so the doc needs the "partially removed" case named too.

**C2 · major · a gate answer whose directory fsync fails is reported as a hard failure while the run advances on it**
`crates/devflow-core/src/durable.rs:131-144`:
```rust
    if publication == Publication::Published {
        fsync_dir(parent_of(path))?;
        cleanup?;
```
`gates.rs:2757-2772` `publish_response_exclusive` maps that `Err` to `GateError::Io`; `commands.rs:5904-5922` `gate_answer_error` only special-cases `GateIdMismatch` and `GateClosedAfterPublish`, so `GateError::Io` falls to `other => other.into()` → printed as `gate I/O failed: …`, exit 1.
Scenario: the answer is hard-linked into `.devflow/gates/NN-validate.<id>.response.json`, then the directory `sync_all` fails (EIO, ENOSPC on the journal, a FUSE/NFS/overlay mount). The waiter is polling that path and **will** consume it and advance the run. The operator is told only `gate I/O failed`, with no statement that the approval is on disk and already in effect; a retry gets `AlreadyResponded` or, after the advance, `GateIdMismatch` against a new gate. This is exactly the #374/D-12 confusion that the same PR removed from state writes (`WorkflowError::NotDurable`) and from the claim ack (`publish_exclusive_durably_or_withdraw`, `durable.rs:156`), left in place on the answer path with no doc note (`gates.rs` `GateError` doc says `Io` "says neither", which is honest but is not an operator-facing outcome).
Fix shape: give `publish_exclusive_durably` the same `Published`/`NotDurable` split as `ReplaceError`, and have `gate_answer_error` say "the answer is on disk but its durability is not confirmed" (exit 0) or withdraw the link the way the claim ack does.

**C3 · major · `devflow stop` reports its own stop as "no devflow stop was running" when the state has no `launch_id`**
`crates/devflow-cli/src/stop_record.rs:508-521`:
```rust
                .ok_or_else(|| "the run has no launch id".to_string())
```
→ warning only, `None` guard, stop proceeds (`commands.rs:6561`). Then `stop_record.rs:401-410`, `566-572`:
```rust
    if stop_intent_names(project_root, phase, launch_id, SystemTime::now()) {
```
with `launch_id: None` → `let Some(launch_id) = launch_id else { return false; }` → `StopCause::Unasked{signal: SIGTERM,…}` → reason `stopped by SIGTERM from outside DevFlow: no devflow stop was running`.
Scenario: any run whose state predates the `launch_id` field — `crates/devflow-core/src/state.rs:461`: *"`None` also means 'the state was written by a binary predating this field'"* — or a state whose `load_state` failed. The operator runs `devflow stop --phase 7`; the runner writes a stop reason asserting that **no `devflow stop` was running**, `runner_stopped` carries `unexpected: true`, `notify_operator_stop` fires the hook once as `StopKind::Failed` (`pipeline_launch.rs:1491-1510`), and `devflow wait` exits 1. `OPERATIONS.md:563-569` states the opposite rule ("A stop no such intent names … reads as unexpected" with no exception for a missing launch id) and prints the false sentence verbatim.
Fix shape: when the state carries no usable `launch_id`, write a launch-less intent and match on "an intent written after this process's own `stop` began for this phase" (or fall back to the phase holder/`stop`'s own recorded pid), and add a test that a `launch_id: None` state stopped by `devflow stop` is `Operator`.

**C4 · major · the OOM/`Result` branch is unreachable in the deployment that ships it, and its test asserts a property instead of the behaviour**
`crates/devflow-cli/tests/service_e2e.rs:687-693`:
```rust
    // #531 (D-41.2): a child's OOM kill does not stop the unit `start` launched.
    assert_eq!(
        unit_property(&guard.unit, "OOMPolicy"),
        "continue",
```
Nothing is ever OOM-killed in that test; it only re-reads the argv it just wrote (`service_e2e.rs:235` already pins the same string). The only test that produces `stopped by systemd (oom-kill)` is `pipeline_launch.rs:14135-14175`, driven by the seam `DEVFLOW_TEST_UNIT_RESULT=oom-kill` (`service.rs:543-551`); the one real-systemd e2e deliberately makes the read fail — `tests/runner_e2e.rs:1398-1400`: *"The production `systemctl --user show -p LoadState,Result` read gets no loaded unit here (the fake service manager does not answer it), so no cause is named"*.
Failure scenario: with `OOMPolicy=continue` (`service.rs:933-937`) a child's OOM kill no longer stops the unit at all, so the runner is never SIGTERMed for it; when the *runner's cgroup* is OOM-killed there is no runner left to read `Result`, and while a unit is still active `systemctl show -p Result` reports `success` (systemd sets `Result` on completion). `OPERATIONS.md:566-567`'s `stopped by systemd (oom-kill), not by devflow stop: …` is therefore effectively dead text, and `cause`/`unit_result` are fields nobody will see.
Fix shape: delete the `unit_result` read and the `cause` branch, or move the OOM story to where it can be observed (systemd's `OnFailure=` / journal after the fact), and either way change the service_e2e test to actually `kill -9` a child under the unit and assert what the *run* records.

**C5 · minor · `stop`'s doc comment and the debris sweeps no longer describe `stop`**
`crates/devflow-cli/src/commands.rs:6498-6500`: *"`stop` writes nothing but the unit's stop."* — false since `commands.rs:6561` writes `.devflow/stop-intent-NN.json` (and prints a `warning:` when it cannot). Secondary gap: `OPERATIONS.md:61` promises discard's orphan sweep *"then also removes any other orphan temp in `.devflow/` and `.devflow/gates/`"*, but `liveness::remove_orphan_hold_temps` (`liveness.rs:501-526`) only matches `.hold-tmp`, and `workflow::remove_state_temps` only matches `.state-NN.json.*.tmp`. A `devflow stop` killed between `File::create` and `rename` leaves `.devflow/.stop-intent-NN.json.<pid>.tmp`, and its guard's `Drop` never runs so `.devflow/stop-intent-NN.json` can also persist: neither file is removed by `cleanup` or `discard`, and a phase whose only leftover is a stale intent is refused as *"has no run state, worktree or branch, no gate file or hold temp … nothing to discard"* (`commands.rs:2304-2311`).
Fix shape: state in `stop`'s doc that it writes one advisory intent, and give `stop_intent_path`/its temp a sweep (extend `remove_state_temps` to the `stop-intent-NN` prefix, or route the intent through `durable::replace_durably` with a matching temp name).

**C6 · minor · cleanup can report `Removed` while leaving the run state, because "same path" is judged two different ways**
`run_ownership.rs:139-152` (`recorded_worktree_phase`) matches with `same_path`, i.e. `canonicalize` (`run_ownership.rs:127-131`), but `commands.rs:2232-2241`:
```rust
    if state
        .worktree_path
        .as_deref()
        .is_some_and(|recorded| recorded != removed)
    {
        return;
```
compares the raw strings. Scenario: a state whose `worktree_path` is a non-canonical spelling of the same directory (`…/proj/.worktrees/phase-07` recorded, `/tmp/…/` vs `/private/tmp/…`, a symlinked `.worktrees`, a trailing `/.`), or a state written by an older binary from `git worktree list` output. The worktree and the branch are deleted, `remove_run_state_with_worktree` returns early, and `cleanup_phase_worktree` still returns `CleanupOutcome::Removed` → exit 0, no line saying the state survived. The pair is matched by canonical path, then rejected by string path.
Fix shape: use `run_ownership::same_path(recorded, removed)` in the guard (or drop the guard, since the caller already matched on it) and return `Unsettled` when the state is intentionally kept.

**C7 · minor · "merged into the base" is answered with two different bases inside one `cleanup` run**
`run_ownership.rs:110-118`:
```rust
        if !git.branch_exists(&branch)
            ... || !matches!(git.commits_not_in_develop(&branch), Ok(0))
```
where `git` is the project's trunk (`commands.rs:1765`, `git_flow_for_project`), while `crates/devflow-cli/src/commands.rs:2099-2110` judges the same question with `discard_base(project_root, existing)`, i.e. the base the run recorded — `OPERATIONS.md:60` says *"merged into the base (the base the run recorded, else the project's)"*. A phase run forked from a configured `release/x` base has its branch judged against `develop` by the sweep and against `release/x` by the per-phase pass. Direction is conservative (the sweep keeps more), but the two answers can disagree and the operator only sees one of them.
Fix shape: pass the recorded base per phase into the sweep (`state_file_phases` → `discard_base`), or state in `OPERATIONS.md:60` that the post-pass branch sweep alone uses the project's trunk.

## SUSPECTED

**S1 · major · `publication_set_aside` fails closed on evidence from a *different* publish**
`crates/devflow-core/src/gates.rs:2720-2736`:
```rust
        .any(|entry| {
            std::fs::read(&entry.path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<PublicationKey>(&bytes).ok())
                .is_none_or(|key| key.publication.as_deref() == Some(publication))
```
One unreadable or half-written quarantine for the same `(phase, stage, gate label)` makes **every** later answer to that gate report `GateClosedAfterPublish` ("it has been set aside; nothing will act on it") even when the waiter consumed it. I could not construct a reachable case (gate ids are random per gate, `lives::new_launch_id`), so this is speculation about a `--gates` directory damaged by a crash during the quarantine rename; but the failure mode is a false "your decision was discarded" on a decision that was applied, which is worse than the ambiguity it replaces.
Fix shape: prefer an unreadable quarantine as *no evidence* and fall back to a slot check (`path.exists()`), or write a per-publication sidecar so the lookup does not scan sibling bodies.

**S2 · minor · a stop recorded as unexpected can be re-announced as the operator's**
`crates/devflow-cli/src/stop_record.rs:298-317` (`honour_a_recorded_stop`) emits
```rust
            "unexpected": false,
```
for *any* state that reads stopped-and-not-finished, with the doc's justification *"a written flag is someone's deliberate stop"*. If the flag was written by `record_advance_stop`/`record_runner_stop` for an unasked SIGTERM in another process, the event log now holds two `runner_stopped` lines with contradictory `unexpected` values for one stop. I did not find a path where the token-driven paths are bypassed and this one is taken (the runner's own token arm wins first), so I cannot call it reproducible; `notify_operator_stop` does recompute from the state, so the notification stays right and only the event is wrong.

**S3 · minor · `UNIT_RESULT` is a process-global `OnceLock` keyed by nothing**
`crates/devflow-cli/src/stop_record.rs:412-424`:
```rust
    // One read per process: a runner process records one stop, and the gate wait's
    // record and the runner's own may both classify it, so the stop path spends at
    // most one UNIT_RESULT_READ_BOUND.
    static UNIT_RESULT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
```
The invariant is "one phase per process", which holds for `runner` but is not enforced anywhere; in `cfg(test)` builds the same static caches a value read from `DEVFLOW_TEST_UNIT_RESULT` (`service.rs:543-551`), so any future unit test in the cli binary that expects a *different* unit result is silently answered with the first test's value. Speculation about a future test, not a current failure.

**S4 · minor · scope leak: `run_ownership.rs` holds three unrelated responsibilities, two of them presentation**
The module doc says *"What a refused `start` undoes (#370, #349…)"*, but it also owns cleanup's liveness classification (`LivenessKeep`, `run_ownership.rs:53-63`), run-record discovery (`recorded_phases`, `:72-92`), and user-facing sentence construction including git advice (`unrecorded_worktree_keep_line`, `:167-180`: *"remove it with `git worktree remove {path}` when it is no longer needed"*). `devflow-cli` already has `verb_line.rs`/`render.rs` for exactly this. Not a defect today; it is where the next contradiction between a keep line and OPERATIONS.md will come from.

Not found, after looking: a semver break in `devflow-core`'s `pub` API — the only new `pub` items are `attempt_timeline_with_event_order` (additive), `state_temp_phases`, `clear_orphaned_state_temps`, plus `test_support` re-exports; `ReplaceError`, `Publication` and the `fail_next_dir_fsync_of` seam stay `pub(crate)`, and `test-support` does not gate any `pub` surface. I also did not verify the claim that `prune_history` still deletes the *newest* captures after a clock rollback (`agent_result.rs:3687-3730`, out of this diff's scope and consistent with the PR's attempt-*numbering* fix, not its selection).
