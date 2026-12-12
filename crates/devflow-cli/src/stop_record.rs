//! The runner's stop record (#527, D-08, D-34): the runner records its stop in the
//! state before it claims a clean stop. It exits [`STOPPED_EXIT_CODE`] (143, the
//! unit's `SuccessExitStatus`) only for a stop that is on disk, and never for a stop
//! that is not: that one exits [`STOP_UNRECORDED_EXIT_CODE`], which the unit's manager
//! counts as a failure, and leaves a `runner_stop_unrecorded` event naming why.
//!
//! #397 (D-07): the record waits at most [`STOP_RECORD_WAIT`] for the phase's state
//! write lock, so a holder that outlives the unit's
//! [`TIMEOUT_STOP_SEC`](crate::service::TIMEOUT_STOP_SEC) cannot keep the runner
//! waiting until the manager's SIGKILL, which would leave the stop recorded nowhere.
//! A held lock ends as an unrecorded stop instead: the state is not written past the
//! holder.
//!
//! The exit status per outcome of the record:
//!
//! - the state write lands, or a safe point already recorded the stop: 143;
//! - no state file ([`StopRecord::NoRun`]): 143;
//! - the state write fails, the state does not load, or the lock stays held past
//!   [`STOP_RECORD_WAIT`]: 1, whether or not the `runner_stop_unrecorded` event could
//!   be appended (the event is best-effort; the non-zero exit is not);
//! - a stop recorded in the state whose `runner_stopped` event cannot be appended: 143
//!   (the state is the record).
//!
//! What survives on disk for an unrecorded stop is the `runner_stop_unrecorded` event
//! when `.devflow/events.jsonl` takes the append, and otherwise only the runner's line
//! on stderr (the journal).
//!
//! [`STOP_RECORD_WAIT`] bounds the wait for the lock only. The write after the lock
//! (temp file, fsync, rename, directory fsync) has no bound of its own: a filesystem
//! that hangs there is ended by the unit's SIGKILL at `TimeoutStopSec`, which systemd
//! records as `Result=timeout`, failing the unit and firing `OnFailure=`.

use crate::CliError;
use devflow_core::phase_id::PhaseId;
use devflow_core::stop::{STOPPED_EXIT_CODE, StopSource};
use devflow_core::{events, workflow};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tracing::info;

/// The exit code of a runner whose stop could not be recorded (#527, D-08): not
/// `SuccessExitStatus`, so the unit's manager counts the run as failed.
pub(crate) const STOP_UNRECORDED_EXIT_CODE: i32 = 1;

/// How long a stop record waits for the phase's state write lock (#397, D-07): the
/// runner's [`record_runner_stop`] and an advance's safe-point
/// [`record_advance_stop`](crate::pipeline_launch::record_advance_stop).
///
/// The unit's SIGKILL at [`TIMEOUT_STOP_SEC`](crate::service::TIMEOUT_STOP_SEC) ends an
/// unbounded wait with nothing recorded, so the stop records are the two writers that
/// bound their wait, unlike `workflow::update_state`'s other writers. Both waits
/// together (an advance's record that times out, then the runner's) fit inside the stop
/// budget's headroom (`pipeline_launch`'s `STOP_HEADROOM`).
pub(crate) const STOP_RECORD_WAIT: Duration = Duration::from_millis(500);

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

/// What [`record_runner_stop`] found under the state write lock.
enum Locked {
    /// `stopped` was written; the stage and launch id of the state written.
    Recorded(String, Option<String>),
    /// The state already read stopped, with this reason; nothing was written.
    AlreadyRecorded(Option<String>),
    /// No state file exists.
    NoRun,
    /// The state file did not load; the load error's text.
    Unloadable(String),
}

