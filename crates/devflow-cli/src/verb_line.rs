//! The one line an answering gate verb prints (#475, D-13; 54.3 D-04).
//!
//! `gate answer`, `gate approve` and `gate reject` each print exactly one stdout line:
//! the answer taken first (`<answer> taken at the <stage> gate <id>`), then, after
//! one `; `, the run's next stop as `devflow wait` reports it, which names the
//! command to call next. The gate answered is named only as the answer taken, never
//! as the run's next stop. When the answer was written but no waiter will act, the
//! line names the repair instead of a follow, and the verb exits 1. `gate abort`
//! keeps its own report and does not come here.
//!
//! For a question Jev scored, the answer is followed by Jev's pick in parentheses, and
//! the line ends by saying so when that answer ended a recalibration run (55.2 D-18,
//! D-10).

use crate::CliError;
use crate::wait::{self, LogCursor, WaitFrom};
use devflow_core::config;
use devflow_core::events;
use devflow_core::gates::{GateId, Gates, WaiterStatus};
use devflow_core::phase_id::PhaseId;
use devflow_core::question::QuestionChoice;
use devflow_core::recalibration::{self, RecalibrationState};
use devflow_core::stage::Stage;
use std::path::Path;

/// How many characters of a free-text or option answer the line echoes before `…`.
pub(crate) const ANSWER_ECHO_CHARS: usize = 60;

/// Whether anything will act on an answer once it is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pickup {
    /// A waiter is live, or the runner already claimed or resolved the answer.
    Live,
    /// No waiter, no claim and no resolution: nothing will act on the answer.
    NoWaiter,
}

/// What a written answer confirms: the answer taken, the gate it was written to, and
/// whether anything will act on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Confirmation {
    taken: String,
    stage: Stage,
    gate_id: GateId,
    pickup: Pickup,
    /// What the answer means for Jev, for a question Jev scored.
    jev: Option<ScoredAnswer>,
}

/// What an answer to a question Jev scored adds to the verb's line (55.2 D-18, D-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScoredAnswer {
    /// Jev's pick, its probability and whether the answer agrees with it.
    pub(crate) pick: String,
    /// The question, when the answer may be the one that ends a recalibration run.
    pub(crate) recalibrates: Option<RecalibratingQuestion>,
}

/// A question the operator answered for a recalibration run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecalibratingQuestion {
    /// The run's id.
    pub(crate) run_id: String,
    /// The question's id.
    pub(crate) question_id: String,
}

impl Confirmation {
    /// The confirmation of `taken` written to `stage`'s gate `gate_id`. Built only
    /// after a successful write, so a refused answer never has one (T-54.7-14).
    pub(crate) fn new(taken: String, stage: Stage, gate_id: GateId, pickup: Pickup) -> Self {
        Self {
            taken,
            stage,
            gate_id,
            pickup,
            jev: None,
        }
    }

    /// This confirmation with what the answer means for Jev.
    pub(crate) fn with_jev(self, jev: Option<ScoredAnswer>) -> Self {
        Self { jev, ..self }
    }

    /// The gate the answer was written to.
    pub(crate) fn gate_id(&self) -> &GateId {
        &self.gate_id
    }
}

/// `answer "<option id or text>"`: the answer a question gate took, with control
/// characters removed and cut to [`ANSWER_ECHO_CHARS`] with `…`, so free text can
/// never forge a second line (T-54.7-13).
pub(crate) fn answer_taken(choice: &QuestionChoice) -> String {
    let given = match choice {
        QuestionChoice::Option { option_id } => option_id,
        QuestionChoice::Text { text } => text,
    };
    let printable: String = given.chars().filter(|c| !c.is_control()).collect();
    let echo = if printable.chars().count() > ANSWER_ECHO_CHARS {
        let cut: String = printable.chars().take(ANSWER_ECHO_CHARS).collect();
        format!("{cut}…")
    } else {
        printable
    };
    format!("answer \"{echo}\"")
}

/// The confirmation's opening: `phase N: <taken> taken at the <stage> gate <id>`, with
/// ` (<jev>)` after `<taken>` when there is something to say about Jev.
fn confirmation_clause(phase: PhaseId, confirmation: &Confirmation, jev: Option<&str>) -> String {
    let jev = jev.map(|jev| format!(" ({jev})")).unwrap_or_default();
    format!(
        "phase {phase}: {}{jev} taken at the {} gate {}",
        confirmation.taken, confirmation.stage, confirmation.gate_id
    )
}

