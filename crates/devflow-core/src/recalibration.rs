//! Jev's test results, the recalibration trigger and the run it starts,
//! derived from the recorded answers (Phase 55.2 D-07 to D-10).
//!
//! DevFlow keeps testing Jev: a share of the questions Jev would decide goes
//! to the operator, and the operator may override an answer Jev gave. This
//! module turns the event log into at most one result per question, and says
//! when the recent ones hold too many misses. Jev then only scores until the
//! operator has answered [`RUN_ANSWERS`] questions. How far a run has got is
//! derived from the log on every read, never stored.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auto_answer::{AutoAnswerConfig, EscalateReason};
use crate::phase_id::PhaseId;
use crate::question::{self, AnswererKind, answerer_kind};
use crate::{calibration, corpus, durable, events, workflow};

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
///   threshold for the model than `config` has now. One that lacks either
///   threshold and that Jev did not score is no such question: an error in
///   `devflow.toml` clears a threshold without anyone having changed it.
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
    let number = |scored: &Value, key| scored.get(key).and_then(Value::as_f64);
    let last_changed = asks().rfind(|(_, scored)| {
        let option = number(scored, "threshold");
        let pre_check = number(scored, "pre_check_threshold");
        let unscored = number(scored, "pre_check").is_none();
        let says_nothing = unscored && (option.is_none() || pre_check.is_none());
        text(scored, "model") == Some(config.model.as_str())
            && !says_nothing
            && !(same_threshold(option, config.threshold)
                && same_threshold(pre_check, config.pre_check_threshold))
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

/// How far apart a threshold in the log and the configured one may be and still be the
/// same: a number read back from JSON may differ in its last bits from the one written.
const THRESHOLD_TOLERANCE: f64 = 1e-9;

/// Whether two thresholds are the same: both unset, or within [`THRESHOLD_TOLERANCE`].
fn same_threshold(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= THRESHOLD_TOLERANCE,
        (a, b) => a == b,
    }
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

/// The recalibration runs' file name under `.devflow/`.
pub const RECALIBRATION_FILE: &str = "recalibration.jsonl";

/// The recalibration runs: `.devflow/recalibration.jsonl`.
pub fn recalibration_path(project_root: &Path) -> PathBuf {
    workflow::devflow_dir(project_root).join(RECALIBRATION_FILE)
}

/// The key of a question's auto-answer object that names the recalibration
/// run the question belongs to.
pub const RECALIBRATION_RUN_ID_KEY: &str = "recalibration_run_id";

/// Mark a question's auto-answer object as belonging to the run `run_id`.
pub fn bind_to_run(auto_answer: &mut Value, run_id: &str) {
    if let Value::Object(fields) = auto_answer {
        fields.insert(RECALIBRATION_RUN_ID_KEY.into(), run_id.into());
    }
}

/// The run a question's auto-answer object belongs to, if any.
pub fn bound_run_id(auto_answer: &Value) -> Option<&str> {
    text(auto_answer, RECALIBRATION_RUN_ID_KEY)
}

/// The operator's answers that complete a run (D-09).
pub const RUN_ANSWERS: usize = 20;

/// Where recalibration stands for the configured model.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum RecalibrationState {
    /// No run is active, and none to show has completed.
    Inactive,
    /// Jev only scores.
    Active(ActiveRun),
    /// The last run has its answers and Jev decides again. It stays the
    /// state until another run starts.
    Complete(CompletedRun),
    /// The state could not be read or recorded, so Jev may only score. Holds
    /// why, in words fit for `devflow status`.
    Unavailable(String),
}

/// A run that still needs answers.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ActiveRun {
    /// The run's id, for [`bind_to_run`].
    pub run_id: String,
    /// The answers it has, of [`RUN_ANSWERS`].
    pub answered: usize,
}

/// A run that has its [`RUN_ANSWERS`] answers.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CompletedRun {
    /// The run's id.
    pub run_id: String,
    /// The phase of the question whose answer completed it.
    pub phase: PhaseId,
    /// That question's id.
    pub question_id: String,
    /// How often the operator took Jev's option, by pre-check score.
    pub pre_check: Vec<AgreementRow>,
    /// The same by top-option probability.
    pub top_probability: Vec<AgreementRow>,
}

/// How often the operator took Jev's option among a run's answers that scored
/// at or above one level. An answer in the operator's own words did not take
/// it. A table has one row for each score that occurred, highest first.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct AgreementRow {
    /// The level.
    pub at_or_above: f64,
    /// The answers that scored at least that.
    pub answered: usize,
    /// Those of them that took Jev's option.
    pub matched: usize,
}

/// Where recalibration stands, from one read of the project's files. Nothing
/// is written; [`state_for_ask`] and [`state_for_decision`] record runs. A run
/// that is due but not on record yet is not part of it: [`state_and_run_due`]
/// tells.
pub fn state(project_root: &Path, config: &AutoAnswerConfig) -> RecalibrationState {
    state_and_run_due(project_root, config).0
}

/// [`state`] for a question Jev is about to score, after recording what the
/// question brings about: that the configured model is no longer the active
/// run's, which ends the run, or that the trigger calls for a new one.
///
/// Call it before the request to Jev, so the record stands whatever comes of
/// the request. It holds the calibration lock while it checks again and
/// writes, waiting at most `lock_wait` for it, and not at all when there is
/// nothing to record. A record that could not be written leaves the state
/// [`RecalibrationState::Unavailable`] for this question; the next one tries
/// again. With a `devflow.toml` error Jev scores nothing, so nothing is
/// recorded.
pub fn state_for_ask(
    project_root: &Path,
    config: &AutoAnswerConfig,
    lock_wait: Duration,
) -> RecalibrationState {
    state_after_recording(project_root, config, lock_wait, |_| true)
}

