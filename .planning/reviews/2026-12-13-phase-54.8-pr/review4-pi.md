## Verdict per round-3 finding

| Round-3 finding | Status |
|---|---|
| **All lanes, major:** `question_answered` recorded before the close let `wait`'s follow report the answered question as still open | **Closed.** `crates/devflow-cli/src/ask_server.rs:1219-1229` — `registration.finish()` → `Gates::close_if_current` → `emit_question_answered` inside the `Ok(answer)` arm. The only other reference to the ordering (`verb_line.rs:312-314`) now describes close-then-emit, and no doc/comment anywhere still says "event before the claim". Byte-equality with the pre-round-3 blob is **unverified** (snapshot has no `.git`); the reverted hunk and its doc comment read as a clean restoration. |
| **codex major / agy major / pi major:** the recovery line advertises a `cleanup` retry that cannot delete the branch | **Closed for text and contract, open as a test.** `commands.rs:2157-2158` now names only `devflow discard --phase {phase}`; `OPERATIONS.md:60` says "so `devflow discard --phase N`, once the branch can be deleted, still reads the run's base". `discard` does read `discard_base` (`commands.rs:2681`, `3380`) and removes worktree→state→branch (`commands.rs:3516-3580`). But nothing pins the change — see CONFIRMED 2. |
| **codex minor / agy minor / pi S3:** `!branch_removed` shadowed `Missing` and foreign-state arms | **Closed.** `commands.rs:2152-2155`: `Missing` and `Loaded(_) if !state_owns_worktree` now precede the `!branch_removed` arm, so a stateless phase is no longer told it has a kept run state. Side effect in SUSPECTED 1. |
| **agy S1 / pi minor:** pickup scan failed on a non-UTF-8 log line | **Closed.** `verb_line.rs:143-158` reads bytes and `from_slice`-skips bad lines. New cost in CONFIRMED 3. |
| **codex / agy / pi:** the sweep's undocumented `.state-NN.lock` and `.devflow/` creation | **Closed.** `OPERATIONS.md:60`: "Claiming that holder can create `.devflow/`, the phase's `.devflow/.holder-NN` and its `.devflow/.state-NN.lock`." Accurate: `workflow.rs:338-346` creates the state lock file and never unlinks it. `.devflow/.gitignore` is still unnamed (SUSPECTED 5). |
| **codex minor:** stale pre-loop checkout list in the sweep | **Not addressed, declared residual.** `run_ownership.rs:114` (`let checkouts = worktree::list(...)`) is still the snapshot used at `:130`. |
| **pi C2/C3, agy 5:** no test pins the emit/close order or the sweep re-read | **Still true, and now worse for the order:** no test pins *either* order — the new test injects the event by hand (`verb_line.rs:316-336`), so moving `emit_question_answered` back in front of the close still passes. `run_ownership.rs:145-158` still has no test. |
| **codex: #554 "closed on a successful append"** | **Reopened as a bounded race.** See CONFIRMED 1. |

---

## CONFIRMED

### 1. [moderate] #554 went from a structural guarantee to a 1-second guess over a window that contains three directory fsyncs

`crates/devflow-cli/src/verb_line.rs:123-137`
```rust
    // #554: a question's server removes its claim before it records
    // `question_answered`, so a check in that gap is repeated within a short bound
    // before it reads as no waiter.
    let deadline = std::time::Instant::now() + PICKUP_RECHECK_BOUND;
```
with `crates/devflow-cli/src/ask_server.rs:1219-1227`
```rust
    registration.finish();
    if !keeps_gate_open(result)
        && let Err(error) = Gates::close_if_current(root, phase, stage, &gate_id)
    ...
        Ok(answer) => { emit_question_answered(args, &gate_id, answer); true }
```

**Failure scenario.** The uncovered window is exactly `[registration.finish(), event appended]`. While it is open, all three probes are false: the registration is finished, the claim is gone, and the event does not exist yet. That window is not "a gap between two lines" — it is the *whole* close: `close_stage_locked` first runs `set_aside_stage_answers` → `remove_claimed_pair`, which removes the answer and then the claim with `durable::remove_durably` (`gates.rs:1376,1379`; each fsyncs its directory, `durable.rs:191-196`), then removes the gate file `durably` (`gates.rs:1245-1246`), then scans and removes temps and abandoned waiters (`gates.rs:1251-1259`), all under the phase gate lock, and only then does `emit_question_answered` append. On a slow or loaded filesystem (NFS home, overlayfs under load, a spun-down disk) three or more directory fsyncs plus a directory scan routinely exceed 1 s. When that happens `gate answer` prints ``no registered waiter will act on it: run `devflow resume --phase N` … or `devflow discard --phase N` `` and exits 1 **for an answer the ask server consumed** — the original #554 symptom, with advice to resume or discard a run whose question was answered. The same outcome is *deterministic* whenever the append fails, because `emit_question_answered` uses `events::emit`, which only warns (`devflow-core/src/events.rs:54-77`). The round-2/3 code had no such window: the event existed before the claim went.