/// The verb's one line: the confirmation, `; `, then `follow_line` without its leading
/// `phase N: `.
pub(crate) fn line(phase: PhaseId, confirmation: &Confirmation, follow_line: &str) -> String {
    let prefix = format!("phase {phase}: ");
    let rest = follow_line.strip_prefix(&prefix).unwrap_or(follow_line);
    let jev = confirmation.jev.as_ref().map(|jev| jev.pick.as_str());
    format!("{}; {rest}", confirmation_clause(phase, confirmation, jev))
}

/// The verb's one line when the answer was written but no waiter will act: the
/// confirmation, then the repair. It has no still-running clause, and says nothing about
/// Jev: the answer reached nobody, so the question may be asked again (55.2 D-18).
pub(crate) fn no_waiter_line(phase: PhaseId, confirmation: &Confirmation) -> String {
    format!(
        "{}; no registered waiter will act on it: {}",
        confirmation_clause(phase, confirmation, None),
        crate::commands::no_waiter_repair(phase)
    )
}

/// Whether anything will act on the answer just written to `stage`'s gate `gate`.
///
/// The runner claims an answer and finishes its waiter registration before it records
/// `gate_resolved`, so the waiter probe alone reads "no waiter" for an answer that was
/// taken. Live when the waiter is live, or the gate's claim file exists, or the
/// question server's pickup receipt for `gate` exists (#557: it spans the server's
/// close, from before the claim is removed until the record is appended, and stays
/// when that append fails), or the phase's log has, after `since` (the log's end
/// before the answer was written, #559), a `gate_resolved` or `question_answered`
/// naming `gate`, or its `question_closed` for the operator's abort; NoWaiter only
/// when none holds for [`PICKUP_RECHECK_BOUND`] (#554). A waiter probe error counts as not live and is
/// printed to stderr once per call.
pub(crate) fn pickup_after_write(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate: &GateId,
    since: &LogCursor,
) -> Pickup {
    pickup_within(
        (project_root, phase, stage, gate),
        since,
        PICKUP_RECHECK_BOUND,
        &mut std::io::stderr(),
        &mut || {},
    )
}

/// [`pickup_after_write`] of `at`'s gate, re-checking for `bound`, writing the
/// waiter-probe warning to `err` and calling `after_miss` after each check that
/// found nothing (a test's seam: what it does there lands between two checks).
fn pickup_within(
    at: (&Path, PhaseId, Stage, &GateId),
    since: &LogCursor,
    bound: std::time::Duration,
    err: &mut dyn std::io::Write,
    after_miss: &mut dyn FnMut(),
) -> Pickup {
    let (project_root, phase, stage, gate) = at;
    // #559: the cursor is checked once; every re-check reads only what follows it.
    let from = since.read_offset(project_root);
    let mut warned = false;
    let mut waiter_live = || match Gates::waiter_status(project_root, phase, stage, gate) {
        Ok(status) => status == WaiterStatus::Live,
        Err(error) => {
            if !warned {
                warned = true;
                let _ = writeln!(
                    err,
                    "{}",
                    crate::commands::waiter_probe_warning(phase, stage, gate, &error)
                );
            }
            false
        }
    };
    // #554: a check that falls between two of the taker's steps is repeated within a
    // short bound before it reads as no waiter.
    let deadline = std::time::Instant::now() + bound;
    loop {
        if waiter_live()
            || Gates::claim_path(project_root, phase, stage, gate).exists()
            || crate::ask_server::pickup_receipt_path(project_root, phase, stage, gate).exists()
            || resolved_since(project_root, phase, gate, from)
        {
            return Pickup::Live;
        }
        after_miss();
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Pickup::NoWaiter;
        }
        std::thread::sleep(PICKUP_RECHECK_TICK.min(left));
    }
}

/// How long [`pickup_after_write`] keeps re-checking before it reads no waiter (#554).
const PICKUP_RECHECK_BOUND: std::time::Duration = std::time::Duration::from_secs(1);