/// [`state_for_ask`] for a question Jev has scored and may decide: a miss since
/// the request may have tripped the trigger, and then this records the run and
/// the question counts for it.
///
/// `config` was read before the request, so its model may be an earlier one
/// than an active run's. That run goes on: only [`state_for_ask`] ends a run
/// for another model. Its thresholds and `config_error` are likewise as they
/// were at the ask: an edit made since does not stop this from starting a run.
pub fn state_for_decision(
    project_root: &Path,
    config: &AutoAnswerConfig,
    lock_wait: Duration,
) -> RecalibrationState {
    state_after_recording(project_root, config, lock_wait, |due| {
        matches!(due, Due::Start)
    })
}

/// [`state`], and whether the trigger calls for a run that no question has
/// recorded yet, so the next one Jev scores starts it, both from one read.
/// Nothing is written. No run is due when the files cannot be read, which the
/// state says, nor with a `devflow.toml` error, under which none starts.
pub fn state_and_run_due(
    project_root: &Path,
    config: &AutoAnswerConfig,
) -> (RecalibrationState, bool) {
    match read(project_root, config) {
        Ok((state, due)) => {
            let run_due = !config.config_error && matches!(due, Some(Due::Start));
            (state, run_due)
        }
        Err(reason) => (RecalibrationState::Unavailable(reason), false),
    }
}

/// The state after recording what is due, if `records` takes it.
fn state_after_recording(
    project_root: &Path,
    config: &AutoAnswerConfig,
    lock_wait: Duration,
    records: impl Fn(&Due) -> bool,
) -> RecalibrationState {
    match read(project_root, config) {
        Ok((_, Some(due))) if records(&due) && !config.config_error => {}
        Ok((state, _)) => return state,
        Err(reason) => return RecalibrationState::Unavailable(reason),
    }
    let locked = calibration::try_with_calibration_lock(project_root, lock_wait, || {
        record_due(project_root, config, records)
    });
    match locked {
        Ok(Some(Ok(state))) => state,
        Ok(Some(Err(reason))) => RecalibrationState::Unavailable(reason),
        Ok(None) => RecalibrationState::Unavailable(unrecorded("the calibration lock stayed busy")),
        Err(error) => RecalibrationState::Unavailable(unrecorded(error)),
    }
}

/// Why the state is unavailable when a run or its end could not be recorded.
fn unrecorded(why: impl std::fmt::Display) -> String {
    format!("recalibration could not be recorded ({why})")
}

/// Record what is due by the files as they are now, if `records` takes it, and
/// return the state after it. The caller holds the calibration lock. Another ask may have recorded it
/// since the caller looked, and then this one joins that run.
fn record_due(
    project_root: &Path,
    config: &AutoAnswerConfig,
    records: impl Fn(&Due) -> bool,
) -> Result<RecalibrationState, String> {
    let mut journal = read_journal(project_root)?;
    let log = read_log(project_root)?;
    let (state, due) = derive(&journal.records, &log, config)?;
    let Some(due) = due.filter(records) else {
        return Ok(state);
    };
    let after = Anchor::last(&log).ok_or("the event log holds no question")?;
    let model = config.model.clone();
    let record = match due {
        Due::Start => Record::RunStarted {
            run_id: question::new_question_id(),
            model,
            after,
        },
        Due::ModelChange { run_id } => Record::ModelChanged {
            run_id,
            model,
            after,
        },
    };
    journal.append(project_root, record).map_err(unrecorded)?;
    derive(&journal.records, &log, config).map(|(state, _)| state)
}

/// The state and what an ask has to record, from one read of the project's
/// files.
fn read(
    project_root: &Path,
    config: &AutoAnswerConfig,
) -> Result<(RecalibrationState, Option<Due>), String> {
    // The records are read first: the log read after them holds every ask they
    // refer to.
    let journal = read_journal(project_root)?;
    let log = read_log(project_root)?;
    derive(&journal.records, &log, config)
}

/// The version of the run records.
const SCHEMA_VERSION: u64 = 1;

/// One line of [`RECALIBRATION_FILE`], beside its version `v`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
enum Record {
    /// A run started.
    RunStarted {
        run_id: String,
        /// The configured model, whose scores the run counts.
        model: String,
        after: Anchor,
    },
    /// The configured model changed while the run was active, which ended it.
    ModelChanged {
        run_id: String,
        /// The model configured instead.
        model: String,
        after: Anchor,
    },
}

/// The last ask in the log when a record was written. It is looked up on every
/// read, since a place in the log is good for that read only.
#[derive(Debug, Serialize, Deserialize)]
struct Anchor {
    ts: u64,
    question_id: String,
}

impl Anchor {
    /// The last ask in `log`.
    fn last(log: &[Value]) -> Option<Anchor> {
        log.iter().rev().find_map(|event| {
            let is_ask = text(event, "event") == Some(events::QUESTION_ASKED);
            is_ask.then_some(())?;
            Some(Anchor {
                ts: event.get("ts")?.as_u64()?,
                question_id: text(event, "question_id")?.to_string(),
            })
        })
    }

    /// The ask's place in `log`.
    fn position(&self, log: &[Value]) -> Option<usize> {
        log.iter().rposition(|event| {
            text(event, "event") == Some(events::QUESTION_ASKED)
                && text(event, "question_id") == Some(self.question_id.as_str())
                && event.get("ts").and_then(Value::as_u64) == Some(self.ts)
        })
    }
}

/// The run records, oldest first, and the file's text.
struct Journal {
    text: String,
    records: Vec<Record>,
}

impl Journal {
    /// Add `record` and write the file whole. The caller holds the calibration
    /// lock and read the journal under it.
    fn append(&mut self, project_root: &Path, record: Record) -> std::io::Result<()> {
        let mut line = serde_json::to_value(&record)?;
        line["v"] = SCHEMA_VERSION.into();
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
        self.text.push_str(&format!("{line}\n"));
        self.records.push(record);
        let path = recalibration_path(project_root);
        Ok(durable::replace_durably(&path, self.text.as_bytes())?)
    }
}

