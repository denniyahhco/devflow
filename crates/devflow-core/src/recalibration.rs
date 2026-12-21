//! Jev's test results, derived from the recorded answers (Phase 55.2 D-07).
//!
//! DevFlow keeps testing Jev: a share of the questions Jev would decide goes
//! to the operator, and the operator may override an answer Jev gave. This
//! module turns the event log into at most one result per question. Everything
//! here is pure over one read of the log; nothing is written.

use serde_json::Value;

use crate::auto_answer::AutoAnswerConfig;
use crate::phase_id::PhaseId;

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

/// The results in `log` for `config.model`, ordered by each question's first
/// answer. `log` is the project's event log in time order, ties in append
/// order.
pub fn results(_log: &[Value], _config: &AutoAnswerConfig) -> Vec<JevResult> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::JevResultKind::{Miss, Pass};
    use super::*;
    use crate::history::{self, test_fixtures::option_then_own_words_override};
    use crate::{corpus, events};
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
