[MAJOR] A waiting ask can terminate a newer model’s recalibration run — `crates/devflow-core/src/recalibration.rs:415–417,441–456`

```rust
let locked = calibration::try_with_calibration_lock(project_root, lock_wait, || {
    record_due(project_root, config, records)
});
```

```rust
let (state, due) = derive(&journal.records, &log, config)?;
```

**Traced.** Give models A and B two misses each. Hold the calibration lock. Start an ask configured for A, switch the configuration to B, and start another ask. Release the lock and let B acquire it first.

B records its run. A then acquires the lock, reads B’s new record using its stale configuration, and appends `ModelChanged` ending B’s run. The next B ask can decide immediately because the model-change anchor excludes B’s triggering misses.

The concurrency test uses identical configurations. It cannot catch this premature termination. This violates D-08 and D-10.

[MAJOR] An impossible operator choice completes recalibration — `crates/devflow-core/src/recalibration.rs:771–778`

```rust
let matched = match text(answer, "option_id") {
    Some(option) => option == pick,
    None => {
        text(answer, "text")?;
        false
    }
};
```

**Traced.** Start with 19 valid answers. Give the twentieth scored question options `a` and `b`, with Jev picking `a`. Damage its operator answer in `events.jsonl` to `{"option_id":"nonexistent"}`.

The strict reader accepts the JSON object. The fold verifies that Jev’s pick was offered, but never verifies the operator’s option. It counts the damaged answer as a disagreement, completes the run, and permits Jev to decide the next question.

The existing test rejects an unoffered **Jev pick** and an empty answer object. Neither guards this case. D-09 and D-10 require 20 actual operator answers.

[MAJOR] A damaged model field silently cancels an active run — `crates/devflow-core/src/recalibration.rs:606–612,647–659`

```rust
Record::RunStarted { run_id, model, .. } => {
    run = Some(Run {
        id: run_id,
        model,
        model_changed_at: None,
    });
    ids.insert(run_id)
}
```

```rust
let own_model = run.model == config.model;
```

**Traced.** Take a valid active run with 19 answers and replace its journal model with `""`, leaving its anchor and run ID intact. Keep `devflow.toml` unchanged.

The journal accepts the empty string, although `config.rs:919` explicitly rejects empty model IDs. The next ask treats the damage as a legitimate model change, records the run’s end, and can auto-answer. Status never reports the damaged record.

The damaged-record test uses `model: null`, which fails deserialization. It misses the invalid string that passes deserialization and defeats D-09’s fail-safe behavior.

[MAJOR] A timed-out question can reveal Jev’s pick in the answer confirmation — `crates/devflow-cli/src/verb_line.rs:125–126,336–339`

```rust
let jev = confirmation.jev.as_ref().map(|jev| jev.pick.as_str());
```

```rust
let mut line = line(phase, confirmation, &outcome.line);
line.push_str(recalibration_clause(root, phase, confirmation, from));
```

**Traced.** Let a scored question return `pending` at its hold cap. Write an operator answer while the waiter registration remains live, then let the question expire without an agent recall. `ask_server.rs:807–815` closes the unheld question as `timed_out`.

The confirmation still prints Jev’s pick and says the answer was taken. The close check at `verb_line.rs:300` suppresses only the recalibration suffix. The question can be asked again with the operator already knowing Jev’s pick.

The existing `"closed"` case at `commands.rs:26712–26732` checks only that the confirmation omits recalibration wording. It passes despite this disclosure. That leaves the earlier D-18 fix incomplete.

VERDICT: do not finish

I read the full 14,054-line patch, commit list, earlier dispositions and phase decisions, and traced the routing, locking, damaged-state and disclosure paths against the snapshot without modifying files or running tests.
