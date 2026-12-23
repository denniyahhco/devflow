1 PARTIAL `crates/devflow-core/src/recalibration.rs:670`  
2 RIGHT `crates/devflow-cli/src/ask_server.rs:978`  
3 RIGHT `crates/devflow-cli/src/commands.rs:4362`  
6 PARTIAL `OPERATIONS.md:392`  
9 PARTIAL `crates/devflow-core/src/recalibration.rs:145`  
11 PARTIAL `crates/devflow-core/src/recalibration.rs:467`  
12 RIGHT `crates/devflow-cli/src/ask_server.rs:1902`

[MAJOR] A real threshold edit reuses misses that D-07 says to discard `crates/devflow-core/src/recalibration.rs:145`

Record two misses at `threshold = 0.92`, edit it to `0.9200000005`, then ask again. The scratch test retained both misses and tripped the trigger. The unchanged threshold tripped as expected, and editing to `0.921` reset the count. The property test excludes every change smaller than `1e-6`, so it never exercises the `1e-9` tolerance boundary. `crates/devflow-cli/tests/recalibration_properties.rs:58`

[MAJOR] An invalid impact threshold still lets a non-default model start a run `crates/devflow-core/src/recalibration.rs:670`

Record two misses under a non-default model with all three thresholds set. Replace just the impact threshold with `impact_threshold = 7`. The parser clears the threshold and sets `impact_config_error`. Both confidence thresholds remain explicit, so the model never gets the `UnmeasuredModel` reason that the new guard checks. The scratch test reproduced `due=true` and an active run at zero answers. Removing the key entirely kept the run inactive. Restoring a valid value after the erroneous start leaves the operator in recalibration despite the new promise that a model lacking a threshold starts no run. `crates/devflow-core/src/config.rs:897`, `crates/devflow-core/src/config.rs:990`, `OPERATIONS.md:378`

[MINOR] Status can still show the old agreement table and say “Jev resumed” during a new run `crates/devflow-core/src/recalibration.rs:467`

Complete run A and record two more misses. Let status read the journal, then start run B and use `ledger override` to turn one of those misses into a pass before status reads the event log. The scratch test reproduced “Jev resumed” with A’s table. Status reported “due” before B started and “0 of 20” both before and after the override once B was on record. The output combines A’s journal with B’s newer log. The new FIFO test changes only the journal, which leaves this interleaving untested. `crates/devflow-cli/src/commands.rs:4843`, `crates/devflow-cli/src/commands.rs:26473`

[MINOR] The new model-switch wording says a score is required, but an HTTP 500 still ends the run `OPERATIONS.md:392`

Switch an active run from model A to B and return HTTP 500 on B’s first eligible ask. The existing end-to-end test passed with both a fallback and a `model_changed` record because the server records the change before calling Jev. The original behavior also remains: switch to B, ask a single-option question, then switch back to A, and A’s run can continue because the single-option ask bypasses the journal write. The new doc test checks for the sentence alone. `crates/devflow-cli/src/ask_server.rs:930`, `crates/devflow-cli/tests/recalibration_e2e.rs:469`, `crates/devflow-core/src/doc_check.rs:1172`
