# Memory Recall (MemPalace)

_Wing: devflow · Mode: augment · Transport: mcp_

## Prior decisions
- Phase 54.4 carried forward Phase 54 D-07/D-24 (lowest threshold with >= 95% agreement on >= 20 answered questions; none qualifies → escalate-all), D-08 (`blocking-human` always reaches the operator), D-10 (Jev never sees the recommendation), D-13 (only operator answers are labels), D-14 (the ledger is a view over `.devflow/events.jsonl`). 55.2 drops the 95% bar and proposals; the other carried decisions still stand unless 55.2-CONTEXT.md says otherwise. — drawer_devflow_decisions_57a6f03a5e700352e4920c8c (54.4-CONTEXT.md)
- Phase 54.4 added an audit sample of would-decide questions that are escalated anyway to measure Jev's misses. That mechanism comes before 55.2's random test share. — same drawer

## Patterns
- 54.4-08 built the calibration module: `WINDOW_LABELS` (200), `TRIGGER_LABELS` (20), `CALIBRATION_FILE`/`calibration_path` (`.devflow/calibration.jsonl`), `calibration_lock_path` (`.devflow/.calibration.lock`), `with_calibration_lock`, `Window`, `InForce`, `Proposal`, `assess`, `propose`, `record_if_due`, and reads through `corpus::read_events_strict`. These are the removal and reuse targets for 55.2. — drawer_devflow_milestones_6198150d7b10e0f04082607d (54.4-08-SUMMARY.md)
- 54.4-12 added the guardrail constants `MAX_LOOSENING_STEP` (0.05), `OPTION_THRESHOLD_FLOOR` (0.90), `PRE_CHECK_THRESHOLD_FLOOR` (0.30) and `Assessment::Held`. They are probably dead once proposals are removed. Check the semver impact before removing any of these `pub` items. — drawer_devflow_milestones_fb330d0fc0bb829d94a85503
- 54.4-13 `commands.rs` has `thresholds_line`, with the sources `from default` / `from devflow.toml` / `from calibration <id>` / `(escalate all)` / `not in force (<reason>)`, and `calibration_line` in one fixed order: errors, pending proposal, since latest proposal, assess. Existing tests include `status_shows_a_pending_proposal`, `status_shows_escalate_all_that_keeps_scoring` and `status_counts_labels_toward_the_first_proposal`. Each one has to change or go when criterion 1 removes the pending-proposal line. — drawer_devflow_planning_9b53efb3224285a18a41229c, drawer_devflow_planning_f63d2737dd382e499ff288dc (54.4-13-PLAN.md), drawer_devflow_milestones_6480bf297976364e45ea86bb
- 54.8-30 `devflow ledger <phase>` prints each escalation reason once in plain words. A new `material_impact` reason, or a reason for an unavailable impact check, needs ledger wording too. — drawer_devflow_milestones_a6d048b8261900816e0e0f68 (54.8-30-SUMMARY.md)

## Surprises / gotchas
- The palace holds a **pre-redesign** 55.2-CONTEXT.md, filed 2026-12-21 12:42, with different D-numbers: impact threshold at D-13, the #545 source at D-15/D-16, and a D-10 escalate-all recompute. The committed CONTEXT.md on the branch is authoritative. Do not cite those palace D-ids. — drawer_devflow_decisions_9297aa717091909e3c27d322
- The KG has no `Jev` entity facts; only candidate decision nodes, such as "triage model is TypeSafe Jev via hosted API".
