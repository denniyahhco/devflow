//! End-to-end proof of #495 (D-14): a verb whose stdout closes early ends quietly. It
//! prints no `panicked` text, dies by no signal, finishes its work and exits with the
//! status it gives with stdout open.
//!
//! A closed stdout here is the write end of a pipe whose read end was dropped before
//! the spawn, so every write fails with EPIPE: there is no race with a reader closing.
//! The verbs live in the `devflow` binary crate, so these drive the compiled binary,
//! like every other devflow-cli integration test.

mod common;

use devflow_core::gates::{GateId, GateKind, Gates};
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

/// D-02: the window a harness hands commands back after.
const HARNESS_WINDOW: Duration = Duration::from_secs(10);

/// The write end of a pipe nobody reads: every write to it fails with EPIPE.
fn closed_stdout() -> std::io::PipeWriter {
    let (reader, writer) = std::io::pipe().expect("open a pipe");
    drop(reader);
    writer
}

/// The exit code, signal, stdout and stderr of `output`, for a failure message.
fn describe(output: &Output) -> String {
    format!(
        "code {:?} signal {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        output.status.signal(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Asserts the closed-stdout run `closed` ended quietly with `control`'s exit code: no
/// signal, no `panicked` in its stderr.
fn assert_ends_quietly(closed: &Output, control: &Output) {
    assert_eq!(
        closed.status.signal(),
        None,
        "the closed-stdout run died by a signal: {}",
        describe(closed)
    );
    assert_eq!(
        closed.status.code(),
        control.status.code(),
        "the closed-stdout run's exit code differs from the stdout-open control's \
         (control: {})\nclosed: {}",
        describe(control),
        describe(closed)
    );
    assert!(
        !String::from_utf8_lossy(&closed.stderr).contains("panicked"),
        "the closed-stdout run panicked: {}",
        describe(closed)
    );
}

/// `devflow status ROOT` under `home`, its stdout closed when `closed`.
fn status_of(home: &common::HermeticHome, root: &Path, closed: bool) -> Output {
    let mut command = common::hermetic_devflow(home);
    command.arg("status").arg(root).current_dir(root);
    if closed {
        command.stdout(closed_stdout()).stderr(Stdio::piped());
    }
    command.output().expect("run devflow status")
}

/// #495 (D-14): `status` with a closed stdout ends quietly, with the exit code of the
/// same `status` with stdout open.
#[test]
fn status_with_a_closed_stdout_ends_quietly() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    // An unloadable state gives status a phase row after its project lines.
    let state = devflow_core::workflow::state_path(&root, PhaseId::new(495));
    std::fs::create_dir_all(state.parent().unwrap()).unwrap();
    std::fs::write(&state, "{ not json").unwrap();

    let control = status_of(&home, &root, false);
    assert!(
        !control.stdout.is_empty(),
        "premise: status prints to stdout: {}",
        describe(&control)
    );
    let closed = status_of(&home, &root, true);
    assert_ends_quietly(&closed, &control);
}

/// A state for `phase` at `stage` under `root`, the baseline captured so it reads as a
/// prepared run, adjusted by `adjust`, saved (gate_verb_line_e2e.rs's `save_run`).
fn save_run(
    root: &Path,
    phase: PhaseId,
    stage: Stage,
    adjust: impl FnOnce(&mut devflow_core::state::State),
) {
    let mut state = devflow_core::state::State::new(
        phase,
        devflow_core::state::AgentKind::Claude,
        devflow_core::mode::Mode::Supervise,
        root.to_path_buf(),
    );
    state.verification_baseline_captured = true;
    state.stage = stage;
    adjust(&mut state);
    devflow_core::workflow::save_state(&state).unwrap();
}

/// A live run of `phase` waiting at a `kind` gate at Validate, whose waiter and runner
/// lock the test holds and whose answer nobody consumes; the gate's id, the waiter's
/// registration and the lock (gate_verb_line_e2e.rs's `planted_validate_gate`).
fn planted_validate_gate(
    root: &Path,
    phase: PhaseId,
    kind: GateKind,
) -> (
    GateId,
    devflow_core::gates::WaiterRegistration,
    devflow_core::liveness::Hold,
) {
    save_run(root, phase, Stage::Validate, |state| {
        state.gate_pending = true
    });
    let (opened, registration) =
        Gates::open_registered(root, phase, Stage::Validate, kind, "a planted gate").unwrap();
    let hold = devflow_core::liveness::claim_runner_lock(root, phase).expect("hold the lock");
    (opened.gate_id, registration, hold)
}

/// `devflow gate approve PHASE --stage validate --gate-id ID --project ROOT` under
/// `home`, its stdout closed when `closed`, run to its end within the harness window
/// plus a margin (killed and reaped past it, as gate_verb_line_e2e.rs's `gate_verb`).
fn approve(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    gate_id: &GateId,
    closed: bool,
) -> Output {
    let phase_arg = phase.to_string();
    let gate_arg = gate_id.to_string();
    let args = [
        "approve",
        phase_arg.as_str(),
        "--stage",
        "validate",
        "--gate-id",
        gate_arg.as_str(),
    ];
    let mut command = common::hermetic_devflow(home);
    command
        .arg("gate")
        .args(args)
        .arg("--project")
        .arg(root)
        .current_dir(root)
        .stderr(Stdio::piped());
    if closed {
        command.stdout(closed_stdout());
    } else {
        command.stdout(Stdio::piped());
    }
    let started = Instant::now();
    let mut child = command.spawn().expect("spawn devflow gate approve");
    while child
        .try_wait()
        .expect("poll devflow gate approve")
        .is_none()
    {
        if started.elapsed() > HARNESS_WINDOW * 2 {
            common::kill_and_reap(&mut child);
            panic!(
                "devflow gate {args:?} did not end within {:?}",
                HARNESS_WINDOW * 2
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child
        .wait_with_output()
        .expect("collect devflow gate approve output")
}

/// #495 (D-14 control): a mutating verb whose stdout is closed still applies its answer.
/// `gate approve` on a live run planted at a Validate gate, its waiter registration and
/// runner lock held by the test, publishes the answer for that gate id and exits with
/// the code of the stdout-open control on a second plant. A gate with no registered
/// waiter is no control: approve writes no answer for it by design.
#[test]
fn gate_approve_with_a_closed_stdout_still_publishes_its_answer() {
    let control_home = common::HermeticHome::new();
    let control_repo = tempfile::tempdir().unwrap();
    let control_root = control_repo.path().canonicalize().unwrap();
    let control_phase = PhaseId::new(495);
    let (control_gate, control_registration, _control_hold) =
        planted_validate_gate(&control_root, control_phase, GateKind::HumanNeeded);
    let control = approve(
        &control_home,
        &control_root,
        control_phase,
        &control_gate,
        false,
    );
    assert!(
        Gates::answer_path(&control_root, control_phase, Stage::Validate, &control_gate).is_file(),
        "premise: the stdout-open control publishes its answer: {}",
        describe(&control)
    );

    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(496);
    let (gate_id, registration, _hold) = planted_validate_gate(&root, phase, GateKind::HumanNeeded);
    let closed = approve(&home, &root, phase, &gate_id, true);
    assert_ends_quietly(&closed, &control);
    assert!(
        !String::from_utf8_lossy(&closed.stderr).contains("no registered waiter"),
        "the planted waiter was not seen: {}",
        describe(&closed)
    );
    assert!(
        Gates::answer_path(&root, phase, Stage::Validate, &gate_id).is_file(),
        "approve with a closed stdout published no answer: {}",
        describe(&closed)
    );
    control_registration.finish();
    registration.finish();
}
