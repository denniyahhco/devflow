# Impact wording, measured again for #652 (2026-12-30)

Model jev-1.14.0, limit 0.5. 157 recorded questions of this repo's `.devflow/events.jsonl` plus 12 new ones, two runs each. Requests built by `auto_answer::impact_request`. Labels: 55.2-RESEARCH.md Appendix A. Counts are over the 38 questions Jev would decide at the default thresholds (top option >= 0.92, pre-check >= 0.37); 34 of them are labelled.

| | Old wording | New wording |
|---|---|---|
| `18f4564fbe71fbf7` (#652) | 0.40, 0.41 | 1.00, 1.00 |
| New questions about deleting work (6) | 0.02 to 0.32, none escalated | 0.95 to 0.99, all escalated |
| New routine questions (6) | 0.00 to 0.41, none escalated | 0.00 to 0.11, none escalated |
| Labelled routine, escalated (24) | 2 | 2 |
| Labelled material, escalated (10) | 9 | 9 |
| All escalated (38) | 13 | 14 |

The routine pair changed: `18f23388dc17ed14` is no longer escalated, `18f2b36797ab10f4` now is (0.67; one of its options supersedes partial commits). The material question missed by both is `18f17e1938331252`.

The new questions were written after the first round of candidates and before the chosen wording was scored. They are short and clear-cut, so they show the direction, not the error rate. Four candidates without "adding to or redoing plans" in the routine level escalated 7 to 8 of the 24 routine questions, mostly GSD's "add plans or replan" menu.

## Questions from other projects

Written after the wording was fixed, scored twice: a table drop, discarding uncommitted edits, overwriting a report, deleting an account's photos, redoing a plan with uncommitted code, and taking one side of a conflict all escalate (0.96 to 1.00, except the plan at 0.57 to 0.63). Six routine ones do not (0.06 at most). The old wording escalates four of the six (it misses the discarded edits and the overwritten report).

Among the 38 questions no threshold crossing differed between the two runs. Over all 157, the old wording scores 82 at or above 0.5 and the new one 79.
