## What happens

After `model` is changed in `devflow.toml` while a recalibration run is active, `devflow status` prints no recalibration line until the next question is sent to Jev. The run is still open on disk, and changing the model back brings its count back.

## Evidence

In `derive` (`crates/devflow-core/src/recalibration.rs`), an active run for another model returns `(Inactive, Some(Due::ModelChange))`. `state_and_run_due` reports only `Due::Start`, so `status` gets an inactive state with nothing due. Found by the external review of `b4d71bd..6b162a7` (codex). Confirmed by reading the source; not reproduced with a run.

## Not established

- Whether the operator wants a line here. No decision was found that covers it.

## Fix shape

Let `state_and_run_due` also report a pending model change, and have `status` say that the run for the old model ends at the next question sent to Jev. Add a status test: an active run, then another `model`.

## Priority

P3-low. Display only; which questions Jev decides is not affected.

## Estimate

size/S: about an hour with tests. Assumes one extra status line.

## Attribution

- Introduced by: `0146804 2026-12-21 feat(55.2-06): start a recalibration run once, under the lock`.
- Author: the Phase 55.2 Code stage (agent commits under the operator's git identity).
- Missed safeguard: no status test covers an active run whose model is no longer the configured one.
