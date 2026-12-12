//! `devflow ledger`'s readable view (#501, D-16).
//!
//! The view opens with a summary line of who decided the phase's questions
//! (`5 questions: 2 by Jev, 1 by standing rule, 2 by you (1 against the
//! recommendation)`), and each question leads with its outcome by option label and
//! who chose it (`→ Stay additive (new types only) · Jev 96%, needs 92%`).
//!
//! It renders only: every fact comes from the [`Ledger`] fold and the event log, and
//! `ledger --json` is untouched. Agent-written text (a question, a label, a text
//! answer) passes [`render_gate_context`] before it is printed.

use crate::pipeline_outcomes::render_gate_context;
use devflow_core::history::{self, AttemptTimeline, Ledger, LedgerEntry};
use devflow_core::question::{AnswererKind, answerer_kind};
use serde_json::Value;
use std::collections::HashMap;

/// How many characters of a text answer the outcome line keeps.
const TEXT_ANSWER_CHARS: usize = 100;

/// Who settled a question; the summary counts by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Settled {
    /// Auto-answer (Jev) decided it.
    Jev,
    /// An operator-written standing answer decided it.
    StandingRule,
    /// The operator answered it.
    You,
    /// An agent answered it for the operator.
    Agent,
    /// It was answered by a name DevFlow does not class as any of the above.
    Other,
    /// Nobody has answered it yet.
    Waiting,
    /// It ended without an answer.
    Closed,
}

/// A ledger entry with who settled it.
struct Item<'a> {
    entry: &'a LedgerEntry,
    settled: Settled,
}

/// Every entry of `ledger` in its order (decided, standing, audited, escalated), with
/// who settled it.
fn items(ledger: &Ledger) -> Vec<Item<'_>> {
    let mut items = Vec::new();
    items.extend(ledger.decided.iter().map(|entry| Item {
        entry,
        settled: Settled::Jev,
    }));
    items.extend(ledger.standing.iter().map(|entry| Item {
        entry,
        settled: Settled::StandingRule,
    }));
    for entry in ledger.audited.iter().chain(&ledger.escalated) {
        items.push(Item {
            entry,
            settled: sent_to_you(entry),
        });
    }
    items
}

/// Who settled a question auto-answer sent to the operator.
fn sent_to_you(entry: &LedgerEntry) -> Settled {
    match (&entry.answer, &entry.closed) {
        (Some(_), _) => match answerer_kind(entry.answered_by.as_deref().unwrap_or_default()) {
            AnswererKind::Operator => Settled::You,
            AnswererKind::Agent => Settled::Agent,
            _ => Settled::Other,
        },
        (None, Some(_)) => Settled::Closed,
        (None, None) => Settled::Waiting,
    }
}

/// `text` terminal-safe on one line, cut to `max` characters with `…`.
fn safe(text: &str, max: usize) -> String {
    let clean = render_gate_context(text.trim(), usize::MAX);
    if clean.chars().count() <= max {
        return clean;
    }
    let head: String = clean.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", head.trim_end())
}

/// The label of option `id` among the entry's recorded options; the id itself when
/// the question does not list it.
fn label(entry: &LedgerEntry, id: &str) -> String {
    entry
        .options
        .as_ref()
        .and_then(Value::as_array)
        .and_then(|options| {
            options
                .iter()
                .find(|option| option.get("id").and_then(Value::as_str) == Some(id))
        })
        .and_then(|option| option.get("label").and_then(Value::as_str))
        .map_or_else(|| safe(id, usize::MAX), |text| safe(text, usize::MAX))
}

/// An answer value as shown: an option by its label, a text answer quoted.
fn answer_shown(entry: &LedgerEntry, answer: &Value) -> String {
    if let Some(id) = answer.get("option_id").and_then(Value::as_str) {
        return label(entry, id);
    }
    if let Some(text) = answer.get("text").and_then(Value::as_str) {
        return format!("\"{}\"", safe(text, TEXT_ANSWER_CHARS));
    }
    "an answer DevFlow cannot read".to_string()
}

/// A share as a whole percent: `0.96` → `96%`.
fn percent(share: f64) -> String {
    format!("{:.0}%", share * 100.0)
}

/// A number field of the entry's `auto_answer` object.
fn scored(entry: &LedgerEntry, key: &str) -> Option<f64> {
    entry.auto_answer.as_ref()?.get(key)?.as_f64()
}

