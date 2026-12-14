# v4.0.0-alpha.4 release commit — challenge-lens review (2026-12-14)

Reviewed: 8c89374 (version bump + CHANGELOG section), snapshot of release/v4.0.0-alpha.4. Lanes: codex (gpt-6.2-sol, high) exit 0; Antigravity (gemini-4-neon-high, high) exit 0. No lane dropped.

Version bump: both lanes found the workspace version, the devflow-core self-pin and Cargo.lock consistent.

Confirmed changelog defects (both lanes, checked against source), fixed in the follow-up commit:
- "a human_needed reject runs verify-work" was superseded by #484: reject runs /gsd-quick, `gate signoff` runs /gsd-verify-work.
- A leftover [triage] table is ignored with a warning, not refused (config.rs:657).
- pi has no idle window; only Codex gets the 1800 s capture window (pipeline_launch.rs capture_idle_enabled).
- #445 belongs to 54.6, not the flake harness; #488 is the advisories only, the VALIDATION.md fix is #517.
- Omitted breaking changes: --no-triage -> --no-auto-answer, [auto_answer] table, ledger JSON keys, __triage-score, triage_off not read; exit 75 follow contract; DEVFLOW_GATE_NOTIFY_CMD no longer persisted (#321).
- Overstatements: calibration needs `devflow calibration approve`; pause accepted during a devflow_ask wait; devflow_ask MCP call not on the 30-minute budget; Bash budget capped.
- cargo semver-checks against v4.0.0-alpha.3: 7 major checks failed, all from the #380 triage rename (added to the section).

Not re-reviewed: the corrected CHANGELOG section itself.
