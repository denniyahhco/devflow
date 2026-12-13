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
//! - the state write lands, or a safe point already recorded the stop: 143. If
//!   the write was renamed into place but the directory sync failed (#374), the
//!   stderr line says the stop's durability is not confirmed;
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
//! #531 (D-41.1): a SIGTERM or SIGINT no `devflow stop` sent reads as unexpected.
//! `devflow stop` records a stop intent naming the launch it stops
//! ([`record_stop_intent`]) before its unit stop; the runner's record reads it
//! ([`classify_stop`]). A stop no fresh intent names is recorded with
//! [`unasked_stop_reason`], naming systemd's unit `Result` when it is not `success`
//! and the signal otherwise. Such a stop that is recorded still exits 143: systemd
//! keeps its own `Result` for the unit.
//!
//! [`STOP_RECORD_WAIT`] bounds the wait for the lock only. The write after the lock
//! (temp file, fsync, rename, directory fsync) has no bound of its own: a filesystem
//! that hangs there is ended by the unit's SIGKILL at `TimeoutStopSec`, which systemd
//! records as `Result=timeout`, failing the unit and firing `OnFailure=`.

use crate::CliError;
use devflow_core::phase_id::PhaseId;
use devflow_core::state::State;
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
/// an absent state is [`StopRecord::NoRun`]. A write that lands with a failed directory
/// sync is [`StopRecord::Recorded`], with a caveat on stderr (#374). A state that does
/// not load, a write that never lands, or a state write lock still held after
/// [`STOP_RECORD_WAIT`] (#397) is
/// [`StopRecord::NotRecorded`], with a `runner_stop_unrecorded` event and a line on
/// stderr (#527, D-08).
///
/// The decision is made on the state read under the lock, in one bounded
/// `workflow::update_state_with_within_after_write` call. The lock-free read before
/// it only names the stage and launch id in an unrecorded stop's event.
pub(crate) fn record_runner_stop(
    project_root: &Path,
    phase: PhaseId,
    source: Option<StopSource>,
) -> StopRecord {
    let (stage, launch_id) = match workflow::load_state(project_root, phase) {
        Ok(state) => (Some(state.stage.to_string()), state.launch_id),
        Err(_) => (None, None),
    };
    // #531: classified before the lock, so the bounded Result read never holds it.
    let cause = classify_stop(project_root, phase, source, launch_id.as_deref());
    let reason = match &cause {
        StopCause::Operator => crate::pipeline_launch::runner_stop_reason(source),
        StopCause::Unasked { signal, cause, .. } => unasked_stop_reason(cause.as_deref(), *signal),
    };
    let mut written = None;
    let locked = workflow::update_state_with_within_after_write(
        project_root,
        phase,
        STOP_RECORD_WAIT,
        |existing| {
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
        },
        |outcome| {
            if let Locked::Recorded(stage, launch_id) = outcome {
                written = Some((stage.clone(), launch_id.clone()));
            }
        },
    );
    let (stage, launch_id, unconfirmed) = match (locked, written) {
        (Ok(Locked::Recorded(stage, launch_id)), _) => (stage, launch_id, None),
        (Ok(Locked::AlreadyRecorded(stop_reason)), _) => {
            info!("phase {phase}: the stop is already recorded ({stop_reason:?})");
            return StopRecord::AlreadyRecorded;
        }
        (Ok(Locked::NoRun), _) => {
            info!(
                "phase {phase}: no state to record the stop in ({})",
                workflow::state_path(project_root, phase).display()
            );
            return StopRecord::NoRun;
        }
        (Ok(Locked::Unloadable(error)), _) => {
            return not_recorded(project_root, phase, None, None, &reason, error);
        }
        (
            Err(CliError::Workflow(workflow::WorkflowError::NotDurable { source, .. })),
            Some((stage, launch_id)),
        ) => (stage, launch_id, Some(source)),
        (Err(err), _) => {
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
    let mut fields = serde_json::json!({
        "stage": stage,
        "reason": reason,
        "launch_id": launch_id,
        "unexpected": matches!(cause, StopCause::Unasked { .. }),
    });
    if let StopCause::Unasked {
        cause, unit_result, ..
    } = cause
    {
        if let Some(cause) = cause {
            fields["cause"] = serde_json::Value::String(cause);
        }
        if let Some(unit_result) = unit_result {
            fields["unit_result"] = serde_json::Value::String(unit_result);
        }
    }
    events::emit(project_root, phase, "runner_stopped", fields);
    if let Some(error) = unconfirmed {
        eprintln!(
            "phase {phase}: {reason}; the stop is on disk, but its directory sync failed \
             ({error}), so its durability is not confirmed"
        );
    } else {
        eprintln!("phase {phase}: {reason}");
    }
    StopRecord::Recorded
}

/// Write an advance's safe-point stop and append its event while holding the state
/// write lock. A write that lands with a failed directory sync keeps its event and
/// updates the caller's state, with a caveat on stderr (#374, WR-04). If the write
/// never lands, the error leaves both untouched and [`record_runner_stop`] takes
/// the stop.
pub(crate) fn write_advance_stop(
    state: &mut State,
    reason: &str,
    safe_point: u8,
) -> Result<(), CliError> {
    let project_root = &state.project_root;
    let phase = state.phase;
    let mut landed = None;
    let result = workflow::update_state_with_within_after_write(
        project_root,
        phase,
        STOP_RECORD_WAIT,
        |existing| {
            let mut on_disk = match existing {
                workflow::Existing::Loaded(on_disk) => on_disk,
                workflow::Existing::Missing => {
                    return Err(workflow::WorkflowError::MissingState(workflow::state_path(
                        project_root,
                        phase,
                    ))
                    .into());
                }
                workflow::Existing::Unloadable(error) => return Err(error.into()),
            };
            on_disk.stopped = true;
            on_disk.stop_reason = Some(reason.to_owned());
            on_disk.gate_pending = false;
            Ok::<_, CliError>((Some(on_disk.clone()), on_disk))
        },
        |written| {
            landed = Some(written.clone());
            events::emit(
                &written.project_root,
                phase,
                "advance_stopped",
                serde_json::json!({
                    "stage": written.stage.to_string(),
                    "safe_point": safe_point,
                    "source": "runner",
                    "launch_id": written.launch_id,
                }),
            );
        },
    );
    match (result, landed) {
        (Ok(committed), _) => {
            *state = committed;
            info!("phase {phase}: {reason} (safe point {safe_point})");
        }
        (
            Err(CliError::Workflow(workflow::WorkflowError::NotDurable { source, .. })),
            Some(written),
        ) => {
            *state = written;
            eprintln!(
                "phase {phase}: {reason} (safe point {safe_point}); the stop is on disk, but \
                 its directory sync failed ({source}), so its durability is not confirmed"
            );
        }
        (Err(error), _) => return Err(error),
    }
    Ok(())
}

/// The reason [`honour_a_recorded_stop`] records for a stopped state with none.
const NO_REASON_RECORDED: &str = "no reason recorded";

/// Honour a stop written into the state by anyone (#269, D-32): a launch handed back to
/// the runner is not run while the state on disk reads `stopped` and not `finished`.
/// For such a state, one `runner_stopped` event with the stage, the persisted
/// `stop_reason` unchanged (or [`NO_REASON_RECORDED`]), the launch id and the field
/// values an operator stop carries (`unexpected: false`, a written flag is someone's
/// deliberate stop), and [`STOPPED_EXIT_CODE`]. Any other state, or one that does not
/// load, is `None`. The state is loaded once and never written.
pub(crate) fn honour_a_recorded_stop(project_root: &Path, phase: PhaseId) -> Option<i32> {
    let state = workflow::load_state(project_root, phase).ok()?;
    if !state.stopped || state.finished {
        return None;
    }
    let reason = state.stop_reason.as_deref().unwrap_or(NO_REASON_RECORDED);
    events::emit(
        project_root,
        phase,
        "runner_stopped",
        serde_json::json!({
            "stage": state.stage.to_string(),
            "reason": reason,
            "launch_id": state.launch_id,
            "unexpected": false,
        }),
    );
    eprintln!("phase {phase}: {reason}");
    Some(STOPPED_EXIT_CODE)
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
    /// A SIGTERM or SIGINT no `devflow stop` sent.
    Unasked {
        /// The number of the signal that ended the run.
        signal: i32,
        /// Systemd's unit `Result` when it is not `success`.
        cause: Option<String>,
        /// The raw value the systemd read returned.
        unit_result: Option<String>,
    },
}

/// Who stopped the runner, for a stop from `source` of the launch `launch_id` (#531,
/// D-41.1). A stop the runner asked for itself (any source but a signal) is
/// [`StopCause::Operator`]. A SIGTERM or SIGINT is the operator's only when a fresh
/// stop intent names this launch ([`stop_intent_names`]); the phase holder decides
/// nothing, since `start`, `resume`, `cleanup` and `discard` claim it too. A signal
/// without such an intent is [`StopCause::Unasked`], and only then is the unit's
/// `Result` read, bounded by
/// [`UNIT_RESULT_READ_BOUND`](crate::service::UNIT_RESULT_READ_BOUND).
pub(crate) fn classify_stop(
    project_root: &Path,
    phase: PhaseId,
    source: Option<StopSource>,
    launch_id: Option<&str>,
) -> StopCause {
    let Some(StopSource::Signal(signal)) = source else {
        return StopCause::Operator;
    };
    if stop_intent_names(project_root, phase, launch_id, SystemTime::now()) {
        return StopCause::Operator;
    }
    // One read per process: a runner process records one stop, and the gate wait's
    // record and the runner's own may both classify it, so the stop path spends at
    // most one UNIT_RESULT_READ_BOUND.
    static UNIT_RESULT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let unit_result = UNIT_RESULT
        .get_or_init(|| {
            crate::service::unit_name(project_root, phase)
                .ok()
                .and_then(|unit| {
                    crate::service::unit_result_within(
                        &unit,
                        crate::service::UNIT_RESULT_READ_BOUND,
                    )
                })
        })
        .clone();
    let cause = unit_result.clone().filter(|result| result != "success");
    StopCause::Unasked {
        signal,
        cause,
        unit_result,
    }
}

/// The lead of an unasked stop's reason that names systemd's cause.
const UNASKED_SYSTEMD_LEAD: &str = "stopped by systemd (";

/// The text around the signal name when systemd names no cause.
const UNASKED_SIGNAL_LEAD: &str = "stopped by ";
const UNASKED_SIGNAL_TAIL: &str = " from outside DevFlow: no devflow stop was running";

fn signal_name(signal: i32) -> String {
    match signal {
        libc::SIGINT => "SIGINT".to_string(),
        libc::SIGTERM => "SIGTERM".to_string(),
        _ => format!("signal {signal}"),
    }
}

/// The stop reason for a SIGTERM or SIGINT no `devflow stop` sent (#531, D-41.1).
/// The reason names systemd's `cause` when present and the caught signal otherwise.
pub(crate) fn unasked_stop_reason(cause: Option<&str>, signal: i32) -> String {
    match cause {
        Some(cause) => format!(
            "{UNASKED_SYSTEMD_LEAD}{cause}), not by devflow stop: the run's unit was ended from \
             outside DevFlow"
        ),
        None => format!(
            "{UNASKED_SIGNAL_LEAD}{}{UNASKED_SIGNAL_TAIL}",
            signal_name(signal)
        ),
    }
}

/// Whether `state`'s recorded stop reason is one [`unasked_stop_reason`] writes.
pub(crate) fn unasked_stop_recorded(state: &devflow_core::state::State) -> bool {
    state.stop_reason.as_deref().is_some_and(|reason| {
        reason.starts_with(UNASKED_SYSTEMD_LEAD)
            || (reason.starts_with(UNASKED_SIGNAL_LEAD) && reason.ends_with(UNASKED_SIGNAL_TAIL))
    })
}

/// `.devflow/stop-intent-NN.json`: the stop intent a `devflow stop` records for the
/// launch it stops (#531). The name sorts outside every `.devflow/` scan
/// (`state-*.json`, `.state-*.tmp`, `events.jsonl`).
pub(crate) fn stop_intent_path(project_root: &Path, phase: PhaseId) -> PathBuf {
    workflow::devflow_dir(project_root).join(format!("stop-intent-{}.json", phase.padded()))
}

/// Removes its stop intent when dropped, so the intent lives only while the `devflow
/// stop` that wrote it does.
pub(crate) struct StopIntentGuard {
    path: PathBuf,
}

impl Drop for StopIntentGuard {
    fn drop(&mut self) {
        match std::fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => eprintln!(
                "warning: could not remove the stop intent at {} ({err})",
                self.path.display()
            ),
        }
    }
}

/// Record a stop intent for the launch `phase`'s state names (#531, D-41.1): `devflow
/// stop` calls this before its unit stop and holds the guard until it returns. The
/// launch id is read lock-free, so a runner wedged on the state write lock can still be
/// stopped. The file holds `{"launch_id", "requested_at_ms"}`, written through a sibling
/// temp and a rename. With no launch id, or a failed write, one warning goes to stderr
/// and nothing is returned: the stop goes ahead, and the runner may read it as
/// unexpected.
pub(crate) fn record_stop_intent(project_root: &Path, phase: PhaseId) -> Option<StopIntentGuard> {
    let path = stop_intent_path(project_root, phase);
    let written = workflow::load_state(project_root, phase)
        .map_err(|err| format!("the state did not load: {err}"))
        .and_then(|state| {
            state
                .launch_id
                .ok_or_else(|| "the run has no launch id".to_string())
        })
        .and_then(|launch_id| {
            write_stop_intent(&path, phase, &launch_id).map_err(|err| err.to_string())
        });
    match written {
        Ok(()) => Some(StopIntentGuard { path }),
        Err(why) => {
            eprintln!(
                "warning: phase {phase}: could not record the stop intent at {} ({why}); the \
                 runner may record this stop as unexpected",
                path.display()
            );
            None
        }
    }
}

/// Write the intent naming `launch_id` at `path`, published by rename from a sibling
/// temp (`.stop-intent-NN.json.<pid>.tmp`).
fn write_stop_intent(path: &Path, phase: PhaseId, launch_id: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let requested_at_ms = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        });
    let body = serde_json::json!({
        "launch_id": launch_id,
        "requested_at_ms": requested_at_ms,
    });
    let temp = path.with_file_name(format!(
        ".stop-intent-{}.json.{}.tmp",
        phase.padded(),
        std::process::id()
    ));
    let written = std::fs::File::create(&temp).and_then(|mut file| {
        file.write_all(body.to_string().as_bytes())?;
        file.sync_all()
    });
    let published = written.and_then(|()| std::fs::rename(&temp, path));
    if published.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    published
}