/// The run records, none when there is no file. One this version cannot read
/// is an error, since it may be the run in force.
fn read_journal(project_root: &Path) -> Result<Journal, String> {
    let text = match std::fs::read_to_string(recalibration_path(project_root)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("the recalibration file is unreadable ({error})")),
    };
    let records = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .enumerate()
        .map(|(index, line)| {
            let line = serde_json::from_str::<Value>(line).ok();
            line.filter(|line| line.get("v").and_then(Value::as_u64) == Some(SCHEMA_VERSION))
                .and_then(|line| serde_json::from_value(line).ok())
                .ok_or_else(|| damaged(index + 1))
        })
        .collect::<Result<_, _>>()?;
    Ok(Journal { text, records })
}

/// Why the state is unavailable when a run record cannot be used, by its
/// number from 1. Its content is not repeated.
fn damaged(record: usize) -> String {
    format!("the recalibration file has a record DevFlow cannot use (record {record})")
}

/// The event log, or why it cannot be used.
fn read_log(project_root: &Path) -> Result<Vec<Value>, String> {
    calibration::read_log(project_root)
        .map_err(|error| format!("the event log is unreadable ({error})"))
}

/// The last run started.
struct Run<'a> {
    id: &'a str,
    model: &'a str,
    /// Where in the log a change of model ended it.
    model_changed_at: Option<usize>,
}

/// The last run in `records`, or why they cannot be used: each must refer to
/// an ask in `log`, start a run under a new id, or end the run before it for
/// another model.
fn last_run<'a>(records: &'a [Record], log: &[Value]) -> Result<Option<Run<'a>>, String> {
    let mut run: Option<Run> = None;
    let mut ids = HashSet::new();
    for (index, record) in records.iter().enumerate() {
        let (Record::RunStarted { after, .. } | Record::ModelChanged { after, .. }) = record;
        let Some(position) = after.position(log) else {
            return Err(damaged(index + 1));
        };
        let valid = match record {
            Record::RunStarted { run_id, model, .. } => {
                run = Some(Run {
                    id: run_id,
                    model,
                    model_changed_at: None,
                });
                ids.insert(run_id)
            }
            Record::ModelChanged { run_id, model, .. } => run
                .as_mut()
                .filter(|run| {
                    run.id == run_id && run.model != model && run.model_changed_at.is_none()
                })
                .map(|run| run.model_changed_at = Some(position))
                .is_some(),
        };
        if !valid {
            return Err(damaged(index + 1));
        }
    }
    Ok(run)
}

/// What an ask has to record.
enum Due {
    /// The trigger calls for a run.
    Start,
    /// The active run's model is no longer the configured one.
    ModelChange { run_id: String },
}

/// Where recalibration stands for `config.model`, and what an ask has to
/// record, from the run records and the log, ordered as for [`results`].
fn derive(
    records: &[Record],
    log: &[Value],
    config: &AutoAnswerConfig,
) -> Result<(RecalibrationState, Option<Due>), String> {
    let mut state = RecalibrationState::Inactive;
    let mut ended_at = None;
    if let Some(run) = last_run(records, log)? {
        let own_model = run.model == config.model;
        let run_id = run.id.to_string();
        ended_at = run.model_changed_at;
        if ended_at.is_none() {
            let (answers, completed_at) = run_answers(log, &run);
            let Some((position, last)) = completed_at else {
                let answered = answers.len();
                return Ok(if own_model {
                    let run = ActiveRun { run_id, answered };
                    (RecalibrationState::Active(run), None)
                } else {
                    (state, Some(Due::ModelChange { run_id }))
                });
            };
            ended_at = Some(position);
            if own_model {
                state = RecalibrationState::Complete(CompletedRun {
                    run_id,
                    phase: last.phase,
                    question_id: last.question_id.to_string(),
                    pre_check: agreement(&answers, |answer| answer.pre_check),
                    top_probability: agreement(&answers, |answer| answer.top_probability),
                });
            }
        }
    }
    // A model without its thresholds decides nothing, so no run starts for it (D-04).
    let tripped = config.shadow_scoring != Some(EscalateReason::UnmeasuredModel)
        && trigger_window(log, config, ended_at).tripped();
    Ok((state, tripped.then_some(Due::Start)))
}

/// One of the operator's answers a run counts.
#[derive(Clone, Copy)]
struct RunAnswer<'a> {
    phase: PhaseId,
    question_id: &'a str,
    /// The pipeline run that asked, which `run_discarded` names.
    asked_by: Option<&'a str>,
    pre_check: f64,
    top_probability: f64,
    /// Whether the operator took Jev's option.
    matched: bool,
}

/// The answers `run` counts in `log`, and the one that completed it with its
/// place there. The log
/// is followed in order: a discard takes out the answers of its pipeline run
/// that are already in, and nothing after the last answer needed is read, so a
/// completed run never changes.
fn run_answers<'a>(
    log: &'a [Value],
    run: &Run,
) -> (Vec<RunAnswer<'a>>, Option<(usize, RunAnswer<'a>)>) {
    let mut asked: HashMap<(PhaseId, &str), &Value> = HashMap::new();
    let mut resolved: HashSet<(PhaseId, &str)> = HashSet::new();
    let mut discarded: HashSet<(PhaseId, Option<&str>)> = HashSet::new();
    let mut answers: Vec<RunAnswer> = Vec::new();
    for (position, event) in log.iter().enumerate() {
        let Some(phase) = PhaseId::from_json(event.get("phase")) else {
            continue;
        };
        let kind = text(event, "event");
        if kind == Some(events::RUN_DISCARDED) {
            let started_at = text(event, "started_at");
            if started_at.is_some() {
                discarded.insert((phase, started_at));
                answers.retain(|answer| (answer.phase, answer.asked_by) != (phase, started_at));
            }
            continue;
        }
        let Some(question_id) = text(event, "question_id") else {
            continue;
        };
        let question = (phase, question_id);
        match kind {
            Some(events::QUESTION_ASKED) => {
                asked.insert(question, event);
            }
            // As in `results`, the first answer or close is the question's.
            Some(events::QUESTION_ANSWERED | events::QUESTION_CLOSED)
                if resolved.insert(question) =>
            {
                let answer = asked
                    .get(&question)
                    .and_then(|asked| run_answer(question, asked, event, run))
                    .filter(|answer| !discarded.contains(&(phase, answer.asked_by)));
                answers.extend(answer);
                if answers.len() == RUN_ANSWERS {
                    return (answers, answer.map(|answer| (position, answer)));
                }
            }
            _ => {}
        }
    }
    (answers, None)
}

