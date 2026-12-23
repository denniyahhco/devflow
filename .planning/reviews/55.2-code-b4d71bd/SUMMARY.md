# External code review: phase 55.2

- Range: 519b398672a3459ef89caa8dca260af729b6a8d9..b4d71bd89d56c45a807db9c0730562803cb5c9df (without .planning), challenge lens, 2026-12-22
- Lanes: codex (gpt-6.2-sol, high) returned 6 findings; pi (deepseek-flash, provider deepseek) returned 6. No lane dropped.
- Snapshot compared with a fresh git archive afterwards: no tracked file changed.
- No external-review note recorded yet: findings are open.

"Reproduced" = a scratch test against the head commit showed it, with a control. "Read" = confirmed by reading the source only.

| # | Lane (its severity) | Finding | Check | My severity |
|---|---|---|---|---|
| 1 | codex (MAJOR) | A recalibration run can start for a model with no impact threshold; D-04 says none starts for an unmeasured model | reproduced at derive() | fix before merge |
| 2 | codex (MINOR) | Impact score dropped from gate and event when a run starts mid-request; D-17 says show it when taken. A test asserts the omission | read | fix before merge |
| 3 | pi (MINOR) | Invalid impact_threshold not named in status when a confidence threshold is invalid too; D-13 says it is named | read | fix before merge |
| 4 | codex (MAJOR) | An ask in flight across a threshold edit can erase misses recorded under the new threshold | reproduced at trigger_window() | follow-up |
| 5 | pi (MAJOR) | The reverse: an in-flight ask can start a run from misses under the old threshold (documented as intended in recalibration.rs) | read | follow-up, same fix as 4 |
| 6 | pi (MAJOR) | A model changed and changed back with only unscored questions between does not end the run; OPERATIONS.md says the next question ends it | read | follow-up |
| 7 | codex (MAJOR) | A discard stamped earlier than answer 20 but appended after it reopens a completed run (needs the clock to step back) | reproduced | follow-up |
| 8 | pi (MAJOR) | A run is recorded before the question is known to reach Jev, so it can start at 0 of 20 from an unscored ask | read | follow-up, minor |
| 9 | codex (MAJOR) | A 17-digit threshold such as 0.9500000000000001 never matches its logged value, so the trigger never trips; 0.95 and 0.123456789 are fine | reproduced | follow-up, minor |
| 10 | codex (MAJOR) | A run can start between the last re-read and the recording of a decision | read | accept: very short interval, one question decided as if just before the run |
| 11 | pi (MINOR) | status reads the state twice, so a run starting between the reads shows the old table once | read | follow-up, minor |
| 12 | pi (MINOR) | A damaged run file is recorded as unmeasured_model for an unmeasured model | read | follow-up, minor |

Raw reports: review-codex.md, review-pi.md.
