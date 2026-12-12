//! End-to-end proof of #495 (D-14): a verb whose stdout closes early ends quietly. It
//! prints no `panicked` text, dies by no signal, finishes its work and exits with the
//! status it gives with stdout open.
//!
//! A closed stdout here is the write end of a pipe whose read end was dropped before
//! the spawn, so every write fails with EPIPE: there is no race with a reader closing.
//! The verbs live in the `devflow` binary crate, so these drive the compiled binary,
//! like every other devflow-cli integration test.

mod common;

use devflow_core::phase_id::PhaseId;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Output, Stdio};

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