**Fix shape.** Keep the close order, but keep pickup evidence alive across it: leave the claim in place until after the append (remove it from `close_gate`, not from `close_stage_locked`), or write a small `gate_pickup`/receipt file before the close and have `pickup_after_write` accept it; and use `events::try_emit` so a failed record is refused rather than silently losing the only evidence. At minimum make the bound proportional to a measured close, not a constant that is smaller than the close's own fsync chain.

### 2. [minor] The new "recovery verb is named" assertion cannot fail on the regression it targets

`crates/devflow-cli/tests/cleanup_rules_e2e.rs:819-821`
```rust
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("devflow discard --phase 103"),
        "the kept run state does not name its recovery verb:\n{}",
```
**Failure scenario.** The pre-delta message was "… its branch was not deleted; run `devflow cleanup` again once it can be, or `devflow discard --phase 103`" — it already contains `devflow discard --phase 103`. Restoring that exact string keeps this assertion green, and the recovery block at `:825-843` runs `case.discard(&[])` unconditionally and never inspects the message, so it is green too. Revert the message, or re-add the false `devflow cleanup` retry, and the whole test still passes; `OPERATIONS.md:60` is prose with no test. The round-3 finding is therefore recorded as fixed but unguarded — the same class of gap (`agy 5.3`) that let the defect ship.

**Fix shape.** Assert the negative as well — `!stderr.contains("cleanup` again")` / `!stderr.contains("run `devflow cleanup`")` — and pin `discard` as the *sole* named verb, e.g. assert the state line matches `keeping run state … ; run `devflow discard --phase 103` once the branch can be deleted` exactly.

### 3. [minor] The re-check multiplies a full read of the never-rotated project-wide event log by ~21 and re-prints the waiter-probe warning ~21 times

`crates/devflow-cli/src/verb_line.rs:126-137`
```rust
    let deadline = std::time::Instant::now() + PICKUP_RECHECK_BOUND;
    loop {
        if taken() { return Pickup::Live; }
        if std::time::Instant::now() >= deadline { return Pickup::NoWaiter; }
        std::thread::sleep(PICKUP_RECHECK_TICK);
```
where `taken()` calls `resolved()` (`:143-151`), which does `std::fs::read(events::events_path(project_root))` — the whole file — and `waiter_is_live` (`commands.rs:6010-6019`), which `eprintln!`s a warning on every probe error.

**Failure scenario.** `.devflow/events.jsonl` is append-only and never rotated (`OPERATIONS.md:47,151,198`), so it grows for the life of the project. With a 50 ms tick and a 1 s bound, one NoWaiter answer now reads and JSON-parses the entire log ~21 times where the previous code read it once (and `gate_answer` already holds a `LogCursor` from before the answer, `commands.rs:5561`, which is discarded). On a phase with a large log the "fast fail" path becomes 1 s plus ~21 full scans. Separately, a phase whose registration cannot be probed now prints the same `warning: could not probe the waiter registration …` up to 21 times instead of once, on a line the docs treat as a single diagnostic. The two existing NoWaiter unit tests (`verb_line.rs:360-390`) each block a real second as a result.

**Fix shape.** Re-probe only the cheap facts in the loop (registration file, claim file) and read the log once per tick from the pre-answer cursor, or read only the log tail; print the probe warning once per call (first tick) rather than per tick.

### 4. [minor] The only test of the new re-check is a sleep-based race

`crates/devflow-cli/src/verb_line.rs:316-336`
```rust
        let writer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            events::emit(... QUESTION_ANSWERED ...);
        });
        let pickup = pickup_after_write(dir.path(), phase, Stage::Code, &gate);
```
**Failure scenario.** The test passes only if the writer thread is scheduled and has appended within 1 s of the pickup's first probe. A loaded CI box (many `cargo test` binaries, parallel test threads, page-cache pressure from other suites) can delay a 200 ms sleep well past the remaining 800 ms, producing `NoWaiter` and a spurious failure with the misleading message "landed 200 ms into the check". It also breaks on any legitimate tuning of `PICKUP_RECHECK_BOUND` below 200 ms, and it never exercises the real ordering it is documented to cover: the doc comment (`:312-314`) claims it models the server finishing its waiter and removing the claim, but the test hand-appends the event and never calls `close_gate` — so it does pin the loop, but not the close/emit order (SUSPECTED 2 / the round-3 pi C2 gap).

