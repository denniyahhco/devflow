//! The runner's stop record (#527, D-08, D-34): the runner records its stop in the
//! state before it claims a clean stop. It exits [`STOPPED_EXIT_CODE`] (143, the
//! unit's `SuccessExitStatus`) only for a stop that is on disk, and never for a stop
//! that is not: that one exits [`STOP_UNRECORDED_EXIT_CODE`], which the unit's manager
//! counts as a failure, and leaves a `runner_stop_unrecorded` event naming why.

use crate::CliError;
use devflow_core::phase_id::PhaseId;
use devflow_core::stop::{STOPPED_EXIT_CODE, StopSource};
use devflow_core::{events, workflow};
use std::path::Path;
use tracing::info;

/// The exit code of a runner whose stop could not be recorded (#527, D-08): not
/// `SuccessExitStatus`, so the unit's manager counts the run as failed.
pub(crate) const STOP_UNRECORDED_EXIT_CODE: i32 = 1;

/// What [`record_runner_stop`] did with the runner's stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StopRecord {
    /// This call wrote `stopped` into the state.
    Recorded,
    /// The state already read stopped (a safe point recorded it); nothing was written.
    AlreadyRecorded,
    /// No state file exists (the run was removed, by `discard` for one), so there is no
    /// run whose stop could be lost (D-42.2).
    NoRun,
    /// The stop is not on disk: the state did not load, or the write failed. Holds the
    /// error's text.
    NotRecorded(String),
}

/// The runner's exit code for a stop recorded as `record`: [`STOPPED_EXIT_CODE`] when
/// the stop is on disk or there is no run to hold it, [`STOP_UNRECORDED_EXIT_CODE`]
/// otherwise.
pub(crate) fn exit_code(record: &StopRecord) -> i32 {
    match record {
        StopRecord::Recorded | StopRecord::AlreadyRecorded | StopRecord::NoRun => STOPPED_EXIT_CODE,
        StopRecord::NotRecorded(_) => STOP_UNRECORDED_EXIT_CODE,
    }
}

/// Record a stop the runner's token took (D-05): `stopped` with
/// [`runner_stop_reason`](crate::pipeline_launch::runner_stop_reason), and a
/// `runner_stopped` event. A state that already reads stopped (a safe point's
/// `record_advance_stop` wrote it) keeps its reason and is [`StopRecord::AlreadyRecorded`];
/// an absent state is [`StopRecord::NoRun`]. A state that does not load, or a write that
/// fails, is [`StopRecord::NotRecorded`], with a `runner_stop_unrecorded` event and a
/// line on stderr (#527, D-08).
pub(crate) fn record_runner_stop(
    project_root: &Path,
    phase: PhaseId,
    source: Option<StopSource>,
) -> StopRecord {
    let reason = crate::pipeline_launch::runner_stop_reason(source);
    let (stage, launch_id) = match workflow::load_state(project_root, phase) {
        Ok(state) if state.stopped => {
            info!(
                "phase {phase}: the stop is already recorded ({:?})",
                state.stop_reason
            );
            return StopRecord::AlreadyRecorded;
        }
        Ok(state) => (state.stage, state.launch_id),
        Err(workflow::WorkflowError::MissingState(path)) => {
            info!(
                "phase {phase}: no state to record the stop in ({})",
                path.display()
            );
            return StopRecord::NoRun;
        }
        Err(err) => {
            return not_recorded(project_root, phase, None, None, &reason, err.to_string());
        }
    };
    let written = workflow::update_state(project_root, phase, |state| {
        if let Some(fault) = stop_write_fault() {
            return Err(CliError::Message(fault));
        }
        state.stopped = true;
        state.stop_reason = Some(reason.clone());
        Ok::<(), CliError>(())
    });
    match written {
        Ok(_) => {}
        // Removed between the load and the write: no run whose stop could be lost.
        Err(CliError::Workflow(workflow::WorkflowError::MissingState(path))) => {
            info!(
                "phase {phase}: the state was removed before the stop was written ({})",
                path.display()
            );
            return StopRecord::NoRun;
        }
        Err(err) => {
            return not_recorded(
                project_root,
                phase,
                Some(stage.to_string()),
                launch_id,
                &reason,
                err.to_string(),
            );
        }
    }
    events::emit(
        project_root,
        phase,
        "runner_stopped",
        serde_json::json!({
            "stage": stage.to_string(),
            "reason": reason,
            "launch_id": launch_id,
        }),
    );
    eprintln!("phase {phase}: {reason}");
    StopRecord::Recorded
}