/// Who settled the item, in plain words: `Jev 96%, needs 92%`, `standing rule
/// research-first`, `you`, `agent claude`.
fn who(item: &Item<'_>) -> String {
    let entry = item.entry;
    let by = entry.answered_by.as_deref().unwrap_or_default();
    match item.settled {
        Settled::Jev => match (scored(entry, "top_probability"), scored(entry, "threshold")) {
            (Some(top), Some(needs)) => format!("Jev {}, needs {}", percent(top), percent(needs)),
            (Some(top), None) => format!("Jev {}", percent(top)),
            _ => "Jev".to_string(),
        },
        Settled::StandingRule => {
            let rule = by.strip_prefix("rule:").map(str::to_string).or_else(|| {
                entry
                    .standing_answer
                    .as_ref()
                    .and_then(|rule| rule.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
            rule.map_or_else(
                || "standing rule".to_string(),
                |rule| format!("standing rule {}", safe(&rule, 40)),
            )
        }
        Settled::You => "you".to_string(),
        Settled::Agent => format!("agent {}", safe(by.trim_start_matches("agent:"), 40)),
        Settled::Other if answerer_kind(by) == AnswererKind::Unknown => {
            "answerer not recorded".to_string()
        }
        Settled::Other => safe(by, 40),
        Settled::Waiting | Settled::Closed => String::new(),
    }
}

/// The item's outcome line, without indent or flags: `→ <label> · <who>`.
fn outcome(item: &Item<'_>) -> String {
    let entry = item.entry;
    match (&entry.answer, &entry.closed) {
        (Some(answer), _) => format!("→ {} · {}", answer_shown(entry, answer), who(item)),
        (None, Some(reason)) => format!("→ no answer: closed ({})", safe(reason, 60)),
        (None, None) => "→ not answered yet".to_string(),
    }
}

/// Whether the operator's answer is an option other than the recommended one. A
/// question with no recommendation, or a text answer, is never against it.
fn against_recommendation(item: &Item<'_>) -> bool {
    let entry = item.entry;
    let chosen = entry
        .answer
        .as_ref()
        .and_then(|answer| answer.get("option_id"))
        .and_then(Value::as_str);
    item.settled == Settled::You
        && matches!((chosen, entry.recommended.as_deref()), (Some(chosen), Some(recommended)) if chosen != recommended)
}

/// `5 questions: 2 by Jev, 1 by standing rule, 2 by you (1 against the
/// recommendation)`; a count of none is left out.
fn summary(items: &[Item<'_>]) -> String {
    let count = |settled: Settled| items.iter().filter(|item| item.settled == settled).count();
    let against = items
        .iter()
        .filter(|item| against_recommendation(item))
        .count();
    let mut parts = Vec::new();
    for (settled, words) in [
        (Settled::Jev, "by Jev"),
        (Settled::StandingRule, "by standing rule"),
        (Settled::You, "by you"),
        (Settled::Agent, "by an agent"),
        (Settled::Other, "by another answerer"),
        (Settled::Waiting, "waiting for you"),
        (Settled::Closed, "closed without an answer"),
    ] {
        let n = count(settled);
        if n == 0 {
            continue;
        }
        let mut part = format!("{n} {words}");
        if settled == Settled::You && against > 0 {
            part.push_str(&format!(" ({against} against the recommendation)"));
        }
        parts.push(part);
    }
    let plural = if items.len() == 1 { "" } else { "s" };
    format!("{} question{plural}: {}", items.len(), parts.join(", "))
}

/// The time each question was first answered or closed, by question id.
pub(crate) fn answer_times(_timeline: &AttemptTimeline) -> HashMap<String, u64> {
    HashMap::new()
}

/// The ledger as printed lines: the title, the summary line, then the ledger's own
/// sections with each entry's outcome line under its header. With no question the
/// lines are the ledger's own rendering.
pub(crate) fn render_ledger(
    ledger: &Ledger,
    _answered_at: &HashMap<String, u64>,
    _tz_offset_secs: i32,
    _colour: bool,
) -> Vec<String> {
    let today: Vec<String> = history::render_ledger(ledger)
        .lines()
        .map(String::from)
        .collect();
    let items = items(ledger);
    if items.is_empty() {
        return today;
    }
    let mut lines = Vec::new();
    let mut next = items.iter();
    for (number, line) in today.into_iter().enumerate() {
        let header = line.starts_with("  ") && !line.starts_with("   ") && line != "  none";
        lines.push(line);
        if number == 0 {
            lines.push(summary(&items));
        }
        if header && let Some(item) = next.next() {
            lines.push(format!("    {}", outcome(item)));
        }
    }
    lines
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

    /// #501 item 3: a Jev decision within 2 points at or above its threshold is
    /// flagged on its own outcome line; one 3 points above is not.
    #[test]
    fn a_near_threshold_jev_call_is_flagged() {
        let mut events = five_questions();
        events.extend(jev_decided(
            T + 500,
            "q-warm",
            "Keep the cache warm?",
            options(("warm", "Keep it warm"), ("cold", "Let it go cold")),
            "warm",
            0.95,
            0.92,
        ));
        let lines = view(&events);
        assert_eq!(
            outcome_of(&lines, "If an agent writes nothing"),
            "→ Leave #378 open for that agent · Jev 92%, needs 92%   ⚑ at the threshold",
            "{}",
            lines.join("\n")
        );
        assert_eq!(
            outcome_of(&lines, "Keep the cache warm?"),
            "→ Keep it warm · Jev 95%, needs 92%",
            "{}",
            lines.join("\n")
        );
    }

    /// #501 item 3: an operator answer against the recommendation is flagged on the
    /// entry itself, naming the recommended option; one that follows it is not.
    #[test]
    fn an_answer_against_the_recommendation_is_flagged() {
        let lines = view(&five_questions());
        assert_eq!(
            outcome_of(&lines, "How should OpenCode and Hermes be handled?"),
            "→ Narrow the goal to Codex and pi · you   ⚑ against the recommendation (Add OpenCode and Hermes)",
            "{}",
            lines.join("\n")
        );
        assert_eq!(
            outcome_of(&lines, "Fix the review warnings now?"),
            "→ Fix #507 and #508 now · you",
            "{}",
            lines.join("\n")
        );
    }

    /// #501 item 4: an escalation reason prints once, in plain words, never as its code.
    #[test]
    fn an_escalation_reason_prints_once_in_plain_words() {
        let lines = view(&five_questions());
        let text = lines.join("\n");
        let plain = "Jev was unsure: 91% for Add OpenCode and Hermes, needs 92%";
        assert_eq!(
            lines.iter().filter(|line| line.trim() == plain).count(),
            1,
            "{text}"
        );
        assert_eq!(text.matches("Jev was unsure").count(), 1, "{text}");
        assert!(!text.contains("top_probability_below_threshold"), "{text}");
        assert!(!text.contains("calibrated_escalate_all"), "{text}");
    }

    /// #501 item 5 and 6: no empty section, no passing pre-check, no uniform
    /// `(plan, decision)`, every id at the end with a ready override command, and the
    /// times each question was asked and answered.
    #[test]
    fn empty_sections_are_omitted_and_ids_move_to_the_end() {
        let lines = view(&five_questions());
        let text = lines.join("\n");
        assert!(
            !lines
                .iter()
                .any(|line| line.starts_with("Audited") || line.trim() == "none"),
            "{text}"
        );
        assert!(!text.contains("pre-check"), "{text}");
        assert!(
            !text.contains("(plan") && !text.contains("decision)"),
            "{text}"
        );
        let ids_at = lines
            .iter()
            .position(|line| line.starts_with("ids and overrides:"))
            .unwrap_or_else(|| panic!("no ids at the end:\n{text}"));
        for id in [
            "q-additive",
            "q-leave-open",
            "q-research",
            "q-trials",
            "q-review",
        ] {
            assert!(
                !lines[..ids_at].iter().any(|line| line.contains(id)),
                "{id} before the ids:\n{text}"
            );
            assert!(
                lines[ids_at..].iter().any(|line| line.contains(id)),
                "{id} missing at the end:\n{text}"
            );
        }
        assert!(
            lines[ids_at..].iter().any(|line| line.trim()
                == "devflow ledger override 54 --question-id <id> --option <option>"),
            "{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line == "    asked Dec 8 14:00 · answered at once"),
            "{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line == "    asked Dec 8 14:05 · answered 14:36 (31 m)"),
            "{text}"
        );

        // Control: a failed pre-check shows, and with two stages each question names
        // its own.
        let mut events = five_questions();
        events.push(asked(
            T + 600,
            "code",
            "q-precheck",
            "Ship the fix now?",
            options(("ship", "Ship it"), ("hold", "Hold it")),
            json!({
                "recommended": "ship", "gate_id": "g-precheck",
                "auto_answer": {
                    "outcome": "escalated", "reason": "pre_check_below_threshold",
                    "pre_check": 0.30, "pre_check_threshold": 0.37, "model": "jev-test",
                },
            }),
        ));
        let lines = view(&events);
        let text = lines.join("\n");
        assert!(
            lines
                .iter()
                .any(|line| line.trim() == "Jev's pre-check failed: 30%, needs 37%"),
            "{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.trim() == "(code) Ship the fix now?"),
            "{text}"
        );
        assert!(
            lines.iter().any(|line| line.trim()
                == "(plan) D-20 conflicts with D-03, D-05 and D-15. How should 54.7 resolve it?"),
            "{text}"
        );
    }
}
