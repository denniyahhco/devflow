//! Jev's test results and the recalibration trigger, derived from the recorded
//! answers (Phase 55.2 D-07).
//!
//! DevFlow keeps testing Jev: a share of the questions Jev would decide goes
//! to the operator, and the operator may override an answer Jev gave. This
//! module turns the event log into at most one result per question, and says
//! when the recent ones hold too many misses. Everything here is pure over one
//! read of the log; nothing is written.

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

/// The most recent results the trigger looks at (D-07).
pub const TRIGGER_RESULTS: usize = 5;

/// The misses among them that trip it, whether or not there are
/// [`TRIGGER_RESULTS`] results yet (D-07).
pub const TRIGGER_MISSES: usize = 2;

/// The results the trigger looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TriggerWindow {
    /// At most [`TRIGGER_RESULTS`] results, oldest first.
    pub results: Vec<JevResult>,
}

impl TriggerWindow {
    /// How many of the results are misses.
    pub fn misses(&self) -> usize {
        let missed = |result: &&JevResult| result.kind == JevResultKind::Miss;
        self.results.iter().filter(missed).count()
    }

    /// Whether the misses call for a recalibration run.
    pub fn tripped(&self) -> bool {
        self.misses() >= TRIGGER_MISSES
    }
}

/// The trigger's window over `log`, ordered as for [`results`]: the last
/// [`TRIGGER_RESULTS`] results for questions asked
/// - at or after the cutover, the first ask that records an
///   `impact_threshold`, null or not;
/// - after `previous_run_end`, the place in `log` where the last
///   recalibration run ended;
/// - after the last question that recorded another option or pre-check
///   threshold for the model than `config` has now.
///
/// A question's ask decides whether it is in the window, so a late answer to
/// an old question stays out. A threshold changed and changed back between two
/// questions leaves no trace in the log and does not restart the window.
pub fn trigger_window(
    log: &[Value],
    config: &AutoAnswerConfig,
    previous_run_end: Option<usize>,
) -> TriggerWindow {
    let start = window_start(log, config, previous_run_end);
    let mut results = results(log, config);
    results.retain(|result| start.is_some_and(|start| result.asked_at >= start));
    let older = results.len().saturating_sub(TRIGGER_RESULTS);
    results.drain(..older);
    TriggerWindow { results }
}

/// The first place in `log` whose question may count, `None` before the
/// cutover.
fn window_start(
    log: &[Value],
    config: &AutoAnswerConfig,
    previous_run_end: Option<usize>,
) -> Option<usize> {
    let asks = || {
        log.iter().enumerate().filter_map(|(position, event)| {
            (text(event, "event") == Some(events::QUESTION_ASKED))
                .then(|| events::auto_answer_object(event))
                .flatten()
                .map(|scored| (position, scored))
        })
    };
    let (cutover, _) = asks().find(|(_, scored)| scored.get("impact_threshold").is_some())?;
    let threshold = |scored: &Value, key| scored.get(key).and_then(Value::as_f64);
    let last_changed = asks().rfind(|(_, scored)| {
        text(scored, "model") == Some(config.model.as_str())
            && (threshold(scored, "threshold") != config.threshold
                || threshold(scored, "pre_check_threshold") != config.pre_check_threshold)
    });
    let after = |position: usize| position + 1;
    [
        Some(cutover),
        previous_run_end.map(after),
        last_changed.map(|(position, _)| after(position)),
    ]
    .into_iter()
    .flatten()
    .max()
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
/// result, and with `config.audit_rate` 0 no test does.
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
                kind: judge(asked, answer, question.operator_override, config)?,
            })
        })
        .collect();
    results.sort_by_key(|result| result.answered_at);
    results
}