/// The pause between [`pickup_after_write`]'s checks.
const PICKUP_RECHECK_TICK: std::time::Duration = std::time::Duration::from_millis(50);

/// Whether an event of `phase` at or after byte `from` of the log says `gate`'s answer
/// was taken: a `gate_resolved` or a `question_answered` naming `gate`, or a
/// `question_closed` naming it whose reason is the operator's abort (a question's
/// server records `question_answered`, or that `question_closed` for an abort it
/// took, never `gate_resolved`; a `question_closed` with any other reason took no
/// answer; a later rule or auto-answer `question_answered` carries no `gate_id`,
/// #554). An unreadable log reads as no such event; a log shorter than `from` is read
/// whole; a line that is not JSON (or not UTF-8) is skipped.
fn resolved_since(project_root: &Path, phase: PhaseId, gate: &GateId, from: u64) -> bool {
    gate_events_since(project_root, phase, gate, from)
        .iter()
        .any(|event| match event["event"].as_str() {
            Some("gate_resolved" | events::QUESTION_ANSWERED) => true,
            // A question that ended any other way (timed out, its run stopped)
            // took no answer: its close set an unread one aside.
            Some(events::QUESTION_CLOSED) => {
                event["reason"] == crate::ask_server::ABORTED_BY_OPERATOR_REASON
            }
            _ => false,
        })
}

/// The events of `phase` naming `gate` at or after byte `from` of the log, in log order,
/// read as [`resolved_since`] says.
fn gate_events_since(
    project_root: &Path,
    phase: PhaseId,
    gate: &GateId,
    from: u64,
) -> Vec<serde_json::Value> {
    use std::io::{Read as _, Seek as _};
    let Ok(mut file) = std::fs::File::open(events::events_path(project_root)) else {
        return Vec::new();
    };
    let from = match file.metadata() {
        Ok(metadata) if metadata.len() >= from => from,
        _ => 0,
    };
    let mut log = Vec::new();
    if file.seek(std::io::SeekFrom::Start(from)).is_err() || file.read_to_end(&mut log).is_err() {
        return Vec::new();
    }
    log.split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
        .filter(|event| phase.matches_json(event.get("phase")) && event["gate_id"] == gate.as_str())
        .collect()
}

/// What the line ends with when the answer just followed may have ended a recalibration
/// run (55.2 D-10); empty when it did not. The written answer proves nothing: the run
/// ends with a `question_answered` on the log, and [`recalibration::state`] names the
/// question whose answer it was.
fn recalibration_clause(
    project_root: &Path,
    phase: PhaseId,
    confirmation: &Confirmation,
    from: &WaitFrom,
) -> &'static str {
    const UNKNOWN: &str = "; whether your answer ended recalibration is not known yet: see \
                           `devflow status`";
    let recalibrates = confirmation.jev.as_ref().map(|jev| &jev.recalibrates);
    let Some(Some(question)) = recalibrates else {
        return "";
    };
    let from = match from {
        WaitFrom::After { cursor, .. } => cursor.read_offset(project_root),
        WaitFrom::Now => 0,
    };
    let events = gate_events_since(project_root, phase, &confirmation.gate_id, from);
    let taken = events
        .iter()
        .find_map(|event| match event["event"].as_str()? {
            events::QUESTION_ANSWERED => Some(true),
            events::QUESTION_CLOSED => Some(false),
            _ => None,
        });
    match taken {
        None => return UNKNOWN,
        Some(false) => return "",
        Some(true) => {}
    }
    let config = config::auto_answer_config(project_root);
    match recalibration::state(project_root, &config) {
        RecalibrationState::Complete(run)
            if run.run_id == question.run_id
                && run.phase == phase
                && run.question_id == question.question_id =>
        {
            if crate::commands::jev_may_decide(&config) {
                "; your answer ended recalibration and Jev resumed (its agreement table is in \
                 `devflow status`)"
            } else {
                "; your answer ended recalibration, but Jev decides nothing on the thresholds in \
                 force (see `devflow status`)"
            }
        }
        RecalibrationState::Unavailable(_) => UNKNOWN,
        _ => "",
    }
}