/// Record a stop the runner's token took (D-05): `stopped` with
/// [`runner_stop_reason`](crate::pipeline_launch::runner_stop_reason), and a
/// `runner_stopped` event. A state that already reads stopped (a safe point's
/// `record_advance_stop` wrote it) keeps its reason and is [`StopRecord::AlreadyRecorded`];
/// an absent state is [`StopRecord::NoRun`]. A state that does not load, a write that
/// fails, or a state write lock still held after [`STOP_RECORD_WAIT`] (#397) is
/// [`StopRecord::NotRecorded`], with a `runner_stop_unrecorded` event and a line on
/// stderr (#527, D-08).
///
/// The decision is made on the state read under the lock, in one bounded
/// `workflow::update_state_with_within` call. The lock-free read before it only names
/// the stage and launch id in an unrecorded stop's event.
pub(crate) fn record_runner_stop(
    project_root: &Path,
    phase: PhaseId,
    source: Option<StopSource>,
) -> StopRecord {
    let reason = crate::pipeline_launch::runner_stop_reason(source);
    let (stage, launch_id) = match workflow::load_state(project_root, phase) {
        Ok(state) => (Some(state.stage.to_string()), state.launch_id),
        Err(_) => (None, None),
    };
    let locked =
        workflow::update_state_with_within(project_root, phase, STOP_RECORD_WAIT, |existing| {
            if let Some(fault) = stop_write_fault() {
                return Err(CliError::Message(fault));
            }
            Ok::<_, CliError>(match existing {
                workflow::Existing::Loaded(state) if state.stopped => {
                    (None, Locked::AlreadyRecorded(state.stop_reason))
                }
                workflow::Existing::Loaded(mut state) => {
                    state.stopped = true;
                    state.stop_reason = Some(reason.clone());
                    let written =
                        Locked::Recorded(state.stage.to_string(), state.launch_id.clone());
                    (Some(state), written)
                }
                workflow::Existing::Missing => (None, Locked::NoRun),
                workflow::Existing::Unloadable(err) => (None, Locked::Unloadable(err.to_string())),
            })
        });
    let (stage, launch_id) = match locked {
        Ok(Locked::Recorded(stage, launch_id)) => (stage, launch_id),
        Ok(Locked::AlreadyRecorded(stop_reason)) => {
            info!("phase {phase}: the stop is already recorded ({stop_reason:?})");
            return StopRecord::AlreadyRecorded;
        }
        Ok(Locked::NoRun) => {
            info!(
                "phase {phase}: no state to record the stop in ({})",
                workflow::state_path(project_root, phase).display()
            );
            return StopRecord::NoRun;
        }
        Ok(Locked::Unloadable(error)) => {
            return not_recorded(project_root, phase, None, None, &reason, error);
        }
        Err(err) => {
            return not_recorded(
                project_root,
                phase,
                stage,
                launch_id,
                &reason,
                err.to_string(),
            );
        }
    };
    events::emit(
        project_root,
        phase,
        "runner_stopped",
        serde_json::json!({
            "stage": stage,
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

/// How long a stop intent can mark a stop as the operator's (#531, D-41.1): the
/// longest a `devflow stop` can still be waiting on its unit
/// ([`UNIT_STOP_WAIT`](crate::service::UNIT_STOP_WAIT) plus
/// [`SYSTEMCTL_CALL_BOUND`](crate::service::SYSTEMCTL_CALL_BOUND)). An older intent was
/// left by a `devflow stop` that was killed before it could remove it.
pub(crate) const STOP_INTENT_TTL: Duration = Duration::from_secs(
    crate::service::UNIT_STOP_WAIT.as_secs() + crate::service::SYSTEMCTL_CALL_BOUND.as_secs(),
);

/// Who stopped the runner (#531, D-41.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StopCause {
    /// A `devflow stop` whose stop intent names this launch, or a stop the runner
    /// asked for itself.
    Operator,
    /// A SIGTERM no `devflow stop` sent: `cause` is systemd's unit `Result` when it is
    /// not `success`, `unit_result` the raw value the read returned.
    Unasked {
        cause: Option<String>,
        unit_result: Option<String>,
    },
}

/// RED stand-in.
pub(crate) fn classify_stop(
    _project_root: &Path,
    _phase: PhaseId,
    _source: Option<StopSource>,
    _launch_id: Option<&str>,
) -> StopCause {
    StopCause::Operator
}

/// RED stand-in.
pub(crate) fn unasked_stop_reason(_cause: Option<&str>) -> String {
    String::new()
}

/// `.devflow/stop-intent-NN.json`: the stop intent a `devflow stop` records for the
/// launch it stops (#531).
pub(crate) fn stop_intent_path(project_root: &Path, phase: PhaseId) -> PathBuf {
    workflow::devflow_dir(project_root).join(format!("stop-intent-{}.json", phase.padded()))
}

/// Removes its stop intent when dropped.
pub(crate) struct StopIntentGuard {
    #[allow(dead_code)]
    path: PathBuf,
}

/// RED stand-in.
pub(crate) fn record_stop_intent(_project_root: &Path, _phase: PhaseId) -> Option<StopIntentGuard> {
    None
}

/// RED stand-in.
pub(crate) fn stop_intent_names(
    _project_root: &Path,
    _phase: PhaseId,
    _launch_id: Option<&str>,
    _now: SystemTime,
) -> bool {
    false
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

    /// A saved Codex Supervise state for `phase` in `root` whose launch id is `launch`.
    fn save_launched(root: &Path, phase: PhaseId, launch: &str) {
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
        state.launch_id = Some(launch.to_string());
        workflow::save_state(&state).unwrap();
    }

    /// #531 (D-41.1): a stop intent `devflow stop` records names the launch it read, so
    /// it marks that launch's stop and no other read, until its guard drops and removes
    /// the file.
    #[test]
    fn a_fresh_stop_intent_for_this_launch_marks_this_stop_until_its_guard_drops() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5824);
        save_launched(root, phase, "L1");
        let guard = record_stop_intent(root, phase);
        assert!(guard.is_some(), "no stop intent was recorded");
        assert!(
            stop_intent_names(root, phase, Some("L1"), SystemTime::now()),
            "a fresh intent for L1 does not mark L1's stop"
        );
        assert!(
            !stop_intent_names(root, phase, None, SystemTime::now()),
            "an intent marks a stop with no launch id"
        );
        drop(guard);
        assert!(
            !stop_intent_path(root, phase).exists(),
            "the guard left its intent behind"
        );
        assert!(
            !stop_intent_names(root, phase, Some("L1"), SystemTime::now()),
            "a removed intent still marks L1's stop"
        );
    }

    /// #531 (T-54.8-82): an intent recorded for an older launch never marks a later
    /// launch's stop (`resume` writes a new launch id).
    #[test]
    fn a_stop_intent_for_another_launch_does_not_mark_this_stop() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5825);
        save_launched(root, phase, "L1");
        let _guard = record_stop_intent(root, phase);
        assert!(
            stop_intent_names(root, phase, Some("L1"), SystemTime::now()),
            "control: the intent marks the launch it names"
        );
        save_launched(root, phase, "L2");
        assert!(
            !stop_intent_names(root, phase, Some("L2"), SystemTime::now()),
            "an intent for L1 marked L2's stop"
        );
    }

    /// #531 (T-54.8-82): an intent older than STOP_INTENT_TTL (left by a killed
    /// `devflow stop`) does not mark a stop, even for the launch it names.
    #[test]
    fn an_expired_stop_intent_does_not_mark_this_stop() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5826);
        save_launched(root, phase, "L1");
        let _guard = record_stop_intent(root, phase);
        let now = SystemTime::now();
        assert!(
            stop_intent_names(root, phase, Some("L1"), now),
            "control: the fresh intent marks L1's stop"
        );
        assert!(
            !stop_intent_names(
                root,
                phase,
                Some("L1"),
                now + STOP_INTENT_TTL + Duration::from_secs(1)
            ),
            "an expired intent marked L1's stop"
        );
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
