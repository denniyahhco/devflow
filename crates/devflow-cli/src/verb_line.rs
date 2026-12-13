//! The one line an answering gate verb prints (#475, D-13; 54.3 D-04).
//!
//! `gate answer`, `gate approve` and `gate reject` each print exactly one stdout line:
//! the answer taken first (`<answer> taken at the <stage> gate <id>`), then, after
//! one `; `, the run's next stop as `devflow wait` reports it, which names the
//! command to call next. The gate answered is named only as the answer taken, never
//! as the run's next stop. When the answer was written but no waiter will act, the
//! line names the repair instead of a follow, and the verb exits 1. `gate abort`
//! keeps its own report and does not come here.

use crate::CliError;
use crate::wait::{self, WaitFrom};
use devflow_core::events;
use devflow_core::gates::{GateId, Gates};
use devflow_core::phase_id::PhaseId;
use devflow_core::question::QuestionChoice;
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
        }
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

/// The confirmation's opening: `phase N: <taken> taken at the <stage> gate <id>`.
fn confirmation_clause(phase: PhaseId, confirmation: &Confirmation) -> String {
    format!(
        "phase {phase}: {} taken at the {} gate {}",
        confirmation.taken, confirmation.stage, confirmation.gate_id
    )
}

/// The verb's one line: the confirmation, `; `, then `follow_line` without its leading
/// `phase N: `.
pub(crate) fn line(phase: PhaseId, confirmation: &Confirmation, follow_line: &str) -> String {
    let prefix = format!("phase {phase}: ");
    let rest = follow_line.strip_prefix(&prefix).unwrap_or(follow_line);
    format!("{}; {rest}", confirmation_clause(phase, confirmation))
}

