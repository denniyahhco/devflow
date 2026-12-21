//! Jev's test results, derived from the recorded answers (Phase 55.2 D-07).
//!
//! DevFlow keeps testing Jev: a share of the questions Jev would decide goes
//! to the operator, and the operator may override an answer Jev gave. This
//! module turns the event log into at most one result per question. Everything
//! here is pure over one read of the log; nothing is written.

use std::collections::HashMap;

use serde_json::Value;

use crate::auto_answer::AutoAnswerConfig;
use crate::phase_id::PhaseId;
use crate::question::{AnswererKind, answerer_kind};
use crate::{corpus, events};

/// What a question's result says about Jev.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum JevResultKind {
    /// The operator answered a test question with Jev's option.
    Pass,
    /// The operator chose another option than Jev, at a test or by override.
    Miss,
}

/// One question's result.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct JevResult {
    /// The question's phase.
    pub phase: PhaseId,
    /// The question's id.
    pub question_id: String,
    /// The place of its `question_asked` in the log the result was read from.
    pub asked_at: usize,
    /// The place of its first answer in that log, which orders the results.
    pub answered_at: usize,
    /// Whether Jev passed.
    pub kind: JevResultKind,
}

/// A question's events, each with its place in the log.
#[derive(Default)]
struct QuestionEvents<'a> {
    /// The last `question_asked`, as in the ledger.
    asked: Option<(usize, &'a Value)>,
    /// The first answer or close.
    resolution: Option<(usize, &'a Value)>,
    /// The operator's last override.
    operator_override: Option<&'a Value>,
}

/// The results in `log` for `config.model`, ordered by each question's first
/// answer. `log` is the project's event log in time order, ties in append
/// order.
///
/// The operator's effective answer, after every override, decides:
/// - a test question the operator answered passes on Jev's option and misses
///   on another;
/// - a question Jev decided misses on another option and is no result
///   otherwise, so an override back to Jev's option leaves no miss;
/// - an answer in the operator's own words is no result: Jev could not have
///   picked it.
///
/// A question of `config.exclude_label_phases` or of a discarded run gives no
/// result.
pub fn results(log: &[Value], config: &AutoAnswerConfig) -> Vec<JevResult> {
    let mut questions: HashMap<(PhaseId, &str), QuestionEvents> = HashMap::new();
    let mut discarded: Vec<(PhaseId, &str)> = Vec::new();
    for (position, event) in log.iter().enumerate() {
        let Some(phase) = PhaseId::from_json(event.get("phase")) else {
            continue;
        };
        let kind = text(event, "event");
        if kind == Some(events::RUN_DISCARDED) {
            discarded.extend(text(event, "started_at").map(|run| (phase, run)));
            continue;
        }
        let Some(qid) = text(event, "question_id") else {
            continue;
        };
        let question = questions.entry((phase, qid)).or_default();
        match kind {
            Some(events::QUESTION_ASKED) => question.asked = Some((position, event)),
            Some(events::QUESTION_ANSWERED | events::QUESTION_CLOSED) => {
                question.resolution.get_or_insert((position, event));
            }
            Some(events::QUESTION_OVERRIDDEN)
                if corpus::is_operator(event.get("overridden_by")) =>
            {
                question.operator_override = Some(event);
            }
            _ => {}
        }
    }
    let mut results: Vec<JevResult> = questions
        .into_iter()
        .filter(|((phase, _), _)| !config.exclude_label_phases.contains(phase))
        .filter_map(|((phase, qid), question)| {
            let (asked_at, asked) = question.asked?;
            let run = text(asked, "run_started_at");
            if run.is_some_and(|run| discarded.contains(&(phase, run))) {
                return None;
            }
            let (answered_at, answer) = question.resolution?;
            Some(JevResult {
                phase,
                question_id: qid.to_string(),
                asked_at,
                answered_at,
                kind: judge(asked, answer, question.operator_override, &config.model)?,
            })
        })
        .collect();
    results.sort_by_key(|result| result.answered_at);
    results
}

/// What the operator's effective answer says about `model`'s pick, `None`
/// when it is no result.
fn judge(
    asked: &Value,
    resolution: &Value,
    operator_override: Option<&Value>,
    model: &str,
) -> Option<JevResultKind> {
    let scored = events::auto_answer_object(asked)?;
    if text(scored, "model") != Some(model)
        || text(resolution, "event") != Some(events::QUESTION_ANSWERED)
    {
        return None;
    }
    let first_answerer = answerer_kind(text(resolution, "answered_by").unwrap_or_default());
    let is_test = match (text(scored, "outcome")?, first_answerer) {
        ("audit", AnswererKind::Operator) => true,
        ("decided", AnswererKind::AutoAnswer) => false,
        _ => return None,
    };
    let effective = operator_override.unwrap_or(resolution).get("answer")?;
    if text(effective, "option_id")? != text(scored, "top_option")? {
        return Some(JevResultKind::Miss);
    }
    is_test.then_some(JevResultKind::Pass)
}

/// The string `value` holds under `key`.
fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::JevResultKind::{Miss, Pass};
    use super::*;
    use crate::history::{self, test_fixtures::option_then_own_words_override};
    use serde_json::json;
    use tempfile::TempDir;

    const MODEL: &str = "jev-1.14.0";
    const OPERATOR: &str = "operator";
    const AGENT: &str = "agent:planner";
    const JEV: &str = "auto:jev";

    fn config() -> AutoAnswerConfig {
        AutoAnswerConfig::with_thresholds(Some(0.92), Some(0.37))
    }

    /// Phase 54, run `100`: Jev picked option `b` of `a`, `b`, `c`.
    fn asked(qid: &str, ts: u64, outcome: &str) -> Value {
        json!({
            "v": 1, "ts": ts, "phase": 54, "event": events::QUESTION_ASKED,
            "stage": "plan", "question_id": qid, "kind": "decision",
            "question": "Pick a budget",
            "options": [
                {"id": "a", "label": "Thirty seconds"},
                {"id": "b", "label": "Sixty seconds"},
                {"id": "c", "label": "Ninety seconds"},
            ],
            "context": null, "recommended": "a", "run_started_at": "100",
            "auto_answer": {
                "outcome": outcome, "pre_check": 0.9, "top_option": "b",
                "top_probability": 0.97, "threshold": 0.92,
                "pre_check_threshold": 0.37, "impact_threshold": 0.5,
                "model": MODEL,
            },
        })
    }

    fn option(id: &str) -> Value {
        json!({ "option_id": id })
    }

    fn own_words() -> Value {
        json!({ "text": "Forty-five seconds" })
    }

    fn answered(qid: &str, ts: u64, answer: Value, by: &str) -> Value {
        json!({
            "v": 1, "ts": ts, "phase": 54, "event": events::QUESTION_ANSWERED,
            "stage": "plan", "question_id": qid, "answer": answer, "answered_by": by,
        })
    }

    fn overridden(qid: &str, ts: u64, answer: Value, by: &str) -> Value {
        json!({
            "v": 1, "ts": ts, "phase": 54, "event": events::QUESTION_OVERRIDDEN,
            "question_id": qid, "override_id": format!("o-{qid}-{ts}"),
            "answer": answer, "overridden_by": by, "run_started_at": "100",
        })
    }

    fn closed(qid: &str, ts: u64) -> Value {
        json!({
            "v": 1, "ts": ts, "phase": 54, "event": events::QUESTION_CLOSED,
            "question_id": qid, "reason": "timed_out",
        })
    }

    fn discarded(phase: u32, started_at: &str) -> Value {
        json!({
            "v": 1, "ts": 90, "phase": phase, "event": events::RUN_DISCARDED,
            "started_at": started_at,
        })
    }

    /// A project whose event log holds these lines, in this append order.
    fn project(lines: &[Value]) -> TempDir {
        let dir = TempDir::new().unwrap();
        let path = events::events_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(path, text).unwrap();
        dir
    }

    /// The log as the strict reader returns it: by time, ties in append order.
    fn read(lines: &[Value]) -> Vec<Value> {
        let (log, unreadable) = corpus::read_events_strict(project(lines).path()).unwrap();
        assert!(unreadable.is_empty(), "{unreadable:?}");
        log
    }

    /// The results as `(question id, kind)`.
    fn fold(lines: &[Value], config: &AutoAnswerConfig) -> Vec<(String, JevResultKind)> {
        results(&read(lines), config)
            .into_iter()
            .map(|result| (result.question_id, result.kind))
            .collect()
    }

    /// The one question's result, or `None`.
    fn single(lines: &[Value]) -> Option<JevResultKind> {
        let results = fold(lines, &config());
        assert!(results.len() <= 1, "one result per question: {results:?}");
        results.first().map(|(_, kind)| *kind)
    }

    #[test]
    fn a_result_follows_the_first_answer_and_effective_jev_override() {
        let by_op = |ts, answer| answered("q", ts, answer, OPERATOR);
        let over = |ts, answer| overridden("q", ts, answer, OPERATOR);

        let tests = [
            ("the pick", vec![by_op(2, option("b"))], Some(Pass)),
            ("another option", vec![by_op(2, option("a"))], Some(Miss)),
            ("own words", vec![by_op(2, own_words())], None),
            (
                "a miss overridden to the pick",
                vec![by_op(2, option("a")), over(3, option("b"))],
                Some(Pass),
            ),
            (
                "a pass overridden twice, last to another option",
                vec![
                    by_op(2, option("b")),
                    over(3, own_words()),
                    over(4, option("c")),
                ],
                Some(Miss),
            ),
            (
                "a second answer event",
                vec![by_op(2, option("a")), by_op(3, option("b"))],
                Some(Miss),
            ),
            (
                "an agent's answer",
                vec![answered("q", 2, option("a"), AGENT)],
                None,
            ),
            (
                "an agent's answer the operator overrode",
                vec![answered("q", 2, option("b"), AGENT), over(3, option("a"))],
                None,
            ),
            (
                "a standing answer",
                vec![answered("q", 2, option("a"), "rule:budget")],
                None,
            ),
            (
                "an unknown answerer",
                vec![answered("q", 2, option("a"), "unknown")],
                None,
            ),
            (
                "closed before the answer",
                vec![closed("q", 2), by_op(3, option("a"))],
                None,
            ),
            ("no answer", vec![], None),
        ];
        for (name, events, expected) in tests {
            let lines = [vec![asked("q", 1, "audit")], events].concat();
            assert_eq!(single(&lines), expected, "a test: {name}");
            // The ledger scores the same test the same way.
            let ledger = history::ledger(project(&lines).path(), PhaseId::new(54));
            assert_eq!(
                ledger.audited[0].jev_agreed,
                expected.map(|kind| kind == Pass),
                "the ledger of a test: {name}"
            );
        }

        let by_jev = answered("q", 2, option("b"), JEV);
        let decisions = [
            ("not overridden", vec![], None),
            ("another option", vec![over(3, option("a"))], Some(Miss)),
            (
                "to A, then to B, then restored",
                vec![
                    over(3, option("a")),
                    over(4, option("c")),
                    over(5, option("b")),
                ],
                None,
            ),
            (
                "to an option, then own words",
                vec![over(3, option("a")), over(4, own_words())],
                None,
            ),
            (
                "by an agent",
                vec![overridden("q", 3, option("a"), AGENT)],
                None,
            ),
        ];
        for (name, overrides, expected) in decisions {
            let lines = [vec![asked("q", 1, "decided"), by_jev.clone()], overrides].concat();
            assert_eq!(
                single(&lines),
                expected,
                "a Jev decision overridden: {name}"
            );
        }

        // An override of an answer Jev did not give is no result.
        for outcome in ["escalated", "fallback"] {
            let lines = [
                asked("q", 1, outcome),
                by_op(2, option("b")),
                over(3, option("a")),
            ];
            assert_eq!(single(&lines), None, "{outcome}");
        }
        let lines = [
            asked("q", 1, "decided"),
            by_op(2, option("b")),
            over(3, option("a")),
        ];
        assert_eq!(single(&lines), None, "decided, answered by the operator");

        // A second ask of the question sets its outcome.
        let lines = [
            asked("q", 1, "audit"),
            asked("q", 2, "escalated"),
            by_op(3, option("a")),
        ];
        assert_eq!(single(&lines), None, "asked again");

        // The sequence the ledger does not score either (plan 02).
        let shared = option_then_own_words_override();
        assert_eq!(single(&shared[..2]), Some(Miss), "before the override");
        assert_eq!(single(&shared), None, "after it");
    }

    #[test]
    fn excluded_and_discarded_questions_give_no_result() {
        let miss = [
            asked("q", 1, "audit"),
            answered("q", 2, option("a"), OPERATOR),
        ];
        assert_eq!(single(&miss), Some(Miss), "the control");

        let mut excluding = config();
        excluding.exclude_label_phases = vec![PhaseId::new(54)];
        assert_eq!(fold(&miss, &excluding), []);

        let mut other_model = config();
        other_model.model = "jev-1.15.0".to_string();
        assert_eq!(fold(&miss, &other_model), []);

        let with = |discard| [miss.to_vec(), vec![discard]].concat();
        assert_eq!(single(&with(discarded(54, "100"))), None, "its own run");
        assert_eq!(
            single(&with(discarded(54, "99"))),
            Some(Miss),
            "another run"
        );
        assert_eq!(
            single(&with(discarded(53, "100"))),
            Some(Miss),
            "another phase"
        );
    }

    #[test]
    fn results_keep_the_order_of_the_first_answers() {
        // `late` is asked first and answered last; both answers and the
        // override share a timestamp, so append order decides.
        let lines = [
            asked("late", 1, "audit"),
            asked("early", 2, "audit"),
            answered("early", 5, option("b"), OPERATOR),
            answered("late", 5, option("b"), OPERATOR),
            overridden("early", 5, option("a"), OPERATOR),
        ];
        assert_eq!(
            fold(&lines, &config()),
            [("early".to_string(), Miss), ("late".to_string(), Pass)]
        );
    }
}