/// The answering verb's one line and its exit code, after following the run until
/// `deadline`; `on_read` is [`wait::wait_with`]'s seam. The follow gives the question's
/// server the time to record the answer, so [`recalibration_clause`] is read after it.
pub(crate) fn answered_line(
    root: &Path,
    phase: PhaseId,
    confirmation: &Confirmation,
    from: &WaitFrom,
    deadline: std::time::Instant,
    on_read: &mut dyn FnMut(wait::ReadPhase),
) -> (String, i32) {
    match confirmation.pickup {
        Pickup::NoWaiter => (no_waiter_line(phase, confirmation), 1),
        Pickup::Live => {
            let outcome = wait::wait_with(root, phase, from, deadline, on_read);
            let mut line = line(phase, confirmation, &outcome.line);
            line.push_str(recalibration_clause(root, phase, confirmation, from));
            (line, outcome.code)
        }
    }
}

/// Print the answering verb's one line and exit with its code; `None` (an abort, which
/// printed its own report) returns at once. A written answer nothing will act on prints
/// [`no_waiter_line`] and exits 1; otherwise the run is followed from `from` for
/// [`wait::WAIT_BOUND`] (D-00b: the gate verbs keep 8 s, the bound covering the follow,
/// not the answer) and the verb exits with the follow's code.
pub(crate) fn print_and_exit(
    root: &Path,
    phase: PhaseId,
    answered: Option<(Confirmation, WaitFrom)>,
) -> Result<(), CliError> {
    let Some((confirmation, from)) = answered else {
        return Ok(());
    };
    let deadline = std::time::Instant::now() + wait::WAIT_BOUND;
    let (text, code) = answered_line(root, phase, &confirmation, &from, deadline, &mut |_| {});
    println!("{text}");
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    match code {
        0 => Ok(()),
        code => std::process::exit(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::gates::{GateKind, GateResponse};

    const PHASE: u32 = 7;

    /// A well-formed gate id for the formatter tests.
    const GATE: &str = "00000000000000a1";

    /// A project with `phase`'s code gate open and answered, its waiter registration
    /// gone: the on-disk state the runner's `after_claim` hold leaves, short of the
    /// claim, which each test adds or leaves out; with the event log's end before the
    /// answer.
    fn answered_gate_with_no_waiter() -> (tempfile::TempDir, PhaseId, GateId, LogCursor) {
        let dir = tempfile::tempdir().expect("scratch project");
        let phase = PhaseId::new(PHASE);
        let since = LogCursor::at_end(dir.path());
        let opened = Gates::open_gate(
            dir.path(),
            phase,
            Stage::Code,
            GateKind::HumanNeeded,
            "a gate",
        )
        .expect("open the gate");
        let response = GateResponse {
            approved: true,
            abort: false,
            note: None,
            responded_by: Some("tester".to_string()),
        };
        Gates::answer(dir.path(), phase, Stage::Code, &opened.gate_id, &response)
            .expect("write the answer");
        (dir, phase, opened.gate_id, since)
    }

    fn confirmation(pickup: Pickup) -> Confirmation {
        Confirmation::new(
            "answer \"execute\"".to_string(),
            Stage::Code,
            GateId::parse(GATE).expect("a gate id"),
            pickup,
        )
    }

    #[test]
    fn an_answer_claimed_before_the_post_write_check_reads_as_taken() {
        let (dir, phase, gate, since) = answered_gate_with_no_waiter();
        Gates::claim(dir.path(), phase, Stage::Code, &gate).expect("claim the answer");
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate, &since),
            Pickup::Live,
            "a claimed answer with its waiter gone was read as no waiter"
        );
    }

    #[test]
    fn an_answer_resolved_before_the_post_write_check_reads_as_taken() {
        let (dir, phase, gate, since) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            "gate_resolved",
            serde_json::json!({ "stage": "code", "gate_id": gate.as_str() }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate, &since),
            Pickup::Live,
            "a resolved answer with no claim file and its waiter gone was read as no waiter"
        );
    }

    /// #554: a question's server finishes its waiter, closes the gate and records
    /// `question_answered`, never `gate_resolved`; an answer it took before the
    /// post-write check is taken.
    #[test]
    fn a_question_answered_before_the_post_write_check_reads_as_taken() {
        let (dir, phase, gate, since) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            events::QUESTION_ANSWERED,
            serde_json::json!({ "stage": "code", "gate_id": gate.as_str() }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate, &since),
            Pickup::Live,
            "a question its server answered, with no claim file and its waiter gone, was read as no waiter"
        );
    }

    /// #554: a later `question_answered` (a rule or auto-answer records one with no
    /// `gate_id`) does not hide the one that took this gate's answer.
    #[test]
    fn a_later_question_answered_does_not_hide_this_gates() {
        let (dir, phase, gate, since) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            events::QUESTION_ANSWERED,
            serde_json::json!({ "stage": "code", "gate_id": gate.as_str() }),
        );
        events::emit(
            dir.path(),
            phase,
            events::QUESTION_ANSWERED,
            serde_json::json!({ "stage": "code", "policy": "rule" }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate, &since),
            Pickup::Live,
            "a later question_answered hid the one that took this gate's answer"
        );
    }

    /// #554, #560: the question's server finishes its waiter and removes the claim
    /// before it records `question_answered`; an event that lands after a check missed
    /// it is still this answer's pickup. The writer appends only once the reader's
    /// first check has missed (the reader releases it through a channel and waits for
    /// its append), so no timing decides the order; the bound is far longer than the
    /// test, and the pickup is found on the second check. Control: with a zero bound
    /// (a one-shot check) the same sequence reads as no waiter.
    #[test]
    fn a_question_answered_after_the_first_missed_check_reads_as_taken() {
        for (bound, expected) in [
            (std::time::Duration::ZERO, Pickup::NoWaiter),
            (std::time::Duration::from_secs(120), Pickup::Live),
        ] {
            let (dir, phase, gate, since) = answered_gate_with_no_waiter();
            let root = dir.path().to_path_buf();
            let late = gate.clone();
            let (release, released) = std::sync::mpsc::channel::<()>();
            let (appended, wait_appended) = std::sync::mpsc::channel::<()>();
            let writer = std::thread::spawn(move || {
                released.recv().expect("the reader's first miss");
                events::emit(
                    &root,
                    phase,
                    events::QUESTION_ANSWERED,
                    serde_json::json!({ "stage": "code", "gate_id": late.as_str() }),
                );
                appended.send(()).expect("tell the reader");
            });
            let mut misses = 0;
            let pickup = pickup_within(
                (dir.path(), phase, Stage::Code, &gate),
                &since,
                bound,
                &mut Vec::new(),
                &mut || {
                    misses += 1;
                    if misses == 1 {
                        release.send(()).expect("release the writer");
                        wait_appended.recv().expect("the writer's append");
                    }
                },
            );
            writer.join().expect("the event writer");
            assert_eq!(
                (pickup, misses),
                (expected, 1),
                "bound {bound:?}: (pickup, checks that missed) for a question_answered \
                 appended after the first miss"
            );
        }
    }

    /// #554: a line of the event log that is not UTF-8 does not hide the event that
    /// took this gate's answer.
    #[test]
    fn a_non_utf8_log_line_does_not_hide_this_gates_question_answered() {
        let (dir, phase, gate, since) = answered_gate_with_no_waiter();
        let log = events::events_path(dir.path());
        let mut bytes = std::fs::read(&log).unwrap_or_default();
        bytes.extend_from_slice(b"\xff\xfe torn\n");
        std::fs::write(&log, bytes).expect("write a torn line");
        events::emit(
            dir.path(),
            phase,
            events::QUESTION_ANSWERED,
            serde_json::json!({ "stage": "code", "gate_id": gate.as_str() }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate, &since),
            Pickup::Live,
            "a non-UTF-8 line hid the question_answered that took this gate's answer"
        );
    }

    /// #554 control: `question_answered` for another gate is not this answer's pickup.
    #[test]
    fn a_question_answered_for_another_gate_reads_as_no_waiter() {
        let (dir, phase, gate, since) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            events::QUESTION_ANSWERED,
            serde_json::json!({ "stage": "code", "gate_id": "00000000000000b2" }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate, &since),
            Pickup::NoWaiter,
            "another gate's question_answered read as this answer's pickup"
        );
    }

    /// #559: a question's server records `question_closed`, not `question_answered`,
    /// for an abort it took, so `gate abort` reads it as taken at the first check
    /// (a zero bound: no re-check). Controls: another gate's `question_closed` is not
    /// this answer's pickup, and neither is this gate's with any other reason (a
    /// question that timed out, or ended with its run, took no answer).
    #[test]
    fn a_question_closed_for_this_gate_reads_as_taken_at_the_first_check() {
        const OTHER: &str = "00000000000000b2";
        let at_once = std::time::Duration::ZERO;
        for (names_this_gate, reason, expected) in [
            (false, "aborted_by_operator", Pickup::NoWaiter),
            (true, "aborted_by_operator", Pickup::Live),
            (true, "timed_out", Pickup::NoWaiter),
            (true, "run_stopped", Pickup::NoWaiter),
        ] {
            let (dir, phase, gate, since) = answered_gate_with_no_waiter();
            let named = if names_this_gate {
                gate.as_str()
            } else {
                OTHER
            };
            events::emit(
                dir.path(),
                phase,
                events::QUESTION_CLOSED,
                serde_json::json!({ "stage": "code", "gate_id": named, "reason": reason }),
            );
            assert_eq!(
                pickup_within(
                    (dir.path(), phase, Stage::Code, &gate),
                    &since,
                    at_once,
                    &mut Vec::new(),
                    &mut || {}
                ),
                expected,
                "question_closed naming this gate: {names_this_gate}, reason {reason}"
            );
        }
    }

    /// #559: the log is read from the cursor taken before the answer, not from byte 0:
    /// a record before the cursor is not this answer's pickup, the same record after it
    /// is. A cursor that no longer holds (the log was replaced) reads the log whole.
    #[test]
    fn the_log_is_read_from_the_pre_answer_cursor() {
        let at_once = std::time::Duration::ZERO;
        let (dir, phase, gate, _before_everything) = answered_gate_with_no_waiter();
        let resolved = serde_json::json!({ "stage": "code", "gate_id": gate.as_str() });
        events::emit(dir.path(), phase, "gate_resolved", resolved.clone());
        let since = LogCursor::at_end(dir.path());
        let at = (dir.path(), phase, Stage::Code, &gate);
        assert_eq!(
            pickup_within(at, &since, at_once, &mut Vec::new(), &mut || {}),
            Pickup::NoWaiter,
            "a record before the pre-answer cursor was read as this answer's pickup"
        );
        events::emit(dir.path(), phase, "gate_resolved", resolved);
        assert_eq!(
            pickup_within(at, &since, at_once, &mut Vec::new(), &mut || {}),
            Pickup::Live,
            "a record after the pre-answer cursor was not read"
        );

        let log = events::events_path(dir.path());
        let bytes = std::fs::read(&log).expect("read the log");
        let first_line_end = bytes.iter().position(|byte| *byte == b'\n').unwrap() + 1;
        // A blank line, then only the record from before the cursor.
        let mut changed = b"\n".to_vec();
        changed.extend_from_slice(&bytes[..first_line_end]);
        std::fs::write(&log, changed).expect("rewrite the log");
        let stale = since;
        assert_eq!(
            stale.read_offset(dir.path()),
            0,
            "a cursor whose prefix changed must restart at byte 0"
        );
        assert_eq!(
            pickup_within(at, &stale, at_once, &mut Vec::new(), &mut || {}),
            Pickup::Live,
            "a log changed before the cursor was not read whole"
        );
    }

    /// #559, #560: a waiter registration that cannot be probed is warned about once per
    /// call, however many checks the call makes. The number of checks is counted, not
    /// timed: the bound is far longer than the test, two checks miss (each probes the
    /// registration, and fails), then the claim is published so the third check, which
    /// probes it again, ends the call. Three failed probes, one warning.
    #[test]
    fn a_failing_waiter_probe_is_warned_about_once_per_call() {
        let (dir, phase, gate, since) = answered_gate_with_no_waiter();
        let waiter = Gates::waiter_path(dir.path(), phase, Stage::Code, &gate);
        // A symlink to itself: opening it fails with ELOOP, which is not "missing".
        std::os::unix::fs::symlink(&waiter, &waiter).expect("plant an unprobeable registration");
        assert!(
            Gates::waiter_status(dir.path(), phase, Stage::Code, &gate).is_err(),
            "the fixture's registration must fail the probe"
        );
        let mut err = Vec::new();
        let mut misses = 0;
        let pickup = pickup_within(
            (dir.path(), phase, Stage::Code, &gate),
            &since,
            std::time::Duration::from_secs(120),
            &mut err,
            &mut || {
                misses += 1;
                if misses == 2 {
                    Gates::claim(dir.path(), phase, Stage::Code, &gate).expect("claim the answer");
                }
            },
        );
        assert_eq!(
            (pickup, misses),
            (Pickup::Live, 2),
            "two checks miss, each after a failed probe, and the third finds the claim"
        );
        let err = String::from_utf8(err).expect("utf-8 warnings");
        assert_eq!(
            err.matches("could not probe the waiter registration")
                .count(),
            1,
            "three failed probes must print one warning:\n{err}"
        );
        assert!(err.contains(gate.as_str()), "{err}");
    }

    /// #560 (review round 2): the bound `gate answer` really uses, through
    /// [`pickup_after_write`] itself. An answer nothing took reads as no waiter only
    /// after the whole production bound has been re-checked. The elapsed time is
    /// asserted from below only, so a loaded machine cannot fail it.
    #[test]
    fn the_verbs_own_check_rechecks_for_the_production_bound() {
        let (dir, phase, gate, since) = answered_gate_with_no_waiter();
        let started = std::time::Instant::now();
        let pickup = pickup_after_write(dir.path(), phase, Stage::Code, &gate, &since);
        let elapsed = started.elapsed();
        assert_eq!(pickup, Pickup::NoWaiter, "nothing took this answer");
        assert!(
            elapsed >= PICKUP_RECHECK_BOUND,
            "pickup_after_write read no waiter after {elapsed:?}, before its \
             {PICKUP_RECHECK_BOUND:?} bound: it did not re-check for the production bound"
        );
    }

    /// #560 (review round 1): every other test passes its own bound to
    /// [`pickup_within`], so nothing else would notice the bound `gate answer` really
    /// uses being cut to nothing. This is a direct assertion on the two constants: the
    /// production bound must leave room for several re-checks after the first miss.
    #[test]
    fn the_production_bound_leaves_room_for_several_rechecks() {
        let bound = std::hint::black_box(PICKUP_RECHECK_BOUND);
        let tick = std::hint::black_box(PICKUP_RECHECK_TICK);
        assert!(!tick.is_zero(), "a zero tick is a busy loop");
        assert!(
            bound >= tick * 4,
            "the production re-check bound ({bound:?}) allows fewer than four {tick:?} ticks, \
             so a pickup that lands just after the first miss is read as no waiter"
        );
    }

    #[test]
    fn an_answer_nobody_claimed_with_no_waiter_reads_as_no_waiter() {
        let (dir, phase, gate, since) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            "gate_resolved",
            serde_json::json!({ "stage": "code", "gate_id": "another-gate" }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate, &since),
            Pickup::NoWaiter,
            "an answer with no waiter, no claim and no resolution of its gate read as taken"
        );
    }

    #[test]
    fn the_line_puts_the_confirmation_first_and_the_follow_clause_second() {
        let line = line(
            PhaseId::new(PHASE),
            &confirmation(Pickup::Live),
            "phase 7: still running in code — call `devflow wait --phase 7` again",
        );
        assert_eq!(
            line,
            "phase 7: answer \"execute\" taken at the code gate 00000000000000a1; still running in code — \
             call `devflow wait --phase 7` again"
        );
    }

    /// The no-waiter line at the formatter. The branch is reachable from the CLI only in
    /// the window between `refuse_a_gate_with_no_waiter` and the post-write check (both
    /// read the waiter); its print-and-exit-1 is covered by
    /// `print_and_exit_with_no_waiter_prints_the_repair_and_exits_1`, and the CLI's
    /// refusal path by `ask_e2e`'s refused-approve control.
    #[test]
    fn a_written_answer_with_no_waiter_names_the_repair_and_no_still_running_clause() {
        let line = no_waiter_line(PhaseId::new(PHASE), &confirmation(Pickup::NoWaiter));
        assert_eq!(line.lines().count(), 1, "{line}");
        assert!(line.contains("no registered waiter will act"), "{line}");
        assert!(line.contains("devflow resume --phase 7"), "{line}");
        assert!(!line.contains("still running"), "{line}");
    }

    /// 55.2 D-18: a written answer nothing will act on says nothing about Jev, since the
    /// question may be asked again, and nothing about recalibration. Control: the line of
    /// a taken answer names the pick.
    #[test]
    fn a_written_answer_with_no_waiter_does_not_name_jevs_pick() {
        let dir = tempfile::tempdir().expect("scratch project");
        let line_of = |pickup| {
            let confirmation = confirmation(pickup).with_jev(Some(ScoredAnswer {
                pick: "agrees with Jev".to_string(),
                recalibrates: Some(RecalibratingQuestion {
                    run_id: "run".to_string(),
                    question_id: "question".to_string(),
                }),
            }));
            let now = std::time::Instant::now();
            let phase = PhaseId::new(PHASE);
            answered_line(
                dir.path(),
                phase,
                &confirmation,
                &WaitFrom::Now,
                now,
                &mut |_| {},
            )
            .0
        };
        let line = line_of(Pickup::NoWaiter);
        assert!(line.contains("no registered waiter will act"), "{line}");
        assert!(
            !line.contains("Jev") && !line.contains("recalibration"),
            "{line}"
        );
        let control = line_of(Pickup::Live);
        assert!(control.contains("(agrees with Jev) taken at"), "{control}");
        assert!(control.contains("recalibration"), "{control}");
    }

    /// `print_and_exit` with a written answer nothing will act on prints the no-waiter
    /// line and exits the process with 1 (#526 item 2). It exits, so it runs in a child
    /// with `--nocapture`: captured output would be lost at the exit.
    #[test]
    fn print_and_exit_with_no_waiter_prints_the_repair_and_exits_1() {
        const NAME: &str =
            "verb_line::tests::print_and_exit_with_no_waiter_prints_the_repair_and_exits_1";
        if std::env::var_os(devflow_core::test_support::CHILD_TEST_ENV).is_some() {
            let (dir, phase, _gate, _since) = answered_gate_with_no_waiter();
            let _ = print_and_exit(
                dir.path(),
                phase,
                Some((confirmation(Pickup::NoWaiter), WaitFrom::Now)),
            );
            panic!("print_and_exit returned for an answer with no waiter");
        }
        // The child exits before its fixture's TempDir drops; its TMPDIR is a scratch
        // directory this parent owns, so the leftover goes with it.
        let scratch = tempfile::tempdir().expect("scratch for the child's temp files");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([NAME, "--exact", "--test-threads=1", "--nocapture"])
            .env(devflow_core::test_support::CHILD_TEST_ENV, NAME)
            .env("TMPDIR", scratch.path())
            .output()
            .expect("run the child test");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let context = format!("\n--- child stdout ---\n{stdout}\n--- child stderr ---\n{stderr}");
        assert_eq!(output.status.code(), Some(1), "{context}");
        assert!(
            stdout
                .lines()
                .any(|line| line.contains("no registered waiter will act")
                    && line.contains("devflow resume --phase")),
            "no stdout line names the repair{context}"
        );
        assert!(
            !stdout.lines().any(|line| line.contains("still running")),
            "a stdout line carries a still-running clause{context}"
        );
    }

    #[test]
    fn an_answer_echo_is_one_line_for_empty_and_multiline_text() {
        let empty = answer_taken(&QuestionChoice::Text {
            text: String::new(),
        });
        assert_eq!(empty, "answer \"\"");
        let multiline = answer_taken(&QuestionChoice::Text {
            text: "first\nsecond\tthird\r\u{1b}[2J".to_string(),
        });
        assert_eq!(multiline.lines().count(), 1, "{multiline:?}");
        assert!(
            !multiline.chars().any(char::is_control),
            "control characters survived: {multiline:?}"
        );
        let long = answer_taken(&QuestionChoice::Text {
            text: "x".repeat(200),
        });
        let echo = long
            .strip_prefix("answer \"")
            .and_then(|rest| rest.strip_suffix('"'))
            .expect("the echo is quoted");
        assert!(echo.ends_with('…'), "{long}");
        assert_eq!(echo.chars().count(), ANSWER_ECHO_CHARS + 1, "{long}");
    }
}