/// Whether a stop intent for `phase` names `launch_id` and is no older than
/// [`STOP_INTENT_TTL`] at `now` (#531, T-54.8-82): false for no file, a file that does
/// not parse, no launch id, another launch id, or an intent past the TTL (one dated
/// more than the TTL ahead of `now` too).
pub(crate) fn stop_intent_names(
    project_root: &Path,
    phase: PhaseId,
    launch_id: Option<&str>,
    now: SystemTime,
) -> bool {
    let Some(launch_id) = launch_id else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(stop_intent_path(project_root, phase)) else {
        return false;
    };
    let Ok(intent) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    let (Some(named), Some(requested_at_ms)) = (
        intent["launch_id"].as_str(),
        intent["requested_at_ms"].as_u64(),
    ) else {
        return false;
    };
    let requested = SystemTime::UNIX_EPOCH + Duration::from_millis(requested_at_ms);
    let age = now
        .duration_since(requested)
        .unwrap_or_else(|ahead| ahead.duration());
    named == launch_id && age <= STOP_INTENT_TTL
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

    #[test]
    fn an_unasked_sigint_is_recorded_as_sigint() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5863);
        save_launched(root, phase, "00000000000000d1");
        let reason = "stopped by SIGINT from outside DevFlow: no devflow stop was running";

        let record = record_runner_stop(root, phase, Some(StopSource::Signal(libc::SIGINT)));
        assert!(matches!(record, StopRecord::Recorded), "{record:?}");

        let state = workflow::load_state(root, phase).unwrap();
        assert!(state.stopped);
        assert_eq!(state.stop_reason.as_deref(), Some(reason));
        let events = events_named(root, "runner_stopped");
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0]["unexpected"], true);
        assert_eq!(events[0]["reason"], reason);
        assert!(events[0].get("cause").is_none(), "{events:?}");
        assert!(unasked_stop_recorded(&state));
    }

    #[test]
    fn only_an_unasked_reason_reads_as_unasked() {
        let sigterm = "stopped by SIGTERM from outside DevFlow: no devflow stop was running";
        let sigint = "stopped by SIGINT from outside DevFlow: no devflow stop was running";
        let systemd = "stopped by systemd (oom-kill), not by devflow stop: the run's unit was ended from outside DevFlow";
        let trailing_space = format!("{sigint} ");
        let operator_sigint =
            crate::pipeline_launch::runner_stop_reason(Some(StopSource::Signal(libc::SIGINT)));
        let operator_sigterm =
            crate::pipeline_launch::runner_stop_reason(Some(StopSource::Signal(libc::SIGTERM)));
        let rows = [
            (Some(sigterm), true),
            (Some(sigint), true),
            (Some(systemd), true),
            (None, false),
            (Some(""), false),
            (Some("stopped by "), false),
            (Some(trailing_space.as_str()), false),
            (Some(operator_sigint.as_str()), false),
            (Some(operator_sigterm.as_str()), false),
            (Some(crate::pipeline_launch::ADVANCE_STOP_REASON), false),
        ];
        let mut state = State::new(
            PhaseId::new(5863),
            AgentKind::Codex,
            Mode::Supervise,
            ".".into(),
        );
        for (reason, expected) in rows {
            state.stop_reason = reason.map(str::to_owned);
            assert_eq!(unasked_stop_recorded(&state), expected, "reason {reason:?}");
        }
    }

    #[test]
    fn an_unasked_stop_names_another_signal_by_its_number() {
        let reason = unasked_stop_reason(None, libc::SIGHUP);
        assert_eq!(
            reason,
            format!(
                "stopped by signal {} from outside DevFlow: no devflow stop was running",
                libc::SIGHUP
            )
        );
        let mut state = State::new(
            PhaseId::new(5863),
            AgentKind::Codex,
            Mode::Supervise,
            ".".into(),
        );
        state.stop_reason = Some(reason);
        assert!(unasked_stop_recorded(&state));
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

    /// #269 (D-32): a recorded stop is honoured only when the state on disk reads
    /// stopped and not finished. No state, a state not stopped, and a stopped and
    /// finished state are `None` and append nothing; a stopped state with reason `R` is
    /// STOPPED_EXIT_CODE, leaves the state file byte for byte unchanged, and appends one
    /// `runner_stopped` whose reason is `R`.
    #[test]
    fn a_recorded_stop_is_honoured_only_when_the_state_reads_stopped() {
        const R: &str = "hand-written stop (#269)";
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5872);
        assert_eq!(honour_a_recorded_stop(root, phase), None, "no state");
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
        state.launch_id = Some("L1".to_string());
        workflow::save_state(&state).unwrap();
        assert_eq!(honour_a_recorded_stop(root, phase), None, "not stopped");
        state.stopped = true;
        state.stop_reason = Some(R.to_string());
        state.finished = true;
        workflow::save_state(&state).unwrap();
        assert_eq!(
            honour_a_recorded_stop(root, phase),
            None,
            "stopped and finished"
        );
        assert!(
            events_named(root, "runner_stopped").is_empty(),
            "a state not honoured appended a runner_stopped"
        );
        state.finished = false;
        workflow::save_state(&state).unwrap();
        let path = workflow::state_path(root, phase);
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            honour_a_recorded_stop(root, phase),
            Some(STOPPED_EXIT_CODE),
            "stopped"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the state file was rewritten"
        );
        let stopped = events_named(root, "runner_stopped");
        assert_eq!(stopped.len(), 1, "{stopped:?}");
        assert_eq!(stopped[0]["reason"], R, "{}", stopped[0]);
        assert_eq!(stopped[0]["unexpected"], false, "{}", stopped[0]);
        assert_eq!(stopped[0]["launch_id"], "L1", "{}", stopped[0]);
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