**Fix shape.** Make the delay a parameter (`pickup_after_write_within(root, phase, stage, gate, bound)`) and release the writer from a channel or `Barrier` the reader trips after its first miss, so the test pins "the loop re-probes" deterministically instead of pinning the scheduler; and cover the real order with an assertion that the `question_answered` line exists while the gate's claim is still on disk.

---

## SUSPECTED

### 1. [minor] An unobservable recovery-condition, and `discard` destroys the recorded base if it is acted on too early

`crates/devflow-cli/src/commands.rs:2157-2158`
```rust
                 "keeping run state {} for phase {phase}: its branch was not deleted; run \
                  `devflow discard --phase {phase}` once the branch can be deleted",
```
`discard` removes the state before it retries the branch (`commands.rs:3538-3553` then `:3566-3574`, documented at `:3516`), so running it while the branch still cannot be deleted clears `.devflow/state-NN.json` and only then prints `warning: could not remove the branch`. The delta's line is now the *only* recovery offered, and its precondition ("once the branch can be deleted") is not observable by the operator. Trigger: the ref lock is held by another process, or a branch-checked-out-elsewhere condition persists; the operator runs the named verb immediately. The e2e test avoids this by removing the lock first (`cleanup_rules_e2e.rs:827-832`), i.e. it tests the message's happy case, not its trap. Fix shape: name the recovery only after re-testing deletability, or make `discard` keep the state when the branch delete fails (mirroring the branch-kept-state-kept rule the same fix introduced for `cleanup`).

### 2. [minor] The reordered arms keep a foreign-worktree state without naming it, against the row's own promise

`crates/devflow-cli/src/commands.rs:2149-2162` + `OPERATIONS.md:60`
```rust
    // reads the run's recorded base for it. A state that records another worktree still
    // owns that one and is kept (OPS-02, 999.213).
    ...
        workflow::Existing::Loaded(_) if !state_owns_worktree => true,
```
Arm order is confirmed from source; reachability is a race. Pre-delta, `_ if !branch_removed` fired first and printed "keeping run state …", so the kept state matched `OPERATIONS.md:60`'s "the branch and the run state are both kept **and named**". Now, when the state reloaded under the holder (`commands.rs:1945-1950`) names a different worktree than the pre-holder snapshot used by `recorded_worktree_phase` (`commands.rs:1790-1796`) and `git.delete_branch` fails, the state is kept with no stderr line, while `state_removed = true` only affects the `Removed`/`PartlyRemoved` split (`:2167-2171`). Outcome and exit code unchanged; the diagnostic the contract promises is gone. I could not construct the race. Fix shape: keep an arm for `Loaded(_) if !state_owns_worktree && !branch_removed` that names the kept state and why, or soften "and named" in the row.

### 3. [minor] The new e2e rebuilds the ref-lock path instead of using the helper's return value

`crates/devflow-cli/tests/cleanup_rules_e2e.rs:827-832`
```rust
    fs::remove_file(
        case.root.join(".git/refs/heads").join(format!("{}.lock", case.branch())),
    )
    .expect("release the ref lock");
```
`hold_ref_lock` (`:773-780`) already returns the `PathBuf` and was called without binding it at `:783`. The literal `.git/refs/heads/<branch>.lock` is now constructed in two places; if the helper ever moves to `packed-refs` or a per-worktree ref layout, the release step silently targets a path that no longer exists and the test fails at `.expect(...)` for the wrong reason. Fix shape: `let lock = hold_ref_lock(&case, &case.branch());` and `fs::remove_file(&lock)`.

### 4. [minor] `.devflow/.gitignore` is still missing from the enumerated side effects

`OPERATIONS.md:60` now lists `.devflow/`, `.holder-NN` and `.state-NN.lock`, but the sweep's holder claim also runs `ensure_devflow_dir`, which writes `.devflow/.gitignore` (the same three effects agy measured). A row that now enumerates created files should not be one short. Very low impact.

### 5. [minor] A `gate answer`/`gate approve` whose answer nobody takes now blocks a full second before reporting

`crates/devflow-cli/src/verb_line.rs:126-137` (NoWaiter path). Nothing in `OPERATIONS.md:51-55,45` promises an answer-path bound — the 8 s is explicitly only the follow — so no contract is broken, and tests that assert exact gate-verb wording still pass (`gate_wedge_e2e.rs:1217-1226` tolerates both branches). It is still a user-visible 1 s stall on the failure path with no mention in the verb rows, and it means no gate verb can be assumed to return promptly when the run is wedged. Fix shape: state the re-check in the `gate answer`/`approve` rows, or bound it against the actual close rather than a constant.

---

Both sections are non-empty. All claims above are from the snapshot's source; nothing was built or run (read-only), so runtime timings and the flakiness in CONFIRMED 4 are source-derived, not measured.