/// The verb's one line when the answer was written but no waiter will act: the
/// confirmation, then the repair. It has no still-running clause.
pub(crate) fn no_waiter_line(phase: PhaseId, confirmation: &Confirmation) -> String {
    format!(
        "{}; no registered waiter will act on it: {}",
        confirmation_clause(phase, confirmation),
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
/// when that append fails), or the phase's log has a `gate_resolved` or
/// `question_answered` naming `gate`; NoWaiter only when none holds for
/// [`PICKUP_RECHECK_BOUND`] (#554). A waiter
/// probe error is printed to stderr and counts as not live.
pub(crate) fn pickup_after_write(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate: &GateId,
) -> Pickup {
    let taken = || {
        crate::commands::waiter_is_live(project_root, phase, stage, gate)
            || Gates::claim_path(project_root, phase, stage, gate).exists()
            || crate::ask_server::pickup_receipt_path(project_root, phase, stage, gate).exists()
            || resolved(project_root, phase, gate)
    };
    // #554: a question's server removes its claim before it records
    // `question_answered`, so a check in that gap is repeated within a short bound
    // before it reads as no waiter.
    let deadline = std::time::Instant::now() + PICKUP_RECHECK_BOUND;
    loop {
        if taken() {
            return Pickup::Live;
        }
        if std::time::Instant::now() >= deadline {
            return Pickup::NoWaiter;
        }
        std::thread::sleep(PICKUP_RECHECK_TICK);
    }
}

/// How long [`pickup_after_write`] keeps re-checking before it reads no waiter (#554).
const PICKUP_RECHECK_BOUND: std::time::Duration = std::time::Duration::from_secs(1);

/// The pause between [`pickup_after_write`]'s checks.
const PICKUP_RECHECK_TICK: std::time::Duration = std::time::Duration::from_millis(50);

/// Whether any `gate_resolved` or `question_answered` event of `phase` names `gate` (a
/// question's server records `question_answered`, never `gate_resolved`, and a later
/// rule or auto-answer `question_answered` carries no `gate_id`, #554). An unreadable
/// log reads as no such event; a line that is not JSON (or not UTF-8) is skipped.
fn resolved(project_root: &Path, phase: PhaseId, gate: &GateId) -> bool {
    let Ok(log) = std::fs::read(events::events_path(project_root)) else {
        return false;
    };
    log.split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
        .any(|event| {
            phase.matches_json(event.get("phase"))
                && matches!(
                    event["event"].as_str(),
                    Some("gate_resolved" | events::QUESTION_ANSWERED)
                )
                && event["gate_id"] == gate.as_str()
        })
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
    let (text, code) = match confirmation.pickup {
        Pickup::NoWaiter => (no_waiter_line(phase, &confirmation), 1),
        Pickup::Live => {
            let outcome = wait::wait(
                root,
                phase,
                &from,
                std::time::Instant::now() + wait::WAIT_BOUND,
            );
            (line(phase, &confirmation, &outcome.line), outcome.code)
        }
    };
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
    /// claim, which each test adds or leaves out.
    fn answered_gate_with_no_waiter() -> (tempfile::TempDir, PhaseId, GateId) {
        let dir = tempfile::tempdir().expect("scratch project");
        let phase = PhaseId::new(PHASE);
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
        (dir, phase, opened.gate_id)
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
        let (dir, phase, gate) = answered_gate_with_no_waiter();
        Gates::claim(dir.path(), phase, Stage::Code, &gate).expect("claim the answer");
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate),
            Pickup::Live,
            "a claimed answer with its waiter gone was read as no waiter"
        );
    }

    #[test]
    fn an_answer_resolved_before_the_post_write_check_reads_as_taken() {
        let (dir, phase, gate) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            "gate_resolved",
            serde_json::json!({ "stage": "code", "gate_id": gate.as_str() }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate),
            Pickup::Live,
            "a resolved answer with no claim file and its waiter gone was read as no waiter"
        );
    }

    /// #554: a question's server finishes its waiter, closes the gate and records
    /// `question_answered`, never `gate_resolved`; an answer it took before the
    /// post-write check is taken.
    #[test]
    fn a_question_answered_before_the_post_write_check_reads_as_taken() {
        let (dir, phase, gate) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            events::QUESTION_ANSWERED,
            serde_json::json!({ "stage": "code", "gate_id": gate.as_str() }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate),
            Pickup::Live,
            "a question its server answered, with no claim file and its waiter gone, was read as no waiter"
        );
    }

    /// #554: a later `question_answered` (a rule or auto-answer records one with no
    /// `gate_id`) does not hide the one that took this gate's answer.
    #[test]
    fn a_later_question_answered_does_not_hide_this_gates() {
        let (dir, phase, gate) = answered_gate_with_no_waiter();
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
            pickup_after_write(dir.path(), phase, Stage::Code, &gate),
            Pickup::Live,
            "a later question_answered hid the one that took this gate's answer"
        );
    }

    /// #554: the question's server finishes its waiter and removes the claim before it
    /// records `question_answered`; an event that lands within the post-write check's
    /// bound is still this answer's pickup.
    #[test]
    fn a_question_answered_just_after_the_post_write_check_starts_reads_as_taken() {
        let (dir, phase, gate) = answered_gate_with_no_waiter();
        let root = dir.path().to_path_buf();
        let late = gate.clone();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            events::emit(
                &root,
                phase,
                events::QUESTION_ANSWERED,
                serde_json::json!({ "stage": "code", "gate_id": late.as_str() }),
            );
        });
        let pickup = pickup_after_write(dir.path(), phase, Stage::Code, &gate);
        writer.join().expect("the event writer");
        assert_eq!(
            pickup,
            Pickup::Live,
            "a question_answered that landed 200 ms into the check was read as no waiter"
        );
    }

    /// #554: a line of the event log that is not UTF-8 does not hide the event that
    /// took this gate's answer.
    #[test]
    fn a_non_utf8_log_line_does_not_hide_this_gates_question_answered() {
        let (dir, phase, gate) = answered_gate_with_no_waiter();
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
            pickup_after_write(dir.path(), phase, Stage::Code, &gate),
            Pickup::Live,
            "a non-UTF-8 line hid the question_answered that took this gate's answer"
        );
    }

    /// #554 control: `question_answered` for another gate is not this answer's pickup.
    #[test]
    fn a_question_answered_for_another_gate_reads_as_no_waiter() {
        let (dir, phase, gate) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            events::QUESTION_ANSWERED,
            serde_json::json!({ "stage": "code", "gate_id": "00000000000000b2" }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate),
            Pickup::NoWaiter,
            "another gate's question_answered read as this answer's pickup"
        );
    }

    #[test]
    fn an_answer_nobody_claimed_with_no_waiter_reads_as_no_waiter() {
        let (dir, phase, gate) = answered_gate_with_no_waiter();
        events::emit(
            dir.path(),
            phase,
            "gate_resolved",
            serde_json::json!({ "stage": "code", "gate_id": "another-gate" }),
        );
        assert_eq!(
            pickup_after_write(dir.path(), phase, Stage::Code, &gate),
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

    /// `print_and_exit` with a written answer nothing will act on prints the no-waiter
    /// line and exits the process with 1 (#526 item 2). It exits, so it runs in a child
    /// with `--nocapture`: captured output would be lost at the exit.
    #[test]
    fn print_and_exit_with_no_waiter_prints_the_repair_and_exits_1() {
        const NAME: &str =
            "verb_line::tests::print_and_exit_with_no_waiter_prints_the_repair_and_exits_1";
        if std::env::var_os(devflow_core::test_support::CHILD_TEST_ENV).is_some() {
            let (dir, phase, _gate) = answered_gate_with_no_waiter();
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