/// What `run` counts of a question: an ask Jev scored for it, with a pick the
/// operator was offered, that the operator answered.
fn run_answer<'a>(
    (phase, question_id): (PhaseId, &'a str),
    asked: &'a Value,
    resolution: &Value,
    run: &Run,
) -> Option<RunAnswer<'a>> {
    let scored = events::auto_answer_object(asked)?;
    let score = |key| {
        let score = scored.get(key).and_then(Value::as_f64);
        score.filter(|score| (0.0..=1.0).contains(score))
    };
    let pick = text(scored, "top_option")?;
    let offered = asked.get("options")?.as_array()?;
    let counts = bound_run_id(scored) == Some(run.id)
        && text(scored, "model") == Some(run.model)
        && text(scored, "reason") == Some(EscalateReason::Recalibrating.as_str())
        && offered
            .iter()
            .any(|option| text(option, "id") == Some(pick))
        && text(resolution, "event") == Some(events::QUESTION_ANSWERED)
        && corpus::is_operator(resolution.get("answered_by"));
    if !counts {
        return None;
    }
    let answer = resolution.get("answer")?;
    let matched = match text(answer, "option_id") {
        Some(option) => option == pick,
        None => {
            text(answer, "text")?;
            false
        }
    };
    Some(RunAnswer {
        phase,
        question_id,
        asked_by: text(asked, "run_started_at"),
        pre_check: score("pre_check")?,
        top_probability: score("top_probability")?,
        matched,
    })
}