/// What the operator's effective answer says about the configured model's
/// pick, `None` when it is no result.
fn judge(
    asked: &Value,
    resolution: &Value,
    operator_override: Option<&Value>,
    config: &AutoAnswerConfig,
) -> Option<JevResultKind> {
    let scored = events::auto_answer_object(asked)?;
    if text(scored, "model") != Some(config.model.as_str())
        || text(resolution, "event") != Some(events::QUESTION_ANSWERED)
    {
        return None;
    }
    let first_answerer = answerer_kind(text(resolution, "answered_by").unwrap_or_default());
    let is_test = match (text(scored, "outcome")?, first_answerer) {
        ("audit", AnswererKind::Operator) if config.audit_rate > 0.0 => true,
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

    /// A test question, asked at `ts` and answered at once with option `id`.
    fn tested(qid: &str, ts: u64, id: &str) -> Vec<Value> {
        vec![
            asked(qid, ts, "audit"),
            answered(qid, ts, option(id), OPERATOR),
        ]
    }

    /// A test Jev missed.
    fn missed(qid: &str, ts: u64) -> Vec<Value> {
        tested(qid, ts, "a")
    }

    /// A test Jev passed.
    fn passed(qid: &str, ts: u64) -> Vec<Value> {
        tested(qid, ts, "b")
    }

    /// `lines` with `key` of every auto-answer object set to `value`.
    fn recorded(mut lines: Vec<Value>, key: &str, value: Value) -> Vec<Value> {
        for line in &mut lines {
            if let Some(object) = line.get_mut("auto_answer") {
                object[key] = value.clone();
            }
        }
        lines
    }

    /// `lines` as a binary before the impact check wrote them.
    fn unmarked(mut lines: Vec<Value>) -> Vec<Value> {
        for line in &mut lines {
            if let Some(object) = line.get_mut("auto_answer") {
                object.as_object_mut().unwrap().remove("impact_threshold");
            }
        }
        lines
    }

    /// The questions in the window, oldest first, and whether it trips.
    fn window(
        lines: &[Vec<Value>],
        config: &AutoAnswerConfig,
        previous_run_end: Option<usize>,
    ) -> (Vec<String>, bool) {
        let window = trigger_window(&read(&lines.concat()), config, previous_run_end);
        let tripped = window.tripped();
        let questions = window.results.into_iter().map(|result| result.question_id);
        (questions.collect(), tripped)
    }

    /// What [`window`] returns for these questions.
    fn shows(questions: &[&str], tripped: bool) -> (Vec<String>, bool) {
        (questions.iter().map(ToString::to_string).collect(), tripped)
    }

    #[test]
    fn two_misses_trip_in_the_current_window_only() {
        let at_defaults = config();

        // Two misses trip, with two results or with five; one does not.
        let two = [missed("q1", 1), missed("q2", 2)];
        assert_eq!(window(&two, &at_defaults, None), shows(&["q1", "q2"], true));
        assert_eq!(window(&two[..1], &at_defaults, None), shows(&["q1"], false));
        let mut five = [
            missed("q1", 1),
            passed("q2", 2),
            passed("q3", 3),
            passed("q4", 4),
            missed("q5", 5),
        ];
        let all_five = ["q1", "q2", "q3", "q4", "q5"];
        assert_eq!(window(&five, &at_defaults, None), shows(&all_five, true));
        five[4] = passed("q5", 5);
        assert_eq!(window(&five, &at_defaults, None), shows(&all_five, false));

        // A miss six results old is out of the window. Every event shares one
        // timestamp, so only append order can tell.
        let six = [
            missed("q1", 1),
            passed("q2", 1),
            passed("q3", 1),
            passed("q4", 1),
            passed("q5", 1),
            missed("q6", 1),
        ];
        assert_eq!(
            window(&six, &at_defaults, None),
            shows(&["q2", "q3", "q4", "q5", "q6"], false)
        );

        // The first ask that records an impact threshold, even null, is the
        // first that counts.
        let null = missed("q1", 3);
        let cutover = [
            unmarked(missed("old1", 1)),
            unmarked(missed("old2", 2)),
            recorded(null, "impact_threshold", Value::Null),
            missed("q2", 4),
        ];
        assert_eq!(
            window(&cutover[..3], &at_defaults, None),
            shows(&["q1"], false)
        );
        assert_eq!(
            window(&cutover, &at_defaults, None),
            shows(&["q1", "q2"], true)
        );
        assert_eq!(window(&cutover[..2], &at_defaults, None), shows(&[], false));

        // A question asked before a boundary stays out however late its
        // answer. The previous run ended at the log's third event.
        let late = [
            vec![asked("late", 1, "audit")],
            missed("q1", 2),
            missed("q2", 3),
            vec![answered("late", 4, option("a"), OPERATOR)],
        ];
        assert_eq!(
            window(&late, &at_defaults, None),
            shows(&["q1", "q2", "late"], true)
        );
        assert_eq!(window(&late, &at_defaults, Some(2)), shows(&["q2"], false));
        // The run's end is exclusive: a question asked there is not after it.
        assert_eq!(window(&late, &at_defaults, Some(3)), shows(&[], false));

        // A question sent for its impact, or scored by another model, is no
        // result, and another model's thresholds do not end the window.
        let material = recorded(
            vec![
                asked("material", 2, "escalated"),
                answered("material", 2, option("a"), OPERATOR),
            ],
            "reason",
            json!("material_impact"),
        );
        let other_model = recorded(
            recorded(missed("other", 3), "model", json!("jev-1.15.0")),
            "threshold",
            json!(0.5),
        );
        let mixed = [missed("q1", 1), material, other_model, missed("q2", 4)];
        assert_eq!(
            window(&mixed[..3], &at_defaults, None),
            shows(&["q1"], false)
        );
        assert_eq!(
            window(&mixed, &at_defaults, None),
            shows(&["q1", "q2"], true)
        );
    }

    #[test]
    fn a_threshold_change_starts_the_window_again() {
        for key in ["threshold", "pre_check_threshold"] {
            let at_defaults = config();
            let mut moved = config();
            match key {
                "threshold" => moved.threshold = Some(0.96),
                _ => moved.pre_check_threshold = Some(0.96),
            }
            let under_moved = |lines| recorded(lines, key, json!(0.96));

            // Not seen in the log yet: the edit alone ends the window.
            let before = [missed("q1", 1), missed("q2", 2)];
            assert_eq!(
                window(&before, &at_defaults, None),
                shows(&["q1", "q2"], true),
                "{key}: the control"
            );
            assert_eq!(window(&before, &moved, None), shows(&[], false), "{key}");

            // The first question under the new thresholds counts.
            let after = [
                before.concat(),
                under_moved(missed("q3", 3)),
                under_moved(missed("q4", 4)),
            ];
            assert_eq!(
                window(&after[..2], &moved, None),
                shows(&["q3"], false),
                "{key}"
            );
            assert_eq!(
                window(&after, &moved, None),
                shows(&["q3", "q4"], true),
                "{key}"
            );

            // Moved and moved back, seen by a question that is no result.
            let returned = [
                missed("q1", 1),
                under_moved(vec![asked("seen", 2, "escalated")]),
                missed("q2", 3),
            ];
            assert_eq!(
                window(&returned, &at_defaults, None),
                shows(&["q2"], false),
                "{key}: moved back"
            );

            // Thresholds that were unset are a change too.
            let unset = [
                missed("q1", 1),
                recorded(vec![asked("seen", 2, "escalated")], key, Value::Null),
                missed("q2", 3),
            ];
            assert_eq!(
                window(&unset, &at_defaults, None),
                shows(&["q2"], false),
                "{key}: unset"
            );
        }
    }

    #[test]
    fn an_audit_rate_of_zero_counts_override_misses_only() {
        let reversed = |qid: &str, ts| {
            vec![
                asked(qid, ts, "decided"),
                answered(qid, ts, option("b"), JEV),
                overridden(qid, ts, option("a"), OPERATOR),
            ]
        };
        let lines = [missed("test", 1), reversed("q1", 2), reversed("q2", 3)];
        let mut no_tests = config();
        no_tests.audit_rate = 0.0;
        assert_eq!(
            window(&lines[..2], &config(), None),
            shows(&["test", "q1"], true),
            "the control"
        );
        assert_eq!(window(&lines[..2], &no_tests, None), shows(&["q1"], false));
        assert_eq!(window(&lines, &no_tests, None), shows(&["q1", "q2"], true));
    }
}
