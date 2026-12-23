# External code review: phase 55.2 fix delta

- Range: b4d71bd..762f733 (without .planning), challenge lens, 2026-12-23
- Lanes: codex (gpt-6.2-sol, high) and pi (deepseek-flash). Both returned; no lane dropped.
- Snapshot compared with a fresh git archive afterwards: no tracked file changed.
- Operator, 2026-12-23: approve the Validate gate; A and E are deferred to #629.

Both lanes: fixes 2, 3 and 12 are right. DeepSeek also calls 9 and 11 right; codex calls them partial. Both call 1 and 6 partial.

"Read" = confirmed by reading the source. The codex lane reports scratch-test reproductions of A, B and C; they were not repeated here.

| # | Lane (its severity) | Finding | Check | My severity |
|---|---|---|---|---|
| A | codex (MAJOR), pi (MINOR) | An invalid impact_threshold still lets a due run start: the guard at recalibration.rs:670 tests only the unmeasured_model reason. OPERATIONS.md:378 says no run starts for a model lacking a threshold | read | minor: two recorded misses are still needed, and with no impact threshold Jev decides nothing anyway. #627 left it on purpose |
| B | codex (MAJOR), pi (MINOR) | A threshold edit of 1e-9 or less counts as no change; the property test skips edits under 1e-6 | read | reject: nobody makes such an edit by hand |
| C | codex (MINOR) | status can show the old table if a run starts and an override lands between its reads of the run file and the log | read | accept: display only, self-corrects on the next status |
| D | pi (MAJOR), codex (MINOR) | A model changed and changed back with only unscored questions between does not end the run | read | already decided: this is finding 6, fixed as docs by the operator-approved note |
| E | codex (MINOR) | OPERATIONS.md:392 says "Jev scores", but the run also ends when that call to Jev fails | read | minor wording, goes with A |