/// The table of `answers` by `score`.
fn agreement(answers: &[RunAnswer], score: impl Fn(&RunAnswer) -> f64) -> Vec<AgreementRow> {
    let mut levels: Vec<f64> = answers.iter().map(&score).collect();
    levels.sort_by(|a, b| b.total_cmp(a));
    levels.dedup();
    let row = |at_or_above| {
        let reached = |answer: &&RunAnswer| score(answer) >= at_or_above;
        AgreementRow {
            at_or_above,
            answered: answers.iter().filter(reached).count(),
            matched: answers
                .iter()
                .filter(reached)
                .filter(|answer| answer.matched)
                .count(),
        }
    };
    levels.into_iter().map(row).collect()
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

    /// D-07: a threshold is read back from the log as good as equal to the one that was
    /// recorded, not always equal to it, and that is no change. Control: a threshold
    /// moved by a thousandth is one.
    #[test]
    fn a_threshold_that_rounds_in_the_log_still_trips() {
        const LONG: f64 = 0.950_000_000_000_000_1;
        for key in ["threshold", "pre_check_threshold"] {
            let configured = |value| {
                let mut config = config();
                match key {
                    "threshold" => config.threshold = Some(value),
                    _ => config.pre_check_threshold = Some(value),
                }
                config
            };
            let misses = [recorded(tripped(), key, json!(LONG))];
            assert_eq!(
                window(&misses, &configured(LONG), None),
                shows(&["q1", "q2"], true),
                "{key}"
            );
            assert_eq!(
                window(&misses, &configured(0.951), None),
                shows(&[], false),
                "{key}: moved"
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

    /// The run the fixtures below belong to.
    const RUN: &str = "00000000000000a1";

    /// A `run_started` record, after the ask `seed` at ts 1.
    fn run_started(run_id: &str, model: &str) -> Value {
        json!({
            "v": 1, "record": "run_started", "run_id": run_id, "model": model,
            "after": { "ts": 1, "question_id": "seed" },
        })
    }

    /// A `model_changed` record, after the ask `question_id` at `ts`.
    fn model_changed(run_id: &str, model: &str, ts: u64, question_id: &str) -> Value {
        json!({
            "v": 1, "record": "model_changed", "run_id": run_id, "model": model,
            "after": { "ts": ts, "question_id": question_id },
        })
    }

    /// An ask of [`RUN`], scored `pre_check` and `top` for option `b`.
    fn run_ask(qid: &str, pre_check: f64, top: f64) -> Value {
        let mut ask = asked(qid, 2, "escalated");
        let object = &mut ask["auto_answer"];
        object["reason"] = json!("recalibrating");
        object["pre_check"] = json!(pre_check);
        object["top_probability"] = json!(top);
        bind_to_run(object, RUN);
        ask
    }

    /// An ask of [`RUN`] and the operator's answer to it.
    fn run_answer(qid: &str, answer: Value) -> Vec<Value> {
        vec![run_ask(qid, 0.9, 0.97), answered(qid, 2, answer, OPERATOR)]
    }

    /// `seed`, then `count` questions of [`RUN`] the operator answered with
    /// Jev's option. All but `seed` share a timestamp, so append order decides.
    fn run_log(count: usize) -> Vec<Value> {
        let answers = (1..=count).flat_map(|n| run_answer(&format!("q{n}"), option("b")));
        std::iter::once(asked("seed", 1, "audit"))
            .chain(answers)
            .collect()
    }

    /// `lines` with `key` of every event set to `value`.
    fn with_field(mut lines: Vec<Value>, key: &str, value: Value) -> Vec<Value> {
        for line in &mut lines {
            line[key] = value.clone();
        }
        lines
    }

    /// `lines` moved to phase 55, run `200`.
    fn in_phase_55(lines: Vec<Value>) -> Vec<Value> {
        with_field(
            with_field(lines, "phase", json!(55)),
            "run_started_at",
            json!("200"),
        )
    }

    /// The state of a project that holds these events and run records.
    fn state_of(log: &[Value], records: &[Value], config: &AutoAnswerConfig) -> RecalibrationState {
        let dir = project(log);
        let text: String = records.iter().map(|record| format!("{record}\n")).collect();
        std::fs::write(recalibration_path(dir.path()), text).unwrap();
        state(dir.path(), config)
    }

    /// The state of [`RUN`] over these events.
    fn run_state(log: &[Value]) -> RecalibrationState {
        state_of(log, &[run_started(RUN, MODEL)], &config())
    }

    /// The state of [`RUN`] with `answered` answers.
    fn active(answered: usize) -> RecalibrationState {
        let run_id = RUN.to_string();
        RecalibrationState::Active(ActiveRun { run_id, answered })
    }

    fn completed(state: RecalibrationState) -> CompletedRun {
        match state {
            RecalibrationState::Complete(run) => run,
            other => panic!("the run is not complete: {other:?}"),
        }
    }

    /// The table of 20 answers with one score, `matched` of them Jev's option.
    fn one_level(at_or_above: f64, matched: usize) -> Vec<AgreementRow> {
        vec![AgreementRow {
            at_or_above,
            answered: 20,
            matched,
        }]
    }

    #[test]
    fn nineteen_answers_keep_the_run_active_and_twenty_complete_it() {
        assert_eq!(run_state(&run_log(0)), active(0));
        let nineteen = run_log(19);
        assert_eq!(run_state(&nineteen), active(19));

        // The next answer completes the run, an option or own words, and
        // names its question. Own words did not take Jev's option.
        for (answer, matched) in [(option("b"), 20), (option("a"), 19), (own_words(), 19)] {
            let log = [nineteen.clone(), run_answer("last", answer)].concat();
            assert_eq!(
                completed(run_state(&log)),
                CompletedRun {
                    run_id: RUN.to_string(),
                    phase: PhaseId::new(54),
                    question_id: "last".to_string(),
                    pre_check: one_level(0.9, matched),
                    top_probability: one_level(0.97, matched),
                }
            );
        }

        // A second answer to a counted question and an ask without a valid
        // score count for nothing.
        let duplicate = answered("q1", 2, option("a"), OPERATOR);
        let log = [nineteen.clone(), vec![duplicate]].concat();
        assert_eq!(run_state(&log), active(19), "answered twice");
        for key in ["pre_check", "top_probability"] {
            for score in [Value::Null, json!("0.9"), json!(1.5), json!(-0.1)] {
                let invalid = recorded(run_answer("last", option("b")), key, score.clone());
                let log = [nineteen.clone(), invalid].concat();
                assert_eq!(run_state(&log), active(19), "{key} = {score}");
            }
        }

        // Later answers leave the completed run as it was.
        let twenty = run_log(20);
        let complete = completed(run_state(&twenty));
        assert_eq!(complete.question_id, "q20");
        let later = [
            twenty.clone(),
            run_answer("q21", option("a")),
            vec![answered("q1", 2, option("a"), OPERATOR)],
        ];
        assert_eq!(completed(run_state(&later.concat())), complete);

        // The same discard takes phase 55's answer out of the run before the
        // twentieth answer, and changes nothing after it.
        let discard = with_field(vec![discarded(55, "200")], "ts", json!(2));
        let first = [
            nineteen[..1].to_vec(),
            in_phase_55(run_answer("other", option("a"))),
            nineteen[1..37].to_vec(),
        ]
        .concat();
        let last = run_answer("last", option("b"));
        assert_eq!(run_state(&first), active(19), "the control");
        let before = [first.clone(), discard.clone(), last.clone()].concat();
        assert_eq!(run_state(&before), active(19), "discarded before");
        let undiscarded = completed(run_state(&[first.clone(), last.clone()].concat()));
        assert_eq!(undiscarded.question_id, "last");
        assert_eq!(undiscarded.pre_check, one_level(0.9, 19));
        let after = [first, last, discard].concat();
        assert_eq!(completed(run_state(&after)), undiscarded, "discarded after");
    }

    #[test]
    fn a_runs_tables_count_each_score_on_its_own_axis() {
        // The scores run in opposite directions, and two questions tie on
        // each: (pre-check, top probability, answer).
        let own = own_words();
        let scored = [
            (0.9, 0.5, option("b")),
            (0.9, 0.6, own.clone()),
            (0.7, 0.99, option("b")),
            (0.4, 0.99, option("a")),
        ];
        let mut log = vec![asked("seed", 1, "audit")];
        for (index, (pre_check, top, answer)) in scored.into_iter().enumerate() {
            let qid = format!("scored{index}");
            log.push(run_ask(&qid, pre_check, top));
            log.push(answered(&qid, 2, answer, OPERATOR));
        }
        for index in 0..16 {
            let qid = format!("low{index}");
            log.push(run_ask(&qid, 0.0, 1.0));
            log.push(answered(&qid, 2, own.clone(), OPERATOR));
        }
        let run = completed(run_state(&log));
        let rows = |table: &[AgreementRow]| -> Vec<(f64, usize, usize)> {
            table
                .iter()
                .map(|row| (row.at_or_above, row.matched, row.answered))
                .collect()
        };
        assert_eq!(
            rows(&run.pre_check),
            [(0.9, 1, 2), (0.7, 2, 3), (0.4, 2, 4), (0.0, 2, 20)]
        );
        assert_eq!(
            rows(&run.top_probability),
            [(1.0, 0, 16), (0.99, 1, 18), (0.6, 1, 19), (0.5, 2, 20)]
        );
    }

    #[test]
    fn a_run_counts_only_the_operators_answers_to_its_own_questions() {
        let counted = run_answer("q", option("b"));
        let by = |who: &str| vec![counted[0].clone(), answered("q", 2, option("b"), who)];
        let field = |key, value| recorded(counted.clone(), key, value);
        let cases = [
            ("the control", counted.clone(), 1),
            ("an agent's answer", by(AGENT), 0),
            ("a standing answer", by("rule:budget"), 0),
            ("an unknown answerer", by("unknown"), 0),
            ("no answer", counted[..1].to_vec(), 0),
            (
                "an agent's answer the operator overrode",
                [by(AGENT), vec![overridden("q", 2, option("a"), OPERATOR)]].concat(),
                0,
            ),
            (
                "closed before the answer",
                vec![counted[0].clone(), closed("q", 2), counted[1].clone()],
                0,
            ),
            (
                "an answer that is neither",
                vec![counted[0].clone(), answered("q", 2, json!({}), OPERATOR)],
                0,
            ),
            ("another model", field("model", json!("jev-1.15.0")), 0),
            (
                "another run",
                field(RECALIBRATION_RUN_ID_KEY, json!("00000000000000a2")),
                0,
            ),
            ("no run", field(RECALIBRATION_RUN_ID_KEY, Value::Null), 0),
            (
                "another reason",
                field("reason", json!("material_impact")),
                0,
            ),
            ("no pick", field("top_option", Value::Null), 0),
            ("a pick not offered", field("top_option", json!("z")), 0),
            (
                "a run discarded before the answer",
                vec![
                    counted[0].clone(),
                    with_field(vec![discarded(54, "100")], "ts", json!(2)).remove(0),
                    counted[1].clone(),
                ],
                0,
            ),
            (
                "another run of the phase discarded",
                [
                    counted.clone(),
                    with_field(vec![discarded(54, "99")], "ts", json!(2)),
                ]
                .concat(),
                1,
            ),
        ];
        for (name, lines, expected) in cases {
            let log = [vec![asked("seed", 1, "audit")], lines].concat();
            assert_eq!(run_state(&log), active(expected), "{name}");
        }
    }

    #[test]
    fn a_model_change_ends_the_run_without_a_table() {
        let mut other = config();
        other.model = OTHER_MODEL.to_string();
        let started = run_started(RUN, MODEL);
        let changed = model_changed(RUN, OTHER_MODEL, 1, "seed");
        for count in [19, 20] {
            let log = run_log(count);
            assert_eq!(
                state_of(&log, std::slice::from_ref(&started), &other),
                RecalibrationState::Inactive,
                "{count} answers, seen from another model"
            );
        }
        // Back on the run's model, an unrecorded change ended nothing, and a
        // recorded one did, however many answers came in after it.
        let twenty = run_log(20);
        completed(run_state(&twenty));
        for log in [run_log(19), twenty] {
            let records = [started.clone(), changed.clone()];
            assert_eq!(
                state_of(&log, &records, &config()),
                RecalibrationState::Inactive
            );
        }

        // The next run replaces a completed one's table.
        let second = run_started("00000000000000a2", MODEL);
        assert_eq!(
            state_of(&run_log(20), &[started, second], &config()),
            RecalibrationState::Active(ActiveRun {
                run_id: "00000000000000a2".to_string(),
                answered: 0
            })
        );
    }

    /// Long enough for any lock these tests take.
    const LOCK_WAIT: Duration = Duration::from_secs(20);

    const OTHER_MODEL: &str = "jev-1.15.0";

    /// The model changed to one with no measured thresholds.
    fn other_model() -> AutoAnswerConfig {
        let mut other = AutoAnswerConfig::with_thresholds(None, None);
        other.model = OTHER_MODEL.to_string();
        other
    }

    /// Two tests Jev missed, which call for a run.
    fn tripped() -> Vec<Value> {
        [missed("q1", 1), missed("q2", 2)].concat()
    }

    /// Append `lines` to the project's event log.
    fn append(root: &Path, lines: &[Value]) {
        let path = events::events_path(root);
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.extend(lines.iter().map(|line| format!("{line}\n")));
        std::fs::write(path, text).unwrap();
    }

    /// The run records on disk.
    fn journal(root: &Path) -> Vec<Value> {
        std::fs::read_to_string(recalibration_path(root))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn run_due(root: &Path, config: &AutoAnswerConfig) -> bool {
        state_and_run_due(root, config).1
    }

    /// The active run's id, checked to have no answers yet.
    fn new_run(state: &RecalibrationState) -> String {
        match state {
            RecalibrationState::Active(run) => {
                assert_eq!(run.answered, 0);
                run.run_id.clone()
            }
            other => panic!("no run is active: {other:?}"),
        }
    }

    fn unavailable(state: RecalibrationState) -> String {
        match state {
            RecalibrationState::Unavailable(reason) => reason,
            other => panic!("the state is available: {other:?}"),
        }
    }

    /// Every file and directory under `root`, with the files' bytes.
    fn tree(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        let mut found = Vec::new();
        let mut directories = vec![root.to_path_buf()];
        while let Some(directory) = directories.pop() {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    directories.push(path.clone());
                    found.push((path, None));
                } else {
                    let bytes = std::fs::read(&path).unwrap();
                    found.push((path, Some(bytes)));
                }
            }
        }
        found.sort();
        found
    }

    /// Take the calibration lock; dropping the file releases it.
    fn hold_lock(root: &Path) -> std::fs::File {
        let lock = std::fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(calibration::calibration_lock_path(root))
            .unwrap();
        lock.lock().unwrap();
        lock
    }

    /// Whether `count` callers came to wait for the calibration lock of `root`.
    fn waited_on(root: &Path, count: usize) -> bool {
        let lock_path = calibration::calibration_lock_path(root);
        let started = std::time::Instant::now();
        while started.elapsed() < LOCK_WAIT {
            let waiters = calibration::CALIBRATION_LOCK_WAITERS.lock().unwrap();
            if waiters.iter().filter(|path| **path == lock_path).count() == count {
                return true;
            }
            drop(waiters);
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn recalibration_starts_once_under_concurrency_and_fails_safe() {
        // Two asks that both saw the trigger before either could record it.
        let dir = project(&[missed("q0", 1), tripped()].concat());
        let root = dir.path();
        let lock = hold_lock(root);
        let ask = || state_for_ask(root, &config(), LOCK_WAIT);
        let ([first, second], both_waited) = std::thread::scope(|scope| {
            let asks = [scope.spawn(ask), scope.spawn(ask)];
            let both_waited = waited_on(root, 2);
            drop(lock);
            (asks.map(|ask| ask.join().unwrap()), both_waited)
        });
        let run_id = new_run(&first);
        assert_eq!(first, second);
        assert!(both_waited, "both asks read the trigger before a start");
        let started = json!({
            "v": 1, "record": "run_started", "run_id": run_id, "model": MODEL,
            "after": { "ts": 2, "question_id": "q2" },
        });
        assert_eq!(journal(root), std::slice::from_ref(&started));
        assert_eq!(ask(), first, "a later ask joins the run");
        assert_eq!(journal(root).len(), 1);

        // Only an ask records that the model changed, once, and the run stays
        // ended when the model comes back, although nothing was scored since.
        let before = tree(root);
        assert_eq!(state(root, &other_model()), RecalibrationState::Inactive);
        assert_eq!(tree(root), before, "a read under the other model");
        let changed = json!({
            "v": 1, "record": "model_changed", "run_id": run_id, "model": OTHER_MODEL,
            "after": { "ts": 2, "question_id": "q2" },
        });
        let mut records = vec![started, changed];
        for _ in 0..2 {
            assert_eq!(
                state_for_ask(root, &other_model(), LOCK_WAIT),
                RecalibrationState::Inactive
            );
            assert_eq!(journal(root), records);
        }
        assert_eq!(state(root, &config()), RecalibrationState::Inactive);
        assert_eq!(
            ask(),
            RecalibrationState::Inactive,
            "old misses count again"
        );
        assert_eq!(journal(root), records);

        // New misses start another run.
        append(root, &[missed("q3", 3), missed("q4", 4)].concat());
        let next = new_run(&ask());
        assert_ne!(next, run_id);
        records.push(json!({
            "v": 1, "record": "run_started", "run_id": next, "model": MODEL,
            "after": { "ts": 4, "question_id": "q4" },
        }));
        assert_eq!(journal(root), records);

        // A read creates nothing, whether or not there is anything to read.
        for lines in [vec![], tripped()] {
            let dir = project(&lines);
            let before = tree(dir.path());
            assert_eq!(state(dir.path(), &config()), RecalibrationState::Inactive);
            assert_eq!(tree(dir.path()), before);
        }

        // Records that cannot be used, and a torn event, are never written
        // over or read as no run. The reason does not repeat them.
        let started = |run_id| run_started(run_id, MODEL).to_string();
        let ended = |run_id| model_changed(run_id, OTHER_MODEL, 1, "q1").to_string();
        let on_q1 = |line: String| line.replace("seed", "q1");
        let mut future = run_started(RUN, MODEL);
        future["v"] = json!(2);
        let mut no_model = run_started(RUN, MODEL);
        no_model["model"] = Value::Null;
        let damaged = [
            ("torn", vec!["{\"private\":".to_string()]),
            ("a later version", vec![on_q1(future.to_string())]),
            (
                "an unknown record",
                vec![on_q1(started(RUN)).replace("run_started", "private")],
            ),
            ("no model", vec![on_q1(no_model.to_string())]),
            ("an ask not in the log", vec![started(RUN)]),
            ("one run twice", vec![on_q1(started(RUN)); 2]),
            ("a change without a run", vec![ended(RUN)]),
            (
                "a change of another run",
                vec![on_q1(started(RUN)), ended("private")],
            ),
            (
                "two changes of one run",
                vec![on_q1(started(RUN)), ended(RUN), ended(RUN)],
            ),
            (
                "a change to the same model",
                vec![
                    on_q1(started(RUN)),
                    model_changed(RUN, MODEL, 1, "q1").to_string(),
                ],
            ),
        ];
        for (name, lines) in damaged {
            let dir = project(&tripped());
            let root = dir.path();
            std::fs::write(recalibration_path(root), lines.join("\n")).unwrap();
            let before = tree(root);
            for state in [
                state(root, &config()),
                state_for_ask(root, &config(), LOCK_WAIT),
            ] {
                let reason = unavailable(state);
                assert!(
                    reason.contains("the recalibration file"),
                    "{name}: {reason}"
                );
                assert!(!reason.contains("private"), "{name}: {reason}");
            }
            assert_eq!(tree(root), before, "{name}");
        }
        let dir = project(&tripped());
        let root = dir.path();
        let log = std::fs::read_to_string(events::events_path(root)).unwrap();
        std::fs::write(events::events_path(root), log + "{\"private\":").unwrap();
        let before = tree(root);
        for state in [
            state(root, &config()),
            state_for_ask(root, &config(), LOCK_WAIT),
        ] {
            let reason = unavailable(state);
            assert!(reason.contains("the event log is unreadable"), "{reason}");
            assert!(!reason.contains("private"), "{reason}");
        }
        assert_eq!(tree(root), before, "a torn event");
    }

    #[test]
    fn a_start_that_could_not_be_recorded_is_retried_without_a_second_run() {
        // The lock stayed busy for as long as the ask could wait.
        let dir = project(&tripped());
        let root = dir.path();
        workflow::ensure_devflow_dir(&workflow::devflow_dir(root)).unwrap();
        let ask = |wait| state_for_ask(root, &config(), wait);
        let lock = hold_lock(root);
        let reason = unavailable(ask(Duration::from_millis(60)));
        assert!(reason.contains("lock"), "{reason}");
        assert!(!recalibration_path(root).exists());
        drop(lock);

        // The record reached the file, but not durably.
        crate::durable::fail_next_dir_fsync_of(&workflow::devflow_dir(root));
        let reason = unavailable(ask(LOCK_WAIT));
        assert!(reason.contains("could not be recorded"), "{reason}");
        let records = journal(root);
        assert_eq!(records.len(), 1);

        let run_id = new_run(&ask(LOCK_WAIT));
        assert_eq!(records[0]["run_id"], json!(run_id));
        assert_eq!(journal(root), records);
    }

    #[test]
    fn a_decision_records_the_run_a_miss_made_due_and_ends_no_other() {
        // One miss: nothing is due, and the decision writes nothing.
        let dir = project(&missed("q1", 1));
        let root = dir.path();
        let decide = |wait| state_for_decision(root, &config(), wait);
        assert!(!run_due(root, &config()));
        assert_eq!(decide(LOCK_WAIT), RecalibrationState::Inactive);
        assert!(!recalibration_path(root).exists());

        // The second makes a run due, which a read only tells.
        append(root, &missed("q2", 2));
        let before = tree(root);
        assert!(run_due(root, &config()));
        assert_eq!(state(root, &config()), RecalibrationState::Inactive);
        assert_eq!(tree(root), before);
        let mut broken = config();
        broken.config_error = true;
        assert!(!run_due(root, &broken), "no run starts under an error");

        // A lock that stays busy keeps Jev from deciding all the same.
        workflow::ensure_devflow_dir(&workflow::devflow_dir(root)).unwrap();
        let lock = hold_lock(root);
        let reason = unavailable(decide(Duration::from_millis(60)));
        assert!(reason.contains("lock"), "{reason}");
        drop(lock);

        let run_id = new_run(&decide(LOCK_WAIT));
        assert!(!run_due(root, &config()), "the run is on record");
        let records = journal(root);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["run_id"], json!(run_id));

        // A question asked before `model` changed leaves the run alone.
        // Control: the next question to be scored ends it.
        assert_eq!(
            state_for_decision(root, &other_model(), LOCK_WAIT),
            RecalibrationState::Inactive
        );
        assert_eq!(journal(root), records);
        assert!(!run_due(root, &other_model()));
        state_for_ask(root, &other_model(), LOCK_WAIT);
        assert_eq!(journal(root).len(), 2);

        // Files that cannot be read are `state`'s to report.
        std::fs::write(recalibration_path(root), "not a record\n").unwrap();
        assert!(!run_due(root, &config()));
        unavailable(decide(LOCK_WAIT));
    }

    #[test]
    fn a_new_run_needs_misses_after_the_last_one_ended() {
        let mut log = run_log(20);
        log.splice(1..1, [missed("old1", 1), missed("old2", 1)].concat());
        let dir = project(&log);
        let root = dir.path();
        // No newline at the end: the next record still gets its own line.
        std::fs::write(
            recalibration_path(root),
            run_started(RUN, MODEL).to_string(),
        )
        .unwrap();
        let ask = || state_for_ask(root, &config(), LOCK_WAIT);

        append(root, &missed("new1", 3));
        assert_eq!(completed(ask()).question_id, "q20");
        assert_eq!(journal(root).len(), 1);

        append(root, &missed("new2", 4));
        completed(state(root, &config()));
        let run_id = new_run(&ask());
        assert_ne!(run_id, RUN);
        assert_eq!(journal(root).len(), 2);
    }

    #[test]
    fn a_question_jev_does_not_score_starts_and_ends_nothing() {
        // An invalid `model` value reads as the default model.
        let mut broken = AutoAnswerConfig::with_thresholds(None, None);
        broken.config_error = true;
        let other = other_model();
        let started = run_started(RUN, OTHER_MODEL);
        let dir = project(&run_log(0));
        std::fs::write(recalibration_path(dir.path()), format!("{started}\n")).unwrap();
        assert_eq!(
            state_for_ask(dir.path(), &broken, LOCK_WAIT),
            RecalibrationState::Inactive
        );
        assert_eq!(journal(dir.path()), [started]);
        assert_eq!(new_run(&state(dir.path(), &other)), RUN);

        // A model without thresholds starts no run, whatever it missed while
        // it had them.
        let dir = project(&recorded(tripped(), "model", json!(OTHER_MODEL)));
        let mut with_thresholds = config();
        with_thresholds.model = OTHER_MODEL.to_string();
        assert_eq!(
            state_for_ask(dir.path(), &other, LOCK_WAIT),
            RecalibrationState::Inactive
        );
        assert_eq!(journal(dir.path()), Vec::<Value>::new());
        new_run(&state_for_ask(dir.path(), &with_thresholds, LOCK_WAIT));
    }

    /// D-04: a model with no impact threshold decides nothing, so misses from when it
    /// had one start no run. Controls: with the key set again they do, and without it a
    /// run of the earlier model still ends.
    #[test]
    fn a_model_without_an_impact_threshold_starts_no_run() {
        let dir = project(&recorded(tripped(), "model", json!(OTHER_MODEL)));
        let root = dir.path();
        let configured = |impact: &str| {
            let toml = format!(
                "[auto_answer]\nenabled = true\nmodel = \"{OTHER_MODEL}\"\nthreshold = 0.92\n\
                 pre_check_threshold = 0.37\n{impact}"
            );
            std::fs::write(root.join("devflow.toml"), toml).unwrap();
            crate::config::auto_answer_config_to(root, &mut std::io::sink())
        };
        let without = configured("");
        assert_eq!(without.impact_threshold, None);
        assert_eq!(
            state_for_ask(root, &without, LOCK_WAIT),
            RecalibrationState::Inactive,
            "a run started without an impact threshold"
        );
        assert!(!run_due(root, &without));
        assert_eq!(journal(root), Vec::<Value>::new());

        let with = configured("impact_threshold = 0.5\n");
        assert!(run_due(root, &with));
        new_run(&state_for_ask(root, &with, LOCK_WAIT));

        let earlier = project(&run_log(0));
        let started = run_started(RUN, MODEL);
        std::fs::write(recalibration_path(earlier.path()), format!("{started}\n")).unwrap();
        state_for_ask(earlier.path(), &without, LOCK_WAIT);
        assert_eq!(
            journal(earlier.path()),
            [started, model_changed(RUN, OTHER_MODEL, 1, "seed")]
        );
    }
}
