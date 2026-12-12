//! `devflow ledger`'s readable view (#501, D-16).
//!
//! Stand-in: the text is still the ledger's own rendering, ids first and no summary.

use devflow_core::history::{self, AttemptTimeline, Ledger};
use std::collections::HashMap;

/// The time each question was first answered or closed, by question id.
pub(crate) fn answer_times(_timeline: &AttemptTimeline) -> HashMap<String, u64> {
    HashMap::new()
}

/// The ledger as printed lines.
pub(crate) fn render_ledger(
    ledger: &Ledger,
    _answered_at: &HashMap<String, u64>,
    _tz_offset_secs: i32,
    _colour: bool,
) -> Vec<String> {
    history::render_ledger(ledger)
        .lines()
        .map(String::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::phase_id::PhaseId;
    use serde_json::{Value, json};

    /// 2026-12-08 14:00 UTC; every fixture time is an offset from it.
    const T: u64 = 1_796_738_400;

    /// A `question_asked` event of phase 54 in `stage`, with `extra` merged in.
    fn asked(
        ts: u64,
        stage: &str,
        id: &str,
        question: &str,
        options: Value,
        extra: Value,
    ) -> Value {
        let mut event = json!({
            "v": 1, "ts": ts, "phase": 54, "event": "question_asked", "stage": stage,
            "question_id": id, "kind": "decision", "question": question,
            "options": options, "run_started_at": "100",
        });
        if let (Some(fields), Some(more)) = (event.as_object_mut(), extra.as_object()) {
            for (key, value) in more {
                fields.insert(key.clone(), value.clone());
            }
        }
        event
    }

    /// A `question_answered` event choosing `option` by `by` under `policy`.
    fn answered(ts: u64, id: &str, option: &str, by: &str, policy: &str) -> Value {
        json!({
            "v": 1, "ts": ts, "phase": 54, "event": "question_answered", "stage": "plan",
            "question_id": id, "answer": {"option_id": option},
            "answered_by": by, "policy": policy,
        })
    }

    /// Two options `(id, label)`.
    fn options(first: (&str, &str), second: (&str, &str)) -> Value {
        json!([
            {"id": first.0, "label": first.1},
            {"id": second.0, "label": second.1},
        ])
    }

    /// An `auto_answer` object: `outcome` with `reason`, Jev's `top` at `probability`
    /// against `threshold`, a passing pre-check.
    fn scored(
        outcome: &str,
        reason: Option<&str>,
        top: &str,
        probability: f64,
        threshold: Option<f64>,
    ) -> Value {
        let mut scored = json!({
            "outcome": outcome, "pre_check": 0.78, "top_option": top,
            "top_probability": probability, "threshold": threshold,
            "pre_check_threshold": 0.37, "model": "jev-test",
        });
        if let Some(reason) = reason {
            scored["reason"] = json!(reason);
        }
        scored
    }

    /// A question Jev decided for `top` at `probability` against `threshold`, asked at
    /// `ts` and answered at once.
    fn jev_decided(
        ts: u64,
        id: &str,
        question: &str,
        opts: Value,
        top: &str,
        probability: f64,
        threshold: f64,
    ) -> [Value; 2] {
        [
            asked(
                ts,
                "plan",
                id,
                question,
                opts,
                json!({
                    "recommended": top,
                    "auto_answer": scored("decided", None, top, probability, Some(threshold)),
                }),
            ),
            answered(ts, id, top, "auto:jev", "auto_answer"),
        ]
    }

    /// Five questions: two Jev decided (96% and 92%, each needing 92%), one a standing
    /// rule answered, and two the operator answered at a gate, one of them against
    /// the recommendation after Jev was unsure (91% for the recommended option,
    /// needing 92%).
    fn five_questions() -> Vec<Value> {
        let mut events = Vec::new();
        events.extend(jev_decided(
            T,
            "q-additive",
            "D-20 conflicts with D-03, D-05 and D-15. How should 54.7 resolve it?",
            options(
                ("stay_additive", "Stay additive (new types only)"),
                ("go_breaking", "Accept a breaking devflow-core change"),
            ),
            "stay_additive",
            0.96,
            0.92,
        ));
        events.extend(jev_decided(
            T + 100,
            "q-leave-open",
            "If an agent writes nothing and a hung tool call never ends, what then?",
            options(
                ("b1_wallclock", "Wall-clock stage deadline"),
                ("b3_leave_open", "Leave #378 open for that agent"),
            ),
            "b3_leave_open",
            0.92,
            0.92,
        ));
        events.push(asked(
            T + 200,
            "plan",
            "q-research",
            "Research before planning?",
            options(("research", "Research first"), ("skip", "Skip research")),
            json!({
                "recommended": "research",
                "standing_answer": {"name": "research-first", "option_id": "research"},
            }),
        ));
        events.push(answered(
            T + 200,
            "q-research",
            "research",
            "rule:research-first",
            "standing_answer",
        ));
        events.push(asked(T + 300, "plan", "q-trials", "How should OpenCode and Hermes be handled?",
            options(("a1_add_trials", "Add OpenCode and Hermes"), ("a2_narrow_goal", "Narrow the goal to Codex and pi")),
            json!({
                "recommended": "a1_add_trials", "gate_id": "g-trials",
                "auto_answer": scored("escalated", Some("top_probability_below_threshold"), "a1_add_trials", 0.91, Some(0.92)),
            })));
        events.push(answered(
            T + 300 + 31 * 60,
            "q-trials",
            "a2_narrow_goal",
            "op",
            "operator_via_gate",
        ));
        events.push(asked(T + 400, "plan", "q-review", "Fix the review warnings now?",
            options(("as_is", "Verify as is"), ("fix_two", "Fix #507 and #508 now")),
            json!({
                "recommended": "fix_two", "gate_id": "g-review",
                "auto_answer": scored("escalated", Some("calibrated_escalate_all"), "fix_two", 0.84, None),
            })));
        events.push(answered(
            T + 400 + 7 * 60,
            "q-review",
            "fix_two",
            "op",
            "operator_via_gate",
        ));
        events
    }

    /// The ledger view of phase 54 over `events`, at UTC, without colour.
    fn view(events: &[Value]) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let path = devflow_core::events::events_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text: String = events.iter().map(|event| format!("{event}\n")).collect();
        std::fs::write(&path, text).unwrap();
        let phase = PhaseId::new(54);
        let ledger = history::ledger(dir.path(), phase);
        let times = answer_times(&history::attempt_timeline(dir.path(), phase));
        render_ledger(&ledger, &times, 0, false)
    }

    /// The line after the line that holds `question`.
    fn outcome_of<'a>(lines: &'a [String], question: &str) -> &'a str {
        let at = lines
            .iter()
            .position(|line| line.contains(question))
            .unwrap_or_else(|| panic!("no line holds {question:?}:\n{}", lines.join("\n")));
        lines.get(at + 1).map_or("", |line| line.trim())
    }

    /// #501 item 1: the ledger opens with who decided what.
    #[test]
    fn the_summary_line_counts_who_decided() {
        let lines = view(&five_questions());
        assert_eq!(
            lines.first().map(String::as_str),
            Some("decision ledger for phase 54"),
            "{}",
            lines.join("\n")
        );
        assert_eq!(
            lines.get(1).map(String::as_str),
            Some(
                "5 questions: 2 by Jev, 1 by standing rule, 2 by you (1 against the recommendation)"
            ),
            "{}",
            lines.join("\n")
        );
    }

    /// #501 item 2: each entry's outcome comes first, by label, with who decided it.
    #[test]
    fn outcomes_lead_with_labels_not_ids() {
        let lines = view(&five_questions());
        let outcome = outcome_of(&lines, "D-20 conflicts with D-03");
        assert_eq!(
            outcome,
            "→ Stay additive (new types only) · Jev 96%, needs 92%",
            "{}",
            lines.join("\n")
        );
        assert!(!outcome.contains("stay_additive"), "{outcome}");
    }
}