/// A stop that is not on disk: a `runner_stop_unrecorded` event naming the stage (when
/// the state loaded), the stop reason, the error and the launch id (when known), and a
/// line on stderr. Never a `runner_stopped` event.
fn not_recorded(
    project_root: &Path,
    phase: PhaseId,
    stage: Option<String>,
    launch_id: Option<String>,
    reason: &str,
    error: String,
) -> StopRecord {
    events::emit(
        project_root,
        phase,
        "runner_stop_unrecorded",
        serde_json::json!({
            "stage": stage,
            "reason": reason,
            "error": error,
            "launch_id": launch_id,
        }),
    );
    eprintln!(
        "phase {phase}: the stop ({reason}) was not recorded: {error}; the runner exits \
         {STOP_UNRECORDED_EXIT_CODE}"
    );
    StopRecord::NotRecorded(error)
}

/// D-34's fault seam for the stop write: under `#[cfg(test)]`, a set
/// `DEVFLOW_TEST_FAIL_STOP_WRITE` fails the runner's stop-record write before
/// anything is written. The parent test sets it on the runner child it spawns.
#[cfg(test)]
fn stop_write_fault() -> Option<String> {
    std::env::var_os("DEVFLOW_TEST_FAIL_STOP_WRITE")
        .map(|_| "the stop write failed: DEVFLOW_TEST_FAIL_STOP_WRITE is set".to_string())
}

/// The release twin of the fault seam: no fault, ever.
#[cfg(not(test))]
fn stop_write_fault() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::mode::Mode;
    use devflow_core::state::{AgentKind, State};

    /// The run's events named `name`.
    fn events_named(root: &Path, name: &str) -> Vec<serde_json::Value> {
        std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|event| event["event"].as_str() == Some(name))
            .collect()
    }

    /// #527 (D-08, D-42.2): only a stop on disk, or no run to hold one, exits 143; a
    /// stop that is not recorded exits STOP_UNRECORDED_EXIT_CODE.
    #[test]
    fn only_a_recorded_stop_exits_143() {
        let rows = [
            (StopRecord::Recorded, STOPPED_EXIT_CODE),
            (StopRecord::AlreadyRecorded, STOPPED_EXIT_CODE),
            (StopRecord::NoRun, STOPPED_EXIT_CODE),
            (
                StopRecord::NotRecorded("the write failed".to_string()),
                STOP_UNRECORDED_EXIT_CODE,
            ),
        ];
        for (record, expected) in rows {
            assert_eq!(exit_code(&record), expected, "{record:?}");
        }
        assert_eq!((STOPPED_EXIT_CODE, STOP_UNRECORDED_EXIT_CODE), (143, 1));
    }

    /// A state a safe point already stopped is `AlreadyRecorded`, and its file is not
    /// rewritten.
    #[test]
    fn a_stop_already_recorded_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5807);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
        state.stopped = true;
        state.stop_reason = Some("stopped at a safe point".to_string());
        workflow::save_state(&state).unwrap();
        let path = workflow::state_path(root, phase);
        let before = std::fs::read(&path).unwrap();
        let record = record_runner_stop(root, phase, None);
        assert_eq!(record, StopRecord::AlreadyRecorded);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the state file was rewritten"
        );
        assert!(events_named(root, "runner_stopped").is_empty());
        assert!(events_named(root, "runner_stop_unrecorded").is_empty());
    }

    /// A state file that does not parse is `NotRecorded`, with one
    /// `runner_stop_unrecorded` event.
    #[test]
    fn an_unloadable_state_is_not_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5808);
        let path = workflow::state_path(root, phase);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        let record = record_runner_stop(root, phase, None);
        assert!(
            matches!(record, StopRecord::NotRecorded(_)),
            "an unloadable state read as {record:?}"
        );
        assert_eq!(exit_code(&record), STOP_UNRECORDED_EXIT_CODE);
        let unrecorded = events_named(root, "runner_stop_unrecorded");
        assert_eq!(unrecorded.len(), 1, "{unrecorded:?}");
        assert!(
            unrecorded[0]["error"]
                .as_str()
                .is_some_and(|e| !e.is_empty()),
            "{}",
            unrecorded[0]
        );
        assert!(events_named(root, "runner_stopped").is_empty());
    }

    /// No state file is `NoRun`, and no event is appended.
    #[test]
    fn a_missing_state_is_no_run() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5809);
        let record = record_runner_stop(root, phase, None);
        assert_eq!(record, StopRecord::NoRun);
        assert!(
            std::fs::read_to_string(devflow_core::events::events_path(root))
                .unwrap_or_default()
                .is_empty(),
            "an event was appended for a run that does not exist"
        );
    }
}
