//! Pipeline seam A (D-06): resolving a stage's launch and driving the advance
//! decision after its agent exits, inside the foreground runner (D-02).
//! Extracted mechanically (19-08, D-09 pure move) out of `main.rs`.
//!
//! There is one stage chain: [`run_runner`]'s loop runs each [`StageLaunch`] the
//! chain hands back, in its own process, and nothing here spawns a stage any other
//! way. [`launch_stage`] calls [`crate::preflight::run_preflight`] on the way in and
//! turns its [`crate::preflight::PreflightOutcome`] into the launch: an approved
//! preflight gate resolves through [`launch_stage_inner`] directly, skipping the
//! just-adjudicated check for that launch only (18-07, D-18f).
//!
//! **This module participates in the pipeline's three-way module cycle
//! (19-RESEARCH.md Pattern 1), and that is intentional:**
//! `pipeline_gate::transition` (and `loop_back_to_code`) call [`launch_stage`]
//! at their last line and return its launch, which is the edge that closes
//! `launch → outcomes → gate → launch` back to this module. Rust permits cyclic
//! module references (only the crate dependency graph must be acyclic), so this
//! compiles cleanly. All three pipeline modules import from each other directly —
//! see `pipeline_gate`'s module doc comment for the explicit caveat that this
//! cycle is NOT a wave-parallelism promise for future pipeline work.

use crate::CliError;
use crate::pipeline_outcomes::{
    ValidateOutcome, classify_validate_outcome, gate_or_abort_infra,
    handle_exhausted_rotation_outcome, handle_infra_outcome, handle_rate_limited_outcome,
    handle_stage_failure, handle_validate_outcome, truncate_reason,
};
use crate::preflight::{
    PreflightOutcome, RotationRefusal, RotationSource, agent_program, ensure_agent_binary,
    print_rotation_notice_to, validate_fallback_rotation, worktree_writable_roots,
};
use crate::wait::StopKind;
use devflow_core::agent_result::ResultError;
use devflow_core::config::capture_retention;
use devflow_core::gates::{AwaitOutcome, ClaimedAnswer, CloseReport, GateAnswer, GateId, Gates};
use devflow_core::git::{MeasureStart, measure_start};
use devflow_core::mode::Mode;
use devflow_core::outcome_policy::{self, Action};
use devflow_core::phase_id::PhaseId;
use devflow_core::prompt;
use devflow_core::stage::Stage;
use devflow_core::state::{AgentKind, HandoffNote, State};
use devflow_core::stop::{AgentOutcome, OwnerPhase, SafePoint, StopSource, StopToken};
use devflow_core::{agent_result, agents, canary, events, gsd_config, mode, monitor, workflow};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tracing::{info, warn};

mod orphan_check;

/// The prompt a launch with no override gives the agent, rendered by `driver`
/// (Phase 51 D-09). At Code it replays the persisted fix pass
/// ([`State::code_fix`]), so a same-stage relaunch inside a gaps-only or
/// full-execute pass continues that pass; every other stage gets
/// its default intent. The fix TYPE is persisted and rendered here, at launch,
/// so after a handoff the fallback's own renderer is used. The operator's notes
/// ride the same way (GATE-01): the fix pass's [`State::code_fix_note`], only
/// while a fix pass is in flight, and the stage's [`State::relaunch_note`],
/// attached to the intent the default builder returns. In a gap-closure pass
/// ([`State::gap_closure_pass`], GATE-03) Plan renders the gaps Plan intent
/// and Code the gaps-only pass, so a stop and resume keeps the pass's commands.
/// In a reviews pass ([`State::reviews_pass`], D-04) Plan renders the reviews
/// Plan intent, ahead of the gaps arm; the two never hold together, because the
/// reviews flag is spent when the run leaves Plan and only Validate sets the
/// gaps marker. `resume --reviews` sets the flag only at an `--until plan` halt,
/// which always comes before the run's first Validate: only `start` sets the cap,
/// and `transition` halts the first Plan exit under it.
///
/// The only place a default stage prompt is rendered:
/// [`launch_stage_inner`] (whose prompt the agent receives) and
/// [`launch_stage`] (which resolves the program from it) both call this, which
/// `every_no_override_launch_renders_through_default_stage_prompt` pins.
pub(crate) fn default_stage_prompt(state: &State, driver: &dyn agents::AgentDriver) -> String {
    let intent = match state.stage {
        // D-04 (#250): a reviews pass's Plan runs `--reviews`, at its first launch and
        // at every relaunch, a resume included. Checked first, though it cannot hold
        // with the gaps marker: it is spent on leaving Plan, and only Validate sets that.
        Stage::Plan if state.reviews_pass => prompt::StageIntent::PlanReviews {
            phase: state.phase,
            relaunch_note: state.relaunch_note.clone(),
        },
        // GATE-03 (review C6): a gap-closure pass's Plan runs `--gaps`, at its
        // first launch and at every relaunch, a resume included.
        Stage::Plan if state.gap_closure_pass => prompt::StageIntent::PlanGaps {
            phase: state.phase,
            relaunch_note: state.relaunch_note.clone(),
        },
        // The gaps-only pass is derived from the gap-closure marker when no
        // fix pass is recorded, so an `--until code` halt, which clears
        // `code_fix`, cannot turn a gaps Code pass into a full execute.
        Stage::Code => prompt::StageIntent::Code {
            phase: state.phase,
            fix: state
                .code_fix
                .or(state.gap_closure_pass.then_some(prompt::FixType::GapsOnly)),
            fix_note: state.code_fix.and(state.code_fix_note.clone()),
            relaunch_note: state.relaunch_note.clone(),
            // D-32 part 1: a resumed re-verify pass quotes GSD's recorded words.
            reverify_report: state
                .code_fix
                .filter(|fix| *fix == prompt::FixType::StaleReverify)
                .and(state.code_fix_report.clone()),
        },
        stage => prompt::StageIntent::for_stage(stage, state.phase)
            .with_relaunch_note(state.relaunch_note.clone()),
    };
    driver.render_prompt(&intent)
}

/// The post-preflight body of [`launch_stage`]: capture archival/rollover
/// and spawning the monitor. (25b, D-03: this function no longer performs
/// self-dogfood build-staleness enforcement — that check is now adjudicated
/// once, in `commands::start`, before this function's first caller ever
/// runs. See the module-level history at the removed call site below.)
/// Extracted (18f, D-18f) so `run_preflight`'s `Advance` arm can call it
/// directly and skip the just-adjudicated preflight check, while every
/// other caller keeps going through [`launch_stage`]'s full path (readiness
/// resolution, `ensure_agent_binary`, then `run_preflight`).
///
/// Recomputes `prompt`/`adapter`/`roots`/`program`/`args` from `state` and
/// `prompt_override` — deliberately NOT threaded through as parameters.
/// They are pure functions of `state` and the prompt override; recomputing
/// them here (rather than widening `run_preflight`'s signature to carry
/// them from `launch_stage`'s earlier resolution) keeps this function
/// callable entirely on its own, which is exactly what `run_preflight`'s
/// `Advance` arm needs. This does not duplicate `worktree_writable_roots`'s
/// logic — both call sites call the same shared helper.
pub(crate) fn launch_stage_inner(
    state: &mut State,
    prompt_override: Option<String>,
    archived_stage: Option<Stage>,
) -> Result<StageLaunch, CliError> {
    let driver = agents::driver_for(state.agent);
    let prompt = prompt_override.unwrap_or_else(|| default_stage_prompt(state, driver.as_ref()));
    prepare_stage_launch(state, prompt, archived_stage)
}

/// The part of [`launch_stage_inner`] after the prompt is rendered, up to the spawn: the
/// canary gate, the launch shape, the checkpoint-resume reset, and the [`StageLaunch`]
/// that either spawn path runs.
fn prepare_stage_launch(
    state: &mut State,
    mut prompt: String,
    archived_stage: Option<Stage>,
) -> Result<StageLaunch, CliError> {
    let driver = agents::driver_for(state.agent);
    // In worktree mode the agent's cwd is the linked worktree, but git
    // metadata for commits lives under the main repo's `.git/` — sandboxed
    // agents need it (and the worktree admin dir, which Codex read-only-
    // mounts otherwise) writable (13-06 dogfood finding).
    let roots = state
        .worktree_path
        .as_deref()
        .map(|wt| worktree_writable_roots(&state.project_root, wt))
        .unwrap_or_default();
    // D-09/D-10 sequencing gate. `ClaudeDriver::build_command` is itself
    // unconditional and stage-blind (constraint 1 forbids predicting at launch
    // time which stages background work); the choice of which stages have been
    // widened to it *yet* is a rollout-order choice, made here at the call
    // site, which constraint 1 permits.
    //
    // Evaluated ONCE and reused by the canary gate below, so a single predicate
    // governs both the launch shape and the guard that protects it — the guard
    // must fire on exactly the launches whose premise it checks, and two
    // separate evaluations of "is this the stream path?" would be free to drift.
    let stream_launch = stream_launch_enabled(state.agent, state.stage);

    // D-15: refuse before any launch work if the undocumented CLI behaviour
    // this transport depends on is not backed by observed behaviour. Placed
    // ahead of the spawn so a refusal costs no archival rollover and spawns no
    // monitor.
    // Resolved into owned values BEFORE the gate takes `&mut State`. The
    // canary's child runs where the stage's agent would (the worktree when
    // there is one), and its throwaway capture lands beside the run's other
    // runtime files — never on the phase capture the Layer 1 cascade reads.
    let canary_workdir = state
        .worktree_path
        .as_deref()
        .unwrap_or(&state.project_root)
        .to_path_buf();
    let canary_capture_dir = state.project_root.join(".devflow");
    // D-07 (round-3 B2): the launcher is selected BY AGENT. The widened
    // predicate arms the canary gate for Antigravity runs, and a hardcoded
    // ClaudeCanaryLauncher there would spend a Claude invocation per
    // Antigravity run — and refuse to launch when `claude` is absent or
    // unauthenticated.
    let canary_launcher = canary_launcher_for(state.agent, canary_workdir);
    canary_gate(state, stream_launch, move || {
        canary::run_delivery_canary(canary_launcher.as_ref(), &canary_capture_dir)
    })?;

    // D-17: the operator's overrides no launched agent has been given go last,
    // since a prompt can begin with a workflow command.
    let pending = devflow_core::history::pending_overrides(
        &state.project_root,
        state.phase,
        &state.started_at,
    );
    if let Some(block) = prompt::override_block(&pending) {
        prompt.push_str("\n\n");
        prompt.push_str(&block);
    }
    // FAIL-03 (D-10, D-11): the agent that took this stage over is told whose work
    // it inherits and why, last, after the override block, for the same reason. Read
    // from the persisted note, so a restart between the handoff commit and this
    // launch still carries it.
    if let Some(note) = state.handoff_note {
        prompt.push_str("\n\n");
        prompt.push_str(&prompt::handoff_block(note.from, note.cause));
    }
    let (program, args, launch) = resolve_launch_shape(
        state.agent,
        driver.as_ref(),
        state.phase,
        prompt,
        &roots,
        stream_launch,
    );
    let args = wire_ask_registration(state, driver.as_ref(), args)?;

    let mut launch = stage_launch(
        state,
        program,
        &args,
        &driver.environment(),
        archived_stage,
        launch,
    )?;
    launch.overrides = pending
        .into_iter()
        .flat_map(|change| change.override_ids)
        .collect();
    Ok(launch)
}

/// The phase's `devflow_ask` registration file, `.devflow/ask-NN.mcp.json`: written
/// by each stage launch whose driver registers through a file (claude), removed by
/// `discard`.
pub(crate) fn ask_registration_path(project_root: &Path, phase: PhaseId) -> PathBuf {
    workflow::devflow_dir(project_root).join(format!("ask-{}.mcp.json", phase.padded()))
}

/// Put a driver's ask arguments into its launch argv where the driver says.
fn splice_ask_args(mut args: Vec<String>, wiring: &agents::AskWiring) -> Vec<String> {
    let at = match wiring.placement {
        agents::ArgPlacement::Append => args.len(),
        agents::ArgPlacement::BeforeLast => args.len().saturating_sub(1),
    };
    args.splice(at..at, wiring.args.iter().cloned());
    args
}

/// D-03: register the `devflow` MCP server for this stage launch: build the
/// registration, ask the driver for its wiring, write its file atomically when it
/// has one, and splice its arguments into `args`. A driver that cannot register is
/// refused here, before the launch. Nothing outside `.devflow/` is written.
fn wire_ask_registration(
    state: &State,
    driver: &dyn agents::AgentDriver,
    args: Vec<String>,
) -> Result<Vec<String>, CliError> {
    let exe = std::env::current_exe().map_err(|err| {
        CliError::Message(format!(
            "the devflow_ask server cannot be registered: this runner's own executable \
             cannot be resolved ({err})"
        ))
    })?;
    let reg = agents::AskRegistration {
        exe,
        project_root: state.project_root.clone(),
        phase: state.phase,
        stage: state.stage,
        timeout_secs: crate::config_parse::gate_timeout_secs(),
        run_started_at: state.started_at.clone(),
        config_path: ask_registration_path(&state.project_root, state.phase),
    };
    let wiring = driver
        .ask_wiring(&reg)
        .map_err(|why| CliError::Message(format!("refusing to launch `{}`: {why}", state.agent)))?;
    if let Some((path, text)) = &wiring.file {
        write_ask_registration(path, text)?;
    }
    Ok(splice_ask_args(args, &wiring))
}

/// Write the registration file through a temp beside it and a rename, so the agent
/// never reads a half-written file. The temp `.ask-NN.mcp.json.tmp` is covered by
/// the ask lock's `.gitignore` pattern.
fn write_ask_registration(path: &Path, text: &str) -> Result<(), CliError> {
    let failed = |err: std::io::Error| {
        CliError::Message(format!(
            "could not write the devflow_ask registration {}: {err}",
            path.display()
        ))
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = path.with_file_name(format!(".{name}.tmp"));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    std::fs::write(&temp, format!("{text}\n")).map_err(failed)?;
    std::fs::rename(&temp, path).map_err(failed)
}

/// How a stage's agent is launched, before the runner builds its
/// [`monitor::StageIo`]: the stream shape delivers `prompt` as the first turn
/// on the agent's stdin and keeps the pipes; the capture shape gives the agent
/// `/dev/null` for stdin and the capture file for stdout.
#[derive(Debug)]
pub(crate) enum StageShape {
    /// [`monitor::StageIo::Stream`], with this prompt as the first turn.
    Stream {
        /// The stage prompt, delivered on the agent's stdin rather than argv.
        prompt: String,
    },
    /// [`monitor::StageIo::Capture`].
    Capture,
}

/// Resolve a stage launch into `(program, argv, launch shape)`.
///
/// Extracted from [`launch_stage_inner`] unchanged (31-04) so the shape a
/// launch resolves to is assertable without spawning a process. The body is the
/// pre-extraction `if/else if/else` verbatim; `stream_launch` is the caller's
/// already-computed [`stream_launch_enabled`] reading, threaded in
/// rather than recomputed so one predicate still governs the launch shape, the
/// canary gate, and the D-11 notice.
fn resolve_launch_shape(
    agent: AgentKind,
    driver: &dyn agents::AgentDriver,
    phase: PhaseId,
    prompt: String,
    roots: &[std::path::PathBuf],
    stream_launch: bool,
) -> (&'static str, Vec<String>, StageShape) {
    if stream_launch {
        let (program, args) = driver.build_command(phase, &prompt, roots);
        (program, args, StageShape::Stream { prompt })
    } else if agent == AgentKind::Claude {
        // Claude on a stage the rollout has not reached (none today; Phase 52
        // removed D-11's opt-out): the explicitly named pre-31 builder, NOT
        // `exec_command` — which now returns the stream-json shape for every
        // stage.
        let (program, args) = agents::ClaudeDriver::exec_command_single_document(&prompt);
        (program, args, StageShape::Capture)
    } else {
        let (program, args) = driver.build_command(phase, &prompt, roots);
        (program, args, StageShape::Capture)
    }
}

/// Entry-point name recorded in the `auto_chain_flag_repaired` and
/// `auto_chain_record_refused` payloads by
/// [`commands::start`](crate::commands::start).
pub(crate) const AUTO_CHAIN_REPAIR_FROM_START: &str = "start";
/// Entry-point name recorded by [`resume_with_review`].
pub(crate) const AUTO_CHAIN_REPAIR_FROM_RESUME: &str = "resume";

/// Repair a leaked `workflow._auto_chain_active` before this launch spawns
/// anything, and say so on both channels when it found one (35.1 D-01/D-03).
///
/// **One helper, two call sites**: `start` and `resume` must not be able to
/// drift into repairing on different terms, and a second copy of the
/// emit/print block is exactly how that drift happens.
///
/// `35.1 D-01` — why the repair exists at all: the in-process `AutoChainGuard`
/// covers a normal return, a `?` early-return and a panic-unwind, and
/// structurally cannot cover a `SIGKILL`, because `Drop` never runs. Repairing
/// forward at both launch entry points is the second, independent mechanism.
/// `start`'s call is the one that catches a leak that already reached
/// `develop`, since a freshly forked worktree inherits whatever the base branch
/// carries; `resume`'s is the one that catches a leak a killed run left behind
/// in its own worktree.
///
/// `35.1 D-03` — why it is loud: a stale flag is EVIDENCE that a previous run
/// for this phase was killed before it could clean up. Repairing it quietly
/// would discard that signal. The notice therefore says what the stale value
/// means, not merely that a value changed.
///
/// **These are 35.1's own `D-` numbers**, a different decision namespace from
/// phase 31's `D-11` cited a few lines above in `commands.rs` — the two
/// sequences must not be read as one.
///
/// A clean launch — nothing repaired and nothing refused — makes no notice, no
/// event and no write. Loudness is about repairs, not about launches.
///
/// Never fails the launch. A config DevFlow cannot parse warns and proceeds
/// here; `35.1-03`'s preflight is the layer where an unlaunchable shape becomes
/// a refusal.
pub(crate) fn repair_leaked_auto_chain_flag(
    project_root: &Path,
    launch_root: &Path,
    phase: PhaseId,
    entry_point: &'static str,
) {
    let outcome = match gsd_config::force_clear_auto_chain(launch_root) {
        Ok(outcome) => outcome,
        Err(err) => {
            eprintln!(
                "warning: could not certify phase {phase}'s GSD chain flag clear at {} \
                 ({err}) — launching without the repair",
                gsd_config::config_path(launch_root).display()
            );
            return;
        }
    };

    let note = auto_chain_repair_note(entry_point, phase, &outcome);
    if !outcome.repaired_anything() && outcome.commit_refused.is_none() {
        // 52.1 D-22: recording GSD's own `false` is not a repair, and neither
        // is leaving a difference DevFlow cannot attribute uncommitted. Each is
        // said in the foreground and writes neither `auto_chain_flag_repaired`
        // nor `auto_chain_record_refused`. A clean launch has no note at all.
        if let Some(note) = note {
            eprintln!("{note}");
        }
        return;
    }

    // 54.8 D-13 (#303): each event name means one thing. A repair (with or
    // without a refused commit after it) is `auto_chain_flag_repaired`; a
    // refused commit with nothing repaired is `auto_chain_record_refused`.
    if outcome.repaired_anything() {
        events::emit(
            project_root,
            phase,
            "auto_chain_flag_repaired",
            serde_json::json!({
                "entry_point": entry_point,
                "working_tree_repaired": outcome.working_tree_repaired,
                "committed_tree_repaired": outcome.committed_tree_repaired,
                "commit_refused": outcome.commit_refused,
            }),
        );
    } else {
        events::emit(
            project_root,
            phase,
            "auto_chain_record_refused",
            serde_json::json!({
                "entry_point": entry_point,
                "commit_refused": outcome.commit_refused,
            }),
        );
    }

    if let Some(note) = note {
        eprintln!("{note}");
    }
    if let Some(reason) = &outcome.commit_refused {
        eprintln!("warning: {reason}");
    }
}

/// The foreground `note:` line for what [`repair_leaked_auto_chain_flag`] found,
/// or `None` when there is nothing to say. Names a killed run only when a set
/// flag was actually cleared; a recorded `false` (52.1 D-22) says nothing leaked;
/// a difference left uncommitted says so, and what that costs at Validate.
fn auto_chain_repair_note(
    entry_point: &str,
    phase: PhaseId,
    outcome: &gsd_config::ClearOutcome,
) -> Option<String> {
    if outcome.repaired_anything() {
        return Some(format!(
            "note: devflow {entry_point} found phase {phase}'s GSD chain flag \
             (workflow._auto_chain_active) still set — a previous run for this phase \
             was killed before it could clear it. Cleared before launching \
             (working tree: {}, this branch's tip: {})",
            repaired_word(outcome.working_tree_repaired),
            repaired_word(outcome.committed_tree_repaired),
        ));
    }
    if outcome.recorded_gsd_false {
        return Some(format!(
            "note: devflow {entry_point} recorded GSD's workflow._auto_chain_active: false \
             for phase {phase} in a commit (the committed config held no true flag; \
             nothing was leaked)"
        ));
    }
    if outcome.left_uncommitted {
        return Some(format!(
            "note: devflow {entry_point} left .planning/config.json uncommitted for phase \
             {phase}: it differs from this branch's tip and DevFlow cannot attribute the \
             change (no copy holds a true chain flag, and the working copy holds no false \
             to record). Validate will not record a pass until it is committed"
        ));
    }
    None
}

fn repaired_word(repaired: bool) -> &'static str {
    if repaired {
        "repaired"
    } else {
        "already clear"
    }
}

/// The D-15 gate: run the delivery canary at most once per run, record what it
/// found, and refuse to launch when it did not confirm.
///
/// `run_canary` is a parameter rather than a direct call so the gate's own
/// wiring — once-per-run, stream-path-only, refuse-on-failure, persist, emit —
/// is testable without spending a real agent invocation per case. The
/// production call site binds it to [`canary::ClaudeCanaryLauncher`].
///
/// **Both alternatives to refusing were considered and rejected by D-15.**
/// Warning and proceeding fails in unattended mode, which is DevFlow's normal
/// mode — the warning scrolls past and the run orphans its work anyway. Falling
/// back to the sequential single-document path is a silent capability
/// downgrade, the exact invisible-degradation class this phase exists to
/// eliminate.
///
/// A recorded `Absent`/`Unverified` refuses on EVERY later launch in the run,
/// not just the one that discovered it; only the canary RUN is once-per-run.
/// Select the delivery-canary launcher for a launch (round-3 D-07/B2).
///
/// Claude -> [`canary::ClaudeCanaryLauncher`]; Antigravity ->
/// [`canary::AntigravityCanaryLauncher`] (agy-based, event-key turn,
/// agent-aware close rule). Every other agent keeps Claude's launcher because
/// the canary gate only ever fires for stream launches, and Claude is the
/// only non-Antigravity stream agent today — the fallback is the pre-widening
/// behaviour, not a new decision.
fn canary_launcher_for(
    agent: AgentKind,
    workdir: std::path::PathBuf,
) -> Box<dyn canary::CanaryLauncher> {
    match agent {
        AgentKind::Antigravity => Box::new(canary::AntigravityCanaryLauncher { workdir }),
        _ => Box::new(canary::ClaudeCanaryLauncher { workdir }),
    }
}

fn canary_gate<F>(state: &mut State, stream_launch: bool, run_canary: F) -> Result<(), CliError>
where
    F: FnOnce() -> canary::CanaryOutcome,
{
    // The guard protects one specific premise: that a live `stream-json`
    // session is woken back up when a background task finishes. A launch that
    // resolved to the capture shape does not rely on that premise, so checking
    // it there would spend an agent invocation to answer a
    // question the launch never asks.
    if !stream_launch {
        return Ok(());
    }

    let outcome = match &state.canary {
        Some(recorded) => recorded.clone(),
        None => {
            let outcome = run_canary();
            // Persisted IMMEDIATELY, before the refusal below can return early
            // — the `session_id_from_capture` idiom. A refusal that did not
            // record what it found would re-run the guard on the next launch
            // and lose the evidence of what was verified when.
            let recorded = outcome.clone();
            commit(state, |s| s.canary = Some(recorded))?;
            emit_canary_outcome(state, &outcome);
            outcome
        }
    };

    match outcome {
        canary::CanaryOutcome::Confirmed => Ok(()),
        canary::CanaryOutcome::Absent => refuse_launch(
            "background-task notification delivery is ABSENT: a token DevFlow planted in a \
             throwaway startup task did not come back inside a top-level `result` event.\n\
             \n\
             DevFlow's multi-plan wave guarantee is NOT currently backed by observed \
             behaviour. With delivery gone, a wave that dispatches several plans \
             concurrently silently orphans their work — refusing to launch rather than \
             discovering that after the fact.\n\
             \n\
             This is undocumented CLI behaviour, last observed on claude_code_version \
             2.1.220; a CLI update can withdraw it. The capture the guard read is at \
             `.devflow/delivery-canary.jsonl`."
                .to_string(),
        ),
        canary::CanaryOutcome::Unverified(reason) => refuse_launch(format!(
            "the delivery canary COULD NOT RUN, so background-task notification \
                 delivery is unverified for this run. This is not a report that the \
                 behaviour is gone — the guard reached no conclusion either way.\n\
                 \n\
                 Reason: {reason}\n\
                 \n\
                 Refusing to launch: the multi-plan wave guarantee depends on that \
                 behaviour and this run has no evidence about it."
        )),
    }
}

/// The refusal [`canary_gate`] would give a launch of `state`'s stage under its agent
/// from the canary outcome the run already recorded, described for an operator; `None`
/// when the launch would not be refused for that reason. The same predicate as
/// [`launch_stage_inner`]'s (the stream path, a recorded `Absent` or `Unverified`), read
/// without running a canary or writing anything. It is a second copy of `canary_gate`'s
/// mapping, so `recorded_canary_refusal_agrees_with_canary_gate_on_every_recorded_outcome`
/// pins the two together: change one and that test fails until the other matches.
pub(crate) fn recorded_canary_refusal(state: &State) -> Option<String> {
    if !stream_launch_enabled(state.agent, state.stage) {
        return None;
    }
    match state.canary.as_ref()? {
        canary::CanaryOutcome::Confirmed => None,
        canary::CanaryOutcome::Absent => {
            Some("background-task notification delivery is ABSENT".to_string())
        }
        canary::CanaryOutcome::Unverified(reason) => Some(format!(
            "the delivery canary could not run: {}",
            truncate_reason(reason)
        )),
    }
}

/// Abort a launch the canary refused, leaving no half-launched stage behind: the
/// stage is not launched, and the refusal names why. The state records no launch, so
/// there is nothing to clear.
fn refuse_launch(message: String) -> Result<(), CliError> {
    Err(CliError::Message(message))
}

/// Record a canary outcome in the run's provenance (D-15).
///
/// The payload carries the token's PREFIX and the CLI version, never the token
/// itself (T-31-13): the token is a per-run nonce with no value once the run is
/// over, and this repository already has a tracked evidence-leak class from
/// committed capture files (ROADMAP §999.69) that a guard should not add to.
/// The version is context for a later forensic read — which CLI the behaviour
/// was or was not witnessed on — and never the guard itself, which is the
/// distinction D-13 turns on.
fn emit_canary_outcome(state: &State, outcome: &canary::CanaryOutcome) {
    // Agent-aware (41-02 review finding F4). The canary LAUNCHER and trust
    // predicate were made agent-aware, but this emission path still hardcoded
    // the Claude event names and `claude --version` — so an Antigravity run
    // recorded Claude provenance and spent a `claude --version` spawn. Branch
    // on the agent: Antigravity emits `antigravity_delivery_canary_*` and
    // records `agy --version`; every other agent keeps the Claude names.
    let (event, version) = match state.agent {
        AgentKind::Antigravity => (
            match outcome {
                canary::CanaryOutcome::Confirmed => "antigravity_delivery_canary_confirmed",
                canary::CanaryOutcome::Absent => "antigravity_delivery_canary_absent",
                canary::CanaryOutcome::Unverified(_) => "antigravity_delivery_canary_unverified",
            },
            canary::antigravity_cli_version(),
        ),
        _ => (
            match outcome {
                canary::CanaryOutcome::Confirmed => "claude_delivery_canary_confirmed",
                canary::CanaryOutcome::Absent => "claude_delivery_canary_absent",
                canary::CanaryOutcome::Unverified(_) => "claude_delivery_canary_unverified",
            },
            canary::claude_cli_version(),
        ),
    };
    let reason = match outcome {
        canary::CanaryOutcome::Unverified(reason) => Some(truncate_reason(reason)),
        _ => None,
    };
    events::emit(
        &state.project_root,
        state.phase,
        event,
        serde_json::json!({
            "stage": state.stage.to_string(),
            "token_prefix": canary::TOKEN_PREFIX,
            "cli_version": version,
            "reason": reason,
        }),
    );
}

/// The stages the Claude `stream-json` launch has been widened to.
///
/// `Stage::Code` first (D-10): it is where 999.64 was observed — Phase 29 wave
/// 2 dispatched two executors from Code and orphaned both — and it is the
/// stage that actually backgrounds work, so it is the only one that exercises
/// task-notification delivery and the drain gate at all. Define would have
/// been a proxy measurement.
///
/// **The launch argv is stage-blind, so a per-stage capture is evidence about
/// the AGENT and never about the transport** (ROADMAP criterion 1; 34-REVIEW.md
/// R-02). [`devflow_core::agents::ClaudeDriver::build_command`]
/// (`crates/devflow-core/src/agents/claude.rs`) ignores all three of its
/// `_phase`, `_prompt` and `_extra_writable_roots` arguments — verified by
/// reading the body, which returns a fixed `vec![...]`, not by the underscore
/// prefixes — and so returns a **byte-identical** argv for every stage.
/// Membership in this constant therefore selects exactly one thing:
/// [`resolve_launch_shape`]'s pipe-owning branch. Nothing else about the
/// transport varies per stage.
///
/// The consequence is what makes the capture campaign worth running. A capture
/// taken at Plan and a capture taken at Validate differ only in how the agent
/// behaved under that stage's prompt — whether it backgrounded work, whether a
/// `background_tasks_changed` event appears, whether the stream drains. Any
/// difference between two stages' captures is a fact about agent behaviour. It
/// is never a fact about the transport, because the transport was the same
/// bytes both times. Reading a per-stage difference as a transport difference
/// would be a proxy measurement of exactly the kind D-10 rejected.
///
/// Element ORDER here is semantically inert: the constant is consulted with
/// `slice::contains`, so no launch behaviour depends on it. The list is written
/// in `Stage`-enum declaration order for readability only.
///
/// # Per-stage evidence (ROADMAP criterion 1, phase 34)
///
/// Every one of the three `Stage` variants is accounted for by name below —
/// each entry names the capture that authorised it, or, for a stage left off
/// the list, what was attempted and what specifically prevented the evidence.
/// All three are currently ON the list, so no "recorded reason for staying
/// narrow" entry is live; the format is retained so that removing a stage
/// requires writing one rather than deleting a line. The same run also
/// captured the Define and Ship stages (`34-evidence/define/`,
/// `34-evidence/ship/`); v4.0 removed both stages from [`Stage`] (D-01).
///
/// All five of that run's captures come from a SINGLE run — `devflow start --phase 1
/// --no-worktree --agent claude --mode auto` against a throwaway repo
/// scaffolded by `scripts/scratch-dogfood-repo.sh`, on `claude` 2.1.222, driven
/// by a binary whose digest was verified byte-identical to the build made from
/// this tree after the widening. Evidence directories are under
/// `.planning/phases/34-…/34-evidence/{stage}/`.
///
/// - **`Stage::Plan`** — WIDENED on `34-evidence/plan/`. 11 events, 2 turns,
///   11.8 s, `NeverAnnounced`, which [`monitor::CloseRule::should_close`]
///   treats as vacuously drained by design. **Thin by construction:** the
///   scratch scaffold pre-writes the plan, and the agent reported "The
///   deliverable already exists … No work performed". It is evidence that Plan
///   takes the stream path and does not announce background tasks *on a
///   workload with no work in it* — not that Plan never backgrounds work.
/// - **`Stage::Code`** — WIDENED on `34-evidence/code/`. The substantive
///   capture of the run: 455 events, 49 turns, 695 s, 67 Bash / 22 Read /
///   5 Write / 3 Edit and **3 `Agent` sub-agent dispatches**. `NeverAnnounced`
///   throughout — see the refutation recorded in `34-evidence/DRAIN-ANALYSIS.md`.
///   **This capture is NEW and does not supersede Phase 31's transcription.**
///   Phase 31's raw capture was deleted during cleanup and never committed, so
///   that stage survives only as transcription; this capture is a *fresh
///   capture*, taken against a scaffolded single-file probe phase. The two
///   differ in workload shape, tool-use volume and backgrounding pressure —
///   exactly the variables the drain question turns on — so Phase 31's
///   transcription remains the only production-phase evidence for Code.
/// - **`Stage::Validate`** — WIDENED on `34-evidence/validate/`. 126 events,
///   28 turns, 199 s, `NeverAnnounced`. Recorded observation, not diagnosed
///   here: the agent self-reported `PHASE 1 IS NYQUIST-COMPLIANT` and DevFlow
///   still classified the stage as a `loop_back` to Code. That is the
///   validate trust boundary this phase exists to tighten, and the capture is
///   filed as an observation of it rather than as a defect.
///
/// **What none of these establish (D-10, n=1).** Each capture shows the shape
/// occurred ONCE. None of them shows it is the stage's steady behaviour across
/// prompts, phase shapes or CLI versions — Phase 30 needed n=2–3 trials before
/// its drain measurements meant anything. A `NeverAnnounced` reading from a
/// near no-op is the weakest form this evidence takes, and Plan's is that
/// form.
///
/// **Criterion 7 — the D-15 canary refusal runs at the FIRST stage, Plan.**
/// With every stage on the stream path, [`canary_gate`] runs at the run's
/// first launch instead of at Code. A run whose canary returns
/// `Absent`/`Unverified` therefore refuses before any stage completes on the
/// legacy path. This is a real change to unattended behaviour, accepted rather
/// than mitigated: D-15 rejected both alternatives (warn-and-proceed fails
/// unattended; falling back to the legacy path is a silent capability
/// downgrade). On the phase-34 capture run the canary returned `Confirmed` at
/// its first stage (then Define), so the refusal did not fire — it is recorded
/// here on the strength of the code path, not on the strength of having
/// watched it refuse.
const STREAM_JSON_STAGES: &[Stage] = &[Stage::Plan, Stage::Code, Stage::Validate];

/// Whether this launch should use the `stream-json` transport and the
/// pipe-owning monitor.
///
/// **Agent coverage (round-3 D-10):** Claude and Antigravity, purely on
/// `STREAM_JSON_STAGES` membership. Every other agent (codex, pi)
/// takes the capture shape, `StageShape::Capture`. There is no
/// opt-out: Phase 52 removed Claude's pre-31 single-document launch and its
/// flag and environment override, so one predicate governs the launch shape
/// and the D-15 canary gate that protects it.
///
/// **This is a SEQUENCING choice, not a behaviour prediction.** Constraint 1
/// forbids deciding at launch time which stages will background work; it
/// permits rolling a change out one stage at a time. The reason for
/// sequencing at all is evidentiary (D-09): every gate fixture today is
/// labelled SYNTHETIC in-source and no archived capture contains a prompt
/// echo, so the stream parser's production correctness is currently
/// *reasoned, not witnessed*.
///
/// **What widens [`STREAM_JSON_STAGES`]:** a passing acceptance run (D-16/D-18
/// — a two-plan wave where both plans produce a `SUMMARY.md` and merge)
/// producing the first real production `stream-json` capture to verify the
/// parser against. Not a green unit suite, and not "the stage reported
/// Success" — the completion oracle already scored the orphaned Phase 29 stage
/// as Success.
pub(crate) fn stream_launch_enabled(agent: AgentKind, stage: Stage) -> bool {
    matches!(agent, AgentKind::Claude | AgentKind::Antigravity)
        && STREAM_JSON_STAGES.contains(&stage)
}

/// Whether `agent`'s capture-shape launch carries an idle window
/// ([`monitor::StageIo::CaptureIdle`], #378). Lists exactly the agents whose
/// output verdict in `.planning/phases/54.7-unattended-dead-ends/54.7-378-TRIAL.md`
/// is `progressive`, since a window on an agent that writes only at exit would
/// kill its healthy long runs:
///
/// - Codex, listed: `codex: progressive` (growth 1 s, 0 s and 1 s after each
///   tool call's end) and `codex-hang: hangs`; its longest in-tool silence
///   (200 s) is under the window.
/// - pi, unlisted: `pi: final-only` (writes only at exit) and
///   `pi-hang: self-bounded` (it ended a never-returning tool call on its own,
///   31 s after launch; this covers a hung tool call only).
/// - Claude and Antigravity run on the stream shape at every stream stage.
pub(crate) fn capture_idle_enabled(agent: AgentKind) -> bool {
    matches!(agent, AgentKind::Codex)
}

/// The stages whose launch may set GSD's `workflow._auto_chain_active` flag
/// (D-05, `35.1-CONTEXT.md`). One element, deliberately.
///
/// **[`STREAM_JSON_STAGES`] above is the shape precedent and an IMPERFECT
/// analogy.** That constant lists all five stages because its effect is purely
/// a DevFlow-internal transport choice with no upstream consequence: whichever
/// stage it names, the only thing that changes is how DevFlow talks to the
/// child. This flag is not like that. It has *different upstream effects per
/// stage*:
///
/// - At `Stage::Code` it is harmless. `execute-phase.md` reads the flag only to
///   decide whether to auto-approve an ordinary `gate="blocking"` checkpoint;
///   it never chains from it.
/// - At `Stage::Plan` it CHAINS. `plan-phase.md:1564` launches
///   `gsd-execute-phase` when the flag is set, which double-executes the Code
///   stage and misattributes its commits.
///
/// **So "completing" this list toward `Stage::Plan` is a defect, not a
/// finished job.** D-04 spent an adversarial-review round ruling exactly that
/// out, and ROADMAP criterion 3 forbids it. The flag GSD uses for "approve this
/// checkpoint" and the flag it uses for "chain to the next workflow step" are
/// the same boolean upstream; the fix is a gsd-core change splitting them in
/// two — tracked as **G-01** — not a widening of this list. If you arrived here
/// intending to add a stage, that ticket is what you actually want.
///
/// **Why one element and not a `(Stage, FixType)` table (F-6):** the
/// Validate→Code loop-back changes only the prompt text, at the same
/// `state.stage == Stage::Code`. `select_loop_back_fix` returns a `FixType` and
/// never touches `Stage`, and `Stage` has no gaps-only variant — so gaps-only
/// and full-execute are already covered by this single entry, and a keyed table
/// would encode a distinction the source does not have.
const AUTO_CHAIN_ELIGIBLE_STAGES: &[Stage] = &[Stage::Code];

/// Whether this launch may set GSD's chain flag.
///
/// `Mode::Auto` is half the predicate, and it is not incidental (F-1): the
/// flag's whole effect is to let the agent approve checkpoints with no human
/// present. Doing that on a run the operator explicitly chose to SUPERVISE
/// would be a silent behaviour change to an already-shipped mode that nobody
/// asked for. `preflight_interactivity_check` is the file's existing precedent
/// for gating on `state.mode == Mode::Auto` for exactly this reason.
fn auto_chain_flag_eligible(stage: Stage, mode: Mode) -> bool {
    mode == Mode::Auto && AUTO_CHAIN_ELIGIBLE_STAGES.contains(&stage)
}

/// Holds GSD's `workflow._auto_chain_active` at a chosen value for the
/// lifetime of a supervised child, and returns it to `false` on the way out.
///
/// **Every launch shape engages it (54.3, #393).** `run_one_stage` builds it
/// for a stream and a capture launch alike, and drops it in the same frame
/// once the agent returns. It was once stream-only because, before 50-11, the
/// capture arm was a detached shell script with no frame to hang a `Drop` on
/// (`35.1-RESEARCH.md` Pitfall 4); today both shapes run in the runner.
///
/// **Symmetric by design (F-3).** [`Self::engage`] takes the value the launch
/// requires — `true` when eligible, `false` when not — so an INELIGIBLE launch
/// does not merely leave whatever it finds: it actively asserts `false`. That
/// is what closes the hole opened by sending the flag-preserving token on every
/// Code prompt, which disables GSD's own sync-clear safety net: a stale `true`
/// leaked by a previously-interrupted run is overwritten by DevFlow before the
/// agent starts, rather than left for GSD to notice.
///
/// The write is conditional on the value differing
/// ([`gsd_config::set_auto_chain_active`] reads before it writes), so the
/// ineligible path is a genuine no-op on an already-`false` file and does not
/// dirty a tracked file on every stage launch.
///
/// **Restores only its own write (D-46, review 5 V3).** When [`Self::engage`]
/// changed the file, the guard keeps the bytes it read before and the bytes it
/// wrote. On drop, if the file still holds exactly its own write, the earlier
/// bytes go back (temp write, then rename in the same directory), so a file it
/// found without the key, or with the key `false` in another layout, is
/// byte-identical after the stage and never reads as a dirty tree. Those
/// earlier bytes never hold `true`: bytes whose flag reads `true` are not kept
/// (a leaked `true` an ineligible launch clears stays cleared), so 35.1 D-06's
/// `false` on exit stands. Otherwise (the guard wrote nothing,
/// or the file changed during the stage) the drop clears the flag as before, so
/// a leaked `true` is still cleared and an edit made during the stage is kept.
///
/// Errors are logged, never propagated. A hand-edited or absent
/// `.planning/config.json` must not abort a long unattended run — the guard
/// declines to engage and the stage proceeds without checkpoint auto-approval,
/// which is the conservative direction (T-35.1-03).
struct AutoChainGuard {
    config_root: PathBuf,
    /// The file's bytes before `engage` and the bytes `engage` wrote, when
    /// `engage` changed it.
    restore: Option<(Vec<u8>, Vec<u8>)>,
}

impl AutoChainGuard {
    fn engage(config_root: &Path, active: bool) -> Self {
        let path = gsd_config::config_path(config_root);
        // Bytes that hold a `true` flag are never kept for a restore: a leaked
        // `true` that an ineligible launch clears stays cleared (F-3).
        let before = std::fs::read(&path)
            .ok()
            .filter(|_| matches!(gsd_config::auto_chain_active(config_root), Ok(false)));
        let mut restore = None;
        match gsd_config::set_auto_chain_active(config_root, active) {
            Ok(changed) => {
                if changed {
                    info!(
                        "GSD chain flag set to {active} for this stage at {}",
                        path.display()
                    );
                    if let (Some(before), Ok(written)) = (before, std::fs::read(&path)) {
                        restore = Some((before, written));
                    }
                }
            }
            Err(err) => warn!(
                "could not set the GSD chain flag at {}: {err} — proceeding without \
                 checkpoint auto-approval",
                path.display()
            ),
        }
        Self {
            config_root: config_root.to_path_buf(),
            restore,
        }
    }

    /// Put `before` back when the file still holds exactly `written`. `true`
    /// when it did.
    fn restore_own_write(&self, before: &[u8], written: &[u8]) -> bool {
        let path = gsd_config::config_path(&self.config_root);
        if std::fs::read(&path).ok().as_deref() != Some(written) {
            return false;
        }
        let temp = path.with_extension("json.devflow-restore");
        let restored = std::fs::write(&temp, before).and_then(|()| std::fs::rename(&temp, &path));
        match restored {
            Ok(()) => true,
            Err(err) => {
                let _ = std::fs::remove_file(&temp);
                warn!(
                    "could not restore the GSD config at {}: {err}",
                    path.display()
                );
                false
            }
        }
    }
}

impl Drop for AutoChainGuard {
    fn drop(&mut self) {
        if let Some((before, written)) = self.restore.take()
            && self.restore_own_write(&before, &written)
        {
            return;
        }
        if let Err(err) = gsd_config::set_auto_chain_active(&self.config_root, false) {
            warn!(
                "could not clear the GSD chain flag at {}: {err}",
                gsd_config::config_path(&self.config_root).display()
            );
        }
    }
}

/// How long the notify hook of a stop, or of a failed `devflow resume` launch, may run
/// before it is cancelled (54.3 C4, R3-M8, R3-M9). The runner's stop path is the agent's
/// [`devflow_core::agent::TERMINATE_VERIFY_WAIT`] (3 s), monitor's reader drain wait of
/// the same length (3 s) and this bound: 8 s, which leaves [`STOP_HEADROOM`] of the
/// unit's [`crate::service::TIMEOUT_STOP_SEC`] (10 s) before the manager's SIGKILL.
pub(crate) const STOP_NOTIFY_BOUND: Duration = Duration::from_secs(2);

/// What the unit's stop timeout keeps beyond the runner's stop path (see
/// [`STOP_NOTIFY_BOUND`]): time for process start-up, the state commit and the event
/// appends.
#[cfg(test)]
const STOP_HEADROOM: Duration = Duration::from_secs(2);

/// The stop reason an advance records when it stops at a safe point
/// (50-13, R-2).
pub(crate) const ADVANCE_STOP_REASON: &str =
    "stopped during advance: the runner was ended by its unit stop";

/// Whether `state`'s recorded stop reason is one the operator's stop paths write: an
/// advance stopped at a safe point ([`record_advance_stop`]) or the runner's own stop
/// ([`record_runner_stop`](crate::stop_record::record_runner_stop)), built from the same
/// constant and function. Any other
/// stopped state that is not a cap or a pause is a failure (D-03, Q1 = A).
pub(crate) fn operator_stop_recorded(state: &State) -> bool {
    /// The highest signal number the runner's stop reason can name.
    const LAST_SIGNAL: i32 = 64;
    let Some(reason) = state.stop_reason.as_deref() else {
        return false;
    };
    reason == ADVANCE_STOP_REASON
        || [None, Some(StopSource::Socket), Some(StopSource::Ownership)]
            .into_iter()
            .chain((1..=LAST_SIGNAL).map(|signal| Some(StopSource::Signal(signal))))
            .any(|source| runner_stop_reason(source) == reason)
}

/// What an advance reads on this thread (50-13): its stop token, for the advance's
/// safe points. One runner per phase holds the runner lock for the whole run (D-07),
/// so its state writes need no fence.
struct EngagedAdvance {
    token: StopToken,
}

thread_local! {
    /// Set only while [`StopTokenGuard`] is alive. Thread-local, not a
    /// process-global static, so parallel in-crate tests never share it; an
    /// advance run outside the runner (a test calling `advance_with` directly) sees
    /// `None`, and its safe points never stop.
    static ENGAGED_ADVANCE: std::cell::RefCell<Option<EngagedAdvance>> =
        const { std::cell::RefCell::new(None) };
}

/// Makes the runner's stop token visible to the safe points of the advance running
/// on this thread, for as long as the guard lives (RAII, the [`AutoChainGuard`]
/// shape). Dropping it clears the slot.
pub(crate) struct StopTokenGuard {
    /// Keeps the guard on the thread whose slot it set.
    _not_send: std::marker::PhantomData<*const ()>,
}

impl StopTokenGuard {
    /// Engage the foreground runner's run-long token (D-05): the safe points, the gate
    /// wait and the test holds read `token`.
    pub(crate) fn engage_token(token: StopToken) -> Self {
        ENGAGED_ADVANCE.with(|slot| {
            *slot.borrow_mut() = Some(EngagedAdvance { token });
        });
        Self {
            _not_send: std::marker::PhantomData,
        }
    }
}

impl Drop for StopTokenGuard {
    fn drop(&mut self) {
        ENGAGED_ADVANCE.with(|slot| slot.borrow_mut().take());
    }
}

/// Run `f` on the engaged stop token, or return `None` when no supervisor's
/// advance is running on this thread.
pub(crate) fn with_stop_token<R>(f: impl FnOnce(&StopToken) -> R) -> Option<R> {
    let token = ENGAGED_ADVANCE.with(|slot| slot.borrow().as_ref().map(|e| e.token.clone()));
    token.map(|token| f(&token))
}

/// `Gates::close` for a stage of the run. It takes the gate lock, so it must not be
/// called inside a state-write closure.
pub(crate) fn close_gate(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
) -> Result<CloseReport, CliError> {
    Ok(Gates::close(project_root, phase, stage)?)
}

/// Commit one write site's change to the phase's state (D-08), and replace the
/// caller's copy with the state as committed.
///
/// `apply` sets only the fields this site changes, on the state as it is on disk
/// now, so what another writer changed since the caller loaded its copy is kept.
/// Assigning a whole `State` copy in `apply` would re-create the lost update this
/// exists to close.
///
/// A field changed in the caller's copy but not set in `apply` is reverted by the
/// replace. That is on purpose: a field a site forgot to commit shows up in its
/// tests rather than reaching disk by luck through a later write.
///
/// `apply` runs under the state write lock, so it never spawns a process, runs
/// hooks, waits on a gate or takes another lock.
pub(crate) fn commit(state: &mut State, apply: impl FnOnce(&mut State)) -> Result<(), CliError> {
    let (committed, ()) = workflow::update_state(&state.project_root, state.phase, |s| {
        apply(s);
        Ok::<_, CliError>(())
    })?;
    *state = committed;
    Ok(())
}

/// Commit a rejected gate's `note` as the run's relaunch note
/// ([`State::relaunch_note`], GATE-01 / D-39), for the relaunch of the stage the
/// gate stopped at. A rejection with a note replaces an earlier one; a rejection
/// with none keeps it, so a second failure answered without a note does not
/// drop what the operator already asked for at this stage. Writes nothing when
/// there is no note. The note leaves with the stage (`transition`, the Validate
/// loop-back to Code, `finish_run`).
pub(crate) fn record_relaunch_note(
    state: &mut State,
    note: Option<String>,
) -> Result<(), CliError> {
    let Some(note) = note else {
        return Ok(());
    };
    commit(state, |s| s.relaunch_note = Some(note))
}

/// An advance safe point (50-13, R-2): when a stop has been requested
/// ([`stop_requested_at_safe_point`]), record the stop in `state` and return `true`, so
/// the caller returns at once without launching anything (a supervisor's `finish` answers
/// a parked caller `stopped`). `false` with no stop requested.
fn stopped_at_safe_point(state: &mut State, safe_point: u8) -> Result<bool, CliError> {
    if !stop_requested_at_safe_point() {
        return Ok(false);
    }
    record_advance_stop(state, safe_point)?;
    Ok(true)
}

/// The test half of an advance safe point, for a caller that must clear
/// something before it calls [`record_advance_stop`]: `true` when the
/// engaged token's stop has been requested (the run is then marked ended as a stop).
/// A thread with no engaged token never stops here: the runner, the one process that
/// catches stop signals, engages its token before its first advance.
pub(crate) fn stop_requested_at_safe_point() -> bool {
    with_stop_token(StopToken::safe_point) == Some(SafePoint::StopHere)
}

/// Persist a stop an advance honoured at `safe_point`: `stopped` with
/// [`ADVANCE_STOP_REASON`] and `gate_pending` cleared in one write, and an
/// `advance_stopped` event naming the point. #531 (D-41.1): a stop no `devflow stop`
/// sent ([`classify_stop`](crate::stop_record::classify_stop) on the runner's stop
/// token's source and the state's launch id) writes
/// [`unasked_stop_reason`](crate::stop_record::unasked_stop_reason) instead.
///
/// [`write_advance_stop`](crate::stop_record::write_advance_stop) bounds the lock wait
/// (#397, D-07). A stop that lands with a failed directory sync keeps its event.
/// If the write never lands, its callers propagate the error, and the runner's own
/// [`record_runner_stop`](crate::stop_record::record_runner_stop), bounded the same
/// way, then takes the stop.
pub(crate) fn record_advance_stop(state: &mut State, safe_point: u8) -> Result<(), CliError> {
    let cause = crate::stop_record::classify_stop(
        &state.project_root,
        state.phase,
        with_stop_token(StopToken::stop_source).flatten(),
        state.launch_id.as_deref(),
    );
    let reason = match cause {
        crate::stop_record::StopCause::Operator => ADVANCE_STOP_REASON.to_string(),
        crate::stop_record::StopCause::Unasked { signal, cause, .. } => {
            crate::stop_record::unasked_stop_reason(cause.as_deref(), signal)
        }
    };
    crate::stop_record::write_advance_stop(state, &reason, safe_point)
}

/// How a gate wait ended (safe point 4).
#[derive(Debug)]
pub(crate) enum GateWaitEnd {
    /// The gate was answered.
    Answered(devflow_core::gates::GateResponse),
    /// No answer arrived within the timeout.
    TimedOut,
    /// The supervisor running this advance was stopped during the wait.
    Stopped,
}

/// A gate wait (50-13, R-2, safe point 4), for one gate id's answer and no other
/// (D-04, D-05). It holds no write lock. Inside a supervisor's advance the run is
/// `GateWait` for the wait and `Advancing` again after it, and the wait is cancelled
/// by the supervisor's stop token, so a SIGTERM/SIGINT or socket stop ends it within
/// about a second as [`GateWaitEnd::Stopped`]. With no engaged token no stop cancels
/// it: only the runner catches stop signals, and it engages its token first.
///
/// # Errors
/// A file in this gate's slot that does not bind to it could not be set aside, because
/// the gate closed or was replaced, or its lock or the file could not be taken. The
/// wait ends and the file stays where it is (R-09).
pub(crate) fn wait_for_gate_response(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate_id: &GateId,
    timeout_secs: u64,
) -> Result<GateWaitEnd, CliError> {
    let token = with_stop_token(StopToken::clone);
    if let Some(token) = &token {
        token.enter(OwnerPhase::GateWait);
    }
    #[cfg(test)]
    test_hold("in_gate_wait");
    let outcome = await_bound_answer(project_root, phase, stage, gate_id, timeout_secs, || {
        token.as_ref().is_some_and(StopToken::stop_requested)
    });
    if let Some(token) = &token {
        token.enter(OwnerPhase::Advancing);
    }
    Ok(match outcome? {
        Some(answer) => GateWaitEnd::Answered(answer.response),
        None if stop_requested_at_safe_point() => GateWaitEnd::Stopped,
        None => GateWaitEnd::TimedOut,
    })
}

/// `Gates::await_answer`, setting aside each file in the slot that does not bind to
/// `gate_id` and waiting again with the time left (R-09: the read itself moves nothing).
/// Returns the gate's answer, or `None` on a timeout or a cancel.
fn await_bound_answer(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    gate_id: &GateId,
    timeout_secs: u64,
    cancel: impl Fn() -> bool,
) -> Result<Option<GateAnswer>, CliError> {
    let started = std::time::Instant::now();
    loop {
        let left = timeout_secs.saturating_sub(started.elapsed().as_secs());
        match Gates::await_answer(project_root, phase, stage, gate_id, left, &cancel) {
            AwaitOutcome::Unbound { reason } => {
                Gates::set_aside_unbound(project_root, phase, stage, gate_id).map_err(|err| {
                    CliError::Message(format!(
                        "phase {phase}: the wait for {stage} gate {gate_id} ended: the file in \
                         its answer slot does not bind to it ({reason}) and was not set aside: \
                         {err}"
                    ))
                })?;
            }
            AwaitOutcome::Answered(answer) => return Ok(Some(answer)),
            AwaitOutcome::TimedOut | AwaitOutcome::Cancelled => return Ok(None),
        }
    }
}

/// How long a [`test_hold`] waits for its release file.
#[cfg(test)]
const TEST_HOLD_WAIT: Duration = Duration::from_secs(30);

#[cfg(test)]
thread_local! {
    /// The stages [`run_one_stage`] has begun on this runner thread, so the
    /// `after_stop_check` hold skips the runner's first stage (run with the stop
    /// token already engaged) and holds only before a later one.
    static RUNNER_STAGES_BEGUN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Test-only hold point (50-13): inside a supervisor's own advance (a stop
/// token engaged), when `DEVFLOW_TEST_HOLD` is `<point>:<path>` for this
/// `point`, write `<path>.held` and wait (bounded by [`TEST_HOLD_WAIT`]) until
/// `<path>` exists, so a test can land a stop, a signal or a kill in a chosen
/// window. A launch made outside an advance (the test's own first launch)
/// never holds. Compiled out of non-test builds, together with every call.
///
/// Stop handshake (54.5-10, #333): a release whose content is `stop` returns
/// only once this thread's stop token reads set, and then writes
/// `<path>.stop-seen`. The signal dispatcher sets the token asynchronously
/// after a SIGTERM, so a plain release can outrun it and let the held runner
/// pass a stop check before the stop lands. On timeout nothing is written, so
/// the test fails naming the handshake. Any other content releases at once.
#[cfg(test)]
pub(crate) fn test_hold(point: &str) {
    if with_stop_token(|_| ()).is_none() {
        return;
    }
    let Ok(hold) = std::env::var("DEVFLOW_TEST_HOLD") else {
        return;
    };
    let Some((at, path)) = hold.split_once(':') else {
        return;
    };
    if at != point {
        return;
    }
    let _ = std::fs::write(format!("{path}.held"), "");
    let release = Path::new(path);
    let deadline = std::time::Instant::now() + TEST_HOLD_WAIT;
    while !release.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    if std::fs::read_to_string(release).is_ok_and(|content| content == "stop") {
        let stop_set = || with_stop_token(StopToken::stop_requested) == Some(true);
        while !stop_set() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        if stop_set() {
            let _ = std::fs::write(format!("{path}.stop-seen"), "");
        }
    }
}

/// Test-only hold point (50.1-16) for a launcher, which [`test_hold`] never holds
/// outside an engaged advance: when `DEVFLOW_TEST_LAUNCH_HOLD` is `<point>:<path>`
/// for this `point`, append a line to `<path>.held` and wait (bounded by
/// [`TEST_HOLD_WAIT`]) until `<path>` exists. One line per arrival, so a test can
/// count the launchers that reached it. Points: `guarded`, after the live-run guard
/// inside the reservation's write-lock closure; `reserved`, after that write;
/// `holder_claimed`, once a foreground process holds the phase (for `start` and `resume`,
/// with its reservation pending and no supervisor yet); and `before_publish_save`, once
/// the supervisor has answered its ping.
/// Compiled out of non-test builds, together with every call.
#[cfg(test)]
pub(crate) fn launch_test_hold(point: &str) {
    use std::io::Write as _;
    let Ok(hold) = std::env::var("DEVFLOW_TEST_LAUNCH_HOLD") else {
        return;
    };
    let Some((at, path)) = hold.split_once(':') else {
        return;
    };
    if at != point {
        return;
    }
    if let Ok(mut held) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(format!("{path}.held"))
    {
        let _ = writeln!(held, "{point}");
    }
    let release = Path::new(path);
    let deadline = std::time::Instant::now() + TEST_HOLD_WAIT;
    while !release.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The label a launch shape carries in `stage_launched` and on stdout.
fn launch_label(launch: &StageShape) -> &'static str {
    match launch {
        StageShape::Stream { .. } => "stream",
        StageShape::Capture => "capture",
    }
}

/// The foreground runner (D-02): `devflow __runner`, what a phase's user unit runs.
///
/// It takes the phase's runner lock before anything else and holds it until it
/// returns (D-07), and only then reports ready to systemd (D-04a), so a runner that
/// cannot take the lock fails the unit's start. It never takes the phase holder. It then
/// runs the saved stage in this process ([`monitor::run_stage`], under one
/// [`StopToken`] for the whole run), advances, and runs each stage the advance hands
/// back, until there is none. Any error ends the runner non-zero with the error on
/// stderr. No agent is spawned and no gate is waited on inside a state-write closure.
///
/// A SIGTERM or SIGINT (D-05) reaches the run's token through one signal dispatcher,
/// started before READY and kept until this returns: it ends a running agent's group,
/// and flags a stop the advance's safe points and gate wait read. The run then records
/// `stopped` and returns [`STOPPED_EXIT_CODE`](devflow_core::stop::STOPPED_EXIT_CODE)
/// ([`settle_advance`]), or, when the stop could not be recorded (#527),
/// [`STOP_UNRECORDED_EXIT_CODE`](crate::stop_record::STOP_UNRECORDED_EXIT_CODE).
pub(crate) fn run_runner(project_root: &Path, phase: PhaseId) -> Result<i32, CliError> {
    devflow_core::stop::install_signal_pipe().map_err(|err| {
        CliError::Message(format!(
            "the runner could not install its stop handling: {err}"
        ))
    })?;
    let _runner_lock = devflow_core::liveness::claim_runner_lock(project_root, phase)
        .map_err(|err| CliError::Message(format!("phase {phase}: {err}")))?;
    let token = StopToken::for_run();
    // The signal pipe's only reader, from before READY until this returns.
    let _signals = devflow_core::stop::spawn_signal_dispatcher(token.clone()).map_err(|err| {
        CliError::Message(format!(
            "the runner could not start its signal dispatcher: {err}"
        ))
    })?;
    crate::service::notify_ready().map_err(|err| {
        CliError::Message(format!(
            "the runner could not report ready to systemd: {err}"
        ))
    })?;
    let _token_slot = StopTokenGuard::engage_token(token.clone());
    let mut state = workflow::load_state(project_root, phase)?;
    let first = runner_first_step(&mut state);
    let mut settled = settle_advance(project_root, phase, &token, first)?;
    loop {
        let launch = match settled {
            Settled::Next(launch) => *launch,
            Settled::Exit(code) => return Ok(code),
        };
        let result = run_one_stage(project_root, phase, launch, &token)?;
        settled = settle_advance(project_root, phase, &token, result)?;
        // After the hand-back, before the next stage begins.
        #[cfg(test)]
        if matches!(settled, Settled::Next(_)) {
            test_hold("before_runner_stage");
        }
    }
}

/// The runner's first step, from the saved state (D-02): the launch of `state.stage`,
/// handed back for [`run_runner`]'s loop to run (a launch a preflight gate's approval
/// starts comes back the same way). `None` when the launch resolved without one.
///
/// A state that still reads `gate_pending` refuses: `start` writes a fresh state and
/// `resume` clears the flag and closes the phase's gates under its holder before it
/// launches, so a pending gate here was left by no launcher, and the runner, which
/// cannot rebuild the dead waiter's question, names `devflow resume`.
///
/// D-11 (review item 7): after a stop, crash or reboot during review, resume
/// the round directly if the saved Validate PASS still applies.
fn runner_first_step(state: &mut State) -> Result<Option<StageLaunch>, CliError> {
    if state.gate_pending {
        return Err(CliError::Message(format!(
            "phase {phase}: the saved state still waits on a {stage} gate no runner holds; \
             run `devflow resume --phase {phase}` to rerun the stage",
            phase = state.phase,
            stage = state.stage
        )));
    }
    if state.review_running && state.stage == Stage::Validate {
        let project_root = state.project_root.clone();
        if let Some(result) = crate::pipeline_outcomes::resume_review_round(&project_root, state)? {
            return Ok(result);
        }
        commit(state, |state| state.review_running = false)?;
    }
    launch_stage(state, None, None)
}

/// What the runner does after an advance result: run the next stage, or exit with a code.
enum Settled {
    Next(Box<StageLaunch>),
    Exit(i32),
}

/// Read one advance result in the runner's fixed order (review r3 codex-2 + agy-2): a
/// state on disk that reads finished ends the run with 0 and writes nothing, since a
/// permitted finish wins over a late stop; then a stop requested on the run's token is
/// recorded ([`record_runner_stop`](crate::stop_record::record_runner_stop)) and ends it
/// with [`crate::stop_record::exit_code`] of the record (#527: 143 only for a stop on
/// disk), after an `Ok` or an `Err` alike, so a gate wait a stop ended never reaches the
/// failed-advance route; then an `Err` is a failed advance ([`recover_failed_advance`]),
/// whose result is read in the same order; otherwise `Some` runs the next stage, unless
/// the state on disk reads stopped and not finished (#269:
/// [`honour_a_recorded_stop`](crate::stop_record::honour_a_recorded_stop) ends the run
/// with [`STOPPED_EXIT_CODE`] and drops the launch), and `None` ends the run with
/// [`runner_exit_code`].
fn settle_advance(
    project_root: &Path,
    phase: PhaseId,
    token: &StopToken,
    result: Result<Option<StageLaunch>, CliError>,
) -> Result<Settled, CliError> {
    if let Some(settled) = settled_by_finish_or_stop(project_root, phase, token) {
        return Ok(settled);
    }
    let next = match result {
        Ok(next) => next,
        Err(err) => {
            let recovered = recover_failed_advance(project_root, phase, &err);
            if let Some(settled) = settled_by_finish_or_stop(project_root, phase, token) {
                return Ok(settled);
            }
            recovered?
        }
    };
    Ok(match next {
        Some(launch) => {
            // #269 (D-32): a stop written into the state, not on the token, ends the run
            // here too; the handed-back launch is dropped.
            if let Some(code) = crate::stop_record::honour_a_recorded_stop(project_root, phase) {
                notify_operator_stop(project_root, phase);
                return Ok(Settled::Exit(code));
            }
            Settled::Next(Box::new(launch))
        }
        None => Settled::Exit(runner_exit_code(
            workflow::load_state(project_root, phase).ok().as_ref(),
        )),
    })
}

/// The first two steps of [`settle_advance`]'s order: a finished state, then a stop.
fn settled_by_finish_or_stop(
    project_root: &Path,
    phase: PhaseId,
    token: &StopToken,
) -> Option<Settled> {
    if workflow::load_state(project_root, phase).is_ok_and(|state| state.finished) {
        return Some(Settled::Exit(0));
    }
    if token.stop_requested() {
        let record =
            crate::stop_record::record_runner_stop(project_root, phase, token.stop_source());
        if matches!(
            record,
            crate::stop_record::StopRecord::Recorded
                | crate::stop_record::StopRecord::AlreadyRecorded
        ) {
            notify_operator_stop(project_root, phase);
        }
        return Some(Settled::Exit(crate::stop_record::exit_code(&record)));
    }
    None
}

/// The one stop notification (54.3 C4, D-10): once the stop is recorded, whether
/// the gate wait recorded it ([`record_advance_stop`]) or the runner did
/// ([`record_runner_stop`](crate::stop_record::record_runner_stop), which notifies
/// nothing itself), a state whose stop is the
/// operator's runs the hook once with [`StopKind::Stopped`], bounded by
/// [`STOP_NOTIFY_BOUND`]. #531 (D-41.1): a stop no `devflow stop` sent
/// ([`unasked_stop_recorded`](crate::stop_record::unasked_stop_recorded)) runs it once
/// with [`StopKind::Failed`] and `unexpected` set. A state that does not load, or another
/// stop, sends nothing.
fn notify_operator_stop(project_root: &Path, phase: PhaseId) {
    let Ok(state) = workflow::load_state(project_root, phase) else {
        return;
    };
    let unexpected = crate::stop_record::unasked_stop_recorded(&state);
    if !unexpected && !operator_stop_recorded(&state) {
        return;
    }
    let reason = devflow_core::gates::render_gate_context(
        state.stop_reason.as_deref().unwrap_or_default(),
        devflow_core::gates::GATE_CONTEXT_DISPLAY_CHARS,
    );
    let (kind, context) = if unexpected {
        (
            StopKind::Failed,
            format!(
                "phase {phase} stopped unexpectedly at {}: {reason}",
                state.stage
            ),
        )
    } else {
        (
            StopKind::Stopped,
            format!("phase {phase} stopped at {}: {reason}", state.stage),
        )
    };
    notify_stop_within_bound(project_root, phase, state.stage, kind, &context, unexpected);
}

/// Run the notify hook once for `kind` at `stage`, cancelled once [`STOP_NOTIFY_BOUND`]
/// has passed, then record `notify_fired` naming the stop. For the stops whose process
/// is ending: the runner's stop, inside the unit's stop timeout, and a failed
/// `devflow resume` launch (R3-M8). The command comes from this process's environment.
pub(crate) fn notify_within_stop_bound(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    kind: StopKind,
    context: &str,
) {
    notify_stop_within_bound(project_root, phase, stage, kind, context, false);
}

/// [`notify_within_stop_bound`] with the hook's and the event's `unexpected` flag
/// (#531: a stop no `devflow stop` sent).
fn notify_stop_within_bound(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    kind: StopKind,
    context: &str,
    unexpected: bool,
) {
    let started = std::time::Instant::now();
    let cancel = || started.elapsed() >= STOP_NOTIFY_BOUND;
    crate::gate_notify::fire(phase, stage, context, unexpected, None, &cancel);
    events::emit(
        project_root,
        phase,
        "notify_fired",
        serde_json::json!({
            "stage": stage.to_string(),
            "unexpected": unexpected,
            "stop": kind.name(),
        }),
    );
}

/// The stop reason the runner records for a stop from `source` (D-05).
pub(crate) fn runner_stop_reason(source: Option<StopSource>) -> String {
    match source {
        Some(StopSource::Signal(signal)) if signal == libc::SIGTERM => {
            "stopped by SIGTERM to the runner".to_string()
        }
        Some(StopSource::Signal(signal)) if signal == libc::SIGINT => {
            "stopped by SIGINT to the runner".to_string()
        }
        Some(source) => format!("stopped by the runner ({source:?})"),
        None => "stopped by the runner".to_string(),
    }
}

/// Run one handed-back stage in this process and advance past it: the advance's result,
/// or, when the stage could not be started, the result of routing that failure through
/// [`handle_infra_outcome`] after [`failed_start`]'s event (never silent, W-2).
fn run_one_stage(
    project_root: &Path,
    phase: PhaseId,
    mut launch: StageLaunch,
    token: &StopToken,
) -> Result<Result<Option<StageLaunch>, CliError>, CliError> {
    // A stop that arrived during the hand-back starts no stage.
    if token.stop_requested() {
        return Ok(Ok(None));
    }
    // After the pre-launch check, before a stage after the runner's first begins.
    #[cfg(test)]
    if RUNNER_STAGES_BEGUN.with(std::cell::Cell::get) >= 1 {
        test_hold("after_stop_check");
    }
    if let Err(err) = begin_runner_stage(&launch) {
        // #584 item 11: a stage a hop committed that the runner cannot begin is the
        // handoff's relaunch failure, never an ordinary advance failure (D-07). A stop
        // that landed after the check above is the runner's to settle first, as for
        // any other failed begin (re-review 2).
        if let Some(relaunch) = launch.relaunch.as_ref()
            && !token.stop_requested()
        {
            let stage = launch.state.stage;
            let (event, payload, reason) =
                failed_start(stage, launch.state.agent, Some(relaunch), &err.to_string());
            events::emit(project_root, phase, event, payload);
            let mut state = workflow::load_state(project_root, phase)?;
            return Ok(handle_infra_outcome(
                project_root,
                &mut state,
                stage,
                Some(reason),
            ));
        }
        return Ok(Err(err));
    }
    #[cfg(test)]
    RUNNER_STAGES_BEGUN.with(|begun| begun.set(begun.get() + 1));
    let stage = launch.state.stage;
    let agent = launch.state.agent;
    let relaunch = launch.relaunch.clone();
    let run_started_at = launch.state.started_at.clone();
    let overrides = std::mem::take(&mut launch.overrides);
    // Every launch shape engages the guard (54.3, #393): both run in this frame,
    // so the drop below bounds the flag to the agent's lifetime either way.
    let auto_chain_guard = AutoChainGuard::engage(
        launch
            .state
            .worktree_path
            .as_deref()
            .unwrap_or(&launch.state.project_root),
        auto_chain_flag_eligible(stage, launch.state.mode),
    );
    // D-10, D-12: the agent's question gates notify from here, the process whose
    // environment carries the command; the `__ask` server runs no hook. Dropped with
    // the guard, so the watch runs only while the stage does.
    let question_watch =
        crate::pipeline_gate::QuestionNotifyWatch::engage(&launch.state.project_root, phase, stage);
    let ran = monitor::run_stage(runner_stage_spec(launch), token).map_err(|err| match err {
        // `MonitorError::Io`'s text names a monitor spawn; here the agent is spawned.
        monitor::MonitorError::Io(io) => {
            CliError::Message(format!("could not spawn the agent: {io}"))
        }
        other => CliError::Message(other.to_string()),
    });
    // Before the advance: the flag and the question watch live as long as the agent does.
    drop(auto_chain_guard);
    drop(question_watch);
    // D-17: the agent ran with the overrides in its prompt. A lost line makes the
    // next launch repeat them, which errs toward telling the agent twice.
    if ran.is_ok() && !overrides.is_empty() {
        events::emit(
            project_root,
            phase,
            events::OVERRIDES_DELIVERED,
            serde_json::json!({ "run_started_at": run_started_at, "override_ids": overrides }),
        );
    }
    let outcome = match ran {
        Ok(outcome) => outcome,
        // Re-review 3: a stop that landed before the agent could be spawned is the
        // runner's to settle first, as for a stage that could not begin.
        Err(err) if token.stop_requested() => return Ok(Err(err)),
        Err(err) => {
            let (event, payload, reason) =
                failed_start(stage, agent, relaunch.as_ref(), &err.to_string());
            events::emit(project_root, phase, event, payload);
            let mut state = workflow::load_state(project_root, phase)?;
            return Ok(handle_infra_outcome(
                project_root,
                &mut state,
                stage,
                Some(reason),
            ));
        }
    };
    if outcome == AgentOutcome::Stopped {
        eprintln!("phase {phase}: stage {stage} was stopped; nothing advances");
        return Ok(Ok(None));
    }
    Ok(advance_for_stage(project_root, phase, Some(stage)))
}

/// Route an `Err` out of a launch preparation or an advance (a missing agent binary at
/// the next stage, say) through [`failed_advance`]'s event and [`handle_infra_outcome`]
/// for the stage the state on disk now records (review r2 codex-6). Its result feeds the
/// loop; an `Err` from it, or a state that no longer reads, ends the runner non-zero.
fn recover_failed_advance(
    project_root: &Path,
    phase: PhaseId,
    err: &CliError,
) -> Result<Option<StageLaunch>, CliError> {
    // 54.3 R3-C4: an abort that could not be recorded left the run as it was; it ends the
    // runner with its own error, never an infra failure, so the run stays resumable.
    // #519 WR-01 (#526 item 7): an answer whose decision could not be read consumed
    // nothing either (#507); the gate stays pending with its answer unclaimed, so it is
    // passed through the same way and no infra failure replaces the gate.
    match err {
        CliError::AbortNotRecorded(text) => {
            return Err(CliError::AbortNotRecorded(text.clone()));
        }
        CliError::GateDecisionUnreadable(text) => {
            return Err(CliError::GateDecisionUnreadable(text.clone()));
        }
        _ => {}
    }
    let mut state = workflow::load_state(project_root, phase).map_err(|load_err| {
        CliError::Message(format!(
            "phase {phase}: {err}; the runner could not read the state to gate it: {load_err}"
        ))
    })?;
    let stage = state.stage;
    let (event, payload, reason) = failed_advance(phase, stage, state.agent, &err.to_string());
    events::emit(project_root, phase, event, payload);
    handle_infra_outcome(project_root, &mut state, stage, Some(reason))
}

/// The event, its payload and the infra reason for a stage the runner could not start
/// (W-2). With `relaunch` it is the handoff's `agent_handoff_relaunch_failed`, with the
/// keys every handoff path writes and a reason naming the denial or the utilization hop
/// (#583), so the paths cannot drift; without one it is `stage_launch_failed`.
fn failed_start(
    stage: Stage,
    agent: AgentKind,
    relaunch: Option<&HandoffRelaunch>,
    error: &str,
) -> (&'static str, serde_json::Value, String) {
    match relaunch {
        Some(HandoffRelaunch {
            from,
            to,
            rate_limit,
            reason,
        }) => {
            let after = match reason {
                HandoffReason::Utilization => "after a utilization handoff".to_string(),
                _ => format!(
                    "after the rate limit: {}",
                    rate_limit.as_deref().unwrap_or("no reason given")
                ),
            };
            (
                "agent_handoff_relaunch_failed",
                serde_json::json!({
                    "stage": stage.to_string(),
                    "from_agent": from.to_string(),
                    "to_agent": to.to_string(),
                    "reason": error,
                }),
                format!(
                    "the handoff to {to} could not relaunch the {stage} stage: {error} ({after})"
                ),
            )
        }
        None => (
            "stage_launch_failed",
            serde_json::json!({
                "stage": stage.to_string(),
                "agent": agent.to_string(),
                "error": error,
            }),
            format!("the runner could not start the {stage} agent: {error}"),
        ),
    }
}

/// The event, its payload and the infra reason for a launch preparation or advance the
/// runner could not complete (review r2 codex-6): `runner_advance_failed`.
fn failed_advance(
    phase: PhaseId,
    stage: Stage,
    agent: AgentKind,
    error: &str,
) -> (&'static str, serde_json::Value, String) {
    (
        "runner_advance_failed",
        serde_json::json!({
            "stage": stage.to_string(),
            "agent": agent.to_string(),
            "error": error,
        }),
        format!("the runner could not advance phase {phase} at the {stage} stage: {error}"),
    )
}

/// The runner's exit code for the state on disk after its loop (review r2 agy-3): 0 for
/// a run that reads finished, stopped by its own `--until` cap
/// ([`until_cap_fired`](crate::pipeline_gate::until_cap_fired), its stop reason
/// included, so a refused relaunch at the capped stage is 1, M1), or
/// halted by a pause (#342, a clean stop, read from its stop reason because the
/// loop-back halt leaves `stage` at Code); 1 when the state is absent (an abort cleared
/// it), stopped any other way, or anything else.
pub(crate) fn runner_exit_code(state: Option<&State>) -> i32 {
    match state {
        Some(state) if state.finished => 0,
        Some(state) if crate::pipeline_gate::until_cap_fired(state) => 0,
        Some(state) if crate::pipeline_gate::pause_fired(state) => 0,
        _ => 1,
    }
}

/// What the runner does before each [`monitor::run_stage`], in place of what the
/// supervised path's launch does around its spawn: archive the previous capture
/// ([`archive_prior_capture`]), register the phase (best effort, as a supervised
/// launch does), and emit `stage_launched` with this runner's pid.
fn begin_runner_stage(launch: &StageLaunch) -> Result<(), CliError> {
    #[cfg(test)]
    if BEGIN_FAILS.get() {
        return Err(CliError::Message(
            "test fault: the stage could not begin".to_string(),
        ));
    }
    let state = &launch.state;
    archive_prior_capture(state, launch.archived_stage)?;
    let cache_dir = launch_cache_dir()?;
    let _ = devflow_core::registry::register_in(&cache_dir, &state.project_root, state.phase);
    let label = launch_label(&launch.launch);
    let runner_pid = std::process::id();
    events::emit(
        &state.project_root,
        state.phase,
        "stage_launched",
        serde_json::json!({
            "stage": state.stage.to_string(),
            "agent": state.agent.to_string(),
            "launch": label,
            "runner_pid": runner_pid,
        }),
    );
    println!(
        "stage {} → launched {} (runner pid {runner_pid}, {label})",
        state.stage,
        agents::driver_for(state.agent).name()
    );
    Ok(())
}

/// The [`monitor::StageSpec`] the runner runs `launch` with.
fn runner_stage_spec(launch: StageLaunch) -> monitor::StageSpec {
    let StageLaunch {
        state,
        program,
        args,
        extra_env,
        launch,
        ..
    } = launch;
    let io = match launch {
        StageShape::Stream { prompt } => monitor::StageIo::Stream {
            prompt,
            idle_timeout: monitor::idle_timeout_setting_for(state.agent).timeout,
        },
        StageShape::Capture if capture_idle_enabled(state.agent) => monitor::StageIo::CaptureIdle {
            idle_timeout: monitor::idle_timeout_setting_for(state.agent).timeout,
        },
        StageShape::Capture => monitor::StageIo::Capture,
    };
    let mut spec = monitor::StageSpec::new(
        state.project_root.clone(),
        state.phase,
        state.agent,
        program,
        io,
    );
    spec.stage = Some(state.stage);
    spec.workdir = state
        .worktree_path
        .clone()
        .unwrap_or_else(|| state.project_root.clone());
    spec.args = args;
    spec.envs = extra_env;
    // An open question holds the idle window for at most one capped call plus
    // its client margin of silence (OD-1 (b), review concern 13).
    spec.question_wait = Some(Duration::from_secs(
        agents::ASK_HOLD_CAP_SECS + agents::ASK_CLIENT_TIMEOUT_MARGIN_SECS,
    ));
    spec
}

/// Resolve, once per launch, the cache directory a launch registers and reserves
/// under (50-10): [`devflow_core::registry::cache_dir`]. There is no environment
/// override: the test-build branch below is selected at compile time.
#[cfg(not(test))]
pub(crate) fn launch_cache_dir() -> Result<PathBuf, CliError> {
    devflow_core::registry::cache_dir().ok_or_else(|| {
        CliError::Message(
            "cannot resolve DevFlow's cache directory for this launch: set HOME, \
             XDG_CACHE_HOME or DEVFLOW_CACHE_DIR"
                .to_string(),
        )
    })
}

/// The test build of [`launch_cache_dir`] (50-10, D-07): the cache dir comes from the
/// test process's own `DEVFLOW_CACHE_DIR`, which only a child test process given one
/// through `run_hermetic_test_in_child`'s `extra_env` has, so an in-crate test that
/// resolves a cache dir any other way fails here, loudly, instead of registering under
/// the developer's real HOME.
#[cfg(test)]
pub(crate) fn launch_cache_dir() -> Result<PathBuf, CliError> {
    std::env::var_os("DEVFLOW_CACHE_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| {
            CliError::Message(
                "in-crate test launched a stage without a hermetic DEVFLOW_CACHE_DIR; \
                 run it through run_hermetic_test_in_child with extra_env"
                    .to_string(),
            )
        })
}

/// The handoff a [`StageLaunch`] relaunches the stage after (SUPV-02): a denial or a
/// utilization hop (#583), so a runner that cannot start it names the handoff
/// ([`failed_start`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HandoffRelaunch {
    /// The agent the handoff left.
    pub(crate) from: AgentKind,
    /// The fallback the stage was handed to.
    pub(crate) to: AgentKind,
    /// The denial's reason when the handoff followed one and the outcome gave it;
    /// `None` for a utilization hop.
    pub(crate) rate_limit: Option<String>,
    /// Why the run was handed off: a denial or a utilization hop (#583).
    pub(crate) reason: HandoffReason,
}

/// Give the phase back after a `start` that failed, or returned without launching: a
/// state its own guard write `created` (no run was ever written into it) is removed,
/// and otherwise nothing changes. The phase holder the caller still holds keeps every
/// other launcher out until then (D-07). A failure here is only warned about.
pub(crate) fn abandon_reservation(project_root: &Path, phase: PhaseId, created: bool) {
    if !created {
        return;
    }
    if let Err(err) = workflow::clear_state(project_root, phase) {
        eprintln!("warning: could not remove phase {phase}'s unlaunched state: {err}");
    }
}

/// One stage launch, resolved and not yet spawned, with the state as committed. The foreground
/// runner runs it in its own process ([`run_runner`]).
#[derive(Debug)]
pub(crate) struct StageLaunch {
    /// The state the launch was resolved from, as committed.
    pub(crate) state: State,
    /// The agent program.
    pub(crate) program: String,
    /// The agent's argv after the program.
    pub(crate) args: Vec<String>,
    /// The adapter environment.
    pub(crate) extra_env: Vec<(String, String)>,
    /// The stage whose capture this launch archives, when it is not `state.stage`.
    pub(crate) archived_stage: Option<Stage>,
    /// The supervision shape.
    pub(crate) launch: StageShape,
    /// The handoff this launch relaunches the stage after (a denial or a utilization
    /// hop), set by [`relaunch_after_handoff`].
    pub(crate) relaunch: Option<HandoffRelaunch>,
    /// The `override_id`s whose override section this launch's prompt carries
    /// (D-17), recorded as delivered once the agent ran.
    pub(crate) overrides: Vec<String>,
}

/// Commit the state before anything is spawned, as this save always has, so the launch
/// carries the state on disk, and return the launch.
/// It once also cleared the previous stage's monitor pid (WR-04, 18-fix); that field is
/// gone from the CLI (50-22).
fn stage_launch(
    state: &mut State,
    program: &str,
    args: &[String],
    extra_env: &[(String, String)],
    archived_stage: Option<Stage>,
    launch: StageShape,
) -> Result<StageLaunch, CliError> {
    commit(state, |_| {})?;
    Ok(StageLaunch {
        state: state.clone(),
        program: program.to_string(),
        args: args.to_vec(),
        extra_env: extra_env.to_vec(),
        archived_stage,
        launch,
        relaunch: None,
        overrides: Vec::new(),
    })
}

/// Archive the previous launch's capture before this launch overwrites it: `-stdout`
/// and `-exit` move into history and `-idle-timeout` and `-agent-pid` are removed
/// ([`agent_result::archive_phase_files`]), with a `capture_archived` event when
/// anything was archived.
pub(crate) fn archive_prior_capture(
    state: &State,
    archived_stage: Option<Stage>,
) -> Result<(), CliError> {
    if let Some(stamp) = agent_result::archive_phase_files(
        &state.project_root,
        state
            .worktree_path
            .as_deref()
            .unwrap_or(&state.project_root),
        state.phase,
        capture_retention(&state.project_root),
    )
    .map_err(|err| {
        CliError::Message(format!(
            "could not archive phase {} capture before rollover: {err}",
            state.phase
        ))
    })? {
        events::emit(
            &state.project_root,
            state.phase,
            "capture_archived",
            serde_json::json!({
                "stage": archived_stage.unwrap_or(state.stage).to_string(),
                "to_stage": state.stage.to_string(),
                "stamp": stamp,
            }),
        );
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    /// Set on a thread to record each [`launch_stage`] call made on it, as the
    /// stage and agent it launches, before anything can refuse the launch: a
    /// unit test's launch seam, where no agent binary is on `PATH`.
    pub(crate) static LAUNCH_PROBE: std::cell::RefCell<Option<Vec<(Stage, AgentKind)>>> =
        const { std::cell::RefCell::new(None) };
    /// Set on a thread to make [`begin_runner_stage`] fail (#584 item 11).
    pub(crate) static BEGIN_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Resolve the launch of `state.stage` and hand it back for the runner's loop to run
/// ([`run_runner`]): `None` when the preflight stopped the launch. An optional
/// `prompt_override` is used for Code loop-backs (fix prompts).
///
/// Resolves the prompt/adapter/roots/program, validates the agent binary, then runs
/// the readiness gate ([`run_preflight`]) and turns its outcome into the launch:
/// checks that pass, and a preflight gate a human approved, both resolve through
/// [`launch_stage_inner`]. An approval resolves with no prompt override and no
/// archived stage and skips the re-check for this one launch only (18f, D-18f,
/// T-18-28: the skip must never leak beyond the single stage a human approved).
pub(crate) fn launch_stage(
    state: &mut State,
    prompt_override: Option<String>,
    archived_stage: Option<Stage>,
) -> Result<Option<StageLaunch>, CliError> {
    launch_stage_with(state, prompt_override, archived_stage, &|_| {}, &|| {})
}

/// [`launch_stage`], calling `on_refused` with the failing check's reason when the
/// preflight refuses the launch, before its gate opens or its ceiling aborts
/// ([`crate::preflight::run_preflight_with`]), and `on_settled` once the preflight has
/// returned an outcome, so an error after it is known not to be the preflight's.
pub(crate) fn launch_stage_with(
    state: &mut State,
    prompt_override: Option<String>,
    archived_stage: Option<Stage>,
    on_refused: &dyn Fn(&str),
    on_settled: &dyn Fn(),
) -> Result<Option<StageLaunch>, CliError> {
    #[cfg(test)]
    LAUNCH_PROBE.with_borrow_mut(|probe| {
        if let Some(launches) = probe {
            launches.push((state.stage, state.agent));
        }
    });
    let driver = agents::driver_for(state.agent);
    let prompt = prompt_override
        .clone()
        .unwrap_or_else(|| default_stage_prompt(state, driver.as_ref()));
    let roots = state
        .worktree_path
        .as_deref()
        .map(|wt| worktree_writable_roots(&state.project_root, wt))
        .unwrap_or_default();
    let (program, _args) = driver.build_command(state.phase, &prompt, &roots);
    ensure_agent_binary(program)?;
    crate::preflight::ensure_ask_registration(state.agent)?;

    // 17c (Task 1, D-13-D-16): a scoped readiness gate runs before any agent
    // time is spent — a failing check surfaces as a named preflight gate +
    // notify (never a hard exit, D-15), not here.
    //
    // CR-01 (17-08 gap closure): the preflight launches nothing itself, so the
    // agent is resolved exactly once, here, whichever way the preflight ended.
    let project_root = state.project_root.clone();
    let outcome =
        crate::preflight::run_preflight_with(&project_root, state, driver.as_ref(), on_refused)?;
    on_settled();
    launch_after_preflight(state, outcome, prompt_override, archived_stage)
}

/// The launch [`launch_stage`] resolves from `outcome`: checks that passed launch with
/// the caller's prompt and archived stage, an approved preflight gate launches once with
/// neither (D-18f, T-18-28), and a stopped preflight launches nothing.
pub(crate) fn launch_after_preflight(
    state: &mut State,
    outcome: PreflightOutcome,
    prompt_override: Option<String>,
    archived_stage: Option<Stage>,
) -> Result<Option<StageLaunch>, CliError> {
    match outcome {
        // `launch_stage_inner` renders the prompt again after the preflight, as it
        // always has: the gate can change what the default prompt says.
        PreflightOutcome::Proceed => {
            launch_stage_inner(state, prompt_override, archived_stage).map(Some)
        }
        PreflightOutcome::Approved => launch_stage_inner(state, None, None).map(Some),
        PreflightOutcome::Stop => Ok(None),
    }
}

/// Route an `Ambiguous` outcome from the PRIMARY advance() monitor loop
/// (A2, 41-antigravity UAT): the agent's own final message self-reported
/// success, but the CLI's result envelope was torn down by a transport-level
/// cancellation (`context canceled` / `context deadline exceeded`). The stage
/// is RE-DRIVEN — the same stage is relaunched with the same prompt — rather
/// than gated (the agent already succeeded) or advanced (a torn envelope is
/// not proof of a clean finish).
///
/// Bounded by the shared `infra_failures` ceiling (D-08): once bumping would
/// reach the ceiling, the re-drive stops and the outcome
/// routes through the infra gate/abort path. Never touches
/// `consecutive_failures`, and never advances.
pub(crate) fn handle_ambiguous_outcome(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
    reason: Option<String>,
) -> Result<Option<StageLaunch>, CliError> {
    commit(state, |s| {
        s.infra_failures = s.infra_failures.saturating_add(1)
    })?;
    if state.infra_failures >= mode::MAX_INFRA_FAILURES {
        return gate_or_abort_infra(project_root, state, stage, reason);
    }

    events::emit(
        project_root,
        state.phase,
        "ambiguous_transport_retry",
        serde_json::json!({
            "stage": stage.to_string(),
            "infra_failures": state.infra_failures,
            "reason": reason,
        }),
    );

    // Re-drive the SAME stage (never advance): `launch_stage` re-renders the
    // stage prompt, re-archives the prior (torn) capture, and spawns a fresh
    // monitor for `state.stage` — unchanged, since this outcome did not
    // advance. `Some(stage)` names the archived capture correctly.
    launch_stage(state, None, Some(stage))
}

/// The rotation member a denial hands the run to (FAIL-01), or `None` when the run
/// should wait at the rate-limit gate instead ([`handle_rate_limited_outcome`]).
///
/// The first member of [`State::fallback_agents`] that differs from the agent
/// driving the run, since handing a stage to the agent that just hit the limit is
/// no handoff. There is no stage term (D-05): Plan, Code and Validate each select
/// the first unused member. This supersedes 51 R-2's Code-only rule; the Plan half
/// of T-51-33 (a relaunch accepting a partial plan) is closed by #460's completion
/// check in `prompt.rs`. A handoff commit removes its target from the list, so a
/// member is never selected twice and the walk never wraps around (D-02).
fn next_rotation_member(state: &State) -> Option<AgentKind> {
    state
        .fallback_agents
        .iter()
        .copied()
        .find(|member| *member != state.agent)
}

/// Why [`hand_off_agent`] substitutes the agent. Its wire text is the
/// `agent_handoff` event's `reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HandoffReason {
    /// The operator's `devflow resume --agent`.
    ResumeAgent,
    /// The operator's `devflow resume --agent <other>` on a run whose recorded delivery
    /// canary refused its agent (FAIL-06, D-11, D-16): an operator's move like
    /// [`HandoffReason::ResumeAgent`], whose note names the canary refusal as the cause.
    ResumeAfterCanaryRefusal,
    /// A rate limit at any stage with an unused rotation member (FAIL-01).
    RateLimited,
    /// The finished stage's rate-limit utilization reached `rotate_at_utilization`,
    /// so the next stage goes to an unused rotation member before any denial (FAIL-02,
    /// D-08, D-09).
    Utilization,
}

impl HandoffReason {
    fn as_wire_str(self) -> &'static str {
        match self {
            // The operator's command either way: the OPERATIONS events table and
            // doc_check pin this string, and the cause rides the handoff note.
            HandoffReason::ResumeAgent | HandoffReason::ResumeAfterCanaryRefusal => {
                "resume --agent"
            }
            HandoffReason::RateLimited => "rate_limited",
            HandoffReason::Utilization => "utilization",
        }
    }

    /// The cause the handoff note records, which the new agent's prompt renders
    /// (FAIL-03, D-11).
    fn cause(self) -> prompt::HandoffCause {
        match self {
            HandoffReason::ResumeAgent => prompt::HandoffCause::OperatorResume,
            HandoffReason::ResumeAfterCanaryRefusal => prompt::HandoffCause::CanaryRefused,
            HandoffReason::RateLimited => prompt::HandoffCause::RateLimited,
            HandoffReason::Utilization => prompt::HandoffCause::Utilization,
        }
    }
}

/// A handoff [`hand_off_agent`] refused before writing anything. Distinct from a
/// state-write error, which it returns as a `CliError`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum HandoffRefusal {
    /// The full generic preflight bundle refused the candidate state.
    Preflight(String),
    /// The target's binary is missing or its driver's health check failed.
    Unavailable(String),
}

impl HandoffRefusal {
    /// The refusal's text, without any prefix.
    fn reason(&self) -> &str {
        match self {
            HandoffRefusal::Preflight(reason) | HandoffRefusal::Unavailable(reason) => reason,
        }
    }
}

/// What [`hand_off_agent`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
enum HandoffOutcome {
    /// The state now names `to`; `from` is the agent it replaced.
    HandedOff { from: AgentKind },
    /// Nothing was written.
    Refused(HandoffRefusal),
}

/// Substitute `to` for the run's agent at its current stage (D-04): the one
/// function `devflow resume --agent` and rate-limit failover share.
///
/// Every check runs against a candidate copy before ANY mutation, so a refusal
/// leaves the state byte-identical. It runs the FULL generic preflight bundle
/// (unattended-launch-shape, interactivity), not just
/// interactivity: `launch_stage` runs this same bundle again via
/// `run_preflight`, and it is stricter than plain interactivity — e.g. a
/// Claude/Antigravity-only chain-flag guard means a same-stage handoff to any
/// other agent in Auto mode fails the unattended-launch-shape check even though
/// the target driver declares the stage headless-safe. Checking only
/// interactivity here let such a handoff commit (`state.agent` mutated,
/// `agent_handoff` emitted) and then immediately hit that later gate — leaving
/// the phase "handed off" to a driver whose launch never actually ran
/// (44-CORE-REVIEW-FINDINGS.md finding 2b).
///
/// Then ONE commit sets the agent, removes `to` from the unused rotation and, for a
/// rate-limit hop, appends the agent it leaves to the spent list in the same write
/// (FAIL-01, D-02). The same write clears the recorded delivery
/// canary and session id (D-04): both are evidence about the previous agent, so
/// the new one proves its own delivery path. Then `agent_handoff` is emitted with
/// the tree it hands over: `tree_dirty` and the phase branch's `commit_count`,
/// each `null` when it could not be measured. The tree is handed over as it is
/// (D-10): nothing here resets, stashes, cleans or checks out the worktree, and no
/// commit count is required (D-08).
///
/// `extras.rearm` is a resume's `--fallback-agent` list: with `Some(list)` the same
/// commit replaces the unused rotation with it (D-03: replace, not append; the spent
/// list is the run's hop history and is kept) before it removes `to`, so a resume's
/// re-arm is written with the switch (#299) and no state between two writes names the
/// new agent in its own rotation. `extras.telemetry` is the reading and the threshold a
/// [`HandoffReason::Utilization`] handoff records in its `agent_handoff` event (D-09).
///
/// `extras.advance` is a resume's advance to the next stage (FAIL-02, review round 1
/// item 7): `to` is judged at the stage it will run, on a copy with
/// [`apply_resume_advance`] applied, and the ONE commit applies the advance before the
/// handoff fields, so a member refused here leaves nothing written and an admitted one
/// never leaves the run advanced but not handed off. A `transition` event then precedes
/// `agent_handoff`.
fn hand_off_agent(
    project_root: &Path,
    state: &mut State,
    to: AgentKind,
    reason: HandoffReason,
    extras: HandoffExtras,
    report: &mut dyn std::io::Write,
) -> Result<HandoffOutcome, CliError> {
    let HandoffExtras {
        rearm,
        telemetry,
        advance,
    } = extras;
    let from = state.agent;
    let mut judged = state.clone();
    if let Some((stage_from, stage_to)) = advance {
        apply_resume_advance(&mut judged, stage_from, stage_to);
    }
    if let Some(refusal) = handoff_refusal(project_root, &judged, to, report) {
        return Ok(HandoffOutcome::Refused(refusal));
    }

    // D-10: what is handed over, measured before the commit and never touched.
    // `None` (git could not answer) stays `null` in the event, never a made-up value.
    let launch_root = state.worktree_path.as_deref().unwrap_or(project_root);
    let tree_dirty = crate::staleness::run_git_stdout(launch_root, &["status", "--porcelain"])
        .map(|porcelain| !porcelain.trim().is_empty());
    // D-13.4: the count has the event as its one reader, so a start that is not
    // known, for either reason, is said and stays `null`; it never stops a handoff.
    let git_flow =
        devflow_core::config::git_flow_for_run(project_root, state.base_branch.as_deref());
    let phase_branch = crate::run_ownership::recorded_branch(state.phase);
    let commit_count = match measure_start(
        project_root,
        &git_flow.develop,
        state.base_fork_commit.as_deref(),
        &phase_branch,
    ) {
        MeasureStart::At { revision, notice } => {
            if let Some(notice) = notice {
                eprintln!("note: {notice}");
            }
            agent_result::phase_commit_count_from(project_root, &revision, &phase_branch)
        }
        MeasureStart::Unmeasured { reason: why } | MeasureStart::Refused { message: why } => {
            eprintln!("note: the commits handed over could not be counted: {why}");
            None
        }
    };

    commit(state, |s| {
        // Review round 1 item 7: a resume's advance rides the switch's commit.
        if let Some((stage_from, stage_to)) = advance {
            apply_resume_advance(s, stage_from, stage_to);
        }
        s.agent = to;
        // FAIL-01 (D-02): a rate-limit hop records the agent it leaves as spent, and
        // so does a utilization hop, which leaves it before its denial (FAIL-02, D-08).
        if matches!(
            reason,
            HandoffReason::RateLimited | HandoffReason::Utilization
        ) {
            s.fallback_spent.push(from);
        }
        // D-04: the canary outcome and the session id are evidence about the
        // agent that produced them. Cleared here, `canary_gate` runs the new
        // agent's own canary on its first stream launch instead of admitting it
        // on the previous agent's `Confirmed`.
        s.canary = None;
        s.session_id = None;
        // FAIL-03 (D-11): the note the new agent's launches render, in the switch's
        // own commit, so a restart before the relaunch keeps it.
        s.handoff_note = Some(HandoffNote::new(from, reason.cause()));
        // D-13 (#299), D-03: a resume's re-arm rides the switch's commit.
        if let Some(rotation) = rearm {
            s.fallback_agents = rotation;
        }
        // D-02: whatever the reason, the run's agent is never in its own rotation.
        // Applied after any re-arm, so the rotation this commit leaves armed never
        // names `to`, and a reason added later gets the removal without code of its own.
        s.fallback_agents.retain(|member| *member != to);
    })?;
    if let Some((stage_from, stage_to)) = advance {
        events::emit(
            project_root,
            state.phase,
            "transition",
            serde_json::json!({
                "from": stage_from.to_string(),
                "to": stage_to.to_string(),
            }),
        );
    }
    let mut payload = serde_json::json!({
        "stage": state.stage.to_string(),
        "from_agent": from.to_string(),
        "to_agent": to.to_string(),
        "reason": reason.as_wire_str(),
        "tree_dirty": tree_dirty,
        "commit_count": commit_count,
    });
    // D-09: an early hop names the reading that moved the run and the threshold it met.
    if let Some(HandoffTelemetry {
        utilization,
        threshold,
    }) = telemetry
    {
        payload["utilization"] = serde_json::json!(utilization);
        payload["threshold"] = serde_json::json!(threshold);
    }
    events::emit(project_root, state.phase, "agent_handoff", payload);
    Ok(HandoffOutcome::HandedOff { from })
}

/// The reading a utilization handoff acted on and the `rotate_at_utilization` it met
/// (FAIL-02, D-09), carried into its `agent_handoff` event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HandoffTelemetry {
    /// The finished stage's highest live utilization.
    pub(crate) utilization: f64,
    /// The configured `rotate_at_utilization`.
    pub(crate) threshold: f64,
}

/// What a [`hand_off_agent`] call writes or records besides the switch itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct HandoffExtras {
    /// A resume's `--fallback-agent` re-arm, written in the switch's commit (#299).
    rearm: Option<Vec<AgentKind>>,
    /// A utilization handoff's reading and threshold (D-09).
    telemetry: Option<HandoffTelemetry>,
    /// A resume's advance `(from, to)`, written in the switch's commit (review round 1
    /// item 7).
    advance: Option<(Stage, Stage)>,
}

/// The bookkeeping a resume's advance from `from` to `to` writes (999.251, D-02): the
/// cap is spent only by the advance its own halt asked for, so a later plain resume
/// after a refused handoff cannot re-halt on it, while a pause halt keeps it (#342,
/// D-02): the capped stage has not run yet. Read before
/// [`crate::pipeline_gate::enter_stage`], which moves the stage the check compares.
/// Shared by the plain advance commit and a utilization handoff's, so they cannot drift.
fn apply_resume_advance(s: &mut State, from: Stage, to: Stage) {
    let cap_fired = crate::pipeline_gate::until_cap_fired(s);
    crate::pipeline_gate::enter_stage(s, from, to);
    if cap_fired {
        s.stop_until = None;
    }
}

/// The checks [`hand_off_agent`] makes before it writes anything, on a copy of `state`
/// naming `to`: the full generic preflight bundle, the target's binary and ask
/// registration, then its driver's health. `None` when all pass. Reads `state` only, so
/// a resume can judge a handoff at the stage it is about to launch before any write.
/// The unattended report goes to `report` (#376: a resume picks its stream).
fn handoff_refusal(
    project_root: &Path,
    state: &State,
    to: AgentKind,
    report: &mut dyn std::io::Write,
) -> Option<HandoffRefusal> {
    let mut candidate = state.clone();
    candidate.agent = to;
    if let Err(why) =
        crate::preflight::generic_preflight_checks_reporting_to(project_root, &candidate, report)
    {
        return Some(HandoffRefusal::Preflight(why));
    }
    if let Err(err) = ensure_agent_binary(agent_program(to))
        .and_then(|()| crate::preflight::ensure_ask_registration(to))
    {
        return Some(HandoffRefusal::Unavailable(err.to_string()));
    }
    agents::driver_for(to)
        .health(&candidate)
        .err()
        .map(HandoffRefusal::Unavailable)
}

/// The stream a resume writes a handoff's unattended report to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReportStream {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
}

/// Where a resume writes the unattended report of a handoff it judged (R3-C5, D-04):
/// stdout when the handoff is refused, as before #376, since the resume then follows
/// nothing; stderr when it passes, so the follow's line is the only one on stdout.
fn handoff_report_stream(refused: bool) -> ReportStream {
    if refused {
        ReportStream::Stdout
    } else {
        ReportStream::Stderr
    }
}

/// Write a handoff's captured unattended `report` to [`handoff_report_stream`]'s pick.
fn write_handoff_report(report: &[u8], refused: bool) {
    use std::io::Write as _;
    let _ = match handoff_report_stream(refused) {
        ReportStream::Stdout => std::io::stdout().write_all(report),
        ReportStream::Stderr => std::io::stderr().write_all(report),
    };
}

/// The error a resume reports for a handoff to `requested` refused at `stage`, the
/// stage the resume launches.
fn resume_handoff_refused(requested: AgentKind, stage: Stage, refusal: HandoffRefusal) -> CliError {
    CliError::Message(match refusal {
        HandoffRefusal::Preflight(reason) => format!(
            "handoff to {requested} refused at the {stage} stage this resume launches: {reason}"
        ),
        HandoffRefusal::Unavailable(err) => format!("handoff to {requested} refused: {err}"),
    })
}

/// A refused `devflow resume --agent <requested>` handoff at `stage`, the stage the
/// resume launches, turned into its error (D-17, #287, review WR-03). When the
/// refusal is a health check that timed out, it first records one
/// `agent_health_check_timed_out` (`during: resume`) in the run's log, with the keys
/// the `--fallback-agent` refusal writes; any other refusal records nothing. It is the
/// one place a refused `resume --agent` handoff becomes an error, so both refusal
/// branches record the timeout alike. It writes no stdout
/// (`resume_writes_no_stdout_line_before_its_follow`).
fn refuse_resume_handoff(
    project_root: &Path,
    phase: PhaseId,
    from: AgentKind,
    requested: AgentKind,
    stage: Stage,
    refusal: HandoffRefusal,
) -> CliError {
    if agents::health_check_timed_out(refusal.reason()) {
        events::emit(
            project_root,
            phase,
            "agent_health_check_timed_out",
            serde_json::json!({
                "stage": stage.to_string(),
                "agent": requested.to_string(),
                "during": "resume",
            }),
        );
    }
    // #581 (D-07): an operator's refused handoff is never silent either. After the
    // timeout event, the order OPERATIONS.md gives (#584 item 14).
    events::emit(
        project_root,
        phase,
        "agent_handoff_refused",
        serde_json::json!({
            "stage": stage.to_string(),
            "from_agent": from.to_string(),
            "to_agent": requested.to_string(),
            "reason": refusal.reason(),
        }),
    );
    resume_handoff_refused(requested, stage, refusal)
}

/// Walk the fallback rotation for a rate-limited stage (SUPV-02, FAIL-01, D-07).
///
/// Reached only from the explicit `RateLimited` arm of `advance_with`, when
/// [`next_rotation_member`] has a member, instead of [`handle_rate_limited_outcome`]'s
/// gate. The walk tries each member of a snapshot of the unused rotation once, in
/// order, skipping any equal to the run's agent, and hands the run to the first
/// [`hand_off_agent`] admits. A hop is not an infra fault, so a successful one leaves
/// `infra_failures` alone (D-06). Once handed off, the same stage is relaunched under
/// the new driver — the tail of [`handle_ambiguous_outcome`] without its bump and
/// ceiling check. No commit-count precondition applies (D-08) and the worktree is
/// handed over untouched (D-10).
///
/// A refused member is never a silent skip (D-07, operator Q2):
/// `agent_handoff_refused` names it and the refusal, and a refusal whose health check
/// timed out also emits `agent_health_check_timed_out` (`during: handoff`, D-17,
/// #287). The walk then tries the next member. Only a committed hop pops a member
/// from the rotation (D-02), so a refused one stays unused. With no member handed
/// off, the run waits at 52's rate-limit gate ([`handle_exhausted_rotation_outcome`])
/// given the ORIGINAL rate-limit reason, so the gate still names its reset, and the
/// members this walk refused. The snapshot is finite and walked once, so an
/// exhausted rotation ends at a gate, never a loop (D-02 no wrap-around, T-55-17).
///
/// A relaunch that fails AFTER the handoff commit is never silent either (D-04,
/// R2-D1): `agent_handoff_relaunch_failed` names the stage, both agents and the
/// error, then [`handle_infra_outcome`] bumps `infra_failures` once and opens the
/// never-silent gate, or aborts at the ceiling. Not the rate-limit gate: a refused
/// canary stays recorded and refuses every later launch, so a resume after the
/// reset could not succeed, and a successor whose shutdown was not confirmed may still run.
fn fail_over_on_rate_limit(
    project_root: &Path,
    state: &mut State,
    phase: PhaseId,
    stage: Stage,
    reason: Option<String>,
) -> Result<Option<StageLaunch>, CliError> {
    let members = state.fallback_agents.clone();
    let walked = walk_rotation(
        project_root,
        state,
        HandoffReason::RateLimited,
        &members,
        HandoffExtras::default(),
        &mut std::io::stdout(),
    )?;
    let (from, to) = match walked {
        RotationWalk::HandedOff { from, to } => (from, to),
        RotationWalk::AllRefused(refused) => {
            return handle_exhausted_rotation_outcome(
                project_root,
                state,
                phase,
                stage,
                reason,
                &refused,
            );
        }
        RotationWalk::Empty => {
            return handle_exhausted_rotation_outcome(
                project_root,
                state,
                phase,
                stage,
                reason,
                &[],
            );
        }
    };
    #[cfg(test)]
    test_hold("after_failover_commit");
    let relaunch = HandoffRelaunch {
        from,
        to,
        rate_limit: reason,
        reason: HandoffReason::RateLimited,
    };
    relaunch_after_handoff(project_root, state, Some(stage), relaunch)
}

/// Launch the stage a committed handoff gave the new agent, `state.stage`, archiving
/// `archived_stage`'s capture, and make a launch that does not happen the handoff's
/// (D-07, 51 D-04: never silent). Shared by the denial walk
/// ([`fail_over_on_rate_limit`]) and the utilization boundaries (#583), so they cannot
/// drift. A launch that resolves carries `relaunch`, so a start the runner cannot make
/// names the handoff ([`failed_start`]). A preflight that refuses the new agent records
/// `agent_handoff_relaunch_failed` with the check's reason before its gate opens or its
/// ceiling aborts (#584 item 11); what its gate then does is the preflight's. Any other
/// launch error goes through [`settle_relaunch_error`].
pub(crate) fn relaunch_after_handoff(
    project_root: &Path,
    state: &mut State,
    archived_stage: Option<Stage>,
    relaunch: HandoffRelaunch,
) -> Result<Option<StageLaunch>, CliError> {
    let phase = state.phase;
    let stage = state.stage;
    let agent = state.agent;
    // #584 item 11 (re-review): a preflight that refuses the relaunch records the
    // handoff's failure with the check's reason before it opens its gate or aborts
    // at its ceiling, so the event is on disk while the gate waits.
    let refusal_recorded = std::cell::Cell::new(false);
    let refused = |reason: &str| {
        let (event, payload, _) = failed_start(stage, agent, Some(&relaunch), reason);
        events::emit(project_root, phase, event, payload);
        refusal_recorded.set(true);
    };
    // Re-review 3: once the preflight has an outcome (an approved gate among them), an
    // error is the launch's own again and names the hop with its own reason.
    let settled = || refusal_recorded.set(false);
    match launch_stage_with(state, None, archived_stage, &refused, &settled) {
        Ok(Some(mut launch)) => {
            launch.relaunch = Some(relaunch);
            Ok(Some(launch))
        }
        Ok(None) => Ok(None),
        Err(err) => settle_relaunch_error(
            project_root,
            state,
            stage,
            &relaunch,
            err,
            refusal_recorded.get(),
        ),
    }
}

/// Where a launch error after a committed handoff goes (#584 item 11, re-reviews 1
/// to 3). Passed through untouched, to the runner's settle order, which handles it as
/// it would with no hop: an error from a preflight that already recorded the hop's
/// failure (`refusal_recorded`: its gate timing out or its answer unclaimable; the
/// runner then records `runner_advance_failed` and counts an infra failure, as for any
/// preflight gate, but the hop is not named twice), a stop requested during the launch,
/// an abort that could not be recorded, and an answer whose decision could not be read.
/// Any other error records `agent_handoff_relaunch_failed` and goes through
/// [`handle_infra_outcome`].
fn settle_relaunch_error(
    project_root: &Path,
    state: &mut State,
    stage: Stage,
    relaunch: &HandoffRelaunch,
    err: CliError,
    refusal_recorded: bool,
) -> Result<Option<StageLaunch>, CliError> {
    if refusal_recorded || relaunch_error_route(&err) == RelaunchErrorRoute::PassThrough {
        return Err(err);
    }
    let (event, payload, infra_reason) =
        failed_start(stage, state.agent, Some(relaunch), &err.to_string());
    events::emit(project_root, state.phase, event, payload);
    handle_infra_outcome(project_root, state, stage, Some(infra_reason))
}

/// Where [`relaunch_after_handoff`] sends a launch error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RelaunchErrorRoute {
    /// Back to the runner, whose settle order handles it: a stop requested during the
    /// launch (a preflight gate wait it ended), an abort that could not be recorded, an
    /// answer whose decision could not be read. None is an infra failure of the hop.
    PassThrough,
    /// The handoff's own failure: named and counted as an infra failure.
    Infra,
}

/// The route of `err` out of a relaunch after a handoff (#584 item 11, re-review).
fn relaunch_error_route(err: &CliError) -> RelaunchErrorRoute {
    let settled_by_runner = matches!(
        err,
        CliError::AbortNotRecorded(_) | CliError::GateDecisionUnreadable(_)
    ) || with_stop_token(StopToken::stop_requested).unwrap_or(false);
    if settled_by_runner {
        RelaunchErrorRoute::PassThrough
    } else {
        RelaunchErrorRoute::Infra
    }
}

/// What [`walk_rotation`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RotationWalk {
    /// The run now names `to`; `from` is the agent it left.
    HandedOff { from: AgentKind, to: AgentKind },
    /// Members existed and every one was refused, in order; nothing was written.
    AllRefused(Vec<AgentKind>),
    /// No member other than the run's agent: nothing was tried.
    Empty,
}

/// Walk `members` (the caller's snapshot of the rotation) once, in order, skipping the
/// run's agent, and hand the run to the first member [`hand_off_agent`] admits, for
/// `reason` with `extras` (FAIL-01, FAIL-02). Shared by the denial walk
/// ([`fail_over_on_rate_limit`]) and the utilization walk ([`route_on_utilization`],
/// a resume that launches the next stage).
///
/// Each member is checked once, by [`hand_off_agent`] itself, immediately before its own
/// commit; the walk makes no separate pre-check whose answer a second check could
/// contradict (review round 1 item 7). A refused member is never a silent skip (D-07):
/// `agent_handoff_refused` names it and the refusal, at the stage it would have run
/// (the advanced stage when `extras` carries a resume's advance), and a refusal whose
/// health check timed out also emits `agent_health_check_timed_out` (`during:
/// handoff`, #287). Only a committed hop removes a member from the rotation (D-02), so
/// a refused one stays unused. The snapshot is finite and walked once: never a loop.
pub(crate) fn walk_rotation(
    project_root: &Path,
    state: &mut State,
    reason: HandoffReason,
    members: &[AgentKind],
    extras: HandoffExtras,
    report: &mut dyn std::io::Write,
) -> Result<RotationWalk, CliError> {
    let phase = state.phase;
    let candidates: Vec<AgentKind> = members
        .iter()
        .copied()
        .filter(|member| *member != state.agent)
        .collect();
    if candidates.is_empty() {
        return Ok(RotationWalk::Empty);
    }
    // The stage a refused member would have run: the advanced one for a resume's advance.
    let stage = extras.advance.map_or(state.stage, |(_, to)| to);
    let mut refused = Vec::new();
    for to in candidates {
        match hand_off_agent(project_root, state, to, reason, extras.clone(), report)? {
            HandoffOutcome::HandedOff { from } => return Ok(RotationWalk::HandedOff { from, to }),
            HandoffOutcome::Refused(refusal) => {
                // #584 item 14: the timeout first, "followed by its
                // agent_handoff_refused", as OPERATIONS.md documents.
                if agents::health_check_timed_out(refusal.reason()) {
                    events::emit(
                        project_root,
                        phase,
                        "agent_health_check_timed_out",
                        serde_json::json!({
                            "stage": stage.to_string(),
                            "agent": to.to_string(),
                            "during": "handoff",
                        }),
                    );
                }
                events::emit(
                    project_root,
                    phase,
                    "agent_handoff_refused",
                    serde_json::json!({
                        "stage": stage.to_string(),
                        "from_agent": state.agent.to_string(),
                        "to_agent": to.to_string(),
                        "reason": refusal.reason(),
                    }),
                );
                refused.push(to);
            }
        }
    }
    Ok(RotationWalk::AllRefused(refused))
}

/// The finished stage's utilization when it reached `threshold` (FAIL-02, D-08), else
/// `None`: the one predicate stage boundaries and a resume that launches the next stage
/// share.
///
/// `Some(u)` only when the run is on Claude, the only agent whose stream carries the
/// telemetry, so a capture another agent left behind (a handoff committed before a
/// crash) never moves the run (T-55-24); the phase's stage capture reads a live
/// utilization ([`agent_result::stage_utilization`]); and that reading is at or above
/// `threshold`.
pub(crate) fn utilization_trigger(
    project_root: &Path,
    state: &State,
    phase: PhaseId,
    threshold: f64,
) -> Option<f64> {
    if state.agent != AgentKind::Claude {
        return None;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())?;
    agent_result::stage_utilization(project_root, phase, now)
        .filter(|utilization| *utilization >= threshold)
}

/// What [`route_on_utilization`] decided at a boundary.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum UtilizationRoute {
    /// Launch the next stage on the agent the run is on.
    Stay,
    /// The run was handed from `from` to `to`, an unused member; launch the next
    /// stage on it through [`relaunch_after_handoff`] (#583).
    HandedOff { from: AgentKind, to: AgentKind },
    /// Members existed and every one was refused: the plain utilization gate
    /// ([`crate::pipeline_outcomes::handle_utilization_exhausted`]).
    AllRefused {
        refused: Vec<AgentKind>,
        utilization: f64,
        threshold: f64,
    },
}

/// Route the stage the run has just entered on the finished stage's utilization
/// (FAIL-02, D-08, D-09, operator Q2), after the boundary's commit (`enter_stage`, or a
/// loop-back's) and before the launch: at or above `rotate_at_utilization`, walk
/// `state.fallback_agents` for [`HandoffReason::Utilization`], recording the reading and
/// the threshold. No threshold configured, no trigger ([`utilization_trigger`]) or no
/// member other than the run's agent stays on the agent. A `rotate_at_utilization` the
/// boundary cannot read is a warning and a `utilization_check_skipped` event, never a
/// stop: `start` and `resume` refuse a bad value up front.
pub(crate) fn route_on_utilization(
    project_root: &Path,
    state: &mut State,
    phase: PhaseId,
    stage: Stage,
) -> Result<UtilizationRoute, CliError> {
    let threshold = match devflow_core::config::rotate_at_utilization(project_root) {
        Ok(Some(threshold)) => threshold,
        Ok(None) => return Ok(UtilizationRoute::Stay),
        Err(why) => {
            warn!("phase {phase}: the utilization check at {stage} was skipped: {why}");
            events::emit(
                project_root,
                phase,
                "utilization_check_skipped",
                serde_json::json!({ "stage": stage.to_string(), "reason": why }),
            );
            return Ok(UtilizationRoute::Stay);
        }
    };
    let Some(utilization) = utilization_trigger(project_root, state, phase, threshold) else {
        return Ok(UtilizationRoute::Stay);
    };
    let members = state.fallback_agents.clone();
    let extras = HandoffExtras {
        telemetry: Some(HandoffTelemetry {
            utilization,
            threshold,
        }),
        ..HandoffExtras::default()
    };
    let walked = walk_rotation(
        project_root,
        state,
        HandoffReason::Utilization,
        &members,
        extras,
        &mut std::io::stdout(),
    )?;
    Ok(match walked {
        RotationWalk::HandedOff { from, to } => UtilizationRoute::HandedOff { from, to },
        RotationWalk::AllRefused(refused) => UtilizationRoute::AllRefused {
            refused,
            utilization,
            threshold,
        },
        RotationWalk::Empty => UtilizationRoute::Stay,
    })
}

/// [`resume_with_fallback`] with no `--fallback-agent`: the shorthand the tests use.
#[cfg(test)]
pub(crate) fn resume(
    project_root: &Path,
    phase: PhaseId,
    agent: Option<AgentKind>,
) -> Result<(), CliError> {
    resume_with_fallback(project_root, phase, agent, Vec::new(), false, false).map(|_| ())
}

/// [`resume_with_review`] with no `--reviewers` or `--review-rounds`: the entry the tests use.
#[cfg(test)]
pub(crate) fn resume_with_fallback(
    project_root: &Path,
    phase: PhaseId,
    agent: Option<AgentKind>,
    fallback_agents: Vec<AgentKind>,
    reviews: bool,
    no_auto_answer: bool,
) -> Result<Option<crate::wait::WaitFrom>, CliError> {
    resume_with_review(
        project_root,
        phase,
        agent,
        fallback_agents,
        reviews,
        no_auto_answer,
        crate::review::ReviewFlags::default(),
    )
}

/// Resume a rate-limited or infra-paused phase from its saved stage (review
/// consensus #5). Loads the persisted `.devflow/state-{NN}.json` and
/// relaunches its saved stage via [`launch_stage`] — unlike `start`, this
/// does NOT call `State::new`, `feature_start`, or `ensure_phase_worktree`:
/// the branch/worktree already exist and agent/mode are read from the saved
/// state, so neither needs to be passed as a flag and the workflow is never
/// reset to Plan.
///
/// 20c (review: Codex MEDIUM — resume semantics): a phase halted by
/// `devflow start --until <stage>` persists `stopped`/`stop_reason`/
/// `stop_until`. Without clearing them here, `state.stop_until ==
/// Some(from)` would immediately re-stop the phase the next time
/// `transition()` ran, and the phase would remain marked `stopped` forever
/// even though the operator explicitly asked to resume past it. Cleared and
/// persisted BEFORE `launch_stage`, so a reload mid-relaunch already sees
/// the phase as no longer stopped.
///
/// D-15 (999.60): that clear is now gated on `state.stopped`. `resume` is
/// also the recovery verb for a rate-limited or infra-paused phase, and in
/// that case `stop_until` is a cap the operator set that has NOT fired —
/// `stopped` is the exact discriminator between "the cap fired and the
/// operator is overriding it" (clear it, per the 20c paragraph above) and
/// "the cap is still pending" (leave it alone, or the run silently sails
/// past a boundary the operator named). The save/relaunch ordering is
/// unchanged either way. A stopped run clears the cap only when the cap itself
/// stopped it ([`crate::pipeline_gate::until_cap_fired`]): an operator `devflow stop`
/// during the capped stage leaves `stopped` too, and keeps its cap through the resume.
///
/// The reservation at the top (D-01, D-08) runs [`crate::commands::resume_guards`] under
/// the write lock: it refuses a live run, a finished run, no state and a state that
/// does not load, each naming the one verb that applies (52.1 D-09.1); see
/// [`crate::commands::reserve_launch`]. A resume that fails, or
/// returns without spawning from it, gives the reservation back. The phase's holder is
/// claimed first (D-17), so a resume another foreground process refuses reserves nothing.
///
/// D-06: a rerun asks again. Before it relaunches, `resume` closes the phase's gates and
/// reports each answer it set aside and each claimed answer it found unapplied
/// ([`close_gates_for_resume`]). It never applies a pending answer to the rerun's gate.
///
/// D-04 (#250): `reviews` (`resume --reviews`) reruns a Plan its `--until plan` cap
/// halted as a reviews pass, `/gsd-plan-phase N --reviews`, with the cap kept, instead
/// of advancing; see [`resume_loaded`]. It combines with `--agent` and
/// `--fallback-agent` as a plain resume does.
///
/// D-03, D-14: `review`, the `--reviewers` and `--review-rounds` flags, is judged with
/// the other refusals in [`resume_loaded_with_review`] before any write.
pub(crate) fn resume_with_review(
    project_root: &Path,
    phase: PhaseId,
    agent: Option<AgentKind>,
    fallback_agents: Vec<AgentKind>,
    reviews: bool,
    no_auto_answer: bool,
    review: crate::review::ReviewFlags,
) -> Result<Option<crate::wait::WaitFrom>, CliError> {
    // 999.229: said first, so it prints even when the resume then refuses.
    if let Some(warning) = devflow_core::config::external_verify_env_warning_now() {
        eprintln!("{warning}");
    }

    // D-03: no launch without an answering user manager, and no fallback launch.
    crate::commands::refuse_without_a_user_manager(phase, crate::commands::LaunchVerb::Resume)?;
    // D-07: the holder covers the guards, every state write and the launch, until
    // systemd-run returns, so it keeps a second launcher out.
    let phase_holder = crate::commands::claim_foreground_holder(project_root, phase)?;
    // D-07a, review agy-1: a unit still stopping after a stop is waited out, not refused,
    // and the liveness read after it is the live row's fact.
    let liveness = crate::commands::wait_out_a_stopping_unit(
        project_root,
        phase,
        crate::commands::LaunchVerb::Resume,
    )?;
    let reserved = crate::commands::reserve_launch(
        project_root,
        phase,
        crate::commands::LaunchVerb::Resume,
        crate::commands::GuardFacts::from_liveness(&liveness),
        None,
    )?;
    #[cfg(test)]
    launch_test_hold("holder_claimed");
    // 999.251: a resume past a fired `--until` cap archives the halted stage's capture
    // under that stage, not the one it advances to. #342: a pause halt archives it under
    // the stage that completed, which for the loop-back halt is Validate while the
    // state's stage reads Code; a pause halt through `transition` gives the same stage
    // both ways (Validate for the gap-closure halt).
    let archived_stage = resume_advance(&reserved.state, reviews)
        .map(|(from, _)| from)
        .or_else(|| crate::pipeline_gate::paused_after(&reserved.state));
    // #584 item 3: the canary outcome before resume's commit, put back if the launch fails,
    // with the agent it belongs to: a resume that handed the run to another agent cleared
    // it for that agent, and the old agent's outcome never carries over (D-04).
    let prior_canary = reserved
        .state
        .canary
        .clone()
        .map(|outcome| (reserved.state.agent, outcome));
    let mut state = resume_loaded_with_review(
        project_root,
        phase,
        reserved.state,
        agent,
        fallback_agents,
        reviews,
        no_auto_answer,
        review,
    )?;
    // #338 WR-01, F05: the state resume committed (`commit` replaced `state` with it), as
    // start keeps `written`; not reloaded, so a runner's write cannot pass for resume's.
    let written = serde_json::to_value(&state).ok();
    // The runner checks the agent binary again at each launch; checked here too, so a
    // resume that cannot run its agent fails now, re-marked stopped below, rather than
    // in a unit nobody watches.
    // The stopped stage's capture is archived here, under the holder, as the runner's
    // stage start would: until then `logs -f` would read its exit file as the resumed
    // stage's.
    // D-05, R2-C1: the follow watches the fresh launch `resume_loaded` committed, from
    // a cursor taken before the launch.
    let follow = crate::wait::WaitFrom::After {
        cursor: crate::wait::LogCursor::at_end(project_root),
        launch: state.launch_id.clone(),
        answered: None,
    };
    let launched =
        crate::preflight::ensure_agent_binary(crate::preflight::agent_program(state.agent))
            .and_then(|()| crate::preflight::ensure_ask_registration(state.agent))
            .and_then(|()| archive_prior_capture(&state, archived_stage))
            .map_err(|err| crate::service::LaunchError::Failed(err.to_string()))
            .and_then(|()| crate::service::launch_runner_unit(project_root, phase));
    match launched {
        Ok(_unit) => {
            drop(phase_holder);
            crate::commands::warn_if_lingering_is_off();
            Ok(Some(follow))
        }
        Err(crate::service::LaunchError::Failed(why)) => Err(re_mark_stopped_after_failed_launch(
            &mut state,
            phase,
            &why,
            reviews,
            written.as_ref(),
            prior_canary.as_ref(),
        )),
        // 999.244: systemd-run was killed at its bound, so the manager may have accepted
        // the unit; the runner is read once under the holder, which it never takes.
        Err(crate::service::LaunchError::Unknown { unit: _, why }) => {
            match crate::commands::read_timed_out_launch(project_root, phase) {
                crate::commands::TimedOutLaunch::Live => {
                    drop(phase_holder);
                    crate::commands::warn_if_lingering_is_off();
                    crate::commands::print_timed_out_live_note(&why);
                    Ok(Some(follow))
                }
                crate::commands::TimedOutLaunch::NotLive => {
                    Err(re_mark_stopped_after_failed_launch(
                        &mut state,
                        phase,
                        &why,
                        reviews,
                        written.as_ref(),
                        prior_canary.as_ref(),
                    ))
                }
                crate::commands::TimedOutLaunch::Unknown(reading) => Err(CliError::Message(
                    crate::commands::unconfirmed_launch_message("resume", phase, &why, &reading),
                )),
            }
        }
    }
}

/// The longest launch error a state's `launch_failure` and a `resume_launch_failed`
/// record carry.
const LAUNCH_FAILURE_CHARS: usize = 300;

/// The commit in [`resume`] cleared `stopped` so a reload mid-launch reads the run
/// active; a launch that failed outright makes that a lie (44-CORE finding 2a), so the run
/// is marked stopped again, naming what failed. A state on disk that already reads
/// `stopped` was stopped by its runner after that commit (a timed-out launch whose runner
/// ran, recorded its own stop and exited, #258), so its stop reason is the runner's and is
/// kept, and the error names that stop (F05). Best effort: the launch error is what the caller needs either way.
///
/// A failed `resume --reviews` launch (`reviews`, D-04, review item 8) puts the
/// `--until plan` halt back, the halt's stop reason and no reviews pass, so
/// [`crate::pipeline_gate::until_cap_fired`] holds again and both a retried
/// `resume --reviews` and a plain `resume` are accepted. That halt is restored only over
/// the state resume committed (`written`, #338 WR-01, D-11's snapshot rule): a state that
/// changed since (a runner that ran, wrote and died) is kept, stopped with the launch
/// failure and its reviews pass, so a plain `resume` reruns the reviews Plan, and the
/// error names `devflow status` and `devflow discard`. The runner's own recorded stop is
/// kept first, as above.
fn re_mark_stopped_after_failed_launch(
    state: &mut State,
    phase: PhaseId,
    why: &str,
    reviews: bool,
    written: Option<&serde_json::Value>,
    prior_canary: Option<&(AgentKind, canary::CanaryOutcome)>,
) -> CliError {
    let err = CliError::Message(format!("resume: phase {phase} was not launched: {why}"));
    let failure = devflow_core::gates::render_gate_context(why, LAUNCH_FAILURE_CHARS);
    let mut kept = false;
    let mut runner_stop: Option<String> = None;
    let committed = commit(state, |s| {
        if s.stopped {
            runner_stop = Some(s.stop_reason.clone().unwrap_or_else(|| "no reason".into()));
            return;
        }
        let untouched = written.is_some() && written == serde_json::to_value(&*s).ok().as_ref();
        s.stopped = true;
        // 54.3 R3-M1: the failure is written with the stop it restores, so `wait` reads
        // a failed launch even when the restored reason is the Plan cap.
        s.launch_failure = Some(failure.clone());
        // #584 item 3: `resume --agent <same>` cleared a recorded canary refusal in
        // its commit so the relaunch would run the canary again. No launch ran it, so
        // the refusal is put back and a later plain `resume` is still refused. Only
        // over resume's own write: a runner that ran wrote its own canary outcome.
        if untouched
            && s.canary.is_none()
            && let Some((agent, outcome)) = prior_canary
            && *agent == s.agent
        {
            s.canary = Some(outcome.clone());
        }
        if reviews && untouched {
            s.stop_reason = Some(crate::pipeline_gate::until_halt_reason(Stage::Plan));
            s.reviews_pass = false;
        } else {
            s.stop_reason = Some(format!("resume launch failed: {err}"));
            kept = !untouched;
        }
    });
    if committed.is_ok() && runner_stop.is_none() {
        events::emit(
            &state.project_root,
            phase,
            "resume_launch_failed",
            serde_json::json!({
                "launch_id": state.launch_id,
                // For `wait` once the state is gone (#659).
                "stage": state.stage.to_string(),
                "reviews": reviews,
                "error": failure,
            }),
        );
        // D-10, M1, R3-M8: a failed launch, on both branches (the restored Plan cap is
        // bookkeeping for the next resume), notified from this process's environment
        // and cut off at STOP_NOTIFY_BOUND.
        notify_within_stop_bound(
            &state.project_root,
            phase,
            state.stage,
            StopKind::Failed,
            &format!("phase {phase} resume launch failed: {failure}"),
        );
    }
    if let Some(reason) = runner_stop {
        return CliError::Message(format!(
            "resume: phase {phase}'s unit launched, and its runner recorded its own stop \
             ({reason}) before resume could confirm the launch ({why}): run 'devflow status' \
             to inspect it, and 'devflow resume --phase {phase}' to resume it"
        ));
    }
    if kept {
        return CliError::Message(format!(
            "resume: phase {phase} was not confirmed launched ({why}), and its run state \
             changed after resume wrote it, so it was kept: run `devflow status` to inspect \
             it, and `devflow discard --phase {phase}` to remove it"
        ));
    }
    err
}

/// The label field of a quarantine file's name, `NN-{stage}.{label}.{secs}.{pid}.{seq}.quarantined.json`.
fn quarantine_file_label(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split_once('-'))
        .and_then(|(_, rest)| rest.split('.').nth(1))
        .unwrap_or("unknown")
        .to_string()
}

/// What `resume` says of a claimed answer it removed at the run's stage (R-02). The note
/// is printed escaped, because an operator typed it and this goes to a terminal.
fn unapplied_answer_line(stage: Stage, claimed: &ClaimedAnswer) -> String {
    let gate_id = &claimed.gate_id;
    let subject = match &claimed.answer {
        None => format!("an answer of unknown content for the {stage} gate (gate {gate_id})"),
        Some(answer) => {
            let decision = if answer.response.approved {
                "approved"
            } else {
                "rejected"
            };
            let note = answer
                .response
                .note
                .as_ref()
                .map_or_else(String::new, |note| format!(", note {note:?}"));
            format!("an answer for the {stage} gate (gate {gate_id}: {decision}{note})")
        }
    };
    format!(
        "resume: {subject} was claimed, with no record that it was applied; the rerun asks again"
    )
}

/// Every line `resume` prints about one stage it closed. `gate_id` is what the stage's gate
/// file named before the close; a stage with no gate file names an answer by the
/// quarantined file's own label.
///
/// `at_current_stage` is whether the run's state names this stage. A claimed pair there is
/// usually an answer whose consumer ended before acting on it, whatever `gate_pending` reads:
/// the consumer writes `gate_pending = false` before its caller acts (R2-05). It can also
/// have been acted on with the gate left open (an `--until` stop, a close that failed),
/// so the line says only what is known. A claimed pair at
/// any other stage is the leftover of an answer the run acted on and moved past, so it gets
/// no line here; `Gates::close` has logged its removal either way.
fn resume_gate_lines(
    stage: Stage,
    gate_id: Option<&str>,
    report: &CloseReport,
    at_current_stage: bool,
) -> Vec<String> {
    let mut lines: Vec<String> = report
        .quarantined
        .iter()
        .map(|path| {
            let label = gate_id.map_or_else(|| quarantine_file_label(path), str::to_string);
            format!(
                "resume: set aside an unused answer for the {stage} gate (gate {label}): {} — the \
                 rerun asks again",
                path.display()
            )
        })
        .collect();
    if at_current_stage {
        lines.extend(
            report
                .claimed
                .iter()
                .map(|claimed| unapplied_answer_line(stage, claimed)),
        );
    }
    lines
}

/// Close every stage's gate of the phase `resume` is about to rerun, under one gate-lock
/// acquisition, and return the lines that report it (D-06, R2-05). Every stage, not only
/// those with a gate file: a pair can outlive its gate file, and it is still closed and
/// reported. Each claimed answer at `current_stage` also leaves a
/// `resume_found_unapplied_answer` event.
///
/// A close error is a warning, not a refusal: the rerun's own gate sets the answer aside
/// when it opens, and what was closed before the error is still reported.
fn close_gates_for_resume(
    project_root: &Path,
    phase: PhaseId,
    current_stage: Stage,
) -> Vec<String> {
    for stage in [Stage::Plan, Stage::Code, Stage::Validate] {
        record_leftover_question(project_root, phase, stage);
    }
    // Read before the close, which removes the files that name them.
    let gate_ids = [Stage::Plan, Stage::Code, Stage::Validate].map(|stage| {
        let gate_id = crate::commands::gate_file_id(project_root, phase, stage)
            .ok()
            .flatten();
        (stage, gate_id)
    });
    let (reports, result) = Gates::close_phase(project_root, phase);
    if let Err(err) = result {
        eprintln!(
            "warning: resume could not close every gate of phase {phase}: {err}; the rerun's \
             own gate sets aside any answer left behind"
        );
    }
    let mut lines = Vec::new();
    for (stage, report) in &reports {
        let gate_id = gate_ids
            .iter()
            .find(|(candidate, _)| candidate == stage)
            .and_then(|(_, gate_id)| gate_id.as_deref());
        let at_current_stage = *stage == current_stage;
        lines.extend(resume_gate_lines(*stage, gate_id, report, at_current_stage));
        if at_current_stage {
            for claimed in &report.claimed {
                events::emit(
                    project_root,
                    phase,
                    "resume_found_unapplied_answer",
                    serde_json::json!({
                        "stage": stage.to_string(),
                        "gate_id": claimed.gate_id,
                        "approved": claimed.answer.as_ref().map(|answer| answer.response.approved),
                    }),
                );
            }
        }
    }
    lines
}

/// The question id and gate id of a `question` gate open at `stage`, or `None` for
/// no gate, any other kind of gate, or one that cannot be read (logged).
fn open_question_gate(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
) -> Option<(String, GateId)> {
    let gate = crate::pipeline_gate::read_gate_file(project_root, phase, stage)?;
    if gate.gate_kind != Some(devflow_core::gates::GateKind::Question) {
        return None;
    }
    let read = GateId::parse(&gate.gate_id)
        .map_err(|err| err.to_string())
        .and_then(
            |gate_id| match Gates::read_question(project_root, phase, stage) {
                Ok(Some(spec)) => Ok((spec.question_id, gate_id)),
                Ok(None) => Err("the question gate carries no question".to_string()),
                Err(err) => Err(err.to_string()),
            },
        );
    read.map_err(|err| {
        warn!("phase {phase}: could not read the {stage} question gate: {err}");
        eprintln!("phase {phase}: could not read the {stage} question gate: {err}");
    })
    .ok()
}

/// Record `question_closed` for a question the runner closes.
fn emit_runner_question_closed(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    (question_id, gate_id): (&str, &GateId),
    reason: &str,
    closed_by: Option<&str>,
) {
    events::emit(
        project_root,
        phase,
        events::QUESTION_CLOSED,
        serde_json::json!({
            "stage": stage.to_string(),
            "question_id": question_id,
            "gate_id": gate_id.as_str(),
            "reason": reason,
            "closed_by": closed_by,
        }),
    );
}

/// Close a question gate its agent left open at `stage` (C1 backstop, after any agent
/// exit). An abort bound to it, which the operator published before the server died,
/// is applied first: it commits [`State::abort_requested`] and records
/// `question_closed{aborted_by_operator}`, since the close would set the answer aside.
/// Otherwise the close records `question_closed{agent_exited}`. Any other gate is left
/// alone. Errors are logged, never returned.
fn close_question_gate(project_root: &Path, phase: PhaseId, stage: Stage) {
    let Some((question_id, gate_id)) = open_question_gate(project_root, phase, stage) else {
        return;
    };
    let question = (question_id.as_str(), &gate_id);
    match Gates::read_answer(project_root, phase, stage, &gate_id) {
        devflow_core::gates::AnswerRead::Bound(answer) if answer.response.abort => {
            let note = crate::ask_server::abort_note(answer.response.note.as_deref(), &question_id);
            let committed = workflow::update_state(project_root, phase, |state| {
                state.abort_requested = Some(note);
                Ok::<(), CliError>(())
            });
            if let Err(err) = committed {
                warn!("phase {phase}: the question's abort was not recorded: {err}");
                eprintln!(
                    "phase {phase}: the abort bound to question {question_id} was not recorded: {err}"
                );
            }
            let closed_by = answer.response.responded_by.as_deref();
            emit_runner_question_closed(
                project_root,
                phase,
                stage,
                question,
                crate::ask_server::ABORTED_BY_OPERATOR_REASON,
                closed_by,
            );
        }
        _ => {
            emit_runner_question_closed(project_root, phase, stage, question, "agent_exited", None)
        }
    }
    if let Err(err) = Gates::close_if_current(project_root, phase, stage, &gate_id) {
        warn!("phase {phase}: could not close the {stage} question gate {gate_id}: {err}");
        eprintln!("phase {phase}: could not close the {stage} question gate {gate_id}: {err}");
    }
}

/// Record `question_closed{closed_on_resume}` for a question gate `resume` is about to
/// close. The close itself is `resume`'s, which reports any answer it sets aside; a
/// bound abort is not applied, since the operator's `resume` is the later word.
fn record_leftover_question(project_root: &Path, phase: PhaseId, stage: Stage) {
    if let Some((question_id, gate_id)) = open_question_gate(project_root, phase, stage) {
        let question = (question_id.as_str(), &gate_id);
        emit_runner_question_closed(
            project_root,
            phase,
            stage,
            question,
            "closed_on_resume",
            None,
        );
    }
}

/// A resume's advance as its own commit ([`apply_resume_advance`]), then its
/// `transition` event: the path with no utilization handoff to carry the advance.
fn commit_resume_advance(
    project_root: &Path,
    state: &mut State,
    from: Stage,
    to: Stage,
) -> Result<(), CliError> {
    commit(state, |s| apply_resume_advance(s, from, to))?;
    events::emit(
        project_root,
        state.phase,
        "transition",
        serde_json::json!({
            "from": from.to_string(),
            "to": to.to_string(),
        }),
    );
    Ok(())
}

#[cfg(test)]
thread_local! {
    static AFTER_HANDOFF: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `effect` once, in the next [`resume_loaded`] on this thread whose handoff commits,
/// right after that commit and before any later write: the point a kill between the
/// handoff and the resume commit would leave on disk (#299).
#[cfg(test)]
fn set_after_handoff(effect: impl FnOnce() + 'static) {
    AFTER_HANDOFF.with_borrow_mut(|slot| *slot = Some(Box::new(effect)));
}

/// A resume with no `--reviewers` keeps the list saved at start, so that list is
/// checked again against the current `[review]`: a `min_lanes` raised since start must
/// not leave a run whose rounds can never be clean. Only a configured review is checked
/// here; an empty saved list uses `[review] reviewers`, which [`crate::review::review_config`]
/// already holds to `min_lanes`.
fn refuse_saved_reviewers(project_root: &Path, state: &State) -> Result<(), CliError> {
    if state.review_reviewers.is_empty() {
        return Ok(());
    }
    let Ok(Some(config)) = crate::review::review_config(project_root) else {
        return Ok(());
    };
    let saved = crate::review::ReviewFlags {
        reviewers: state.review_reviewers.clone(),
        rounds: None,
    };
    match crate::review::check_flags(Some(&config), &saved) {
        Ok(()) => Ok(()),
        Err(why) => Err(CliError::Message(format!(
            "resume: the run's reviewers ({}), set at start, no longer pass the [review] \
             config: {why}; pass --reviewers to choose this run's reviewers",
            state.review_reviewers.join(",")
        ))),
    }
}

/// [`resume_with_fallback`] after its reservation, up to the launch: every refusal and
/// every state write (gate closing, notes, the handoff, the fallback re-arm) under the
/// caller's phase holder. `state` is the copy that wrote, which may already be behind the
/// file; the committed copy is returned for the caller to launch.
///
/// 999.251 (D-02): a run its own `--until` cap halted resumes at the stage
/// [`resume_advance`] names, with the bookkeeping a normal advance makes
/// ([`crate::pipeline_gate::enter_stage`]) and a `transition` event, recorded before any
/// handoff so `agent_handoff` names the stage launched. Every check before the first
/// write judges that stage. Any other stop reruns its stage.
///
/// `reviews` (`resume --reviews`, D-04) reruns the halted Plan instead of advancing:
/// the final commit sets [`State::reviews_pass`] and keeps the `--until plan` cap, so
/// the reviews Plan halts again and a plain `resume` then advances.
///
/// This is [`resume_loaded_with_review`] with no `--reviewers` or `--review-rounds`.
#[cfg(test)]
fn resume_loaded(
    project_root: &Path,
    phase: PhaseId,
    state: State,
    agent: Option<AgentKind>,
    fallback_agents: Vec<AgentKind>,
    reviews: bool,
    no_auto_answer: bool,
) -> Result<State, CliError> {
    resume_loaded_with_review(
        project_root,
        phase,
        state,
        agent,
        fallback_agents,
        reviews,
        no_auto_answer,
        crate::review::ReviewFlags::default(),
    )
}

/// [`resume_loaded`] with `review`, the `--reviewers` and `--review-rounds` flags
/// (D-03, D-14, D-20): judged, with the `[review]` table and the reviewer list saved at
/// start, before any write; the final commit stores each flag that was given and
/// leaves the run's value alone for one that was not.
#[allow(clippy::too_many_arguments)]
fn resume_loaded_with_review(
    project_root: &Path,
    phase: PhaseId,
    mut state: State,
    agent: Option<AgentKind>,
    fallback_agents: Vec<AgentKind>,
    reviews: bool,
    no_auto_answer: bool,
    review: crate::review::ReviewFlags,
) -> Result<State, CliError> {
    crate::commands::refuse_unprepared_run(&state)?;
    // D-04, restrictive verbs: `--reviews` is judged before any write, the state first,
    // so a wrong-state refusal never depends on the review file.
    if reviews {
        if let Some(refusal) = reviews_resume_refusal(&state) {
            return Err(CliError::Message(refusal));
        }
        let launch_root = state
            .worktree_path
            .clone()
            .unwrap_or_else(|| project_root.to_path_buf());
        require_reviews_file_in_checkout(&launch_root, phase)?;
    }
    // D-09, restrictive verbs: `--no-auto-answer` is judged beside `--reviews`, before any write.
    if no_auto_answer
        && let Some(refusal) = crate::commands::no_auto_answer_refusal(
            crate::commands::LaunchVerb::Resume,
            project_root,
            state.auto_answer_off,
        )
    {
        return Err(refusal);
    }
    // D-03, D-14, D-20: the review flags and the `[review]` table are judged beside
    // `--reviews`, before any write.
    if let Some(refusal) = crate::commands::review_flag_refusal(
        crate::commands::LaunchVerb::Resume,
        project_root,
        &review,
    ) {
        return Err(CliError::Message(refusal));
    }
    if review.reviewers.is_empty() {
        refuse_saved_reviewers(project_root, &state)?;
    }
    // FAIL-02: a `rotate_at_utilization` this resume cannot read refuses it before any
    // write, as it refuses `start`, so a bad value never reaches a run's boundary.
    let threshold =
        devflow_core::config::rotate_at_utilization(project_root).map_err(CliError::Message)?;
    // 999.251 (D-02): a run its own `--until` cap halted resumes at the next stage;
    // any other stop reruns the stage it stopped in.
    let saved_stage = state.stage;
    let advance = resume_advance(&state, reviews);
    // Every check before the first write judges the stage this resume launches, on a
    // copy that is never written (`commit` applies its closure to the file's copy).
    let mut judged = state.clone();
    if let Some((from, to)) = advance {
        crate::pipeline_gate::enter_stage(&mut judged, from, to);
    }
    // D-01, D-02, D-03: every fallback check runs here, BEFORE any commit below, so a
    // refused resume commits nothing at all (review B-3).
    if let Err(refusal) = refuse_fallback_for_resume(&judged, agent, &fallback_agents) {
        // D-17 (#287): a member whose health check timed out is recorded in the run's
        // log; the refusal itself names the timeout. Nothing else is written.
        if let Some(member) = refusal.timed_out {
            events::emit(
                project_root,
                phase,
                "agent_health_check_timed_out",
                serde_json::json!({
                    "stage": judged.stage.to_string(),
                    "agent": member.to_string(),
                    "during": "resume",
                }),
            );
        }
        return Err(refusal.error);
    }
    refuse_recorded_canary_for_resume(&judged, agent)?;
    // D-16, the three `--agent` cases: without one, a recorded canary refusal was refused
    // above; `--agent <same>` clears a recorded refusal in the final commit below, so
    // the relaunch runs the canary again; `--agent <other>` hands off, and after a recorded
    // refusal the handoff's note names that refusal as the cause (D-11).
    let canary_refused = recorded_canary_refusal(&judged).is_some();
    let same_agent = agent == Some(state.agent);
    let rerun_canary = same_agent && canary_refused;
    let handoff_reason = if canary_refused {
        HandoffReason::ResumeAfterCanaryRefusal
    } else {
        HandoffReason::ResumeAgent
    };
    // #569: an `--agent <other>` target is checked once, inside `hand_off_agent`, right
    // before the one commit that writes the switch and any advance (below). No write
    // happens before it, so a refusal leaves the state byte-identical.
    let handoff_to = agent.filter(|requested| *requested != state.agent);
    // #299: set once a handoff commit carried the re-arm, so the final commit below
    // writes it only when no handoff did, and can never put back a member a handoff
    // commit just removed.
    let rearm = (!fallback_agents.is_empty()).then(|| fallback_agents.clone());
    let mut rearm_written = false;
    // FAIL-02 (D-08, review round 1 item 6, WR-01): a resume with no `--agent` routes on
    // utilization when it launches the NEXT stage or relaunches Code after a pause at a
    // loop-back to Code (a new fix pass), reading the finished stage's capture, which is
    // still in place because `resume_with_fallback` archives it after this returns. A
    // same-stage resume never routes. The members are the rotation this resume leaves
    // armed: the `--fallback-agent` list, else the saved one. No member other than the
    // run's agent continues on it below.
    let crosses_boundary = advance.is_some() || paused_at_a_loop_back_to_code(&state);
    // IN-01: `--agent <same>` turns utilization routing off; say so when it would have
    // routed, so the note does not claim the flag changed nothing.
    let routing_skipped = same_agent
        && crosses_boundary
        && threshold.is_some_and(|threshold| {
            utilization_trigger(project_root, &judged, phase, threshold).is_some()
        })
        && rearm
            .as_ref()
            .unwrap_or(&state.fallback_agents)
            .iter()
            .any(|member| *member != state.agent);
    let utilization_route = match (agent, crosses_boundary, threshold) {
        (None, true, Some(threshold)) => {
            utilization_trigger(project_root, &judged, phase, threshold).and_then(|utilization| {
                let armed = rearm.as_ref().unwrap_or(&state.fallback_agents);
                let members: Vec<AgentKind> = armed
                    .iter()
                    .copied()
                    .filter(|member| *member != state.agent)
                    .collect();
                (!members.is_empty()).then_some((advance, utilization, threshold, members))
            })
        }
        _ => None,
    };
    if let Some((advance, utilization, threshold, members)) = utilization_route {
        // Review round 1 item 7: no separate advance commit. The hop checks each member
        // inside `hand_off_agent`, right before the one commit that writes any advance,
        // the re-arm, the switch and the spend together. With no advance (the loop-back
        // resume) it judges and commits at Code, keeps the fix pass and records no
        // `transition`. A `--fallback-agent` member was also checked above, when the list
        // was armed (`refuse_fallback_for_resume`, as on `start`): that check refuses the
        // resume, this one passes the member over, and neither writes, so a member whose
        // answer changes between them leaves nothing half-done (#584 item 10).
        let mut report = Vec::new();
        let walked = walk_rotation(
            project_root,
            &mut state,
            HandoffReason::Utilization,
            &members,
            HandoffExtras {
                rearm: rearm.clone(),
                telemetry: Some(HandoffTelemetry {
                    utilization,
                    threshold,
                }),
                advance,
            },
            &mut report,
        );
        write_handoff_report(
            &report,
            !matches!(walked, Ok(RotationWalk::HandedOff { .. })),
        );
        match walked? {
            RotationWalk::HandedOff {
                from: left,
                to: new,
            } => {
                rearm_written = rearm.is_some();
                eprintln!("handoff: {left} → {new}");
                #[cfg(test)]
                {
                    if let Some(effect) = AFTER_HANDOFF.with_borrow_mut(Option::take) {
                        effect();
                    }
                }
            }
            // Every refusal happened before any commit, so nothing was written. A resume
            // cannot open the plain utilization gate itself (it holds no runner, and
            // `runner_first_step` refuses a state left `gate_pending`), so it refuses
            // with that gate's facts (operator, 2026-12-15).
            RotationWalk::AllRefused(refused) => {
                return Err(CliError::Message(format!(
                    "{} after rate-limit utilization {utilization:.2} reached \
                     rotate_at_utilization {threshold:.2}; nothing was changed: \
                     `devflow resume --phase {phase} --agent {agent}` continues on the same \
                     agent, or pass --fallback-agent to arm another rotation.",
                    crate::pipeline_outcomes::rotation_exhausted_clause(
                        &state.fallback_spent,
                        &refused
                    ),
                    agent = state.agent,
                )));
            }
            // `members` names an agent other than the run's, so the walk tried one.
            RotationWalk::Empty => {
                if let Some((from, to)) = advance {
                    commit_resume_advance(project_root, &mut state, from, to)?;
                }
            }
        }
    } else if handoff_to.is_none()
        && let Some((from, to)) = advance
    {
        commit_resume_advance(project_root, &mut state, from, to)?;
    }
    if let Some(requested) = handoff_to {
        // The shared substitution (D-04): every check runs before anything is
        // mutated, so a refusal leaves the state byte-identical.
        let mut report = Vec::new();
        let carries_rearm = rearm.is_some();
        let handed = hand_off_agent(
            project_root,
            &mut state,
            requested,
            handoff_reason,
            HandoffExtras {
                rearm: rearm.clone(),
                // #569: the advance rides the switch's commit, as the utilization
                // path's does, so a refusal advances nothing.
                advance,
                ..HandoffExtras::default()
            },
            &mut report,
        );
        write_handoff_report(
            &report,
            !matches!(handed, Ok(HandoffOutcome::HandedOff { .. })),
        );
        match handed? {
            HandoffOutcome::HandedOff { from } => {
                rearm_written = carries_rearm;
                eprintln!("handoff: {from} → {requested}");
                #[cfg(test)]
                {
                    if let Some(effect) = AFTER_HANDOFF.with_borrow_mut(Option::take) {
                        effect();
                    }
                }
            }
            // Refused before its commit: nothing was written, the advance included, so
            // the refusal names the stage this resume would have launched.
            HandoffOutcome::Refused(refusal) => {
                return Err(refuse_resume_handoff(
                    project_root,
                    phase,
                    state.agent,
                    requested,
                    judged.stage,
                    refusal,
                ));
            }
        }
    }
    // 35.1 D-01, `resume`'s half: this is the entry point that catches a leak a
    // SIGKILLed run left behind in its own worktree — the case the in-process
    // guard structurally cannot cover, because `Drop` never runs on a kill.
    // Placed after `load_state` (the state is what names the launch root) and
    // before the commit below, so the repair is complete before anything
    // is spawned. Root resolved with the same
    // `worktree_path.unwrap_or(project_root)` idiom `runner_stage_spec` uses for
    // the agent's workdir (F-11) — a second spelling here would repair a different copy
    // of the file from the one the agent reads.
    let launch_root = state
        .worktree_path
        .clone()
        .unwrap_or_else(|| project_root.to_path_buf());
    repair_leaked_auto_chain_flag(
        project_root,
        &launch_root,
        phase,
        AUTO_CHAIN_REPAIR_FROM_RESUME,
    );
    // The stopped test reads the file as it is now: the operator's `resume` is the
    // later word on a stop that landed after this copy loaded, and a run launched
    // while still marked stopped could never advance.
    // D-06: the rerun asks again, so the gate this run abandons is closed before the
    // relaunch and its unused answer set aside. After every refusal above, so a refused
    // resume leaves the gate as it found it.
    // The gate it closes is the halted stage's, so it reads the saved stage.
    for line in close_gates_for_resume(project_root, phase, saved_stage) {
        eprintln!("{line}");
    }
    let mut cleared_pause = false;
    commit(&mut state, |s| {
        // #342 (D-09): every resume clears a pause request still pending, which a run
        // stopped or crashed after the request was accepted leaves behind, so it cannot
        // halt the resumed run after its first stage.
        cleared_pause = s.pause_requested;
        s.pause_requested = false;
        if s.stopped {
            // IN-07: the loop-back resume uses up the Code target its pause halt wrote, so
            // a later same-stage halt at Code cannot inherit it. Read before the stop is
            // cleared below: `paused_at_a_loop_back_to_code` reads the stop reason.
            if paused_at_a_loop_back_to_code(s) {
                s.until_halt_target = None;
            }
            // D-04: a reviews resume reruns the halted Plan, so it does not pass the
            // `--until plan` boundary and keeps the cap; `until_halt_target` stays as the
            // halt wrote it, read only after a fired cap, whose halt rewrites it.
            if crate::pipeline_gate::until_cap_fired(s) && !reviews {
                s.stop_until = None;
            }
            s.stopped = false;
            s.stop_reason = None;
        }
        // 54.3 R2-C1: the launch this resume starts is its own, and an earlier launch's
        // failure is not its (R3-M1).
        s.launch_id = Some(devflow_core::liveness::new_launch_id());
        s.launch_failure = None;
        if reviews {
            s.reviews_pass = true;
        }
        // D-09: a plain resume keeps the run's triage setting.
        if no_auto_answer {
            s.auto_answer_off = true;
        }
        s.gate_pending = false;
        // D-03's re-arm, in the commit every resume makes, so it applies to a stopped
        // run and one whose supervisor exited alike. A plain resume leaves the saved
        // rotation as it is (D-05). After a handoff whose commit already wrote the re-arm
        // (#299), it is not written again.
        if let Some(rotation) = rearm.filter(|_| !rearm_written) {
            s.fallback_agents = rotation;
        }
        // D-16 (closes 999.194): the operator's `--agent <same>` clears the refusal the
        // run's canary recorded, so `canary_gate` runs the canary again on the relaunch.
        // Only here, inside an operator's resume: a second refusal is recorded again and
        // refuses every later launch, so nothing loops (T-55-22).
        if rerun_canary {
            s.canary = None;
        }
        // D-03, D-14: each review flag replaces the run's value only when given.
        if !review.reviewers.is_empty() {
            s.review_reviewers = review.reviewers.clone();
        }
        if let Some(rounds) = review.rounds {
            s.review_round_cap = Some(rounds);
        }
    })?;
    if rerun_canary {
        events::emit(
            project_root,
            phase,
            "canary_cleared_by_resume",
            serde_json::json!({
                "stage": state.stage.to_string(),
                "agent": state.agent.to_string(),
            }),
        );
    }
    if same_agent {
        eprintln!(
            "{}",
            same_agent_resume_note(state.agent, rerun_canary, routing_skipped)
        );
    }
    if cleared_pause {
        events::emit(
            project_root,
            phase,
            "pause_cleared",
            serde_json::json!({ "stage": state.stage.to_string(), "reason": "resume" }),
        );
        eprintln!("resume: phase {phase}'s pending pause was cleared");
    }
    if reviews {
        eprintln!(
            "resume: Plan reruns as a reviews pass (/gsd-plan-phase {phase} --reviews); the \
             --until plan cap still holds, so the run halts again after Plan"
        );
    }
    // D-04, review round 1 item 8: read from the rotation the state now holds, after
    // any handoff commit removed its target, never from the flag list.
    if !fallback_agents.is_empty() {
        print_rotation_notice_to(&mut std::io::stderr(), &state.fallback_agents, state.agent);
    }
    Ok(state)
}

/// The advance a resume makes when the run's own `--until` cap stopped it
/// ([`crate::pipeline_gate::until_cap_fired`]) or a pause did (below), else `None`: the
/// halted stage and the stage the halted transition was moving to
/// ([`State::until_halt_target`], #281), so a halt reached through Plan->Validate
/// resumes at Validate. A state without a recorded
/// target advances to [`Stage::next`]; an `--until` halt never happens after Validate,
/// so a fired cap always has a next.
///
/// A pause halt (#342, [`crate::pipeline_gate::pause_fired`]) advances to the target
/// its halt recorded when that target differs from the halted stage (a pause after
/// Validate on the gap-closure move records Plan), with no [`Stage::next`] fallback.
/// The pause at a loop-back to Code records Code, the stage it already entered, so its
/// resume advances nowhere and relaunches Code with the fix pass the state kept; a
/// pause before a same-stage relaunch records none.
///
/// A reviews resume (`resume --reviews`, D-04) never advances: it reruns the halted
/// Plan as a reviews pass, so it is `None` too.
pub(crate) fn resume_advance(state: &State, reviews: bool) -> Option<(Stage, Stage)> {
    if reviews {
        return None;
    }
    if crate::pipeline_gate::until_cap_fired(state) {
        return state
            .until_halt_target
            .or_else(|| state.stage.next())
            .map(|to| (state.stage, to));
    }
    if crate::pipeline_gate::pause_fired(state) {
        return state
            .until_halt_target
            .filter(|to| *to != state.stage)
            .map(|to| (state.stage, to));
    }
    None
}

/// Whether `state` is stopped by a pause at a loop-back to Code: a pause halt
/// ([`crate::pipeline_gate::pause_fired`]) at Code whose halt target is Code. Only
/// [`crate::pipeline_gate::prepare_loop_back_to_code`]'s pause halt writes that shape,
/// for every loop-back to Code it pauses at: after Validate, and after a gate answer's
/// fix pass at a Code gate or a gaps Plan gate, the re-verify route included. A pause
/// halt through `transition` records the transition's target, which never equals the
/// halted stage, and [`crate::pipeline_gate::pause_before_relaunch`] records none. So
/// this resume launches a new Code fix pass, a boundary, and routes on utilization as
/// `loop_back_to_code` does without a pause (FAIL-02, D-08). Never keyed on
/// `pause_fired` alone or with stage Code alone: both also match the same-stage halt.
fn paused_at_a_loop_back_to_code(state: &State) -> bool {
    crate::pipeline_gate::pause_fired(state)
        && state.stage == Stage::Code
        && state.until_halt_target == Some(Stage::Code)
}

/// The refusal of a `resume --reviews` (D-04) on a run that is not halted after Plan by
/// its own `--until plan` cap, else `None`. Restrictive verbs: the flag does one job,
/// rerunning that halted Plan as a reviews pass, and names the plain resume otherwise.
fn reviews_resume_refusal(state: &State) -> Option<String> {
    if crate::pipeline_gate::until_cap_fired(state) && state.stage == Stage::Plan {
        return None;
    }
    let phase = state.phase;
    let stage = state.stage;
    let fact = if state.stopped {
        let reason = state.stop_reason.as_deref().unwrap_or("no reason recorded");
        format!("stopped in {stage}: {reason}")
    } else {
        format!("is in {stage} and not stopped")
    };
    Some(format!(
        "resume: --reviews reruns Plan as a reviews pass only on a run its --until plan cap \
         halted after Plan; phase {phase} {fact}; run devflow resume --phase {phase} without \
         --reviews"
    ))
}

/// D-04: refuse a `resume --reviews` whose run checkout, `launch_root` (the tree the
/// reviews Plan reads), has no `{padded}-REVIEWS.md` in the phase's directory on disk.
/// Unlike `start`, which reads the base it forks from, the run's tree already exists.
/// Two phase directories refuse naming both, as `start --reviews` does on the base (F02),
/// and a phase directory the reader could not judge refuses with its error.
fn require_reviews_file_in_checkout(launch_root: &Path, phase: PhaseId) -> Result<(), CliError> {
    use devflow_core::gsd_reader::ReaderFailure;
    let padded = phase.padded();
    let location = format!("in the run's checkout {}", launch_root.display());
    let not_there = || {
        crate::commands::reviews_file_refusal(crate::commands::LaunchVerb::Resume, phase, &location)
    };
    match devflow_core::gsd_reader::phase_dir(launch_root, phase) {
        Ok(dir) if dir.join(format!("{padded}-REVIEWS.md")).is_file() => Ok(()),
        Ok(_) | Err(ReaderFailure::PhaseDirNotFound { .. }) => Err(not_there()),
        Err(ReaderFailure::AmbiguousPhaseDir { matches }) => {
            Err(crate::commands::ambiguous_phase_dirs_refusal(
                crate::commands::LaunchVerb::Resume,
                phase,
                &location,
                matches.iter().map(|dir| dir.display().to_string()),
            ))
        }
        Err(error) => Err(CliError::Message(format!(
            "resume: --reviews could not find phase {phase}'s directory {location}: {error}"
        ))),
    }
}

/// Refuse a `resume` the run's recorded delivery canary would refuse, before it writes
/// anything.
///
/// Any `--agent` is the operator's explicit word on the canary, so it is never refused
/// here (D-16): one naming another agent hands the run off, and the handoff clears the
/// recorded canary; one naming the run's own agent clears a recorded refusal in the
/// resume's commit, so the relaunch runs the canary again (closes 999.194).
/// Without `--agent`, a recorded refusal ([`recorded_canary_refusal`]) refuses every
/// launch under the run's agent. Letting the resume go on would clear `stopped` and
/// `stop_reason`, fail at [`canary_gate`], and re-mark the run stopped with a reason that
/// no longer names the way on. Refused here, the stop reason that names it survives.
///
/// Reads no file and writes nothing; `state` is the copy `resume` loaded.
fn refuse_recorded_canary_for_resume(
    state: &State,
    agent: Option<AgentKind>,
) -> Result<(), CliError> {
    if agent.is_some() {
        return Ok(());
    }
    match recorded_canary_refusal(state) {
        None => Ok(()),
        Some(refusal) => Err(CliError::Message(format!(
            "resume refused: the delivery canary recorded for this run refuses {agent} at \
             the {stage} stage ({refusal}), so the relaunch would be refused too; run \
             `devflow resume --phase {phase} --agent {agent}` to run the delivery canary \
             once more, or `devflow resume --phase {phase} --agent <other>` to continue on \
             another agent (either clears the recorded canary). Nothing was changed.",
            agent = state.agent,
            stage = state.stage,
            phase = state.phase,
        ))),
    }
}

/// The stderr line a `resume --agent <agent>` naming the run's own agent prints (D-16):
/// with `cleared`, that the resume cleared the delivery canary refusal recorded for it,
/// so the relaunch runs the canary again; without, that the flag changed nothing.
fn same_agent_resume_note(agent: AgentKind, cleared: bool, routing_skipped: bool) -> String {
    if cleared {
        format!(
            "resume: cleared the delivery canary refusal recorded for {agent}; the relaunch \
             runs the canary again"
        )
    } else if routing_skipped {
        format!(
            "resume: the run is already on {agent}; --agent {agent} kept it on {agent} past \
             the utilization check"
        )
    } else {
        format!("resume: the run is already on {agent}; --agent {agent} changed nothing")
    }
}

/// The fallback checks `resume` makes before it writes anything (D-01, D-02, D-03).
///
/// The run is judged as it would launch: its agent after `--agent`. A non-empty
/// `--fallback-agent` list is held to [`validate_fallback_rotation`], as on `start`:
/// no duplicate, no member equal to that agent, and each member ready. An empty list
/// refuses nothing: `--agent` onto an unused rotation member is a handoff, and the
/// handoff's commit drops that member from the rotation (operator answer Q4,
/// 2026-12-14, superseding 51 D-02's refusal).
///
/// Reads no file and writes nothing; `state` is the copy `resume` loaded.
fn refuse_fallback_for_resume(
    state: &State,
    agent: Option<AgentKind>,
    fallback_agents: &[AgentKind],
) -> Result<(), RotationRefusal> {
    if fallback_agents.is_empty() {
        return Ok(());
    }
    let mut candidate = state.clone();
    candidate.agent = agent.unwrap_or(state.agent);
    validate_fallback_rotation(&candidate, fallback_agents, RotationSource::Flag)
}

/// The single active phase: `Ok(Some)` when exactly one is active, `Ok(None)`
/// when none, and an error naming the candidates when several are — `logs`'s
/// default-phase resolution.
pub(crate) fn single_active_phase(project_root: &Path) -> Result<Option<PhaseId>, CliError> {
    let states = workflow::list_states(project_root);
    match states.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one.phase)),
        many => Err(CliError::Message(format!(
            "multiple active phases ({}) — pass --phase to pick one",
            many.iter()
                .map(|s| s.phase.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// The reason a failed stage that declared a blocking-human checkpoint carries
/// to the failure gate (D-13).
const UNASKED_CHECKPOINT_REASON: &str =
    "the agent reported a blocking-human checkpoint it could not ask through devflow_ask";

/// Append `why` to the reason the agent itself reported, or let it stand alone
/// when the agent reported none, so a declared checkpoint never reads as a
/// generic stage failure at the gate.
fn augment_unresolved_checkpoint_reason(reason: Option<String>, why: &str) -> String {
    match reason {
        Some(r) if !r.is_empty() => format!("{r} — {why}"),
        _ => why.to_string(),
    }
}

/// A test's advance of `phase` with no stage binding: the launch it hands back, which
/// no test runs (the runner's loop is the only caller that runs one).
#[cfg(test)]
pub(crate) fn advance(
    project_root: &Path,
    phase: Option<PhaseId>,
) -> Result<Option<StageLaunch>, CliError> {
    advance_for_stage(
        project_root,
        phase.expect("a test advance names its phase"),
        None,
    )
}

/// Advance the stage machine after the agent for `stage` exited: the next
/// [`StageLaunch`] for the runner to run ([`run_runner`]), or `None` when the run has
/// nothing more to launch (it finished, halted, aborted, or waits on nothing).
pub(crate) fn advance_for_stage(
    project_root: &Path,
    phase: PhaseId,
    stage: Option<Stage>,
) -> Result<Option<StageLaunch>, CliError> {
    advance_with(project_root, phase, stage)
}

pub(crate) fn advance_with(
    project_root: &Path,
    phase: PhaseId,
    stage: Option<Stage>,
) -> Result<Option<StageLaunch>, CliError> {
    // No long lock (D-08): a fresh supervisor's advance is ordered behind its launcher's
    // publish by the promotion wait, and each write takes the state write lock for
    // itself. A duplicate advance of this phase is refused by stage binding below once
    // the first has moved the stage on.
    let mut state = workflow::load_state(project_root, phase)?;
    // Safe point 1 (50-13): a stop taken while this supervisor waited for
    // its promotion ends the advance before it evaluates anything.
    if stopped_at_safe_point(&mut state, 1)? {
        return Ok(None);
    }
    #[cfg(test)]
    test_hold("after_safe_point_1");
    // 999.138 residual: a stopped run never advances. `resume` clears
    // `stopped` before it launches, so no caller advances a stopped state
    // legitimately.
    if state.stopped {
        events::emit(
            project_root,
            phase,
            "advance_failed",
            serde_json::json!({
                "reason": "stopped",
                "stop_reason": state.stop_reason,
            }),
        );
        return Err(CliError::Message(format!(
            "phase {phase} is stopped ({}); run `devflow resume --phase {phase}` to continue it",
            state.stop_reason.as_deref().unwrap_or("no reason recorded")
        )));
    }
    match stage {
        Some(expected) if expected != state.stage => {
            events::emit(
                project_root,
                phase,
                "advance_failed",
                serde_json::json!({
                    "reason": "stage mismatch",
                    "expected": expected.to_string(),
                    "actual": state.stage.to_string(),
                }),
            );
            return Err(CliError::Message(format!(
                "advance stage mismatch: expected {expected}, state is {}",
                state.stage
            )));
        }
        None => events::emit(
            project_root,
            phase,
            "advance_stage_unbound",
            serde_json::json!({ "stage": state.stage.to_string() }),
        ),
        Some(_) => {}
    }

    // C1 backstop: a question gate the stage's agent left behind (its server was
    // killed) is closed now, applying an abort bound to it, so the check below sees
    // the abort and no question gate outlives its agent.
    close_question_gate(project_root, phase, state.stage);
    state = workflow::load_state(project_root, phase)?;

    // D-10: an operator's abort at a question ends the run once its agent has
    // exited. The question server recorded it; the abort removes the state file,
    // which consumes it. The stage outcome is never routed in that case.
    if let Some(note) = state.abort_requested.clone() {
        crate::pipeline_gate::abort(project_root, &state, &note)?;
        return Ok(None);
    }

    // Project-resolved (45-01): `evaluate_agent_result`'s Layer 2 counts
    // commits in a `{trunk}..{feature}` range, so a defaulted trunk
    // over- or under-reports the agent's work.
    //
    // CR-02: the run's persisted base wins over ambient configuration —
    // `advance` is a separate process from the `start` that resolved it, so
    // re-resolving here counts commits against the wrong trunk whenever the
    // environment differs.
    let git_flow =
        devflow_core::config::git_flow_for_run(project_root, state.base_branch.as_deref());
    let result =
        agent_result::evaluate_agent_result(project_root, &state, &git_flow).map_err(|err| {
            let why = match err {
                // D-13.4's stop travels in this variant, whose own text would blame a
                // read of the agent's output. No failed read has this kind.
                ResultError::Io(stop) if stop.kind() == std::io::ErrorKind::Other => {
                    stop.to_string()
                }
                err => err.to_string(),
            };
            CliError::Message(format!("could not evaluate agent result: {why}"))
        })?;
    let stage = state.stage;
    println!("stage {stage} finished with status {:?}", result.status);
    if let Some(reason) = &result.reason {
        println!("  detail: {reason}");
    }
    events::emit(
        project_root,
        phase,
        "advance_evaluated",
        serde_json::json!({
            "stage": stage.to_string(),
            "status": result.status.as_wire_str(),
            "verdict": result.verdict.map(|v| format!("{v:?}").to_ascii_lowercase()),
            "decided_by_layer": result.decided_by_layer,
            "reason": result.reason.as_deref().map(truncate_reason),
        }),
    );

    // D-04 (28-03): record the session id for EVERY evaluated stage, so any
    // later process that needs it finds the value already durable. `session_id_from_capture` returns `None` for a
    // non-Claude agent's stdout (no `session_id` key at the JSON envelope's
    // top level) or a missing capture, so this is a safe no-op for every
    // non-Claude run.
    if let Some(session_id) = agent_result::session_id_from_capture(project_root, phase) {
        commit(&mut state, |s| s.session_id = Some(session_id))?;
    }

    // D-01/D-06: dispatch on the exhaustive outcome_policy::decide_action
    // table (no wildcard arm upstream) so a new/unhandled AgentStatus variant
    // is a compile error here rather than a silent advance. Replaces the old
    // `matches!(Failed | RateLimited)` boolean, which let Unknown fall
    // through into the success arm below.
    match outcome_policy::decide_action(stage, result.status) {
        Action::Advance => match stage {
            // GATE-03 (Pitfall 5): a gaps Plan pass must have written a new
            // gap-closure plan before the gaps-only Code pass runs.
            // #305: only once its plan files are committed.
            Stage::Plan => crate::pipeline_outcomes::handle_plan_success(project_root, &mut state),
            Stage::Code => orphan_check::after_code_success(project_root, &mut state),
            Stage::Validate => {
                // 13b verdict-vs-ran + 18e: the Validate prompt now REQUIRES
                // a verdict, so ONLY an explicit `verdict: pass` finishes
                // the run. A missing verdict is a fail-safe (gate/loop), NOT a
                // silent pass — closes the composition bug where a
                // marker-less/verdict-less Validate could otherwise finish
                // it. `classify_validate_outcome` additionally resolves
                // the `external_verify` three-way matrix (D-18e): agreement
                // advances, disagreement/no-verdict gates immediately.
                handle_validate_outcome(
                    project_root,
                    &mut state,
                    classify_validate_outcome(&result),
                )
            }
        },
        Action::GateReview => {
            // D-13 (53-03): a stage that stopped at a blocking-human checkpoint
            // it could not ask through `devflow_ask` reaches the operator at the
            // never-silent failure gate, for every agent and stage, with a
            // reason naming it. Nothing relaunches the session (D-12).
            let declared_checkpoint = result.declares_blocking_human_checkpoint();
            let mut reason = result.reason.clone();
            if declared_checkpoint {
                reason = Some(augment_unresolved_checkpoint_reason(
                    reason,
                    UNASKED_CHECKPOINT_REASON,
                ));
            }
            match stage {
                // Validate failures drive the Code↔Validate loop (or a gate),
                // except a declared checkpoint: the loop would relaunch Code
                // on a question the operator never saw and count it as a
                // validation failure (review concern 12).
                Stage::Validate if !declared_checkpoint => {
                    handle_validate_outcome(project_root, &mut state, ValidateOutcome::Failed)
                }
                // #339 (D-04): a Code failure over GSD's `gaps_found` opens
                // the GapsFound gate, whose approve takes the gap loop; a
                // declared checkpoint keeps the failure gate naming it.
                Stage::Code if !declared_checkpoint => {
                    crate::code_gaps::after_code_failure(project_root, &mut state, reason)
                }
                // Every other failure (incl. Unknown, D-06) is never silent
                // (WR-11): it always fires a gate + notify instead of
                // returning a bare error or silently advancing.
                _ => handle_stage_failure(project_root, &mut state, stage, reason),
            }
        }
        // ResourceKilled/AgentUnavailable: a dedicated infra path, identical
        // for every stage (including Validate/Ship) — MUST NOT route through
        // handle_validate_outcome/handle_ship_failure, which would bump
        // consecutive_failures (review consensus #4, D-08).
        Action::GateInfra => handle_infra_outcome(project_root, &mut state, stage, result.reason),
        // RateLimited / Ambiguous (D-09 / A2). RateLimited hands off to the
        // next rotation member, or waits at the rate-limit gate without touching
        // the infra counter (D-20); Ambiguous (a transport cancel whose own
        // envelope still carried a success marker) re-drives the SAME stage
        // immediately, bounded by the shared infra-failure ceiling (D-08).
        Action::AutoResume => match result.status {
            agent_result::AgentStatus::Ambiguous => {
                handle_ambiguous_outcome(project_root, &mut state, stage, result.reason)
            }
            // SUPV-02: the failover branch sits ahead of the rate-limit gate,
            // and only `RateLimited` reaches it; the wildcard below never fails
            // over.
            agent_result::AgentStatus::RateLimited => match next_rotation_member(&state) {
                Some(_) => {
                    fail_over_on_rate_limit(project_root, &mut state, phase, stage, result.reason)
                }
                None => handle_rate_limited_outcome(
                    project_root,
                    &mut state,
                    phase,
                    stage,
                    result.reason,
                ),
            },
            _ => handle_rate_limited_outcome(project_root, &mut state, phase, stage, result.reason),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use devflow_core::gates::Gates;
    use devflow_core::mode::Mode;
    use devflow_core::state::AgentKind;
    use devflow_core::stop::STOPPED_EXIT_CODE;
    use devflow_core::test_support::{answer_open_gate, gate_answer_files, preanswer_gate};

    macro_rules! enter_agent_free_child {
        ($name:expr, $program:literal) => {
            if !devflow_core::test_support::in_child_test($name) {
                let path_dir = agent_free_dir_with_agent_stub($program);
                let output =
                    crate::test_support::run_hermetic_test_in_child($name, path_dir.path(), &[]);
                devflow_core::test_support::assert_child_ran_exactly_one_passing_test(
                    &output, $name,
                );
                return;
            }
        };
    }

    /// The infra ceiling is read from the committed counter: a stale copy below it
    /// does not re-drive the stage once the counter on disk has reached it. The agent-free
    /// `PATH` makes a re-drive fail at its binary check rather than start an agent.
    #[test]
    fn an_ambiguous_outcome_reads_the_infra_ceiling_from_the_committed_counter() {
        const NAME: &str = "pipeline_launch::tests::an_ambiguous_outcome_reads_the_infra_ceiling_from_the_committed_counter";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(91);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        state.infra_failures = 1;
        workflow::save_state(&state).unwrap();
        workflow::update_state(root, phase, |on_disk| {
            on_disk.infra_failures = mode::MAX_INFRA_FAILURES - 1;
            Ok::<(), workflow::WorkflowError>(())
        })
        .unwrap();

        let outcome = handle_ambiguous_outcome(
            root,
            &mut state,
            Stage::Code,
            Some("context canceled".into()),
        );

        assert!(
            matches!(
                workflow::load_state(root, phase),
                Err(workflow::WorkflowError::MissingState(_))
            ),
            "the ceiling on disk must abort, not re-drive the stage (handler returned {outcome:?})"
        );
        outcome.unwrap();
    }

    /// D-04/D-05/F-1: the chain flag is engaged for `Stage::Code` under
    /// `Mode::Auto` and for nothing else.
    ///
    /// Every `Stage` variant is named EXPLICITLY rather than iterated over a
    /// slice. That is the point: adding a variant to `Stage` must become a
    /// compile error here — forcing whoever adds it to decide, on the record,
    /// whether the new stage may auto-approve checkpoints — instead of a
    /// silently-unexercised case that the iteration would have swallowed.
    #[test]
    fn auto_chain_eligibility_is_code_and_auto_mode_only() {
        // The one eligible combination.
        assert!(auto_chain_flag_eligible(Stage::Code, Mode::Auto));

        // Right stage, wrong mode. A run the operator chose to SUPERVISE must
        // never have its checkpoints auto-approved (F-1).
        assert!(!auto_chain_flag_eligible(Stage::Code, Mode::Supervise));

        // Every other stage, under the mode that would otherwise qualify.
        // `Stage::Plan` is the load-bearing one: the same flag makes
        // `plan-phase.md` chain into `execute-phase.md` (ROADMAP criterion 3).
        assert!(!auto_chain_flag_eligible(Stage::Plan, Mode::Auto));
        assert!(!auto_chain_flag_eligible(Stage::Validate, Mode::Auto));

        // Exhaustiveness tripwire: this match names every variant with no
        // wildcard arm, so a new `Stage` fails to compile here rather than
        // slipping past the assertions above.
        for stage in [Stage::Plan, Stage::Code, Stage::Validate] {
            let expected = match stage {
                Stage::Code => true,
                Stage::Plan | Stage::Validate => false,
            };
            assert_eq!(auto_chain_flag_eligible(stage, Mode::Auto), expected);
        }
    }

    /// A real-shape `.planning/config.json` under `root`, committed, with the
    /// chain flag seeded either way.
    fn seed_gsd_config(root: &Path, active: bool) {
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(
            root.join(".planning/config.json"),
            format!(
                "{{\n  \"commit_docs\": true,\n  \"workflow\": {{\n    \
                 \"granularity\": \"medium\",\n    \"auto_advance\": true,\n    \
                 \"_auto_chain_active\": {active}\n  }}\n}}\n"
            ),
        )
        .unwrap();
        let git = |args: &[&str]| {
            let ok = devflow_core::test_support::git_command(root)
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?} failed");
        };
        git(&["add", ".planning/config.json"]);
        git(&["commit", "-q", "-m", "add gsd config"]);
    }

    /// D-46 (review 5, V3): the chain-flag guard an auto Code stage on the
    /// stream shape engages leaves `.planning/config.json` as it found it. Two
    /// committed shapes: a file with no `workflow._auto_chain_active` key, and
    /// one holding it `false` in 4-space indent (which `to_string_pretty` would
    /// rewrite). After the drop the D-46 dirty-tree read lists nothing and the
    /// bytes are the committed ones. Third row: an edit to another key made
    /// while the guard is engaged is kept, and the flag reads `false` (the
    /// guard restores only its own write). Control in the same test: while the
    /// guard is engaged, the same read lists the config, so it sees the write.
    #[test]
    fn an_auto_code_stage_leaves_the_gsd_config_as_it_found_it() {
        let active = auto_chain_flag_eligible(Stage::Code, Mode::Auto);
        assert!(
            active,
            "premise: an auto Code stage engages the flag `true`"
        );
        let no_key = "{\n  \"workflow\": {\n    \"auto_advance\": true\n  }\n}\n";
        let four_space_false =
            "{\n    \"workflow\": {\n        \"_auto_chain_active\": false\n    }\n}\n";
        let config_path = ".planning/config.json".to_string();
        for (row, committed, edit_while_engaged) in [
            ("no key", no_key, false),
            ("false, 4-space", four_space_false, false),
            ("no key, edited while engaged", no_key, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            init_repo(root);
            std::fs::create_dir_all(root.join(".planning")).unwrap();
            std::fs::write(root.join(&config_path), committed).unwrap();
            let git = |args: &[&str]| {
                let output = devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap();
                assert!(output.status.success(), "git {args:?}: {output:?}");
            };
            git(&["add", &config_path]);
            git(&["commit", "-q", "-m", "gsd config"]);
            assert_eq!(
                crate::pipeline_outcomes::read_tree(root),
                crate::pipeline_outcomes::TreeRead::Clean,
                "{row}: premise: the committed tree is clean"
            );

            let guard = AutoChainGuard::engage(root, active);
            assert_eq!(
                crate::pipeline_outcomes::read_tree(root),
                crate::pipeline_outcomes::TreeRead::Dirty(vec![config_path.clone()]),
                "{row}: control: the read sees the engaged guard's write"
            );
            if edit_while_engaged {
                let mut value: serde_json::Value = serde_json::from_str(
                    &std::fs::read_to_string(root.join(&config_path)).unwrap(),
                )
                .unwrap();
                value["workflow"]["auto_advance"] = serde_json::Value::Bool(false);
                std::fs::write(
                    root.join(&config_path),
                    serde_json::to_string_pretty(&value).unwrap(),
                )
                .unwrap();
            }
            drop(guard);

            let after = std::fs::read_to_string(root.join(&config_path)).unwrap();
            if edit_while_engaged {
                let value: serde_json::Value = serde_json::from_str(&after).unwrap();
                assert_eq!(
                    value["workflow"]["auto_advance"],
                    serde_json::Value::Bool(false),
                    "{row}: the edit made while engaged is kept: {after}"
                );
                assert!(
                    !gsd_config::auto_chain_active(root).unwrap(),
                    "{row}: the flag reads false after the drop: {after}"
                );
            } else {
                assert_eq!(after, committed, "{row}: the bytes are the committed ones");
                assert_eq!(
                    crate::pipeline_outcomes::read_tree(root),
                    crate::pipeline_outcomes::TreeRead::Clean,
                    "{row}: the drop leaves no dirty path"
                );
            }
        }
    }

    /// Every `auto_chain_flag_repaired` line in a project's event log
    /// (`events_named` is the module's shared reader).
    fn repair_events(root: &Path) -> Vec<serde_json::Value> {
        events_named(root, "auto_chain_flag_repaired")
    }

    /// Every `auto_chain_record_refused` line in a project's event log.
    fn record_refused_events(root: &Path) -> Vec<serde_json::Value> {
        events_named(root, "auto_chain_record_refused")
    }

    /// D-03: a genuine repair announces itself in `.devflow/events.jsonl`, and
    /// the payload names WHICH entry point found the leak — without that, a
    /// reader cannot tell a leak inherited from `develop` by a fresh worktree
    /// (`start`) from one a killed run left in its own worktree (`resume`).
    #[test]
    fn auto_chain_flag_repaired_event_names_the_entry_point_that_found_the_leak() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        seed_gsd_config(root, true);
        assert!(
            gsd_config::auto_chain_active(root).unwrap(),
            "the fixture must actually carry the leak, or this test is vacuous"
        );

        repair_leaked_auto_chain_flag(root, root, PhaseId::new(81), "resume");

        let events = repair_events(root);
        assert_eq!(events.len(), 1, "exactly one repair event: {events:?}");
        assert_eq!(events[0]["entry_point"], "resume");
        assert_eq!(events[0]["working_tree_repaired"], true);
        assert!(
            !gsd_config::auto_chain_active(root).unwrap(),
            "the repair must actually clear the flag, not merely report it"
        );
        assert!(
            record_refused_events(root).is_empty(),
            "a repair is not a refused recording commit: {:?}",
            record_refused_events(root)
        );
    }

    /// THE CONTROL. Without it, an implementation that emitted on every launch
    /// would satisfy the test above — the event would be there either way, and
    /// "emitted for the right reason" and "emits unconditionally" would be
    /// indistinguishable.
    ///
    /// D-03 is about repairs, not about launches: an ordinary clean launch must
    /// write no event at all.
    #[test]
    fn auto_chain_flag_repaired_event_is_absent_on_a_clean_launch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        seed_gsd_config(root, false);

        repair_leaked_auto_chain_flag(root, root, PhaseId::new(82), "start");

        assert!(
            repair_events(root).is_empty(),
            "a launch that found nothing to repair must write no event: {:?}",
            repair_events(root)
        );
        assert!(
            record_refused_events(root).is_empty(),
            "a launch that refused nothing must write no refusal event: {:?}",
            record_refused_events(root)
        );
    }

    /// GSD's first `false` over a committed config that lacks the key is
    /// recorded in a commit, with no repair event and no killed-run wording:
    /// nothing leaked, so nothing may read as a killed run.
    #[test]
    fn recording_gsds_false_emits_no_repair_event_and_no_killed_run_note() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let config = root.join(".planning/config.json");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(
            &config,
            "{\n  \"workflow\": {\n    \"auto_advance\": true\n  }\n}\n",
        )
        .unwrap();
        let git = |args: &[&str]| {
            let output = devflow_core::test_support::git_command(root)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?} failed");
            String::from_utf8_lossy(&output.stdout).into_owned()
        };
        git(&["add", ".planning/config.json"]);
        git(&[
            "commit",
            "-q",
            "-m",
            "add gsd config without the chain flag",
        ]);
        std::fs::write(
            &config,
            "{\n  \"workflow\": {\n    \"auto_advance\": true,\n    \
             \"_auto_chain_active\": false\n  }\n}\n",
        )
        .unwrap();

        repair_leaked_auto_chain_flag(root, root, PhaseId::new(83), "start");

        assert!(
            repair_events(root).is_empty(),
            "recording GSD's false is not a repair and must write no repair event: {:?}",
            repair_events(root)
        );
        assert_eq!(
            git(&["log", "-1", "--format=%s"]).trim_end(),
            "chore(gsd): record GSD's workflow._auto_chain_active: false",
            "the launch repair must have recorded the working copy, or the absent event is vacuous"
        );
        let outcome = gsd_config::ClearOutcome {
            recorded_gsd_false: true,
            ..Default::default()
        };
        let note = auto_chain_repair_note("start", PhaseId::new(83), &outcome)
            .expect("a recorded false must be announced");
        assert!(
            note.contains("recorded GSD's workflow._auto_chain_active: false"),
            "the note must say what was recorded: {note}"
        );
        assert!(
            !note.contains("was killed before it could clear it"),
            "the note must not name a killed run: {note}"
        );
    }

    /// #303 (54.8 D-13, D-42.4): a recording commit that git refuses, with
    /// nothing repaired, is logged as `auto_chain_record_refused` carrying the
    /// entry point and the reason, never as `auto_chain_flag_repaired`.
    ///
    /// Fixture: the one above (a committed config without the key, GSD's
    /// `false` in the working tree), plus a `pre-commit` hook that exits 1,
    /// set through `core.hooksPath` (`init_repo` points it at `/dev/null`).
    #[test]
    fn a_refused_recording_commit_is_logged_as_auto_chain_record_refused() {
        let committed = gsd_config_text(None);
        let working = gsd_config_text(Some(false));
        let dir = repo_with_gsd_config(&committed, &working);
        let root = dir.path();
        let hooks = root.join(".git/test-hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        devflow_core::test_support::write_executable(
            &hooks.join("pre-commit"),
            "#!/bin/sh\necho 'the hook says no' >&2\nexit 1\n",
        );
        git_stdout(root, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
        let head_before = git_stdout(root, &["rev-parse", "HEAD"]);

        repair_leaked_auto_chain_flag(root, root, PhaseId::new(5833), "resume");

        assert_eq!(
            git_stdout(root, &["rev-parse", "HEAD"]),
            head_before,
            "premise: the hook refused the recording commit, so HEAD did not move"
        );
        assert!(
            repair_events(root).is_empty(),
            "nothing was repaired, so no auto_chain_flag_repaired event may be written: {:?}",
            repair_events(root)
        );
        let refused = record_refused_events(root);
        assert_eq!(
            refused.len(),
            1,
            "exactly one auto_chain_record_refused event: {refused:?}"
        );
        assert_eq!(refused[0]["entry_point"], "resume");
        assert!(
            refused[0]["commit_refused"]
                .as_str()
                .is_some_and(|reason| !reason.is_empty()),
            "the event must carry the refusal's reason: {refused:?}"
        );
    }

    /// The words only the left-uncommitted note uses.
    const LEFT_UNCOMMITTED_NOTE: &str = "left .planning/config.json uncommitted";

    /// A small GSD config in GSD's own serialization, with the chain flag
    /// holding `flag`, or absent for `None`.
    fn gsd_config_text(flag: Option<bool>) -> String {
        let key = flag
            .map(|value| format!(",\n    \"_auto_chain_active\": {value}"))
            .unwrap_or_default();
        format!("{{\n  \"workflow\": {{\n    \"auto_advance\": true{key}\n  }}\n}}\n")
    }

    fn git_stdout(root: &Path, args: &[&str]) -> String {
        let output = devflow_core::test_support::git_command(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// A repository whose branch tip holds `committed` as
    /// `.planning/config.json` and whose working copy holds `working`.
    fn repo_with_gsd_config(committed: &str, working: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let config = root.join(".planning/config.json");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(&config, committed).unwrap();
        git_stdout(root, &["add", ".planning/config.json"]);
        git_stdout(root, &["commit", "-q", "-m", "add gsd config"]);
        std::fs::write(&config, working).unwrap();
        dir
    }

    /// The foreground note `start` prints for the row a repository is in, read
    /// from the real outcome of the repair.
    fn start_note_for(committed: Option<bool>, working: Option<bool>) -> Option<String> {
        let dir = repo_with_gsd_config(&gsd_config_text(committed), &gsd_config_text(working));
        let outcome = gsd_config::force_clear_auto_chain(dir.path()).unwrap();
        auto_chain_repair_note("start", PhaseId::new(85), &outcome)
    }

    /// The branch tip holds GSD's `false` and the working copy lost the key.
    /// DevFlow commits nothing (operator ruling, 2026-11-15) and writes no
    /// repair event, and both entry points say in the foreground that the file
    /// is left uncommitted and what that costs.
    #[test]
    fn a_config_change_devflow_cannot_attribute_is_left_uncommitted_and_said() {
        let dir = repo_with_gsd_config(&gsd_config_text(Some(false)), &gsd_config_text(None));
        let root = dir.path();
        let head_before = git_stdout(root, &["rev-parse", "HEAD"]);

        repair_leaked_auto_chain_flag(root, root, PhaseId::new(84), "start");

        assert_eq!(
            git_stdout(root, &["rev-parse", "HEAD"]),
            head_before,
            "the launch repair must commit nothing in this row"
        );
        assert_eq!(
            git_stdout(root, &["status", "--porcelain"]),
            " M .planning/config.json\n",
            "the file stays modified and uncommitted"
        );
        assert!(
            repair_events(root).is_empty(),
            "nothing was repaired, so no repair event may be written: {:?}",
            repair_events(root)
        );
        // The launch repair changed nothing, so asking again reads the same row.
        let outcome = gsd_config::force_clear_auto_chain(root).unwrap();
        for entry_point in ["start", "resume"] {
            let note = auto_chain_repair_note(entry_point, PhaseId::new(84), &outcome)
                .unwrap_or_else(|| {
                    panic!("{entry_point}: a file left uncommitted must be said in the foreground")
                });
            assert!(
                note.starts_with(&format!(
                    "note: devflow {entry_point} {LEFT_UNCOMMITTED_NOTE} for phase 84"
                )),
                "{entry_point}: the note must name the entry point, the file and the phase: {note}"
            );
            assert!(
                note.contains("DevFlow cannot attribute the change"),
                "{entry_point}: the note must say why nothing was committed: {note}"
            );
            assert!(
                note.contains("Validate will not record a pass until it is committed"),
                "{entry_point}: the note must say what the uncommitted file costs: {note}"
            );
            assert!(
                !note.contains("was killed before it could clear it"),
                "{entry_point}: the note must not name a killed run: {note}"
            );
        }
    }

    /// A clean launch has no config difference, so nothing is said at all.
    #[test]
    fn a_clean_launch_prints_no_left_uncommitted_note() {
        assert_eq!(start_note_for(Some(false), Some(false)), None);
    }

    /// GSD's first `false` is committed, so the note is the recording one.
    #[test]
    fn recording_gsds_false_prints_no_left_uncommitted_note() {
        let note = start_note_for(None, Some(false)).expect("premise: a recorded false is said");

        assert!(
            note.contains("recorded GSD's workflow._auto_chain_active: false"),
            "premise: this is the recording note: {note}"
        );
        assert!(
            !note.contains(LEFT_UNCOMMITTED_NOTE),
            "a recorded false leaves nothing uncommitted: {note}"
        );
    }

    /// A leak in the working copy is repaired there, so the note is the
    /// killed-run one.
    #[test]
    fn a_repaired_leak_prints_no_left_uncommitted_note() {
        let note = start_note_for(Some(false), Some(true)).expect("premise: a repair is said");

        assert!(
            note.contains("was killed before it could clear it"),
            "premise: this is the killed-run note: {note}"
        );
        assert!(
            !note.contains(LEFT_UNCOMMITTED_NOTE),
            "a repaired leak leaves nothing uncommitted: {note}"
        );
    }

    /// Poll `done` every 50 ms until it holds or `limit` passes; returns its
    /// last answer.
    fn poll_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let deadline = std::time::Instant::now() + limit;
        loop {
            if done() {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The CLI source files under `src/`, found from `CARGO_MANIFEST_DIR`.
    fn cli_source_files() -> Vec<PathBuf> {
        fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        walk(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut found,
        );
        found.sort();
        assert!(
            found
                .iter()
                .any(|path| path.ends_with("src/pipeline_launch.rs")),
            "the scan must see this file, or it scanned the wrong directory: {found:?}"
        );
        found
    }

    /// `source` with every line whose first non-blank characters are `//`
    /// dropped.
    fn code_lines(source: &str) -> impl Iterator<Item = &str> {
        source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
    }

    /// Lines of `source` (comments dropped) that register a root through the
    /// env-reading `registry::register(`. `register_in(` does not match: `_`
    /// follows `register` there.
    fn unscoped_register_calls(source: &str) -> Vec<String> {
        let needle = concat!("registry::", "register(");
        code_lines(source)
            .filter(|line| line.contains(needle))
            .map(str::to_string)
            .collect()
    }

    /// T-50-27: every root registration in the CLI goes through
    /// `register_in(cache_dir, …)`, so a test's cache dir is the only
    /// place an in-crate launch can register.
    #[test]
    fn cli_source_registers_roots_only_through_register_in() {
        let planted = concat!(
            "    let _ = devflow_core::registry::",
            "register(&root, phase);\n"
        );
        assert_eq!(
            unscoped_register_calls(planted).len(),
            1,
            "planted control: a live unscoped register call must be flagged"
        );
        let commented = concat!(
            "    // let _ = devflow_core::registry::",
            "register(&root, phase);\n"
        );
        assert!(
            unscoped_register_calls(commented).is_empty(),
            "planted control: the same call behind // must not be flagged"
        );
        let scoped = concat!(
            "    let _ = devflow_core::registry::",
            "register_in(&cache_dir, &root, phase);\n"
        );
        assert!(
            unscoped_register_calls(scoped).is_empty(),
            "register_in( must not be flagged"
        );

        let mut offenders = Vec::new();
        for path in cli_source_files() {
            let source = std::fs::read_to_string(&path).unwrap();
            for line in unscoped_register_calls(&source) {
                offenders.push(format!("{}: {}", path.display(), line.trim()));
            }
        }
        assert!(
            offenders.is_empty(),
            "CLI source must register roots only through registry::register_in: {offenders:#?}"
        );
    }

    /// The core notify runners and the variable they read, spelled through `concat!` so
    /// this file adds nothing to its own scan.
    const NOTIFY_BYPASS_IDENTIFIERS: [&str; 4] = [
        concat!("fire_gate", "_notify"),
        concat!("fire_gate", "_notify_with_fallback"),
        concat!("fire_gate", "_notify_with_fallback_cancellable"),
        concat!("GATE_NOTIFY", "_CMD_ENV"),
    ];

    /// Each whole-identifier use of [`NOTIFY_BYPASS_IDENTIFIERS`] in comment-stripped
    /// `source` before its top-level `mod tests {` line. A match is whole when the
    /// characters on both sides are not `[A-Za-z0-9_]`, so `fire_gate_notify_events`
    /// is not a use of `fire_gate_notify`.
    fn notify_bypasses(source: &str) -> Vec<&'static str> {
        let production = code_lines(source)
            .take_while(|line| *line != "mod tests {")
            .collect::<Vec<_>>()
            .join("\n");
        let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let mut found = Vec::new();
        for identifier in NOTIFY_BYPASS_IDENTIFIERS {
            for (at, _) in production.match_indices(identifier) {
                let before = production[..at].chars().next_back();
                let after = production[at + identifier.len()..].chars().next();
                if !before.is_some_and(is_ident) && !after.is_some_and(is_ident) {
                    found.push(identifier);
                }
            }
        }
        found
    }

    /// #372: CLI production code reaches the operator's notify command only through
    /// `gate_notify::fire`, which runs nothing in an unarmed process, and reads the
    /// variable only in `gate_notify.rs`.
    #[test]
    fn cli_production_code_runs_the_notify_hook_only_through_gate_notify() {
        let planted = concat!(
            "    devflow_core::gates::fire_gate",
            "_notify_with_fallback(phase, stage, context, false, None);\n"
        );
        assert_eq!(
            notify_bypasses(planted).len(),
            1,
            "planted control: a direct core notify call must be flagged"
        );
        let look_alike = concat!("    fire_gate", "_notify_events(root, phase, stage);\n");
        assert!(
            notify_bypasses(look_alike).is_empty(),
            "planted control: fire_gate_notify_events is not a core notify call"
        );

        let mut offenders = Vec::new();
        for path in cli_source_files() {
            if path.ends_with("src/gate_notify.rs") || path.ends_with("src/test_support.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            for identifier in notify_bypasses(&source) {
                offenders.push(format!("{}: {identifier}", path.display()));
            }
        }
        assert!(
            offenders.is_empty(),
            "CLI production code must run the notify hook only through gate_notify: {offenders:#?}"
        );
    }

    /// The helpers that set or clear the notify variable on a child test's `Command`,
    /// spelled through `concat!` so this file adds nothing to its own scan.
    const NOTIFY_CHILD_HELPERS: [&str; 4] = [
        concat!("notify_lines_from", "_a_child"),
        concat!("run_in_a", "_child("),
        concat!("run_with_an", "_appending_hook("),
        concat!("the_finish_notify", "_context_from_a_child("),
    ];

    /// The child tests that stay unarmed: they prove an unarmed process runs nothing.
    const UNARMED_NOTIFY_CHILD_TESTS: [&str; 2] = [
        "an_unarmed_refused_relaunch_never_runs_the_notify_command",
        "an_unarmed_staleness_refusal_never_runs_the_notify_command",
    ];

    /// Each test in comment-stripped `source` that calls one of
    /// [`NOTIFY_CHILD_HELPERS`], by name, with whether it arms. A test runs from its
    /// `#[test]` line to its function's closing `    }`, so a helper defined after it
    /// is not part of it.
    fn notify_child_tests(source: &str) -> Vec<(String, bool)> {
        let arm = concat!("gate_notify::", "arm()");
        let mut tests = Vec::new();
        let mut lines = code_lines(source);
        while let Some(line) = lines.next() {
            if line.trim() != "#[test]" {
                continue;
            }
            let body: Vec<&str> = lines.by_ref().take_while(|line| *line != "    }").collect();
            let calls_a_helper = body
                .iter()
                .any(|line| NOTIFY_CHILD_HELPERS.iter().any(|h| line.contains(h)));
            if !calls_a_helper {
                continue;
            }
            let name = body
                .iter()
                .find_map(|line| line.trim_start().strip_prefix("fn "))
                .and_then(|rest| rest.split('(').next())
                .unwrap_or("<unnamed>");
            let arms = body.iter().any(|line| line.contains(arm));
            tests.push((name.to_string(), arms));
        }
        tests
    }

    /// The tests [`notify_child_tests`] finds unarmed, less the exempt regression tests.
    fn unarmed_notify_child_tests(source: &str) -> Vec<String> {
        notify_child_tests(source)
            .into_iter()
            .filter(|(name, arms)| !arms && !UNARMED_NOTIFY_CHILD_TESTS.contains(&name.as_str()))
            .map(|(name, _)| name)
            .collect()
    }

    /// #372 (R1-C4): a child test whose parent sets or clears the notify variable arms
    /// its child branch, or a negative child would pass without reaching the logic it
    /// guards; only the two regression tests that prove an unarmed process runs
    /// nothing stay unarmed.
    #[test]
    fn every_notify_child_test_arms_its_child_branch() {
        let chunk = |name: &str, arming: &str| {
            format!(
                "    #[test]\n    fn {name}() {{\n        if !in_child_test(NAME) {{\n            \
                 {}NAME, None);\n            return;\n        }}\n{arming}        work();\n    }}\n",
                NOTIFY_CHILD_HELPERS[1]
            )
        };
        assert_eq!(
            unarmed_notify_child_tests(&chunk("a_child", "")),
            vec!["a_child".to_string()],
            "planted control: an unarmed child calling the helper must be reported"
        );
        let arming = concat!("        crate::gate_notify::", "arm();\n");
        assert!(
            unarmed_notify_child_tests(&chunk("a_child", arming)).is_empty(),
            "planted control: an armed child must not be reported"
        );
        assert!(
            unarmed_notify_child_tests(&chunk(UNARMED_NOTIFY_CHILD_TESTS[0], "")).is_empty(),
            "planted control: an exempt regression test must not be reported"
        );

        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        let mut seen = Vec::new();
        for file in [
            "pipeline_gate.rs",
            "pipeline_launch.rs",
            "pipeline_outcomes.rs",
            "staleness.rs",
        ] {
            let source = std::fs::read_to_string(src.join(file)).unwrap();
            seen.extend(
                notify_child_tests(&source)
                    .into_iter()
                    .map(|(name, _)| name),
            );
            for name in unarmed_notify_child_tests(&source) {
                offenders.push(format!("{file}: {name}"));
            }
        }
        // The live scan must reach the real child tests: both exempt tests (one in
        // pipeline_outcomes.rs, one in staleness.rs) and the 18 armed callers counted
        // when this scan was written.
        for exempt in UNARMED_NOTIFY_CHILD_TESTS {
            assert!(
                seen.iter().any(|name| name == exempt),
                "{exempt} not seen: {seen:?}"
            );
        }
        assert!(
            seen.len() >= 20,
            "too few notify child tests seen: {seen:?}"
        );
        assert!(
            offenders.is_empty(),
            "every notify child test arms its child branch: {offenders:#?}"
        );
    }

    /// The `set_var`/`remove_var` calls this crate may hold: none. 54.5 (#286)
    /// moved the last ones onto child Commands and deleted the former env
    /// lock; `tests/test_home_isolation.rs` guards both crates.
    const GUARDED_ENV_MUTATION_CEILING: usize = 0;

    /// The process-env mutators, spelled through `concat!` so this file adds
    /// nothing to its own scan.
    const ENV_MUTATORS: [&str; 2] = [concat!("env::", "set_var"), concat!("env::", "remove_var")];

    /// The variables 50-10's cache isolation and harness-entry selection must
    /// reach a child only through `run_test_in_child`'s `extra_env`.
    const HERMETIC_ENV_LITERALS: [&str; 6] = [
        concat!("\"DEVFLOW_", "CACHE_DIR\""),
        concat!("\"HO", "ME\""),
        concat!("\"XDG_", "CACHE_HOME\""),
        concat!("\"XDG_", "CONFIG_HOME\""),
        concat!("\"DEVFLOW_", "MONITOR_ARGV\""),
        concat!("\"DEVFLOW_", "TEST_MONITOR_FULL\""),
    ];

    /// `source` with `//` lines dropped and the rest joined, so a call split
    /// across lines still reads as one.
    fn joined_code(source: &str) -> String {
        code_lines(source).collect::<Vec<_>>().join("\n")
    }

    /// Calls in comment-stripped `source` that mutate one of
    /// [`HERMETIC_ENV_LITERALS`]: a mutator, `(`, optional whitespace, then
    /// the variable's string literal.
    fn hermetic_env_mutations(source: &str) -> Vec<String> {
        let code = joined_code(source);
        let mut found = Vec::new();
        for mutator in ENV_MUTATORS {
            let call = format!("{mutator}(");
            for (at, _) in code.match_indices(&call) {
                let argument = code[at + call.len()..].trim_start();
                if let Some(literal) = HERMETIC_ENV_LITERALS
                    .iter()
                    .find(|literal| argument.starts_with(**literal))
                {
                    found.push(format!("{mutator}({literal}"));
                }
            }
        }
        found
    }

    /// Every `set_var`/`remove_var` in comment-stripped `source`.
    fn env_mutation_count(source: &str) -> usize {
        let code = joined_code(source);
        ENV_MUTATORS
            .iter()
            .map(|mutator| code.matches(mutator).count())
            .sum()
    }

    /// 50-10 Task 2: the hermetic variables reach a child test process only
    /// through `extra_env`, never through a process-global mutation, and the
    /// crate holds no other process-env mutation (54.5 #286).
    #[test]
    fn cli_source_sets_no_hermetic_env_var_and_adds_no_process_env_mutation() {
        let split_call = concat!(
            "        std::env::set",
            "_var(\n",
            "            \"DEVFLOW_",
            "CACHE_DIR\", dir);\n"
        );
        assert_eq!(
            hermetic_env_mutations(split_call).len(),
            1,
            "planted control: a two-line mutation of the cache variable must be flagged"
        );
        let other_var = concat!(
            "        std::env::set",
            "_var(\n",
            "            \"DEVFLOW_",
            "OTHER\", dir);\n"
        );
        assert!(
            hermetic_env_mutations(other_var).is_empty(),
            "planted control: a mutation of an unrelated variable must not be flagged"
        );
        let three_calls = concat!(
            "    std::env::set",
            "_var(\"A\", \"1\");\n",
            "    std::env::remove",
            "_var(\"A\");\n",
            "    // std::env::set",
            "_var(\"A\", \"2\");\n"
        );
        assert_eq!(
            env_mutation_count(three_calls),
            2,
            "planted control: one set, one remove and one commented-out set count 2"
        );

        let mut hermetic = Vec::new();
        let mut total = 0;
        for path in cli_source_files() {
            let source = std::fs::read_to_string(&path).unwrap();
            for call in hermetic_env_mutations(&source) {
                hermetic.push(format!("{}: {call}", path.display()));
            }
            total += env_mutation_count(&source);
        }
        assert!(
            hermetic.is_empty(),
            "the hermetic variables must reach a child only through extra_env: {hermetic:#?}"
        );
        assert_eq!(
            total, GUARDED_ENV_MUTATION_CEILING,
            "CLI source holds {total} set_var/remove_var calls; it must hold none \
             (54.5 #286): set the variable on the child Command"
        );
    }
    /// 20c (review: Codex MEDIUM — resume semantics): a phase halted by
    /// `--until <stage>` has `stopped`/`stop_reason`/`stop_until` persisted.
    /// `resume` must clear all three BEFORE relaunching — otherwise
    /// `transition()`'s `stop_until == Some(from)` check would immediately
    /// re-stop the phase the next time it advances, and the phase would
    /// stay marked `stopped` forever despite the operator's explicit
    /// resume. Asserts on the persisted state (not just `resume`'s exit
    /// code), since `transition()` saves state before `launch_stage` runs.
    ///
    /// The run's agent is Codex, a capture-shape agent, persisted because
    /// `resume()` loads its own `State` from disk: the subject is resume's
    /// stop-marker semantics, not which launch path the relaunch takes. The
    /// mode is supervise because auto mode refuses Codex at Plan, the first
    /// stage (D-07's unattended check and the CONTEXT.md check).
    #[test]
    fn resume_clears_stop_marker_and_advances_past_stop_point() {
        const NAME: &str =
            "pipeline_launch::tests::resume_clears_stop_marker_and_advances_past_stop_point";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(66);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Plan;
        state.stop_until = Some(Stage::Plan);
        state.stopped = true;
        state.stop_reason = Some("stopped after plan completed (--until plan)".to_string());
        workflow::save_state(&state).unwrap();

        let result = resume(root, phase, None);

        let _runners = crate::service::double::LaunchedRunners;

        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert!(
            !reloaded.stopped,
            "resume must clear stopped so the phase is no longer marked halted"
        );
        assert_eq!(
            reloaded.stop_reason, None,
            "resume must clear stop_reason alongside stopped"
        );
        assert_eq!(
            reloaded.stop_until, None,
            "resume must clear stop_until so the phase does not immediately re-stop \
             the next time it advances past Plan"
        );
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "resume launched the runner unit"
        );
    }

    /// A run at Plan, stopped with `stop_until = Some(Plan)` and `stop_reason`, saved
    /// for `resume` to load, with a Plan capture beside it for the resume to archive.
    fn save_stopped_in_plan(root: &Path, phase: PhaseId, agent: AgentKind, stop_reason: &str) {
        let mut state = State::new(phase, agent, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Plan;
        state.stop_until = Some(Stage::Plan);
        state.stopped = true;
        state.stop_reason = Some(stop_reason.to_string());
        workflow::save_state(&state).unwrap();
        std::fs::write(agent_result::stdout_path(root, phase), "plan output\n").unwrap();
        std::fs::write(agent_result::exit_code_path(root, phase), "0\n").unwrap();
    }

    include!("../tests/fixtures/review_resume.rs");

    /// The runner's first step on the reloaded state, with the launches it made.
    fn first_step_after_resume(root: &Path, phase: PhaseId) -> (State, Vec<(Stage, AgentKind)>) {
        let mut reloaded = workflow::load_state(root, phase).unwrap();
        LAUNCH_PROBE.set(Some(Vec::new()));
        let first = runner_first_step(&mut reloaded);
        let probe = LAUNCH_PROBE.take().expect("the probe was set");
        let launch = match first {
            Ok(Some(launch)) => launch,
            Ok(None) => panic!("the runner's first step resolved no launch: {probe:?}"),
            Err(err) => panic!("the runner's first step refused the launch: {err}"),
        };
        (launch.state, probe)
    }

    /// 999.251 (D-02): the dogfood procedure runs a `--reviews` replan between an
    /// `--until plan` halt and `resume`, so the resume launches Code, the stage after
    /// the one the cap halted, with the Plan capture archived as Plan's.
    #[test]
    fn resume_after_an_until_plan_halt_launches_code() {
        const NAME: &str = "pipeline_launch::tests::resume_after_an_until_plan_halt_launches_code";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(97);
        save_stopped_in_plan(
            root,
            phase,
            AgentKind::Codex,
            &crate::pipeline_gate::until_halt_reason(Stage::Plan),
        );

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        let mut probed = reloaded.clone();
        LAUNCH_PROBE.set(Some(Vec::new()));
        let first = runner_first_step(&mut probed);
        let probe = LAUNCH_PROBE.take().expect("the probe was set");
        assert_eq!(
            probe,
            vec![(Stage::Code, AgentKind::Codex)],
            "resume after an `--until plan` halt launches Code, not Plan: {probe:?}"
        );
        let launch = match first {
            Ok(Some(launch)) => launch,
            Ok(None) => panic!("the runner's first step resolved no Code launch"),
            Err(err) => panic!("the runner's first step refused the Code launch: {err}"),
        };
        assert_eq!(launch.state.stage, Stage::Code);
        assert_eq!(launch.state.agent, AgentKind::Codex);
        assert_eq!(reloaded.stage, Stage::Code, "the saved state reads Code");
        let transition = events_named(root, "transition")
            .pop()
            .expect("resume recorded a transition");
        assert_eq!(transition["from"], "plan");
        assert_eq!(transition["to"], "code");
        let archived = events_named(root, "capture_archived");
        let [archived] = archived.as_slice() else {
            panic!("resume archived one capture: {archived:?}");
        };
        let stage = &archived["stage"];
        assert_eq!(stage, "plan", "the Plan capture was archived as {stage}");
        assert_eq!(archived["to_stage"], "code");
    }

    /// Control for 999.251: an operator's `devflow stop` during the capped Plan leaves
    /// `stop_until = Some(Plan)` too, and its resume reruns Plan, which never finished.
    #[test]
    fn resume_after_an_operator_stop_in_plan_reruns_plan() {
        const NAME: &str =
            "pipeline_launch::tests::resume_after_an_operator_stop_in_plan_reruns_plan";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(98);
        save_stopped_in_plan(root, phase, AgentKind::Codex, "stopped via `devflow stop`");

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let (launched, probe) = first_step_after_resume(root, phase);
        assert_eq!(
            probe,
            vec![(Stage::Plan, AgentKind::Codex)],
            "an operator stop in Plan relaunches Plan: {probe:?}"
        );
        assert_eq!(launched.stage, Stage::Plan);
        assert_eq!(
            workflow::load_state(root, phase).unwrap().stage,
            Stage::Plan
        );
        assert!(
            events_named(root, "transition").is_empty(),
            "an operator stop records no transition"
        );
    }

    /// Write `{padded}-REVIEWS.md` into a phase directory of `root`'s checkout.
    fn write_reviews_file(root: &Path, phase: PhaseId) {
        let padded = phase.padded();
        let dir = root.join(format!(".planning/phases/{padded}-x"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{padded}-REVIEWS.md")), "# reviews\n").unwrap();
    }

    /// A Plan or Code state of `phase` stopped with `stop_until = Some(stage)` and `reason`.
    fn stopped_state(phase: PhaseId, stage: Stage, reason: &str) -> State {
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, PathBuf::new());
        state.stage = stage;
        state.stop_until = Some(stage);
        state.stopped = true;
        state.stop_reason = Some(reason.to_string());
        state
    }

    /// Restrictive verbs: an operator stop during the capped Plan is not a halt after
    /// Plan, so `resume --reviews` refuses it, naming why and the plain resume.
    #[test]
    fn reviews_resume_refuses_an_operator_stop_in_plan() {
        let phase = PhaseId::new(5276);
        let state = stopped_state(phase, Stage::Plan, "stopped via `devflow stop`");
        let refusal = reviews_resume_refusal(&state);
        assert!(
            refusal
                .as_deref()
                .is_some_and(|text| text.contains("halted after Plan")
                    && text.contains(&format!("devflow resume --phase {phase}"))),
            "resume --reviews accepted a Plan the operator stopped: {refusal:?}"
        );
    }

    /// Restrictive verbs: an `--until code` halt is a fired cap, but after Code, so
    /// `resume --reviews` refuses it.
    #[test]
    fn reviews_resume_refuses_an_until_code_halt() {
        let state = stopped_state(
            PhaseId::new(5277),
            Stage::Code,
            &crate::pipeline_gate::until_halt_reason(Stage::Code),
        );
        let refusal = reviews_resume_refusal(&state);
        assert!(
            refusal.is_some(),
            "resume --reviews accepted a halt after Code: {refusal:?}"
        );
    }

    /// D-04: `resume --reviews` on an `--until plan` halt whose checkout has no
    /// REVIEWS.md is refused, naming the expected path, and writes no state.
    #[test]
    fn resume_with_reviews_without_a_reviews_file_is_refused() {
        const NAME: &str =
            "pipeline_launch::tests::resume_with_reviews_without_a_reviews_file_is_refused";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5275);
        save_stopped_in_plan(
            root,
            phase,
            AgentKind::Codex,
            &crate::pipeline_gate::until_halt_reason(Stage::Plan),
        );
        let padded = phase.padded();
        std::fs::create_dir_all(root.join(format!(".planning/phases/{padded}-x"))).unwrap();
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let result = resume_with_fallback(root, phase, None, vec![], true, false);
        let _runners = crate::service::double::LaunchedRunners;
        let err = result.err().map(|err| err.to_string()).unwrap_or_default();
        assert!(
            err.contains(&format!(".planning/phases/{padded}-*/{padded}-REVIEWS.md"))
                && err.contains(&root.display().to_string()),
            "resume --reviews without a REVIEWS.md was not refused naming the path: {err}"
        );
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "a refused resume --reviews changed the state: {err}"
        );
    }

    /// D-04 (F02): `resume --reviews` in a run checkout with two `NN-*` phase directories
    /// is refused naming both, not as a missing REVIEWS.md, and writes no state.
    #[test]
    fn resume_with_reviews_and_two_phase_directories_is_refused_naming_both() {
        const NAME: &str = "pipeline_launch::tests::resume_with_reviews_and_two_phase_directories_is_refused_naming_both";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5396);
        save_stopped_in_plan(
            root,
            phase,
            AgentKind::Codex,
            &crate::pipeline_gate::until_halt_reason(Stage::Plan),
        );
        let padded = phase.padded();
        for slug in ["a", "b"] {
            let phase_dir = root.join(format!(".planning/phases/{padded}-{slug}"));
            std::fs::create_dir_all(&phase_dir).unwrap();
            std::fs::write(
                phase_dir.join(format!("{padded}-REVIEWS.md")),
                "# reviews\n",
            )
            .unwrap();
        }
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let result = resume_with_fallback(root, phase, None, vec![], true, false);
        let _runners = crate::service::double::LaunchedRunners;
        let err = result.err().map(|err| err.to_string()).unwrap_or_default();
        assert!(
            err.contains(&format!("{padded}-a")) && err.contains(&format!("{padded}-b")),
            "resume --reviews with two phase directories did not name both: {err}"
        );
        assert!(
            !err.contains("it is not there"),
            "two phase directories read as a missing REVIEWS.md: {err}"
        );
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "a refused resume --reviews changed the state: {err}"
        );
    }

    /// Review item 8: a `resume --reviews` whose launch fails puts the `--until plan`
    /// halt back, so the run stays retryable by `resume --reviews` and a plain `resume`.
    #[test]
    fn a_failed_resume_with_reviews_launch_stays_retryable() {
        const NAME: &str =
            "pipeline_launch::tests::a_failed_resume_with_reviews_launch_stays_retryable";
        if run_resume_timeout_child(NAME).is_some() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5278);
        save_stopped_in_plan(
            root,
            phase,
            AgentKind::Codex,
            &crate::pipeline_gate::until_halt_reason(Stage::Plan),
        );
        write_reviews_file(root, phase);
        crate::service::double::set_launch_end(crate::service::double::LaunchEnd::Failed);
        let error = resume_with_fallback(root, phase, None, vec![], true, false)
            .expect_err("a failed launch fails")
            .to_string();
        assert!(
            error.contains("systemd-run could not start unit"),
            "{error}"
        );
        let state = workflow::load_state(root, phase).unwrap();
        assert!(
            crate::pipeline_gate::until_cap_fired(&state)
                && !state.reviews_pass
                && reviews_resume_refusal(&state).is_none(),
            "a failed resume --reviews launch left the run unretryable: {state:?}"
        );

        crate::service::double::set_launch_end(crate::service::double::LaunchEnd::Started);
        let retry = resume_with_fallback(root, phase, None, vec![], true, false);
        let _runners = crate::service::double::LaunchedRunners;
        retry.expect("the retried resume --reviews launches");
    }

    /// #338 WR-01: a timed-out `resume --reviews` whose runner ran, wrote the state and
    /// died keeps that state and its reviews pass, so a plain `resume` reruns the
    /// reviews Plan instead of reading a finished `--until plan` halt and advancing.
    #[test]
    fn a_timed_out_resume_with_reviews_whose_runner_changed_the_state_keeps_the_reviews_pass() {
        const NAME: &str = "pipeline_launch::tests::a_timed_out_resume_with_reviews_whose_runner_changed_the_state_keeps_the_reviews_pass";
        const RUNNER_SESSION: &str = "runner-session-5394";
        if run_resume_timeout_child(NAME).is_some() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5394);
        save_stopped_in_plan(
            root,
            phase,
            AgentKind::Codex,
            &crate::pipeline_gate::until_halt_reason(Stage::Plan),
        );
        write_reviews_file(root, phase);
        crate::service::double::set_launch_end(crate::service::double::LaunchEnd::TimedOutLeaving(
            Ok("inactive"),
        ));
        let runner_root = root.to_path_buf();
        crate::service::double::run_during_launch(move || {
            workflow::update_state(&runner_root, phase, |state| {
                state.session_id = Some(RUNNER_SESSION.to_string());
                Ok::<_, workflow::WorkflowError>(())
            })
            .expect("the stand-in runner writes the state");
        });

        let result = resume_with_fallback(root, phase, None, vec![], true, false);
        let _runners = crate::service::double::LaunchedRunners;
        let error = result
            .expect_err("a timed-out resume with no live runner fails")
            .to_string();

        let state = workflow::load_state(root, phase).unwrap();
        assert!(
            !crate::pipeline_gate::until_cap_fired(&state)
                && state.reviews_pass
                && state.stopped
                && state
                    .stop_reason
                    .as_deref()
                    .is_some_and(|reason| reason.starts_with("resume launch failed")),
            "a timed-out resume --reviews whose runner changed the state faked the --until plan halt: {state:?}"
        );
        assert!(
            state.session_id.as_deref() == Some(RUNNER_SESSION),
            "the failed resume overwrote what its runner wrote: {state:?}"
        );
        let unsaid = "the failed resume did not say it kept the changed state";
        assert!(error.contains("so it was kept"), "{unsaid}: {error}");
        assert!(error.contains("devflow status"), "{unsaid}: {error}");
        assert!(
            error.contains("devflow discard --phase 5394"),
            "{unsaid}: {error}"
        );
    }

    /// D-11 (F05): a timed-out resume whose runner ran, recorded its own stop and exited
    /// keeps that stop, and the error names it rather than saying the run was not launched.
    #[test]
    fn a_timed_out_resume_whose_runner_recorded_its_stop_names_that_stop() {
        const NAME: &str = "pipeline_launch::tests::a_timed_out_resume_whose_runner_recorded_its_stop_names_that_stop";
        const RUNNER_STOP: &str = "runner stop reason";
        if run_resume_timeout_child(NAME).is_some() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5395);
        save_stopped_in_plan(root, phase, AgentKind::Codex, "stopped via `devflow stop`");
        crate::service::double::set_launch_end(crate::service::double::LaunchEnd::TimedOutLeaving(
            Ok("inactive"),
        ));
        let runner_root = root.to_path_buf();
        crate::service::double::run_during_launch(move || {
            workflow::update_state(&runner_root, phase, |state| {
                state.stopped = true;
                state.stop_reason = Some(RUNNER_STOP.to_string());
                Ok::<_, workflow::WorkflowError>(())
            })
            .expect("the stand-in runner records its own stop");
        });

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        let error = result
            .expect_err("a timed-out resume with no live runner fails")
            .to_string();
        let state = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            state.stop_reason.as_deref(),
            Some(RUNNER_STOP),
            "the failed resume overwrote the stop its runner recorded"
        );
        assert!(
            error.contains(RUNNER_STOP) && !error.contains("was not launched"),
            "the error did not name the runner's own stop: {error}"
        );
    }

    /// D-04 (#250), the resume clause: `resume --reviews` on a run its `--until plan`
    /// cap halted reruns Plan as a reviews pass instead of advancing, and keeps the cap,
    /// so the reviews Plan halts again.
    #[test]
    fn resume_with_reviews_after_an_until_plan_halt_reruns_plan_as_a_reviews_pass() {
        const NAME: &str = "pipeline_launch::tests::resume_with_reviews_after_an_until_plan_halt_reruns_plan_as_a_reviews_pass";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5274);
        save_stopped_in_plan(
            root,
            phase,
            AgentKind::Codex,
            &crate::pipeline_gate::until_halt_reason(Stage::Plan),
        );
        write_reviews_file(root, phase);
        let saved = workflow::load_state(root, phase).unwrap();

        let result = resume_with_fallback(root, phase, None, vec![], true, false);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        let mut probed = reloaded.clone();
        LAUNCH_PROBE.set(Some(Vec::new()));
        let first = runner_first_step(&mut probed);
        let probe = LAUNCH_PROBE.take().expect("the probe was set");
        assert_eq!(
            probe,
            vec![(Stage::Plan, AgentKind::Codex)],
            "resume --reviews after an --until plan halt launched {probe:?}, not a reviews Plan"
        );
        match first {
            Ok(Some(launch)) => assert_eq!(launch.state.stage, Stage::Plan),
            Ok(None) => panic!("the runner's first step resolved no Plan launch"),
            Err(err) => panic!("the runner's first step refused the Plan launch: {err}"),
        }
        assert!(
            reloaded.reviews_pass,
            "resume --reviews set no reviews pass"
        );
        assert_eq!(
            reloaded.stop_until,
            Some(Stage::Plan),
            "the cap was dropped"
        );
        assert_eq!(reloaded.until_halt_target, saved.until_halt_target);
        assert!(!reloaded.stopped, "the resumed run still reads stopped");
        let prompt =
            default_stage_prompt(&reloaded, agents::driver_for(AgentKind::Claude).as_ref());
        assert!(
            prompt.contains(&format!("/gsd-plan-phase {phase} --reviews")),
            "the resumed Plan does not render the reviews pass: {prompt}"
        );
    }

    /// #281 (D-09): a Plan gate answered "validate again" under `--until plan` moves
    /// Plan->Validate, which the cap halts; the resume launches the Validate that move
    /// asked for, not Code, and spends the recorded target.
    #[test]
    fn resume_after_an_until_plan_halt_reached_through_validate_again_launches_validate() {
        const NAME: &str = "pipeline_launch::tests::resume_after_an_until_plan_halt_reached_through_validate_again_launches_validate";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5380);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Plan;
        state.stop_until = Some(Stage::Plan);
        workflow::save_state(&state).unwrap();
        std::fs::write(agent_result::stdout_path(root, phase), "plan output\n").unwrap();
        std::fs::write(agent_result::exit_code_path(root, phase), "0\n").unwrap();
        // The move `Step::ValidateAgain` makes at a Plan gate.
        let halted = crate::pipeline_gate::transition(root, &mut state, Stage::Validate);
        assert!(
            matches!(halted, Ok(None)),
            "the cap halted the move to Validate"
        );

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let (launched, probe) = first_step_after_resume(root, phase);
        assert_eq!(
            probe,
            vec![(Stage::Validate, AgentKind::Codex)],
            "resume after a validate-again --until halt launched {probe:?}, not Validate"
        );
        assert_eq!(launched.stage, Stage::Validate);
        assert_eq!(
            workflow::load_state(root, phase).unwrap().until_halt_target,
            None,
            "the resume spent the halt target"
        );
    }

    /// Every event in the run's event log, in order.
    fn all_events(root: &Path) -> Vec<serde_json::Value> {
        std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .collect()
    }

    /// Position of the first event named `name` whose payload satisfies `matches`.
    fn position_of(
        events: &[serde_json::Value],
        name: &str,
        matches: impl Fn(&serde_json::Value) -> bool,
    ) -> Option<usize> {
        events
            .iter()
            .position(|event| event["event"].as_str() == Some(name) && matches(event))
    }

    /// A Codex Supervise run at `from` with `stop_until`, its capture written, halted at
    /// the boundary to `to` by a pause committed through the state file (and by the cap
    /// too when it is due there), as the runner's `transition` halts it.
    fn halt_at_boundary_after_a_pause(
        root: &Path,
        phase: PhaseId,
        from: Stage,
        to: Stage,
        stop_until: Option<Stage>,
    ) {
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = from;
        state.stop_until = stop_until;
        workflow::save_state(&state).unwrap();
        std::fs::write(agent_result::stdout_path(root, phase), "stage output\n").unwrap();
        std::fs::write(agent_result::exit_code_path(root, phase), "0\n").unwrap();
        workflow::update_state(root, phase, |s| {
            s.pause_requested = true;
            Ok::<_, workflow::WorkflowError>(())
        })
        .unwrap();
        let halted = crate::pipeline_gate::transition(root, &mut state, to);
        assert!(
            matches!(halted, Ok(None)),
            "the boundary from {from} to {to} halted the run"
        );
    }

    /// #342 (54.1 D-09): a run a pause halted after Plan resumes at Code, never Plan
    /// again, and the advance is recorded after the paused run end.
    #[test]
    fn resume_after_a_pause_launches_the_next_stage() {
        const NAME: &str = "pipeline_launch::tests::resume_after_a_pause_launches_the_next_stage";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5410);
        halt_at_boundary_after_a_pause(root, phase, Stage::Plan, Stage::Code, None);
        assert!(crate::pipeline_gate::pause_fired(
            &workflow::load_state(root, phase).unwrap()
        ));

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let (_, probe) = first_step_after_resume(root, phase);
        assert_eq!(
            probe,
            vec![(Stage::Code, AgentKind::Codex)],
            "resume after a pause after Plan launched {probe:?}, not Code"
        );
        let saved = workflow::load_state(root, phase).unwrap();
        assert!(!saved.stopped, "the resumed run is not stopped");
        assert_eq!(saved.stop_reason, None);
        assert_eq!(saved.until_halt_target, None, "the resume spent the target");
        assert!(
            !saved.pause_requested,
            "no pause is pending after the resume"
        );
        let cleared = resume_pause_clears(root);
        assert!(
            cleared.is_empty(),
            "the pause halt left no request to clear: {cleared:?}"
        );
        let events = all_events(root);
        let paused = position_of(&events, "workflow_finished", |e| e["reason"] == "paused")
            .expect("the pause halt recorded its run end");
        let advanced = position_of(&events, "transition", |e| {
            e["from"] == "plan" && e["to"] == "code"
        })
        .expect("the resume recorded the plan->code transition");
        assert!(
            paused < advanced,
            "the transition at {advanced} came before the paused run end at {paused}"
        );
    }

    /// #342 (operator OQ1): auto mode's pause at the loop-back to Code leaves the stage
    /// at Code with the fix pass kept, and the halt records Code, the stage it already
    /// entered, as its target. Its resume, after the run's lock holders are gone,
    /// advances nowhere: it relaunches Code with that fix, never Validate, records no
    /// `transition`, and archives the halted capture as Validate's.
    #[test]
    fn resume_after_a_loop_back_pause_relaunches_code_with_its_fix() {
        const NAME: &str =
            "pipeline_launch::tests::resume_after_a_loop_back_pause_relaunches_code_with_its_fix";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5411);
        let report = prompt::ReverifyReport {
            status: "stale".to_string(),
            route: "execute-phase".to_string(),
            next_action: None,
        };
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.code_fix = Some(prompt::FixType::StaleReverify);
        state.code_fix_report = Some(report.clone());
        state.stopped = true;
        state.stop_reason = Some(crate::pipeline_gate::pause_halt_reason(Stage::Validate));
        state.until_halt_target = Some(Stage::Code);
        workflow::save_state(&state).unwrap();
        std::fs::write(agent_result::stdout_path(root, phase), "validate output\n").unwrap();
        std::fs::write(agent_result::exit_code_path(root, phase), "0\n").unwrap();
        let runner_lock = devflow_core::liveness::claim_runner_lock(root, phase).unwrap();
        let holder = devflow_core::liveness::claim_phase_holder(root, phase).unwrap();
        for path in [
            devflow_core::liveness::runner_lock_path(root, phase),
            devflow_core::liveness::phase_holder_path(root, phase),
        ] {
            assert_eq!(
                devflow_core::liveness::probe(&path).unwrap(),
                devflow_core::liveness::Held::Live,
                "{} is held before its holder goes",
                path.display()
            );
        }
        drop(runner_lock);
        drop(holder);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let (launched, probe) = first_step_after_resume(root, phase);
        assert_eq!(
            probe,
            vec![(Stage::Code, AgentKind::Codex)],
            "resume after the loop-back pause launched {probe:?}, not Code"
        );
        assert_eq!(launched.code_fix, Some(prompt::FixType::StaleReverify));
        assert_eq!(launched.code_fix_report, Some(report));
        let archived = events_named(root, "capture_archived");
        let [archived] = archived.as_slice() else {
            panic!("resume archived one capture: {archived:?}");
        };
        let stage = &archived["stage"];
        assert_eq!(
            stage, "validate",
            "Validate's capture was archived as {stage}"
        );
        assert_eq!(archived["to_stage"], "code");
        let transitions = events_named(root, "transition");
        assert!(
            transitions.is_empty(),
            "the loop-back resume recorded a transition: {transitions:?}"
        );
    }

    /// #342 (operator OQ1): a pause halts the gap-closure move from Validate to Plan,
    /// which an `--until` cap never does. Its resume launches Plan once as a gap-closure
    /// pass and archives the halted capture as Validate's.
    #[test]
    fn resume_after_a_gap_closure_pause_launches_the_gap_closure_plan() {
        const NAME: &str = "pipeline_launch::tests::resume_after_a_gap_closure_pause_launches_the_gap_closure_plan";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5412);
        halt_at_boundary_after_a_pause(root, phase, Stage::Validate, Stage::Plan, None);
        let halted = workflow::load_state(root, phase).unwrap();
        assert!(crate::pipeline_gate::pause_fired(&halted));
        assert_eq!(halted.until_halt_target, Some(Stage::Plan));
        assert!(!halted.gap_closure_pass, "the halt did not enter Plan");

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let (launched, probe) = first_step_after_resume(root, phase);
        assert_eq!(
            probe,
            vec![(Stage::Plan, AgentKind::Codex)],
            "resume after the gap-closure pause launched {probe:?}, not Plan"
        );
        assert!(launched.gap_closure_pass, "Plan launched as a plain pass");
        let saved = workflow::load_state(root, phase).unwrap();
        assert_eq!(saved.stage, Stage::Plan);
        assert!(saved.gap_closure_pass);
        assert!(!saved.stopped);
        assert_eq!(saved.until_halt_target, None);
        let archived = events_named(root, "capture_archived");
        let [archived] = archived.as_slice() else {
            panic!("resume archived one capture: {archived:?}");
        };
        let stage = &archived["stage"];
        assert_eq!(
            stage, "validate",
            "Validate's capture was archived as {stage}"
        );
        assert_eq!(archived["to_stage"], "plan");
        let events = all_events(root);
        let paused = position_of(&events, "workflow_finished", |e| e["reason"] == "paused")
            .expect("the pause halt recorded its run end");
        let advanced = position_of(&events, "transition", |e| {
            e["from"] == "validate" && e["to"] == "plan"
        })
        .expect("the resume recorded the validate->plan transition");
        assert!(
            paused < advanced,
            "the transition at {advanced} came before the paused run end at {paused}"
        );
    }

    /// The `pause_cleared` events whose reason is `resume`.
    fn resume_pause_clears(root: &Path) -> Vec<serde_json::Value> {
        events_named(root, "pause_cleared")
            .into_iter()
            .filter(|event| event["reason"] == "resume")
            .collect()
    }

    /// #342 (54.1 D-02): a pause that halted after Plan, before the `--until code` cap's
    /// stage ran, keeps the cap through the resume, so the run still halts after Code.
    #[test]
    fn resume_after_a_pause_keeps_the_until_cap() {
        const NAME: &str = "pipeline_launch::tests::resume_after_a_pause_keeps_the_until_cap";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5413);
        halt_at_boundary_after_a_pause(root, phase, Stage::Plan, Stage::Code, Some(Stage::Code));
        assert!(crate::pipeline_gate::pause_fired(
            &workflow::load_state(root, phase).unwrap()
        ));

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let (_, probe) = first_step_after_resume(root, phase);
        assert_eq!(probe, vec![(Stage::Code, AgentKind::Codex)]);
        let stop_until = workflow::load_state(root, phase).unwrap().stop_until;
        assert_eq!(
            stop_until,
            Some(Stage::Code),
            "the resume of a pause halt removed the --until code cap"
        );
    }

    /// #342 (54.1 D-09): a pause request a run left pending when it was stopped
    /// mid-stage is cleared by the resume, which reruns the stopped stage and records
    /// the clear.
    #[test]
    fn resume_clears_a_pause_left_pending_by_a_stopped_run() {
        const NAME: &str =
            "pipeline_launch::tests::resume_clears_a_pause_left_pending_by_a_stopped_run";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5414);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.stopped = true;
        state.stop_reason = Some("operator stop".to_string());
        state.pause_requested = true;
        workflow::save_state(&state).unwrap();
        std::fs::write(agent_result::stdout_path(root, phase), "code output\n").unwrap();
        std::fs::write(agent_result::exit_code_path(root, phase), "0\n").unwrap();

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let (_, probe) = first_step_after_resume(root, phase);
        assert_eq!(probe, vec![(Stage::Code, AgentKind::Codex)]);
        assert!(
            !workflow::load_state(root, phase).unwrap().pause_requested,
            "the resume left the pending pause set"
        );
        let cleared = events_named(root, "pause_cleared");
        let [cleared] = cleared.as_slice() else {
            panic!("the resume recorded one pause_cleared: {cleared:?}");
        };
        assert_eq!(cleared["stage"], "code");
        assert_eq!(cleared["reason"], "resume");
    }

    /// #342 (operator decision 2026-11-30): a pause and the `--until code` cap due at
    /// the same boundary halt as the cap, so the resume launches Validate and spends the
    /// cap. The opposite case is `resume_after_a_pause_keeps_the_until_cap`.
    #[test]
    fn resume_after_a_pause_and_cap_tie_at_code_spends_the_cap() {
        const NAME: &str =
            "pipeline_launch::tests::resume_after_a_pause_and_cap_tie_at_code_spends_the_cap";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5415);
        halt_at_boundary_after_a_pause(
            root,
            phase,
            Stage::Code,
            Stage::Validate,
            Some(Stage::Code),
        );
        assert!(crate::pipeline_gate::until_cap_fired(
            &workflow::load_state(root, phase).unwrap()
        ));

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let (_, probe) = first_step_after_resume(root, phase);
        assert_eq!(probe, vec![(Stage::Validate, AgentKind::Codex)]);
        let stop_until = workflow::load_state(root, phase).unwrap().stop_until;
        assert_eq!(stop_until, None, "the resume kept the cap that fired");
        let cleared = resume_pause_clears(root);
        assert!(
            cleared.is_empty(),
            "the cap halt had already cleared the pause: {cleared:?}"
        );
    }

    /// #342 (54.1 D-10, criterion 3): a paused run whose runner lock and phase holder
    /// were held and then released, their holders gone as after a reboot, is not live,
    /// and its resume launches the next stage. The holders are this process's claims,
    /// dropped before the resume; no real reboot is exercised.
    #[test]
    fn a_paused_run_whose_lock_holders_exited_resumes_at_the_next_stage() {
        const NAME: &str = "pipeline_launch::tests::a_paused_run_whose_lock_holders_exited_resumes_at_the_next_stage";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5416);
        halt_at_boundary_after_a_pause(root, phase, Stage::Plan, Stage::Code, None);
        let runner_lock = devflow_core::liveness::claim_runner_lock(root, phase).unwrap();
        let holder = devflow_core::liveness::claim_phase_holder(root, phase).unwrap();
        for path in [
            devflow_core::liveness::runner_lock_path(root, phase),
            devflow_core::liveness::phase_holder_path(root, phase),
        ] {
            assert_eq!(
                devflow_core::liveness::probe(&path).unwrap(),
                devflow_core::liveness::Held::Live,
                "{} is held before its holder goes",
                path.display()
            );
        }
        drop(runner_lock);
        drop(holder);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let (_, probe) = first_step_after_resume(root, phase);
        assert_eq!(
            probe,
            vec![(Stage::Code, AgentKind::Codex)],
            "resume of a paused run whose holders exited launched {probe:?}, not Code"
        );
    }

    /// #342 (criterion 3 control): the same paused run with its runner lock held is
    /// live, so its resume is refused, naming `devflow stop`, and the pause halt stays.
    #[test]
    fn resume_of_a_paused_run_with_a_live_runner_is_refused() {
        const NAME: &str =
            "pipeline_launch::tests::resume_of_a_paused_run_with_a_live_runner_is_refused";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5417);
        halt_at_boundary_after_a_pause(root, phase, Stage::Plan, Stage::Code, None);
        let _runner_lock = devflow_core::liveness::claim_runner_lock(root, phase).unwrap();

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        let err = result.expect_err("resume of a live paused run is refused");

        let text = err.to_string();
        assert!(
            text.contains("its runner holds the runner lock"),
            "the refusal does not name the held lock: {text}"
        );
        assert!(
            text.contains("devflow stop --phase"),
            "the refusal does not name `devflow stop`: {text}"
        );
        assert!(
            crate::pipeline_gate::pause_fired(&workflow::load_state(root, phase).unwrap()),
            "the refused resume changed the pause halt"
        );
        let launched = crate::service::double::launched_units();
        assert!(
            launched.is_empty(),
            "the refused resume launched {launched:?}"
        );
    }

    /// #342 (54.1 D-09): a resumed run can be paused again: with its new runner's lock
    /// held, `devflow pause` accepts and records the request.
    #[test]
    fn a_resumed_run_can_be_paused_again() {
        const NAME: &str = "pipeline_launch::tests::a_resumed_run_can_be_paused_again";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5418);
        halt_at_boundary_after_a_pause(root, phase, Stage::Plan, Stage::Code, None);
        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();
        // The resumed run's stand-in runner holds its runner lock, so the run is live.
        assert_eq!(
            devflow_core::liveness::probe(&devflow_core::liveness::runner_lock_path(root, phase))
                .unwrap(),
            devflow_core::liveness::Held::Live,
            "the resumed run's runner holds its lock"
        );

        let line = crate::commands::pause_report(root, phase).expect("the second pause");

        assert!(
            line.contains("will stop after code completes"),
            "the second pause reported: {line}"
        );
        assert!(
            workflow::load_state(root, phase).unwrap().pause_requested,
            "the second pause was not recorded"
        );
    }

    /// #258 (operator decision 3): a resume whose launch timed out with its runner not
    /// live keeps the `--until` halt the runner recorded during the launch, so the run
    /// still reads as halted by its cap rather than as a failed resume.
    #[test]
    fn a_timed_out_resume_keeps_the_until_halt_its_runner_recorded() {
        const NAME: &str =
            "pipeline_launch::tests::a_timed_out_resume_keeps_the_until_halt_its_runner_recorded";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5373);
        save_stopped_in_plan(root, phase, AgentKind::Codex, "stopped via `devflow stop`");
        crate::service::double::set_launch_end(crate::service::double::LaunchEnd::TimedOutLeaving(
            Ok("inactive"),
        ));
        let runner_root = root.to_path_buf();
        crate::service::double::run_during_launch(move || {
            workflow::update_state(&runner_root, phase, |state| {
                state.stopped = true;
                state.stop_reason = Some(crate::pipeline_gate::until_halt_reason(Stage::Plan));
                Ok::<_, workflow::WorkflowError>(())
            })
            .expect("the stand-in runner records its --until halt");
        });

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        assert!(
            result.is_err(),
            "a timed-out resume with no live runner fails"
        );

        let state = workflow::load_state(root, phase).unwrap();
        let reason = state.stop_reason.clone();
        assert!(
            crate::pipeline_gate::until_cap_fired(&state),
            "a resume whose launch timed out overwrote the --until halt its runner recorded: \
             stop_reason {reason:?}"
        );
    }

    /// 999.251 with `--agent`: the handoff is judged and recorded at Code, the stage the
    /// resume launches, after the `transition` that moved the run there.
    #[test]
    fn resume_with_agent_after_an_until_plan_halt_hands_off_at_code() {
        const NAME: &str =
            "pipeline_launch::tests::resume_with_agent_after_an_until_plan_halt_hands_off_at_code";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(99);
        save_stopped_in_plan(
            root,
            phase,
            AgentKind::Claude,
            &crate::pipeline_gate::until_halt_reason(Stage::Plan),
        );

        let result = resume(root, phase, Some(AgentKind::Codex));
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex);
        let events: Vec<serde_json::Value> =
            std::fs::read_to_string(devflow_core::events::events_path(root))
                .unwrap()
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect();
        let position = |name: &str| events.iter().position(|event| event["event"] == name);
        let handoff_at = position("agent_handoff").expect("handoff event must exist");
        let stage = &events[handoff_at]["stage"];
        assert_eq!(
            stage, "code",
            "a resume --agent after an --until plan halt handed off at {stage}"
        );
        let transition_at = position("transition").expect("resume recorded a transition");
        assert_eq!(events[transition_at]["from"], "plan");
        assert_eq!(events[transition_at]["to"], "code");
        assert!(
            transition_at < handoff_at,
            "the transition is recorded before the handoff"
        );
        assert_eq!(reloaded.stage, Stage::Code, "the saved state reads Code");
    }

    /// A phase parked at an open, answered `stage` gate whose waiter was killed before it
    /// consumed the answer: the state says `gate_pending`, the gate file is on disk,
    /// and an unconsumed answer for that gate sits beside it. Returns the gate's id
    /// and the answer's bytes as planted.
    fn seed_gate_with_pending_answer(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
        mode: Mode,
        response: &devflow_core::gates::GateResponse,
    ) -> (devflow_core::gates::GateId, Vec<u8>) {
        let mut state = State::new(phase, AgentKind::Codex, mode, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = stage;
        state.gate_pending = true;
        state.stopped = true;
        state.stop_reason = Some("stage failed; gate open".to_string());
        workflow::save_state(&state).unwrap();

        let opened = Gates::open_gate(
            root,
            phase,
            stage,
            devflow_core::gates::GateKind::StageFailure,
            "[never-silent] stage failed — human review needed",
        )
        .unwrap();
        let answer_path = Gates::answer(root, phase, stage, &opened.gate_id, response).unwrap();
        let bytes = std::fs::read(&answer_path).unwrap();
        (opened.gate_id, bytes)
    }

    /// [`seed_gate_with_pending_answer`] at Code, with an aborting answer.
    fn seed_code_gate_with_pending_answer(
        root: &Path,
        phase: PhaseId,
        mode: Mode,
    ) -> (devflow_core::gates::GateId, Vec<u8>) {
        seed_gate_with_pending_answer(
            root,
            phase,
            Stage::Code,
            mode,
            &abort_response("abort: stale answer nobody polled"),
        )
    }

    /// A gate at `stage`, answered with an approval and claimed, as a consumer that then
    /// died leaves it. Returns the gate's id.
    fn plant_claimed_answer(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
    ) -> devflow_core::gates::GateId {
        let opened = Gates::open_gate(
            root,
            phase,
            stage,
            devflow_core::gates::GateKind::StageFailure,
            "planted claimed answer",
        )
        .unwrap();
        Gates::answer(
            root,
            phase,
            stage,
            &opened.gate_id,
            &gate_response(true, None),
        )
        .unwrap();
        assert_eq!(
            Gates::claim(root, phase, stage, &opened.gate_id).unwrap(),
            devflow_core::gates::Claim::Claimed
        );
        opened.gate_id
    }

    /// The names of every event in the log, in order.
    fn event_order(root: &Path) -> Vec<String> {
        std::fs::read_to_string(events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter_map(|event| event["event"].as_str().map(str::to_string))
            .collect()
    }

    /// SURV-02 / Phase 48 criterion 3, as D-06 revised it: a `resume` whose relaunch opens
    /// no gate relaunches the saved stage, and neither applies nor deletes a pending
    /// answer. The gate here is a stage-failure gate, not a preflight refusal: the
    /// relaunch's preflight PASSES (Supervise mode), so nothing opens a new gate, and the
    /// close at the top of `resume` is the only thing that moved the answer.
    ///
    /// What happens when the relaunch does open a gate is
    /// `resume_quarantines_an_unused_gate_answer_and_opens_a_new_gate_id`.
    #[test]
    fn a_resume_that_opens_no_gate_sets_the_pending_answer_aside_and_relaunches() {
        const NAME: &str = "pipeline_launch::tests::a_resume_that_opens_no_gate_sets_the_pending_answer_aside_and_relaunches";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(91);
        let (gate, answer_before) =
            seed_code_gate_with_pending_answer(root, phase, Mode::Supervise);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        // (a) the saved stage was relaunched.
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            reloaded.stage,
            Stage::Code,
            "resume must relaunch the saved stage"
        );
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "resume must launch the saved stage exactly once, as the runner's unit"
        );

        // (b) the pending answer was set aside whole, and nothing consumed it.
        let quarantined = Gates::quarantined(root);
        assert_eq!(quarantined.len(), 1, "{quarantined:?}");
        assert_eq!(quarantined[0].label, gate.as_str());
        assert_eq!(
            std::fs::read(&quarantined[0].path).unwrap(),
            answer_before,
            "the set-aside file holds the answer's bytes"
        );
        assert_eq!(
            gate_answer_files(root, phase, Stage::Code),
            Vec::<PathBuf>::new(),
            "the answer is out of the answer slots"
        );
        assert!(
            !Gates::gate_path(root, phase, Stage::Code).exists(),
            "the abandoned gate is closed"
        );
        assert!(
            gate_claim_files(root, phase, Stage::Code).is_empty(),
            "a claim file means a consumer took the answer"
        );
        assert!(
            events_of_kind(root, "gate_resolved").is_empty(),
            "resume must not resolve the gate"
        );
    }

    /// D-06 and R-02: `resume` closes the gate before it relaunches, keeps the answer's
    /// bytes, and says so. libtest captures a passing test's `println!`, so the wording is
    /// pinned here on `resume_gate_lines` and the print itself by the e2e
    /// `resume_prints_the_answer_it_set_aside`.
    #[test]
    fn resume_reports_the_answers_it_set_aside_for_the_closed_gate() {
        const NAME: &str =
            "pipeline_launch::tests::resume_reports_the_answers_it_set_aside_for_the_closed_gate";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(93);
        let (gate, answer) = seed_code_gate_with_pending_answer(root, phase, Mode::Supervise);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let quarantined = Gates::quarantined(root);
        assert_eq!(quarantined.len(), 1, "{quarantined:?}");
        assert_eq!(std::fs::read(&quarantined[0].path).unwrap(), answer);
        assert!(!Gates::gate_path(root, phase, Stage::Code).exists());
        assert!(!workflow::load_state(root, phase).unwrap().gate_pending);
        // The relaunch is the runner's unit (52.2-06), launched after `resume_loaded`
        // returned: the idle test runner has run no stage, so the set-aside is in the log
        // and no stage launch is.
        let order = event_order(root);
        assert!(
            order.iter().any(|e| e == "gate_answer_quarantined")
                && !order.iter().any(|e| e == "stage_launched")
                && crate::service::double::launched_units().len() == 1,
            "the gate closes before the relaunch: {order:?}"
        );
        assert!(
            events_of_kind(root, "resume_found_unapplied_answer").is_empty(),
            "an answer nobody claimed is reported as unused, not as unapplied"
        );

        let path = &quarantined[0].path;
        let unused = CloseReport {
            quarantined: vec![path.clone()],
            ..CloseReport::default()
        };
        assert_eq!(
            resume_gate_lines(Stage::Code, Some(gate.as_str()), &unused, true),
            vec![format!(
                "resume: set aside an unused answer for the code gate (gate {gate}): {} — the \
                 rerun asks again",
                path.display()
            )]
        );
        assert_eq!(
            resume_gate_lines(Stage::Code, None, &unused, true),
            vec![format!(
                "resume: set aside an unused answer for the code gate (gate {gate}): {} — the \
                 rerun asks again",
                path.display()
            )],
            "with no gate file the quarantined file's own label names the gate"
        );

        let claimed = |answer| CloseReport {
            claimed: vec![ClaimedAnswer {
                gate_id: "G1".to_string(),
                answer,
            }],
            ..CloseReport::default()
        };
        let approved = claimed(Some(GateAnswer {
            gate_id: "G1".to_string(),
            response: gate_response(true, None),
        }));
        assert_eq!(
            resume_gate_lines(Stage::Code, Some("G1"), &approved, true),
            vec![
                "resume: an answer for the code gate (gate G1: approved) was claimed, with no \
                 record that it was applied; the rerun asks again"
                    .to_string()
            ]
        );
        assert_eq!(
            resume_gate_lines(Stage::Code, Some("G1"), &approved, false),
            Vec::<String>::new(),
            "a claimed pair at a stage the run left is an applied answer's leftover"
        );
        let rejected = claimed(Some(GateAnswer {
            gate_id: "G1".to_string(),
            response: gate_response(false, Some("fix it")),
        }));
        assert_eq!(
            resume_gate_lines(Stage::Code, None, &rejected, true),
            vec![
                "resume: an answer for the code gate (gate G1: rejected, note \"fix it\") was claimed, with no record that it was applied; the rerun asks again"
                    .to_string()
            ],
            "the claimed entry names itself, whatever the gate file said"
        );
        assert_eq!(
            resume_gate_lines(Stage::Code, None, &claimed(None), true),
            vec![
                "resume: an answer of unknown content for the code gate (gate G1) was claimed, with no record that it was applied; the rerun asks again"
                    .to_string()
            ]
        );
        assert_eq!(
            resume_gate_lines(Stage::Code, None, &CloseReport::default(), true),
            Vec::<String>::new(),
            "a stage with nothing to report prints nothing"
        );
    }

    /// R-02's condition, end to end: a claimed pair at a stage the run left is an applied
    /// answer's leftover. `resume` closes it, and core's event is all that is said of it.
    #[test]
    fn resume_says_nothing_of_a_claimed_pair_at_another_stage() {
        const NAME: &str =
            "pipeline_launch::tests::resume_says_nothing_of_a_claimed_pair_at_another_stage";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(95);
        seed_code_gate_with_pending_answer(root, phase, Mode::Supervise);
        let left_behind = plant_claimed_answer(root, phase, Stage::Plan);

        let result = resume(root, phase, None);
        result.unwrap();

        assert!(!Gates::claim_path(root, phase, Stage::Plan, &left_behind).exists());
        assert!(!Gates::answer_path(root, phase, Stage::Plan, &left_behind).exists());
        let removed = events_of_kind(root, "gate_claimed_answer_removed");
        assert_eq!(removed.len(), 1, "{removed:?}");
        assert_eq!(removed[0]["gate_id"], left_behind.as_str());
        assert_eq!(
            events_of_kind(root, "resume_found_unapplied_answer"),
            Vec::<serde_json::Value>::new()
        );
    }

    /// R2-05: a claimed pair at the run's stage is reported though `gate_pending` reads
    /// false and its gate file is already gone. A filter on either would skip it.
    #[test]
    fn resume_reports_a_claimed_pair_whose_gate_file_is_gone() {
        const NAME: &str =
            "pipeline_launch::tests::resume_reports_a_claimed_pair_whose_gate_file_is_gone";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(96);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.stopped = true;
        workflow::save_state(&state).unwrap();
        let gate = plant_claimed_answer(root, phase, Stage::Code);
        std::fs::remove_file(Gates::gate_path(root, phase, Stage::Code)).unwrap();

        let result = resume(root, phase, None);
        result.unwrap();

        assert!(!Gates::claim_path(root, phase, Stage::Code, &gate).exists());
        let found = events_of_kind(root, "resume_found_unapplied_answer");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0]["stage"], "code");
        assert_eq!(found[0]["gate_id"], gate.as_str());
        assert_eq!(found[0]["approved"], true);
    }

    /// D-06 (V-17): an answer whose waiter was killed before it consumed the answer
    /// never decides the gate a `resume` reaches next. `resume` closes the old gate and
    /// sets its answer aside before it launches the runner's unit (52.2-06), so the
    /// gate the rerun opens there, under its own id, has nothing in its answer slots.
    #[test]
    fn resume_quarantines_an_unused_gate_answer_and_opens_a_new_gate_id() {
        const NAME: &str = "pipeline_launch::tests::resume_quarantines_an_unused_gate_answer_and_opens_a_new_gate_id";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output = crate::test_support::run_hermetic_test_in_child(
                NAME,
                path_dir.path(),
                &[("DEVFLOW_GATE_TIMEOUT_SECS", std::ffi::OsStr::new("1"))],
            );
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(92);
        let (old_gate, old_answer) = seed_code_gate_with_pending_answer(root, phase, Mode::Auto);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.expect("the resume launches the runner unit");

        assert!(
            events_of_kind(root, "gate_resolved").is_empty(),
            "the killed waiter's answer must not decide the rerun's gate: {:?}",
            events_of_kind(root, "gate_resolved")
        );
        assert!(
            !Gates::gate_path(root, phase, Stage::Code).exists(),
            "the old gate is closed, so the rerun's gate opens under its own id"
        );
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "the rerun is the runner unit"
        );
        assert_eq!(
            gate_answer_files(root, phase, Stage::Code),
            Vec::<PathBuf>::new(),
            "the old answer is out of the answer slots"
        );

        let quarantined = Gates::quarantined(root);
        assert_eq!(quarantined.len(), 1, "{quarantined:?}");
        assert_eq!(quarantined[0].label, old_gate.as_str());
        assert_eq!(
            std::fs::read(&quarantined[0].path).unwrap(),
            old_answer,
            "the set-aside file holds the answer's bytes"
        );
        let events = events_of_kind(root, "gate_answer_quarantined");
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0]["reason"], "gate_closed");
        assert_eq!(events[0]["gate_id"], old_gate.as_str());
    }

    /// D-15 (999.60): `resume` is also the recovery verb for a rate-limited
    /// or infra-paused phase — a case where `stopped` is `false` and
    /// `stop_until` is a cap the operator set that has NOT yet fired. Before
    /// this fix, `resume()` unconditionally cleared `stop_until` alongside
    /// `stopped`/`stop_reason`, so an unfired `--until` cap was silently
    /// discarded and the run sailed past the stage the operator capped, with
    /// nothing in the record saying it was ever dropped. Asserts on the
    /// persisted (reloaded) state, mirroring
    /// `resume_clears_stop_marker_and_advances_past_stop_point` above, since
    /// `transition()`'s `stop_until == Some(from)` interception only sees
    /// what was actually written to disk.
    ///
    /// The run's agent is Codex, a capture-shape agent, persisted because
    /// `resume()` reloads its own `State`: the subject is not which launch path
    /// the relaunch takes.
    #[test]
    fn resume_preserves_unfired_until_cap() {
        const NAME: &str = "pipeline_launch::tests::resume_preserves_unfired_until_cap";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(67);
        // `Mode::Supervise` for the same 35.1-03 reason as
        // `launch_stage_persists_the_supervisor_record_for_reload` above: a Codex
        // Code stage is refused in `Mode::Auto` by
        // `preflight_unattended_launch_check`, and this test's subject — the
        // unfired `stop_until` cap surviving a resume — is mode-independent.
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        // Current stage is the cap's own stage (Plan), which has not yet
        // completed, and the phase was NOT stopped by the cap — this is the rate-limit/infra
        // recovery shape, not the "cap already fired" shape.
        state.stop_until = Some(Stage::Plan);
        state.verification_baseline_captured = true;
        state.stopped = false;
        state.stop_reason = None;
        workflow::save_state(&state).unwrap();

        let result = resume(root, phase, None);

        let _runners = crate::service::double::LaunchedRunners;

        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            reloaded.stop_until,
            Some(Stage::Plan),
            "resume must NOT discard an unfired --until cap: stopped was false, so the \
             cap has not yet done its job and the operator's boundary must survive"
        );
        assert!(
            !reloaded.stopped,
            "an unfired cap must not itself flip stopped to true — resume only relaunches"
        );
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "resume launched the runner unit"
        );
    }

    /// A run capped with `--until plan` that the operator stops in the middle of Plan
    /// reads `stopped` with `stage == Plan` and `stop_until == Some(Plan)`, the same
    /// shape the cap's own halt writes; only the stop reason differs. The cap has not
    /// fired, so `resume` keeps it and the resumed run still halts after Plan.
    /// `resume_clears_stop_marker_and_advances_past_stop_point` is the control: a run
    /// the cap halted has it cleared.
    #[test]
    fn resume_keeps_until_cap_after_an_operator_stop() {
        const NAME: &str = "pipeline_launch::tests::resume_keeps_until_cap_after_an_operator_stop";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(69);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Plan;
        state.stop_until = Some(Stage::Plan);
        state.stopped = true;
        state.stop_reason = Some(runner_stop_reason(Some(StopSource::Signal(libc::SIGTERM))));
        workflow::save_state(&state).unwrap();

        let result = resume(root, phase, None);

        let _runners = crate::service::double::LaunchedRunners;

        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            reloaded.stop_until,
            Some(Stage::Plan),
            "an operator stop during the capped stage is not the cap firing: resume \
             must keep --until plan, or the resumed run goes on into Code"
        );
        assert!(!reloaded.stopped, "resume clears the operator's stop");
        assert_eq!(
            reloaded.stop_reason, None,
            "resume clears the stop's reason"
        );
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "resume launched the runner unit"
        );
    }

    /// `resume` archives the stopped stage's capture before it launches, so a
    /// `devflow logs -f` started right after it never reads the old stage's exit code
    /// as the resumed stage's. The archive is the one stage rollovers make: it is
    /// recorded as a `capture_archived` event.
    #[test]
    fn resume_archives_the_stopped_stages_capture_before_launch() {
        const NAME: &str =
            "pipeline_launch::tests::resume_archives_the_stopped_stages_capture_before_launch";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(70);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Plan;
        state.stopped = true;
        state.stop_reason = Some(runner_stop_reason(Some(StopSource::Signal(libc::SIGTERM))));
        workflow::save_state(&state).unwrap();
        let exit_file = agent_result::exit_code_path(root, phase);
        std::fs::write(agent_result::stdout_path(root, phase), "old plan output\n").unwrap();
        std::fs::write(&exit_file, "143\n").unwrap();

        let result = resume(root, phase, None);

        let _runners = crate::service::double::LaunchedRunners;

        result.unwrap();

        assert!(
            !exit_file.exists(),
            "resume left the stopped stage's exit file, which logs -f reads as the resumed \
             stage's exit"
        );
        assert_eq!(
            events_named(root, "capture_archived").len(),
            1,
            "the old capture was archived, not deleted"
        );
    }

    /// D-15 (999.60) third case: an ordinary rate-limit/infra resume with no
    /// `--until` cap at all (`stop_until: None`) must remain unaffected by
    /// gating the clear on `state.stopped` — nothing to preserve, nothing to
    /// clear, and the relaunch must still happen.
    ///
    /// The run's agent is Codex, a capture-shape agent, persisted because
    /// `resume()` reloads its own `State`: the subject is not which launch path
    /// the relaunch takes.
    #[test]
    fn resume_without_a_cap_is_unchanged() {
        const NAME: &str = "pipeline_launch::tests::resume_without_a_cap_is_unchanged";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(68);
        // `Mode::Supervise` for the same 35.1-03 reason as the two tests
        // above — a Codex Code stage is refused in `Mode::Auto`, and the
        // absence of a `stop_until` cap is mode-independent.
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.stop_until = None;
        state.verification_baseline_captured = true;
        state.stopped = false;
        state.stop_reason = None;
        workflow::save_state(&state).unwrap();

        let result = resume(root, phase, None);

        let _runners = crate::service::double::LaunchedRunners;

        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            reloaded.stop_until, None,
            "no cap was ever set, so none must appear after resume"
        );
        assert!(!reloaded.stopped);
        assert_eq!(reloaded.stop_reason, None);
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "resume launched the runner unit"
        );
    }

    /// Run `name` in a hermetic child with a Codex stub on `PATH`, as the launch-timeout
    /// tests of `resume` run: in the parent, the child's stdout then stderr once it
    /// passed; in the child, `None`.
    fn run_resume_timeout_child(name: &str) -> Option<String> {
        if devflow_core::test_support::in_child_test(name) {
            return None;
        }
        let path_dir = agent_free_dir_with_agent_stub("codex");
        let output = crate::test_support::run_hermetic_test_in_child(name, path_dir.path(), &[]);
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, name);
        Some(format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }

    /// A stopped-at-Code Codex run of `phase` saved in `root`, resumed with its launch
    /// ending as `end`.
    fn resume_with_launch_end(
        root: &Path,
        phase: PhaseId,
        end: crate::service::double::LaunchEnd,
    ) -> Result<(), CliError> {
        init_repo(root);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        crate::service::double::set_launch_end(end);
        resume(root, phase, None)
    }

    /// 999.244: a resume whose systemd-run timed out after the runner took its lock
    /// reports the run resumed, says systemd-run timed out, and leaves it active.
    #[test]
    fn resume_reports_a_timed_out_launch_with_a_live_runner_as_resumed() {
        const NAME: &str = "pipeline_launch::tests::resume_reports_a_timed_out_launch_with_a_live_runner_as_resumed";
        if let Some(printed) = run_resume_timeout_child(NAME) {
            assert!(
                printed.contains("systemd-run did not return in time"),
                "{printed}"
            );
            assert!(printed.contains("so the run is live"), "{printed}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(85);
        let result = resume_with_launch_end(
            dir.path(),
            phase,
            crate::service::double::LaunchEnd::TimedOutAfterStart,
        );
        let _runners = crate::service::double::LaunchedRunners;
        result.expect("a timed-out launch whose runner is live is a resumed run");
        assert!(
            !workflow::load_state(dir.path(), phase).unwrap().stopped,
            "the live run is not re-marked stopped"
        );
    }

    /// 999.244: a resume whose systemd-run timed out with no runner and an inactive unit
    /// re-marks the run stopped, as a failed launch does.
    #[test]
    fn resume_re_marks_stopped_a_timed_out_launch_whose_runner_is_not_live() {
        const NAME: &str = "pipeline_launch::tests::\
             resume_re_marks_stopped_a_timed_out_launch_whose_runner_is_not_live";
        if run_resume_timeout_child(NAME).is_some() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(86);
        let error = resume_with_launch_end(
            dir.path(),
            phase,
            crate::service::double::LaunchEnd::TimedOutLeaving(Ok("inactive")),
        )
        .expect_err("a launch with no live runner fails")
        .to_string();
        assert!(
            error.contains("resume: phase 86 was not launched"),
            "{error}"
        );
        let state = workflow::load_state(dir.path(), phase).unwrap();
        assert!(state.stopped, "the run is re-marked stopped");
        assert!(
            state
                .stop_reason
                .as_deref()
                .is_some_and(|reason| reason.contains("resume launch failed")),
            "{:?}",
            state.stop_reason
        );
    }

    /// 999.244: a resume whose systemd-run timed out while the unit is still activating
    /// leaves the run active and names `status` and `discard`: the runner may yet start.
    #[test]
    fn resume_keeps_the_state_of_a_timed_out_launch_whose_unit_is_activating() {
        const NAME: &str = "pipeline_launch::tests::\
             resume_keeps_the_state_of_a_timed_out_launch_whose_unit_is_activating";
        if run_resume_timeout_child(NAME).is_some() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(87);
        let error = resume_with_launch_end(
            dir.path(),
            phase,
            crate::service::double::LaunchEnd::TimedOutLeaving(Ok("activating")),
        )
        .expect_err("an unconfirmed launch is not reported as resumed")
        .to_string();
        assert!(error.contains("is activating"), "{error}");
        assert!(error.contains("its state is kept"), "{error}");
        assert!(error.contains("`devflow status`"), "{error}");
        assert!(error.contains("`devflow discard --phase 87`"), "{error}");
        assert!(!error.contains("was not launched"), "{error}");
        assert!(
            !workflow::load_state(dir.path(), phase).unwrap().stopped,
            "a run that may be live is not re-marked stopped"
        );
    }

    /// 999.244 control: a resume whose systemd-run failed outright re-marks the run
    /// stopped, without reading the runner.
    #[test]
    fn resume_re_marks_stopped_a_launch_that_failed_outright() {
        const NAME: &str =
            "pipeline_launch::tests::resume_re_marks_stopped_a_launch_that_failed_outright";
        if run_resume_timeout_child(NAME).is_some() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(88);
        let error =
            resume_with_launch_end(dir.path(), phase, crate::service::double::LaunchEnd::Failed)
                .expect_err("a failed launch fails")
                .to_string();
        assert!(
            error.contains("resume: phase 88 was not launched"),
            "{error}"
        );
        assert!(
            error.contains("systemd-run could not start unit"),
            "{error}"
        );
        assert!(
            workflow::load_state(dir.path(), phase).unwrap().stopped,
            "the run is re-marked stopped"
        );
    }

    #[test]
    fn resume_with_agent_hands_off_and_relaunches_under_the_new_driver() {
        const NAME: &str = "pipeline_launch::tests::resume_with_agent_hands_off_and_relaunches_under_the_new_driver";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(74);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        let result = resume(root, phase, Some(AgentKind::Codex));
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "resume launched the runner unit"
        );
        let events = std::fs::read_to_string(devflow_core::events::events_path(root)).unwrap();
        let handoff = events
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find(|event| event["event"] == "agent_handoff")
            .expect("handoff event must exist");
        assert_eq!(handoff["stage"], "code");
        assert_eq!(handoff["from_agent"], "claude");
        assert_eq!(handoff["to_agent"], "codex");
        assert_eq!(handoff["reason"], "resume --agent");
    }

    #[test]
    fn resume_without_agent_leaves_the_saved_agent_untouched() {
        const NAME: &str =
            "pipeline_launch::tests::resume_without_agent_leaves_the_saved_agent_untouched";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(75);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        let result = resume(root, phase, None);
        result.unwrap();
        assert_eq!(
            workflow::load_state(root, phase).unwrap().agent,
            AgentKind::Codex
        );
    }

    #[test]
    fn resume_with_agent_refuses_before_touching_state_when_target_cannot_run_the_stage() {
        const NAME: &str = "pipeline_launch::tests::\
             resume_with_agent_refuses_before_touching_state_when_target_cannot_run_the_stage";
        enter_agent_free_child!(NAME, "codex");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(76);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Plan;
        state.verification_baseline_captured = true;
        workflow::save_state(&state).unwrap();
        let state_path = workflow::state_path(root, phase);
        let before = std::fs::read(&state_path).unwrap();

        let err = resume(root, phase, Some(AgentKind::Codex)).unwrap_err();

        assert!(err.to_string().contains("refused"));
        assert_eq!(std::fs::read(&state_path).unwrap(), before);
        let events =
            std::fs::read_to_string(devflow_core::events::events_path(root)).unwrap_or_default();
        assert!(
            events
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .all(|event| event["event"] != "agent_handoff")
        );
    }

    /// Regression for 44-CORE-REVIEW-FINDINGS.md finding 2b: Codex declares
    /// Code headless-safe (`codex.rs`), so the early handoff check used to
    /// approve this handoff on interactivity grounds alone — only for
    /// `launch_stage`'s later, stricter unattended-launch-shape check (the
    /// Claude/Antigravity-only chain-flag guard, Auto mode only) to refuse
    /// it a moment later, after `state.agent` and the `agent_handoff` event
    /// were already committed. The handoff must now be refused up front,
    /// before anything is mutated — same as any other refused handoff.
    #[test]
    fn resume_with_agent_refuses_auto_mode_handoff_that_would_fail_the_later_unattended_launch_check()
     {
        const NAME: &str = "pipeline_launch::tests::\
             resume_with_agent_refuses_auto_mode_handoff_that_would_fail_the_later_unattended_launch_check";
        enter_agent_free_child!(NAME, "codex");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(81);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        let state_path = workflow::state_path(root, phase);
        let before = std::fs::read(&state_path).unwrap();

        let err = resume(root, phase, Some(AgentKind::Codex)).unwrap_err();

        assert!(err.to_string().contains("refused"), "{err}");
        assert!(err.to_string().contains("codex"), "{err}");
        assert_eq!(std::fs::read(&state_path).unwrap(), before);
        let events =
            std::fs::read_to_string(devflow_core::events::events_path(root)).unwrap_or_default();
        assert!(
            events
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .all(|event| event["event"] != "agent_handoff")
        );
    }

    #[test]
    fn resume_with_same_agent_is_an_ordinary_idempotent_resume() {
        const NAME: &str =
            "pipeline_launch::tests::resume_with_same_agent_is_an_ordinary_idempotent_resume";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(77);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        let result = resume(root, phase, Some(AgentKind::Codex));
        result.unwrap();
        let events =
            std::fs::read_to_string(devflow_core::events::events_path(root)).unwrap_or_default();
        assert!(
            events
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .all(|event| event["event"] != "agent_handoff")
        );
    }

    /// A handoff at Plan is allowed in supervise mode: Plan is the first stage, and its
    /// artifact and unattended checks apply in auto mode only. The auto-mode refusal at Plan
    /// is `resume_with_agent_refuses_before_touching_state_when_target_cannot_run_the_stage`.
    #[test]
    fn resume_with_agent_allows_plan_stage() {
        const NAME: &str = "pipeline_launch::tests::resume_with_agent_allows_plan_stage";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(78);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.verification_baseline_captured = true;
        state.stage = Stage::Plan;
        workflow::save_state(&state).unwrap();
        let result = resume(root, phase, Some(AgentKind::Codex));
        result.unwrap();
        assert_eq!(
            workflow::load_state(root, phase).unwrap().agent,
            AgentKind::Codex
        );
    }

    /// Whole-state comparison keeps this handoff check current when State gains fields.
    #[test]
    fn resume_with_agent_preserves_every_state_field_except_agent() {
        const NAME: &str =
            "pipeline_launch::tests::resume_with_agent_preserves_every_state_field_except_agent";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(79);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.consecutive_failures = 3;
        state.infra_failures = 2;
        workflow::save_state(&state).unwrap();
        let mut before = serde_json::to_value(&state).unwrap();
        let result = resume(root, phase, Some(AgentKind::Codex));
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();
        let mut after = serde_json::to_value(workflow::load_state(root, phase).unwrap()).unwrap();

        // D-01: the relaunch is the runner's unit; the state records no launch.
        assert!(
            after.get("supervisor").is_none(),
            "resume recorded a supervisor: {after}"
        );
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "resume launched the runner unit"
        );

        // 54.3 R2-C1: every resume is a new launch, so its id is the one other change.
        let launch_id = after.as_object_mut().unwrap().remove("launch_id");
        assert!(
            launch_id.as_ref().is_some_and(serde_json::Value::is_string),
            "resume wrote a launch id: {launch_id:?}"
        );
        // FAIL-03 (D-11): the handoff commit records whose work codex inherits and why.
        let handoff_note = after.as_object_mut().unwrap().remove("handoff_note");
        assert_eq!(
            handoff_note,
            Some(serde_json::json!({"from": "claude", "cause": "operator_resume"})),
            "the handoff wrote its note"
        );
        for value in [&mut before, &mut after] {
            value.as_object_mut().unwrap().remove("agent");
        }
        assert_eq!(before, after);
    }

    #[test]
    fn resume_with_agent_from_a_rate_limited_state_relaunches() {
        const NAME: &str =
            "pipeline_launch::tests::resume_with_agent_from_a_rate_limited_state_relaunches";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(80);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.stopped = true;
        state.stop_reason = Some("rate limited".to_string());
        workflow::save_state(&state).unwrap();
        let result = resume(root, phase, Some(AgentKind::Codex));
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert!(!reloaded.stopped);
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "resume launched the runner unit"
        );
    }

    /// Run the test `name` in a hermetic child whose `PATH` holds `claude` and `codex`
    /// stubs, with `extra_env` set on the child only, returning `true` in the parent,
    /// whose work is done, and `false` in the child.
    fn parent_of_a_claude_and_codex_child(
        name: &str,
        extra_env: &[(&str, &std::ffi::OsStr)],
    ) -> bool {
        if devflow_core::test_support::in_child_test(name) {
            return false;
        }
        let path_dir = agent_free_dir_with_agent_stub("claude");
        add_agent_stub(path_dir.path(), "codex");
        let output =
            crate::test_support::run_hermetic_test_in_child(name, path_dir.path(), extra_env);
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, name);
        true
    }

    /// A `pi` stub that answers `pi auth check` ready, as the pi driver's health check
    /// requires (the same stub `preflight`'s tests use).
    const PI_READY_STUB: &str = "#!/bin/sh\ncase \"$1\" in\n  auth) printf '%s\\n' '{\"status\":\"ready\"}'; exit 0 ;;\nesac\nexit 0\n";

    /// [`parent_of_a_claude_and_codex_child`] whose `PATH` also holds a ready `pi`, so a
    /// rotation naming pi passes its per-member checks.
    fn parent_of_a_claude_codex_and_pi_child(name: &str) -> bool {
        if devflow_core::test_support::in_child_test(name) {
            return false;
        }
        let path_dir = agent_free_dir_with_agent_stub("claude");
        add_agent_stub(path_dir.path(), "codex");
        devflow_core::test_support::write_executable(&path_dir.path().join("pi"), PI_READY_STUB);
        let output = crate::test_support::run_hermetic_test_in_child(name, path_dir.path(), &[]);
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, name);
        true
    }

    /// A stopped Code-stage run of `phase` under Claude, in a fresh repo at `root`, with
    /// `rotation` saved as its unused fallback rotation and `spent` as the agents it has
    /// left. Its delivery canary is recorded `Confirmed`, so a stub `claude` relaunches on
    /// the stream shape without running one.
    fn save_stopped_code_run(
        root: &Path,
        phase: PhaseId,
        rotation: &[AgentKind],
        spent: &[AgentKind],
    ) -> State {
        init_repo(root);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.stopped = true;
        state.stop_reason = Some("rate limited".to_string());
        state.fallback_agents = rotation.to_vec();
        state.fallback_spent = spent.to_vec();
        // A stub `claude` cannot answer the stream launch's canary; a recorded outcome
        // is reused, never re-run.
        state.canary = Some(canary::CanaryOutcome::Confirmed);
        workflow::save_state(&state).unwrap();
        state
    }

    /// D-01, D-03 (re-arm, stopped): `resume --fallback-agent` on a stopped run whose
    /// rotation is used up arms a new one; the agent it already left stays spent.
    #[test]
    fn resume_with_a_fallback_agent_rearms_a_consumed_fallback() {
        const NAME: &str =
            "pipeline_launch::tests::resume_with_a_fallback_agent_rearms_a_consumed_fallback";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5144);
        save_stopped_code_run(root, phase, &[], &[AgentKind::Codex]);

        let result = resume_with_fallback(root, phase, None, vec![AgentKind::Codex], false, false);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.fallback_agents, vec![AgentKind::Codex], "re-armed");
        assert_eq!(
            reloaded.fallback_spent,
            vec![AgentKind::Codex],
            "the hop history is kept"
        );
        assert!(!reloaded.stopped);
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "resume launched the runner unit"
        );
    }

    /// D-01 (re-arm, supervisor gone): a run whose supervisor exited without
    /// stopping it is not stopped. `resume --fallback-agent` re-arms it all the same.
    #[test]
    fn resume_with_a_fallback_agent_rearms_a_consumed_fallback_on_a_run_whose_supervisor_exited() {
        const NAME: &str = "pipeline_launch::tests::\
                            resume_with_a_fallback_agent_rearms_a_consumed_fallback_on_a_run_whose_supervisor_exited";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5148);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.fallback_spent = vec![AgentKind::Codex];
        // A stub `claude` cannot answer the stream launch's canary; a recorded outcome
        // is reused, never re-run.
        state.canary = Some(canary::CanaryOutcome::Confirmed);
        workflow::save_state(&state).unwrap();

        let paused = workflow::load_state(root, phase).unwrap();
        assert!(!paused.stopped, "the run is not stopped");

        let result = resume_with_fallback(root, phase, None, vec![AgentKind::Codex], false, false);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.fallback_agents, vec![AgentKind::Codex], "re-armed");
        assert_eq!(reloaded.fallback_spent, vec![AgentKind::Codex]);
        assert_eq!(reloaded.agent, AgentKind::Claude);
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "the run relaunched as the runner unit"
        );
    }

    /// D-03 (#299): `resume --agent codex --fallback-agent claude` on a run whose
    /// rotation is `[codex]` writes the switch and the replacement rotation in one
    /// commit: the state on disk right after the handoff, where a kill would leave it,
    /// already names claude as the rotation, never codex as the new agent's own member.
    /// The resume's final commit does not write the rotation again: a later write that
    /// changed it after the handoff (here the hook, standing in for plan 55-11's
    /// utilization handoff) is what the resume leaves.
    #[test]
    fn a_resume_handoff_and_its_rotation_rearm_land_in_one_commit() {
        const NAME: &str =
            "pipeline_launch::tests::a_resume_handoff_and_its_rotation_rearm_land_in_one_commit";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5831);
        save_stopped_code_run(root, phase, &[AgentKind::Codex], &[]);

        let snapshot: std::rc::Rc<std::cell::RefCell<Option<State>>> = std::rc::Rc::default();
        let seen = std::rc::Rc::clone(&snapshot);
        let hook_root = root.to_path_buf();
        set_after_handoff(move || {
            *seen.borrow_mut() = Some(workflow::load_state(&hook_root, phase).unwrap());
            workflow::update_state(&hook_root, phase, |s| {
                s.fallback_agents.clear();
                Ok::<_, CliError>(())
            })
            .unwrap();
        });

        let result = resume_with_fallback(
            root,
            phase,
            Some(AgentKind::Codex),
            vec![AgentKind::Claude],
            false,
            false,
        );
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let between = snapshot
            .borrow_mut()
            .take()
            .expect("the hook ran after the handoff");
        assert_eq!(between.agent, AgentKind::Codex, "the handoff committed");
        assert_eq!(
            between.fallback_agents,
            vec![AgentKind::Claude],
            "the re-arm is in the handoff's commit, without the handoff's target"
        );

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert!(
            reloaded.fallback_agents.is_empty(),
            "the final commit did not write the rotation again: {:?}",
            reloaded.fallback_agents
        );
        assert!(!reloaded.stopped);
    }

    /// D-05: a plain `resume` leaves a used-up rotation used up.
    #[test]
    fn resume_without_a_fallback_flag_keeps_a_consumed_fallback_spent() {
        const NAME: &str = "pipeline_launch::tests::resume_without_a_fallback_flag_keeps_a_consumed_fallback_spent";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5145);
        save_stopped_code_run(root, phase, &[], &[AgentKind::Codex]);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert!(
            reloaded.fallback_agents.is_empty(),
            "a plain resume does not re-arm"
        );
        assert_eq!(reloaded.fallback_spent, vec![AgentKind::Codex]);
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "resume launched the runner unit"
        );
    }

    // ---- FAIL-02 at resume: a resume that launches the next stage (D-08) ----

    /// An `--until plan` halt of `phase` on claude at `root` (a fresh repo), with
    /// `rotation` saved unused, `rotate_at_utilization = 0.9`, and the Plan capture
    /// reading `utilization`. Its delivery canary is recorded `Confirmed`.
    fn save_until_plan_halt_at(
        root: &Path,
        phase: PhaseId,
        rotation: &[AgentKind],
        utilization: f64,
    ) {
        init_repo(root);
        save_stopped_in_plan(
            root,
            phase,
            AgentKind::Claude,
            &crate::pipeline_gate::until_halt_reason(Stage::Plan),
        );
        workflow::update_state(root, phase, |s| {
            s.fallback_agents = rotation.to_vec();
            s.canary = Some(canary::CanaryOutcome::Confirmed);
            Ok::<_, CliError>(())
        })
        .unwrap();
        write_rotate_at_utilization(root, "0.9");
        write_utilization_capture(root, phase, utilization);
    }

    /// The position of the first `name` event in `root`'s log.
    fn first_event_at(root: &Path, name: &str) -> Option<usize> {
        std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .position(|event| event["event"] == name)
    }

    /// A hook for [`set_after_handoff`] that records the state on disk right after the
    /// handoff commit, and the cell it records into.
    fn snapshot_after_handoff(
        root: &Path,
        phase: PhaseId,
    ) -> std::rc::Rc<std::cell::RefCell<Option<State>>> {
        let snapshot: std::rc::Rc<std::cell::RefCell<Option<State>>> = std::rc::Rc::default();
        let seen = std::rc::Rc::clone(&snapshot);
        let hook_root = root.to_path_buf();
        set_after_handoff(move || {
            *seen.borrow_mut() = Some(workflow::load_state(&hook_root, phase).unwrap());
        });
        snapshot
    }

    /// FAIL-02 (D-08, "including after a resume or a --until/pause stop"): a resume
    /// without `--agent` of a run its `--until plan` cap halted launches Code, the next
    /// stage, so it routes on the Plan capture's 0.95: Code launches under codex, the
    /// `transition` precedes an `agent_handoff` with reason `utilization`, and the
    /// handoff note survives the resume's final commit.
    #[test]
    fn resume_routes_on_utilization_when_no_agent_is_given() {
        const NAME: &str =
            "pipeline_launch::tests::resume_routes_on_utilization_when_no_agent_is_given";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6130);
        save_until_plan_halt_at(root, phase, &[AgentKind::Codex], 0.95);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let moved_at = first_event_at(root, "transition");
        let handed_at = first_event_at(root, "agent_handoff");
        assert!(
            moved_at.is_some() && moved_at < handed_at,
            "the transition precedes the handoff: {moved_at:?} {handed_at:?}"
        );
        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "{handoffs:?}");
        assert_eq!(handoffs[0]["reason"], "utilization", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["stage"], "code", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["utilization"], 0.95, "{}", handoffs[0]);
        assert_eq!(handoffs[0]["threshold"], 0.9, "{}", handoffs[0]);
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.stage, Stage::Code);
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert!(!reloaded.stopped);
        assert_eq!(reloaded.fallback_spent, vec![AgentKind::Claude]);
        assert_eq!(
            reloaded.handoff_note,
            Some(HandoffNote::new(
                AgentKind::Claude,
                prompt::HandoffCause::Utilization
            )),
            "the handoff note survives the final commit"
        );
        let (_, probe) = first_step_after_resume(root, phase);
        assert_eq!(probe, vec![(Stage::Code, AgentKind::Codex)]);
    }

    /// Review round 1 item 6 (D-08, never mid-stage): a resume that relaunches the stage
    /// it stopped in never routes, whatever the capture reads. (a) A run stopped in Code
    /// (not an `--until` halt) relaunches Code on claude; (b) `resume --reviews` of an
    /// `--until plan` halt reruns Plan on claude.
    #[test]
    fn a_same_stage_resume_never_routes_on_utilization() {
        const NAME: &str =
            "pipeline_launch::tests::a_same_stage_resume_never_routes_on_utilization";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let code_dir = tempfile::tempdir().unwrap();
        let root = code_dir.path();
        let phase = PhaseId::new(6131);
        save_stopped_code_run(root, phase, &[AgentKind::Codex], &[]);
        write_rotate_at_utilization(root, "0.9");
        write_utilization_capture(root, phase, 0.95);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "a same-stage resume does not route"
        );
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            (reloaded.stage, reloaded.agent),
            (Stage::Code, AgentKind::Claude)
        );
        assert_eq!(reloaded.fallback_agents, vec![AgentKind::Codex]);

        let reviews_dir = tempfile::tempdir().unwrap();
        let root = reviews_dir.path();
        let phase = PhaseId::new(6132);
        save_until_plan_halt_at(root, phase, &[AgentKind::Codex], 0.95);
        write_reviews_file(root, phase);

        let result = resume_with_fallback(root, phase, None, vec![], true, false);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "a reviews resume does not route"
        );
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            (reloaded.stage, reloaded.agent),
            (Stage::Plan, AgentKind::Claude)
        );
        assert!(reloaded.reviews_pass);
        assert_eq!(reloaded.fallback_agents, vec![AgentKind::Codex]);
    }

    // ---- FAIL-02 at resume: a resume across a pause at a loop-back to Code (D-08) ----

    /// A Supervise run of `phase` on claude at `stage` in a fresh repo at `root`, with
    /// `rotation` saved unused, a pause pending, `rotate_at_utilization = 0.9` and the
    /// finished stage's capture reading `utilization`. Its delivery canary is recorded
    /// `Confirmed`. Returns the saved state.
    fn a_run_with_a_pause_pending_at(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
        rotation: &[AgentKind],
        utilization: f64,
    ) -> State {
        init_repo(root);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.verification_baseline_captured = true;
        state.stage = stage;
        state.fallback_agents = rotation.to_vec();
        state.canary = Some(canary::CanaryOutcome::Confirmed);
        state.pause_requested = true;
        workflow::save_state(&state).unwrap();
        std::fs::create_dir_all(agent_result::exit_code_path(root, phase).parent().unwrap())
            .unwrap();
        std::fs::write(agent_result::exit_code_path(root, phase), "0\n").unwrap();
        write_rotate_at_utilization(root, "0.9");
        write_utilization_capture(root, phase, utilization);
        state
    }

    /// The re-verify report the loop-back pause fixtures carry.
    fn stale_reverify_report() -> prompt::ReverifyReport {
        prompt::ReverifyReport {
            status: "stale".to_string(),
            route: "execute-phase".to_string(),
            next_action: None,
        }
    }

    /// A gate answer's re-verify loop-back to Code from `completed`, halted by the
    /// pending pause through the real writer ([`crate::pipeline_gate::loop_back_to_code`]),
    /// on [`a_run_with_a_pause_pending_at`]. The premise: the run is stopped at Code
    /// after `completed`, with Code as its halt target and the fix pass kept.
    fn halt_at_a_loop_back_pause(
        root: &Path,
        phase: PhaseId,
        completed: Stage,
        rotation: &[AgentKind],
        utilization: f64,
    ) {
        let mut state =
            a_run_with_a_pause_pending_at(root, phase, completed, rotation, utilization);
        let halted = crate::pipeline_gate::loop_back_to_code(
            root,
            &mut state,
            prompt::FixType::StaleReverify,
            None,
            Some(stale_reverify_report()),
            crate::pipeline_gate::LoopBackReason::GateResponse,
            false,
        );
        assert!(matches!(halted, Ok(None)), "the pause halts the loop-back");
        let halted = workflow::load_state(root, phase).unwrap();
        assert_eq!(halted.stage, Stage::Code, "the loop-back moved to Code");
        assert!(halted.stopped, "the pause stopped the run");
        assert_eq!(
            crate::pipeline_gate::paused_after(&halted),
            Some(completed),
            "the halt names the stage that completed"
        );
        assert_eq!(
            halted.until_halt_target,
            Some(Stage::Code),
            "the loop-back halt records Code as its target"
        );
        assert_eq!(halted.code_fix, Some(prompt::FixType::StaleReverify));
        assert_eq!(halted.code_fix_report, Some(stale_reverify_report()));
    }

    /// Assert a resume after a loop-back pause routed Code from claude to codex on the
    /// 0.95 reading: one `agent_handoff` with reason `utilization`, no `transition`, the
    /// fix pass kept, and the runner's first step launching Code on codex with it.
    fn assert_loop_back_resume_routed(root: &Path, phase: PhaseId) {
        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "{handoffs:?}");
        assert_eq!(handoffs[0]["reason"], "utilization", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["stage"], "code", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["from_agent"], "claude", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["to_agent"], "codex", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["utilization"], 0.95, "{}", handoffs[0]);
        assert_eq!(handoffs[0]["threshold"], 0.9, "{}", handoffs[0]);
        let transitions = events_named(root, "transition");
        assert!(
            transitions.is_empty(),
            "the loop-back resume advances nowhere: {transitions:?}"
        );
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            (reloaded.stage, reloaded.agent),
            (Stage::Code, AgentKind::Codex)
        );
        assert!(!reloaded.stopped);
        assert_eq!(
            reloaded.until_halt_target, None,
            "IN-07: the loop-back resume uses up its Code target"
        );
        assert_eq!(reloaded.fallback_spent, vec![AgentKind::Claude]);
        assert!(reloaded.fallback_agents.is_empty());
        assert_eq!(reloaded.code_fix, Some(prompt::FixType::StaleReverify));
        assert_eq!(reloaded.code_fix_report, Some(stale_reverify_report()));
        assert_eq!(
            reloaded.handoff_note,
            Some(HandoffNote::new(
                AgentKind::Claude,
                prompt::HandoffCause::Utilization
            )),
            "the handoff note survives the final commit"
        );
        let (launched, probe) = first_step_after_resume(root, phase);
        assert_eq!(probe, vec![(Stage::Code, AgentKind::Codex)]);
        assert_eq!(launched.code_fix, Some(prompt::FixType::StaleReverify));
    }

    /// The one `capture_archived` event's `(stage, to_stage)`.
    fn the_archived_capture(root: &Path) -> (serde_json::Value, serde_json::Value) {
        let archived = events_named(root, "capture_archived");
        let [archived] = archived.as_slice() else {
            panic!("resume archived one capture: {archived:?}");
        };
        (archived["stage"].clone(), archived["to_stage"].clone())
    }

    /// FAIL-02 (D-08, D-09, review WR-01): a pause at the loop-back from Validate to
    /// Code, then `resume` without `--agent`: the relaunched Code fix pass is a new
    /// pass, a boundary, so it routes on the finished Validate capture's 0.95 against
    /// 0.9, as the same loop-back without a pause does. Code launches on codex with the
    /// fix kept, no `transition` is recorded, and the capture is archived as Validate's.
    #[test]
    fn a_resume_after_a_loop_back_pause_routes_code_on_utilization() {
        const NAME: &str = "pipeline_launch::tests::\
                            a_resume_after_a_loop_back_pause_routes_code_on_utilization";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6144);
        halt_at_a_loop_back_pause(root, phase, Stage::Validate, &[AgentKind::Codex], 0.95);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        assert_loop_back_resume_routed(root, phase);
        assert_eq!(
            the_archived_capture(root),
            (serde_json::json!("validate"), serde_json::json!("code"))
        );
    }

    /// FAIL-02 (D-08, operator decision 2026-12-16): the same for a gate answer's
    /// re-verify loop-back at a Code gate, which a pause halts after Code completed:
    /// the resume routes Code to codex and archives the capture as Code's.
    #[test]
    fn a_resume_after_a_code_gate_loop_back_pause_routes_code_on_utilization() {
        const NAME: &str = "pipeline_launch::tests::\
                            a_resume_after_a_code_gate_loop_back_pause_routes_code_on_utilization";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6148);
        halt_at_a_loop_back_pause(root, phase, Stage::Code, &[AgentKind::Codex], 0.95);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        assert_loop_back_resume_routed(root, phase);
        assert_eq!(
            the_archived_capture(root),
            (serde_json::json!("code"), serde_json::json!("code"))
        );
    }

    /// Control (D-09): at 0.89 against 0.9 the loop-back resume relaunches Code on
    /// claude with the fix pass, and the rotation stays unused.
    #[test]
    fn a_loop_back_pause_resume_below_the_threshold_stays() {
        const NAME: &str =
            "pipeline_launch::tests::a_loop_back_pause_resume_below_the_threshold_stays";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6145);
        halt_at_a_loop_back_pause(root, phase, Stage::Validate, &[AgentKind::Codex], 0.89);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "below the threshold the run stays"
        );
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            (reloaded.stage, reloaded.agent),
            (Stage::Code, AgentKind::Claude)
        );
        assert_eq!(reloaded.fallback_agents, vec![AgentKind::Codex]);
        assert!(reloaded.fallback_spent.is_empty());
        assert_eq!(reloaded.code_fix, Some(prompt::FixType::StaleReverify));
    }

    /// Control (D-08 never mid-stage; 55-11 review round 1 item 6): a pause that halted
    /// before a same-stage relaunch of Code (`pause_before_relaunch`), written over the
    /// Code target a resumed loop-back pause leaves in the state, resumes without
    /// routing, whatever the capture reads.
    #[test]
    fn a_same_stage_pause_resume_never_routes_on_utilization() {
        const NAME: &str =
            "pipeline_launch::tests::a_same_stage_pause_resume_never_routes_on_utilization";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6146);
        let mut state =
            a_run_with_a_pause_pending_at(root, phase, Stage::Code, &[AgentKind::Codex], 0.95);
        workflow::update_state(root, phase, |s| {
            s.until_halt_target = Some(Stage::Code);
            Ok::<_, CliError>(())
        })
        .unwrap();
        let halted =
            crate::pipeline_gate::pause_before_relaunch(root, &mut state, Stage::Code).unwrap();
        assert!(halted, "the pending pause halts before the relaunch");
        let premise = workflow::load_state(root, phase).unwrap();
        assert_eq!(premise.stage, Stage::Code);
        assert_eq!(
            crate::pipeline_gate::paused_after(&premise),
            Some(Stage::Code)
        );
        assert_eq!(
            premise.until_halt_target, None,
            "the same-stage halt records no target"
        );

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "a same-stage resume does not route"
        );
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            (reloaded.stage, reloaded.agent),
            (Stage::Code, AgentKind::Claude)
        );
        assert_eq!(reloaded.fallback_agents, vec![AgentKind::Codex]);
    }

    /// Operator Q2 (2026-12-15) at the loop-back resume: over the threshold with rotation
    /// `[codex, pi]` and neither on the PATH, the resume is refused before any write,
    /// naming the exhausted rotation, the reading, the threshold and `devflow resume
    /// --phase N --agent claude`. Each member is refused once at Code, nothing is handed
    /// off or advanced, the state file is unchanged and nothing is launched.
    #[test]
    fn a_loop_back_pause_resume_with_every_member_refused_changes_nothing() {
        const NAME: &str = "pipeline_launch::tests::\
                            a_loop_back_pause_resume_with_every_member_refused_changes_nothing";
        enter_agent_free_child!(NAME, "claude");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6147);
        halt_at_a_loop_back_pause(
            root,
            phase,
            Stage::Validate,
            &[AgentKind::Codex, AgentKind::Pi],
            0.95,
        );
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        let err = result
            .expect_err("a loop-back resume with every member refused is refused")
            .to_string();

        for part in [
            "the fallback rotation is exhausted (spent: none; refused: codex, pi)".to_string(),
            "0.95".to_string(),
            "0.90".to_string(),
            format!("devflow resume --phase {phase} --agent claude"),
        ] {
            assert!(err.contains(&part), "`{part}` is not in: {err}");
        }
        let refused = events_named(root, "agent_handoff_refused");
        let targets: Vec<&serde_json::Value> =
            refused.iter().map(|event| &event["to_agent"]).collect();
        assert_eq!(targets, ["codex", "pi"], "{refused:?}");
        for event in &refused {
            assert_eq!(event["stage"], "code", "{event}");
        }
        assert!(events_named(root, "agent_handoff").is_empty(), "no handoff");
        assert!(
            events_named(root, "transition").is_empty(),
            "nothing advanced"
        );
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "a refused resume changes nothing: {err}"
        );
        assert!(
            crate::service::double::launched_units().is_empty(),
            "nothing launched"
        );
    }

    /// A `pi` stub whose `pi auth check` answers ready on its first call and not ready
    /// on every later one, appending one line per call to `pi-auth-calls` beside itself.
    const PI_READY_ONCE_STUB: &str = "#!/bin/sh\ncase \"$1\" in\n  auth)\n    \
        calls=\"${0%/*}/pi-auth-calls\"\n    \
        if [ -e \"$calls\" ]; then\n      echo call >> \"$calls\"\n      \
        printf '%s\\n' '{\"status\":\"not_ready\"}'\n      exit 1\n    fi\n    \
        echo call >> \"$calls\"\n    printf '%s\\n' '{\"status\":\"ready\"}'\n    exit 0 ;;\n\
        esac\nexit 0\n";

    /// A `pi` stub whose `pi auth check` answers ready on its first call and hangs (60 s)
    /// on every later one, appending one line per call to `pi-auth-calls` beside itself.
    const PI_READY_ONCE_THEN_HUNG_STUB: &str = "#!/bin/sh\ncase \"$1\" in\n  auth)\n    \
        calls=\"${0%/*}/pi-auth-calls\"\n    \
        if [ -e \"$calls\" ]; then\n      echo call >> \"$calls\"\n      \
        exec sleep 60\n    fi\n    \
        echo call >> \"$calls\"\n    printf '%s\\n' '{\"status\":\"ready\"}'\n    exit 0 ;;\n\
        esac\nexit 0\n";

    /// A `pi` stub whose `pi auth check` answers not ready at once: an unhealthy agent,
    /// not a hung check.
    const PI_NOT_READY_STUB: &str = "#!/bin/sh\ncase \"$1\" in\n  \
        auth) printf '%s\\n' '{\"status\":\"not_ready\"}'; exit 1 ;;\nesac\nexit 0\n";

    /// Review round 1 item 7 (T-55-30): the advance and the utilization handoff are one
    /// write, with each member checked once, immediately before it. pi answers ready
    /// only on its first health check, so a resume that checked it twice would refuse
    /// after advancing. The state on disk right after the handoff commit already reads
    /// Code, pi and no `--until` cap; `transition` precedes `agent_handoff`; and the
    /// parent half counts exactly one health check.
    #[test]
    fn a_utilization_handoff_on_resume_advances_and_hands_off_in_one_write() {
        const NAME: &str = "pipeline_launch::tests::\
                            a_utilization_handoff_on_resume_advances_and_hands_off_in_one_write";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("claude");
            devflow_core::test_support::write_executable(
                &path_dir.path().join("pi"),
                PI_READY_ONCE_STUB,
            );
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            let calls =
                std::fs::read_to_string(path_dir.path().join("pi-auth-calls")).unwrap_or_default();
            assert_eq!(calls.lines().count(), 1, "pi was checked once: {calls:?}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6133);
        save_until_plan_halt_at(root, phase, &[AgentKind::Pi], 0.95);
        let snapshot = snapshot_after_handoff(root, phase);
        let state = workflow::load_state(root, phase).unwrap();

        let result = resume_loaded(root, phase, state, None, vec![], false, false);

        let between = snapshot
            .borrow_mut()
            .take()
            .expect("the hook ran after the handoff");
        result.expect("the resume hands Code to pi");
        assert_eq!(
            between.stage,
            Stage::Code,
            "the advance is in the handoff's write"
        );
        assert_eq!(between.agent, AgentKind::Pi, "the handoff committed");
        assert_eq!(
            between.stop_until, None,
            "the fired cap is spent in the same write"
        );
        let moved_at = first_event_at(root, "transition");
        let handed_at = first_event_at(root, "agent_handoff");
        assert!(
            moved_at.is_some() && moved_at < handed_at,
            "the transition precedes the handoff: {moved_at:?} {handed_at:?}"
        );
        assert_eq!(
            events_named(root, "agent_handoff")[0]["reason"],
            "utilization"
        );
    }

    /// #584 item 10: a re-arming resume that routes on utilization checks a
    /// `--fallback-agent` member twice: once arming the list (as on `start`), once at
    /// the hop. pi answers ready only to the first, so the hop passes it over and the
    /// resume is refused with nothing written. The parent half counts the two checks.
    #[test]
    fn a_rearmed_member_is_checked_at_arming_and_at_the_hop() {
        const NAME: &str =
            "pipeline_launch::tests::a_rearmed_member_is_checked_at_arming_and_at_the_hop";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("claude");
            devflow_core::test_support::write_executable(
                &path_dir.path().join("pi"),
                PI_READY_ONCE_STUB,
            );
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            let calls =
                std::fs::read_to_string(path_dir.path().join("pi-auth-calls")).unwrap_or_default();
            assert_eq!(calls.lines().count(), 2, "arming and hop checks: {calls:?}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6194);
        save_until_plan_halt_at(root, phase, &[], 0.95);
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();
        let state = workflow::load_state(root, phase).unwrap();

        let err = resume_loaded(root, phase, state, None, vec![AgentKind::Pi], false, false)
            .expect_err("the hop refuses pi")
            .to_string();

        assert!(err.contains("nothing was changed"), "{err}");
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "nothing was written"
        );
        assert!(
            events_named(root, "transition").is_empty(),
            "nothing advanced"
        );
        assert_eq!(
            events_named(root, "agent_handoff_refused").len(),
            1,
            "pi was passed over"
        );
    }

    /// IN-01: `resume --agent claude` on a run whose next stage would have routed on
    /// utilization (0.95 against 0.9, codex unused) says the flag kept the run on claude
    /// past the utilization check, not that it changed nothing. Control: under the
    /// threshold the note says nothing changed.
    #[test]
    fn a_same_agent_resume_past_a_utilization_check_says_so() {
        const NAME: &str =
            "pipeline_launch::tests::a_same_agent_resume_past_a_utilization_check_says_so";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("claude");
            add_agent_stub(path_dir.path(), "codex");
            let output = crate::test_support::run_hermetic_test_in_child(
                NAME,
                path_dir.path(),
                &[("RUST_TEST_NOCAPTURE", std::ffi::OsStr::new("1"))],
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success(),
                "the child failed\n{stdout}\n{stderr}"
            );
            let past = same_agent_resume_note(AgentKind::Claude, false, true);
            let nothing = same_agent_resume_note(AgentKind::Claude, false, false);
            assert_eq!(stderr.matches(&past).count(), 1, "{stderr}");
            assert_eq!(stderr.matches(&nothing).count(), 1, "control: {stderr}");
            return;
        }
        for (number, utilization) in [(6195, 0.95), (6196, 0.5)] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let phase = PhaseId::new(number);
            save_until_plan_halt_at(root, phase, &[AgentKind::Codex], utilization);
            let state = workflow::load_state(root, phase).unwrap();
            resume_loaded(
                root,
                phase,
                state,
                Some(AgentKind::Claude),
                vec![],
                false,
                false,
            )
            .expect("the resume stays on claude");
        }
    }

    /// The rotation notice a resume that leaves codex on the run prints, for `members`.
    fn notice_after_codex(members: &[AgentKind]) -> String {
        let mut notice = Vec::new();
        print_rotation_notice_to(&mut notice, members, AgentKind::Codex);
        String::from_utf8(notice).unwrap()
    }

    /// D-02, D-03 (#299), D-08 and review round 1 items 7 and 8: a resume with
    /// `--fallback-agent` routes on the rotation it leaves armed, in one commit with its
    /// re-arm and the target's removal. (a) No saved rotation, `--fallback-agent codex`:
    /// Code goes to codex and nothing is left. (b) Saved `[pi]`, `--fallback-agent codex
    /// --fallback-agent pi`: the hop takes codex, the re-armed rotation's first member,
    /// not the saved pi, and pi is left. The run's agent is never in its own rotation,
    /// and the parent half finds each rotation notice on the child's stderr, printed from
    /// the rotation the state holds.
    #[test]
    fn a_rearming_resume_routes_on_the_new_rotation_in_one_commit() {
        const NAME: &str =
            "pipeline_launch::tests::a_rearming_resume_routes_on_the_new_rotation_in_one_commit";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("claude");
            add_agent_stub(path_dir.path(), "codex");
            devflow_core::test_support::write_executable(
                &path_dir.path().join("pi"),
                PI_READY_STUB,
            );
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            let stderr = String::from_utf8_lossy(&output.stderr);
            for notice in [
                notice_after_codex(&[]),
                notice_after_codex(&[AgentKind::Pi]),
            ] {
                assert!(
                    stderr.contains(notice.trim_end()),
                    "`{}` is not on the child's stderr:\n{stderr}",
                    notice.trim_end()
                );
            }
            assert!(
                !stderr.contains("fallback rotation after codex: codex"),
                "no notice names codex as its own member:\n{stderr}"
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6134);
        save_until_plan_halt_at(root, phase, &[], 0.95);
        let snapshot = snapshot_after_handoff(root, phase);

        let result = resume_with_fallback(root, phase, None, vec![AgentKind::Codex], false, false);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let between = snapshot
            .borrow_mut()
            .take()
            .expect("the hook ran after the handoff");
        assert_eq!(
            (between.stage, between.agent, between.fallback_agents),
            (Stage::Code, AgentKind::Codex, vec![]),
            "the advance, the handoff, the re-arm and codex's removal are one write"
        );
        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "{handoffs:?}");
        assert_eq!(handoffs[0]["reason"], "utilization", "{}", handoffs[0]);
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert!(reloaded.fallback_agents.is_empty());
        assert_eq!(reloaded.fallback_spent, vec![AgentKind::Claude]);

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6135);
        save_until_plan_halt_at(root, phase, &[AgentKind::Pi], 0.95);
        let snapshot = snapshot_after_handoff(root, phase);

        let result = resume_with_fallback(
            root,
            phase,
            None,
            vec![AgentKind::Codex, AgentKind::Pi],
            false,
            false,
        );
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let between = snapshot
            .borrow_mut()
            .take()
            .expect("the hook ran after the handoff");
        assert_eq!(
            (between.agent, between.fallback_agents.clone()),
            (AgentKind::Codex, vec![AgentKind::Pi]),
            "the hop takes the re-armed rotation's first member"
        );
        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs[0]["to_agent"], "codex", "{}", handoffs[0]);
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert_eq!(reloaded.fallback_agents, vec![AgentKind::Pi]);
        assert!(!reloaded.fallback_agents.contains(&reloaded.agent));
    }

    /// Operator Q2, confirmed 2026-12-15 for a resume: over the threshold with rotation
    /// `[codex, pi]` and neither on the PATH, the foreground resume cannot open the plain
    /// gate, so it is refused before any write, naming the exhausted rotation, the
    /// reading, the threshold and `devflow resume --phase N --agent claude`. Each member
    /// is refused once, no `transition` is recorded, the state file is unchanged and
    /// nothing is launched.
    #[test]
    fn a_resume_whose_every_member_is_refused_is_refused_before_any_write() {
        const NAME: &str = "pipeline_launch::tests::\
                            a_resume_whose_every_member_is_refused_is_refused_before_any_write";
        enter_agent_free_child!(NAME, "claude");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6136);
        save_until_plan_halt_at(root, phase, &[AgentKind::Codex, AgentKind::Pi], 0.95);
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        let err = result
            .expect_err("a resume with every member refused is refused")
            .to_string();

        for part in [
            "the fallback rotation is exhausted (spent: none; refused: codex, pi)".to_string(),
            "0.95".to_string(),
            "0.90".to_string(),
            format!("devflow resume --phase {phase} --agent claude"),
        ] {
            assert!(err.contains(&part), "`{part}` is not in: {err}");
        }
        let refused = events_named(root, "agent_handoff_refused");
        let targets: Vec<&serde_json::Value> =
            refused.iter().map(|event| &event["to_agent"]).collect();
        assert_eq!(targets, ["codex", "pi"], "{refused:?}");
        assert!(
            events_named(root, "transition").is_empty(),
            "nothing advanced"
        );
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "a refused resume changes nothing: {err}"
        );
        assert!(
            crate::service::double::launched_units().is_empty(),
            "nothing launched"
        );
    }

    /// Control (D-08): `resume --agent claude` names the agent, so it never routes on
    /// utilization: Code launches on claude with codex still unused.
    #[test]
    fn resume_with_an_agent_does_not_route_on_utilization() {
        const NAME: &str =
            "pipeline_launch::tests::resume_with_an_agent_does_not_route_on_utilization";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6137);
        save_until_plan_halt_at(root, phase, &[AgentKind::Codex], 0.95);

        let result = resume(root, phase, Some(AgentKind::Claude));
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        assert!(events_named(root, "agent_handoff").is_empty(), "no handoff");
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            (reloaded.stage, reloaded.agent),
            (Stage::Code, AgentKind::Claude)
        );
        assert_eq!(reloaded.fallback_agents, vec![AgentKind::Codex]);
    }

    /// D-08: an invalid `rotate_at_utilization` refuses `resume` naming the key, with
    /// nothing written and nothing launched.
    #[test]
    fn a_bad_rotation_threshold_refuses_resume() {
        const NAME: &str = "pipeline_launch::tests::a_bad_rotation_threshold_refuses_resume";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6138);
        save_until_plan_halt_at(root, phase, &[AgentKind::Codex], 0.95);
        write_rotate_at_utilization(root, "1.5");
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        let err = result
            .expect_err("a bad threshold refuses the resume")
            .to_string();

        assert!(
            err.contains("rotate_at_utilization"),
            "names the key: {err}"
        );
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "nothing was written: {err}"
        );
        assert!(
            crate::service::double::launched_units().is_empty(),
            "nothing launched"
        );
    }

    /// The notify command a refusal test saves, and the different one its child's
    /// environment carries: a refused resume must leave the saved one in place.
    const SAVED_NOTIFY: &str = "old";
    const ENV_NOTIFY: &str = "new";

    /// Operator answer Q4 (2026-12-14, supersedes 51 D-02's refusal): `resume --agent
    /// codex` on a run whose unused rotation is `[codex, pi]` hands off to codex, with
    /// the reason `resume --agent`, and the handoff's own commit drops codex from the
    /// unused rotation.
    #[test]
    fn resume_agent_onto_an_unused_rotation_member_drops_it() {
        const NAME: &str =
            "pipeline_launch::tests::resume_agent_onto_an_unused_rotation_member_drops_it";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5146);
        save_stopped_code_run(root, phase, &[AgentKind::Codex, AgentKind::Pi], &[]);

        let snapshot: std::rc::Rc<std::cell::RefCell<Option<State>>> = std::rc::Rc::default();
        let seen = std::rc::Rc::clone(&snapshot);
        let hook_root = root.to_path_buf();
        set_after_handoff(move || {
            *seen.borrow_mut() = Some(workflow::load_state(&hook_root, phase).unwrap());
        });

        let result =
            resume_with_fallback(root, phase, Some(AgentKind::Codex), vec![], false, false);
        let _runners = crate::service::double::LaunchedRunners;
        result.expect("--agent onto an unused rotation member is a handoff");

        let between = snapshot
            .borrow_mut()
            .take()
            .expect("the hook ran after the handoff");
        assert_eq!(
            (between.agent, between.fallback_agents),
            (AgentKind::Codex, vec![AgentKind::Pi]),
            "the handoff's commit drops its target from the rotation"
        );
        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "one handoff: {handoffs:?}");
        assert_eq!(handoffs[0]["to_agent"], "codex", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["reason"], "resume --agent", "{}", handoffs[0]);
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert_eq!(reloaded.fallback_agents, vec![AgentKind::Pi]);
        assert!(
            reloaded.fallback_spent.is_empty(),
            "an operator's --agent is not a rate-limit hop"
        );
    }

    /// FAIL-01 (D-03): `resume --fallback-agent codex --fallback-agent pi` replaces the
    /// unused rotation (not appends to it) and keeps the run's hop history. Second
    /// fixture: `--fallback-agent claude` on the same shape names the run's own agent and
    /// is refused before any write.
    #[test]
    fn resume_fallback_agents_replace_the_unused_rotation() {
        const NAME: &str =
            "pipeline_launch::tests::resume_fallback_agents_replace_the_unused_rotation";
        if parent_of_a_claude_codex_and_pi_child(NAME) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5149);
        save_stopped_code_run(root, phase, &[AgentKind::Pi], &[AgentKind::Codex]);

        let result = resume_with_fallback(
            root,
            phase,
            None,
            vec![AgentKind::Codex, AgentKind::Pi],
            false,
            false,
        );
        let _runners = crate::service::double::LaunchedRunners;
        result.expect("the replacement rotation is accepted");
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            reloaded.fallback_agents,
            vec![AgentKind::Codex, AgentKind::Pi],
            "replaced, in the flags' order, not appended"
        );
        assert_eq!(reloaded.fallback_spent, vec![AgentKind::Codex]);

        let refused_dir = tempfile::tempdir().unwrap();
        let refused_root = refused_dir.path();
        let refused_phase = PhaseId::new(5150);
        let saved = save_stopped_code_run(
            refused_root,
            refused_phase,
            &[AgentKind::Pi],
            &[AgentKind::Codex],
        );
        let err = resume_with_fallback(
            refused_root,
            refused_phase,
            None,
            vec![AgentKind::Claude],
            false,
            false,
        )
        .expect_err("a rotation naming the run's own agent is refused")
        .to_string();
        assert!(
            err.contains("run's own agent (claude)"),
            "names the run's own agent: {err}"
        );
        let unchanged = workflow::load_state(refused_root, refused_phase).unwrap();
        assert_eq!(
            (
                unchanged.fallback_agents,
                unchanged.fallback_spent,
                unchanged.stopped
            ),
            (saved.fallback_agents, saved.fallback_spent, true),
            "a refused resume writes nothing"
        );
    }

    /// D-02 through `resume --fallback-agent`: a fallback equal to the run's agent is
    /// refused before any write, the notify command included (review B-3).
    #[test]
    fn resume_refuses_a_fallback_equal_to_the_run_agent_before_any_write() {
        const NAME: &str = "pipeline_launch::tests::\
                            resume_refuses_a_fallback_equal_to_the_run_agent_before_any_write";
        if parent_of_a_claude_and_codex_child(
            NAME,
            &[(
                devflow_core::gates::GATE_NOTIFY_CMD_ENV,
                std::ffi::OsStr::new(ENV_NOTIFY),
            )],
        ) {
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5147);
        let mut state = save_stopped_code_run(root, phase, &[], &[]);
        state.gate_notify_cmd = Some(SAVED_NOTIFY.to_string());
        workflow::save_state(&state).unwrap();

        let result = resume_with_fallback(root, phase, None, vec![AgentKind::Claude], false, false);
        let reloaded = workflow::load_state(root, phase).unwrap();
        let err = result
            .expect_err("a fallback equal to the run's agent is refused")
            .to_string();

        assert!(
            err.contains("--fallback-agent claude"),
            "names the fallback: {err}"
        );
        assert!(
            err.contains("run's own agent (claude)"),
            "names the agent: {err}"
        );
        assert_eq!(reloaded.gate_notify_cmd.as_deref(), Some(SAVED_NOTIFY));
        assert_eq!(reloaded.agent, AgentKind::Claude);
        assert!(reloaded.fallback_agents.is_empty());
        assert!(reloaded.fallback_spent.is_empty());
        assert!(reloaded.stopped);
    }

    /// Regression for 44-CORE-REVIEW-FINDINGS.md finding 2a: `resume` clears
    /// and persists `stopped`/`stop_reason`/`stop_until` BEFORE calling
    /// `launch_stage` (needed so a reload mid-relaunch already sees the
    /// phase as active — D-15/999.60). If `launch_stage` then fails outright
    /// — here, the agent binary is simply missing — that save must not be
    /// left standing: a state file claiming `stopped: false` with nothing
    /// actually running reads as a run that never stopped. `resume` must
    /// re-mark the phase `stopped` (with a reason) on this failure path, not
    /// leave it looking falsely active.
    ///
    /// The unrunnable-agent window runs in a CHILD process
    /// ([`run_test_without_git`], 46-06 / review finding C-01) so the emptied
    /// `PATH` is invisible to every sibling test; the fixture stays in the
    /// parent because building it shells out to `git`.
    #[test]
    fn resume_re_marks_stopped_when_launch_stage_fails_outright() {
        const NAME: &str = "pipeline_launch::tests::\
                            resume_re_marks_stopped_when_launch_stage_fails_outright";
        let phase = PhaseId::new(82);

        if let Some(root) = child_no_git_root() {
            // CHILD half: `PATH` is an empty directory, so no `claude` binary
            // is resolvable anywhere on it and `ensure_agent_binary` inside
            // `launch_stage` fails deterministically regardless of what is
            // installed on the host running this test.
            let err = resume(&root, phase, None).unwrap_err();
            assert!(err.to_string().contains("not found"), "{err}");
            let reloaded = workflow::load_state(&root, phase).unwrap();
            assert!(
                reloaded.stopped,
                "a failed resume must leave the phase marked stopped, not a false-active zombie"
            );
            assert!(reloaded.stop_reason.is_some_and(|r| r.contains("claude")));
            return;
        }

        // PARENT half: `init_repo` and `save_state` both need a working
        // `git`, so the fixture cannot move across the process boundary.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.stopped = true;
        state.stop_reason = Some("rate limited".to_string());
        workflow::save_state(&state).unwrap();

        let out = run_test_without_git(NAME, root);
        assert_child_ran_exactly_one_passing_test(&out, NAME);
    }

    /// D-01/D-06 regression: a Code-stage `Unknown` outcome (Layer 3's
    /// "process gone but commits exist" case) must route through
    /// `handle_stage_failure`'s never-silent gate, never
    /// `transition(.., Stage::Validate)`. Drives a real `advance()` on a
    /// scoped thread, polling for the Code gate file (not a Validate one) to
    /// prove the dispatch never took the success/Advance arm.
    #[test]
    fn code_unknown_does_not_transition_to_validate() {
        const NAME: &str = "pipeline_launch::tests::code_unknown_does_not_transition_to_validate";
        enter_agent_free_child!(NAME, "claude");
        assert!(
            std::env::var_os(devflow_core::test_support::CHILD_TEST_ENV).is_some(),
            "abort-fixture test must run in a child with an agent-free PATH (999.80)"
        );
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(72);
        let branch = format!("feature/phase-{padded}", padded = phase.padded());
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .status()
                    .unwrap()
                    .success(),
                "git {args:?} failed"
            );
        };
        git(&["checkout", "-q", "-b", &branch, "develop"]);
        std::fs::write(root.join("work.txt"), "wip\n").unwrap();
        git(&["add", "work.txt"]);
        git(&["commit", "-q", "-m", "wip commit"]);
        git(&["checkout", "-q", "develop"]);

        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        let code_gate = Gates::gate_path(root, phase, Stage::Code);
        let validate_gate = Gates::gate_path(root, phase, Stage::Validate);

        std::thread::scope(|scope| {
            scope.spawn(|| {
                advance_for_stage(root, phase, Some(Stage::Code)).unwrap();
            });

            let mut seen = false;
            for _ in 0..150 {
                if code_gate.exists() {
                    seen = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(
                seen,
                "an Unknown Code outcome must fire a never-silent gate, not advance silently"
            );
            assert!(
                !validate_gate.exists(),
                "an Unknown Code outcome must never transition to Validate"
            );

            answer_open_gate(
                root,
                phase,
                Stage::Code,
                &serde_json::from_str(
                    r#"{"approved":false,"abort":true,"note":"abort: test cleanup","responded_by":"test"}"#,
                )
                .unwrap(),
            )
            .unwrap();
        });
    }

    /// D-10: `advance_evaluated` emits `status` via `AgentStatus::as_wire_str()`
    /// (never the Debug-lowercase formatter that collapses `ResourceKilled`
    /// into `resourcekilled`) and carries the `decided_by_layer` evidence
    /// field.
    #[test]
    fn advance_evaluated_emits_wire_status_and_decided_by_layer_for_resource_killed() {
        const NAME: &str = "pipeline_launch::tests::advance_evaluated_emits_wire_status_and_decided_by_layer_for_resource_killed";
        enter_agent_free_child!(NAME, "claude");
        assert!(
            std::env::var_os(devflow_core::test_support::CHILD_TEST_ENV).is_some(),
            "abort-fixture test must run in a child with an agent-free PATH (999.80)"
        );
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(78);
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        std::fs::write(agent_result::exit_code_path(root, phase), "137").unwrap();

        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        preanswer_gate(
            root,
            phase,
            Stage::Code,
            &serde_json::from_str(
                r#"{"approved":false,"abort":true,"note":"abort: test cleanup","responded_by":"test"}"#,
            )
            .unwrap(),
        );

        advance_for_stage(root, phase, Some(Stage::Code)).unwrap();

        // advance_evaluated isn't the last event once the infra gate/abort
        // path runs, so read the raw log and find it by name rather than
        // using `last_event_for_phase`.
        let contents = std::fs::read_to_string(events::events_path(root)).unwrap();
        let event = contents
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find(|e| e["event"] == "advance_evaluated")
            .expect("advance_evaluated event recorded");
        assert_eq!(event["status"], "resource_killed");
        assert_ne!(event["status"], "resourcekilled");
        assert_eq!(event["decided_by_layer"], 2);
    }

    /// Collect every event of `kind` for the phase recorded in `root`'s
    /// event log, oldest-first.
    fn events_of_kind(root: &Path, kind: &str) -> Vec<serde_json::Value> {
        let contents = std::fs::read_to_string(events::events_path(root)).unwrap_or_default();
        contents
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|event| event["event"] == kind)
            .collect()
    }

    #[test]
    fn advance_refuses_when_the_saved_stage_moved_on() {
        const NAME: &str = "pipeline_launch::tests::advance_refuses_when_the_saved_stage_moved_on";
        enter_agent_free_child!(NAME, "claude");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(50);
        init_repo(root);
        write_unreported_failure_capture(root, phase);
        write_abort_gate_response(root, phase, Stage::Code);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        let state_path = workflow::state_path(root, phase);
        let before = std::fs::read(&state_path).unwrap();

        let err = advance_with(root, phase, Some(Stage::Plan))
            .expect_err("advance must reject a stage that has moved on");
        assert!(err.to_string().contains("stage mismatch"));
        assert_eq!(std::fs::read(&state_path).unwrap(), before);
        let failed = events_of_kind(root, "advance_failed");
        assert_eq!(failed.len(), 1, "one durable refusal event: {failed:?}");
        assert_eq!(failed[0]["reason"], "stage mismatch");
        assert_eq!(failed[0]["expected"], "plan");
        assert_eq!(failed[0]["actual"], "code");
    }

    #[test]
    fn advance_without_stage_proceeds_and_records_the_legacy_invocation() {
        const NAME: &str = "pipeline_launch::tests::advance_without_stage_proceeds_and_records_the_legacy_invocation";
        enter_agent_free_child!(NAME, "claude");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(51);
        init_repo(root);
        write_unreported_failure_capture(root, phase);
        write_abort_gate_response(root, phase, Stage::Code);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        advance_with(root, phase, None).unwrap();
        assert_eq!(events_of_kind(root, "advance_stage_unbound").len(), 1);
    }

    #[test]
    fn existing_advance_test_callers_pass_their_fixture_stage() {
        const NAME: &str =
            "pipeline_launch::tests::existing_advance_test_callers_pass_their_fixture_stage";
        enter_agent_free_child!(NAME, "claude");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(52);
        init_repo(root);
        write_unreported_failure_capture(root, phase);
        write_abort_gate_response(root, phase, Stage::Code);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        advance_with(root, phase, Some(Stage::Code)).unwrap();
        assert!(events_of_kind(root, "advance_failed").is_empty());
        assert!(events_of_kind(root, "advance_stage_unbound").is_empty());
    }

    // ---- D-15 delivery-canary gate (31-03) ------------------------------
    //
    // Every case below except the last drives the gate with an INJECTED
    // outcome rather than the real `ClaudeCanaryLauncher`, and that bounds
    // what they establish. They prove the GATE's wiring — once per run,
    // stream path only, refuse on both failure modes, persist, emit. They
    // prove nothing at all about whether the real `claude` CLI still
    // delivers background-task notifications; only plan 31-05's acceptance
    // run against the real CLI can establish that.

    /// A canary stand-in that records how many times it was asked to run.
    fn counting_canary(
        calls: &std::cell::Cell<usize>,
        outcome: canary::CanaryOutcome,
    ) -> impl FnOnce() -> canary::CanaryOutcome + '_ {
        move || {
            calls.set(calls.get() + 1);
            outcome
        }
    }

    fn canary_state(root: &Path, phase: PhaseId) -> State {
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        state
    }

    /// D-15: the guard runs ONCE PER RUN. A canary that re-ran at every stage
    /// transition would re-spend a real throwaway agent invocation each time —
    /// the symptom 31-RESEARCH Pitfall 5 names for a guard that landed in the
    /// per-stage `preflight` hook instead of here.
    #[test]
    fn canary_runs_once_per_run() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(120);
        let mut state = canary_state(root, phase);
        let calls = std::cell::Cell::new(0usize);

        canary_gate(
            &mut state,
            true,
            counting_canary(&calls, canary::CanaryOutcome::Confirmed),
        )
        .unwrap();
        assert_eq!(
            calls.get(),
            1,
            "the first launch of a run must run the guard"
        );
        assert_eq!(state.canary, Some(canary::CanaryOutcome::Confirmed));

        canary_gate(
            &mut state,
            true,
            counting_canary(&calls, canary::CanaryOutcome::Confirmed),
        )
        .unwrap();
        assert_eq!(
            calls.get(),
            1,
            "a second stage launch in the same run must read the recorded outcome, \
             not re-spend an agent invocation"
        );

        // Negative control: the counter CAN reach 2. Without this, a
        // `counting_canary` that was never wired in at all would produce the
        // same reading as a correctly once-per-run guard.
        let mut fresh_run = canary_state(root, PhaseId::new(phase.major() + 1));
        canary_gate(
            &mut fresh_run,
            true,
            counting_canary(&calls, canary::CanaryOutcome::Confirmed),
        )
        .unwrap();
        assert_eq!(
            calls.get(),
            2,
            "a run with no recorded outcome must run the guard — if this fails, the \
             assertion above is measuring a closure that is never invoked"
        );
    }

    /// The guard protects one premise: that a live `stream-json` session is
    /// woken back up when a background task finishes. A launch that resolved to
    /// the legacy single-document path does not rely on that premise.
    ///
    /// **The false-branch discriminator is the agent, NOT stage membership**
    /// (ROADMAP criterion 7): a capture-shape agent (Codex) at a stage that is on
    /// the stream path for Claude. A stage-membership premise would be destroyed by
    /// the rollout [`STREAM_JSON_STAGES`] sequences; the agent term survives full
    /// widening. Phase 52 removed the Claude legacy opt-out this test used before.
    #[test]
    fn canary_gate_only_applies_to_the_stream_launch_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(121);
        let mut state = canary_state(root, phase);
        // `Stage::Code` is on the stream path today and stays on it. The
        // variable under test is the agent, not the stage.
        state.stage = Stage::Code;
        state.agent = AgentKind::Codex;

        // Driven by the REAL predicate rather than a hardcoded `false`, so this
        // test tracks the rollout instead of a copy of it.
        let stream_launch = stream_launch_enabled(state.agent, state.stage);
        assert!(
            !stream_launch,
            "a capture-shape agent must be off the stream path for this test to mean anything"
        );
        // Negative control: the SAME stage under Claude DOES fire. Without this,
        // the reading above would be a constant rather than a discrimination — and
        // unlike a stage-membership control, this one cannot be invalidated by
        // widening.
        assert!(
            stream_launch_enabled(AgentKind::Claude, state.stage),
            "the same stage under Claude must be on the stream path, or the check above \
             is vacuous"
        );

        let calls = std::cell::Cell::new(0usize);
        // `Absent` deliberately: if the gate ran this canary at all, the call
        // below returns Err and the unwrap fails.
        canary_gate(
            &mut state,
            stream_launch,
            counting_canary(&calls, canary::CanaryOutcome::Absent),
        )
        .unwrap();

        assert_eq!(
            calls.get(),
            0,
            "a capture launch must not spend an agent invocation on a premise it never relies on"
        );
        assert_eq!(
            state.canary, None,
            "a launch that never ran the guard must not record an outcome for it"
        );
    }

    /// The other direction of the pair above: under Claude, the same fixture
    /// DOES run the guard and DOES record its outcome.
    ///
    /// The refusal half alone cannot distinguish "the gate correctly skipped a
    /// capture launch" from "the gate is wired to nothing". This is the case
    /// that must produce the opposite result, at the level of the gate's own
    /// effects rather than the predicate's return value.
    ///
    /// `Confirmed`, not `Absent`: the sibling test can use `Absent` only
    /// because its gate never invokes the canary at all. Here it does, and an
    /// `Absent` outcome would make `canary_gate` return `Err` and the `unwrap`
    /// below fail for a reason that has nothing to do with what is under test.
    #[test]
    fn canary_gate_still_fires_for_a_widened_stage_without_the_opt_out() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(123);
        let mut state = canary_state(root, phase);
        state.stage = Stage::Code;

        let stream_launch = stream_launch_enabled(state.agent, state.stage);
        assert!(
            stream_launch,
            "under Claude this stage must be on the stream path, or this test is \
             asserting the sibling test's case a second time"
        );

        let calls = std::cell::Cell::new(0usize);
        canary_gate(
            &mut state,
            stream_launch,
            counting_canary(&calls, canary::CanaryOutcome::Confirmed),
        )
        .unwrap();

        assert_eq!(
            calls.get(),
            1,
            "a stream launch with no recorded outcome must spend the guard exactly once"
        );
        assert_eq!(
            state.canary,
            Some(canary::CanaryOutcome::Confirmed),
            "a launch that ran the guard must persist what it found"
        );
    }

    /// D-15's refusal. Warning-and-proceeding was rejected (the warning scrolls
    /// past in unattended mode) and so was falling back to sequential dispatch
    /// (a silent capability downgrade).
    #[test]
    fn absent_canary_refuses_to_launch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(122);
        let mut state = canary_state(root, phase);
        workflow::save_state(&state).unwrap();

        let calls = std::cell::Cell::new(0usize);
        let err = canary_gate(
            &mut state,
            true,
            counting_canary(&calls, canary::CanaryOutcome::Absent),
        )
        .unwrap_err();

        let message = err.to_string();
        assert!(
            message.contains("ABSENT"),
            "the refusal must name which of the two failure modes occurred, got: {message}"
        );
        assert!(
            message.contains("multi-plan wave"),
            "the refusal must say WHICH guarantee is no longer backed by observed behaviour, \
             got: {message}"
        );

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            reloaded.canary,
            Some(canary::CanaryOutcome::Absent),
            "a refusal must still record what the guard found, or the next launch re-runs it"
        );
    }

    /// "The CLI could not be run" and "the CLI ran and the behaviour is gone"
    /// call for different operator action. A merged message would report a
    /// missing binary as a broken premise (T-31-12: the real risk this guard
    /// carries is a FALSE refusal).
    #[test]
    fn unverified_canary_refuses_to_launch_with_a_distinct_message() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let mut unverified_state = canary_state(root, PhaseId::new(123));
        let calls = std::cell::Cell::new(0usize);
        let unverified = canary_gate(
            &mut unverified_state,
            true,
            counting_canary(
                &calls,
                canary::CanaryOutcome::Unverified(
                    "could not run `claude`: No such file or directory (os error 2)".to_string(),
                ),
            ),
        )
        .unwrap_err()
        .to_string();

        assert!(
            unverified.contains("No such file or directory"),
            "the reason the guard could not run must reach the operator, got: {unverified}"
        );
        assert!(
            !unverified.contains("ABSENT"),
            "an unverified guard must NOT claim the behaviour is gone, got: {unverified}"
        );

        // The comparison that makes "distinct" a measurement rather than a
        // claim: the same gate, the other failure mode, a different message.
        let mut absent_state = canary_state(root, PhaseId::new(124));
        let absent = canary_gate(&mut absent_state, true, || canary::CanaryOutcome::Absent)
            .unwrap_err()
            .to_string();
        assert_ne!(
            unverified, absent,
            "the two failure modes must not render the same diagnosis"
        );
    }

    /// `recorded_canary_refusal` re-reads `canary_gate`'s decision without running a
    /// canary, so the two must agree on every recorded outcome: it is `Some` exactly when
    /// `canary_gate`, given the stream predicate `launch_stage_inner` computes for the
    /// same state, refuses. Enumerates every agent, stage and recorded outcome.
    /// With nothing recorded `canary_gate` runs a fresh canary, so the copy
    /// reports no recorded refusal; that case is asserted on its own. Control: the
    /// enumeration contains both an admitted and a refused launch, so agreement is not
    /// "both always say the same thing".
    #[test]
    fn recorded_canary_refusal_agrees_with_canary_gate_on_every_recorded_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let base = canary_state(root, PhaseId::new(126));

        let agents = [
            AgentKind::Claude,
            AgentKind::Codex,
            AgentKind::Pi,
            AgentKind::Antigravity,
        ];
        let stages = [Stage::Plan, Stage::Code, Stage::Validate];
        let outcomes = [
            canary::CanaryOutcome::Confirmed,
            canary::CanaryOutcome::Absent,
            canary::CanaryOutcome::Unverified("no binary".to_string()),
        ];
        let (mut admitted, mut refused) = (0usize, 0usize);
        for agent in agents {
            for stage in stages {
                let mut state = base.clone();
                state.agent = agent;
                state.stage = stage;
                state.canary = None;
                assert_eq!(
                    recorded_canary_refusal(&state),
                    None,
                    "nothing recorded: {agent} {stage}"
                );
                for outcome in &outcomes {
                    state.canary = Some(outcome.clone());
                    let stream = stream_launch_enabled(agent, stage);
                    let gate_refuses = canary_gate(&mut state.clone(), stream, || {
                        unreachable!("a recorded outcome is never re-run")
                    })
                    .is_err();
                    assert_eq!(
                        recorded_canary_refusal(&state).is_some(),
                        gate_refuses,
                        "{agent} {stage} {outcome:?}"
                    );
                    if gate_refuses {
                        refused += 1;
                    } else {
                        admitted += 1;
                    }
                }
            }
        }
        assert!(
            admitted > 0 && refused > 0,
            "control: admitted {admitted}, refused {refused}"
        );
    }

    /// D-15: every run carries evidence of what was verified when.
    #[test]
    fn canary_outcome_is_persisted_and_emitted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(125);
        let mut state = canary_state(root, phase);
        let calls = std::cell::Cell::new(0usize);

        canary_gate(
            &mut state,
            true,
            counting_canary(&calls, canary::CanaryOutcome::Confirmed),
        )
        .unwrap();

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            reloaded.canary,
            Some(canary::CanaryOutcome::Confirmed),
            "the outcome must survive to the next `devflow` process — each stage launch is one"
        );

        let log = std::fs::read_to_string(devflow_core::events::events_path(root)).unwrap();
        let line = log
            .lines()
            .find(|line| line.contains("claude_delivery_canary_confirmed"))
            .expect("the run's provenance must carry the canary outcome");
        let event: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(event["event"], "claude_delivery_canary_confirmed");
        assert!(phase.matches_json(event.get("phase")));

        // T-31-13: the PREFIX, exactly — never a whole token. An exact
        // comparison against the constant is what catches a later change that
        // swaps the field's value for the token itself.
        assert_eq!(
            event["token_prefix"],
            canary::TOKEN_PREFIX,
            "the payload must carry the token's prefix and nothing more"
        );
        assert_eq!(
            line.matches(canary::TOKEN_PREFIX).count(),
            1,
            "the prefix must appear exactly once — a second occurrence means a token leaked in"
        );
    }

    /// F4 (41-02 review): the canary outcome emission is agent-aware — an
    /// Antigravity run records `antigravity_delivery_canary_*`, never a
    /// Claude event, and reads `agy --version` rather than `claude --version`.
    #[test]
    fn antigravity_canary_outcome_emits_antigravity_provenance() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(126);
        let mut state = State::new(
            phase,
            AgentKind::Antigravity,
            Mode::Auto,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        let calls = std::cell::Cell::new(0usize);
        canary_gate(
            &mut state,
            true,
            counting_canary(&calls, canary::CanaryOutcome::Confirmed),
        )
        .unwrap();

        let log = std::fs::read_to_string(devflow_core::events::events_path(root)).unwrap();
        let line = log
            .lines()
            .find(|line| line.contains("antigravity_delivery_canary_confirmed"))
            .expect("an Antigravity run must emit the antigravity canary event");
        let event: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(event["event"], "antigravity_delivery_canary_confirmed");
        // Never a Claude event on an Antigravity run.
        assert!(
            !log.contains("claude_delivery_canary_"),
            "an Antigravity run must not record Claude canary provenance"
        );
    }

    /// The linkage the five gate tests above cannot show: that
    /// `launch_stage_inner` actually calls the gate, at the widened stage, with
    /// the REAL launcher bound. Runs against the `exit 0` stub `claude`, which
    /// produces an empty capture and therefore an honest `Absent` — no real
    /// agent invocation, and no claim about the real CLI's behaviour.
    #[test]
    fn launch_stage_inner_refuses_at_code_when_the_canary_cannot_confirm() {
        const NAME: &str = "pipeline_launch::tests::launch_stage_inner_refuses_at_code_when_the_canary_cannot_confirm";
        enter_agent_free_child!(NAME, "claude");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(126);
        let mut state = canary_state(root, phase);

        let result = launch_stage_inner(&mut state, None, None);
        // The refusal is meant to spawn nothing, but bind the guard anyway —
        // this test is worthless if it silently starts leaking monitors.

        let message = result
            .expect_err("a launch whose canary cannot confirm must not proceed")
            .to_string();
        assert!(
            message.contains("ABSENT"),
            "the launch path must surface the guard's own diagnosis, got: {message}"
        );
        assert_eq!(state.canary, Some(canary::CanaryOutcome::Absent));
        assert_eq!(
            stage_launched_count(root, phase),
            0,
            "a refused launch must emit no stage_launched event — nothing was launched"
        );
    }

    // The gate value is assembled from a const/format! rather than a bare
    // source literal (28-01's precedent) so this file itself never contains
    // the literal `gate="blocking-human"`.
    const HUMAN_GATE_VALUE_FOR_TEST: &str = "blocking-human";

    /// Write a synthetic phase's plan declaring a `blocking-human`
    /// checkpoint task, matching `verify::phase_plan_files`'s discovery
    /// pattern (`.planning/phases/{NN}-*/{NN}-*-PLAN.md`).
    fn write_declared_checkpoint_plan(root: &Path, phase: PhaseId) {
        let dir = root.join(".planning/phases").join(format!(
            "{padded}-checkpoint-fixture",
            padded = phase.padded()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let body = format!(
            "---\nphase: {phase}\n---\n\n<task type=\"checkpoint:human-verify\" gate=\"{HUMAN_GATE_VALUE_FOR_TEST}\">\n</task>\n"
        );
        std::fs::write(
            dir.join(format!("{padded}-01-PLAN.md", padded = phase.padded())),
            body,
        )
        .unwrap();
    }

    /// A capture whose `DEVFLOW_RESULT` marker fails but never reports the
    /// human-blocking `Gate:` literal — an ordinary failure, not a
    /// checkpoint.
    fn write_unreported_failure_capture(root: &Path, phase: PhaseId) {
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        std::fs::write(
            agent_result::stdout_path(root, phase),
            "DEVFLOW_RESULT: {\"status\": \"failed\", \"reason\": \"ordinary failure\"}\n",
        )
        .unwrap();
    }

    /// A capture whose only checkpoint signal is the declared marker field
    /// (49-REVIEW CR-01): no `Gate:` line anywhere, just
    /// `"checkpoint": "blocking-human"` on the final `DEVFLOW_RESULT`.
    fn write_marker_declared_checkpoint_capture(root: &Path, phase: PhaseId) {
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        let stdout = format!(
            "Plan 01 stopped at Task 1.\n\nDEVFLOW_RESULT: {{\"status\": \"failed\", \"checkpoint\": \"{HUMAN_GATE_VALUE_FOR_TEST}\", \"reason\": \"Task 1 needs a decision\"}}\n"
        );
        std::fs::write(agent_result::stdout_path(root, phase), stdout).unwrap();
    }

    /// A Claude stream capture whose first turn declares the blocking-human
    /// checkpoint on its marker and whose last turn, a wake-up, states nothing
    /// (#292), with a clean exit.
    fn write_checkpoint_then_silent_turn_capture(root: &Path, phase: PhaseId) {
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        let result_event = |text: &str| {
            serde_json::json!({
                "type": "result",
                "subtype": "success",
                "result": text,
                "session_id": "sess-silent-turn",
            })
            .to_string()
        };
        let init = serde_json::json!({"type": "system", "subtype": "init", "session_id": "sess-silent-turn"});
        let declared = result_event(&format!(
            "Plan 01 stopped at Task 1.\n\nDEVFLOW_RESULT: {{\"status\": \"failed\", \"checkpoint\": \"{HUMAN_GATE_VALUE_FOR_TEST}\"}}"
        ));
        let silent = result_event("Acknowledged; nothing to report.");
        std::fs::write(
            agent_result::stdout_path(root, phase),
            format!("{init}\n{declared}\n{silent}\n"),
        )
        .unwrap();
        std::fs::write(agent_result::exit_code_path(root, phase), "0\n").unwrap();
    }

    /// Pre-write a rejected gate response so `run_gate`'s poll (invoked by
    /// the fall-through path's `handle_stage_failure`) returns immediately
    /// instead of blocking — mirrors
    /// `advance_evaluated_emits_wire_status_and_decided_by_layer_for_resource_killed`'s
    /// fixture pattern.
    fn write_abort_gate_response(root: &Path, phase: PhaseId, stage: Stage) {
        assert!(
            std::env::var_os(devflow_core::test_support::CHILD_TEST_ENV).is_some(),
            "write_abort_gate_response must run inside a child test with an agent-free PATH (999.80)"
        );
        preanswer_gate(
            root,
            phase,
            stage,
            &serde_json::from_str(
                r#"{"approved":false,"abort":true,"note":"abort: test cleanup","responded_by":"test"}"#,
            )
            .unwrap(),
        );
    }

    /// A response in one of the three shapes `write_gate_response` documents.
    fn gate_response(approved: bool, note: Option<&str>) -> devflow_core::gates::GateResponse {
        devflow_core::gates::GateResponse {
            approved,
            abort: false,
            note: note.map(str::to_string),
            responded_by: Some("test".to_string()),
        }
    }

    /// An abort answer, the shape `devflow gate abort` writes.
    fn abort_response(note: &str) -> devflow_core::gates::GateResponse {
        devflow_core::gates::GateResponse {
            abort: true,
            ..gate_response(false, Some(note))
        }
    }

    /// Pre-answer the next gate at `stage` so its wait returns immediately.
    ///
    /// `GateAction::from_response` maps the three shapes by their fields:
    /// `abort` -> `Abort`; approved -> `Advance`; anything else -> `LoopBack`.
    fn preanswer_gate_response(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
        response: &devflow_core::gates::GateResponse,
    ) {
        assert!(
            std::env::var_os(devflow_core::test_support::CHILD_TEST_ENV).is_some(),
            "preanswer_gate_response must run inside a child test with an agent-free PATH (999.80)"
        );
        preanswer_gate(root, phase, stage, response);
    }

    /// Run `handler` on another thread until it opens `stage`'s gate, read the
    /// gate file's `gate_kind`, answer the gate with an abort and wait for
    /// `handler`.
    fn gate_kind_at_gate(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
        handler: impl FnOnce() + Send,
    ) -> serde_json::Value {
        const GATE_OPENS_WITHIN: Duration = Duration::from_secs(30);
        let gate_path = Gates::gate_path(root, phase, stage);
        std::thread::scope(|scope| {
            let waiter = scope.spawn(handler);
            let started = std::time::Instant::now();
            while !gate_path.exists() {
                assert!(
                    !waiter.is_finished(),
                    "the handler returned without opening the {stage} gate"
                );
                assert!(
                    started.elapsed() < GATE_OPENS_WITHIN,
                    "the {stage} gate did not open within {GATE_OPENS_WITHIN:?}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            let gate: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&gate_path).unwrap()).unwrap();
            answer_open_gate(root, phase, stage, &abort_response("test cleanup")).unwrap();
            waiter.join().unwrap();
            gate
        })
    }

    /// D-39: no gate is kindless. A stage failure at Plan and at Code and an
    /// infra failure each record `stage_failure`, and a failed preflight check
    /// `preflight`. Control in the same test: a stage-failure gate at Validate
    /// and a Validate disagreement gate both have stage Validate and record
    /// different kinds.
    #[test]
    fn each_status_less_gate_records_its_kind() {
        const NAME: &str = "pipeline_launch::tests::each_status_less_gate_records_its_kind";
        enter_agent_free_child!(NAME, "claude");
        let at = |phase: u32, stage: Stage| {
            let dir = tempfile::tempdir().unwrap();
            let phase = PhaseId::new(phase);
            let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, dir.path().into());
            state.stage = stage;
            workflow::save_state(&state).unwrap();
            (dir, phase, state)
        };

        let mut stage_failures = Vec::new();
        for (number, stage) in [
            (5261, Stage::Plan),
            (5262, Stage::Code),
            (5263, Stage::Validate),
        ] {
            let (dir, phase, mut state) = at(number, stage);
            let gate = gate_kind_at_gate(dir.path(), phase, stage, || {
                let _ = crate::pipeline_outcomes::handle_stage_failure(
                    dir.path(),
                    &mut state,
                    stage,
                    Some("the launch failed".into()),
                );
            });
            assert_eq!(gate["gate_kind"], "stage_failure", "{stage}: {gate}");
            stage_failures.push(gate);
        }

        let (dir, phase, mut state) = at(5264, Stage::Code);
        let gate = gate_kind_at_gate(dir.path(), phase, Stage::Code, || {
            let _ = crate::pipeline_outcomes::handle_infra_outcome(
                dir.path(),
                &mut state,
                Stage::Code,
                Some("the agent was killed".into()),
            );
        });
        assert_eq!(gate["gate_kind"], "stage_failure", "infra: {gate}");

        let (dir, phase, mut state) = at(5265, Stage::Code);
        let gate = gate_kind_at_gate(dir.path(), phase, Stage::Code, || {
            let _ = crate::preflight::run_preflight(dir.path(), &mut state, &AlwaysFailAdapter);
        });
        assert_eq!(gate["gate_kind"], "preflight", "preflight: {gate}");

        // Control: two gates at Validate, one a stage failure, one a disagreement.
        let (dir, phase, mut state) = at(5266, Stage::Validate);
        let _gsd = crate::test_support::validate_evidence(
            dir.path(),
            phase,
            &[crate::test_support::gsd_says(
                devflow_core::gsd_reader::GsdStatus::Passed,
            )],
        );
        let disagreement = gate_kind_at_gate(dir.path(), phase, Stage::Validate, || {
            let _ = crate::pipeline_outcomes::handle_validate_outcome(
                dir.path(),
                &mut state,
                crate::pipeline_outcomes::ValidateOutcome::Failed,
            );
        });
        let stage_failure = &stage_failures[2];
        assert_eq!(stage_failure["stage"], "validate");
        assert_eq!(disagreement["stage"], "validate");
        assert_eq!(
            disagreement["gate_kind"], "disagreement_over_passed",
            "{disagreement}"
        );
        assert_ne!(stage_failure["gate_kind"], disagreement["gate_kind"]);
    }

    // ---- D-13 fallback: a declared checkpoint opens the failure gate (53-03) ----

    /// What one failed stage left after [`advance_failed_stage`] ran its advance.
    struct FailedStageAdvance {
        dir: tempfile::TempDir,
        launch: Option<StageLaunch>,
        launches: Vec<(Stage, AgentKind)>,
        /// The run's state while its gate was open, before the abort answer
        /// cleared it.
        state_at_gate: State,
    }

    impl FailedStageAdvance {
        /// The `gate_fired` events this advance recorded for `stage`.
        fn gates_at(&self, stage: Stage) -> Vec<serde_json::Value> {
            events_of_kind(self.dir.path(), "gate_fired")
                .into_iter()
                .filter(|event| event["stage"] == stage.to_string())
                .collect()
        }

        /// The `stage_launched` events on record for `stage`.
        fn launches_recorded_at(&self, stage: Stage) -> usize {
            events_of_kind(self.dir.path(), "stage_launched")
                .iter()
                .filter(|event| event["stage"] == stage.to_string())
                .count()
        }
    }

    /// Advance a fresh `agent` run whose `stage` just exited failed, with or
    /// without the final marker's `checkpoint: blocking-human` declaration.
    /// The phase's plans declare that checkpoint and a session id is on record,
    /// so the removed relaunch had every input it ever read. The runner's
    /// `stage_launched` for the stage is on record. The gate the advance opens is
    /// read with the run's state, then answered with an abort. Validate starts one
    /// failure below the ceiling, so a failure the fix loop counts gates instead
    /// of relaunching Code.
    fn advance_failed_stage(
        agent: AgentKind,
        stage: Stage,
        declared: bool,
        phase: PhaseId,
    ) -> FailedStageAdvance {
        let write_capture = if declared {
            write_marker_declared_checkpoint_capture
        } else {
            write_unreported_failure_capture
        };
        advance_stage_with_capture(agent, stage, phase, write_capture)
    }

    /// [`advance_failed_stage`] with no declared checkpoint, and a GSD stub
    /// answering `gsd_replies` to the run's status reads, in order.
    fn advance_failed_stage_over_gsd(
        agent: AgentKind,
        stage: Stage,
        phase: PhaseId,
        gsd_replies: &[&str],
    ) -> FailedStageAdvance {
        advance_stage_with_capture_over_gsd(
            agent,
            stage,
            phase,
            write_unreported_failure_capture,
            gsd_replies,
        )
    }

    /// [`advance_failed_stage`] with the capture `write_capture` writes.
    fn advance_stage_with_capture(
        agent: AgentKind,
        stage: Stage,
        phase: PhaseId,
        write_capture: fn(&Path, PhaseId),
    ) -> FailedStageAdvance {
        advance_stage_with_capture_over_gsd(agent, stage, phase, write_capture, &[])
    }

    /// [`advance_stage_with_capture`], with a GSD stub answering
    /// `gsd_replies` installed before the advance when there are any.
    fn advance_stage_with_capture_over_gsd(
        agent: AgentKind,
        stage: Stage,
        phase: PhaseId,
        write_capture: fn(&Path, PhaseId),
        gsd_replies: &[&str],
    ) -> FailedStageAdvance {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_declared_checkpoint_plan(root, phase);
        write_capture(root, phase);
        let _gsd = (!gsd_replies.is_empty())
            .then(|| crate::test_support::GsdStub::answering(root, gsd_replies));
        let mut state = State::new(phase, agent, Mode::Auto, root.to_path_buf());
        state.stage = stage;
        state.session_id = Some("sess-declared-checkpoint".to_string());
        if stage == Stage::Validate {
            state.consecutive_failures = mode::MAX_CONSECUTIVE_FAILURES - 1;
            state.last_validate_failure_commit_count = Some(0);
        }
        workflow::save_state(&state).unwrap();
        events::emit(
            root,
            phase,
            "stage_launched",
            serde_json::json!({"stage": stage.to_string(), "agent": agent.to_string()}),
        );

        const GATE_OPENS_WITHIN: Duration = Duration::from_secs(30);
        let gate_path = Gates::gate_path(root, phase, stage);
        let (launch, launches, state_at_gate) = std::thread::scope(|scope| {
            let waiter = scope.spawn(|| {
                LAUNCH_PROBE.set(Some(Vec::new()));
                let launch = advance_for_stage(root, phase, Some(stage)).unwrap();
                (launch, LAUNCH_PROBE.take().expect("the probe was set"))
            });
            let started = std::time::Instant::now();
            while !gate_path.exists() {
                assert!(
                    !waiter.is_finished(),
                    "the advance returned without opening the {stage} gate"
                );
                assert!(
                    started.elapsed() < GATE_OPENS_WITHIN,
                    "the {stage} gate did not open within {GATE_OPENS_WITHIN:?}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            let state_at_gate = workflow::load_state(root, phase).unwrap();
            answer_open_gate(root, phase, stage, &abort_response("test cleanup")).unwrap();
            let (launch, launches) = waiter.join().unwrap();
            (launch, launches, state_at_gate)
        });
        FailedStageAdvance {
            dir,
            launch,
            launches,
            state_at_gate,
        }
    }

    const UNASKED_CHECKPOINT_TEXT: &str = "could not ask through devflow_ask";

    /// D-13: a Code stage that declares a blocking-human checkpoint on its final
    /// result opens the never-silent stage failure gate naming it, for Claude
    /// and Codex alike, and nothing relaunches the session.
    #[test]
    fn a_declared_checkpoint_opens_the_failure_gate_without_a_relaunch() {
        const NAME: &str = "pipeline_launch::tests::a_declared_checkpoint_opens_the_failure_gate_without_a_relaunch";
        enter_agent_free_child!(NAME, "claude");
        for (number, agent) in [(5301, AgentKind::Claude), (5302, AgentKind::Codex)] {
            let run = advance_failed_stage(agent, Stage::Code, true, PhaseId::new(number));
            let gates = run.gates_at(Stage::Code);
            assert_eq!(gates.len(), 1, "{agent}: one gate at Code: {gates:?}");
            assert_eq!(gates[0]["gate_kind"], "stage_failure", "{agent}: {gates:?}");
            let context = gates[0]["context"].as_str().expect("the gate's context");
            assert!(
                context.contains(UNASKED_CHECKPOINT_TEXT),
                "{agent}: the failure gate must name the unasked checkpoint: {context}"
            );
            assert!(
                run.launch.is_none(),
                "{agent}: the advance handed back a launch"
            );
            assert!(
                run.launches.is_empty(),
                "{agent}: relaunched {:?}",
                run.launches
            );
            assert_eq!(
                run.launches_recorded_at(Stage::Code),
                1,
                "{agent}: exactly the one stage_launched the runner recorded"
            );
        }
    }

    /// #292: a Code stage whose earlier turn declared the blocking-human
    /// checkpoint and whose last turn stated nothing opens the failure gate
    /// naming the unasked checkpoint, and relaunches nothing.
    #[test]
    fn a_checkpoint_before_a_silent_last_turn_opens_the_failure_gate() {
        const NAME: &str =
            "pipeline_launch::tests::a_checkpoint_before_a_silent_last_turn_opens_the_failure_gate";
        enter_agent_free_child!(NAME, "claude");
        let run = advance_stage_with_capture(
            AgentKind::Claude,
            Stage::Code,
            PhaseId::new(2921),
            write_checkpoint_then_silent_turn_capture,
        );
        let gates = run.gates_at(Stage::Code);
        assert_eq!(gates.len(), 1, "one gate at Code: {gates:?}");
        assert_eq!(gates[0]["gate_kind"], "stage_failure", "{gates:?}");
        let context = gates[0]["context"].as_str().expect("the gate's context");
        assert!(context.contains(UNASKED_CHECKPOINT_TEXT), "{context}");
        assert!(run.launches.is_empty(), "relaunched {:?}", run.launches);
    }

    /// Control for the D-13 sentence: the same Code failure with no declaration
    /// opens the same gate kind, and its context does not name a checkpoint.
    #[test]
    fn a_failure_without_a_declaration_has_no_checkpoint_sentence() {
        const NAME: &str =
            "pipeline_launch::tests::a_failure_without_a_declaration_has_no_checkpoint_sentence";
        enter_agent_free_child!(NAME, "claude");
        let run = advance_failed_stage(AgentKind::Claude, Stage::Code, false, PhaseId::new(5303));
        let gates = run.gates_at(Stage::Code);
        assert_eq!(gates.len(), 1, "one gate at Code: {gates:?}");
        assert_eq!(gates[0]["gate_kind"], "stage_failure", "{gates:?}");
        let context = gates[0]["context"].as_str().expect("the gate's context");
        assert!(
            !context.contains(UNASKED_CHECKPOINT_TEXT),
            "an undeclared failure must not name a checkpoint: {context}"
        );
        assert!(run.launch.is_none() && run.launches.is_empty());
    }

    /// #339 (D-04): a Code failure while GSD's verification reads `gaps_found`
    /// opens the GapsFound verification gate at Code, whose approve takes the
    /// gap loop, and counts no failure.
    #[test]
    fn a_code_failure_over_gaps_found_opens_the_gaps_found_gate() {
        const NAME: &str =
            "pipeline_launch::tests::a_code_failure_over_gaps_found_opens_the_gaps_found_gate";
        enter_agent_free_child!(NAME, "claude");
        let gaps = crate::test_support::gsd_says(devflow_core::gsd_reader::GsdStatus::GapsFound);
        let run = advance_failed_stage_over_gsd(
            AgentKind::Claude,
            Stage::Code,
            PhaseId::new(3391),
            &[gaps],
        );
        let gates = run.gates_at(Stage::Code);
        assert_eq!(gates.len(), 1, "one gate at Code: {gates:?}");
        assert_eq!(gates[0]["gate_kind"], "gaps_found", "{gates:?}");
        assert_eq!(
            run.state_at_gate.consecutive_failures, 0,
            "a Code failure over gaps_found counts no failure"
        );
        assert!(run.launch.is_none() && run.launches.is_empty());
    }

    /// #339 control: a Code failure whose GSD read is anything but
    /// `gaps_found` keeps the stage-failure gate.
    #[test]
    fn a_code_failure_without_gaps_found_keeps_the_stage_failure_gate() {
        const NAME: &str = "pipeline_launch::tests::a_code_failure_without_gaps_found_keeps_the_stage_failure_gate";
        enter_agent_free_child!(NAME, "claude");
        let passed = crate::test_support::gsd_says(devflow_core::gsd_reader::GsdStatus::Passed);
        let run = advance_failed_stage_over_gsd(
            AgentKind::Claude,
            Stage::Code,
            PhaseId::new(3392),
            &[passed],
        );
        let gates = run.gates_at(Stage::Code);
        assert_eq!(gates.len(), 1, "one gate at Code: {gates:?}");
        assert_eq!(gates[0]["gate_kind"], "stage_failure", "{gates:?}");
        assert!(run.launch.is_none() && run.launches.is_empty());
    }

    /// Review concern 12: a Validate failure that declares the checkpoint opens
    /// the stage failure gate, not the Code↔Validate fix loop, which would
    /// relaunch Code on a question the operator never saw and count it as a
    /// validation failure. Control in the same test: the same Validate failure
    /// without the declaration still takes the fix loop, which reads GSD's
    /// verification, counts the failure and gates at the ceiling.
    #[test]
    fn a_declared_checkpoint_at_validate_opens_the_failure_gate_not_the_fix_loop() {
        const NAME: &str = "pipeline_launch::tests::a_declared_checkpoint_at_validate_opens_the_failure_gate_not_the_fix_loop";
        enter_agent_free_child!(NAME, "claude");
        let declared =
            advance_failed_stage(AgentKind::Claude, Stage::Validate, true, PhaseId::new(5304));
        let gates = declared.gates_at(Stage::Validate);
        assert_eq!(gates.len(), 1, "one gate at Validate: {gates:?}");
        assert_eq!(gates[0]["gate_kind"], "stage_failure", "{gates:?}");
        let context = gates[0]["context"].as_str().expect("the gate's context");
        assert!(context.contains(UNASKED_CHECKPOINT_TEXT), "{context}");
        let state = &declared.state_at_gate;
        assert_eq!(state.stage, Stage::Validate);
        assert_eq!(
            state.consecutive_failures,
            mode::MAX_CONSECUTIVE_FAILURES - 1,
            "a declared checkpoint is not a validation failure"
        );
        assert!(
            events_of_kind(declared.dir.path(), "gsd_verification").is_empty(),
            "the fix loop's verification read must not run"
        );
        assert!(declared.launch.is_none() && declared.launches.is_empty());
        assert_eq!(declared.launches_recorded_at(Stage::Validate), 1);
        assert_eq!(declared.launches_recorded_at(Stage::Code), 0);

        let undeclared = advance_failed_stage(
            AgentKind::Claude,
            Stage::Validate,
            false,
            PhaseId::new(5305),
        );
        let gates = undeclared.gates_at(Stage::Validate);
        assert_eq!(gates.len(), 1, "control: one gate at Validate: {gates:?}");
        assert_ne!(gates[0]["gate_kind"], "stage_failure", "control: {gates:?}");
        let state = &undeclared.state_at_gate;
        assert_eq!(
            state.consecutive_failures,
            mode::MAX_CONSECUTIVE_FAILURES,
            "control: the fix loop counts the failure"
        );
        assert_eq!(
            events_of_kind(undeclared.dir.path(), "gsd_verification").len(),
            1,
            "control: the fix loop reads GSD's verification"
        );
    }

    // ---- launch-shape selection (D-11's opt-out was removed in Phase 52) ----

    /// Phase 39 Stage 1 regression: Pi always resolves to `StageShape::Capture`.
    /// Pi is never Claude, so `stream_launch` is false and the `else` branch
    /// applies; `PipeOwning` deadlocks Pi (Pi consumes stdin until EOF while
    /// `PipeOwning` holds it open — phase-38 review).
    #[test]
    fn pi_resolves_to_legacy_launch() {
        let mut state = State::new(
            PhaseId::new(39),
            AgentKind::Pi,
            Mode::Auto,
            std::path::PathBuf::from("/tmp"),
        );
        state.stage = Stage::Code;

        // Precondition: Pi must NOT be in the stream-json rollout, so the
        // assertion below discriminates a broken `stream_launch_enabled`
        // predicate instead of a stage that was going to be Legacy anyway
        // (phase-39 code review, finding 3).
        assert!(
            !stream_launch_enabled(state.agent, state.stage),
            "Pi must never be stream-launch-enabled for this test to mean anything"
        );

        let driver = agents::driver_for(state.agent);
        let (program, args, launch) = resolve_launch_shape(
            state.agent,
            driver.as_ref(),
            state.phase,
            "the stage prompt".to_string(),
            &[],
            false,
        );
        assert!(matches!(launch, StageShape::Capture));
        assert_eq!(program, "pi");
        assert_eq!(args, vec!["-p", "--no-approve", "the stage prompt"]);
    }

    /// D-11 rejects automatic fallback: a silent downgrade is the same
    /// invisible-degradation class as the bug this phase fixes.
    ///
    /// **Written as a guard against a future well-meaning addition.** The
    /// obvious "helpful" change — noticing an unparseable stream capture and
    /// relaunching on the legacy path — is exactly what must not appear. This
    /// test fails first if it does.
    ///
    /// **Scope, stated so this does not read as broader coverage than it is:**
    /// it covers *parse-failure-driven* fallback only, not every route that
    /// could select legacy.
    #[test]
    fn parse_failure_does_not_trigger_a_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(134);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        // A capture the stream parser cannot make sense of: JSONL-shaped enough
        // to be a stream, with nothing any parser can turn into a verdict.
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        std::fs::write(
            agent_result::stdout_path(root, phase),
            "{\"type\":\"system\",\"subtype\":\"init\"}\n{\"type\":\"assistant\"\n",
        )
        .unwrap();

        // The ORDINARY verdict for a capture the stream parser cannot make
        // sense of — whatever the cascade already does with it. What matters
        // here is only that it is not a success and not a relaunch: constraint
        // 9 item 1 makes a torn line fail CLOSED rather than letting an earlier
        // turn stand in for the lost one.
        let verdict = agent_result::evaluate_layer1(root, phase);
        assert!(
            verdict
                .as_ref()
                .is_none_or(|r| r.status != agent_result::AgentStatus::Success),
            "fixture precondition: an unparseable capture must never read as success: {verdict:?}"
        );

        // ...and the launch shape for the very same state is UNCHANGED by that
        // failure. Nothing consulted the capture to pick a transport.
        let stream_launch = stream_launch_enabled(state.agent, state.stage);
        assert!(
            stream_launch,
            "a parse failure must not select the capture shape — D-11 rejects automatic fallback"
        );
        let driver = agents::driver_for(state.agent);
        let (_program, _args, launch) = resolve_launch_shape(
            state.agent,
            driver.as_ref(),
            state.phase,
            "the stage prompt".to_string(),
            &[],
            stream_launch,
        );
        assert!(matches!(launch, StageShape::Stream { .. }));
    }

    // ------------------------------------------------------------------
    // Phase 41 Task 3: the widened stream predicate (Antigravity joins
    // Claude, D-10), the PipeOwning
    // launch shape, the by-agent canary dispatch (B2/D-07), and the
    // AutoChainGuard comment correction.
    // ------------------------------------------------------------------

    /// Claude and Antigravity take the stream shape at every stream stage, with no
    /// opt-out; every other agent takes the capture shape (`StageShape::Capture`).
    #[test]
    fn stream_launch_includes_antigravity_on_stream_stages() {
        for stage in STREAM_JSON_STAGES.iter().copied() {
            for agent in [AgentKind::Claude, AgentKind::Antigravity] {
                assert!(
                    stream_launch_enabled(agent, stage),
                    "{agent:?} is a stream agent at {stage} (round-3 D-10)"
                );
            }
            for agent in [AgentKind::Codex, AgentKind::Pi] {
                assert!(
                    !stream_launch_enabled(agent, stage),
                    "{agent:?} must stay off the stream path at {stage}"
                );
            }
        }
    }

    #[test]
    fn stream_launch_includes_antigravity_resolves_to_pipe_owning() {
        let driver = devflow_core::agents::driver_for(AgentKind::Antigravity);
        let (_program, _args, launch) = resolve_launch_shape(
            AgentKind::Antigravity,
            driver.as_ref(),
            PhaseId::new(7),
            "prompt".to_string(),
            &[],
            true,
        );
        assert!(
            matches!(launch, StageShape::Stream { .. }),
            "Antigravity on a stream stage must reach the pipe-owning arm"
        );
    }

    /// B2/D-07: the canary launcher is selected BY AGENT — Antigravity gets
    /// the agy-based launcher, never a Claude invocation.
    #[test]
    fn canary_launcher_for_selects_antigravity_canary() {
        let antg = canary_launcher_for(AgentKind::Antigravity, std::path::PathBuf::from("/tmp"));
        assert_eq!(
            antg.agent(),
            AgentKind::Antigravity,
            "Antigravity must drive the agy-based canary (B2)"
        );
        let claude = canary_launcher_for(AgentKind::Claude, std::path::PathBuf::from("/tmp"));
        assert_eq!(
            claude.agent(),
            AgentKind::Claude,
            "Claude keeps the Claude canary"
        );
    }

    /// The AutoChainGuard comment claimed "implies a Claude + stream launch";
    /// the widened predicate made that false. The guard's engagement for an
    /// Antigravity auto-mode Code launch is the conjunction run_monitor
    /// actually applies: stream predicate true -> PipeOwning shape -> the
    /// chain-flag eligibility predicate holds.
    #[test]
    fn auto_chain_guard_antigravity_engages_on_auto_code() {
        let driver = devflow_core::agents::driver_for(AgentKind::Antigravity);
        assert!(
            stream_launch_enabled(AgentKind::Antigravity, Stage::Code),
            "premise: Antigravity is on the stream path at Code"
        );
        let (_program, _args, launch) = resolve_launch_shape(
            AgentKind::Antigravity,
            driver.as_ref(),
            PhaseId::new(7),
            "prompt".to_string(),
            &[],
            true,
        );
        assert!(
            matches!(launch, StageShape::Stream { .. }),
            "premise: the launch shape is PipeOwning"
        );
        assert!(
            auto_chain_flag_eligible(Stage::Code, Mode::Auto),
            "premise: the chain flag is eligible for auto Code — run_one_stage engages \
             the guard for every launch shape"
        );
    }

    // ---- 50-13: the stage handoff, advance safe points and the gate wait ----

    /// The `<point>:<path>` hold variable `test_hold` reads (50-13).
    const HOLD_ENV: &str = "DEVFLOW_TEST_HOLD";

    /// The marker a handoff fixture's first agent prints when it completes.
    const SUCCESS_MARKER: &str = r#"DEVFLOW_RESULT: {"status":"success"}"#;

    /// How long a handoff child waits for any one step of the chain.
    const HANDOFF_STEP_WAIT: Duration = Duration::from_secs(45);

    /// The refusal a process meets when another foreground process holds the phase
    /// (D-12): it names the holder's pid and that another verb is in progress, and never
    /// `resume` or `stop`, which refuses while the holder is held.
    fn assert_refused_by_the_holder(error: &str, phase: PhaseId) {
        assert!(
            error.contains(&format!("(pid {})", std::process::id())),
            "the refusal names the holder's pid: {error}"
        );
        assert!(
            error.contains(&format!("another DevFlow verb holds phase {phase}"))
                && error.contains("in progress"),
            "{error}"
        );
        assert!(!error.contains("devflow resume"), "{error}");
        assert!(!error.contains("devflow stop"), "{error}");
    }

    /// D-03 (Q1 = A): only the reasons `record_advance_stop` and `record_runner_stop`
    /// write read as an operator stop; a refused relaunch, a failed resume launch, the
    /// finish, a pause, a cap and no reason do not.
    #[test]
    fn only_the_stop_paths_reasons_read_as_an_operator_stop() {
        let with_reason = |reason: Option<String>| {
            let mut state = State::new(
                PhaseId::new(7641),
                AgentKind::Claude,
                Mode::Supervise,
                std::path::PathBuf::from("/nonexistent"),
            );
            state.stopped = true;
            state.stop_reason = reason;
            state
        };
        for source in [
            Some(StopSource::Signal(libc::SIGTERM)),
            Some(StopSource::Signal(libc::SIGINT)),
            Some(StopSource::Socket),
            Some(StopSource::Ownership),
            None,
        ] {
            assert!(
                operator_stop_recorded(&with_reason(Some(runner_stop_reason(source)))),
                "{source:?}"
            );
        }
        assert!(operator_stop_recorded(&with_reason(Some(
            ADVANCE_STOP_REASON.to_string()
        ))));
        for reason in [
            Some(
                "the code stage cannot relaunch under claude: the delivery canary recorded \
                 for this run refuses it (x); run `devflow resume --phase 1 --agent <other>` \
                 to continue on another agent"
                    .to_string(),
            ),
            Some("resume launch failed: resume: phase 1 was not launched: x".to_string()),
            Some(crate::pipeline_gate::FINISHED_STOP_REASON.to_string()),
            Some(crate::pipeline_gate::pause_halt_reason(Stage::Code)),
            Some(crate::pipeline_gate::until_halt_reason(Stage::Plan)),
            None,
        ] {
            assert!(
                !operator_stop_recorded(&with_reason(reason.clone())),
                "{reason:?}"
            );
        }
    }

    /// D-17 (V-31): `resume` refuses while another process holds the phase, before it
    /// reserves, so the state is untouched.
    #[test]
    fn resume_refuses_while_another_process_holds_the_phase() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(2905);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Supervise, root.into());
        state.stage = Stage::Plan;
        state.stopped = true;
        state.stop_reason = Some("stopped via `devflow stop`".to_string());
        workflow::save_state(&state).unwrap();
        let _hold = devflow_core::liveness::claim_phase_holder(root, phase).unwrap();
        let before = std::fs::read(workflow::state_path(root, phase)).unwrap();

        let error = resume(root, phase, None)
            .expect_err("a held phase refuses")
            .to_string();

        assert_refused_by_the_holder(&error, phase);
        assert_eq!(
            std::fs::read(workflow::state_path(root, phase)).unwrap(),
            before,
            "nothing is reserved"
        );
    }

    /// The run's events named `name`.
    fn events_named(root: &Path, name: &str) -> Vec<serde_json::Value> {
        std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|event| event["event"].as_str() == Some(name))
            .collect()
    }

    /// A Supervise Codex run of `phase` waiting at an open Code stage_failure gate whose
    /// abort answer is unclaimed in its slot, with no runner: the run an abort answer whose
    /// record failed leaves. Returns the state and the gate's id.
    fn planted_unrecorded_abort(root: &Path, phase: PhaseId, launch: &str) -> (State, String) {
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.gate_pending = true;
        state.infra_failures = 1;
        state.launch_id = Some(launch.to_string());
        workflow::save_state(&state).unwrap();
        Gates::open_gate(
            root,
            phase,
            Stage::Code,
            devflow_core::gates::GateKind::StageFailure,
            "g",
        )
        .unwrap();
        let response = devflow_core::gates::GateResponse {
            approved: false,
            abort: true,
            note: Some("operator ended it".to_string()),
            responded_by: Some("test".to_string()),
        };
        answer_open_gate(root, phase, Stage::Code, &response).unwrap();
        let gate_id = crate::pipeline_gate::read_gate_file(root, phase, Stage::Code)
            .unwrap()
            .gate_id;
        (state, gate_id)
    }

    /// `settle_advance` of `result` on a fresh thread, `None` when it has not returned
    /// within a bound (it recovered the error into a gate that waits).
    fn settle_within(
        root: &Path,
        phase: PhaseId,
        result: Result<Option<StageLaunch>, CliError>,
    ) -> Option<Result<Settled, CliError>> {
        const SETTLE_WITHIN: Duration = Duration::from_secs(10);
        let (sender, receiver) = std::sync::mpsc::channel();
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            let settled = settle_advance(&root, phase, &StopToken::for_run(), result);
            let _ = sender.send(settled);
        });
        receiver.recv_timeout(SETTLE_WITHIN).ok()
    }

    /// 54.3 R3-C4: an abort answer whose record failed ends the runner with that error:
    /// no infra recovery, no stage_failure gate, the answer still unclaimed.
    #[test]
    fn an_abort_answer_record_failure_ends_the_runner_without_a_gate() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5444);
        let (_, gate_id) = planted_unrecorded_abort(root, phase, "00000000000000f5");
        let err = CliError::AbortNotRecorded(format!(
            "phase {phase}: the abort could not be recorded in the event log; nothing was consumed"
        ));
        let text = err.to_string();

        let settled = settle_within(root, phase, Err(err))
            .expect("settle_advance returned: it opened no gate to wait at");

        let returned = match settled {
            Err(returned) => returned,
            Ok(Settled::Next(_)) => panic!("settle_advance recovered the error into a launch"),
            Ok(Settled::Exit(code)) => panic!("settle_advance recovered the error: exit {code}"),
        };
        assert!(
            matches!(returned, CliError::AbortNotRecorded(_)),
            "{returned:?}"
        );
        assert_eq!(returned.to_string(), text);
        let state = workflow::load_state(root, phase).unwrap();
        assert_eq!(state.infra_failures, 1, "the infra counter is unchanged");
        assert_eq!(
            crate::pipeline_gate::read_gate_file(root, phase, Stage::Code)
                .map(|gate| gate.gate_id)
                .as_deref(),
            Some(gate_id.as_str()),
            "the gate is still G"
        );
        let gate = devflow_core::gates::GateId::parse(&gate_id).unwrap();
        assert!(!Gates::claim_path(root, phase, Stage::Code, &gate).exists());
        assert!(matches!(
            Gates::read_answer(root, phase, Stage::Code, &gate),
            devflow_core::gates::AnswerRead::Bound(_)
        ));
    }

    /// #519 WR-01, #526 item 7: an answer whose decision cannot be read (#507) ends the
    /// runner with that error: no infra recovery, no replaced gate, the answer still
    /// unclaimed in its slot.
    #[test]
    fn an_unreadable_gate_decision_ends_the_runner_with_the_gate_still_pending() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5445);
        let (_, gate_id) = planted_unrecorded_abort(root, phase, "00000000000000f6");
        let err = CliError::GateDecisionUnreadable(format!(
            "phase {phase}: the decision of the answer to code gate {gate_id} could not be \
             read, so nothing was consumed"
        ));
        let text = err.to_string();

        let settled = settle_within(root, phase, Err(err))
            .expect("settle_advance returned: it opened no gate to wait at");

        let returned = match settled {
            Err(returned) => returned,
            Ok(Settled::Next(_)) => panic!("settle_advance recovered the error into a launch"),
            Ok(Settled::Exit(code)) => panic!("settle_advance recovered the error: exit {code}"),
        };
        assert!(
            matches!(returned, CliError::GateDecisionUnreadable(_)),
            "{returned:?}"
        );
        assert_eq!(returned.to_string(), text);
        let state = workflow::load_state(root, phase).unwrap();
        assert_eq!(state.infra_failures, 1, "the infra counter is unchanged");
        assert_eq!(
            crate::pipeline_gate::read_gate_file(root, phase, Stage::Code)
                .map(|gate| gate.gate_id)
                .as_deref(),
            Some(gate_id.as_str()),
            "the gate is still G"
        );
        let gate = devflow_core::gates::GateId::parse(&gate_id).unwrap();
        assert!(!Gates::claim_path(root, phase, Stage::Code, &gate).exists());
        assert!(matches!(
            Gates::read_answer(root, phase, Stage::Code, &gate),
            devflow_core::gates::AnswerRead::Bound(_)
        ));
    }

    /// 54.3 R3-C4: a direct abort at the infra ceiling whose record failed ends the
    /// runner with that error and leaves the state as it was, with no gate.
    #[test]
    fn a_direct_abort_record_failure_ends_the_runner_without_a_gate() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5445);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.stage = Stage::Code;
        state.infra_failures = devflow_core::mode::MAX_INFRA_FAILURES;
        state.launch_id = Some("00000000000000f6".to_string());
        workflow::save_state(&state).unwrap();
        std::fs::create_dir_all(devflow_core::events::events_path(root)).unwrap();
        let bytes = std::fs::read(workflow::state_path(root, phase)).unwrap();

        let err =
            crate::pipeline_outcomes::gate_or_abort_infra(root, &mut state, Stage::Code, None)
                .expect_err("an abort it could not record is refused");
        assert!(matches!(err, CliError::AbortNotRecorded(_)), "{err:?}");
        let settled = settle_within(root, phase, Err(err))
            .expect("settle_advance returned: it opened no gate to wait at");

        assert!(
            matches!(settled, Err(CliError::AbortNotRecorded(_))),
            "settle_advance did not return the unrecorded abort"
        );
        assert!(
            !Gates::gate_path(root, phase, Stage::Code).exists(),
            "no gate"
        );
        assert_eq!(
            std::fs::read(workflow::state_path(root, phase)).unwrap(),
            bytes,
            "the state is unchanged"
        );
    }

    /// Finding 8 of #659: once the state of a run whose resume did not launch is gone, `wait`
    /// has the stage from its event alone, on both branches that write a stop.
    #[test]
    fn a_failed_resume_launch_records_its_stage() {
        for (number, stage, reviews) in [
            (5568, Stage::Plan, true),
            (5569, Stage::Plan, false),
            (5570, Stage::Code, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let phase = PhaseId::new(number);
            let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
            state.stage = stage;
            state.reviews_pass = reviews;
            state.launch_id = Some("00000000000000f9".to_string());
            workflow::save_state(&state).unwrap();
            let written = serde_json::to_value(&state).ok();

            re_mark_stopped_after_failed_launch(
                &mut state,
                phase,
                "no unit",
                reviews,
                written.as_ref(),
                None,
            );
            std::fs::remove_file(workflow::state_path(root, phase)).unwrap();

            let failed = events_named(root, "resume_launch_failed");
            assert_eq!(failed.len(), 1, "{stage}: {failed:?}");
            assert_eq!(failed[0]["stage"], stage.to_string(), "{}", failed[0]);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let outcome = crate::wait::wait(root, phase, &crate::wait::WaitFrom::Now, deadline);
            assert_eq!(outcome.stage, Some(stage), "{outcome:?}");
            assert_eq!(outcome.kind.name(), "failed", "{outcome:?}");
        }
    }

    /// 54.3 R2-M2, R3-M1: both failed-launch branches that write a stop persist the
    /// failure in that commit and record `resume_launch_failed` after it; the branch that
    /// keeps the runner's own stop does neither.
    #[test]
    fn a_failed_resume_launch_records_resume_launch_failed() {
        for reviews in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let phase = PhaseId::new(5446);
            let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
            state.stop_until = Some(Stage::Plan);
            state.reviews_pass = reviews;
            state.launch_id = Some("00000000000000f7".to_string());
            workflow::save_state(&state).unwrap();
            let written = serde_json::to_value(&state).ok();

            re_mark_stopped_after_failed_launch(
                &mut state,
                phase,
                "no unit",
                reviews,
                written.as_ref(),
                None,
            );

            let on_disk = workflow::load_state(root, phase).unwrap();
            assert!(on_disk.stopped, "reviews {reviews}");
            if reviews {
                assert_eq!(
                    on_disk.stop_reason,
                    Some(crate::pipeline_gate::until_halt_reason(Stage::Plan))
                );
            } else {
                assert!(
                    on_disk
                        .stop_reason
                        .as_deref()
                        .is_some_and(|r| r.starts_with("resume launch failed")),
                    "{:?}",
                    on_disk.stop_reason
                );
            }
            assert!(
                on_disk
                    .launch_failure
                    .as_deref()
                    .is_some_and(|f| f.contains("no unit")),
                "reviews {reviews}: {:?}",
                on_disk.launch_failure
            );
            let failed = events_named(root, "resume_launch_failed");
            assert_eq!(failed.len(), 1, "reviews {reviews}: {failed:?}");
            assert_eq!(failed[0]["launch_id"], "00000000000000f7", "{}", failed[0]);
            assert_eq!(failed[0]["reviews"], reviews, "{}", failed[0]);
            assert!(
                failed[0]["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("no unit")),
                "{}",
                failed[0]
            );
        }

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5447);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
        state.launch_id = Some("00000000000000f8".to_string());
        workflow::save_state(&state).unwrap();
        let written = serde_json::to_value(&state).ok();
        workflow::update_state(root, phase, |on_disk| {
            on_disk.stopped = true;
            on_disk.stop_reason = Some("the runner's own stop".to_string());
            Ok::<(), workflow::WorkflowError>(())
        })
        .unwrap();
        re_mark_stopped_after_failed_launch(
            &mut state,
            phase,
            "no unit",
            false,
            written.as_ref(),
            None,
        );
        let on_disk = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            on_disk.stop_reason.as_deref(),
            Some("the runner's own stop")
        );
        assert_eq!(
            on_disk.launch_failure, None,
            "the runner's stop is kept as it is"
        );
        assert!(events_named(root, "resume_launch_failed").is_empty());
    }

    /// #584 item 3: `resume --agent <same>` clears a recorded canary refusal in its
    /// commit; when the launch then fails before any runner ran, the refusal is put
    /// back, so a later plain `resume` is still refused. Control: a state a runner
    /// changed since resume's commit keeps its own canary (none here).
    #[test]
    fn a_failed_same_agent_resume_launch_keeps_the_canary_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5449);
        let refused = canary::CanaryOutcome::Absent;
        let mut state = State::new(phase, AgentKind::Claude, Mode::Supervise, root.into());
        // As resume's commit left it: the refusal cleared, the run active.
        state.canary = None;
        workflow::save_state(&state).unwrap();
        let written = serde_json::to_value(&state).ok();

        re_mark_stopped_after_failed_launch(
            &mut state,
            phase,
            "no unit",
            false,
            written.as_ref(),
            Some(&(AgentKind::Claude, refused.clone())),
        );

        let on_disk = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            on_disk.canary,
            Some(refused.clone()),
            "the refusal is put back"
        );
        assert!(
            refuse_recorded_canary_for_resume(&on_disk, None).is_err(),
            "a later plain resume is still refused"
        );

        // Control: a runner wrote the state after resume's commit.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5450);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Supervise, root.into());
        workflow::save_state(&state).unwrap();
        let written = serde_json::to_value(&state).ok();
        workflow::update_state(root, phase, |on_disk| {
            on_disk.launch_id = Some("00000000000000f9".to_string());
            Ok::<(), workflow::WorkflowError>(())
        })
        .unwrap();
        re_mark_stopped_after_failed_launch(
            &mut state,
            phase,
            "no unit",
            false,
            written.as_ref(),
            Some(&(AgentKind::Claude, refused.clone())),
        );
        let on_disk = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            on_disk.canary, None,
            "a runner's state keeps its own canary"
        );

        // Re-review control: resume handed the run to codex (the handoff cleared the
        // canary for codex), so claude's outcome is never put on codex's state (D-04).
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5451);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
        workflow::save_state(&state).unwrap();
        let written = serde_json::to_value(&state).ok();
        re_mark_stopped_after_failed_launch(
            &mut state,
            phase,
            "no unit",
            false,
            written.as_ref(),
            Some(&(AgentKind::Claude, refused.clone())),
        );
        let on_disk = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            on_disk.canary, None,
            "claude's canary does not carry over to codex"
        );
    }

    /// 54.3 R3-M1: a failed `resume --reviews` launch whose record is lost still leaves
    /// its failure on disk, in the one state that also carries the restored Plan cap.
    #[test]
    fn a_failed_reviews_resume_launch_persists_its_failure_with_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5448);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
        state.stop_until = Some(Stage::Plan);
        state.reviews_pass = true;
        workflow::save_state(&state).unwrap();
        std::fs::create_dir_all(devflow_core::events::events_path(root)).unwrap();
        let written = serde_json::to_value(&state).ok();

        re_mark_stopped_after_failed_launch(
            &mut state,
            phase,
            "no unit",
            true,
            written.as_ref(),
            None,
        );

        let on_disk = workflow::load_state(root, phase).unwrap();
        assert!(
            crate::pipeline_gate::until_cap_fired(&on_disk),
            "{on_disk:?}"
        );
        assert!(
            on_disk
                .launch_failure
                .as_deref()
                .is_some_and(|f| f.contains("no unit")),
            "{:?}",
            on_disk.launch_failure
        );
    }

    /// 54.3 R2-C1: an advance stop and a runner stop each name the launch that stopped.
    #[test]
    fn runner_and_advance_stops_carry_the_launch_id() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let advance_phase = PhaseId::new(5433);
        let mut state = State::new(
            advance_phase,
            AgentKind::Codex,
            Mode::Supervise,
            root.into(),
        );
        state.launch_id = Some("00000000000000b1".to_string());
        workflow::save_state(&state).unwrap();
        record_advance_stop(&mut state, 2).unwrap();
        let advance = events_named(root, "advance_stopped");
        assert_eq!(advance.len(), 1, "{advance:?}");
        assert_eq!(
            advance[0]["launch_id"], "00000000000000b1",
            "{}",
            advance[0]
        );
        assert_eq!(advance[0]["safe_point"], 2, "{}", advance[0]);

        let runner_phase = PhaseId::new(5434);
        let mut state = State::new(runner_phase, AgentKind::Codex, Mode::Supervise, root.into());
        state.launch_id = Some("00000000000000b2".to_string());
        workflow::save_state(&state).unwrap();
        crate::stop_record::record_runner_stop(root, runner_phase, None);
        let runner = events_named(root, "runner_stopped");
        assert_eq!(runner.len(), 1, "{runner:?}");
        assert_eq!(runner[0]["launch_id"], "00000000000000b2", "{}", runner[0]);
        assert!(runner[0]["reason"].is_string(), "{}", runner[0]);
    }

    /// #374: a renamed advance stop keeps its state and event after a failed directory sync.
    #[test]
    fn an_advance_stop_written_but_not_known_durable_keeps_its_event() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5862);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
        state.launch_id = Some("00000000000000c1".to_string());
        state.gate_pending = true;
        workflow::save_state(&state).unwrap();

        let path = workflow::state_path(root, phase);
        devflow_core::test_support::fail_next_dir_fsync_of(path.parent().unwrap());
        record_advance_stop(&mut state, 2).expect("the advance stop landed on disk");

        assert!(state.stopped);
        assert_eq!(state.stop_reason.as_deref(), Some(ADVANCE_STOP_REASON));
        assert!(!state.gate_pending);
        let on_disk = workflow::load_state(root, phase).unwrap();
        assert!(on_disk.stopped);
        assert_eq!(on_disk.stop_reason.as_deref(), Some(ADVANCE_STOP_REASON));
        assert!(!on_disk.gate_pending);
        let advance = events_named(root, "advance_stopped");
        assert_eq!(advance.len(), 1, "{advance:?}");
        assert_eq!(advance[0]["safe_point"], 2);
        assert_eq!(advance[0]["launch_id"], "00000000000000c1");

        let runner = crate::stop_record::record_runner_stop(root, phase, None);
        assert_eq!(runner, crate::stop_record::StopRecord::AlreadyRecorded);
        assert_eq!(crate::stop_record::exit_code(&runner), STOPPED_EXIT_CODE);
        assert!(events_named(root, "runner_stop_unrecorded").is_empty());
    }

    /// #397 (D-07): an advance's safe-point stop record under a state write lock held
    /// past its bound returns an error naming the held lock within STOP_HEADROOM,
    /// writes nothing past the holder and appends no `advance_stopped`.
    #[test]
    fn an_advance_stop_under_a_held_state_lock_returns_within_its_bound() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5812);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
        workflow::save_state(&state).unwrap();
        let path = workflow::state_path(root, phase);
        let before = std::fs::read(&path).unwrap();
        let holder = StateLockHolder::take(root, phase, Duration::from_secs(5));
        let started = std::time::Instant::now();
        let result = record_advance_stop(&mut state, 4);
        let elapsed = started.elapsed();
        holder.release();
        assert!(
            elapsed < STOP_HEADROOM,
            "the advance's stop record waited {elapsed:?} on the held lock"
        );
        let error = result.expect_err("a stop record under a held lock reported success");
        assert!(
            error.to_string().contains("state write lock is still held"),
            "the error does not name the held write lock: {error}"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the state was written past the held lock"
        );
        assert!(
            events_named(root, "advance_stopped").is_empty(),
            "an unrecorded advance stop wrote advance_stopped"
        );
    }

    /// D-10 (#324): an advance stop's reason and its `advance_stopped` event name the
    /// runner, not the supervisor Phase 52.2 removed.
    #[test]
    fn an_advance_stop_names_the_runner_not_the_supervisor() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5324);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.into());
        workflow::save_state(&state).unwrap();
        record_advance_stop(&mut state, 2).unwrap();
        let reason = workflow::load_state(root, phase).unwrap().stop_reason;
        let source = events_named(root, "advance_stopped")
            .last()
            .map(|event| event["source"].clone());
        assert!(
            reason.as_deref() == Some(ADVANCE_STOP_REASON)
                && ADVANCE_STOP_REASON.contains("runner")
                && !ADVANCE_STOP_REASON.contains("supervisor")
                && source.as_ref().and_then(serde_json::Value::as_str) == Some("runner"),
            "the advance stop still names the supervisor: {reason:?} / {source:?}"
        );
    }

    // ---- 51-01: rate-limit failover at Code (SUPV-02) ----

    /// The capture-shape rate-limit envelope a rate-limited stub prints. Its
    /// retry time parses, so the no-fallback gate names it as the reset time
    /// (`pipeline_outcomes::tests::primary_loop_rate_limited_waits_at_the_code_gate`).
    const RATE_LIMIT_ENVELOPE: &str =
        r#"{"type":"result","subtype":"error_rate_limit","retry_after":"2099-06-18T15:45:30Z"}"#;

    /// `git <args>` in `root`, trimmed stdout; panics on a failed git.
    fn git_out(root: &Path, args: &[&str]) -> String {
        let output = devflow_core::test_support::git_command(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?} failed: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    /// FAIL-01 (D-05, supersedes 51 R-2): the selector has no stage term. At Plan,
    /// Code and Validate it returns the first unused rotation member, skipping a
    /// member equal to the run's agent; an empty rotation selects nothing. Every
    /// `Stage` is named in the loop, so a new stage is a decision made here.
    #[test]
    fn the_next_rotation_member_is_selected_at_every_stage() {
        let mut state = State::new(
            PhaseId::new(5100),
            AgentKind::Claude,
            Mode::Supervise,
            PathBuf::from("/repo"),
        );
        state.fallback_agents = vec![AgentKind::Codex, AgentKind::Pi];
        for stage in [Stage::Plan, Stage::Code, Stage::Validate] {
            state.stage = stage;
            assert_eq!(
                next_rotation_member(&state),
                Some(AgentKind::Codex),
                "the first unused member at {stage}"
            );
        }

        let mut after_a_hop = state.clone();
        after_a_hop.fallback_agents = vec![AgentKind::Pi];
        assert_eq!(
            next_rotation_member(&after_a_hop),
            Some(AgentKind::Pi),
            "a popped member is never selected again"
        );
        let mut self_first = state.clone();
        self_first.fallback_agents = vec![AgentKind::Claude, AgentKind::Pi];
        assert_eq!(
            next_rotation_member(&self_first),
            Some(AgentKind::Pi),
            "a member equal to the run's agent is no handoff"
        );
        let mut empty = state;
        empty.fallback_agents.clear();
        assert_eq!(
            next_rotation_member(&empty),
            None,
            "an empty rotation behaves as no fallback"
        );
    }

    /// Write the rate-limit envelope as the phase's capture, for an advance
    /// run with no agent.
    fn write_rate_limit_capture(root: &Path, phase: PhaseId) {
        let stdout = devflow_core::agent_result::stdout_path(root, phase);
        std::fs::create_dir_all(stdout.parent().unwrap()).unwrap();
        std::fs::write(&stdout, format!("{RATE_LIMIT_ENVELOPE}\n")).unwrap();
    }

    /// Assert a rate limit with no usable fallback waited at `phase`'s `stage`
    /// gate: one `gate_fired` there naming `devflow resume --phase N`, and no
    /// `rate_limit_resume_scheduled` event.
    fn assert_waited_at_the_gate(root: &Path, phase: PhaseId, stage: Stage) {
        let fired = events_named(root, "gate_fired");
        assert_eq!(fired.len(), 1, "one gate: {fired:?}");
        assert_eq!(fired[0]["stage"], stage.to_string(), "{}", fired[0]);
        assert!(
            fired[0]["context"]
                .as_str()
                .is_some_and(|context| context.contains(&format!("devflow resume --phase {phase}"))),
            "the gate names the resume command: {}",
            fired[0]
        );
        assert!(
            events_named(root, "rate_limit_resume_scheduled").is_empty(),
            "no resume is scheduled"
        );
    }

    /// D-07: a handoff refused at runtime — here the fallback's binary is
    /// missing — says so in `agent_handoff_refused`, naming the fallback and
    /// the refusal, then waits at the Code gate as a run with no fallback
    /// does. The fallback stays unconsumed, the agent unchanged and
    /// `infra_failures` untouched (D-20).
    ///
    /// Supervise mode: under Auto the candidate's generic preflight, which runs
    /// before the binary check, applies the unattended-launch check, and a
    /// refusal of its own would hide the missing binary.
    #[test]
    fn a_refused_handoff_waits_at_the_gate_and_names_the_refusal() {
        const NAME: &str =
            "pipeline_launch::tests::a_refused_handoff_waits_at_the_gate_and_names_the_refusal";
        enter_agent_free_child!(NAME, "claude");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5103);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.fallback_agents = vec![AgentKind::Codex];
        workflow::save_state(&state).unwrap();
        write_rate_limit_capture(root, phase);

        let reloaded = state_on_disk_at_gate(root, phase, Stage::Code, || {
            advance(root, Some(phase)).unwrap();
        });

        let refused = events_named(root, "agent_handoff_refused");
        assert_eq!(refused.len(), 1, "one refusal event: {refused:?}");
        let refusal = &refused[0];
        assert_eq!(refusal["stage"], "code", "{refusal}");
        assert_eq!(refusal["from_agent"], "claude", "{refusal}");
        assert_eq!(refusal["to_agent"], "codex", "{refusal}");
        assert!(
            refusal["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("not found")),
            "the refusal names the missing binary: {refusal}"
        );
        assert_waited_at_the_gate(root, phase, Stage::Code);
        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "a refused handoff is not a handoff"
        );
        assert_eq!(reloaded.agent, AgentKind::Claude);
        assert_eq!(
            (reloaded.fallback_agents, reloaded.fallback_spent),
            (vec![AgentKind::Codex], vec![]),
            "only a committed hop pops the member"
        );
        assert_eq!(
            reloaded.infra_failures, 0,
            "a rate limit is not an infra fault"
        );
    }

    /// Run `advance` for `phase` on a scoped thread that records its stage launches,
    /// and abort the `stage` gate if one opens first, so a run that waits at the gate
    /// instead of handing off fails its caller's assertions rather than hanging.
    /// Returns the launches recorded, whether the gate opened, and `advance`'s error.
    fn advance_recording_launches(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
    ) -> (Vec<(Stage, AgentKind)>, bool, Option<String>) {
        const WITHIN: std::time::Duration = std::time::Duration::from_secs(30);
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                LAUNCH_PROBE.set(Some(Vec::new()));
                let error = advance(root, Some(phase)).err().map(|err| err.to_string());
                (LAUNCH_PROBE.take().expect("the probe was set"), error)
            });
            let started = std::time::Instant::now();
            let mut gate_opened = false;
            while !worker.is_finished() {
                if Gates::gate_path(root, phase, stage).exists() {
                    gate_opened = true;
                    answer_open_gate(root, phase, stage, &abort_response("abort: test cleanup"))
                        .unwrap();
                    break;
                }
                assert!(
                    started.elapsed() < WITHIN,
                    "advance neither returned nor opened the {stage} gate within {WITHIN:?}"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let (probe, error) = worker.join().unwrap();
            (probe, gate_opened, error)
        })
    }

    /// FAIL-01 (D-05, supersedes 51 R-2): a denial at Plan with the rotation
    /// `[codex, pi]` hands the run to codex in the same worktree and relaunches
    /// Plan under it. The handoff commit pops codex from the unused rotation and
    /// records claude as spent (D-02, D-07), and one `agent_handoff` names the
    /// reason `rate_limited`.
    ///
    /// Supervise mode, so the candidate's preflight admits the codex launch; the
    /// `claude` and `codex` stubs wait, so the relaunched stage writes nothing more.
    #[test]
    fn a_denial_at_plan_hands_off_to_the_next_rotation_member() {
        const NAME: &str =
            "pipeline_launch::tests::a_denial_at_plan_hands_off_to_the_next_rotation_member";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = waiting_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        ignore_devflow_dir(root);
        let phase = PhaseId::new(5104);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Plan;
        state.fallback_agents = vec![AgentKind::Codex, AgentKind::Pi];
        workflow::save_state(&state).unwrap();
        write_rate_limit_capture(root, phase);

        let (probe, gate_opened, error) = advance_recording_launches(root, phase, Stage::Plan);

        assert!(
            !gate_opened,
            "a denial at Plan with a rotation hands off instead of waiting at the Plan gate"
        );
        assert_eq!(error, None, "advance failed");
        assert_eq!(
            probe,
            vec![(Stage::Plan, AgentKind::Codex)],
            "Plan is relaunched once, under the first rotation member"
        );
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert_eq!(reloaded.stage, Stage::Plan, "the same stage, not the next");
        assert_eq!(
            reloaded.fallback_agents,
            vec![AgentKind::Pi],
            "the target is popped from the unused rotation"
        );
        assert_eq!(
            reloaded.fallback_spent,
            vec![AgentKind::Claude],
            "the agent the hop left is spent"
        );
        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "one handoff: {handoffs:?}");
        assert_eq!(handoffs[0]["stage"], "plan", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["from_agent"], "claude", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["to_agent"], "codex", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["reason"], "rate_limited", "{}", handoffs[0]);
    }

    /// Operator answer Q1 (2026-12-14): a loaded state whose only fallback is the old
    /// scalar `fallback_agent` (no `fallback_agents` key) has no rotation, so a rate
    /// limit at Code waits at the gate and emits no `agent_handoff`. A `codex` stub is
    /// on PATH, so the absent hop is not a missing binary's doing.
    #[test]
    fn a_state_with_only_the_old_scalar_fallback_has_no_rotation() {
        const NAME: &str =
            "pipeline_launch::tests::a_state_with_only_the_old_scalar_fallback_has_no_rotation";
        enter_agent_free_child!(NAME, "codex");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5105);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        let path = workflow::state_path(root, phase);
        let mut json: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        json.remove("fallback_agents");
        json.remove("fallback_spent");
        json.insert("fallback_agent".into(), serde_json::json!("codex"));
        json.insert("fallback_consumed".into(), serde_json::json!(false));
        std::fs::write(&path, serde_json::to_string(&json).unwrap()).unwrap();
        assert!(
            workflow::load_state(root, phase)
                .unwrap()
                .fallback_agents
                .is_empty(),
            "control: the old scalar loads as no rotation"
        );
        write_rate_limit_capture(root, phase);

        let reloaded = state_on_disk_at_gate(root, phase, Stage::Code, || {
            advance(root, Some(phase)).unwrap();
        });

        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "no rotation, no hop: {:?}",
            events_named(root, "agent_handoff")
        );
        assert_waited_at_the_gate(root, phase, Stage::Code);
        assert_eq!(reloaded.agent, AgentKind::Claude);
    }

    // ---- 51-06: what crosses the hop, and its boundaries at Code ----

    /// Ignore `.devflow/` in the repo at `root` and commit that on the current
    /// branch, so the run's own state and capture files do not make the tree read
    /// dirty: what `git status --porcelain` then reports is the agent's work alone.
    fn ignore_devflow_dir(root: &Path) {
        std::fs::write(root.join(".gitignore"), ".devflow/\n").unwrap();
        git_out(root, &["add", ".gitignore"]);
        git_out(root, &["commit", "-q", "-m", "ignore .devflow"]);
    }

    /// A PATH dir holding a `claude` and a `codex` that each wait (bounded, about
    /// 60 s) for a file that never appears, and `sleep` for that wait. A stage
    /// relaunched onto either stays running, so its supervisor makes no further
    /// state write while the test reads the state.
    fn waiting_agents_dir() -> tempfile::TempDir {
        let path_dir = agent_free_dir_with_agent_stub("claude");
        for program in ["claude", "codex"] {
            let path = path_dir.path().join(program);
            devflow_core::test_support::write_executable(
                &path,
                "#!/bin/sh\ncase \"$1\" in --version) exit 0 ;; esac\n\
                 i=0\nwhile [ ! -e never-released ] && [ \"$i\" -lt 1200 ]; do sleep 0.05; i=$((i+1)); done\n\
                 exit 0\n",
            );
        }
        let real_sleep = ["/usr/bin/sleep", "/bin/sleep"]
            .into_iter()
            .map(Path::new)
            .find(|path| path.is_file())
            .expect("sleep must exist to run this test");
        std::os::unix::fs::symlink(real_sleep, path_dir.path().join("sleep")).unwrap();
        path_dir
    }

    /// D-04: delivery-canary evidence is per agent. The handoff commit clears the
    /// recorded canary and session id, so a Claude fallback whose own canary reads
    /// `Absent` is refused, after exactly one canary run, instead of launching on
    /// the primary's `Confirmed`. Control first: with no handoff, the same recorded
    /// `Confirmed` admits a Claude launch without running a canary, so the refusal
    /// below is the handoff's doing. (A codex run handed to claude since operator
    /// answer (2) refuses antigravity, which has no `devflow_ask` registration.)
    #[test]
    fn a_handoff_reruns_the_delivery_canary_for_the_new_agent() {
        const NAME: &str =
            "pipeline_launch::tests::a_handoff_reruns_the_delivery_canary_for_the_new_agent";
        enter_agent_free_child!(NAME, "claude");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5161);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.stage = Stage::Code;
        state.canary = Some(canary::CanaryOutcome::Confirmed);
        state.session_id = Some("s1".to_string());
        workflow::save_state(&state).unwrap();

        let calls = std::cell::Cell::new(0usize);
        let mut without_handoff = state.clone();
        without_handoff.agent = AgentKind::Claude;
        canary_gate(
            &mut without_handoff,
            true,
            counting_canary(&calls, canary::CanaryOutcome::Absent),
        )
        .expect("control: a recorded Confirmed admits the launch");
        assert_eq!(
            calls.get(),
            0,
            "control: a recorded outcome is reused, never re-run"
        );

        let outcome = hand_off_agent(
            root,
            &mut state,
            AgentKind::Claude,
            HandoffReason::RateLimited,
            HandoffExtras::default(),
            &mut std::io::stdout(),
        )
        .unwrap();
        assert_eq!(
            outcome,
            HandoffOutcome::HandedOff {
                from: AgentKind::Codex
            }
        );
        let mut reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Claude);
        assert_eq!(
            reloaded.canary, None,
            "the primary's canary evidence does not cross the hop"
        );
        assert_eq!(
            reloaded.session_id, None,
            "the primary's session id does not cross the hop"
        );

        let refused = canary_gate(
            &mut reloaded,
            true,
            counting_canary(&calls, canary::CanaryOutcome::Absent),
        );
        assert_eq!(calls.get(), 1, "the fallback's own canary ran once");
        let message = refused
            .expect_err("an Absent canary for the fallback refuses its launch")
            .to_string();
        assert!(message.contains("ABSENT"), "{message}");
    }

    /// D-10: the `agent_handoff` event records the tree it hands over, measured
    /// before the commit: `tree_dirty` from `git status --porcelain` at the launch
    /// root and `commit_count` from the phase branch. `.devflow/` is ignored, so
    /// the dirt is the untracked file alone, and the handoff leaves that file in
    /// place (nothing is reset, stashed or cleaned).
    #[test]
    fn the_handoff_event_records_the_tree_it_hands_over() {
        const NAME: &str =
            "pipeline_launch::tests::the_handoff_event_records_the_tree_it_hands_over";
        enter_agent_free_child!(NAME, "codex");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        ignore_devflow_dir(root);
        let phase = PhaseId::new(5162);
        let git_flow = devflow_core::config::git_flow_for_run(root, None);
        let branch = format!("{}phase-{}", git_flow.feature_prefix, phase.padded());
        git_out(root, &["checkout", "-q", "-b", &branch]);
        git_out(root, &["commit", "-q", "--allow-empty", "-m", "first"]);
        git_out(root, &["commit", "-q", "--allow-empty", "-m", "second"]);
        let untracked = root.join("untracked-work.txt");
        std::fs::write(&untracked, "half-done\n").unwrap();
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        let outcome = hand_off_agent(
            root,
            &mut state,
            AgentKind::Codex,
            HandoffReason::RateLimited,
            HandoffExtras::default(),
            &mut std::io::stdout(),
        )
        .unwrap();
        assert_eq!(
            outcome,
            HandoffOutcome::HandedOff {
                from: AgentKind::Claude
            }
        );

        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "{handoffs:?}");
        assert_eq!(handoffs[0]["tree_dirty"], true, "{}", handoffs[0]);
        assert_eq!(handoffs[0]["commit_count"], 2, "{}", handoffs[0]);
        assert_eq!(
            std::fs::read_to_string(&untracked).unwrap(),
            "half-done\n",
            "the untracked file is handed over as it was"
        );
    }

    /// D-13.4: with the run's base deleted, a handoff whose count has no start says why
    /// on stderr, records `commit_count: null` and hands off all the same: once after a
    /// rebase, once with no fork commit recorded. Control: with the base present the
    /// same run records a number, and with the fork commit still an ancestor it does so
    /// with a notice.
    #[test]
    fn a_hand_off_records_null_when_the_start_cannot_be_chosen() {
        const NAME: &str =
            "pipeline_launch::tests::a_hand_off_records_null_when_the_start_cannot_be_chosen";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output = crate::test_support::run_hermetic_test_in_child(
                NAME,
                path_dir.path(),
                &[("RUST_TEST_NOCAPTURE", std::ffi::OsStr::new("1"))],
            );
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            let stderr = String::from_utf8_lossy(&output.stderr);
            for (said, text) in [
                ("the refusal", "is not an ancestor of `feature/phase-5490`"),
                (
                    "the reason",
                    "`trunk` no longer exists and no fork commit was recorded",
                ),
                (
                    "the notice",
                    "note: the base branch `trunk` no longer exists; measuring",
                ),
            ] {
                assert_eq!(stderr.matches(text).count(), 1, "{said}: {stderr}");
            }
            return;
        }
        let count_handed_over = |delete_base: bool, record_fork: bool, rebuild: bool| {
            let repo = orphan_repo(Some("trunk"), "the phase's own");
            let root = repo.path();
            let mut state = State::new(
                ORPHAN_PHASE,
                AgentKind::Claude,
                Mode::Supervise,
                root.to_path_buf(),
            );
            state.stage = Stage::Code;
            state.base_branch = Some("trunk".to_owned());
            state.base_fork_commit =
                record_fork.then(|| git_out(root, &["rev-parse", "refs/heads/trunk"]));
            workflow::save_state(&state).unwrap();
            if delete_base {
                git_out(root, &["branch", "-D", "trunk"]);
            }
            if rebuild {
                rebuild_the_checked_out_branch(root);
            }

            let outcome = hand_off_agent(
                root,
                &mut state,
                AgentKind::Codex,
                HandoffReason::RateLimited,
                HandoffExtras::default(),
                &mut std::io::stdout(),
            )
            .unwrap();
            assert_eq!(
                outcome,
                HandoffOutcome::HandedOff {
                    from: AgentKind::Claude
                }
            );
            assert_eq!(
                workflow::load_state(root, ORPHAN_PHASE).unwrap().agent,
                AgentKind::Codex
            );
            let handoffs = events_named(root, "agent_handoff");
            assert_eq!(handoffs.len(), 1, "{handoffs:?}");
            handoffs[0]["commit_count"].clone()
        };

        assert_eq!(
            count_handed_over(true, true, true),
            serde_json::Value::Null,
            "after a rebase"
        );
        assert_eq!(
            count_handed_over(true, false, false),
            serde_json::Value::Null,
            "with no fork commit recorded"
        );
        assert_eq!(
            count_handed_over(false, true, false),
            1,
            "control: the base exists"
        );
        assert_eq!(
            count_handed_over(true, true, false),
            1,
            "control: the fork commit is still an ancestor"
        );
    }

    /// D-13.4: a finished Code agent without a marker is judged by the phase's commits.
    /// With the base deleted and the phase rebuilt elsewhere the advance fails, and the
    /// operator reads the core's message, not a failed read of the agent's output, which
    /// is the wording of the variant that carries it. Nothing moves.
    #[test]
    fn an_agent_result_after_a_deleted_base_names_the_base() {
        const NAME: &str =
            "pipeline_launch::tests::an_agent_result_after_a_deleted_base_names_the_base";
        enter_agent_free_child!(NAME, "claude");
        let repo = orphan_repo(Some("trunk"), "feat(5490-01): x");
        let root = repo.path();
        let fork = git_out(root, &["rev-parse", "refs/heads/trunk"]);
        git_out(root, &["branch", "-D", "trunk"]);
        rebuild_the_checked_out_branch(root);
        let mut state = State::new(
            ORPHAN_PHASE,
            AgentKind::Claude,
            Mode::Auto,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.base_branch = Some("trunk".to_owned());
        state.base_fork_commit = Some(fork.clone());
        workflow::save_state(&state).unwrap();
        write_success_capture(root, ORPHAN_PHASE);
        std::fs::write(
            devflow_core::agent_result::stdout_path(root, ORPHAN_PHASE),
            "work done, no marker\n",
        )
        .unwrap();

        let error = advance_with(root, ORPHAN_PHASE, Some(Stage::Code))
            .expect_err("a rebased phase stops")
            .to_string();
        assert!(
            error.starts_with(
                "could not evaluate agent result: the base branch `trunk` no longer exists"
            ),
            "{error}"
        );
        assert!(
            error.contains(&fork),
            "the fork commit is named too: {error}"
        );
        assert_eq!(
            workflow::load_state(root, ORPHAN_PHASE).unwrap().stage,
            Stage::Code
        );
        let (event, payload, reason) =
            failed_advance(ORPHAN_PHASE, Stage::Code, AgentKind::Claude, &error);
        assert_eq!(event, "runner_advance_failed");
        assert_eq!(payload["error"], error);
        assert!(reason.ends_with(&error), "the infra gate's text: {reason}");
    }

    /// D-13 (#299), the control: the rate-limit failover's handoff passes no re-arm, so
    /// its one commit records the agent it leaves as spent and pops its target from the
    /// rotation, leaving the rest of the rotation as it was.
    #[test]
    fn a_rate_limit_handoff_still_spends_the_fallback() {
        const NAME: &str = "pipeline_launch::tests::a_rate_limit_handoff_still_spends_the_fallback";
        enter_agent_free_child!(NAME, "codex");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5832);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.fallback_agents = vec![AgentKind::Codex, AgentKind::Pi];
        workflow::save_state(&state).unwrap();

        let outcome = hand_off_agent(
            root,
            &mut state,
            AgentKind::Codex,
            HandoffReason::RateLimited,
            HandoffExtras::default(),
            &mut std::io::stdout(),
        )
        .unwrap();
        assert_eq!(
            outcome,
            HandoffOutcome::HandedOff {
                from: AgentKind::Claude
            }
        );

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert_eq!(
            reloaded.fallback_spent,
            vec![AgentKind::Claude],
            "the failover spends the agent it leaves"
        );
        assert_eq!(
            reloaded.fallback_agents,
            vec![AgentKind::Pi],
            "the failover pops its target and leaves the rest of the rotation"
        );
        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "{handoffs:?}");
        assert_eq!(
            handoffs[0]["reason"],
            HandoffReason::RateLimited.as_wire_str(),
            "{}",
            handoffs[0]
        );
    }

    /// D-08: a Code rate limit with nothing committed on the phase branch still
    /// hands off, through a real `advance`, and the event says so: `commit_count:
    /// 0` on a clean tree. The fallback's `codex` waits, so its supervisor writes
    /// nothing more before the state is read.
    #[test]
    fn a_rate_limit_before_any_commit_still_hands_off() {
        const NAME: &str = "pipeline_launch::tests::a_rate_limit_before_any_commit_still_hands_off";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = waiting_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        ignore_devflow_dir(root);
        let phase = PhaseId::new(5163);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.fallback_agents = vec![AgentKind::Codex];
        workflow::save_state(&state).unwrap();
        write_rate_limit_capture(root, phase);

        let launch = advance(root, Some(phase)).unwrap();
        let reloaded = workflow::load_state(root, phase).unwrap();

        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "one handoff: {handoffs:?}");
        let handoff = &handoffs[0];
        assert_eq!(handoff["stage"], "code", "{handoff}");
        assert_eq!(handoff["to_agent"], "codex", "{handoff}");
        assert_eq!(handoff["commit_count"], 0, "{handoff}");
        assert_eq!(handoff["tree_dirty"], false, "{handoff}");
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert_eq!(
            (reloaded.fallback_agents, reloaded.fallback_spent),
            (vec![], vec![AgentKind::Claude]),
            "the hop popped codex and spent claude"
        );
        assert_eq!(
            launch.map(|launch| (launch.state.stage, launch.state.agent)),
            Some((Stage::Code, AgentKind::Codex)),
            "the fallback's relaunch is handed back"
        );
        assert!(
            events_named(root, "rate_limit_resume_scheduled").is_empty(),
            "a handed-off rate limit schedules no resume"
        );
    }

    /// A Supervise-mode Code run of `phase` under Claude in a fresh repo at `root`,
    /// with `rotation` and `spent` saved, its `infra_failures` at `infra`, and a
    /// rate-limit capture for `advance` to read. Its delivery canary is recorded
    /// `Confirmed`, so a Claude relaunch runs none.
    fn save_rate_limited_code_run(
        root: &Path,
        phase: PhaseId,
        rotation: &[AgentKind],
        spent: &[AgentKind],
        infra: u32,
    ) {
        init_repo(root);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.fallback_agents = rotation.to_vec();
        state.fallback_spent = spent.to_vec();
        state.infra_failures = infra;
        state.canary = Some(canary::CanaryOutcome::Confirmed);
        workflow::save_state(&state).unwrap();
        write_rate_limit_capture(root, phase);
    }

    /// D-06 at its boundary, at Code (R-2): a hop is not an infra fault. With
    /// `infra_failures` one below the ceiling, a rate limit with an unused
    /// fallback hands off and leaves the counter where it was. Control in the same
    /// test: the same state with no fallback does not hand off; it waits at the
    /// Code gate, with the counter also where it was (D-20).
    ///
    /// Supervise mode with a Codex fallback, a pair the Code preflight admits;
    /// `gate_or_abort_infra` aborts at the ceiling in every mode.
    #[test]
    fn an_unused_fallback_hands_off_one_below_the_infra_ceiling() {
        const NAME: &str =
            "pipeline_launch::tests::an_unused_fallback_hands_off_one_below_the_infra_ceiling";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = waiting_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let below_ceiling = mode::MAX_INFRA_FAILURES - 1;

        let with_fallback = tempfile::tempdir().unwrap();
        let root = with_fallback.path();
        let phase = PhaseId::new(5164);
        save_rate_limited_code_run(root, phase, &[AgentKind::Codex], &[], below_ceiling);
        let result = advance(root, Some(phase));
        let reloaded = workflow::load_state(root, phase);
        result.unwrap();
        let reloaded = reloaded.expect("a handed-off run keeps its state");
        assert_eq!(
            events_named(root, "agent_handoff").len(),
            1,
            "one handoff one below the ceiling"
        );
        assert_eq!(
            reloaded.infra_failures, below_ceiling,
            "the hop charged nothing to the infra counter (D-06)"
        );
        assert_eq!(reloaded.agent, AgentKind::Codex);

        let without_fallback = tempfile::tempdir().unwrap();
        let control_root = without_fallback.path();
        let control_phase = PhaseId::new(5165);
        save_rate_limited_code_run(control_root, control_phase, &[], &[], below_ceiling);
        let at_gate = state_on_disk_at_gate(control_root, control_phase, Stage::Code, || {
            advance(control_root, Some(control_phase)).unwrap();
        });
        assert!(
            events_named(control_root, "agent_handoff").is_empty(),
            "control: no fallback, no handoff"
        );
        assert_eq!(
            at_gate.agent,
            AgentKind::Claude,
            "control: the agent is unchanged"
        );
        assert_eq!(
            at_gate.infra_failures, below_ceiling,
            "control: the rate limit charged nothing either (D-20)"
        );
    }

    /// D-02: the rotation is walked once, with no automatic switch back. Once it is
    /// used up, a later Code rate limit waits at the Code gate on the current agent.
    /// Second fixture, the adjacency edge at runtime: a rotation whose only member is
    /// the run's agent is no handoff either. A `codex` stub is on PATH, so a missing
    /// binary does not explain the absent hop.
    #[test]
    fn a_rate_limit_after_the_one_hop_waits_at_the_gate() {
        const NAME: &str =
            "pipeline_launch::tests::a_rate_limit_after_the_one_hop_waits_at_the_gate";
        enter_agent_free_child!(NAME, "codex");
        for (phase, rotation, spent) in [
            (PhaseId::new(5166), vec![], vec![AgentKind::Codex]),
            (PhaseId::new(5167), vec![AgentKind::Claude], vec![]),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            save_rate_limited_code_run(root, phase, &rotation, &spent, 0);

            let reloaded = state_on_disk_at_gate(root, phase, Stage::Code, || {
                advance(root, Some(phase)).unwrap();
            });

            assert!(
                events_named(root, "agent_handoff").is_empty(),
                "phase {phase}: no hop; events: {:?}",
                events_named(root, "agent_handoff")
            );
            assert_waited_at_the_gate(root, phase, Stage::Code);
            assert_eq!(reloaded.agent, AgentKind::Claude, "phase {phase}");
            assert_eq!(
                (reloaded.fallback_agents, reloaded.fallback_spent),
                (rotation, spent),
                "phase {phase}: the rotation is unchanged"
            );
        }
    }

    // ---- 55-08: the rotation walk falls through and ends at 52's gate ----

    /// The real `sleep`, linked into a stub PATH dir so a stub's wait works there.
    fn link_sleep(path_dir: &Path) {
        let real_sleep = ["/usr/bin/sleep", "/bin/sleep"]
            .into_iter()
            .map(Path::new)
            .find(|path| path.is_file())
            .expect("sleep must exist to run this test");
        let link = path_dir.join("sleep");
        if !link.exists() {
            std::os::unix::fs::symlink(real_sleep, link).unwrap();
        }
    }

    /// A `pi` that answers `pi auth check` ready (as `PiDriver::health` requires), exits
    /// 0 for `pi list`, and otherwise waits (bounded, about 60 s) like the stubs of
    /// [`waiting_agents_dir`], so a stage relaunched onto it stays running.
    const PI_READY_WAITING_STUB: &str = "#!/bin/sh\ncase \"$1\" in\n  \
         auth) printf '%s\\n' '{\"status\":\"ready\"}'; exit 0 ;;\n  list|--version) exit 0 ;;\nesac\n\
         i=0\nwhile [ ! -e never-released ] && [ \"$i\" -lt 1200 ]; do sleep 0.05; i=$((i+1)); done\n\
         exit 0\n";

    /// A `pi` whose `pi auth check` hangs (60 s): the bounded probe (#287) times it out.
    const PI_HUNG_STUB: &str =
        "#!/bin/sh\ncase \"$1\" in\n  auth) exec sleep 60 ;;\nesac\nexit 0\n";

    /// Run the child half of `name` with `path_dir` as its PATH; true in the parent.
    fn parent_of_a_child_with(name: &str, path_dir: tempfile::TempDir) -> bool {
        if devflow_core::test_support::in_child_test(name) {
            return false;
        }
        let output = crate::test_support::run_hermetic_test_in_child(name, path_dir.path(), &[]);
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, name);
        true
    }

    /// A Supervise-mode Code run of `phase` under Claude at `root` with `rotation`
    /// unused, nothing spent and a rate-limit capture for `advance` to read.
    fn save_rate_limited_claude_code_run(root: &Path, phase: PhaseId, rotation: &[AgentKind]) {
        init_repo(root);
        ignore_devflow_dir(root);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.fallback_agents = rotation.to_vec();
        workflow::save_state(&state).unwrap();
        write_rate_limit_capture(root, phase);
    }

    /// FAIL-01 (D-07, operator Q2): a rotation member refused at runtime (here codex,
    /// whose binary is absent) falls through to the next. One `agent_handoff_refused`
    /// names codex, then one `agent_handoff` hands the run to pi and Code relaunches
    /// under pi. The refused member stays unused; only the agent the hop left is spent.
    #[test]
    fn a_refused_rotation_member_falls_through_to_the_next() {
        const NAME: &str =
            "pipeline_launch::tests::a_refused_rotation_member_falls_through_to_the_next";
        let path_dir = waiting_agents_dir();
        std::fs::remove_file(path_dir.path().join("codex")).unwrap();
        devflow_core::test_support::write_executable(
            &path_dir.path().join("pi"),
            PI_READY_WAITING_STUB,
        );
        if parent_of_a_child_with(NAME, path_dir) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5880);
        save_rate_limited_claude_code_run(root, phase, &[AgentKind::Codex, AgentKind::Pi]);

        let (probe, gate_opened, error) = advance_recording_launches(root, phase, Stage::Code);

        assert!(
            !gate_opened,
            "a refused member falls through to the next instead of waiting at the gate"
        );
        assert_eq!(error, None, "advance failed");
        let refused = events_named(root, "agent_handoff_refused");
        assert_eq!(refused.len(), 1, "one refusal: {refused:?}");
        assert_eq!(refused[0]["to_agent"], "codex", "{}", refused[0]);
        assert_eq!(refused[0]["from_agent"], "claude", "{}", refused[0]);
        assert!(
            refused[0]["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("not found")),
            "the refusal names the missing binary: {}",
            refused[0]
        );
        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "one handoff: {handoffs:?}");
        assert_eq!(handoffs[0]["from_agent"], "claude", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["to_agent"], "pi", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["reason"], "rate_limited", "{}", handoffs[0]);
        assert_eq!(
            probe,
            vec![(Stage::Code, AgentKind::Pi)],
            "Code is relaunched once, under pi"
        );
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Pi);
        assert_eq!(
            reloaded.fallback_agents,
            vec![AgentKind::Codex],
            "the refused member stays unused"
        );
        assert_eq!(reloaded.fallback_spent, vec![AgentKind::Claude]);
    }

    /// FAIL-01 (D-06, D-07): when every member is refused, each refusal is recorded
    /// and the run waits at 52's rate-limit gate on the agent it is on. The gate keeps
    /// the original reset clause and says the rotation is exhausted, naming the
    /// members this walk refused (review round 1 should-fix).
    #[test]
    fn every_rotation_member_refused_waits_at_the_rate_limit_gate() {
        const NAME: &str =
            "pipeline_launch::tests::every_rotation_member_refused_waits_at_the_rate_limit_gate";
        enter_agent_free_child!(NAME, "claude");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5881);
        save_rate_limited_claude_code_run(root, phase, &[AgentKind::Codex, AgentKind::Pi]);
        // A live-shape denial an hour out: the near lead, which carries the whole clause.
        let reset = epoch_now() + 3600;
        write_live_denial_capture(root, phase, reset);

        let reloaded = state_on_disk_at_gate(root, phase, Stage::Code, || {
            advance(root, Some(phase)).unwrap();
        });

        let refused = events_named(root, "agent_handoff_refused");
        let targets: Vec<&serde_json::Value> =
            refused.iter().map(|event| &event["to_agent"]).collect();
        assert_eq!(
            targets,
            ["codex", "pi"],
            "one refusal per member: {refused:?}"
        );
        assert!(events_named(root, "agent_handoff").is_empty(), "no hop");
        assert_waited_at_the_gate(root, phase, Stage::Code);
        let context = events_named(root, "gate_fired")[0]["context"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        assert!(
            context.contains(&format!(
                "the limit resets at {}",
                devflow_core::reset_time::format_utc(reset)
            )),
            "the original reset clause: {context}"
        );
        assert!(
            context
                .contains("the fallback rotation is exhausted (spent: none; refused: codex, pi)"),
            "the exhausted rotation and its refused members: {context}"
        );
        assert_eq!(reloaded.agent, AgentKind::Claude);
        assert_eq!(
            (reloaded.fallback_agents, reloaded.fallback_spent),
            (vec![AgentKind::Codex, AgentKind::Pi], vec![]),
            "refused members stay unused"
        );
    }

    /// D-17 (#287): a member whose health check hangs is a named refusal at the
    /// handoff: `agent_handoff_refused`'s reason starts with `HEALTH_CHECK_TIMED_OUT`,
    /// and its own `agent_health_check_timed_out` event (`during: handoff`) names pi.
    #[test]
    fn a_hung_member_health_check_is_a_refused_handoff() {
        const NAME: &str =
            "pipeline_launch::tests::a_hung_member_health_check_is_a_refused_handoff";
        let path_dir = agent_free_dir_with_agent_stub("claude");
        devflow_core::test_support::write_executable(&path_dir.path().join("pi"), PI_HUNG_STUB);
        link_sleep(path_dir.path());
        if parent_of_a_child_with(NAME, path_dir) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5882);
        save_rate_limited_claude_code_run(root, phase, &[AgentKind::Pi]);

        state_on_disk_at_gate(root, phase, Stage::Code, || {
            advance(root, Some(phase)).unwrap();
        });

        let refused = events_named(root, "agent_handoff_refused");
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert_eq!(refused[0]["to_agent"], "pi", "{}", refused[0]);
        assert!(
            refused[0]["reason"]
                .as_str()
                .is_some_and(|reason| reason.starts_with(agents::HEALTH_CHECK_TIMED_OUT)),
            "the refusal is named a timeout: {}",
            refused[0]
        );
        let timed_out = events_named(root, "agent_health_check_timed_out");
        assert_eq!(timed_out.len(), 1, "one timeout event: {timed_out:?}");
        assert_eq!(timed_out[0]["agent"], "pi", "{}", timed_out[0]);
        assert_eq!(timed_out[0]["stage"], "code", "{}", timed_out[0]);
        assert_eq!(timed_out[0]["during"], "handoff", "{}", timed_out[0]);
        // #584 item 14: the timeout is "followed by its agent_handoff_refused".
        let timed_out_at = first_event_at(root, "agent_health_check_timed_out");
        let refused_at = first_event_at(root, "agent_handoff_refused");
        assert!(
            timed_out_at.is_some() && timed_out_at < refused_at,
            "the timeout precedes the refusal: {timed_out_at:?} {refused_at:?}"
        );
    }

    /// The Claude stream `init` event (`V3_INIT_EVENT` in `agent_result.rs`), whose
    /// presence makes Layer 1 read a capture as a Claude event stream.
    const CLAUDE_INIT_EVENT: &str = r#"{"type":"system","subtype":"init","cwd":"/tmp/scratchpad/999.64-experiment","session_id":"559fef4d-2053-459e-b7a7-f3200c3b3790","tools":["Task","Bash","Read","Write"],"mcp_servers":[{"name":"github","status":"pending"}],"model":"claude-opus-5[1m]","permissionMode":"bypassPermissions","slash_commands":["gsd-execute-phase"],"capabilities":["interrupt_receipt_v1","interrupt_cancel_queued_v1","msg_lifecycle_v1"],"uuid":"597e1613-77cb-4cdd-a716-2aa75dc58c0b"}"#;

    /// The current time in Unix epoch seconds, the base a test's reset is computed
    /// from, so no fixed epoch ages from future to past.
    fn epoch_now() -> i64 {
        i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        )
        .unwrap()
    }

    /// Write `phase`'s capture as a Claude stream holding the live-shape quota denial
    /// (D-14) whose `resetsAt` is `reset`, for an advance run with no agent.
    fn write_live_denial_capture(root: &Path, phase: PhaseId, reset: i64) {
        let denial = devflow_core::test_support::live_shape_denial_event(
            devflow_core::test_support::LIVE_RATE_LIMIT_EVENT_PHASE44,
            Some(reset),
        );
        let stdout = devflow_core::agent_result::stdout_path(root, phase);
        std::fs::create_dir_all(stdout.parent().unwrap()).unwrap();
        std::fs::write(&stdout, format!("{CLAUDE_INIT_EVENT}\n{denial}\n")).unwrap();
    }

    /// D-06 control (review round 1 should-fix): after a hop from a codex start (run
    /// on claude, codex spent, nothing unused), a live-shape claude denial with a known
    /// reset ends at 52's rate-limit gate exactly as with no rotation: `not_before` is
    /// the reset plus `RATE_LIMIT_RELAUNCH_MARGIN_SECS` and the timer is armed. The
    /// gate says the rotation is exhausted and names codex as spent.
    #[test]
    fn an_exhausted_rotation_with_a_known_reset_arms_the_timer() {
        const NAME: &str =
            "pipeline_launch::tests::an_exhausted_rotation_with_a_known_reset_arms_the_timer";
        enter_agent_free_child!(NAME, "claude");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5883);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.fallback_spent = vec![AgentKind::Codex];
        assert!(
            !state.fallback_spent.contains(&state.agent),
            "fixture: the run's agent is never spent"
        );
        workflow::save_state(&state).unwrap();
        let reset = epoch_now() + 3600;
        write_live_denial_capture(root, phase, reset);

        let gate_path = Gates::gate_path(root, phase, Stage::Code);
        let (gate, on_disk) = std::thread::scope(|scope| {
            let worker = scope.spawn(|| advance(root, Some(phase)));
            let started = std::time::Instant::now();
            while !gate_path.exists() {
                assert!(!worker.is_finished(), "advance returned without a gate");
                assert!(
                    started.elapsed() < Duration::from_secs(30),
                    "no gate within 30 s"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            let gate: devflow_core::gates::GateFile =
                serde_json::from_str(&std::fs::read_to_string(&gate_path).unwrap()).unwrap();
            let on_disk = workflow::load_state(root, phase).unwrap();
            answer_open_gate(
                root,
                phase,
                Stage::Code,
                &abort_response("abort: test cleanup"),
            )
            .unwrap();
            let _ = worker.join().unwrap();
            (gate, on_disk)
        });

        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "no member, no hop"
        );
        assert_eq!(
            gate.gate_kind,
            Some(devflow_core::gates::GateKind::RateLimit),
            "52's rate-limit gate"
        );
        let not_before = reset + devflow_core::reset_time::RATE_LIMIT_RELAUNCH_MARGIN_SECS;
        assert_eq!(gate.not_before, Some(not_before), "reset plus the margin");
        assert_eq!(
            crate::pipeline_gate::rate_limit_timer_deadline(&on_disk, &gate),
            Some(not_before),
            "52's timer is armed after a rotation"
        );
        assert!(
            gate.context
                .contains("the fallback rotation is exhausted (spent: codex; refused: none)"),
            "{}",
            gate.context
        );
    }

    /// D-17 (#287) at resume: `resume --fallback-agent pi` with a pi whose health check
    /// hangs is refused within the bound, names the timeout, emits one
    /// `agent_health_check_timed_out` (`during: resume`) naming pi, and leaves the
    /// state file as it was.
    #[test]
    fn resume_with_a_hung_fallback_member_emits_the_timeout_event() {
        const NAME: &str =
            "pipeline_launch::tests::resume_with_a_hung_fallback_member_emits_the_timeout_event";
        let path_dir = agent_free_dir_with_agent_stub("claude");
        add_agent_stub(path_dir.path(), "codex");
        devflow_core::test_support::write_executable(&path_dir.path().join("pi"), PI_HUNG_STUB);
        link_sleep(path_dir.path());
        if parent_of_a_child_with(NAME, path_dir) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5884);
        save_stopped_code_run(root, phase, &[], &[]);
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let err = resume_with_fallback(root, phase, None, vec![AgentKind::Pi], false, false)
            .expect_err("a hung member is refused")
            .to_string();

        assert!(err.contains("--fallback-agent pi"), "{err}");
        assert!(err.contains(agents::HEALTH_CHECK_TIMED_OUT), "{err}");
        let timed_out = events_named(root, "agent_health_check_timed_out");
        assert_eq!(timed_out.len(), 1, "one timeout event: {timed_out:?}");
        assert_eq!(timed_out[0]["agent"], "pi", "{}", timed_out[0]);
        assert_eq!(timed_out[0]["stage"], "code", "{}", timed_out[0]);
        assert_eq!(timed_out[0]["during"], "resume", "{}", timed_out[0]);
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "a refused resume leaves the state file as it was"
        );
    }

    /// D-17 (#287, review WR-03) at resume: `resume --agent pi` with a pi whose health
    /// check hangs is refused at the pre-check, names the timeout, emits one
    /// `agent_health_check_timed_out` (`during: resume`) naming pi and the stage the
    /// resume launches, hands nothing off and leaves the state file as it was.
    #[test]
    fn resume_agent_with_a_hung_target_emits_the_timeout_event() {
        const NAME: &str =
            "pipeline_launch::tests::resume_agent_with_a_hung_target_emits_the_timeout_event";
        let path_dir = agent_free_dir_with_agent_stub("claude");
        devflow_core::test_support::write_executable(&path_dir.path().join("pi"), PI_HUNG_STUB);
        link_sleep(path_dir.path());
        if parent_of_a_child_with(NAME, path_dir) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6141);
        save_stopped_code_run(root, phase, &[], &[]);
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let err = resume_with_fallback(root, phase, Some(AgentKind::Pi), vec![], false, false)
            .expect_err("a hung --agent target is refused")
            .to_string();

        assert!(err.contains("handoff to pi refused"), "{err}");
        assert!(err.contains(agents::HEALTH_CHECK_TIMED_OUT), "{err}");
        let timed_out = events_named(root, "agent_health_check_timed_out");
        assert_eq!(timed_out.len(), 1, "one timeout event: {timed_out:?}");
        assert_eq!(timed_out[0]["agent"], "pi", "{}", timed_out[0]);
        assert_eq!(timed_out[0]["stage"], "code", "{}", timed_out[0]);
        assert_eq!(timed_out[0]["during"], "resume", "{}", timed_out[0]);
        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "a refused --agent resume hands nothing off"
        );
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "a refused resume leaves the state file as it was"
        );
    }

    /// D-17 (#287), #581, #584 item 14: `resume --agent pi` with a pi whose health check
    /// hangs is checked once (#569), refused, and leaves `agent_health_check_timed_out`
    /// (`during: resume`) followed by `agent_handoff_refused` naming the stage, both
    /// agents and the timeout. The parent half counts one check.
    #[test]
    fn a_refused_resume_agent_records_the_timeout_then_the_refusal() {
        const NAME: &str = "pipeline_launch::tests::\
                            a_refused_resume_agent_records_the_timeout_then_the_refusal";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("claude");
            devflow_core::test_support::write_executable(
                &path_dir.path().join("pi"),
                PI_READY_ONCE_THEN_HUNG_STUB,
            );
            // The first call answers ready, so seed it: every check this test makes hangs.
            std::fs::write(path_dir.path().join("pi-auth-calls"), "seed\n").unwrap();
            link_sleep(path_dir.path());
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            let calls =
                std::fs::read_to_string(path_dir.path().join("pi-auth-calls")).unwrap_or_default();
            assert_eq!(
                calls.lines().count(),
                2,
                "the seed and one check: {calls:?}"
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6142);
        save_stopped_code_run(root, phase, &[], &[]);
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let err = resume_with_fallback(root, phase, Some(AgentKind::Pi), vec![], false, false)
            .expect_err("a hung --agent target is refused")
            .to_string();

        assert!(err.contains("handoff to pi refused"), "{err}");
        assert!(err.contains(agents::HEALTH_CHECK_TIMED_OUT), "{err}");
        let timed_out = events_named(root, "agent_health_check_timed_out");
        assert_eq!(timed_out.len(), 1, "one timeout event: {timed_out:?}");
        assert_eq!(timed_out[0]["during"], "resume", "{}", timed_out[0]);
        let refused = events_named(root, "agent_handoff_refused");
        assert_eq!(refused.len(), 1, "one refusal event: {refused:?}");
        assert_eq!(refused[0]["stage"], "code", "{}", refused[0]);
        assert_eq!(refused[0]["from_agent"], "claude", "{}", refused[0]);
        assert_eq!(refused[0]["to_agent"], "pi", "{}", refused[0]);
        assert!(
            refused[0]["reason"]
                .as_str()
                .is_some_and(|reason| reason.starts_with(agents::HEALTH_CHECK_TIMED_OUT)),
            "{}",
            refused[0]
        );
        let timed_out_at = first_event_at(root, "agent_health_check_timed_out");
        let refused_at = first_event_at(root, "agent_handoff_refused");
        assert!(
            timed_out_at < refused_at,
            "the timeout precedes the refusal: {timed_out_at:?} {refused_at:?}"
        );
        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "nothing handed off"
        );
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "the state is as it was"
        );
    }

    /// #569: an advancing `resume --agent pi` (a run its `--until plan` cap halted)
    /// checks pi once, inside the handoff's commit, which also writes the advance. pi
    /// answers ready only on its first check and hangs after, so the old pre-check plus
    /// the handoff's own check refused after the advance was committed. The parent half
    /// counts one check.
    #[test]
    fn an_advancing_resume_agent_hands_off_and_advances_in_one_write() {
        const NAME: &str = "pipeline_launch::tests::\
                            an_advancing_resume_agent_hands_off_and_advances_in_one_write";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("claude");
            devflow_core::test_support::write_executable(
                &path_dir.path().join("pi"),
                PI_READY_ONCE_THEN_HUNG_STUB,
            );
            link_sleep(path_dir.path());
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            let calls =
                std::fs::read_to_string(path_dir.path().join("pi-auth-calls")).unwrap_or_default();
            assert_eq!(calls.lines().count(), 1, "pi was checked once: {calls:?}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6190);
        save_until_plan_halt_at(root, phase, &[], 0.1);
        let snapshot = snapshot_after_handoff(root, phase);
        let state = workflow::load_state(root, phase).unwrap();

        let result = resume_loaded(
            root,
            phase,
            state,
            Some(AgentKind::Pi),
            vec![],
            false,
            false,
        );

        result.expect("the resume hands Code to pi");
        let between = snapshot
            .borrow_mut()
            .take()
            .expect("the hook ran after the handoff");
        assert_eq!(
            between.stage,
            Stage::Code,
            "the advance is in the handoff's write"
        );
        assert_eq!(between.agent, AgentKind::Pi, "the handoff committed");
        assert_eq!(
            between.stop_until, None,
            "the fired cap is spent in the same write"
        );
        let moved_at = first_event_at(root, "transition");
        let handed_at = first_event_at(root, "agent_handoff");
        assert!(
            moved_at.is_some() && moved_at < handed_at,
            "the transition precedes the handoff: {moved_at:?} {handed_at:?}"
        );
        assert!(
            events_named(root, "agent_handoff_refused").is_empty(),
            "control (#581): a healthy handoff records no refusal"
        );
    }

    /// #569: an advancing `resume --agent pi` whose target is refused leaves the state
    /// file byte-identical and records no `transition`: nothing was advanced.
    #[test]
    fn a_refused_advancing_resume_agent_changes_nothing() {
        const NAME: &str =
            "pipeline_launch::tests::a_refused_advancing_resume_agent_changes_nothing";
        let path_dir = agent_free_dir_with_agent_stub("claude");
        devflow_core::test_support::write_executable(
            &path_dir.path().join("pi"),
            PI_NOT_READY_STUB,
        );
        if parent_of_a_child_with(NAME, path_dir) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6191);
        save_until_plan_halt_at(root, phase, &[], 0.1);
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();
        let state = workflow::load_state(root, phase).unwrap();

        let err = resume_loaded(
            root,
            phase,
            state,
            Some(AgentKind::Pi),
            vec![],
            false,
            false,
        )
        .expect_err("an unhealthy --agent target is refused")
        .to_string();

        assert!(err.contains("handoff to pi refused"), "{err}");
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "the state is as it was"
        );
        assert!(
            events_named(root, "transition").is_empty(),
            "nothing advanced"
        );
        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "nothing handed off"
        );
    }

    /// Control (D-17, #287): `resume --agent pi` with a pi whose health check answers
    /// not ready is refused without a timeout in its text and records no
    /// `agent_health_check_timed_out`, leaving the state file as it was.
    #[test]
    fn an_unhealthy_resume_agent_target_emits_no_timeout_event() {
        const NAME: &str =
            "pipeline_launch::tests::an_unhealthy_resume_agent_target_emits_no_timeout_event";
        let path_dir = agent_free_dir_with_agent_stub("claude");
        devflow_core::test_support::write_executable(
            &path_dir.path().join("pi"),
            PI_NOT_READY_STUB,
        );
        if parent_of_a_child_with(NAME, path_dir) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6143);
        save_stopped_code_run(root, phase, &[], &[]);
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let err = resume_with_fallback(root, phase, Some(AgentKind::Pi), vec![], false, false)
            .expect_err("an unhealthy --agent target is refused")
            .to_string();

        assert!(err.contains("handoff to pi refused"), "{err}");
        assert!(!err.contains(agents::HEALTH_CHECK_TIMED_OUT), "{err}");
        assert!(
            events_named(root, "agent_health_check_timed_out").is_empty(),
            "an unhealthy target is not recorded as hung"
        );
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "a refused resume leaves the state file as it was"
        );
    }

    /// A transport cancel whose envelope still carries a success marker: the
    /// Antigravity shape `agent_result` reads as [`agent_result::AgentStatus::Ambiguous`]
    /// at Layer 1, whatever the run's agent.
    const AMBIGUOUS_CANCEL_CAPTURE: &str = concat!(
        r#"{"event":"init","model":"gemini-3.7-flash-high","inputFormat":"stream-json","outputFormat":"stream-json","printTimeout":"60m"}"#,
        "\n",
        r#"{"event":"result","result":{"status":"ERROR","response":"DEVFLOW_RESULT: {\"status\":\"success\"}\n","error":"context canceled"}}"#,
        "\n"
    );

    /// The ordering edge: failover sits only inside the `RateLimited` arm. An
    /// `Ambiguous` outcome at Code with an unused fallback re-drives the same
    /// agent, emits no `agent_handoff`, and leaves the fallback unused. The
    /// re-driven `claude` waits, so its supervisor writes nothing more before the
    /// state is read.
    #[test]
    fn an_ambiguous_outcome_with_an_unused_fallback_re_drives_without_handing_off() {
        const NAME: &str = "pipeline_launch::tests::an_ambiguous_outcome_with_an_unused_fallback_re_drives_without_handing_off";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = waiting_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5168);
        save_rate_limited_code_run(root, phase, &[AgentKind::Codex], &[], 0);
        std::fs::write(
            devflow_core::agent_result::stdout_path(root, phase),
            AMBIGUOUS_CANCEL_CAPTURE,
        )
        .unwrap();

        let launch = advance(root, Some(phase)).unwrap();
        let reloaded = workflow::load_state(root, phase).unwrap();

        assert_eq!(
            events_named(root, "ambiguous_transport_retry").len(),
            1,
            "the Ambiguous route ran"
        );
        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "an Ambiguous outcome never hands off: {:?}",
            events_named(root, "agent_handoff")
        );
        assert_eq!(
            reloaded.fallback_agents,
            vec![AgentKind::Codex],
            "the rotation stays unused"
        );
        assert_eq!(reloaded.agent, AgentKind::Claude);
        assert_eq!(
            launch.map(|launch| (launch.state.stage, launch.state.agent)),
            Some((Stage::Code, AgentKind::Claude)),
            "the same agent was re-driven"
        );
    }

    // ---- 51-07: a same-stage relaunch replays the interrupted fix pass (D-09) ----

    /// [`waiting_agents_dir`] whose `claude` and `codex` first write their argv,
    /// NUL-separated, to `<program>-argv.bin` in their working directory, then
    /// create `<program>-argv.done`, then wait (bounded, about 60 s) like the
    /// stubs they replace. The marker is created after the write completes, so a
    /// reader that sees it reads the whole argv.
    fn argv_recording_agents_dir() -> tempfile::TempDir {
        let path_dir = waiting_agents_dir();
        for program in ["claude", "codex"] {
            let path = path_dir.path().join(program);
            devflow_core::test_support::write_executable(
                &path,
                &format!(
                    "#!/bin/sh\ncase \"$1\" in --version) exit 0 ;; esac\n\
                     for arg in \"$@\"; do printf '%s\\0' \"$arg\"; done > {program}-argv.bin\n\
                     : > {program}-argv.done\n\
                     i=0\nwhile [ ! -e never-released ] && [ \"$i\" -lt 1200 ]; do sleep 0.05; i=$((i+1)); done\n\
                     exit 0\n"
                ),
            );
        }
        path_dir
    }

    /// The argv the `program` stub from [`argv_recording_agents_dir`] recorded in
    /// `workdir`, waiting (bounded) for its marker; panics naming the program if
    /// the stub never ran.
    fn recorded_argv(workdir: &Path, program: &str) -> Vec<String> {
        const RECORD_WAIT: Duration = Duration::from_secs(30);
        let done = workdir.join(format!("{program}-argv.done"));
        let deadline = std::time::Instant::now() + RECORD_WAIT;
        while !done.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "the {program} stub recorded no argv within {RECORD_WAIT:?} in {}",
                workdir.display()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let bytes = std::fs::read(workdir.join(format!("{program}-argv.bin"))).unwrap();
        bytes
            .split(|byte| *byte == 0)
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect()
    }

    /// Run a Code rate limit through a real `advance` for a Supervise-mode Claude
    /// run of `phase` at `root` with an unused Codex fallback, from a Code state
    /// entered by a loop-back with `fix` (`None`: a plain Code state). Returns the
    /// argv the handed-back `codex` launch carries.
    fn fail_over_from_code(
        root: &Path,
        phase: PhaseId,
        fix: Option<prompt::FixType>,
    ) -> Vec<String> {
        fail_over_from_code_with_note(root, phase, fix, None)
    }

    /// [`fail_over_from_code`] whose loop-back into Code carried the rejection
    /// note `note` (GATE-01): the fix pass records it as `code_fix_note`.
    fn fail_over_from_code_with_note(
        root: &Path,
        phase: PhaseId,
        fix: Option<prompt::FixType>,
        note: Option<&str>,
    ) -> Vec<String> {
        init_repo(root);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = if fix.is_some() {
            Stage::Validate
        } else {
            Stage::Code
        };
        state.fallback_agents = vec![AgentKind::Codex];
        workflow::save_state(&state).unwrap();
        if let Some(fix) = fix {
            crate::pipeline_gate::prepare_loop_back_to_code(
                root,
                &mut state,
                fix,
                note.map(str::to_string),
                None,
                crate::pipeline_gate::LoopBackReason::GateResponse,
                false,
            )
            .unwrap();
        }
        let entered = workflow::load_state(root, phase).unwrap();
        assert_eq!(entered.stage, Stage::Code);
        assert_eq!(
            entered.code_fix, fix,
            "the Code pass records the fix type it was entered with"
        );
        write_rate_limit_capture(root, phase);

        let launch = advance(root, Some(phase))
            .unwrap()
            .expect("the handoff relaunches the stage");
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex, "the run handed off");
        assert_eq!(
            launch.state.agent,
            AgentKind::Codex,
            "the fallback is launched"
        );
        launch.args
    }

    /// Codex's rendering of the Code intent for `phase` with `fix` and no notes.
    fn codex_code_prompt(phase: PhaseId, fix: Option<prompt::FixType>) -> String {
        agents::driver_for(AgentKind::Codex).render_prompt(&prompt::StageIntent::Code {
            phase,
            fix,
            fix_note: None,
            relaunch_note: None,
            reverify_report: None,
        })
    }

    /// `rendered` followed by the handoff block (FAIL-03) a rate-limit hop from
    /// claude appends: the prompt a relaunched fallback receives.
    fn with_claude_handoff_block(rendered: String) -> String {
        format!(
            "{rendered}\n\n{}",
            prompt::handoff_block(AgentKind::Claude, prompt::HandoffCause::RateLimited)
        )
    }

    /// D-07 (Code, D-09, review B-1): a Code handoff in the middle of a gaps-only pass
    /// hands the fallback the gaps-only workflow, replayed from the persisted
    /// `code_fix` and rendered by the FALLBACK's driver; the assertion is on the argv
    /// the handed-back `codex` launch carries. The handoff block (FAIL-03) follows that
    /// rendering, so the expected prompt is the rendering with the block appended, and
    /// the negative compares against the same block-appended form so it still tells
    /// the two renderings apart. The plain Code pass is its own control,
    /// [`a_plain_code_handoff_runs_execute_phase`].
    #[test]
    fn a_handoff_in_a_gaps_pass_reruns_the_gaps_pass() {
        const NAME: &str = "pipeline_launch::tests::a_handoff_in_a_gaps_pass_reruns_the_gaps_pass";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let code_prompt = codex_code_prompt;
        let with_block = with_claude_handoff_block;

        let fix_dir = tempfile::tempdir().unwrap();
        let fix_phase = PhaseId::new(5171);
        let argv = fail_over_from_code(fix_dir.path(), fix_phase, Some(prompt::FixType::GapsOnly));
        let gaps_only = code_prompt(fix_phase, Some(prompt::FixType::GapsOnly));
        assert_ne!(gaps_only, code_prompt(fix_phase, None));
        assert!(
            argv.contains(&with_block(gaps_only)),
            "the fallback receives the gaps-only pass in Codex's own rendering, then the \
             handoff block: {argv:?}"
        );
        assert!(
            !argv.contains(&with_block(code_prompt(fix_phase, None))),
            "the fallback does not receive the plain execute-phase prompt: {argv:?}"
        );
    }

    /// The control of [`a_handoff_in_a_gaps_pass_reruns_the_gaps_pass`] (D-07): the
    /// same handoff from a plain Code pass delivers the plain execute-phase rendering,
    /// block appended, and no fix pass.
    #[test]
    fn a_plain_code_handoff_runs_execute_phase() {
        const NAME: &str = "pipeline_launch::tests::a_plain_code_handoff_runs_execute_phase";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let plain_dir = tempfile::tempdir().unwrap();
        let plain_phase = PhaseId::new(5175);
        let argv = fail_over_from_code(plain_dir.path(), plain_phase, None);
        assert!(
            argv.contains(&with_claude_handoff_block(codex_code_prompt(
                plain_phase,
                None
            ))),
            "a plain Code handoff delivers execute-phase: {argv:?}"
        );
        assert!(
            !argv.contains(&with_claude_handoff_block(codex_code_prompt(
                plain_phase,
                Some(prompt::FixType::GapsOnly)
            ))),
            "a plain Code handoff delivers no fix prompt: {argv:?}"
        );
    }

    /// Run a rate limit at `stage` through a real `advance` for a Supervise-mode
    /// Claude run of `phase` at `root` whose rotation is `[codex]`, recording the
    /// launches. Returns the launches and the argv the handed-back `codex` launch
    /// carries.
    fn fail_over_at(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
    ) -> (Vec<(Stage, AgentKind)>, Vec<String>) {
        init_repo(root);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = stage;
        state.fallback_agents = vec![AgentKind::Codex];
        workflow::save_state(&state).unwrap();
        write_rate_limit_capture(root, phase);

        LAUNCH_PROBE.set(Some(Vec::new()));
        let launch = advance(root, Some(phase));
        let probe = LAUNCH_PROBE.take().expect("the probe was set");
        let launch = launch.unwrap().expect("the handoff relaunches the stage");
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Codex, "the run handed off");
        assert_eq!(reloaded.stage, stage, "the same stage, not the next");
        assert_eq!(
            launch.state.agent,
            AgentKind::Codex,
            "the fallback is launched"
        );
        (probe, launch.args)
    }

    /// D-07, Plan: a denial at Plan hands to codex, whose relaunched prompt is codex's
    /// own rendering of the Plan intent, the #460 completion check included, with the
    /// handoff block appended. The relaunch reuses that check, so a hop over
    /// half-written plans cannot read as a finished Plan.
    #[test]
    fn a_plan_handoff_relaunches_the_plan_prompt_with_its_completion_check() {
        const NAME: &str = "pipeline_launch::tests::a_plan_handoff_relaunches_the_plan_prompt_with_its_completion_check";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5885);
        let plan_prompt = agents::driver_for(AgentKind::Codex)
            .render_prompt(&prompt::StageIntent::for_stage(Stage::Plan, phase));
        const COMPLETION_CHECK: &str = "A PLAN.md on disk alone is not a finished Plan.";
        assert!(
            plan_prompt.contains(COMPLETION_CHECK),
            "fixture: codex's Plan rendering carries the #460 check: {plan_prompt}"
        );

        let (probe, argv) = fail_over_at(dir.path(), phase, Stage::Plan);

        assert_eq!(probe, vec![(Stage::Plan, AgentKind::Codex)]);
        assert!(
            argv.contains(&with_claude_handoff_block(plan_prompt)),
            "codex relaunches the Plan prompt, then the handoff block: {argv:?}"
        );
        assert!(
            argv.iter().any(|arg| arg.contains(COMPLETION_CHECK)),
            "the relaunch keeps the completion check: {argv:?}"
        );
    }

    /// D-07, Validate: a denial at Validate hands to codex and reruns Validate under
    /// it (LAUNCH_PROBE `(Validate, Codex)`), with codex's rendering of the Validate
    /// intent and the handoff block appended.
    #[test]
    fn a_denial_at_validate_hands_off_and_reruns_validation() {
        const NAME: &str =
            "pipeline_launch::tests::a_denial_at_validate_hands_off_and_reruns_validation";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5886);
        let validate_prompt = agents::driver_for(AgentKind::Codex)
            .render_prompt(&prompt::StageIntent::for_stage(Stage::Validate, phase));

        let (probe, argv) = fail_over_at(dir.path(), phase, Stage::Validate);

        assert_eq!(
            probe,
            vec![(Stage::Validate, AgentKind::Codex)],
            "Validate reruns once, under codex"
        );
        assert!(
            argv.contains(&with_claude_handoff_block(validate_prompt)),
            "codex reruns the Validate prompt, then the handoff block: {argv:?}"
        );
    }

    /// D-06/D-07: a rotation hop is not an infra fault, nor is a member the walk
    /// refused first. With `infra_failures` at 2 and the rotation `[pi, codex]`, pi
    /// (absent from PATH) is refused, the walk hops to codex, and the counter is 2.
    #[test]
    fn a_rotation_hop_leaves_infra_failures_unchanged() {
        const NAME: &str = "pipeline_launch::tests::a_rotation_hop_leaves_infra_failures_unchanged";
        if parent_of_a_child_with(NAME, waiting_agents_dir()) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5887);
        save_rate_limited_code_run(root, phase, &[AgentKind::Pi, AgentKind::Codex], &[], 2);

        let launch = advance(root, Some(phase)).unwrap();
        let reloaded = workflow::load_state(root, phase).unwrap();

        assert_eq!(
            events_named(root, "agent_handoff_refused").len(),
            1,
            "pi is refused first"
        );
        assert_eq!(events_named(root, "agent_handoff").len(), 1, "one hop");
        assert_eq!(reloaded.agent, AgentKind::Codex);
        assert_eq!(
            reloaded.infra_failures, 2,
            "neither the refusal nor the hop is charged to the infra counter"
        );
        assert_eq!(
            launch.map(|launch| (launch.state.stage, launch.state.agent)),
            Some((Stage::Code, AgentKind::Codex))
        );
    }

    /// D-04/D-07: delivery-canary evidence and the session id do not cross a rotation
    /// hop. A Code run on claude with a `Confirmed` canary and a session id hops to
    /// codex through the walk; the state on disk then records neither.
    #[test]
    fn a_rotation_hop_clears_the_recorded_canary() {
        const NAME: &str = "pipeline_launch::tests::a_rotation_hop_clears_the_recorded_canary";
        if parent_of_a_child_with(NAME, waiting_agents_dir()) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5888);
        save_rate_limited_code_run(root, phase, &[AgentKind::Codex, AgentKind::Pi], &[], 0);
        let mut saved = workflow::load_state(root, phase).unwrap();
        saved.session_id = Some("s-primary".to_string());
        workflow::save_state(&saved).unwrap();
        assert_eq!(
            (saved.canary.clone(), saved.session_id.clone()),
            (
                Some(canary::CanaryOutcome::Confirmed),
                Some("s-primary".to_string())
            ),
            "fixture: the primary's evidence is recorded"
        );

        advance(root, Some(phase)).unwrap();
        let reloaded = workflow::load_state(root, phase).unwrap();

        assert_eq!(reloaded.agent, AgentKind::Codex, "the walk hopped");
        assert_eq!(reloaded.fallback_agents, vec![AgentKind::Pi]);
        assert_eq!(
            (reloaded.canary, reloaded.session_id),
            (None, None),
            "the primary's canary and session id stay behind"
        );
    }

    /// The Codex `exec --json` quota denial (D-14): the four JSONL lines a Codex turn
    /// that hit its usage limit prints, its message carrying the U+2019 apostrophe.
    fn codex_quota_capture() -> String {
        let message = "You\u{2019}ve hit your usage limit. Try again later.";
        [
            serde_json::json!({"type": "thread.started", "thread_id": "t-1"}),
            serde_json::json!({"type": "turn.started"}),
            serde_json::json!({"type": "error", "message": message}),
            serde_json::json!({"type": "turn.failed", "error": {"message": message}}),
        ]
        .iter()
        .map(|line| format!("{line}\n"))
        .collect()
    }

    /// A Code run of `phase` at `root` on codex (Supervise), whose rotation is
    /// `[claude]` and `infra_failures` is `infra`, with a Codex quota capture.
    fn save_rate_limited_codex_code_run(root: &Path, phase: PhaseId, infra: u32) {
        init_repo(root);
        ignore_devflow_dir(root);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.stage = Stage::Code;
        state.fallback_agents = vec![AgentKind::Claude];
        state.infra_failures = infra;
        workflow::save_state(&state).unwrap();
        let stdout = devflow_core::agent_result::stdout_path(root, phase);
        std::fs::create_dir_all(stdout.parent().unwrap()).unwrap();
        std::fs::write(&stdout, codex_quota_capture()).unwrap();
    }

    /// A `claude` that answers the delivery canary with its token (parameter expansion
    /// only: the agent-free PATH has no grep) and otherwise waits like the stubs of
    /// [`waiting_agents_dir`].
    const CLAUDE_CANARY_ANSWERING_STUB: &str = "#!/bin/sh\ncase \"$1\" in --version) exit 0 ;; esac\n\
         IFS= read -r turn\n\
         case \"$turn\" in\n  *DEVFLOW_DELIVERY_CANARY_*)\n    \
         t=${turn#*DEVFLOW_DELIVERY_CANARY_}; t=${t%%[!0-9a-f]*}\n    \
         printf '{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"session_id\":\"s-fake\",\"result\":\"DEVFLOW_DELIVERY_CANARY_%s\"}\\n' \"$t\"\n    \
         exit 0 ;;\nesac\n\
         i=0\nwhile [ ! -e never-released ] && [ \"$i\" -lt 1200 ]; do sleep 0.05; i=$((i+1)); done\n\
         exit 0\n";

    /// #323 (D-17), a non-Claude primary: a Code run on codex whose capture is the
    /// Codex JSONL quota denial hands to claude, its rotation's one member. Claude
    /// passes its own delivery canary and is relaunched at Code; the hop spends codex.
    #[test]
    fn a_codex_primary_hands_off_on_a_rate_limit() {
        const NAME: &str = "pipeline_launch::tests::a_codex_primary_hands_off_on_a_rate_limit";
        let path_dir = waiting_agents_dir();
        devflow_core::test_support::write_executable(
            &path_dir.path().join("claude"),
            CLAUDE_CANARY_ANSWERING_STUB,
        );
        if parent_of_a_child_with(NAME, path_dir) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5889);
        save_rate_limited_codex_code_run(root, phase, 0);

        let (probe, gate_opened, error) = advance_recording_launches(root, phase, Stage::Code);
        assert!(
            !gate_opened,
            "a codex denial with a rotation hands off, no gate"
        );
        assert_eq!(error, None, "advance failed");
        let reloaded = workflow::load_state(root, phase).unwrap();

        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "one handoff: {handoffs:?}");
        assert_eq!(handoffs[0]["from_agent"], "codex", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["to_agent"], "claude", "{}", handoffs[0]);
        assert_eq!(handoffs[0]["reason"], "rate_limited", "{}", handoffs[0]);
        assert_eq!(reloaded.agent, AgentKind::Claude);
        assert_eq!(
            (reloaded.fallback_agents, reloaded.fallback_spent),
            (vec![], vec![AgentKind::Codex]),
            "the hop popped claude and spent codex"
        );
        assert_eq!(
            reloaded.canary,
            Some(canary::CanaryOutcome::Confirmed),
            "claude ran its own canary"
        );
        assert_eq!(
            probe,
            vec![(Stage::Code, AgentKind::Claude)],
            "Code is relaunched once, under claude"
        );
    }

    /// #323 (D-17): a hop whose relaunch fails, with `infra_failures` at
    /// `MAX_INFRA_FAILURES - 1`. The claude fallback's canary comes back `Absent` (its
    /// stub prints nothing), so the relaunch is refused: `agent_handoff_relaunch_failed`
    /// names the hop, and `handle_infra_outcome` charges that one failure, which
    /// reaches the ceiling, so the run aborts rather than gates (`gate_or_abort_infra`).
    /// The hop itself charged nothing (D-06). Control in the same test: one lower, the
    /// same failure gates at Code with the counter one short of the ceiling.
    #[test]
    fn a_failed_relaunch_one_short_of_the_infra_ceiling_gates() {
        const NAME: &str =
            "pipeline_launch::tests::a_failed_relaunch_one_short_of_the_infra_ceiling_gates";
        if parent_of_a_child_with(NAME, waiting_agents_dir_with_a_silent_claude()) {
            return;
        }
        let ceiling = mode::MAX_INFRA_FAILURES;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5890);
        save_rate_limited_codex_code_run(root, phase, ceiling - 1);
        let (_, gate_opened, error) = advance_recording_launches(root, phase, Stage::Code);
        assert!(!gate_opened, "no gate at the ceiling");
        assert_eq!(error, None, "advance failed");
        let failed = events_named(root, "agent_handoff_relaunch_failed");
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert_eq!(failed[0]["from_agent"], "codex", "{}", failed[0]);
        assert_eq!(failed[0]["to_agent"], "claude", "{}", failed[0]);
        assert_eq!(events_named(root, "agent_handoff").len(), 1, "the hop ran");
        let aborted = events_named(root, "workflow_aborted");
        assert_eq!(aborted.len(), 1, "the ceiling aborts: {aborted:?}");
        assert!(
            aborted[0].to_string().contains(&format!(
                "infrastructure failures reached the ceiling ({ceiling} of {ceiling})"
            )),
            "{}",
            aborted[0]
        );

        let control_dir = tempfile::tempdir().unwrap();
        let control_root = control_dir.path();
        let control_phase = PhaseId::new(5891);
        save_rate_limited_codex_code_run(control_root, control_phase, ceiling - 2);
        let at_gate = state_on_disk_at_gate(control_root, control_phase, Stage::Code, || {
            advance(control_root, Some(control_phase)).unwrap();
        });
        assert_eq!(
            events_named(control_root, "agent_handoff_relaunch_failed").len(),
            1,
            "control: the same failed relaunch"
        );
        assert_eq!(
            at_gate.infra_failures,
            ceiling - 1,
            "control: one failure charged, one short of the ceiling, and the run gates"
        );
        assert_eq!(at_gate.agent, AgentKind::Claude, "control: the hop stands");
    }

    /// [`waiting_agents_dir`] whose `claude` exits at once with no output, so its
    /// delivery canary reads `Absent`.
    fn waiting_agents_dir_with_a_silent_claude() -> tempfile::TempDir {
        let path_dir = waiting_agents_dir();
        devflow_core::test_support::write_executable(
            &path_dir.path().join("claude"),
            "#!/bin/sh\nexit 0\n",
        );
        path_dir
    }

    /// FAIL-03 (D-10, D-11): after a rate-limit hop claude → codex at Code, the
    /// relaunched codex prompt ends with the handoff block naming claude and the
    /// quota denial, and the handoff commit persisted the note it was built from.
    #[test]
    fn a_handoff_relaunch_prompt_carries_the_handoff_block() {
        const NAME: &str =
            "pipeline_launch::tests::a_handoff_relaunch_prompt_carries_the_handoff_block";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(6061);
        let argv = fail_over_from_code(dir.path(), phase, None);
        let block = prompt::handoff_block(AgentKind::Claude, prompt::HandoffCause::RateLimited);
        assert!(
            argv.iter().any(|arg| arg.ends_with(&block)),
            "the relaunched codex prompt ends with the handoff block: {argv:?}"
        );
        let reloaded = workflow::load_state(dir.path(), phase).unwrap();
        assert_eq!(
            reloaded.handoff_note,
            Some(devflow_core::state::HandoffNote::new(
                AgentKind::Claude,
                prompt::HandoffCause::RateLimited
            )),
            "the handoff commit persisted the note"
        );
    }

    /// FAIL-03 (D-10, ROADMAP criterion 3): a first launch, with no handoff,
    /// carries none of the handoff block's text. Control in the same test, so
    /// the absence can fail: the same launch with a handoff note carries the
    /// block, last, after the operator-override block (T-55-13).
    #[test]
    fn a_first_launch_carries_no_handoff_block() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = override_launch_state(root);
        let launch = prepare_stage_launch(&mut state, "stage prompt".to_string(), None).unwrap();
        let text = delivered_text(&launch);
        assert!(
            !text.contains(prompt::HANDOFF_KEEP_UNCOMMITTED_WORK),
            "a first launch has no uncommitted-work sentence:\n{text}"
        );
        assert!(
            !text.contains("You are taking over this stage"),
            "a first launch takes nothing over:\n{text}"
        );

        let run = state.started_at.clone();
        append_events(
            root,
            &[
                override_asked("q1"),
                override_event("q1", "o1", "b", "a", &run),
            ],
        );
        state.handoff_note = Some(devflow_core::state::HandoffNote::new(
            AgentKind::Codex,
            prompt::HandoffCause::CanaryRefused,
        ));
        let launch = prepare_stage_launch(&mut state, "stage prompt".to_string(), None).unwrap();
        let text = delivered_text(&launch);
        let block = prompt::handoff_block(AgentKind::Codex, prompt::HandoffCause::CanaryRefused);
        assert!(
            text.trim_end().ends_with(&block),
            "control: a launch with a handoff note ends with the block:\n{text}"
        );
        let override_at = text
            .find(prompt::OVERRIDE_INTRODUCTION)
            .expect("control: the override block is present");
        assert!(
            override_at < text.find(&block).unwrap(),
            "the handoff block follows the override block:\n{text}"
        );
    }

    /// FAIL-03 (D-11, restart control): the run stops after the handoff commit and
    /// before the relaunch, which is where `after_failover_commit` holds a runner, and
    /// a plain `resume` then launches the replacement with the block, because the note
    /// was persisted in the handoff commit rather than held in memory.
    #[test]
    fn a_resume_after_the_handoff_commit_keeps_the_handoff_block() {
        const NAME: &str =
            "pipeline_launch::tests::a_resume_after_the_handoff_commit_keeps_the_handoff_block";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6062);
        init_repo(root);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.fallback_agents = vec![AgentKind::Codex];
        workflow::save_state(&state).unwrap();

        // The commit `fail_over_on_rate_limit` makes, then the stop a runner held at
        // `after_failover_commit` records when its token fires: nothing is relaunched.
        let handed = hand_off_agent(
            root,
            &mut state,
            AgentKind::Codex,
            HandoffReason::RateLimited,
            HandoffExtras::default(),
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(
            handed,
            HandoffOutcome::HandedOff {
                from: AgentKind::Claude
            }
        );
        let _ = crate::stop_record::record_runner_stop(root, phase, None);
        let stopped = workflow::load_state(root, phase).unwrap();
        assert!(
            stopped.stopped,
            "premise: the run is stopped before the relaunch"
        );
        assert!(
            !root.join("codex-argv.done").exists(),
            "premise: codex was never launched"
        );

        crate::service::double::set_full_runner(true);
        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();
        let block = prompt::handoff_block(AgentKind::Claude, prompt::HandoffCause::RateLimited);
        let argv = recorded_argv(root, "codex");
        assert!(
            argv.iter().any(|arg| arg.ends_with(&block)),
            "the resumed replacement's prompt ends with the handoff block: {argv:?}"
        );
    }

    /// FAIL-03 (D-11): `resume --agent codex` writes the note with the operator's
    /// cause in the handoff commit, and the launched codex prompt ends with that
    /// block.
    #[test]
    fn resume_agent_carries_the_operator_resume_cause() {
        const NAME: &str = "pipeline_launch::tests::resume_agent_carries_the_operator_resume_cause";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6063);
        save_stopped_code_run(root, phase, &[], &[]);

        let snapshot: std::rc::Rc<std::cell::RefCell<Option<State>>> = std::rc::Rc::default();
        let seen = std::rc::Rc::clone(&snapshot);
        let hook_root = root.to_path_buf();
        set_after_handoff(move || {
            *seen.borrow_mut() = Some(workflow::load_state(&hook_root, phase).unwrap());
        });

        crate::service::double::set_full_runner(true);
        let result =
            resume_with_fallback(root, phase, Some(AgentKind::Codex), vec![], false, false);
        let _runners = crate::service::double::LaunchedRunners;
        result.expect("resume --agent codex hands off");

        let between = snapshot
            .borrow_mut()
            .take()
            .expect("the hook ran after the handoff");
        assert_eq!(
            between.handoff_note,
            Some(devflow_core::state::HandoffNote::new(
                AgentKind::Claude,
                prompt::HandoffCause::OperatorResume
            )),
            "the handoff commit writes the operator's cause"
        );
        let block = prompt::handoff_block(AgentKind::Claude, prompt::HandoffCause::OperatorResume);
        let argv = recorded_argv(root, "codex");
        assert!(
            argv.iter().any(|arg| arg.ends_with(&block)),
            "the codex prompt ends with the operator-resume block: {argv:?}"
        );
    }

    // ---- FAIL-06 (D-16): resume's three `--agent` cases on a refused canary ----

    /// [`save_stopped_code_run`] whose recorded delivery canary refused Claude
    /// (`Absent`), so every launch under Claude at Code is refused until it is cleared.
    fn save_stopped_code_run_with_a_refused_canary(
        root: &Path,
        phase: PhaseId,
        rotation: &[AgentKind],
    ) -> State {
        let mut state = save_stopped_code_run(root, phase, rotation, &[]);
        state.canary = Some(canary::CanaryOutcome::Absent);
        workflow::save_state(&state).unwrap();
        assert!(
            recorded_canary_refusal(&state).is_some(),
            "premise: the recorded canary refuses Claude at Code"
        );
        state
    }

    /// FAIL-06 (D-16, closes 999.194): `resume --agent claude` on a Claude run whose
    /// recorded canary refused Claude clears that refusal in the resume's commit, records
    /// one `canary_cleared_by_resume` naming the agent and the stage, hands nothing off,
    /// and relaunches the run once, under Claude, so its launch runs the canary again.
    /// The relaunch is counted as the runner unit the resume starts: a resume launches the
    /// stage through that runner, never through an in-process [`launch_stage`].
    #[test]
    fn resume_with_the_same_agent_reruns_a_refused_canary_once() {
        const NAME: &str =
            "pipeline_launch::tests::resume_with_the_same_agent_reruns_a_refused_canary_once";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6110);
        save_stopped_code_run_with_a_refused_canary(root, phase, &[]);

        let result =
            resume_with_fallback(root, phase, Some(AgentKind::Claude), vec![], false, false);
        let _runners = crate::service::double::LaunchedRunners;
        let error = result.as_ref().err().map(ToString::to_string);
        assert!(
            result.is_ok(),
            "resume --agent claude reruns the refused canary instead of refusing: {error:?}"
        );

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            reloaded.canary, None,
            "the resume's commit cleared the recorded refusal"
        );
        assert_eq!(reloaded.agent, AgentKind::Claude, "the run stays on claude");
        assert!(!reloaded.stopped, "the resume cleared the stop");
        assert_eq!(
            reloaded.handoff_note, None,
            "a same-agent resume is no handoff"
        );
        assert!(
            events_named(root, "agent_handoff").is_empty(),
            "a same-agent resume emits no agent_handoff"
        );
        let cleared = events_named(root, "canary_cleared_by_resume");
        assert_eq!(cleared.len(), 1, "one clear event: {cleared:?}");
        assert_eq!(cleared[0]["agent"], "claude", "{}", cleared[0]);
        assert_eq!(cleared[0]["stage"], "code", "{}", cleared[0]);
        assert_eq!(
            crate::service::double::launched_units().len(),
            1,
            "the resume relaunched the run exactly once"
        );
    }

    /// FAIL-06 control (D-16): a plain `resume` on a run whose recorded canary refused its
    /// agent is still refused with the existing text, which names the way on, and writes
    /// nothing: the state file is byte-identical, no clear is recorded, nothing launches.
    #[test]
    fn resume_without_an_agent_still_refuses_a_refused_canary() {
        const NAME: &str =
            "pipeline_launch::tests::resume_without_an_agent_still_refuses_a_refused_canary";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6111);
        save_stopped_code_run_with_a_refused_canary(root, phase, &[]);
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let error = resume_with_fallback(root, phase, None, vec![], false, false)
            .expect_err("a plain resume is refused")
            .to_string();

        assert!(
            error.starts_with(
                "resume refused: the delivery canary recorded for this run refuses claude at \
                 the code stage (background-task notification delivery is ABSENT)"
            ),
            "{error}"
        );
        // Operator decision 2026-12-16 (55-10, "mention both"): the refusal names both
        // ways out, the same agent (the canary runs once more) and another (a handoff).
        for wanted in [
            format!(
                "`devflow resume --phase {phase} --agent claude` to run the delivery canary \
                 once more"
            ),
            format!(
                "`devflow resume --phase {phase} --agent <other>` to continue on another agent"
            ),
        ] {
            assert!(
                error.contains(&wanted),
                "the refusal names `{wanted}`: {error}"
            );
        }
        assert!(error.ends_with("Nothing was changed."), "{error}");
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "a refused resume leaves the state file as it was"
        );
        assert!(
            events_named(root, "canary_cleared_by_resume").is_empty(),
            "nothing was cleared"
        );
        assert!(
            crate::service::double::launched_units().is_empty(),
            "nothing launched"
        );
    }

    /// FAIL-06 (D-16): `resume --agent claude` on a Claude run with no recorded refusal
    /// says the run is already on claude and nothing changed, and is otherwise a plain
    /// resume: the confirmed canary is kept, nothing is cleared or handed off, and the
    /// run relaunches once under claude.
    #[test]
    fn resume_with_the_same_agent_and_no_refusal_says_nothing_changed() {
        assert_eq!(
            same_agent_resume_note(AgentKind::Claude, false, false),
            "resume: the run is already on claude; --agent claude changed nothing"
        );
        // IN-01: when the flag kept the run past a utilization check, it says so.
        assert_eq!(
            same_agent_resume_note(AgentKind::Claude, false, true),
            "resume: the run is already on claude; --agent claude kept it on claude past the \
             utilization check"
        );
        assert_eq!(
            same_agent_resume_note(AgentKind::Claude, true, false),
            "resume: cleared the delivery canary refusal recorded for claude; the relaunch \
             runs the canary again"
        );
        const NAME: &str = "pipeline_launch::tests::resume_with_the_same_agent_and_no_refusal_says_nothing_changed";
        if parent_of_a_claude_and_codex_child(NAME, &[]) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6112);
        save_stopped_code_run(root, phase, &[AgentKind::Codex], &[]);

        let result =
            resume_with_fallback(root, phase, Some(AgentKind::Claude), vec![], false, false);
        let _runners = crate::service::double::LaunchedRunners;
        let error = result.as_ref().err().map(ToString::to_string);
        assert!(result.is_ok(), "the same-agent resume runs: {error:?}");

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.agent, AgentKind::Claude);
        assert_eq!(
            reloaded.canary,
            Some(canary::CanaryOutcome::Confirmed),
            "a confirmed canary is kept"
        );
        assert_eq!(reloaded.handoff_note, None);
        assert_eq!(
            reloaded.fallback_agents,
            vec![AgentKind::Codex],
            "the rotation is kept"
        );
        assert!(!reloaded.stopped);
        assert!(events_named(root, "canary_cleared_by_resume").is_empty());
        assert!(events_named(root, "agent_handoff").is_empty());
        assert_eq!(crate::service::double::launched_units().len(), 1);
    }

    /// FAIL-06 with D-11 and operator Q4: `resume --agent codex` on a Claude run whose
    /// recorded canary refused Claude hands off with the canary cause, not the operator's:
    /// the handoff commit writes `HandoffNote(claude, CanaryRefused)`, drops codex from the
    /// unused rotation as every resume handoff does, leaves the spent list as it was (an
    /// operator's move, not a rotation hop), and the codex prompt ends with that block.
    #[test]
    fn resume_agent_after_a_canary_refusal_carries_the_canary_cause() {
        const NAME: &str =
            "pipeline_launch::tests::resume_agent_after_a_canary_refusal_carries_the_canary_cause";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            devflow_core::test_support::write_executable(
                &path_dir.path().join("pi"),
                PI_READY_STUB,
            );
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(6113);
        save_stopped_code_run_with_a_refused_canary(
            root,
            phase,
            &[AgentKind::Codex, AgentKind::Pi],
        );

        let snapshot: std::rc::Rc<std::cell::RefCell<Option<State>>> = std::rc::Rc::default();
        let seen = std::rc::Rc::clone(&snapshot);
        let hook_root = root.to_path_buf();
        set_after_handoff(move || {
            *seen.borrow_mut() = Some(workflow::load_state(&hook_root, phase).unwrap());
        });

        crate::service::double::set_full_runner(true);
        let result =
            resume_with_fallback(root, phase, Some(AgentKind::Codex), vec![], false, false);
        let _runners = crate::service::double::LaunchedRunners;
        result.expect("resume --agent codex hands off after the canary refusal");

        let between = snapshot
            .borrow_mut()
            .take()
            .expect("the hook ran after the handoff");
        assert_eq!(
            between.handoff_note,
            Some(devflow_core::state::HandoffNote::new(
                AgentKind::Claude,
                prompt::HandoffCause::CanaryRefused
            )),
            "the handoff commit writes the canary cause"
        );
        assert_eq!(
            between.fallback_agents,
            vec![AgentKind::Pi],
            "the handoff commit drops codex from the unused rotation (Q4)"
        );
        assert!(
            between.fallback_spent.is_empty(),
            "an operator's move spends no agent: {:?}",
            between.fallback_spent
        );
        assert_eq!(
            between.canary, None,
            "the handoff cleared the recorded canary"
        );
        let handoffs = events_named(root, "agent_handoff");
        assert_eq!(handoffs.len(), 1, "{handoffs:?}");
        assert_eq!(handoffs[0]["reason"], "resume --agent", "{}", handoffs[0]);
        assert_eq!(
            HandoffReason::ResumeAfterCanaryRefusal.as_wire_str(),
            "resume --agent",
            "the wire string the OPERATIONS events table pins"
        );
        assert!(
            events_named(root, "canary_cleared_by_resume").is_empty(),
            "a handoff is not a same-agent clear"
        );
        let block = prompt::handoff_block(AgentKind::Claude, prompt::HandoffCause::CanaryRefused);
        let argv = recorded_argv(root, "codex");
        assert!(
            argv.iter().any(|arg| arg.ends_with(&block)),
            "the codex prompt ends with the canary-refusal block: {argv:?}"
        );
    }

    /// Write a capture whose Layer 1 marker reads success, with exit code 0.
    fn write_success_capture(root: &Path, phase: PhaseId) {
        let stdout = devflow_core::agent_result::stdout_path(root, phase);
        std::fs::create_dir_all(stdout.parent().unwrap()).unwrap();
        std::fs::write(&stdout, format!("work done\n{SUCCESS_MARKER}\n")).unwrap();
        std::fs::write(
            devflow_core::agent_result::exit_code_path(root, phase),
            "0\n",
        )
        .unwrap();
    }

    // ---- #215: the orphan check after a Code success (D-10) ----

    const ORPHAN_PHASE: PhaseId = PhaseId::new(5490);
    const ORPHAN_PLAN: &str = "5490-01-PLAN.md";
    const ORPHAN_BRANCH: &str = "feature/phase-5490";

    /// GSD's `init.execute-phase` reply for [`ORPHAN_PHASE`] listing
    /// `incomplete` as its incomplete plans.
    fn orphan_init_reply(incomplete: &[&str]) -> String {
        serde_json::json!({
            "phase_found": true,
            "phase_dir": ".planning/phases/5490-fixture",
            "plans": [ORPHAN_PLAN],
            "summaries": [],
            "incomplete_plans": incomplete,
        })
        .to_string()
    }

    /// [`orphan_init_reply`] with `5490-01-SUMMARY.md` listed in `summaries`, so the
    /// orphan check reads that SUMMARY (written by [`write_orphan_summary`]).
    fn orphan_init_reply_listing_summary(incomplete: &[&str]) -> String {
        serde_json::json!({
            "phase_found": true,
            "phase_dir": ".planning/phases/5490-fixture",
            "plans": [ORPHAN_PLAN],
            "summaries": ["5490-01-SUMMARY.md"],
            "incomplete_plans": incomplete,
        })
        .to_string()
    }

    /// Write `5490-01-SUMMARY.md` with frontmatter `status: <status>` next to
    /// [`ORPHAN_PLAN`] in `root`'s phase dir (untracked, as [`orphan_repo`] writes the
    /// plan).
    fn write_orphan_summary(root: &Path, status: &str) {
        std::fs::write(
            crate::test_support::phase_dir_fixture(root, ORPHAN_PHASE).join("5490-01-SUMMARY.md"),
            format!("---\nstatus: {status}\n---\n"),
        )
        .unwrap();
    }

    /// A repo with [`ORPHAN_PLAN`] on disk and one commit with `subject` on
    /// [`ORPHAN_BRANCH`]. With `trunk`, `develop` is renamed to it first, so no
    /// `develop` exists.
    fn orphan_repo(trunk: Option<&str>, subject: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        if let Some(trunk) = trunk {
            let renamed = devflow_core::test_support::git_command(root)
                .args(["branch", "-m", "develop", trunk])
                .status()
                .unwrap();
            assert!(renamed.success(), "rename develop to {trunk}");
        }
        crate::test_support::commit_on_feature_branch(root, ORPHAN_PHASE, subject);
        std::fs::write(
            crate::test_support::phase_dir_fixture(root, ORPHAN_PHASE).join(ORPHAN_PLAN),
            "plan\n",
        )
        .unwrap();
        dir
    }

    /// Point the checked-out branch at a commit with no parent, as a rebase away
    /// from its base would: the commit it forked from is no ancestor of it.
    fn rebuild_the_checked_out_branch(root: &Path) {
        let rebuilt = git_out(
            root,
            &["commit-tree", "HEAD^{tree}", "-m", "feat(5490-01): x"],
        );
        git_out(root, &["reset", "-q", "--soft", &rebuilt]);
    }

    /// What a Code success left after [`advance_code_success`] ran its advance.
    struct CodeSuccessAdvance {
        dir: tempfile::TempDir,
        result: Result<Option<StageLaunch>, CliError>,
        /// How many calls the GSD stub logged.
        gsd_calls: usize,
    }

    impl CodeSuccessAdvance {
        /// The `gate_fired` events at Code.
        fn gates_at_code(&self) -> Vec<serde_json::Value> {
            events_of_kind(self.dir.path(), "gate_fired")
                .into_iter()
                .filter(|event| event["stage"] == Stage::Code.to_string())
                .collect()
        }

        /// Whether the run moved to Validate: `--until code` halts that move
        /// at its boundary, recording Validate as the halt's target.
        fn moved_to_validate(&self) -> bool {
            workflow::load_state(self.dir.path(), ORPHAN_PHASE)
                .is_ok_and(|state| state.until_halt_target == Some(Stage::Validate))
        }

        /// The one gate at Code: asserts it is a stage-failure gate and
        /// returns its context.
        fn stage_failure_context(&self) -> String {
            let gates = self.gates_at_code();
            assert_eq!(gates.len(), 1, "one gate at Code: {gates:?}");
            assert_eq!(gates[0]["gate_kind"], "stage_failure", "{gates:?}");
            gates[0]["context"]
                .as_str()
                .expect("the gate's context")
                .to_owned()
        }
    }

    /// Advance a Code success in `dir` (an [`orphan_repo`]) with
    /// `base_branch` persisted and GSD's `init.execute-phase` answering
    /// `init_reply`. An abort is pre-answered at Code, so a gate there ends the
    /// run instead of waiting, and `--until code` stops a move to Validate.
    fn advance_code_success(
        dir: tempfile::TempDir,
        base_branch: Option<&str>,
        init_reply: &str,
    ) -> CodeSuccessAdvance {
        advance_code_success_forked_from(dir, (base_branch, None), init_reply)
    }

    /// [`advance_code_success`] for a run that recorded `(base branch, fork
    /// commit)`.
    fn advance_code_success_forked_from(
        dir: tempfile::TempDir,
        (base_branch, fork_commit): (Option<&str>, Option<&str>),
        init_reply: &str,
    ) -> CodeSuccessAdvance {
        let root = dir.path();
        write_success_capture(root, ORPHAN_PHASE);
        let gsd = crate::test_support::GsdStub::answering(root, &[]);
        gsd.script_init_execute_phase(init_reply);
        let mut state = State::new(
            ORPHAN_PHASE,
            AgentKind::Claude,
            Mode::Auto,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.stop_until = Some(Stage::Code);
        state.base_branch = base_branch.map(str::to_owned);
        state.base_fork_commit = fork_commit.map(str::to_owned);
        workflow::save_state(&state).unwrap();
        preanswer_gate(
            root,
            ORPHAN_PHASE,
            Stage::Code,
            &abort_response("test cleanup"),
        );

        let result = advance_with(root, ORPHAN_PHASE, Some(Stage::Code));
        let gsd_calls = gsd.calls().len();
        CodeSuccessAdvance {
            dir,
            result,
            gsd_calls,
        }
    }

    /// #215: a Code success over a plan with executor commits that GSD still
    /// lists as incomplete opens the stage-failure gate naming the plan and
    /// the branch carrying its commits, instead of moving to Validate.
    #[test]
    fn a_code_success_with_an_orphaned_plan_opens_a_stage_failure_gate() {
        const NAME: &str = "pipeline_launch::tests::a_code_success_with_an_orphaned_plan_opens_a_stage_failure_gate";
        enter_agent_free_child!(NAME, "claude");
        let run = advance_code_success(
            orphan_repo(None, "feat(5490-01): x"),
            None,
            &orphan_init_reply(&[ORPHAN_PLAN]),
        );

        let context = run.stage_failure_context();
        assert!(
            context.contains(ORPHAN_PLAN),
            "the plan is named: {context}"
        );
        assert!(
            context.contains(ORPHAN_BRANCH),
            "the branch is named: {context}"
        );
        assert!(!run.moved_to_validate(), "the orphan moved to Validate");
        assert!(run.result.is_ok(), "{:?}", run.result.err());
    }

    /// #215 control, #526 item 5: the same commit with every plan summarized moves to
    /// Validate with no gate. GSD lists no incomplete plan and lists the plan's SUMMARY
    /// (`status: complete`) in `summaries`, so the orphan check reads a real SUMMARY;
    /// [`a_code_success_whose_only_summary_is_blocked_opens_the_orphan_gate`] proves
    /// that read runs.
    #[test]
    fn a_code_success_whose_plans_are_summarized_moves_to_validate() {
        const NAME: &str =
            "pipeline_launch::tests::a_code_success_whose_plans_are_summarized_moves_to_validate";
        enter_agent_free_child!(NAME, "claude");
        let repo = orphan_repo(None, "feat(5490-01): x");
        write_orphan_summary(repo.path(), "complete");
        let run = advance_code_success(repo, None, &orphan_init_reply_listing_summary(&[]));

        assert!(run.gates_at_code().is_empty(), "{:?}", run.gates_at_code());
        assert!(run.moved_to_validate(), "the run did not move to Validate");
        assert!(run.result.is_ok(), "{:?}", run.result.err());
    }

    /// #526 item 5: the control's pair. The same reply with the plan's only SUMMARY
    /// `status: blocked` opens the orphan gate naming the plan; were the SUMMARY not
    /// read, this run would move to Validate as the control does.
    #[test]
    fn a_code_success_whose_only_summary_is_blocked_opens_the_orphan_gate() {
        const NAME: &str = "pipeline_launch::tests::a_code_success_whose_only_summary_is_blocked_opens_the_orphan_gate";
        enter_agent_free_child!(NAME, "claude");
        let repo = orphan_repo(None, "feat(5490-01): x");
        write_orphan_summary(repo.path(), "blocked");
        let run = advance_code_success(repo, None, &orphan_init_reply_listing_summary(&[]));

        assert!(!run.gates_at_code().is_empty(), "no gate at Code");
        let context = run.stage_failure_context();
        assert!(
            context.contains(ORPHAN_PLAN),
            "the plan is named: {context}"
        );
        assert!(
            !run.moved_to_validate(),
            "the blocked plan moved to Validate"
        );
    }

    /// #215 (CR-02): the orphan check reads commits against the run's persisted
    /// base, not ambient configuration. A run on base `trunk` in a repo with no
    /// `develop` names its orphaned plan, and its git read does not fail.
    #[test]
    fn the_orphan_check_reads_commits_against_the_runs_persisted_base() {
        const NAME: &str = "pipeline_launch::tests::the_orphan_check_reads_commits_against_the_runs_persisted_base";
        enter_agent_free_child!(NAME, "claude");
        let run = advance_code_success(
            orphan_repo(Some("trunk"), "feat(5490-01): x"),
            Some("trunk"),
            &orphan_init_reply(&[ORPHAN_PLAN]),
        );

        let context = run.stage_failure_context();
        assert!(
            context.contains(ORPHAN_PLAN),
            "the plan is named: {context}"
        );
        assert!(
            !context.contains("commit refs"),
            "the git read failed against the persisted base: {context}"
        );
    }

    /// D-13.4: with the run's base deleted, the orphan check reads commits from
    /// the recorded fork commit, so an orphaned plan is still found, and stderr
    /// says that the base is gone.
    #[test]
    fn the_orphan_check_uses_the_fork_commit_when_the_base_is_gone() {
        const NAME: &str =
            "pipeline_launch::tests::the_orphan_check_uses_the_fork_commit_when_the_base_is_gone";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("claude");
            let output = crate::test_support::run_hermetic_test_in_child(
                NAME,
                path_dir.path(),
                &[("RUST_TEST_NOCAPTURE", std::ffi::OsStr::new("1"))],
            );
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(
                stderr
                    .matches("note: the base branch `trunk` no longer exists")
                    .count(),
                1,
                "{stderr}"
            );
            return;
        }
        let repo = orphan_repo(Some("trunk"), "feat(5490-01): x");
        let fork = git_out(repo.path(), &["rev-parse", "refs/heads/trunk"]);
        git_out(repo.path(), &["branch", "-D", "trunk"]);
        let run = advance_code_success_forked_from(
            repo,
            (Some("trunk"), Some(&fork)),
            &orphan_init_reply(&[ORPHAN_PLAN]),
        );

        let context = run.stage_failure_context();
        assert!(
            context.contains(ORPHAN_PLAN) && context.contains(ORPHAN_BRANCH),
            "the plan and the branch are named: {context}"
        );
        assert!(
            !context.contains("commit refs"),
            "the git read failed without the base: {context}"
        );
    }

    /// D-13.4: with the base deleted and the phase branch rebuilt elsewhere, the
    /// orphan check cannot tell the phase's commits apart. It opens its gate with
    /// the read it could not do, the base and the fork commit, and never reads as
    /// "nothing orphaned".
    #[test]
    fn the_orphan_check_opens_its_gate_after_a_rebase_with_a_deleted_base() {
        const NAME: &str = "pipeline_launch::tests::the_orphan_check_opens_its_gate_after_a_rebase_with_a_deleted_base";
        enter_agent_free_child!(NAME, "claude");
        let repo = orphan_repo(Some("trunk"), "feat(5490-01): x");
        let root = repo.path();
        let fork = git_out(root, &["rev-parse", "refs/heads/trunk"]);
        git_out(root, &["branch", "-D", "trunk"]);
        rebuild_the_checked_out_branch(root);
        let run = advance_code_success_forked_from(
            repo,
            (Some("trunk"), Some(&fork)),
            &orphan_init_reply(&[ORPHAN_PLAN]),
        );

        let context = run.stage_failure_context();
        assert!(
            context.contains("the orphan check could not read `git commit refs against trunk`"),
            "the read is named: {context}"
        );
        assert!(
            context.contains("the base branch `trunk` no longer exists") && context.contains(&fork),
            "the base and the fork commit are named: {context}"
        );
        assert!(!run.moved_to_validate(), "the stop moved to Validate");
    }

    /// D-14 (#207): a tag named like the run's base, here on the phase's last commit,
    /// does not hide the phase's commits from the orphan check. Control: git itself
    /// finds no commit after the bare name.
    #[test]
    fn the_orphan_check_ignores_a_tag_named_like_the_base() {
        const NAME: &str =
            "pipeline_launch::tests::the_orphan_check_ignores_a_tag_named_like_the_base";
        enter_agent_free_child!(NAME, "claude");
        let repo = orphan_repo(Some("trunk"), "feat(5490-01): x");
        let root = repo.path();
        git_out(root, &["update-ref", "refs/tags/trunk", "HEAD"]);
        assert_eq!(
            git_out(root, &["rev-list", "--count", "trunk..HEAD"]),
            "0",
            "control: the bare name is the tag"
        );
        let run = advance_code_success(repo, Some("trunk"), &orphan_init_reply(&[ORPHAN_PLAN]));

        assert!(
            !run.moved_to_validate(),
            "the orphaned plan was hidden by the tag"
        );
        let context = run.stage_failure_context();
        assert!(
            context.contains(ORPHAN_PLAN),
            "the plan is named: {context}"
        );
    }

    /// #215 control: a plan GSD lists as incomplete with no plan-scoped commit
    /// was not started, so the Code success moves to Validate and GSD is never
    /// asked (its `{}` reply would fail the read).
    #[test]
    fn a_code_success_with_an_unstarted_plan_moves_to_validate() {
        const NAME: &str =
            "pipeline_launch::tests::a_code_success_with_an_unstarted_plan_moves_to_validate";
        enter_agent_free_child!(NAME, "claude");
        let run = advance_code_success(orphan_repo(None, "wip"), None, "{}");

        assert!(run.gates_at_code().is_empty(), "{:?}", run.gates_at_code());
        assert!(run.moved_to_validate(), "the run did not move to Validate");
        assert_eq!(run.gsd_calls, 0, "GSD was asked with no plan commits");
    }

    /// #215: a failed read after a Code success opens the stage-failure gate
    /// naming the read, never "nothing orphaned". Rows: GSD's plan read
    /// answering `{}`; and git's read in a repo with no `develop` and no
    /// persisted base, so the base resolves to a missing ref (the control for
    /// the persisted-base test).
    #[test]
    fn a_code_success_whose_plan_read_fails_opens_a_stage_failure_gate_naming_it() {
        const NAME: &str = "pipeline_launch::tests::a_code_success_whose_plan_read_fails_opens_a_stage_failure_gate_naming_it";
        enter_agent_free_child!(NAME, "claude");
        let gsd_row = advance_code_success(orphan_repo(None, "feat(5490-01): x"), None, "{}");
        let context = gsd_row.stage_failure_context();
        assert!(
            context.contains("init.execute-phase"),
            "the GSD read is named: {context}"
        );
        assert!(
            !gsd_row.moved_to_validate(),
            "a failed GSD read moved to Validate"
        );

        let git_row = advance_code_success(
            orphan_repo(Some("trunk"), "feat(5490-01): x"),
            None,
            &orphan_init_reply(&[ORPHAN_PLAN]),
        );
        let context = git_row.stage_failure_context();
        assert!(
            context.contains("commit refs"),
            "the git read is named: {context}"
        );
        assert!(
            !git_row.moved_to_validate(),
            "a failed git read moved to Validate"
        );
    }

    /// 999.138 residual (A6): `advance_with` refuses a stopped state with an
    /// `advance_failed {reason: "stopped"}` event and an error naming
    /// `devflow resume`. Control: the same state with `stopped: false`
    /// advances (here to its `--until plan` stop, so nothing launches).
    #[test]
    fn advance_refuses_a_stopped_state() {
        for stopped in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            // A Plan success advances only in a repository (#305).
            repo_with_head(root);
            let phase = PhaseId::new(1307);
            let mut state = State::new(
                phase,
                AgentKind::Claude,
                Mode::Supervise,
                root.to_path_buf(),
            );
            state.stop_until = Some(Stage::Plan);
            state.stopped = stopped;
            workflow::save_state(&state).unwrap();
            write_success_capture(root, phase);

            let result = advance_with(root, phase, Some(Stage::Plan));
            let failed = events_named(root, "advance_failed");
            if stopped {
                let err = result.expect_err("a stopped state must not advance");
                assert!(
                    err.to_string().contains("devflow resume --phase 1307"),
                    "the error names the repair: {err}"
                );
                assert_eq!(failed.len(), 1, "{failed:?}");
                assert_eq!(failed[0]["reason"], "stopped", "{}", failed[0]);
                assert!(
                    events_named(root, "advance_evaluated").is_empty(),
                    "a refused advance evaluates nothing"
                );
            } else {
                result.expect("control: an unstopped state advances");
                assert!(failed.is_empty(), "control: {failed:?}");
                assert_eq!(events_named(root, "advance_evaluated").len(), 1);
                let finished = events_named(root, "workflow_finished");
                assert_eq!(finished.len(), 1, "control reaches its --until stop");
            }
        }
    }

    /// #305: a Plan success over a plan file git reports untracked opens the
    /// stage-failure gate at Plan naming that file, instead of advancing.
    /// Control: the same success over the committed plan reaches its
    /// `--until plan` stop with no gate.
    #[test]
    fn a_plan_success_over_an_uncommitted_plan_opens_the_plan_failure_gate() {
        for committed in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let phase = PhaseId::new(3059);
            repo_with_head(root);
            let plan = format!("{p}-01-PLAN.md", p = phase.padded());
            std::fs::write(
                crate::test_support::phase_dir_fixture(root, phase).join(&plan),
                "plan\n",
            )
            .unwrap();
            if committed {
                let git = |args: &[&str]| {
                    let ok = devflow_core::test_support::git_command(root)
                        .args(args)
                        .output()
                        .unwrap()
                        .status
                        .success();
                    assert!(ok, "git {args:?} failed");
                };
                git(&["add", ".planning"]);
                git(&["commit", "-q", "-m", "plan"]);
            }
            let mut state = State::new(
                phase,
                AgentKind::Claude,
                Mode::Supervise,
                root.to_path_buf(),
            );
            state.stop_until = Some(Stage::Plan);
            workflow::save_state(&state).unwrap();
            write_success_capture(root, phase);
            preanswer_gate(root, phase, Stage::Plan, &abort_response("test cleanup"));

            advance_with(root, phase, Some(Stage::Plan)).expect("the advance returns");
            let gates = events_named(root, "gate_fired");
            if committed {
                assert!(gates.is_empty(), "control: {gates:?}");
                assert_eq!(
                    events_named(root, "workflow_finished").len(),
                    1,
                    "control reaches its --until stop"
                );
            } else {
                assert_eq!(gates.len(), 1, "{gates:?}");
                assert_eq!(gates[0]["stage"], "plan", "{}", gates[0]);
                assert_eq!(gates[0]["gate_kind"], "stage_failure", "{}", gates[0]);
                let context = gates[0]["context"].as_str().expect("the gate's context");
                assert!(context.contains("not committed"), "{context}");
                assert!(context.contains(&plan), "{context}");
            }
        }
    }

    /// D-10, review concern 5: an advance over a state carrying a question's
    /// abort request aborts the run before it routes the stage outcome, and the
    /// abort consumes the request: the state file is gone, so no later `start`
    /// or `resume` reads it, and exactly one `workflow_aborted` is recorded.
    /// Control: the same state with no request routes its outcome (here to its
    /// `--until plan` stop) and records no abort.
    #[test]
    fn the_abort_request_is_consumed_by_the_abort() {
        for requested in [Some("stop"), None] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            // A Plan success advances only in a repository (#305).
            repo_with_head(root);
            let phase = PhaseId::new(1308);
            let mut state = State::new(
                phase,
                AgentKind::Claude,
                Mode::Supervise,
                root.to_path_buf(),
            );
            state.stop_until = Some(Stage::Plan);
            state.abort_requested = requested.map(str::to_string);
            workflow::save_state(&state).unwrap();
            assert_eq!(
                workflow::load_state(root, phase).unwrap().abort_requested,
                state.abort_requested,
                "precondition: the saved state carries the request"
            );
            write_success_capture(root, phase);

            let launch = advance_with(root, phase, Some(Stage::Plan)).expect("the advance");
            assert!(launch.is_none(), "no further stage is launched");
            let aborted = events_named(root, "workflow_aborted");
            if requested.is_some() {
                assert_eq!(aborted.len(), 1, "exactly one abort event: {aborted:?}");
                assert_eq!(aborted[0]["reason"], "stop", "{}", aborted[0]);
                assert!(
                    events_named(root, "advance_evaluated").is_empty(),
                    "an aborted advance routes no stage outcome"
                );
                assert!(
                    matches!(
                        workflow::load_state(root, phase),
                        Err(workflow::WorkflowError::MissingState(_))
                    ),
                    "the abort consumes the request with the state"
                );
            } else {
                assert!(aborted.is_empty(), "control: no abort: {aborted:?}");
                assert_eq!(events_named(root, "advance_evaluated").len(), 1);
                assert_eq!(
                    events_named(root, "workflow_finished").len(),
                    1,
                    "control reaches its --until stop"
                );
            }
        }
    }

    /// A Codex Supervise run at `stage`, prepared, not stopped and with no gate pending,
    /// saved with its runner lock claimed in this process so it reads live.
    fn save_live_supervise_run(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
    ) -> devflow_core::liveness::Hold {
        save_live_run(root, phase, stage, Mode::Supervise)
    }

    /// [`save_live_supervise_run`] in `mode`.
    fn save_live_run(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
        mode: Mode,
    ) -> devflow_core::liveness::Hold {
        let mut state = State::new(phase, AgentKind::Codex, mode, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = stage;
        workflow::save_state(&state).unwrap();
        devflow_core::liveness::claim_runner_lock(root, phase).expect("hold the runner lock")
    }

    /// Position of the first event named `name` in the run's event log.
    fn event_position(root: &Path, name: &str) -> Option<usize> {
        std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .position(|event| event["event"].as_str() == Some(name))
    }

    /// The Plan stage end through `advance_with` on a live Supervise run at Plan, after a
    /// pause when `pause`, with a question open at Plan when `question` that the
    /// operator answers before the stage ends. Returns whether `advance_with` returned
    /// `Ok(None)`, and the launches it made.
    fn plan_stage_end(
        root: &Path,
        phase: PhaseId,
        question: bool,
        pause: bool,
    ) -> (bool, Vec<(Stage, AgentKind)>) {
        // A Plan success advances only in a repository (#305).
        repo_with_head(root);
        let _runner = save_live_supervise_run(root, phase, Stage::Plan);
        let opened = question.then(|| {
            let spec = devflow_core::question::QuestionSpec::from_arguments(&serde_json::json!({
                "question": "Pick a budget",
                "options": [
                    { "id": "budget-30", "label": "30 s" },
                    { "id": "budget-120", "label": "120 s" },
                ],
                "kind": "decision",
            }))
            .unwrap();
            let (opened, registration) =
                Gates::open_question_registered(root, phase, Stage::Plan, &spec).unwrap();
            let bytes = std::fs::read(Gates::gate_path(root, phase, Stage::Plan)).unwrap();
            (opened.gate_id, registration, bytes)
        });
        if pause {
            let line = crate::commands::pause_report(root, phase).expect("the pause is accepted");
            assert_eq!(line.contains("stays open"), question, "{line}");
        }
        if let Some((gate_id, registration, bytes)) = opened {
            assert_eq!(
                std::fs::read(Gates::gate_path(root, phase, Stage::Plan)).unwrap(),
                bytes,
                "the pause rewrote the question gate"
            );
            assert!(
                gate_answer_files(root, phase, Stage::Plan).is_empty(),
                "the question was answered before the operator answered it"
            );
            let choice = devflow_core::question::QuestionChoice::Option {
                option_id: "budget-120".into(),
            };
            crate::commands::gate_answer_report(
                root,
                phase,
                Some(Stage::Plan),
                gate_id.as_str(),
                &choice,
            )
            .expect("the operator answers the question");
            assert_eq!(
                Gates::read_question_choice(root, phase, Stage::Plan, &gate_id).unwrap(),
                Some(choice),
                "the recorded answer is not the operator's"
            );
            registration.finish();
            Gates::close_if_current(root, phase, Stage::Plan, &gate_id).unwrap();
        }
        write_success_capture(root, phase);
        LAUNCH_PROBE.set(Some(Vec::new()));
        let result = advance_with(root, phase, Some(Stage::Plan));
        let probe = LAUNCH_PROBE.take().expect("the probe was set");
        (matches!(result, Ok(None)), probe)
    }

    /// Assert the run under `root` halted at the Plan boundary on its pause.
    fn assert_paused_after_plan(
        root: &Path,
        phase: PhaseId,
        halted: bool,
        probe: &[(Stage, AgentKind)],
    ) {
        assert!(
            halted && probe.is_empty(),
            "the paused stage end launched {probe:?}"
        );
        let state = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            (
                state.stopped,
                state.stop_reason.as_deref(),
                state.until_halt_target,
                state.stage,
                state.pause_requested,
            ),
            (
                true,
                Some("paused after plan completed (devflow pause)"),
                Some(Stage::Code),
                Stage::Plan,
                false,
            ),
            "the paused run's state"
        );
        let finished = events_named(root, "workflow_finished");
        assert!(
            finished.iter().any(|event| event["reason"] == "paused"),
            "no paused workflow_finished: {finished:?}"
        );
        assert!(
            event_position(root, "pause_requested") < event_position(root, "workflow_finished"),
            "pause_requested does not precede workflow_finished"
        );
    }

    /// D-06, criterion 2: a pause during an open question leaves it open and unanswered;
    /// the operator answers it, the stage ends through `advance_with`, and the run halts
    /// at that stage's boundary with the operator's answer recorded.
    #[test]
    fn a_pause_during_an_open_question_halts_once_the_answered_stage_ends() {
        const NAME: &str = "pipeline_launch::tests::a_pause_during_an_open_question_halts_once_the_answered_stage_ends";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5444);
        let (halted, probe) = plan_stage_end(dir.path(), phase, true, true);
        assert_paused_after_plan(dir.path(), phase, halted, &probe);
        let answered = events_named(dir.path(), "gate_response_written");
        assert!(
            answered.len() == 1 && answered[0]["option_id"] == "budget-120",
            "the operator's answer is not what was recorded: {answered:?}"
        );
    }

    /// Criterion 2 pair: the same stage end with no question halts the same way.
    #[test]
    fn a_pause_with_no_question_halts_at_the_same_stage_end() {
        const NAME: &str =
            "pipeline_launch::tests::a_pause_with_no_question_halts_at_the_same_stage_end";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5445);
        let (halted, probe) = plan_stage_end(dir.path(), phase, false, true);
        assert_paused_after_plan(dir.path(), phase, halted, &probe);
    }

    /// Control: the same stage end with no pause launches Code. The git-only PATH makes
    /// that launch fail at its agent-binary check, so the probe and the state are read,
    /// not `advance_with`'s result.
    #[test]
    fn without_a_pause_the_stage_end_launches_the_next_stage() {
        const NAME: &str =
            "pipeline_launch::tests::without_a_pause_the_stage_end_launches_the_next_stage";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5446);
        let (_, probe) = plan_stage_end(dir.path(), phase, false, false);
        assert_eq!(probe, vec![(Stage::Code, AgentKind::Codex)], "the launches");
        let state = workflow::load_state(dir.path(), phase).unwrap();
        assert_eq!(
            (state.stage, state.stopped),
            (Stage::Code, false),
            "{state:?}"
        );
    }

    /// A Validate gate answered "reject with a quick fix" on a live Auto run whose answer
    /// was already claimed (`gate_pending` false), dispatched after a pause when `pause`.
    /// Auto mode, because a pause in a supervise-mode Validate is refused (WR-01); auto
    /// mode gates Validate at the failure-streak ceiling, so the answered gate is real.
    /// Returns whether the dispatch returned `Ok(None)`, and its launches.
    fn gate_answer_after(
        root: &Path,
        phase: PhaseId,
        pause: bool,
    ) -> (bool, Vec<(Stage, AgentKind)>) {
        let _runner = save_live_run(root, phase, Stage::Validate, Mode::Auto);
        let mut copy = workflow::load_state(root, phase).unwrap();
        if pause {
            let line = crate::commands::pause_report(root, phase).expect("the pause is accepted");
            assert!(
                line.contains("will stop after validate completes"),
                "{line}"
            );
        }
        LAUNCH_PROBE.set(Some(Vec::new()));
        let result = crate::pipeline_outcomes::dispatch_answer(
            root,
            &mut copy,
            Stage::Validate,
            crate::pipeline_outcomes::Answer::Reject(
                crate::pipeline_outcomes::RejectRoute::Verification {
                    step: crate::pipeline_outcomes::Step::Quick("fix the gap".into()),
                    kind: Some(devflow_core::gates::GateKind::GapsFound),
                },
            ),
            false,
        );
        let probe = LAUNCH_PROBE.take().expect("the probe was set");
        (matches!(result, Ok(None)), probe)
    }

    /// Operator decision 2026-11-30: a pause committed after a gate answer's claim halts
    /// the run before the answered fix launches, keeping the fix and its note for resume.
    #[test]
    fn a_pause_after_a_gate_answer_halts_before_the_answered_fix_launches() {
        const NAME: &str = "pipeline_launch::tests::a_pause_after_a_gate_answer_halts_before_the_answered_fix_launches";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5447);
        let (halted, probe) = gate_answer_after(dir.path(), phase, true);
        assert!(
            halted && probe.is_empty(),
            "the paused answer launched {probe:?}"
        );
        let state = workflow::load_state(dir.path(), phase).unwrap();
        assert_eq!(
            (
                state.stage,
                state.code_fix,
                state.code_fix_note.as_deref(),
                state.stopped,
                state.stop_reason.as_deref(),
                state.until_halt_target,
                state.pause_requested,
            ),
            (
                Stage::Code,
                Some(prompt::FixType::Quick),
                Some("fix the gap"),
                true,
                Some("paused after validate completed (devflow pause)"),
                Some(Stage::Code),
                false,
            ),
            "the paused run's state"
        );
    }

    /// Control: the same answer with no pause launches its fix (Code) once.
    #[test]
    fn without_a_pause_a_gate_answer_launches_its_fix() {
        const NAME: &str = "pipeline_launch::tests::without_a_pause_a_gate_answer_launches_its_fix";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5448);
        let (_, probe) = gate_answer_after(dir.path(), phase, false);
        assert_eq!(probe, vec![(Stage::Code, AgentKind::Codex)], "the launches");
        assert!(
            !workflow::load_state(dir.path(), phase).unwrap().stopped,
            "the unpaused answer stopped the run"
        );
    }

    /// A gate at `stage` answered with `answer`, whose route relaunches `stage`, on a
    /// live Supervise run whose answer was already claimed (`gate_pending` false),
    /// dispatched after a pause when `pause`. `gap_closure_pass` marks the run as in
    /// a gap-closure pass first. Returns whether the dispatch returned `Ok(None)`, and
    /// its launches.
    fn relaunch_answer_after(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
        answer: crate::pipeline_outcomes::Answer,
        gap_closure_pass: bool,
        pause: bool,
    ) -> (bool, Vec<(Stage, AgentKind)>) {
        let _runner = save_live_supervise_run(root, phase, stage);
        if gap_closure_pass {
            let mut state = workflow::load_state(root, phase).unwrap();
            state.gap_closure_pass = true;
            workflow::save_state(&state).unwrap();
        }
        let mut copy = workflow::load_state(root, phase).unwrap();
        if pause {
            let line = crate::commands::pause_report(root, phase).expect("the pause is accepted");
            assert!(
                line.contains(&format!("will stop after {stage} completes")),
                "{line}"
            );
        }
        LAUNCH_PROBE.set(Some(Vec::new()));
        let result =
            crate::pipeline_outcomes::dispatch_answer(root, &mut copy, stage, answer, false);
        let probe = LAUNCH_PROBE.take().expect("the probe was set");
        (matches!(result, Ok(None)), probe)
    }

    /// A reject with a note at a status-less gate: relaunch the stage with the note.
    fn reject_with_note(note: &str) -> crate::pipeline_outcomes::Answer {
        crate::pipeline_outcomes::Answer::Reject(crate::pipeline_outcomes::RejectRoute::StatusLess(
            crate::pipeline_outcomes::StatusLessStep::RelaunchWithNote(note.into()),
        ))
    }

    /// A reject at a gaps Plan gate: run the gaps Plan pass again.
    fn gap_loop_reject() -> crate::pipeline_outcomes::Answer {
        crate::pipeline_outcomes::Answer::Reject(
            crate::pipeline_outcomes::RejectRoute::Verification {
                step: crate::pipeline_outcomes::Step::GapLoop,
                kind: Some(devflow_core::gates::GateKind::NoGapClosurePlan),
            },
        )
    }

    /// Assert the run at `root` was halted by the pause at `stage`, before a relaunch,
    /// with no halt target and a `workflow_finished` event with reason `paused`.
    fn assert_paused_before_relaunch(root: &Path, phase: PhaseId, stage: Stage) -> State {
        let state = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            (
                state.stage,
                state.stopped,
                state.stop_reason.as_deref(),
                state.until_halt_target,
                state.pause_requested,
            ),
            (
                stage,
                true,
                Some(crate::pipeline_gate::pause_halt_reason(stage).as_str()),
                None,
                false,
            ),
            "the paused run's state"
        );
        let finished = events_named(root, "workflow_finished");
        assert!(
            finished.iter().any(|event| event["reason"] == "paused"),
            "no workflow_finished {{reason: paused}}: {finished:?}"
        );
        state
    }

    /// WR-02 (operator decision, option b): a pause committed after a reject with a note
    /// stops the run before the stage relaunches, keeping the note for resume.
    #[test]
    fn a_pause_after_a_reject_with_a_note_halts_before_the_relaunch() {
        const NAME: &str =
            "pipeline_launch::tests::a_pause_after_a_reject_with_a_note_halts_before_the_relaunch";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5471);
        let (halted, probe) = relaunch_answer_after(
            dir.path(),
            phase,
            Stage::Code,
            reject_with_note("try the other approach"),
            false,
            true,
        );
        assert!(
            halted && probe.is_empty(),
            "the paused answer launched {probe:?}"
        );
        let state = assert_paused_before_relaunch(dir.path(), phase, Stage::Code);
        assert_eq!(
            state.relaunch_note.as_deref(),
            Some("try the other approach")
        );
    }

    /// WR-02: a pause committed after a retry answer stops the run before the retry.
    #[test]
    fn a_pause_after_a_retry_answer_halts_before_the_relaunch() {
        const NAME: &str =
            "pipeline_launch::tests::a_pause_after_a_retry_answer_halts_before_the_relaunch";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5472);
        let retry = crate::pipeline_outcomes::Answer::Approve(
            crate::pipeline_outcomes::ApproveRoute::StatusLess(
                crate::pipeline_outcomes::StatusLessStep::RetryStage,
            ),
        );
        let (halted, probe) =
            relaunch_answer_after(dir.path(), phase, Stage::Code, retry, false, true);
        assert!(
            halted && probe.is_empty(),
            "the paused answer launched {probe:?}"
        );
        assert_paused_before_relaunch(dir.path(), phase, Stage::Code);
    }

    /// WR-02: at a gaps Plan gate, a pause committed after a reject (run the gaps Plan
    /// pass again) stops the run before that relaunch, keeping the gap-closure marker.
    #[test]
    fn a_pause_after_a_gap_loop_answer_at_a_gaps_plan_gate_halts_before_the_relaunch() {
        const NAME: &str = "pipeline_launch::tests::a_pause_after_a_gap_loop_answer_at_a_gaps_plan_gate_halts_before_the_relaunch";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5473);
        let (halted, probe) = relaunch_answer_after(
            dir.path(),
            phase,
            Stage::Plan,
            gap_loop_reject(),
            true,
            true,
        );
        assert!(
            halted && probe.is_empty(),
            "the paused answer launched {probe:?}"
        );
        let state = assert_paused_before_relaunch(dir.path(), phase, Stage::Plan);
        assert!(
            state.gap_closure_pass,
            "the halt dropped the gap-closure marker"
        );
    }

    /// WR-02 control: the same reject with a note and no pause relaunches the stage once.
    #[test]
    fn without_a_pause_a_reject_with_a_note_relaunches_the_stage() {
        const NAME: &str =
            "pipeline_launch::tests::without_a_pause_a_reject_with_a_note_relaunches_the_stage";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5474);
        let (_, probe) = relaunch_answer_after(
            dir.path(),
            phase,
            Stage::Code,
            reject_with_note("try the other approach"),
            false,
            false,
        );
        assert_eq!(probe, vec![(Stage::Code, AgentKind::Codex)], "the launches");
        assert!(
            !workflow::load_state(dir.path(), phase).unwrap().stopped,
            "the unpaused answer stopped the run"
        );
    }

    /// WR-02 control: the same gaps Plan reject with no pause relaunches Plan once.
    #[test]
    fn without_a_pause_a_gap_loop_answer_relaunches_the_gaps_plan() {
        const NAME: &str =
            "pipeline_launch::tests::without_a_pause_a_gap_loop_answer_relaunches_the_gaps_plan";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_git_only_path_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5475);
        let (_, probe) = relaunch_answer_after(
            dir.path(),
            phase,
            Stage::Plan,
            gap_loop_reject(),
            true,
            false,
        );
        assert_eq!(probe, vec![(Stage::Plan, AgentKind::Codex)], "the launches");
        assert!(
            !workflow::load_state(dir.path(), phase).unwrap().stopped,
            "the unpaused answer stopped the run"
        );
    }

    /// WR-02, run-notes decision 7: a run paused before a reject's relaunch keeps the
    /// stage and the note with no halt target, so its resume relaunches that stage once
    /// with the note and records no transition.
    #[test]
    fn resume_after_a_relaunch_pause_relaunches_the_stage_with_its_note() {
        const NAME: &str = "pipeline_launch::tests::resume_after_a_relaunch_pause_relaunches_the_stage_with_its_note";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("codex");
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5476);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.relaunch_note = Some("try the other approach".to_string());
        state.stopped = true;
        state.stop_reason = Some(crate::pipeline_gate::pause_halt_reason(Stage::Code));
        state.until_halt_target = None;
        workflow::save_state(&state).unwrap();
        let runner_lock = devflow_core::liveness::claim_runner_lock(root, phase).unwrap();
        let holder = devflow_core::liveness::claim_phase_holder(root, phase).unwrap();
        drop(runner_lock);
        drop(holder);

        let result = resume(root, phase, None);
        let _runners = crate::service::double::LaunchedRunners;
        result.unwrap();

        let (launched, probe) = first_step_after_resume(root, phase);
        assert_eq!(
            probe,
            vec![(Stage::Code, AgentKind::Codex)],
            "resume after the relaunch pause launched {probe:?}, not Code"
        );
        assert_eq!(
            launched.relaunch_note.as_deref(),
            Some("try the other approach")
        );
        let transitions = events_named(root, "transition");
        assert!(
            transitions.is_empty(),
            "the relaunch resume recorded a transition: {transitions:?}"
        );
    }

    /// A question a test opens at `stage`, with its registration dropped unfinished
    /// as a SIGKILLed server leaves it: the spec and the gate id.
    fn open_abandoned_question(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
    ) -> (devflow_core::question::QuestionSpec, GateId) {
        let (spec, gate_id, registration) = open_held_question(root, phase, stage);
        drop(registration);
        (spec, gate_id)
    }

    /// A question a test opens at `stage` with its waiter registration held.
    fn open_held_question(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
    ) -> (
        devflow_core::question::QuestionSpec,
        GateId,
        devflow_core::gates::WaiterRegistration,
    ) {
        let spec = devflow_core::question::QuestionSpec::from_arguments(&serde_json::json!({
            "question": "Pick a budget",
            "options": [{ "id": "a", "label": "A" }, { "id": "b", "label": "B" }],
            "kind": "decision",
        }))
        .unwrap();
        let (opened, registration) =
            Gates::open_question_registered(root, phase, stage, &spec).unwrap();
        (spec, opened.gate_id, registration)
    }

    /// C1 backstop: after its agent exits, a question gate left at the stage (its
    /// waiter gone) is removed and records `question_closed{agent_exited}` with
    /// the spec's question id. Control: a stage-failure gate at the stage is left
    /// in place and records no question event.
    #[test]
    fn an_agent_exit_closes_its_stage_question_gate() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(1309);
        let (spec, gate_id) = open_abandoned_question(root, phase, Stage::Code);

        close_question_gate(root, phase, Stage::Code);

        assert!(
            !Gates::gate_path(root, phase, Stage::Code).exists(),
            "the question gate is still present"
        );
        let closed = events_named(root, "question_closed");
        assert_eq!(closed.len(), 1, "one question_closed: {closed:?}");
        assert_eq!(closed[0]["reason"], "agent_exited", "{}", closed[0]);
        assert_eq!(closed[0]["question_id"], spec.question_id, "{}", closed[0]);
        assert_eq!(closed[0]["gate_id"], gate_id.as_str(), "{}", closed[0]);
        assert_eq!(closed[0]["stage"], "code", "{}", closed[0]);
        assert!(closed[0]["closed_by"].is_null(), "{}", closed[0]);

        let control = tempfile::tempdir().unwrap();
        let control_root = control.path();
        Gates::open_gate(
            control_root,
            phase,
            Stage::Code,
            devflow_core::gates::GateKind::StageFailure,
            "a failure",
        )
        .unwrap();
        close_question_gate(control_root, phase, Stage::Code);
        assert!(
            Gates::gate_path(control_root, phase, Stage::Code).exists(),
            "control: the stage-failure gate was removed"
        );
        assert!(
            events_named(control_root, "question_closed").is_empty(),
            "control: a stage-failure gate was given a question event"
        );
    }

    /// Review concern 4: an abort the operator published to a question just before
    /// its server died still ends the run. The advance records
    /// `question_closed{aborted_by_operator}` with the answer's responder, aborts with
    /// the abort's note (one `workflow_aborted`, no state left), removes the gate and
    /// launches nothing. Control: the same shape with no answer records
    /// `agent_exited` and no abort, and routes its outcome to its `--until` stop.
    #[test]
    fn an_abort_published_before_the_server_died_still_ends_the_run() {
        for answered in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            // A Plan success advances only in a repository (#305).
            repo_with_head(root);
            let phase = PhaseId::new(1310);
            let mut state = State::new(
                phase,
                AgentKind::Claude,
                Mode::Supervise,
                root.to_path_buf(),
            );
            state.stop_until = Some(Stage::Plan);
            workflow::save_state(&state).unwrap();
            write_success_capture(root, phase);
            let (_spec, gate_id, registration) = open_held_question(root, phase, Stage::Plan);
            if answered {
                Gates::answer(
                    root,
                    phase,
                    Stage::Plan,
                    &gate_id,
                    &devflow_core::gates::GateResponse {
                        approved: false,
                        abort: true,
                        note: Some("stop".into()),
                        responded_by: Some("operator".into()),
                    },
                )
                .unwrap();
            }
            drop(registration);

            let launch = advance_with(root, phase, Some(Stage::Plan)).expect("the advance");

            assert!(launch.is_none(), "no further stage is launched");
            assert!(
                !Gates::gate_path(root, phase, Stage::Plan).exists(),
                "the question gate is still present"
            );
            let closed = events_named(root, "question_closed");
            assert_eq!(closed.len(), 1, "one question_closed: {closed:?}");
            assert_eq!(closed[0]["gate_id"], gate_id.as_str(), "{}", closed[0]);
            let aborted = events_named(root, "workflow_aborted");
            if answered {
                assert_eq!(closed[0]["reason"], "aborted_by_operator", "{}", closed[0]);
                assert_eq!(closed[0]["closed_by"], "operator", "{}", closed[0]);
                assert_eq!(
                    aborted.len(),
                    1,
                    "the published abort did not end the run: {aborted:?}"
                );
                assert_eq!(aborted[0]["reason"], "stop", "{}", aborted[0]);
                assert!(
                    matches!(
                        workflow::load_state(root, phase),
                        Err(workflow::WorkflowError::MissingState(_))
                    ),
                    "the abort consumes the request with the state"
                );
            } else {
                assert_eq!(closed[0]["reason"], "agent_exited", "{}", closed[0]);
                assert!(aborted.is_empty(), "control: no abort: {aborted:?}");
                assert_eq!(
                    events_named(root, "workflow_finished").len(),
                    1,
                    "control reaches its --until stop"
                );
            }
        }
    }

    /// `resume` closing a leftover question gate records
    /// `question_closed{closed_on_resume}` for it; a non-question gate it closes as
    /// before, with no question event.
    #[test]
    fn resume_records_question_closed_for_a_leftover_question_gate() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(1311);
        let (spec, gate_id) = open_abandoned_question(root, phase, Stage::Code);
        Gates::open_gate(
            root,
            phase,
            Stage::Plan,
            devflow_core::gates::GateKind::StageFailure,
            "a failure",
        )
        .unwrap();

        close_gates_for_resume(root, phase, Stage::Code);

        for stage in [Stage::Plan, Stage::Code] {
            assert!(
                !Gates::gate_path(root, phase, stage).exists(),
                "resume left the {stage} gate"
            );
        }
        let closed = events_named(root, "question_closed");
        assert_eq!(closed.len(), 1, "one question_closed: {closed:?}");
        assert_eq!(closed[0]["reason"], "closed_on_resume", "{}", closed[0]);
        assert_eq!(closed[0]["question_id"], spec.question_id, "{}", closed[0]);
        assert_eq!(closed[0]["gate_id"], gate_id.as_str(), "{}", closed[0]);
        assert_eq!(closed[0]["stage"], "code", "{}", closed[0]);
    }

    // ---- D-16 (999.166 item 6): the exit file records a safe-point stop ----

    // ---- 50.1-17: the stage handoff records its next supervisor first (D-01) ----

    // ---- 50-23: every launch failure path has a defined end state ----

    /// `source`'s non-test lines: the part before the first line that is
    /// exactly `mod tests {`, without its whole-line `//` comments. A
    /// trailing comment stays, as part of its code line.
    fn non_test_code_lines(source: &str) -> Vec<&str> {
        source
            .lines()
            .take_while(|line| *line != "mod tests {")
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect()
    }

    /// `line`'s code part: the text before its first `//` that lies outside a
    /// `"…"` string literal, found by a quote scan honouring `\` escapes. A trailing
    /// comment is not code, and a `//` inside a literal (`"http://x"`) is not one.
    fn code_part(line: &str) -> &str {
        let bytes = line.as_bytes();
        let mut in_string = false;
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b'\\' if in_string => index += 1,
                b'"' => in_string = !in_string,
                b'/' if !in_string && bytes.get(index + 1) == Some(&b'/') => {
                    return &line[..index];
                }
                _ => {}
            }
            index += 1;
        }
        line
    }

    /// Resume a stopped Code run of `phase` at `root` under Codex whose Code pass
    /// was entered with `fix`, and return the argv the spawned `codex` received
    /// and the guard that ends its runner. Codex takes the prompt in argv.
    fn resume_code_run(
        root: &Path,
        phase: PhaseId,
        fix: Option<prompt::FixType>,
    ) -> (Vec<String>, crate::service::double::LaunchedRunners) {
        resume_code_run_with_note(root, phase, fix, None)
    }

    /// [`resume_code_run`] whose fix pass holds the rejection note `note` as
    /// `code_fix_note` (GATE-01).
    fn resume_code_run_with_note(
        root: &Path,
        phase: PhaseId,
        fix: Option<prompt::FixType>,
        note: Option<&str>,
    ) -> (Vec<String>, crate::service::double::LaunchedRunners) {
        init_repo(root);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.code_fix = fix;
        state.code_fix_note = note.map(str::to_string);
        state.stopped = true;
        state.stop_reason = Some("rate limited".to_string());
        workflow::save_state(&state).unwrap();

        crate::service::double::set_full_runner(true);
        let result = resume(root, phase, None);
        let runners = crate::service::double::LaunchedRunners;
        result.unwrap();
        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(reloaded.code_fix, fix, "a resume keeps the fix pass");
        (recorded_argv(root, "codex"), runners)
    }

    /// D-09: a `devflow resume` in the middle of a gaps-only pass relaunches that pass, asserted on the argv the spawned
    /// `codex` received. Control: the same resume with no fix pass recorded
    /// delivers the plain execute-phase prompt.
    #[test]
    fn a_resume_mid_gaps_only_pass_replays_gaps_only() {
        const NAME: &str = "pipeline_launch::tests::a_resume_mid_gaps_only_pass_replays_gaps_only";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let codex = agents::driver_for(AgentKind::Codex);
        let code_prompt = |phase: PhaseId, fix: Option<prompt::FixType>| {
            codex.render_prompt(&prompt::StageIntent::Code {
                phase,
                fix,
                fix_note: None,
                relaunch_note: None,
                reverify_report: None,
            })
        };

        let fix_dir = tempfile::tempdir().unwrap();
        let fix_phase = PhaseId::new(5173);
        let (argv, _reap_fix) =
            resume_code_run(fix_dir.path(), fix_phase, Some(prompt::FixType::GapsOnly));
        assert!(
            argv.contains(&code_prompt(fix_phase, Some(prompt::FixType::GapsOnly))),
            "the resumed agent receives the gaps-only pass: {argv:?}"
        );
        assert!(
            !argv.contains(&code_prompt(fix_phase, None)),
            "the resumed agent does not receive the plain execute-phase prompt: {argv:?}"
        );

        let plain_dir = tempfile::tempdir().unwrap();
        let plain_phase = PhaseId::new(5176);
        let (argv, _reap_plain) = resume_code_run(plain_dir.path(), plain_phase, None);
        assert!(
            argv.contains(&code_prompt(plain_phase, None)),
            "control: a plain resume delivers execute-phase: {argv:?}"
        );
        assert!(
            !argv.contains(&code_prompt(plain_phase, Some(prompt::FixType::GapsOnly))),
            "control: a plain resume delivers no fix prompt: {argv:?}"
        );
    }

    /// Resume a stopped Codex run of `phase` at `root` at `stage`, with the
    /// gap-closure marker `gap_pass` and the fix pass `code_fix`, stopped as
    /// `devflow stop` leaves it. Returns the argv the spawned `codex` received,
    /// the state on disk after the resume and the guard that ends its runner.
    fn resume_gap_pass_run(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
        gap_pass: bool,
        code_fix: Option<prompt::FixType>,
    ) -> (Vec<String>, State, crate::service::double::LaunchedRunners) {
        init_repo(root);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = stage;
        state.gap_closure_pass = gap_pass;
        state.code_fix = code_fix;
        state.stopped = true;
        state.stop_reason = Some("stopped by `devflow stop`".to_string());
        workflow::save_state(&state).unwrap();

        crate::service::double::set_full_runner(true);
        let result = resume(root, phase, None);
        let runners = crate::service::double::LaunchedRunners;
        result.unwrap();
        let reloaded = workflow::load_state(root, phase).unwrap();
        (recorded_argv(root, "codex"), reloaded, runners)
    }

    /// Review C6 (GATE-03): a gaps Plan pass that was stopped and is resumed
    /// relaunches as the gaps Plan pass (`plan-phase --gaps`), and the resume
    /// keeps the gap-closure marker. Asserted on the argv the spawned `codex`
    /// received. Control in the same test: the same stopped Plan without the
    /// marker resumes an ordinary Plan prompt without `--gaps`.
    #[test]
    fn a_stopped_gaps_plan_pass_resumes_with_gaps() {
        const NAME: &str = "pipeline_launch::tests::a_stopped_gaps_plan_pass_resumes_with_gaps";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let codex = agents::driver_for(AgentKind::Codex);

        let gaps_dir = tempfile::tempdir().unwrap();
        let gaps_phase = PhaseId::new(5271);
        let (argv, reloaded, _reap_gaps) =
            resume_gap_pass_run(gaps_dir.path(), gaps_phase, Stage::Plan, true, None);
        let gaps_prompt = codex.render_prompt(&prompt::StageIntent::PlanGaps {
            phase: gaps_phase,
            relaunch_note: None,
        });
        assert!(
            gaps_prompt.contains(&format!("plan-phase.md for phase {gaps_phase} --gaps")),
            "the fixture's gaps Plan prompt runs plan-phase --gaps: {gaps_prompt}"
        );
        assert!(
            argv.contains(&gaps_prompt),
            "the resumed agent receives the gaps Plan pass: {argv:?}"
        );
        assert!(
            reloaded.gap_closure_pass,
            "the resume keeps the gap-closure marker"
        );

        // Control: no marker, an ordinary Plan without --gaps.
        let plain_dir = tempfile::tempdir().unwrap();
        let plain_phase = PhaseId::new(5272);
        let (argv, reloaded, _reap_plain) =
            resume_gap_pass_run(plain_dir.path(), plain_phase, Stage::Plan, false, None);
        assert!(
            argv.contains(
                &codex.render_prompt(&prompt::StageIntent::for_stage(Stage::Plan, plain_phase))
            ),
            "control: a plain resume delivers the ordinary Plan prompt: {argv:?}"
        );
        assert!(
            !argv.iter().any(|arg| arg.contains("--gaps")),
            "control: a plain resume does not run --gaps: {argv:?}"
        );
        assert!(!reloaded.gap_closure_pass, "control: no marker appears");
    }

    /// D-04 (#250): a reviews pass's Plan state, saved and reloaded as a resume reloads
    /// it, renders the reviews pass with no resume flag: by codex through plan-phase.md's
    /// reviews mode, by claude as `/gsd-plan-phase N --reviews`, neither with the plain
    /// Plan prompt's PLAN.md short-circuit.
    #[test]
    fn a_reviews_pass_plan_renders_reviews_after_resume() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5273);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.stage = Stage::Plan;
        state.reviews_pass = true;
        state.stopped = true;
        workflow::save_state(&state).unwrap();
        let reloaded = workflow::load_state(root, phase).unwrap();

        let codex = default_stage_prompt(&reloaded, agents::driver_for(AgentKind::Codex).as_ref());
        let claude =
            default_stage_prompt(&reloaded, agents::driver_for(AgentKind::Claude).as_ref());
        for (prompt, needle) in [
            (&codex, format!("plan-phase.md for phase {phase} --reviews")),
            (&claude, format!("/gsd-plan-phase {phase} --reviews")),
        ] {
            assert!(
                prompt.contains(&needle) && !prompt.contains("already exists"),
                "a resumed reviews pass did not render --reviews: {prompt}"
            );
        }
    }

    /// Review C6 (GATE-03): a gaps Code pass whose `code_fix` was cleared (as
    /// an `--until code` halt leaves it; a stop keeps `code_fix`), resumed with
    /// the gap-closure marker still set, relaunches the gaps-only execute and
    /// not the full one: the gaps-only intent is derived from the marker.
    /// Control in the same test: the same state without the marker resumes a
    /// full execute.
    #[test]
    fn a_stopped_gaps_code_pass_resumes_with_gaps_only() {
        const NAME: &str =
            "pipeline_launch::tests::a_stopped_gaps_code_pass_resumes_with_gaps_only";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let codex = agents::driver_for(AgentKind::Codex);
        let code_prompt = |phase: PhaseId, fix: Option<prompt::FixType>| {
            codex.render_prompt(&prompt::StageIntent::Code {
                phase,
                fix,
                fix_note: None,
                relaunch_note: None,
                reverify_report: None,
            })
        };

        let gaps_dir = tempfile::tempdir().unwrap();
        let gaps_phase = PhaseId::new(5273);
        let (argv, reloaded, _reap_gaps) =
            resume_gap_pass_run(gaps_dir.path(), gaps_phase, Stage::Code, true, None);
        assert!(
            argv.contains(&code_prompt(gaps_phase, Some(prompt::FixType::GapsOnly))),
            "the resumed agent receives the gaps-only execute: {argv:?}"
        );
        assert!(
            !argv.contains(&code_prompt(gaps_phase, None)),
            "the resumed agent does not receive the full execute: {argv:?}"
        );
        assert!(reloaded.gap_closure_pass, "the resume keeps the marker");

        // Control: no marker and no fix pass, a full execute.
        let plain_dir = tempfile::tempdir().unwrap();
        let plain_phase = PhaseId::new(5274);
        let (argv, _reloaded, _reap_plain) =
            resume_gap_pass_run(plain_dir.path(), plain_phase, Stage::Code, false, None);
        assert!(
            argv.contains(&code_prompt(plain_phase, None)),
            "control: a plain resume delivers the full execute: {argv:?}"
        );
        assert!(
            !argv.iter().any(|arg| arg.contains("--gaps-only")),
            "control: a plain resume runs no gaps-only pass: {argv:?}"
        );
    }

    // ---- GATE-01: a replayed or relaunched pass keeps the operator's note ----

    /// A fix-pass note with a newline, a tab, quotes and a backtick.
    const FIX_NOTE_Q: &str =
        "Q: fix the gaps in\tparse.rs,\nthen run \"cargo test\" and `cargo fmt`";

    /// A relaunch note with a newline and a tab.
    const RELAUNCH_NOTE_R: &str = "R: the stage failed on a flaky step;\n\tretry it once";

    /// Whether some argument in `argv` holds `note` byte for byte.
    fn argv_holds(argv: &[String], note: &str) -> bool {
        argv.iter().any(|arg| arg.contains(note))
    }

    /// GATE-01 / D-14: a fix pass entered with a rejection note keeps that note
    /// when it is replayed, through `devflow resume` and through the rate-limit
    /// failover handoff; the assertion is on the argv the spawned `codex`
    /// received. Control in the same test: the same replays of a fix pass with
    /// no note carry no note block.
    #[test]
    fn a_replayed_fix_pass_keeps_the_note() {
        const NAME: &str = "pipeline_launch::tests::a_replayed_fix_pass_keeps_the_note";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output =
                crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let gaps = Some(prompt::FixType::GapsOnly);

        let resume_dir = tempfile::tempdir().unwrap();
        let (argv, _reap_resume) = resume_code_run_with_note(
            resume_dir.path(),
            PhaseId::new(5290),
            gaps,
            Some(FIX_NOTE_Q),
        );
        assert!(
            argv_holds(&argv, FIX_NOTE_Q),
            "a resumed fix pass hands the agent its note: {argv:?}"
        );
        let reloaded = workflow::load_state(resume_dir.path(), PhaseId::new(5290)).unwrap();
        assert_eq!(reloaded.code_fix_note.as_deref(), Some(FIX_NOTE_Q));

        let failover_dir = tempfile::tempdir().unwrap();
        let argv = fail_over_from_code_with_note(
            failover_dir.path(),
            PhaseId::new(5291),
            gaps,
            Some(FIX_NOTE_Q),
        );
        assert!(
            argv_holds(&argv, FIX_NOTE_Q),
            "the fallback's replay of the fix pass carries the note: {argv:?}"
        );

        // Control: the same two replays of a fix pass with no note.
        let plain_dir = tempfile::tempdir().unwrap();
        let (argv, _reap_plain) =
            resume_code_run_with_note(plain_dir.path(), PhaseId::new(5292), gaps, None);
        assert!(
            !argv.iter().any(|arg| arg.contains("OPERATOR NOTE")),
            "control: no note, no block: {argv:?}"
        );
        let plain_failover_dir = tempfile::tempdir().unwrap();
        let argv = fail_over_from_code_with_note(
            plain_failover_dir.path(),
            PhaseId::new(5293),
            gaps,
            None,
        );
        assert!(
            !argv.iter().any(|arg| arg.contains("OPERATOR NOTE")),
            "control: no note, no block: {argv:?}"
        );
    }

    /// A supervise-mode Codex run of `phase` at `root` at `stage`, saved.
    fn failing_stage_state(root: &Path, phase: PhaseId, stage: Stage) -> State {
        init_repo(root);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = stage;
        workflow::save_state(&state).unwrap();
        state
    }

    /// Fail `state`'s stage through `fail` (which opens its stage-failure gate),
    /// with that gate pre-answered as a rejection carrying `note`. Returns the
    /// state as it is on disk afterwards and the relaunch the answer resolved, if any.
    fn reject_stage_failure(
        root: &Path,
        state: &mut State,
        note: &str,
        fail: impl FnOnce(&Path, &mut State) -> Result<Option<StageLaunch>, CliError>,
    ) -> (State, Option<StageLaunch>) {
        preanswer_gate_response(
            root,
            state.phase,
            state.stage,
            &gate_response(false, Some(note)),
        );
        let launch = fail(root, state).unwrap();
        let reloaded = workflow::load_state(root, state.phase).unwrap();
        (reloaded, launch)
    }

    /// GATE-01 / D-39 (U1): a rejected stage-failure gate relaunches its stage
    /// with the reject's note in the prompt, through `relaunch_note`, at Plan,
    /// at Code (an ordinary Code pass) and at Validate (opened by the infra
    /// path). Rows: a Code fix pass with fix note Q fails and its gate is
    /// rejected with R, and the relaunch holds Q under the fix request's
    /// introduction, then R under the relaunch's, with `code_fix_note` still Q;
    /// and a run whose recorded delivery canary refuses its agent, where the
    /// reject launches nothing, stops the run naming `devflow resume`, and keeps
    /// R on disk for that resume. Control: the stage's first launch prompt does
    /// not hold the reject's note.
    #[test]
    fn a_rejected_stage_failure_relaunches_the_stage_with_the_note() {
        const NAME: &str =
            "pipeline_launch::tests::a_rejected_stage_failure_relaunches_the_stage_with_the_note";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = argv_recording_agents_dir();
            let output = crate::test_support::run_hermetic_test_in_child(
                NAME,
                path_dir.path(),
                &[("DEVFLOW_GATE_TIMEOUT_SECS", std::ffi::OsStr::new("20"))],
            );
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let codex = agents::driver_for(AgentKind::Codex);

        for (number, stage, infra) in [
            (5294, Stage::Plan, false),
            (5295, Stage::Code, false),
            (5296, Stage::Validate, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let phase = PhaseId::new(number);
            let mut state = failing_stage_state(dir.path(), phase, stage);
            let first_launch = default_stage_prompt(&state, codex.as_ref());
            assert!(
                !first_launch.contains(RELAUNCH_NOTE_R),
                "control: {stage}'s first launch prompt holds no reject note"
            );
            let (reloaded, launch) =
                reject_stage_failure(dir.path(), &mut state, RELAUNCH_NOTE_R, |root, state| {
                    if infra {
                        crate::pipeline_outcomes::handle_infra_outcome(
                            root,
                            state,
                            stage,
                            Some("the agent was killed".into()),
                        )
                    } else {
                        crate::pipeline_outcomes::handle_stage_failure(
                            root,
                            state,
                            stage,
                            Some("the stage failed".into()),
                        )
                    }
                });
            assert_eq!(reloaded.stage, stage, "{stage}: the same stage relaunches");
            assert_eq!(
                reloaded.relaunch_note.as_deref(),
                Some(RELAUNCH_NOTE_R),
                "{stage}: the reject's note is the relaunch note"
            );
            assert_eq!(
                reloaded.code_fix_note, None,
                "{stage}: a stage-failure note is never the fix request"
            );
            let argv = launch.expect("the reject relaunches the stage").args;
            assert!(
                argv_holds(&argv, RELAUNCH_NOTE_R),
                "{stage}: the relaunched agent's prompt holds the note: {argv:?}"
            );
        }

        // Q -> failure -> R: a Code fix pass fails and its gate is rejected.
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5297);
        let mut state = failing_stage_state(dir.path(), phase, Stage::Code);
        commit(&mut state, |s| {
            s.code_fix = Some(prompt::FixType::GapsOnly);
            s.code_fix_note = Some(FIX_NOTE_Q.to_string());
        })
        .unwrap();
        let (reloaded, launch) =
            reject_stage_failure(dir.path(), &mut state, RELAUNCH_NOTE_R, |root, state| {
                crate::pipeline_outcomes::handle_stage_failure(
                    root,
                    state,
                    Stage::Code,
                    Some("the fix pass failed".into()),
                )
            });
        assert_eq!(
            reloaded.code_fix_note.as_deref(),
            Some(FIX_NOTE_Q),
            "the fix request is kept"
        );
        assert_eq!(reloaded.relaunch_note.as_deref(), Some(RELAUNCH_NOTE_R));
        let argv = launch.expect("the reject relaunches the fix pass").args;
        let relaunched = argv
            .iter()
            .find(|arg| arg.contains(RELAUNCH_NOTE_R))
            .unwrap_or_else(|| panic!("the relaunch holds R: {argv:?}"));
        let at = |needle: &str| {
            relaunched
                .find(needle)
                .unwrap_or_else(|| panic!("the relaunch lacks {needle:?}:\n{relaunched}"))
        };
        assert!(
            at(prompt::FIX_NOTE_INTRODUCTION) < at(FIX_NOTE_Q)
                && at(FIX_NOTE_Q) < at(prompt::RELAUNCH_NOTE_INTRODUCTION)
                && at(prompt::RELAUNCH_NOTE_INTRODUCTION) < at(RELAUNCH_NOTE_R),
            "Q under the fix request's introduction, then R under the relaunch's:\n{relaunched}"
        );

        // 52-29 (U1), the `Quick` row: a quick pass carrying Q fails and its
        // gate is rejected with R through `reject_route`. The relaunch runs
        // `/gsd-quick` with Q under the fix request's introduction and R under
        // the relaunch's, and Q is still the fix note on disk.
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5299);
        let mut state = failing_stage_state(dir.path(), phase, Stage::Code);
        commit(&mut state, |s| {
            s.code_fix = Some(prompt::FixType::Quick);
            s.code_fix_note = Some(FIX_NOTE_Q.to_string());
        })
        .unwrap();
        let (reloaded, launch) =
            reject_stage_failure(dir.path(), &mut state, RELAUNCH_NOTE_R, |root, state| {
                crate::pipeline_outcomes::handle_stage_failure(
                    root,
                    state,
                    Stage::Code,
                    Some("the quick pass failed".into()),
                )
            });
        assert_eq!(
            reloaded.code_fix,
            Some(prompt::FixType::Quick),
            "quick: kept"
        );
        assert_eq!(
            reloaded.code_fix_note.as_deref(),
            Some(FIX_NOTE_Q),
            "quick: the pending quick-fix note is kept byte for byte"
        );
        let argv = launch.expect("quick: the reject relaunches the pass").args;
        let relaunched = argv
            .iter()
            .find(|arg| arg.contains(RELAUNCH_NOTE_R))
            .unwrap_or_else(|| panic!("quick: the relaunch holds R: {argv:?}"));
        let at = |needle: &str| {
            relaunched
                .find(needle)
                .unwrap_or_else(|| panic!("quick: the relaunch lacks {needle:?}:\n{relaunched}"))
        };
        assert!(
            at("/gsd-quick") < at(prompt::FIX_NOTE_INTRODUCTION)
                && at(prompt::FIX_NOTE_INTRODUCTION) < at(FIX_NOTE_Q)
                && at(FIX_NOTE_Q) < at(prompt::RELAUNCH_NOTE_INTRODUCTION)
                && at(prompt::RELAUNCH_NOTE_INTRODUCTION) < at(RELAUNCH_NOTE_R),
            "quick: `/gsd-quick`, Q under the fix request, then R:\n{relaunched}"
        );

        // A run whose recorded delivery canary refuses its agent.
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5298);
        init_repo(dir.path());
        let mut state = State::new(phase, AgentKind::Claude, Mode::Supervise, dir.path().into());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.canary = Some(canary::CanaryOutcome::Absent);
        workflow::save_state(&state).unwrap();
        assert!(
            recorded_canary_refusal(&state).is_some(),
            "the canary refuses Claude"
        );
        let (reloaded, launch) =
            reject_stage_failure(dir.path(), &mut state, RELAUNCH_NOTE_R, |root, state| {
                crate::pipeline_outcomes::handle_stage_failure(
                    root,
                    state,
                    Stage::Code,
                    Some("the stage failed".into()),
                )
            });
        assert!(launch.is_none(), "a refused relaunch launches nothing");
        assert!(reloaded.stopped, "the refused relaunch stops the run");
        let reason = reloaded.stop_reason.clone().unwrap_or_default();
        assert!(
            reason.contains(&format!("devflow resume --phase {phase} --agent <other>")),
            "the stop names the resume: {reason}"
        );
        assert_eq!(
            reloaded.relaunch_note.as_deref(),
            Some(RELAUNCH_NOTE_R),
            "the note is kept for that resume"
        );
    }

    // ---- 51-07: one place renders a no-override stage prompt (D-09, review B-1) ----

    const DEFAULT_RENDER_NEEDLE: &str = concat!("StageIntent::for_", "stage(");
    const DEFAULT_RENDER_NOT_ONCE: &str =
        "a default intent is built more than once (or never) in the non-test code";
    const DEFAULT_RENDER_OUTSIDE: &str = "a default intent is built outside default_stage_prompt";
    const DEFAULT_RENDER_INNER_BYPASS: &str =
        "launch_stage_inner does not call default_stage_prompt";
    const DEFAULT_RENDER_OUTER_BYPASS: &str =
        "launch_stage_with does not call default_stage_prompt";

    /// The fn named on a top-level line holding `fn <name>(` or `fn <name><`.
    fn top_level_fn_name(line: &str) -> Option<&str> {
        let after = code_part(line).split_once("fn ")?.1;
        let end = after.find(['(', '<'])?;
        Some(&after[..end])
    }

    /// For each of `lines`, the top-level fn whose item it lies in: from a
    /// non-indented line naming a fn through the next line starting with `}`.
    /// Lines in no top-level fn (an `impl` block's methods included) map to `None`.
    fn enclosing_top_level_fns<'a>(lines: &[&'a str]) -> Vec<Option<&'a str>> {
        let mut current = None;
        lines
            .iter()
            .map(|line| {
                if !line.starts_with(char::is_whitespace)
                    && let Some(name) = top_level_fn_name(line)
                {
                    current = Some(name);
                }
                let here = current;
                if line.starts_with('}') {
                    current = None;
                }
                here
            })
            .collect()
    }

    /// D-09's single-renderer rule as a pure scan over `source`, cut at its
    /// `mod tests {` line with comment lines and trailing comments stripped: the
    /// default stage intent is built exactly once, inside `default_stage_prompt`,
    /// and both `launch_stage_inner` (whose prompt the agent receives) and
    /// `launch_stage_with` (which resolves the program from it) call that fn.
    fn default_render_violations(source: &str) -> Vec<String> {
        let lines = non_test_code_lines(source);
        let owners = enclosing_top_level_fns(&lines);
        let mut violations = Vec::new();
        let renders: Vec<Option<&str>> = lines
            .iter()
            .zip(&owners)
            .filter(|(line, _)| code_part(line).contains(DEFAULT_RENDER_NEEDLE))
            .map(|(_, owner)| *owner)
            .collect();
        if renders.len() != 1 {
            violations.push(DEFAULT_RENDER_NOT_ONCE.to_string());
        }
        if renders
            .iter()
            .any(|owner| *owner != Some("default_stage_prompt"))
        {
            violations.push(DEFAULT_RENDER_OUTSIDE.to_string());
        }
        for (caller, violation) in [
            ("launch_stage_inner", DEFAULT_RENDER_INNER_BYPASS),
            // `launch_stage` delegates to `launch_stage_with`, which resolves the
            // program (#584 item 11 re-review).
            ("launch_stage_with", DEFAULT_RENDER_OUTER_BYPASS),
        ] {
            let calls = lines.iter().zip(&owners).any(|(line, owner)| {
                *owner == Some(caller) && code_part(line).contains("default_stage_prompt(")
            });
            if !calls {
                violations.push(violation.to_string());
            }
        }
        violations
    }

    /// D-09 (review B-1): every no-override launch renders its prompt through
    /// `default_stage_prompt`, so a persisted fix type reaches the agent on every
    /// path. Planted sources first, each carrying one defect, then the real file.
    #[test]
    fn every_no_override_launch_renders_through_default_stage_prompt() {
        let render = format!("    driver.render_prompt(&{DEFAULT_RENDER_NEEDLE}..));\n");
        let default_fn =
            format!("fn default_stage_prompt(state: &State) -> String {{\n{render}}}\n");
        let caller = |header: &str, body: &str| format!("{header}\n{body}}}\n");
        let calls = "    let prompt = default_stage_prompt(state, driver.as_ref());\n";
        let inner = caller("pub(crate) fn launch_stage_inner(", calls);
        let outer = caller("pub(crate) fn launch_stage_with(", calls);
        let strings = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();

        assert_eq!(
            default_render_violations(&format!("{default_fn}{inner}{outer}")),
            Vec::<String>::new(),
            "a correct layout"
        );
        assert_eq!(
            default_render_violations(&format!(
                "{default_fn}{inner}{outer}fn other() {{\n{render}}}\n"
            )),
            strings(&[DEFAULT_RENDER_NOT_ONCE, DEFAULT_RENDER_OUTSIDE]),
            "a second render in another fn is reported"
        );
        assert_eq!(
            default_render_violations(&format!(
                "{default_fn}{}{outer}",
                caller("pub(crate) fn launch_stage_inner(", &render)
            )),
            strings(&[
                DEFAULT_RENDER_NOT_ONCE,
                DEFAULT_RENDER_OUTSIDE,
                DEFAULT_RENDER_INNER_BYPASS
            ]),
            "the delivered prompt rendered in launch_stage_inner itself (review B-1)"
        );
        assert_eq!(
            default_render_violations(&format!(
                "{default_fn}{inner}{}",
                caller(
                    "pub(crate) fn launch_stage_with(",
                    "    let x = 1; // default_stage_prompt(\n"
                )
            )),
            strings(&[DEFAULT_RENDER_OUTER_BYPASS]),
            "a call in a trailing comment is not a call"
        );
        assert_eq!(
            default_render_violations(&format!(
                "{default_fn}{inner}{outer}mod tests {{\nfn other() {{\n{render}}}\n"
            )),
            Vec::<String>::new(),
            "a render after the test-module cut does not count"
        );

        let real = default_render_violations(include_str!("pipeline_launch.rs"));
        assert!(real.is_empty(), "pipeline_launch.rs: {real:?}");
    }

    // ---- 50-23 Task 3: a stop after safe point 3 is forwarded (RV-04) ----

    /// D-12 (#321): a hand-run `advance` never writes the notify command, whether its
    /// environment names one or not. In both children the failed advance leaves the
    /// state file the same inode with the same bytes, since every write replaces it
    /// by rename, and the planted command is still the one on disk.
    #[test]
    fn advance_never_writes_the_notify_command() {
        use std::os::unix::fs::MetadataExt;
        const NAME: &str = "pipeline_launch::tests::advance_never_writes_the_notify_command";
        const PERSISTED: &str = ": persisted";
        const EXPORTED: &str = ": exported";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("claude");
            for env in [
                vec![(
                    devflow_core::gates::GATE_NOTIFY_CMD_ENV,
                    std::ffi::OsStr::new(EXPORTED),
                )],
                vec![],
            ] {
                let output =
                    crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &env);
                devflow_core::test_support::assert_child_ran_exactly_one_passing_test(
                    &output, NAME,
                );
            }
            return;
        }
        crate::gate_notify::arm();

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(2404);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        state.gate_notify_cmd = Some(PERSISTED.to_string());
        workflow::save_state(&state).unwrap();
        let path = workflow::state_path(root, phase);
        let bytes_before = std::fs::read(&path).unwrap();
        let inode_before = std::fs::metadata(&path).unwrap().ino();

        let err = advance_with(root, phase, Some(Stage::Plan))
            .expect_err("the stage mismatch fails the advance before any later write");
        assert!(err.to_string().contains("stage mismatch"), "{err}");

        assert_eq!(std::fs::read(&path).unwrap(), bytes_before);
        assert_eq!(
            std::fs::metadata(&path).unwrap().ino(),
            inode_before,
            "the advance must not rewrite the state file"
        );
        assert_eq!(
            workflow::load_state(root, phase)
                .unwrap()
                .gate_notify_cmd
                .as_deref(),
            Some(PERSISTED)
        );
    }

    /// 54.3 R2-C1: the commit `resume` makes before it launches carries a fresh launch
    /// id, so the resumed launch's stops are not the stopped launch's.
    #[test]
    fn resume_records_a_new_launch_id_before_it_launches() {
        const NAME: &str =
            "pipeline_launch::tests::resume_records_a_new_launch_id_before_it_launches";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5435);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.stopped = true;
        state.stop_reason = Some("stopped by the operator".to_string());
        state.launch_id = Some("00000000000000c1".to_string());
        workflow::save_state(&state).unwrap();

        let resumed = resume_loaded(root, phase, state, None, vec![], false, false).unwrap();

        let on_disk = workflow::load_state(root, phase).unwrap();
        let fresh = on_disk
            .launch_id
            .clone()
            .expect("the resume commit carries a launch id");
        assert_ne!(
            fresh, "00000000000000c1",
            "the resume keeps the stopped launch's id"
        );
        assert_eq!(
            resumed.launch_id, on_disk.launch_id,
            "the committed state is the one returned"
        );
        assert!(!on_disk.stopped, "the same commit clears the stop");
    }

    /// 54.3 R3-M1: the commit `resume` makes before it launches clears a recorded launch
    /// failure, so a later wait does not read the new launch as failed.
    #[test]
    fn resume_clears_a_recorded_launch_failure() {
        const NAME: &str = "pipeline_launch::tests::resume_clears_a_recorded_launch_failure";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5449);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.stopped = true;
        state.stop_reason = Some("resume launch failed: no unit".to_string());
        state.launch_failure = Some("no unit".to_string());
        workflow::save_state(&state).unwrap();

        resume_loaded(root, phase, state, None, vec![], false, false).unwrap();

        assert_eq!(
            workflow::load_state(root, phase).unwrap().launch_failure,
            None
        );
    }

    /// A Codex run at Code that the operator stopped, saved under `root`, with
    /// `reviewers` as the reviewer list its start recorded.
    fn save_stopped_review_run(root: &Path, phase: PhaseId, reviewers: &[&str]) -> State {
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.stopped = true;
        state.stop_reason = Some("stopped by the operator".to_string());
        state.review_required = true;
        state.review_reviewers = reviewers.iter().map(ToString::to_string).collect();
        workflow::save_state(&state).unwrap();
        state
    }

    /// Review flags naming `reviewers`, with `rounds`.
    fn review_flags(reviewers: &[&str], rounds: Option<u32>) -> crate::review::ReviewFlags {
        crate::review::ReviewFlags {
            reviewers: reviewers.iter().map(ToString::to_string).collect(),
            rounds,
        }
    }

    /// D-20 (289-R2 boundary): with `min_lanes` 2, `resume --reviewers codex` is refused
    /// before any write, naming the minimum. Control: `--reviewers codex,agy
    /// --review-rounds 1` is committed, and a later resume with neither flag keeps both.
    #[test]
    fn resume_refuses_reviewers_below_the_minimum_lanes() {
        const NAME: &str =
            "pipeline_launch::tests::resume_refuses_reviewers_below_the_minimum_lanes";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5521);
        crate::test_support::write_review_config(root, "command = [\"x\"]\nmin_lanes = 2\n");
        let state = save_stopped_review_run(root, phase, &[]);
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let err = resume_loaded_with_review(
            root,
            phase,
            state.clone(),
            None,
            vec![],
            false,
            false,
            review_flags(&["codex"], None),
        )
        .expect_err("one reviewer is below the minimum")
        .to_string();

        assert!(err.contains("min_lanes (2)"), "names the minimum: {err}");
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "nothing was written"
        );

        let resumed = resume_loaded_with_review(
            root,
            phase,
            state,
            None,
            vec![],
            false,
            false,
            review_flags(&["codex", "agy"], Some(1)),
        )
        .expect("two reviewers meet min_lanes 2");
        let on_disk = workflow::load_state(root, phase).unwrap();
        assert_eq!(on_disk.review_reviewers, vec!["codex", "agy"]);
        assert_eq!(on_disk.review_round_cap, Some(1));

        resume_loaded_with_review(
            root,
            phase,
            resumed,
            None,
            vec![],
            false,
            false,
            crate::review::ReviewFlags::default(),
        )
        .expect("a plain resume");
        let kept = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            kept.review_reviewers,
            vec!["codex", "agy"],
            "a plain resume keeps the list"
        );
        assert_eq!(
            kept.review_round_cap,
            Some(1),
            "a plain resume keeps the cap"
        );
    }

    /// A raised `min_lanes` cannot leave a run that can never be clean: a resume with no
    /// `--reviewers` checks the list saved at start against the current `[review]` and
    /// refuses before any write, naming the list, the minimum and `--reviewers`. Controls:
    /// the list still meets min_lanes 2, and an empty saved list is not this check's.
    #[test]
    fn resume_rechecks_saved_reviewers_against_the_current_minimum() {
        const NAME: &str =
            "pipeline_launch::tests::resume_rechecks_saved_reviewers_against_the_current_minimum";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5522);
        crate::test_support::write_review_config(root, "command = [\"x\"]\nmin_lanes = 3\n");
        let state = save_stopped_review_run(root, phase, &["codex", "agy"]);
        let state_file = workflow::state_path(root, phase);
        let before = std::fs::read(&state_file).unwrap();

        let err = resume_loaded_with_review(
            root,
            phase,
            state.clone(),
            None,
            vec![],
            false,
            false,
            crate::review::ReviewFlags::default(),
        )
        .expect_err("two saved reviewers are below min_lanes 3")
        .to_string();

        for part in ["codex,agy", "min_lanes (3)", "--reviewers"] {
            assert!(err.contains(part), "`{part}` is not in: {err}");
        }
        assert_eq!(
            std::fs::read(&state_file).unwrap(),
            before,
            "nothing was written"
        );

        std::fs::write(
            root.join("devflow.toml"),
            "[review]\ncommand = [\"x\"]\nmin_lanes = 2\n",
        )
        .unwrap();
        resume_loaded_with_review(
            root,
            phase,
            state,
            None,
            vec![],
            false,
            false,
            crate::review::ReviewFlags::default(),
        )
        .expect("the saved list meets min_lanes 2");

        let empty_dir = tempfile::tempdir().unwrap();
        let empty_root = empty_dir.path();
        init_repo(empty_root);
        let empty_phase = PhaseId::new(5523);
        crate::test_support::write_review_config(empty_root, "command = [\"x\"]\nmin_lanes = 3\n");
        let empty = save_stopped_review_run(empty_root, empty_phase, &[]);
        resume_loaded_with_review(
            empty_root,
            empty_phase,
            empty,
            None,
            vec![],
            false,
            false,
            crate::review::ReviewFlags::default(),
        )
        .expect("an empty saved list uses the configured default, held to min_lanes already");
    }

    /// 54.3 R2-M4: the retry for an abort answer whose record failed is `resume`: it sets
    /// the unclaimed abort aside, closes the gate and reruns the stage under a new launch,
    /// whose reopened gate takes the abort again; nothing records an abort.
    #[test]
    fn resume_reruns_the_stage_of_a_run_whose_abort_record_failed() {
        const NAME: &str =
            "pipeline_launch::tests::resume_reruns_the_stage_of_a_run_whose_abort_record_failed";
        if run_resume_timeout_child(NAME).is_some() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5450);
        planted_unrecorded_abort(root, phase, "00000000000000f9");

        let resumed = resume_with_fallback(root, phase, None, vec![], false, false);
        let _runners = crate::service::double::LaunchedRunners;
        resumed.expect("resume reruns the stage");

        assert_eq!(
            Gates::quarantined(root).len(),
            1,
            "the abort answer is set aside"
        );
        assert!(
            !Gates::gate_path(root, phase, Stage::Code).exists(),
            "the gate is closed"
        );
        let state = workflow::load_state(root, phase).unwrap();
        assert_eq!(state.stage, Stage::Code);
        assert!(!state.gate_pending);
        assert!(
            state
                .launch_id
                .as_deref()
                .is_some_and(|id| id != "00000000000000f9"),
            "{:?}",
            state.launch_id
        );
        assert!(events_named(root, "workflow_aborted").is_empty());
        assert!(events_named(root, "abort_started").is_empty());
    }

    /// `resume` clears the stop and keeps a field another writer changed after it
    /// loaded its copy.
    #[test]
    fn resume_commits_its_unstop_and_keeps_a_concurrent_field() {
        const NAME: &str =
            "pipeline_launch::tests::resume_commits_its_unstop_and_keeps_a_concurrent_field";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(2405);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.stopped = true;
        state.stop_reason = Some("stopped after code completed (--until code)".to_string());
        state.stop_until = Some(Stage::Code);
        workflow::save_state(&state).unwrap();
        workflow::update_state(root, phase, |on_disk| {
            on_disk.base_branch = Some("workspace/concurrent".to_string());
            Ok::<(), workflow::WorkflowError>(())
        })
        .unwrap();

        let result = resume_loaded(root, phase, state, None, vec![], false, false);
        result.unwrap();

        let after = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            after.base_branch.as_deref(),
            Some("workspace/concurrent"),
            "the other writer's change survives the resume"
        );
        assert!(!after.stopped);
        assert_eq!(after.stop_reason, None);
        assert_eq!(after.stop_until, None);
        assert!(
            crate::service::double::launched_units().is_empty(),
            "resume_loaded launches nothing: its caller launches the runner unit"
        );
    }

    /// A stopped Code run of `phase` under a fresh repo at `root`, saved with
    /// auto-answer off as `auto_answer_off`, and its state file's bytes.
    fn saved_run_for_no_auto_answer(
        root: &Path,
        phase: PhaseId,
        auto_answer_off: bool,
    ) -> (State, Vec<u8>) {
        init_repo(root);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Supervise, root.to_path_buf());
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.stopped = true;
        state.auto_answer_off = auto_answer_off;
        workflow::save_state(&state).unwrap();
        let bytes = std::fs::read(workflow::state_path(root, phase)).unwrap();
        (state, bytes)
    }

    /// D-09: `resume --no-auto-answer` on a run that already has auto-answer off is
    /// refused before any write.
    #[test]
    fn resume_no_auto_answer_is_refused_when_already_off() {
        const NAME: &str =
            "pipeline_launch::tests::resume_no_auto_answer_is_refused_when_already_off";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5486);
        let (state, before) = saved_run_for_no_auto_answer(root, phase, true);
        std::fs::write(root.join("devflow.toml"), "[auto_answer]\nenabled = true\n").unwrap();

        let error = resume_loaded(root, phase, state, None, vec![], false, true)
            .expect_err("a run already off refuses --no-auto-answer")
            .to_string();

        assert!(error.contains("--no-auto-answer"), "{error}");
        assert!(error.contains("already off"), "{error}");
        assert_eq!(
            std::fs::read(workflow::state_path(root, phase)).unwrap(),
            before,
            "a refused resume writes nothing"
        );
    }

    /// D-09: `resume --no-auto-answer` on a project whose devflow.toml does not
    /// enable auto-answer is refused before any write, naming the key.
    #[test]
    fn resume_no_auto_answer_is_refused_when_auto_answer_is_not_enabled() {
        const NAME: &str = "pipeline_launch::tests::resume_no_auto_answer_is_refused_when_auto_answer_is_not_enabled";
        enter_agent_free_child!(NAME, "codex");

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5487);
        let (state, before) = saved_run_for_no_auto_answer(root, phase, false);

        let error = resume_loaded(root, phase, state, None, vec![], false, true)
            .expect_err("a project without auto-answer refuses --no-auto-answer")
            .to_string();

        assert!(error.contains("--no-auto-answer"), "{error}");
        assert!(
            error.contains("devflow.toml's [auto_answer] enabled"),
            "{error}"
        );
        assert_eq!(
            std::fs::read(workflow::state_path(root, phase)).unwrap(),
            before,
            "a refused resume writes nothing"
        );
    }

    /// Whether `line` names `save_state` as a whole identifier: an occurrence with no
    /// ASCII letter, digit or `_` on either side, which also catches the function
    /// passed as a value.
    fn names_save_state(line: &str) -> bool {
        const NAME: &str = "save_state";
        let continues_identifier = |c: char| c.is_ascii_alphanumeric() || c == '_';
        line.match_indices(NAME).any(|(at, _)| {
            !line[..at]
                .chars()
                .next_back()
                .is_some_and(continues_identifier)
                && !line[at + NAME.len()..]
                    .chars()
                    .next()
                    .is_some_and(continues_identifier)
        })
    }

    /// Every line of `source` that names `save_state`, before the first line that is
    /// exactly `mod tests {`, leaving out whole-line `//` comments. Lines keep their
    /// numbers in `source`, and a trailing comment stays as part of its code line.
    fn save_state_violations(path: &str, source: &str) -> Vec<String> {
        source
            .lines()
            .enumerate()
            .take_while(|(_, line)| *line != "mod tests {")
            .filter(|(_, line)| !line.trim_start().starts_with("//"))
            .filter(|(_, line)| names_save_state(line))
            .map(|(index, _)| format!("{path}: line {}: save_state", index + 1))
            .collect()
    }

    /// Every `.rs` file under `dir`, recursively, in sorted order.
    fn rust_files_under(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(rust_files_under(&path));
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
        files.sort();
        files
    }

    /// Every line of `source` that opens a gate without registering its waiter, before
    /// the first line that is exactly `mod tests {`, leaving out whole-line `//`
    /// comments. Lines keep their numbers in `source`.
    fn unregistered_gate_open_violations(label: &str, source: &str) -> Vec<String> {
        source
            .lines()
            .enumerate()
            .take_while(|(_, line)| *line != "mod tests {")
            .filter(|(_, line)| !line.trim_start().starts_with("//"))
            .filter(|(_, line)| {
                [
                    "Gates::open_gate(",
                    "Gates::write_gate(",
                    "Gates::register_waiter(",
                ]
                .iter()
                .any(|opener| line.contains(opener))
            })
            .map(|(index, line)| format!("{label}: line {}: {}", index + 1, line.trim()))
            .collect()
    }

    /// D-04 order, every caller (V-37): a gate a process waits on opens through
    /// `Gates::open_registered`, so a writer that sees the gate file always finds its
    /// waiter registered. No production code in either crate calls the separate steps.
    /// There is no allowlist: a production opener that is not a waiter has no case
    /// today, and adding one is a reviewed change to this scan.
    ///
    /// Limit: integration tests under `crates/*/tests/` are test code and not scanned,
    /// and a call that does not spell the `Gates::` path is not seen.
    #[test]
    fn no_production_code_opens_a_gate_except_through_open_registered() {
        assert!(
            include_str!("main.rs").contains("#[cfg(test)]\nmod test_support;"),
            "the CLI's test_support.rs is skipped only while it is declared test-only"
        );
        assert!(
            include_str!("../../devflow-core/src/lib.rs")
                .contains("#[cfg(any(test, feature = \"test-support\"))]\npub mod test_support;"),
            "core's test_support.rs is skipped only while it is declared test-only"
        );
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let files: Vec<std::path::PathBuf> = ["devflow-cli/src", "devflow-core/src"]
            .iter()
            .flat_map(|source_root| rust_files_under(&crates.join(source_root)))
            .collect();
        let labelled: Vec<(String, &std::path::PathBuf)> = files
            .iter()
            .map(|file| {
                let label = file.strip_prefix(crates).unwrap().display().to_string();
                (label, file)
            })
            .collect();
        for expected in [
            "devflow-cli/src/pipeline_gate.rs",
            "devflow-core/src/workflow.rs",
        ] {
            assert!(
                labelled.iter().any(|(label, _)| label == expected),
                "the walk must reach {expected}"
            );
        }
        let skipped = [
            "devflow-core/src/gates.rs",
            "devflow-cli/src/test_support.rs",
            "devflow-core/src/test_support.rs",
        ];
        let real: Vec<String> = labelled
            .iter()
            .filter(|(label, _)| !skipped.contains(&label.as_str()))
            .flat_map(|(label, file)| {
                unregistered_gate_open_violations(label, &std::fs::read_to_string(file).unwrap())
            })
            .collect();
        assert_eq!(
            real,
            Vec::<String>::new(),
            "production gate openers outside open_registered"
        );

        assert_eq!(
            unregistered_gate_open_violations(
                "planted",
                "fn wait() {\n    Gates::write_gate(root, phase, stage, ctx)?;\n}\n"
            ),
            vec!["planted: line 2: Gates::write_gate(root, phase, stage, ctx)?;"],
            "a planted write_gate"
        );
        assert_eq!(
            unregistered_gate_open_violations(
                "planted",
                "    let opened = Gates::open_gate(root, phase, stage, ctx)?;\n"
            ),
            vec!["planted: line 1: let opened = Gates::open_gate(root, phase, stage, ctx)?;"],
            "a planted open_gate"
        );
        assert_eq!(
            unregistered_gate_open_violations(
                "planted",
                "    let registration = Gates::register_waiter(root, phase, stage, &id)?;\n"
            ),
            vec![
                "planted: line 1: let registration = Gates::register_waiter(root, phase, stage, &id)?;"
            ],
            "a planted register_waiter"
        );
        for (source, shape) in [
            (
                "    let (opened, registration) = Gates::open_registered(root, phase, stage, ctx)?;\n",
                "the one permitted opener",
            ),
            (
                "// Gates::write_gate(root, phase, stage, ctx)?;\n",
                "a commented-out call",
            ),
            (
                "mod tests {\n    Gates::open_gate(root, phase, stage, ctx);\n",
                "a call after `mod tests {`",
            ),
        ] {
            assert_eq!(
                unregistered_gate_open_violations("planted", source),
                Vec::<String>::new(),
                "{shape}"
            );
        }
    }

    /// V-11 (criterion 3): no production code in this crate names `save_state`, whose
    /// whole-snapshot write would bring back the lost update `update_state` removes.
    /// Only test code is excluded: `mod tests` and the `test_support` module, whose
    /// test-only declaration is asserted here, so no production file is allowlisted.
    #[test]
    fn no_cli_production_code_saves_state_outside_update_state() {
        const SOURCE_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        assert!(
            include_str!("main.rs").contains("#[cfg(test)]\nmod test_support;"),
            "test_support.rs is skipped only while it is declared test-only"
        );
        let root = std::path::Path::new(SOURCE_ROOT);
        let files = rust_files_under(root);
        let relative: Vec<String> = files
            .iter()
            .map(|file| file.strip_prefix(root).unwrap().display().to_string())
            .collect();
        for expected in ["main.rs", "pipeline_outcomes.rs"] {
            assert!(
                relative.iter().any(|file| file == expected),
                "the walk must reach {expected}: {relative:?}"
            );
        }
        let real: Vec<String> = files
            .iter()
            .zip(&relative)
            .filter(|(_, relative)| relative.as_str() != "test_support.rs")
            .flat_map(|(file, relative)| {
                save_state_violations(relative, &std::fs::read_to_string(file).unwrap())
            })
            .collect();
        assert_eq!(
            real,
            Vec::<String>::new(),
            "production save_state references"
        );

        let call = "fn f() {\n    workflow::save_state(&state)?;\n}\n";
        assert_eq!(
            save_state_violations("planted.rs", call),
            vec!["planted.rs: line 2: save_state"],
            "a planted call"
        );
        let value = "    match publish_record(state, published, workflow::save_state)? {\n";
        assert_eq!(
            save_state_violations("planted.rs", value),
            vec!["planted.rs: line 1: save_state"],
            "the function passed as a value"
        );
        for (source, shape) in [
            (
                "let n = save_state_violations(p, s);",
                "a longer identifier",
            ),
            (
                "let n = my_save_state(p, s);",
                "a longer identifier, on the left",
            ),
            ("// workflow::save_state(&state)?;", "a commented-out call"),
            (
                "fn f() {}\nmod tests {\n    workflow::save_state(&state)?;\n}\n",
                "a call after `mod tests {`",
            ),
        ] {
            assert_eq!(
                save_state_violations("planted.rs", source),
                Vec::<String>::new(),
                "{shape}"
            );
        }
    }

    // ---- 51-10: the SUPV-01 evidence file is checked row by row (R2-10) ----

    /// The reads `51-SUPV01-EVIDENCE.md`'s `## Trace` table must hold a row for,
    /// keyed by the backticked name in the row's `Read` cell.
    const SUPV01_REQUIRED_READS: [&str; 7] = [
        "wait_for_publish",
        "successor_runs_on",
        "commit_pending_record",
        "remove_abandoned_liveness_file",
        "recorded_live_socket",
        "held_liveness_holder",
        "pending_live_socket",
    ];

    /// The `## Trace` table's columns, in order.
    const SUPV01_COLUMNS: [&str; 7] = [
        "Read",
        "Location",
        "Probes",
        "Unanswerable probe",
        "Ordinary launch",
        "Covered by",
        "Outcome",
    ];

    /// The `## Conclusion` lines complete mode requires, each naming a test path.
    const SUPV01_CONCLUSION_LINES: [&str; 2] = ["Failover arm: ", "Cron arm: "];

    /// The further `##` headings complete mode requires (51-13), besides `## Conclusion`.
    const SUPV01_COMPLETE_HEADINGS: [&str; 5] = [
        "## Experiments: post-save probe and pending-record lock probe",
        "## Coverage check",
        "## What this does not establish",
        "## D-13: natural rate limit during the Phase 51 dogfood run",
        "## Backlog findings",
    ];

    /// Every violation of the SUPV-01 evidence file's row contract in `text`,
    /// with cited files and tests resolved against `root` (R2-10). Trace mode
    /// (`complete == false`) accepts the pending marker `51-13`; complete mode
    /// (51-13) rejects it and requires the two conclusion lines and every
    /// heading in [`SUPV01_COMPLETE_HEADINGS`]. Never panics on
    /// an unreadable file: that is a violation naming its path.
    fn supv01_evidence_violations(text: &str, complete: bool, root: &Path) -> Vec<String> {
        let mut violations = Vec::new();
        let rows = supv01_trace_rows(text, &mut violations);
        for read in SUPV01_REQUIRED_READS {
            if !rows.iter().any(|row| row[0] == read) {
                violations.push(format!("`{read}`: no row in the `## Trace` table"));
            }
        }
        for row in &rows {
            supv01_row_violations(row, complete, root, &mut violations);
        }
        if complete {
            for heading in SUPV01_COMPLETE_HEADINGS {
                if markdown_section(text, heading).is_none() {
                    violations.push(format!("no `{heading}` heading"));
                }
            }
            let conclusion = markdown_section(text, "## Conclusion").unwrap_or_default();
            for label in SUPV01_CONCLUSION_LINES {
                let Some(line) = conclusion.lines().find(|line| line.starts_with(label)) else {
                    violations.push(format!("conclusion: no line starting `{}`", label.trim()));
                    continue;
                };
                let tests = test_paths_in(line);
                if tests.is_empty() {
                    violations.push(format!("conclusion `{}`: names no test path", label.trim()));
                }
                for test in tests {
                    if let Some(why) = unresolved_test(root, &test) {
                        violations.push(format!("conclusion `{}`: {why}", label.trim()));
                    }
                }
            }
        }
        violations
    }

    /// The lines under `heading` up to the next `## ` heading, or `None` when
    /// no line is exactly `heading`.
    fn markdown_section<'a>(text: &'a str, heading: &str) -> Option<String> {
        let mut lines = text.lines().skip_while(|line| line.trim_end() != heading);
        lines.next()?;
        let body: Vec<&'a str> = lines.take_while(|line| !line.starts_with("## ")).collect();
        Some(body.join("\n"))
    }

    /// The `## Trace` table's data rows as `[read, cells...]`: the row's
    /// backticked read name, then its seven cells. A missing section, a wrong
    /// header or a row with another cell count is a violation.
    fn supv01_trace_rows(text: &str, violations: &mut Vec<String>) -> Vec<[String; 8]> {
        let Some(section) = markdown_section(text, "## Trace") else {
            violations.push("no `## Trace` heading".to_string());
            return Vec::new();
        };
        let cells = |line: &str| -> Vec<String> {
            let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
            inner
                .split('|')
                .map(|cell| cell.trim().to_string())
                .collect()
        };
        let mut table = section
            .lines()
            .filter(|line| line.trim_start().starts_with('|'));
        let Some(header) = table.next() else {
            violations.push(format!(
                "`## Trace` holds no table with the columns {}",
                SUPV01_COLUMNS.join(" | ")
            ));
            return Vec::new();
        };
        if cells(header) != SUPV01_COLUMNS {
            violations.push(format!(
                "`## Trace` table header is `{}`, not `{}`",
                header.trim(),
                SUPV01_COLUMNS.join(" | ")
            ));
            return Vec::new();
        }
        let mut rows = Vec::new();
        for line in table {
            let row = cells(line);
            if row
                .iter()
                .all(|cell| !cell.is_empty() && cell.chars().all(|c| matches!(c, '-' | ':')))
            {
                continue;
            }
            let Ok(row) = <[String; 7]>::try_from(row.clone()) else {
                violations.push(format!(
                    "`## Trace` row `{}` has {} cells, not 7",
                    line.trim(),
                    row.len()
                ));
                continue;
            };
            let read = row[0].split('`').nth(1).unwrap_or_default().to_string();
            let [a, b, c, d, e, f, g] = row;
            rows.push([read, a, b, c, d, e, f, g]);
        }
        rows
    }

    /// The tokens of `text` made of identifier, path and `::` characters.
    fn evidence_tokens(text: &str) -> impl Iterator<Item = &str> {
        text.split(|c: char| {
            !(c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.' | '/' | '-'))
        })
        .map(|token| token.trim_end_matches(['.', ':', ',', ';']))
        .filter(|token| !token.is_empty())
    }

    /// Whether `token` is a test path: `<module>(::<module>)*::tests::<name>`,
    /// every segment a lowercase identifier.
    fn is_test_path(token: &str) -> bool {
        let Some((module, name)) = token.split_once("::tests::") else {
            return false;
        };
        let ident = |segment: &str| {
            segment
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
                && segment
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        };
        !module.is_empty() && module.split("::").all(ident) && ident(name)
    }

    /// Every test path in `text`.
    fn test_paths_in(text: &str) -> Vec<String> {
        evidence_tokens(text)
            .filter(|token| is_test_path(token))
            .map(str::to_string)
            .collect()
    }

    /// Every `crates/<path>.rs:<line>` in `text`, as `(path, line)`.
    fn locations_in(text: &str) -> Vec<(String, usize)> {
        evidence_tokens(text)
            .filter(|token| token.starts_with("crates/"))
            .filter_map(|token| {
                let (path, line) = token.split_once(".rs:")?;
                let line = line.parse().ok()?;
                Some((format!("{path}.rs"), line))
            })
            .collect()
    }

    /// The lines of `source` before its first line that trims to `mod tests {`.
    fn non_test_part(source: &str) -> String {
        source
            .lines()
            .take_while(|line| line.trim() != "mod tests {")
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Why `test` does not resolve under `root`, or `None` when one of its
    /// module's files declares `fn <name>(` after its first `mod tests {` line.
    fn unresolved_test(root: &Path, test: &str) -> Option<String> {
        let (module, name) = test.split_once("::tests::")?;
        let relative = module.replace("::", "/");
        let mut seen = Vec::new();
        for krate in ["devflow-cli", "devflow-core"] {
            let path = format!("crates/{krate}/src/{relative}.rs");
            let file = root.join(&path);
            if !file.exists() {
                continue;
            }
            let source = match std::fs::read_to_string(&file) {
                Ok(source) => source,
                Err(err) => return Some(format!("test {test}: cannot read {path}: {err}")),
            };
            let declared = source
                .lines()
                .skip_while(|line| line.trim() != "mod tests {")
                .any(|line| line.contains(&format!("fn {name}(")));
            if declared {
                return None;
            }
            seen.push(path);
        }
        Some(if seen.is_empty() {
            format!("test {test}: no module file crates/devflow-{{cli,core}}/src/{relative}.rs")
        } else {
            format!(
                "test {test} is not declared as `fn {name}(` after `mod tests {{` in {}",
                seen.join(" or ")
            )
        })
    }

    /// One trace row's violations: its location, coverage and outcome cells,
    /// each citation resolved against `root`.
    fn supv01_row_violations(
        row: &[String; 8],
        complete: bool,
        root: &Path,
        violations: &mut Vec<String>,
    ) {
        let [read, _, location, _, _, _, covered, outcome] = row;
        let read = if read.is_empty() {
            "<unnamed>"
        } else {
            read.as_str()
        };
        let locations = locations_in(location);
        if locations.is_empty() {
            violations.push(format!(
                "`{read}`: Location cites no `crates/…/*.rs:<line>`"
            ));
        }
        let mut sources = Vec::new();
        let mut all_present = true;
        for (path, line) in &locations {
            let file = root.join(path);
            if !file.exists() {
                violations.push(format!("`{read}`: cited file {path} does not exist"));
                all_present = false;
                continue;
            }
            match std::fs::read_to_string(&file) {
                Ok(source) => {
                    let count = source.lines().count();
                    if *line == 0 || *line > count {
                        violations.push(format!(
                            "`{read}`: {path}:{line} is past the file's end ({count} lines)"
                        ));
                    }
                    sources.push(source);
                }
                Err(err) => {
                    violations.push(format!("`{read}`: cannot read {path}: {err}"));
                    all_present = false;
                }
            }
        }
        if all_present
            && !sources.is_empty()
            && !sources
                .iter()
                .any(|source| non_test_part(source).contains(read))
        {
            violations.push(format!(
                "`{read}`: no cited file names `{read}` in its non-test code"
            ));
        }

        let covered = covered.trim().trim_matches('`').trim();
        let pending = covered == "51-13";
        let gap = covered
            .strip_prefix("gap:")
            .is_some_and(|reason| !reason.trim().is_empty());
        if !pending && !gap {
            let tests: Vec<&str> = covered
                .split(',')
                .map(|test| test.trim().trim_matches('`'))
                .collect();
            if tests.iter().all(|test| is_test_path(test)) {
                for test in tests {
                    if let Some(why) = unresolved_test(root, test) {
                        violations.push(format!("`{read}`: {why}"));
                    }
                }
            } else {
                violations.push(format!(
                    "`{read}`: Covered by `{covered}` is neither a test path, `gap: <reason>` \
                     nor `51-13`"
                ));
            }
        }
        if outcome.trim().is_empty() {
            violations.push(format!("`{read}`: empty Outcome"));
        }
        if complete && (pending || outcome.trim().starts_with("pending")) {
            violations.push(format!("`{read}`: still pending (51-13) in complete mode"));
        }
    }

    /// The `[read, location, covered by, outcome]` rows a planted trace holds,
    /// rendered into the three 51-10 headings with the table's other cells
    /// filled.
    fn planted_trace(rows: &[[&str; 4]], conclusion: &str) -> String {
        let mut text = String::from("# SUPV-01 evidence\n\n## Trace\n\n");
        text.push_str(&format!("| {} |\n", SUPV01_COLUMNS.join(" | ")));
        text.push_str(&format!("|{}\n", "---|".repeat(SUPV01_COLUMNS.len())));
        for [read, location, covered, outcome] in rows {
            text.push_str(&format!(
                "| `{read}` | {location} | successor | not published | yes | {covered} | {outcome} |\n"
            ));
        }
        text.push_str(
            "\n## Experiments: publish wait and cron-arm read\n\nPlanted.\n\n\
             ## Never-silent findings from 51-10\n\nnone\n",
        );
        text.push_str(conclusion);
        text
    }

    /// A planted source tree: the three files the trace cites, each naming the
    /// reads that file really holds above its `mod tests {` line, with test
    /// fns after it; `above_tests_only` is declared only above it, and the
    /// `pipeline_launch.rs` stand-in names `held_liveness_holder` only inside
    /// its test module.
    fn planted_source_tree() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for (path, body) in [
            (
                "crates/devflow-cli/src/pipeline_launch.rs",
                "fn successor_runs_on() {}\nfn commit_pending_record() {}\nfn above_tests_only() {}\n\
                 mod tests {\n    fn planted_test() {}\n    const READS: &str = \"held_liveness_holder\";\n}\n",
            ),
            (
                "crates/devflow-cli/src/commands.rs",
                "fn remove_abandoned_liveness_file() {}\nfn recorded_live_socket() {}\n\
                 fn held_liveness_holder() {}\nfn pending_live_socket() {}\n\
                 mod tests {\n    fn commands_test() {}\n}\n",
            ),
            (
                "crates/devflow-core/src/monitor.rs",
                "fn wait_for_publish() {}\nmod tests {\n    fn monitor_test() {}\n}\n",
            ),
        ] {
            let file = root.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, body).unwrap();
        }
        root
    }

    const PL: &str = "crates/devflow-cli/src/pipeline_launch.rs";
    const CMDS: &str = "crates/devflow-cli/src/commands.rs";
    const MON: &str = "crates/devflow-core/src/monitor.rs";

    /// The well-formed trace-mode rows (b): every citation resolves in
    /// [`planted_source_tree`], and five rows are left to 51-13.
    fn planted_trace_rows() -> Vec<[String; 4]> {
        let pending = |read: &str, location: String| {
            [
                read.to_string(),
                location,
                "51-13".to_string(),
                "pending (51-13)".to_string(),
            ]
        };
        vec![
            [
                "wait_for_publish".to_string(),
                format!("{MON}:1"),
                "monitor::tests::monitor_test".to_string(),
                "refused".to_string(),
            ],
            pending("successor_runs_on", format!("{PL}:1")),
            pending("commit_pending_record", format!("{PL}:2")),
            pending("remove_abandoned_liveness_file", format!("{CMDS}:1")),
            [
                "recorded_live_socket".to_string(),
                format!("{CMDS}:2"),
                "commands::tests::commands_test, pipeline_launch::tests::planted_test".to_string(),
                "refused alike".to_string(),
            ],
            pending("held_liveness_holder", format!("{CMDS}:3")),
            pending("pending_live_socket", format!("{CMDS}:4")),
        ]
    }

    /// The complete-mode rows (c): every row a test path or a gap.
    fn planted_complete_rows() -> Vec<[String; 4]> {
        planted_trace_rows()
            .into_iter()
            .map(|[read, location, covered, outcome]| {
                if covered == "51-13" {
                    let covered = if read == "remove_abandoned_liveness_file" {
                        "gap: decides only a lock file's deletion".to_string()
                    } else {
                        "pipeline_launch::tests::planted_test".to_string()
                    };
                    [read, location, covered, "measured".to_string()]
                } else {
                    [read, location, covered, outcome]
                }
            })
            .collect()
    }

    fn render(rows: &[[String; 4]], conclusion: &str) -> String {
        let rows: Vec<[&str; 4]> = rows
            .iter()
            .map(|[a, b, c, d]| [a.as_str(), b.as_str(), c.as_str(), d.as_str()])
            .collect();
        planted_trace(&rows, conclusion)
    }

    const PLANTED_CONCLUSION: &str = "\n## Conclusion\n\nFailover arm: pipeline_launch::tests::planted_test.\n\
                                      Cron arm: commands::tests::commands_test.\n";

    /// The five further sections complete mode requires (51-13), planted with bodies.
    const PLANTED_COMPLETE_SECTIONS: &str = "\n## Experiments: post-save probe and pending-record lock probe\n\nPlanted.\n\
         \n## Coverage check\n\nPlanted.\n\n## What this does not establish\n\nPlanted.\n\
         \n## D-13: natural rate limit during the Phase 51 dogfood run\n\nPlanted.\n\
         \n## Backlog findings\n\nnone\n";

    /// `rows` rendered as a complete-mode text: the five further sections, then `conclusion`.
    fn render_complete(rows: &[[String; 4]], conclusion: &str) -> String {
        render(rows, &format!("{PLANTED_COMPLETE_SECTIONS}{conclusion}"))
    }

    /// `rows` with the row for `read` replaced by `edit` applied to it.
    fn with_row(
        rows: Vec<[String; 4]>,
        read: &str,
        edit: impl Fn(&mut [String; 4]),
    ) -> Vec<[String; 4]> {
        rows.into_iter()
            .map(|mut row| {
                if row[0] == read {
                    edit(&mut row);
                }
                row
            })
            .collect()
    }

    /// Assert `violations` is exactly one, containing every fragment.
    fn exactly_one(violations: &[String], fragments: &[&str], case: &str) {
        assert_eq!(violations.len(), 1, "{case}: {violations:#?}");
        for fragment in fragments {
            assert!(
                violations[0].contains(fragment),
                "{case}: `{fragment}` missing from {violations:#?}"
            );
        }
    }

    /// R2-10: the evidence checker reads rows, not headings, and resolves every
    /// citation. Planted texts against a planted source tree, never the real
    /// one; runs in every build.
    #[test]
    fn the_supv01_evidence_check_rejects_a_stub() {
        let tree = planted_source_tree();
        let root = tree.path();
        let check = |text: &str, complete: bool| supv01_evidence_violations(text, complete, root);

        // (a) The shape the former `rg -q` gate accepted: headings and bare identifiers.
        let stub = "## Trace\n\nsuccessor_runs_on remove_abandoned_liveness_file possibly_live_sockets\n\n\
                    ## Experiments: publish wait and cron-arm read\n\n## Never-silent findings from 51-10\n";
        let violations = check(stub, false);
        for read in SUPV01_REQUIRED_READS {
            assert!(
                violations
                    .iter()
                    .any(|v| v.contains(&format!("`{read}`")) && v.contains("no row")),
                "(a) `{read}` is reported as missing its row: {violations:#?}"
            );
        }

        // (b) Well formed, five rows left to 51-13, no conclusion.
        let trace = render(&planted_trace_rows(), "");
        assert_eq!(check(&trace, false), Vec::<String>::new(), "(b) trace mode");
        let violations = check(&trace, true);
        assert_eq!(violations.len(), 12, "(b) complete mode: {violations:#?}");
        for heading in SUPV01_COMPLETE_HEADINGS {
            assert!(
                violations
                    .iter()
                    .any(|v| v.contains(heading) && v.contains("heading")),
                "(b) the missing `{heading}` heading is reported: {violations:#?}"
            );
        }
        for read in [
            "successor_runs_on",
            "commit_pending_record",
            "remove_abandoned_liveness_file",
            "held_liveness_holder",
            "pending_live_socket",
        ] {
            assert!(
                violations
                    .iter()
                    .any(|v| v.contains(&format!("`{read}`")) && v.contains("pending")),
                "(b) `{read}` is reported pending: {violations:#?}"
            );
        }
        for label in SUPV01_CONCLUSION_LINES {
            assert!(
                violations
                    .iter()
                    .any(|v| v.contains(label.trim()) && v.contains("no line")),
                "(b) the missing `{label}` line is reported: {violations:#?}"
            );
        }

        // (c) Complete, every citation resolving.
        let complete_text = render_complete(&planted_complete_rows(), PLANTED_CONCLUSION);
        assert_eq!(
            check(&complete_text, false),
            Vec::<String>::new(),
            "(c) trace"
        );
        assert_eq!(
            check(&complete_text, true),
            Vec::<String>::new(),
            "(c) complete"
        );

        // (d) A Location without `:<line>`.
        let rows = with_row(planted_trace_rows(), "wait_for_publish", |row| {
            row[1] = MON.to_string();
        });
        exactly_one(
            &check(&render(&rows, ""), false),
            &["`wait_for_publish`", "Location"],
            "(d)",
        );

        // (e) A Covered by cell of free words.
        let rows = with_row(planted_trace_rows(), "wait_for_publish", |row| {
            row[2] = "the publish wait test".to_string();
        });
        exactly_one(
            &check(&render(&rows, ""), false),
            &["`wait_for_publish`", "Covered by"],
            "(e)",
        );

        // (f) A conclusion whose `Failover arm: ` line names no test path.
        let no_path = "\n## Conclusion\n\nFailover arm: it works.\n\
                       Cron arm: commands::tests::commands_test.\n";
        exactly_one(
            &check(&render_complete(&planted_complete_rows(), no_path), true),
            &["Failover arm", "no test path"],
            "(f)",
        );

        // (g) Fabricated: well formed in every cell, nothing resolving.
        let fabricated: Vec<[String; 4]> = SUPV01_REQUIRED_READS
            .iter()
            .map(|read| {
                [
                    (*read).to_string(),
                    "crates/x.rs:1".to_string(),
                    "pipeline_launch::tests::no_such_test".to_string(),
                    "measured".to_string(),
                ]
            })
            .collect();
        let fabricated_conclusion = "\n## Conclusion\n\nFailover arm: pipeline_launch::tests::no_such_test\n\
                                     Cron arm: pipeline_launch::tests::no_such_test\n";
        // Given the five further headings as well, so they cannot make it pass.
        let fabricated = render_complete(&fabricated, fabricated_conclusion);
        let trace_mode = check(&fabricated, false);
        assert_eq!(trace_mode.len(), 14, "(g) trace mode: {trace_mode:#?}");
        let complete_mode = check(&fabricated, true);
        assert_eq!(
            complete_mode.len(),
            16,
            "(g) complete mode: {complete_mode:#?}"
        );
        for read in SUPV01_REQUIRED_READS {
            for kind in ["does not exist", "no_such_test"] {
                assert_eq!(
                    trace_mode
                        .iter()
                        .filter(|v| v.contains(&format!("`{read}`")) && v.contains(kind))
                        .count(),
                    1,
                    "(g) `{read}` has one `{kind}` violation: {trace_mode:#?}"
                );
            }
        }
        for label in SUPV01_CONCLUSION_LINES {
            assert!(
                complete_mode
                    .iter()
                    .any(|v| v.contains(label.trim()) && v.contains("no_such_test")),
                "(g) the `{label}` line's test is unresolved: {complete_mode:#?}"
            );
        }

        // (h) A cited line past the file's last line.
        let rows = with_row(planted_trace_rows(), "wait_for_publish", |row| {
            row[1] = format!("{MON}:99");
        });
        exactly_one(
            &check(&render(&rows, ""), false),
            &["`wait_for_publish`", ":99", "past"],
            "(h)",
        );

        // (i) A test declared only above `mod tests {`.
        let rows = with_row(planted_trace_rows(), "wait_for_publish", |row| {
            row[2] = "pipeline_launch::tests::above_tests_only".to_string();
        });
        exactly_one(
            &check(&render(&rows, ""), false),
            &["`wait_for_publish`", "above_tests_only"],
            "(i)",
        );

        // (j) The only cited file exists but never names the read.
        let rows = with_row(planted_trace_rows(), "wait_for_publish", |row| {
            row[1] = format!("{CMDS}:1");
        });
        exactly_one(
            &check(&render(&rows, ""), false),
            &["`wait_for_publish`", "names"],
            "(j)",
        );

        // (k) The only cited file names the read only inside its test module.
        let rows = with_row(planted_trace_rows(), "held_liveness_holder", |row| {
            row[1] = format!("{PL}:1");
        });
        exactly_one(
            &check(&render(&rows, ""), false),
            &["`held_liveness_holder`", "names"],
            "(k)",
        );

        // (k) in complete mode: the same row in an otherwise complete text.
        let rows = with_row(planted_complete_rows(), "held_liveness_holder", |row| {
            row[1] = format!("{PL}:1");
        });
        exactly_one(
            &check(&render_complete(&rows, PLANTED_CONCLUSION), true),
            &["`held_liveness_holder`", "names"],
            "(k) complete",
        );

        // (l) A complete text missing `## Coverage check`.
        let without_coverage = complete_text.replace("\n## Coverage check\n\nPlanted.\n", "");
        assert_ne!(
            without_coverage, complete_text,
            "(l) the heading was removed"
        );
        exactly_one(
            &check(&without_coverage, true),
            &["## Coverage check", "heading"],
            "(l)",
        );

        // (m) A complete text whose conclusion has no `Cron arm: ` line.
        let no_cron = "\n## Conclusion\n\nFailover arm: pipeline_launch::tests::planted_test.\n";
        exactly_one(
            &check(&render_complete(&planted_complete_rows(), no_cron), true),
            &["Cron arm", "no line"],
            "(m)",
        );
    }

    /// R2-10 on the real file: `51-SUPV01-EVIDENCE.md`'s trace rows are
    /// complete and every citation resolves against the workspace root.
    #[test]
    #[ignore = "reads Phase 51's .planning evidence file, which develop and main do not carry; the phase gate runs it with --run-ignored only"]
    fn the_supv01_evidence_trace_rows_are_complete() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = manifest.join("../..");
        let path = root.join(".planning/phases/51-rate-limit-agent-failover/51-SUPV01-EVIDENCE.md");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
        let violations = supv01_evidence_violations(&text, false, &root);
        assert!(violations.is_empty(), "{}: {violations:#?}", path.display());
    }

    /// R2-10 (51-13) on the real file, complete mode: no row is pending, every outcome
    /// is filled, every heading 51-13 adds is there, both conclusion lines name a test
    /// path, and every citation resolves against the workspace root.
    #[test]
    #[ignore = "reads Phase 51's .planning evidence file, which develop and main do not carry; the phase gate runs it with --run-ignored only"]
    fn the_supv01_evidence_is_complete() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = manifest.join("../..");
        let path = root.join(".planning/phases/51-rate-limit-agent-failover/51-SUPV01-EVIDENCE.md");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
        let violations = supv01_evidence_violations(&text, true, &root);
        assert!(violations.is_empty(), "{}: {violations:#?}", path.display());
    }

    // ---- 51-13: the post-save successor probe answered Gone (D-12, B-2, R2-8) ----

    // ---- 52-32: resume and takeover decide arming the same way ----

    /// A `claude` stub that prints a rate-limit envelope whose retry time is long
    /// past, so an armed timer would answer the gate at once.
    fn past_reset_claude_script() -> String {
        "#!/bin/sh\ncase \"$1\" in --version) exit 0 ;; esac\n\
         printf '%s\\n' '{\"type\":\"result\",\"subtype\":\"error_rate_limit\",\"retry_after\":\"1700000000\"}'\n\
         exit 0\n"
            .to_string()
    }

    /// Run `name` in a hermetic child whose `PATH` holds [`past_reset_claude_script`]
    /// as `claude`, with a 20 s gate timeout so no waiting runner outlives the test by
    /// long. `true` in the parent,
    /// whose work is done.
    fn parent_of_a_past_reset_claude_child(name: &str) -> bool {
        if devflow_core::test_support::in_child_test(name) {
            return false;
        }
        let path_dir = agent_free_dir_with_agent_stub("claude");
        let stub = path_dir.path().join("claude");
        devflow_core::test_support::write_executable(&stub, &past_reset_claude_script());
        let output = crate::test_support::run_hermetic_test_in_child(
            name,
            path_dir.path(),
            &[("DEVFLOW_GATE_TIMEOUT_SECS", std::ffi::OsStr::new("20"))],
        );
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, name);
        true
    }

    /// A Code-stage Claude run of `phase` at `root`, Supervise, with a recorded
    /// `Confirmed` canary and `used` as its automatic-relaunch flag, saved.
    fn save_rate_limit_run(root: &Path, phase: PhaseId, used: bool) -> State {
        init_repo(root);
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.verification_baseline_captured = true;
        state.stage = Stage::Code;
        state.canary = Some(canary::CanaryOutcome::Confirmed);
        state.rate_limit_auto_relaunch_used = used;
        workflow::save_state(&state).unwrap();
        state
    }

    /// The phase's open Code gate file, once it exists (bounded).
    fn the_open_code_gate(root: &Path, phase: PhaseId) -> devflow_core::gates::GateFile {
        assert!(
            poll_until(HANDOFF_STEP_WAIT, || {
                crate::pipeline_gate::read_gate_file(root, phase, Stage::Code).is_some()
            }),
            "no Code gate opened; events:\n{}",
            std::fs::read_to_string(devflow_core::events::events_path(root)).unwrap_or_default()
        );
        crate::pipeline_gate::read_gate_file(root, phase, Stage::Code).unwrap()
    }

    /// How long a row watches for a timer that must not fire.
    const NO_TIMER_WITHIN: Duration = Duration::from_secs(3);

    /// Assert the run at `root` waits at a rate-limit gate with its not-before
    /// time recorded and no timer: the arming function says so over the state
    /// and gate on disk, and over a bounded wait the timer never fires and
    /// nothing launches beyond `launches`.
    fn assert_waits_with_no_timer(root: &Path, phase: PhaseId, launches: usize, row: &str) {
        let gate = the_open_code_gate(root, phase);
        assert_eq!(
            gate.gate_kind,
            Some(devflow_core::gates::GateKind::RateLimit),
            "{row}: {gate:?}"
        );
        assert!(gate.not_before.is_some(), "{row}: not_before is recorded");
        std::thread::sleep(NO_TIMER_WITHIN);
        let state = workflow::load_state(root, phase).unwrap();
        assert!(
            state.rate_limit_auto_relaunch_used,
            "{row}: the flag stays spent"
        );
        assert_eq!(
            crate::pipeline_gate::rate_limit_timer_deadline(&state, &gate),
            None,
            "{row}: no timer is armed"
        );
        assert!(
            events_named(root, "rate_limit_timer_fired").is_empty(),
            "{row}: the timer never fired"
        );
        assert!(
            events_named(root, "gate_resolved").is_empty(),
            "{row}: nothing answered the gate"
        );
        assert_eq!(stage_launched_count(root, phase), launches, "{row}");
        assert!(
            crate::pipeline_gate::read_gate_file(root, phase, Stage::Code).is_some(),
            "{row}: the gate is still open"
        );
    }

    /// Wait, bounded, until the timer has answered `root`'s gate.
    fn assert_the_timer_answers(root: &Path, row: &str) {
        assert!(
            poll_until(HANDOFF_STEP_WAIT, || {
                events_named(root, "rate_limit_timer_fired")
                    .iter()
                    .any(|event| event["outcome"] == "answered")
            }),
            "{row}: the armed timer never answered; events:\n{}",
            std::fs::read_to_string(devflow_core::events::events_path(root)).unwrap_or_default()
        );
    }

    /// D-27.3 / D-38: a resume after the automatic relaunch was used does not
    /// re-arm it: the denied relaunch opens the gate with its not-before time
    /// and no timer. The same after a stop (`stopped` with a reason, as `devflow
    /// stop` leaves it) and then a resume. Control: the same resume over a run
    /// whose flag is still false arms the timer, which answers the gate.
    #[test]
    fn resume_does_not_rearm_the_auto_relaunch() {
        const NAME: &str = "pipeline_launch::tests::resume_does_not_rearm_the_auto_relaunch";
        if parent_of_a_past_reset_claude_child(NAME) {
            return;
        }
        for (offset, (stopped, used)) in [(false, true), (true, true), (false, false)]
            .into_iter()
            .enumerate()
        {
            let row = format!("stopped {stopped}, flag used {used}");
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let phase = PhaseId::new(5160 + u32::try_from(offset).unwrap());
            let mut state = save_rate_limit_run(root, phase, used);
            if stopped {
                state.stopped = true;
                state.stop_reason = Some("stopped by devflow stop".to_string());
                workflow::save_state(&state).unwrap();
            }
            // The resumed stage's denial and gate happen in the runner the resume launches.
            crate::service::double::set_full_runner(true);
            let result = resume(root, phase, None);
            let _runners = crate::service::double::LaunchedRunners;
            result.unwrap();
            if used {
                assert_waits_with_no_timer(root, phase, 1, &row);
            } else {
                assert_the_timer_answers(root, &row);
            }
        }
    }

    // ---- 52.2-05: the carried stop orderings, on the runner ----

    /// The release path `test_hold` waits on, from `DEVFLOW_TEST_HOLD`.
    fn hold_release_path() -> Option<PathBuf> {
        let hold = std::env::var(HOLD_ENV).ok()?;
        let (_, path) = hold.split_once(':')?;
        Some(PathBuf::from(path))
    }

    /// The `claude` stub a runner stop-ordering child runs: it answers `--version` and
    /// otherwise prints `marker` and exits 0.
    fn runner_claude_dir(marker: &str) -> tempfile::TempDir {
        let path_dir = agent_free_dir_with_agent_stub("claude");
        std::fs::write(
            path_dir.path().join("claude"),
            format!(
                "#!/bin/sh\ncase \"$1\" in --version) exit 0 ;; esac\nprintf '%s\\n' '{marker}'\n"
            ),
        )
        .unwrap();
        path_dir
    }

    /// The repo a runner stop-ordering child runs in: `repo` beside its hold's release
    /// file, which the parent owns.
    fn runner_child_root() -> PathBuf {
        let release = hold_release_path().expect("the parent names the hold");
        release.parent().expect("a hold dir").join("repo")
    }

    /// The child half of a runner stop-ordering test: a Claude/Supervise state at `stage`
    /// in [`runner_child_root`], run by [`run_runner`], which must return `expected`.
    fn run_runner_in_stop_child(phase: PhaseId, stage: Stage, expected: i32, what: &str) {
        let root = runner_child_root();
        std::fs::create_dir_all(&root).unwrap();
        init_repo(&root);
        std::fs::write(root.join(".gitignore"), ".devflow/\n").unwrap();
        let git = |args: &[&str]| {
            let output = devflow_core::test_support::git_command(&root)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
        };
        git(&["add", ".gitignore"]);
        git(&["commit", "-q", "-m", "runner stop fixture"]);
        crate::test_support::phase_dir_fixture(&root, phase);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Supervise, root.clone());
        state.stage = stage;
        state.verification_baseline_captured = true;
        // A stub `claude` cannot answer the stream launch's canary.
        state.canary = Some(canary::CanaryOutcome::Confirmed);
        state.stop_until = None;
        // #531: every launched run carries a launch id, which a stop intent names.
        state.launch_id = Some(devflow_core::liveness::new_launch_id());
        workflow::save_state(&state).unwrap();
        let code = run_runner(&root, phase).expect("the runner returns an exit code");
        let events =
            std::fs::read_to_string(devflow_core::events::events_path(&root)).unwrap_or_default();
        assert_eq!(
            code, expected,
            "{what}: the runner's exit code; events:\n{events}"
        );
    }

    /// The parent half of a runner stop-ordering test: run `name` in a hermetic child
    /// whose `claude` prints `marker`, with GSD answering `gsd` and `DEVFLOW_TEST_HOLD` at
    /// `hold`. With `approve`, approve the Validate gate once it opens. Once the hold is
    /// reached, SIGTERM the child (the runner) and release it; return the hold dir, the
    /// child's repo root once the child passed, and `phase`'s `stage_launched` count
    /// read when the hold was reached (before the SIGTERM).
    fn run_runner_stop_child(
        name: &str,
        phase: PhaseId,
        hold: &str,
        marker: &str,
        gsd: &[devflow_core::gsd_reader::GsdStatus],
        approve: Option<PhaseId>,
    ) -> (tempfile::TempDir, PathBuf, usize) {
        run_runner_stop_child_with(
            name,
            phase,
            hold,
            marker,
            gsd,
            approve,
            &StopChildExtras::default(),
        )
    }

    /// What [`run_runner_stop_child_with`] adds to [`run_runner_stop_child`].
    struct StopChildExtras<'a> {
        /// Appended to the runner child's environment (a test-only fault seam, for one).
        env: &'a [(&'a str, &'a std::ffi::OsStr)],
        /// Called once with the child's repo root after the hold is reached and before
        /// the SIGTERM (to take the state write lock, for one).
        at_hold: Option<&'a dyn Fn(&Path)>,
        /// How long the child may take to exit after the stop.
        exit_within: Duration,
        /// #531: when false (the default), record a stop intent for the child's launch
        /// before the SIGTERM and keep it until the child exits, as `devflow stop` does;
        /// when true, send the SIGTERM with no intent, a stop no `devflow stop` sent.
        unasked: bool,
        /// #269: when true, run `at_hold` at the hold, send no SIGTERM and record no
        /// stop intent, release the hold with `go` rather than `stop`, and skip the
        /// `release.stop-seen` check (`test_hold` waits on a `stop` release until the
        /// run's token reads set, which with no SIGTERM it never does).
        no_signal: bool,
    }

    impl Default for StopChildExtras<'_> {
        fn default() -> Self {
            Self {
                env: &[],
                at_hold: None,
                exit_within: HANDOFF_STEP_WAIT,
                unasked: false,
                no_signal: false,
            }
        }
    }

    /// [`run_runner_stop_child`] with `extras`: env appended to the runner child's,
    /// a hook run at the hold, and the bound on the child's exit after the stop.
    fn run_runner_stop_child_with(
        name: &str,
        phase: PhaseId,
        hold: &str,
        marker: &str,
        gsd: &[devflow_core::gsd_reader::GsdStatus],
        approve: Option<PhaseId>,
        extras: &StopChildExtras,
    ) -> (tempfile::TempDir, PathBuf, usize) {
        let path_dir = runner_claude_dir(marker);
        let hold_dir = tempfile::Builder::new()
            .prefix("dfh")
            .tempdir_in("/tmp")
            .unwrap();
        let release = hold_dir.path().join("release");
        let root = hold_dir.path().join("repo");
        let gsd_dir = tempfile::tempdir().unwrap();
        let home = gsd_dir.path().join("home");
        let replies: Vec<&str> = gsd.iter().map(|status| gsd_says(*status)).collect();
        devflow_core::test_support::plant_gsd_run_stub(
            &home,
            &replies,
            &gsd_dir.path().join("logs"),
        );
        let cache = hermetic_cache_dir();
        let hold_value = std::ffi::OsString::from(format!("{hold}:{}", release.display()));
        let mut env: Vec<(&str, &std::ffi::OsStr)> = vec![
            ("DEVFLOW_CACHE_DIR", cache.path().as_os_str()),
            (HOLD_ENV, hold_value.as_os_str()),
            ("DEVFLOW_GATE_TIMEOUT_SECS", std::ffi::OsStr::new("120")),
            (crate::test_support::TEST_GSD_HOME_ENV, home.as_os_str()),
        ];
        env.extend_from_slice(extras.env);
        let mut child =
            devflow_core::test_support::spawn_test_in_child(name, path_dir.path(), &env);
        let events = || {
            std::fs::read_to_string(devflow_core::events::events_path(&root)).unwrap_or_default()
        };
        let fail = |child: &mut std::process::Child, why: String| -> ! {
            let _ = child.kill();
            let output = killed_child_output(child);
            panic!("{why}; events:\n{}\n{output}", events());
        };
        if let Some(phase) = approve {
            let gate = devflow_core::gates::Gates::gate_path(&root, phase, Stage::Validate);
            if !poll_until(HANDOFF_STEP_WAIT, || gate.exists()) {
                fail(&mut child, "the Validate gate never opened".to_string());
            }
            answer_open_gate(&root, phase, Stage::Validate, &gate_response(true, None)).unwrap();
        }
        let held = hold_dir.path().join("release.held");
        if !poll_until(TEST_HOLD_WAIT, || held.exists()) {
            fail(&mut child, format!("the hold was never reached: {hold}"));
        }
        let launched_at_hold = stage_launched_count(&root, phase);
        if let Some(at_hold) = extras.at_hold {
            at_hold(&root);
        }
        // #531: the call `stop_report` makes before its unit stop, kept until the child
        // exits as `stop_report` keeps it until the unit is down.
        let intent = (!extras.unasked && !extras.no_signal)
            .then(|| crate::stop_record::record_stop_intent(&root, phase));
        if !extras.no_signal {
            let pid = libc::pid_t::try_from(child.id()).expect("a pid_t");
            // SAFETY: a plain kill(2) on the child this test spawned and has not reaped.
            assert_eq!(
                unsafe { libc::kill(pid, libc::SIGTERM) },
                0,
                "SIGTERM the runner"
            );
        }
        // Release with `stop`: the held runner returns only once its stop token reads
        // set. Published by rename, so the hold never reads a created-but-empty file.
        // With no signal, `go` releases it at once.
        let staged = hold_dir.path().join("release.tmp");
        std::fs::write(&staged, if extras.no_signal { "go" } else { "stop" }).unwrap();
        std::fs::rename(&staged, &release).unwrap();
        if !poll_until(extras.exit_within, || {
            child.try_wait().is_ok_and(|status| status.is_some())
        }) {
            fail(
                &mut child,
                format!(
                    "the runner did not exit after the stop, within {:?}",
                    extras.exit_within
                ),
            );
        }
        let output = child
            .wait_with_output()
            .expect("collect the child's output");
        drop(intent);
        assert!(
            extras.no_signal || hold_dir.path().join("release.stop-seen").exists(),
            "the held runner never saw its stop token set; events:\n{}",
            events()
        );
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, name);
        (hold_dir, root, launched_at_hold)
    }

    /// A killed child's output, for a failure message.
    fn killed_child_output(child: &mut std::process::Child) -> String {
        use std::io::Read as _;
        let _ = child.wait();
        let mut text = String::new();
        if let Some(stdout) = child.stdout.as_mut() {
            let _ = stdout.read_to_string(&mut text);
        }
        if let Some(stderr) = child.stderr.as_mut() {
            let _ = stderr.read_to_string(&mut text);
        }
        text
    }

    /// The marker a Validate stub prints: a passing turn with a PASS verdict.
    const RUNNER_PASS_MARKER: &str = r#"DEVFLOW_RESULT: {"status":"success","verdict":"pass"}"#;

    /// D-05, carried from `a_stop_after_a_gate_answer_loses_to_a_permitted_finish`'s
    /// control: a stop that lands at `after_commit`, the Validate approve committed and
    /// not applied, when the approve's fresh read permits no finish (`gaps_found`),
    /// stops the run unfinished: one stop event, no further stage launched, and the
    /// runner exits with STOPPED_EXIT_CODE.
    #[test]
    fn a_stop_after_gate_approval_is_recorded_as_stopped() {
        const NAME: &str =
            "pipeline_launch::tests::a_stop_after_gate_approval_is_recorded_as_stopped";
        let phase = PhaseId::new(5051);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(
                phase,
                Stage::Validate,
                STOPPED_EXIT_CODE,
                "stop not recorded",
            );
            return;
        }
        use devflow_core::gsd_reader::GsdStatus;
        let (_hold, root, _) = run_runner_stop_child(
            NAME,
            phase,
            "after_commit",
            RUNNER_PASS_MARKER,
            &[GsdStatus::Passed, GsdStatus::GapsFound],
            Some(phase),
        );
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        assert!(
            state.stopped && !state.finished,
            "stop not recorded: {state:?}"
        );
        assert!(
            events_named(&root, "workflow_finished").is_empty(),
            "stop not recorded: the run finished"
        );
        let stops = events_named(&root, "advance_stopped").len()
            + events_named(&root, "runner_stopped").len();
        assert_eq!(
            (stops, stage_launched_count(&root, phase)),
            (1, 1),
            "stop not recorded once, or a stage launched after it; events:\n{}",
            std::fs::read_to_string(devflow_core::events::events_path(&root)).unwrap_or_default()
        );
    }

    /// D-05, carried from `a_stop_after_a_gate_answer_loses_to_a_permitted_finish`: the
    /// same late stop at `after_commit` on a Validate approve whose finish is permitted
    /// (a fresh `passed`) loses to the finish. The run reads finished with the finish's
    /// reason, one `workflow_finished` `{"reason":"finished","stage":"validate","shipped":false}`, no stop is
    /// written, and the runner exits 0.
    #[test]
    fn a_permitted_finish_wins_over_a_late_stop() {
        const NAME: &str = "pipeline_launch::tests::a_permitted_finish_wins_over_a_late_stop";
        let phase = PhaseId::new(5052);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(phase, Stage::Validate, 0, "finished run read stopped");
            return;
        }
        use devflow_core::gsd_reader::GsdStatus;
        let (_hold, root, _) = run_runner_stop_child(
            NAME,
            phase,
            "after_commit",
            RUNNER_PASS_MARKER,
            &[GsdStatus::Passed, GsdStatus::Passed],
            Some(phase),
        );
        let state = workflow::load_state(&root, phase).expect("a finished run keeps its state");
        assert!(
            state.stopped && state.finished,
            "finished run read stopped: {state:?}"
        );
        assert_eq!(
            state.stop_reason.as_deref(),
            Some(crate::pipeline_gate::FINISHED_STOP_REASON),
            "finished run read stopped"
        );
        let finished = events_named(&root, "workflow_finished");
        assert_eq!(finished.len(), 1, "{finished:?}");
        assert_eq!(finished[0]["reason"], "finished", "{}", finished[0]);
        assert_eq!(finished[0]["shipped"], false, "{}", finished[0]);
        assert!(
            events_named(&root, "advance_stopped").is_empty()
                && events_named(&root, "runner_stopped").is_empty(),
            "finished run read stopped: a stop was written"
        );
    }

    /// D-32, D-02 (#269): a `stopped` flag written by hand through
    /// `workflow::update_state` (not `devflow stop`, no signal) while the Validate approve
    /// is committed and not applied (`after_commit`), with the approve's fresh read
    /// permitting no finish (`gaps_found`), launches no further stage: the run reads
    /// stopped with the hand-written reason kept, one `runner_stopped` carries it, and the
    /// runner exits with STOPPED_EXIT_CODE.
    #[test]
    fn a_hand_written_stop_after_gate_approval_launches_no_stage() {
        const NAME: &str =
            "pipeline_launch::tests::a_hand_written_stop_after_gate_approval_launches_no_stage";
        const REASON: &str = "hand-written stop (#269)";
        let phase = PhaseId::new(5871);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(
                phase,
                Stage::Validate,
                STOPPED_EXIT_CODE,
                "a hand-written stop",
            );
            return;
        }
        use devflow_core::gsd_reader::GsdStatus;
        let write_stop = |root: &Path| {
            workflow::update_state(root, phase, |state| {
                state.stopped = true;
                state.stop_reason = Some(REASON.to_string());
                Ok::<_, workflow::WorkflowError>(())
            })
            .expect("write the stop by hand");
        };
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "after_commit",
            RUNNER_PASS_MARKER,
            &[GsdStatus::Passed, GsdStatus::GapsFound],
            Some(phase),
            &StopChildExtras {
                at_hold: Some(&write_stop),
                no_signal: true,
                ..StopChildExtras::default()
            },
        );
        let events = || {
            std::fs::read_to_string(devflow_core::events::events_path(&root)).unwrap_or_default()
        };
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        assert!(
            state.stopped && !state.finished,
            "the hand-written stop did not hold: {state:?}"
        );
        assert_eq!(
            state.stop_reason.as_deref(),
            Some(REASON),
            "the hand-written reason was overwritten"
        );
        assert_eq!(
            stage_launched_count(&root, phase),
            1,
            "a stage launched after the approve over a hand-written stop; events:\n{}",
            events()
        );
        assert!(
            events_named(&root, "runner_advance_failed").is_empty(),
            "the advance failed; events:\n{}",
            events()
        );
        let open: Vec<Stage> = [Stage::Plan, Stage::Code, Stage::Validate]
            .into_iter()
            .filter(|stage| devflow_core::gates::Gates::gate_path(&root, phase, *stage).exists())
            .collect();
        assert!(
            open.is_empty(),
            "gates open: {open:?}; events:\n{}",
            events()
        );
        let stopped = events_named(&root, "runner_stopped");
        assert_eq!(stopped.len(), 1, "{stopped:?}");
        assert_eq!(stopped[0]["reason"], REASON, "{}", stopped[0]);
    }

    /// D-05, carried from `a_stop_during_advance_stops_at_the_next_safe_point_and_launches_nothing`:
    /// a stop that lands at `before_runner_stage`, after Plan's advance handed Code back and
    /// before the runner begins it, starts no Code agent (no second `stage_launched`), and
    /// the run reads stopped.
    #[test]
    fn a_stop_during_the_next_stage_launch_is_recorded_as_stopped() {
        const NAME: &str =
            "pipeline_launch::tests::a_stop_during_the_next_stage_launch_is_recorded_as_stopped";
        let phase = PhaseId::new(5053);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(phase, Stage::Plan, STOPPED_EXIT_CODE, "stop not recorded");
            return;
        }
        let (_hold, root, _) = run_runner_stop_child(
            NAME,
            phase,
            "before_runner_stage",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
        );
        assert_eq!(
            stage_launched_count(&root, phase),
            1,
            "the next stage launched after a stop"
        );
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        assert!(
            state.stopped && !state.finished,
            "stop not recorded: {state:?}"
        );
        assert_eq!(
            events_named(&root, "runner_stopped").len(),
            1,
            "stop not recorded: no runner_stopped event"
        );
    }

    /// #527 (D-08): a stop the runner cannot write into the state (the stop write fails
    /// through D-34's `DEVFLOW_TEST_FAIL_STOP_WRITE` seam) does not exit
    /// STOPPED_EXIT_CODE, the unit's clean stop: the runner exits
    /// STOP_UNRECORDED_EXIT_CODE, the state does not read stopped, no `runner_stopped`
    /// is written, and one `runner_stop_unrecorded` names the write's error.
    #[test]
    fn a_stop_the_runner_cannot_record_exits_non_zero() {
        const NAME: &str = "pipeline_launch::tests::a_stop_the_runner_cannot_record_exits_non_zero";
        let phase = PhaseId::new(5806);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(
                phase,
                Stage::Plan,
                crate::stop_record::STOP_UNRECORDED_EXIT_CODE,
                "an unrecorded stop exited 143",
            );
            return;
        }
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "before_runner_stage",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
            &StopChildExtras {
                env: &[("DEVFLOW_TEST_FAIL_STOP_WRITE", std::ffi::OsStr::new("1"))],
                ..StopChildExtras::default()
            },
        );
        let events =
            std::fs::read_to_string(devflow_core::events::events_path(&root)).unwrap_or_default();
        let state = workflow::load_state(&root, phase).expect("the run keeps its state");
        assert!(
            !state.stopped,
            "a failed stop write still reads stopped: {state:?}"
        );
        assert!(
            events_named(&root, "runner_stopped").is_empty(),
            "an unrecorded stop wrote runner_stopped; events:\n{events}"
        );
        let unrecorded = events_named(&root, "runner_stop_unrecorded");
        assert_eq!(
            unrecorded.len(),
            1,
            "no runner_stop_unrecorded event; events:\n{events}"
        );
        assert!(
            unrecorded[0]["error"]
                .as_str()
                .is_some_and(|error| error.contains("DEVFLOW_TEST_FAIL_STOP_WRITE")),
            "the event does not name the write's error: {}",
            unrecorded[0]
        );
        assert_eq!(
            stage_launched_count(&root, phase),
            1,
            "the next stage launched after a stop"
        );
    }

    /// A thread of this test process holding `phase`'s state write lock in `root`
    /// (#397). flock locks belong to the open file description, so it conflicts with a
    /// runner child's write; the parent spawns nothing while it holds the lock.
    struct StateLockHolder {
        release: std::sync::mpsc::Sender<()>,
        thread: std::thread::JoinHandle<()>,
    }

    impl StateLockHolder {
        /// Take the lock with `workflow::update_state_with`, writing nothing, and keep it
        /// until released or until `at_most` has passed since it was taken. Returns once
        /// the lock is held.
        fn take(root: &Path, phase: PhaseId, at_most: Duration) -> Self {
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
            let (release, release_rx) = std::sync::mpsc::channel::<()>();
            let root = root.to_path_buf();
            let thread = std::thread::spawn(move || {
                workflow::update_state_with(&root, phase, |_| {
                    ready_tx.send(()).expect("the test waits for the holder");
                    let _ = release_rx.recv_timeout(at_most);
                    Ok::<_, workflow::WorkflowError>((None, ()))
                })
                .expect("the holder's locked call");
            });
            ready_rx
                .recv_timeout(Duration::from_secs(10))
                .expect("the holder never took the state write lock");
            Self { release, thread }
        }

        /// Whether the holder still holds the lock.
        fn holding(&self) -> bool {
            !self.thread.is_finished()
        }

        /// Release the lock and join the holder.
        fn release(self) {
            let _ = self.release.send(());
            self.thread.join().expect("the holder thread panicked");
        }
    }

    /// #397 (D-07): a runner SIGTERMed while another process holds the phase's state
    /// write lock past the unit's kill deadline exits within `TIMEOUT_STOP_SEC` of the
    /// stop with STOP_UNRECORDED_EXIT_CODE, so the unit fails and `OnFailure=` fires.
    /// The state is not written past the holder (no lock bypass), no `runner_stopped`
    /// is written, and one `runner_stop_unrecorded` names the held write lock.
    #[test]
    fn a_stop_under_a_held_state_lock_ends_before_the_kill_deadline() {
        const NAME: &str =
            "pipeline_launch::tests::a_stop_under_a_held_state_lock_ends_before_the_kill_deadline";
        let phase = PhaseId::new(5811);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(
                phase,
                Stage::Plan,
                crate::stop_record::STOP_UNRECORDED_EXIT_CODE,
                "a stop under a held lock",
            );
            return;
        }
        let holder = std::cell::RefCell::new(None);
        let at_hold = |root: &Path| {
            *holder.borrow_mut() = Some(StateLockHolder::take(
                root,
                phase,
                crate::service::UNIT_STOP_WAIT,
            ));
        };
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "before_runner_stage",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
            &StopChildExtras {
                at_hold: Some(&at_hold),
                exit_within: crate::service::TIMEOUT_STOP_SEC,
                ..StopChildExtras::default()
            },
        );
        let holder = holder.take().expect("the hold took the lock");
        assert!(
            holder.holding(),
            "the holder let go before the runner exited"
        );
        holder.release();
        let events =
            std::fs::read_to_string(devflow_core::events::events_path(&root)).unwrap_or_default();
        let state = workflow::load_state(&root, phase).expect("the run keeps its state");
        assert!(
            !state.stopped,
            "the stop was written past the held lock: {state:?}"
        );
        assert!(
            events_named(&root, "runner_stopped").is_empty(),
            "an unrecorded stop wrote runner_stopped; events:\n{events}"
        );
        let unrecorded = events_named(&root, "runner_stop_unrecorded");
        assert_eq!(
            unrecorded.len(),
            1,
            "no runner_stop_unrecorded event; events:\n{events}"
        );
        assert!(
            unrecorded[0]["error"]
                .as_str()
                .is_some_and(|error| error.contains("state write lock is still held")),
            "the event does not name the held write lock: {}",
            unrecorded[0]
        );
    }

    /// Replace the run's `.devflow/events.jsonl` in `root` with a directory, so no event
    /// can be appended. A directory, not a permission bit, so this holds as root too.
    fn make_the_event_log_unwritable(root: &Path) {
        let log = devflow_core::events::events_path(root);
        match std::fs::remove_file(&log) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => panic!("remove {}: {err}", log.display()),
        }
        std::fs::create_dir(&log).unwrap();
    }

    /// #397 (REVIEWS finding 11): the record is best-effort, the exit is not. A stop
    /// under a held state write lock whose `events.jsonl` also takes no append is
    /// recorded nowhere on disk, and the runner still exits STOP_UNRECORDED_EXIT_CODE
    /// in time, never the clean stop's 143.
    #[test]
    fn a_stop_recorded_nowhere_still_exits_non_zero() {
        const NAME: &str = "pipeline_launch::tests::a_stop_recorded_nowhere_still_exits_non_zero";
        let phase = PhaseId::new(5818);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(
                phase,
                Stage::Plan,
                crate::stop_record::STOP_UNRECORDED_EXIT_CODE,
                "a stop recorded nowhere exited 143",
            );
            return;
        }
        let holder = std::cell::RefCell::new(None);
        let at_hold = |root: &Path| {
            *holder.borrow_mut() = Some(StateLockHolder::take(
                root,
                phase,
                crate::service::UNIT_STOP_WAIT,
            ));
            make_the_event_log_unwritable(root);
        };
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "before_runner_stage",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
            &StopChildExtras {
                at_hold: Some(&at_hold),
                exit_within: crate::service::TIMEOUT_STOP_SEC,
                ..StopChildExtras::default()
            },
        );
        let holder = holder.take().expect("the hold took the lock");
        assert!(
            holder.holding(),
            "the holder let go before the runner exited"
        );
        holder.release();
        let state = workflow::load_state(&root, phase).expect("the run keeps its state");
        assert!(
            !state.stopped,
            "the stop was written past the held lock: {state:?}"
        );
        assert!(
            devflow_core::events::events_path(&root).is_dir(),
            "the event log is no longer the directory that refuses appends"
        );
    }

    /// #397 (REVIEWS finding 11): a stop the state records exits 143 even when its
    /// `runner_stopped` event cannot be appended; the state is the record.
    #[test]
    fn a_recorded_stop_with_an_unwritable_event_log_still_exits_143() {
        const NAME: &str =
            "pipeline_launch::tests::a_recorded_stop_with_an_unwritable_event_log_still_exits_143";
        let phase = PhaseId::new(5819);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(
                phase,
                Stage::Plan,
                STOPPED_EXIT_CODE,
                "a recorded stop with no event exited non-zero",
            );
            return;
        }
        let at_hold = |root: &Path| make_the_event_log_unwritable(root);
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "before_runner_stage",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
            &StopChildExtras {
                at_hold: Some(&at_hold),
                ..StopChildExtras::default()
            },
        );
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        assert!(state.stopped, "the stop was not recorded: {state:?}");
        assert_eq!(
            state.stop_reason,
            Some(runner_stop_reason(Some(StopSource::Signal(libc::SIGTERM)))),
            "{state:?}"
        );
    }

    /// #397 (REVIEWS pi 8): lock contention shorter than STOP_RECORD_WAIT does not read
    /// as an unrecorded stop. A holder that releases the state write lock 400 ms
    /// (`STOP_RECORD_WAIT * 4 / 5`) after taking it, before the SIGTERM, lets the
    /// runner's stop record land: exit 143, the state stopped with the SIGTERM reason,
    /// one `runner_stopped` and no `runner_stop_unrecorded`.
    #[test]
    fn a_stop_under_a_briefly_held_state_lock_is_recorded_and_exits_143() {
        const NAME: &str = "pipeline_launch::tests::a_stop_under_a_briefly_held_state_lock_is_recorded_and_exits_143";
        let phase = PhaseId::new(5817);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(phase, Stage::Plan, STOPPED_EXIT_CODE, "a briefly held lock");
            return;
        }
        let holder = std::cell::RefCell::new(None);
        let at_hold = |root: &Path| {
            *holder.borrow_mut() = Some(StateLockHolder::take(
                root,
                phase,
                crate::stop_record::STOP_RECORD_WAIT * 4 / 5,
            ));
        };
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "before_runner_stage",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
            &StopChildExtras {
                at_hold: Some(&at_hold),
                exit_within: crate::service::TIMEOUT_STOP_SEC,
                ..StopChildExtras::default()
            },
        );
        let holder = holder.take().expect("the hold took the lock");
        assert!(!holder.holding(), "the holder still holds the lock");
        holder.release();
        let events =
            std::fs::read_to_string(devflow_core::events::events_path(&root)).unwrap_or_default();
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        assert!(state.stopped, "the stop was not recorded: {state:?}");
        assert_eq!(
            state.stop_reason,
            Some(runner_stop_reason(Some(StopSource::Signal(libc::SIGTERM)))),
            "{state:?}"
        );
        assert_eq!(
            (
                events_named(&root, "runner_stopped").len(),
                events_named(&root, "runner_stop_unrecorded").len()
            ),
            (1, 0),
            "events:\n{events}"
        );
    }

    /// The one `runner_stopped` event of the run in `root`.
    fn the_runner_stopped_event(root: &Path) -> serde_json::Value {
        let stopped = events_named(root, "runner_stopped");
        assert_eq!(
            stopped.len(),
            1,
            "not one runner_stopped event; events:\n{}",
            std::fs::read_to_string(devflow_core::events::events_path(root)).unwrap_or_default()
        );
        stopped[0].clone()
    }

    /// The runner child of a #531 stop test: a Plan run whose stop is recorded, exit 143.
    fn run_unasked_stop_child(phase: PhaseId) {
        run_runner_in_stop_child(
            phase,
            Stage::Plan,
            STOPPED_EXIT_CODE,
            "a recorded stop, asked for or not, exits 143",
        );
    }

    /// #531 (D-41.1): a SIGTERM no `devflow stop` asked for (no stop intent), while
    /// systemd's unit Result reads `oom-kill`, is recorded as unexpected and names the
    /// cause: the reason names `oom-kill` and says no `devflow stop` sent it, it is not
    /// the operator's stop, and one `runner_stopped` carries `unexpected`, `cause` and
    /// `unit_result`. The runner still exits 143 (the child asserts it).
    #[test]
    fn an_unasked_unit_stop_is_recorded_as_unexpected_naming_oom_kill() {
        const NAME: &str = "pipeline_launch::tests::an_unasked_unit_stop_is_recorded_as_unexpected_naming_oom_kill";
        let phase = PhaseId::new(5813);
        if devflow_core::test_support::in_child_test(NAME) {
            run_unasked_stop_child(phase);
            return;
        }
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "before_runner_stage",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
            &StopChildExtras {
                env: &[("DEVFLOW_TEST_UNIT_RESULT", std::ffi::OsStr::new("oom-kill"))],
                unasked: true,
                ..StopChildExtras::default()
            },
        );
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        let reason = state.stop_reason.clone().unwrap_or_default();
        assert!(
            state.stopped && reason.contains("oom-kill") && reason.contains("not by devflow stop"),
            "an OOM unit stop was not recorded as unexpected: {state:?}"
        );
        assert!(
            !operator_stop_recorded(&state) && crate::stop_record::unasked_stop_recorded(&state),
            "an OOM unit stop reads as the operator's: {reason}"
        );
        let event = the_runner_stopped_event(&root);
        assert_eq!(
            (
                event["unexpected"].as_bool(),
                event["cause"].as_str(),
                event["unit_result"].as_str()
            ),
            (Some(true), Some("oom-kill"), Some("oom-kill")),
            "{event}"
        );
        let notified = events_named(&root, "notify_fired");
        assert_eq!(
            notified
                .iter()
                .map(|event| (event["unexpected"].as_bool(), event["stop"].as_str()))
                .collect::<Vec<_>>(),
            vec![(Some(true), Some(StopKind::Failed.name()))],
            "an unasked stop did not notify once as unexpected: {notified:?}"
        );
        let waited = crate::wait::wait(
            &root,
            phase,
            &crate::wait::WaitFrom::Now,
            std::time::Instant::now() + Duration::from_secs(5),
        );
        assert!(
            waited.code == StopKind::Failed.exit_code()
                && waited.line.contains("stopped by a failure")
                && waited.line.contains("oom-kill"),
            "wait does not show the unasked stop as a failure: {waited:?}"
        );
    }

    /// #531 control (D-41.1): a stop whose intent names this launch, the one `devflow
    /// stop` records, is the operator's even when systemd's Result reads `oom-kill`:
    /// today's SIGTERM reason, `operator_stop_recorded`, and `unexpected` false.
    #[test]
    fn a_stop_with_a_devflow_stop_intent_for_this_launch_reads_as_an_operator_stop() {
        const NAME: &str = "pipeline_launch::tests::a_stop_with_a_devflow_stop_intent_for_this_launch_reads_as_an_operator_stop";
        let phase = PhaseId::new(5814);
        if devflow_core::test_support::in_child_test(NAME) {
            run_unasked_stop_child(phase);
            return;
        }
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "before_runner_stage",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
            &StopChildExtras {
                env: &[("DEVFLOW_TEST_UNIT_RESULT", std::ffi::OsStr::new("oom-kill"))],
                ..StopChildExtras::default()
            },
        );
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        assert_eq!(
            state.stop_reason,
            Some(runner_stop_reason(Some(StopSource::Signal(libc::SIGTERM)))),
            "{state:?}"
        );
        assert!(operator_stop_recorded(&state), "{state:?}");
        let event = the_runner_stopped_event(&root);
        assert_eq!(event["unexpected"].as_bool(), Some(false), "{event}");
        let notified = events_named(&root, "notify_fired");
        assert_eq!(
            notified
                .iter()
                .map(|event| (event["unexpected"].as_bool(), event["stop"].as_str()))
                .collect::<Vec<_>>(),
            vec![(Some(false), Some(StopKind::Stopped.name()))],
            "the operator's stop did not notify once as Stopped: {notified:?}"
        );
        let waited = crate::wait::wait(
            &root,
            phase,
            &crate::wait::WaitFrom::Now,
            std::time::Instant::now() + Duration::from_secs(5),
        );
        assert!(
            waited.code == StopKind::Stopped.exit_code()
                && waited
                    .line
                    .contains("stopped (stopped by SIGTERM to the runner)"),
            "wait does not show the operator's stop: {waited:?}"
        );
    }

    /// #531 (D-41.1): the gate-wait safe point's record (`record_advance_stop`) follows
    /// the same rule: an unasked stop while the runner waits at the Validate gate writes
    /// the unexpected reason naming `oom-kill`, not ADVANCE_STOP_REASON.
    #[test]
    fn an_unasked_stop_at_a_gate_wait_is_recorded_as_unexpected() {
        const NAME: &str =
            "pipeline_launch::tests::an_unasked_stop_at_a_gate_wait_is_recorded_as_unexpected";
        let phase = PhaseId::new(5816);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(
                phase,
                Stage::Validate,
                STOPPED_EXIT_CODE,
                "a stop at a gate wait",
            );
            return;
        }
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "in_gate_wait",
            RUNNER_PASS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
            &StopChildExtras {
                env: &[("DEVFLOW_TEST_UNIT_RESULT", std::ffi::OsStr::new("oom-kill"))],
                unasked: true,
                ..StopChildExtras::default()
            },
        );
        let events =
            std::fs::read_to_string(devflow_core::events::events_path(&root)).unwrap_or_default();
        assert_eq!(
            events_named(&root, "advance_stopped").len(),
            1,
            "the stop was not taken at the gate wait; events:\n{events}"
        );
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        assert_eq!(
            state.stop_reason,
            Some(crate::stop_record::unasked_stop_reason(
                Some("oom-kill"),
                libc::SIGTERM
            )),
            "the gate-wait record kept the operator's reason: {state:?}"
        );
        assert!(!operator_stop_recorded(&state), "{state:?}");
    }

    /// #531 (T-54.8-37): the Result read an unasked stop adds, with the two stop-record
    /// waits, fits inside the stop budget's headroom.
    #[test]
    fn the_stop_cause_read_fits_inside_the_stop_headroom() {
        assert!(
            crate::stop_record::STOP_RECORD_WAIT * 2 + crate::service::UNIT_RESULT_READ_BOUND
                < STOP_HEADROOM,
            "two stop-record waits of {:?} and a Result read of {:?} overrun STOP_HEADROOM \
             ({STOP_HEADROOM:?})",
            crate::stop_record::STOP_RECORD_WAIT,
            crate::service::UNIT_RESULT_READ_BOUND
        );
    }

    /// #531 control (REVIEWS finding 2): the phase holder is not evidence of a `devflow
    /// stop`. An outside SIGTERM while another verb holds the phase (as `cleanup` does
    /// through `claim_foreground_holder`) and no stop intent exists reads as unexpected
    /// and names `oom-kill`.
    #[test]
    fn an_outside_stop_while_another_verb_holds_the_phase_reads_as_unexpected() {
        const NAME: &str = "pipeline_launch::tests::an_outside_stop_while_another_verb_holds_the_phase_reads_as_unexpected";
        let phase = PhaseId::new(5820);
        if devflow_core::test_support::in_child_test(NAME) {
            run_unasked_stop_child(phase);
            return;
        }
        let holder: std::cell::RefCell<Option<devflow_core::liveness::Hold>> =
            std::cell::RefCell::new(None);
        let at_hold = |root: &Path| {
            *holder.borrow_mut() = Some(
                devflow_core::liveness::claim_phase_holder(root, phase)
                    .expect("claim the phase holder as another verb does"),
            );
        };
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "before_runner_stage",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
            &StopChildExtras {
                env: &[("DEVFLOW_TEST_UNIT_RESULT", std::ffi::OsStr::new("oom-kill"))],
                at_hold: Some(&at_hold),
                unasked: true,
                ..StopChildExtras::default()
            },
        );
        assert!(
            holder.borrow().is_some(),
            "the hold never claimed the phase"
        );
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        drop(holder.take());
        let reason = state.stop_reason.clone().unwrap_or_default();
        assert!(
            reason.contains("oom-kill") && reason.contains("not by devflow stop"),
            "an outside stop under another verb's holder read as: {reason}"
        );
        assert!(!operator_stop_recorded(&state), "{state:?}");
    }

    /// #531 empty edge: an unasked stop whose unit Result reads `success` is recorded
    /// as unexpected with no cause named; the event keeps the raw `unit_result`.
    #[test]
    fn an_unasked_stop_with_no_systemd_cause_reads_as_unexpected() {
        const NAME: &str =
            "pipeline_launch::tests::an_unasked_stop_with_no_systemd_cause_reads_as_unexpected";
        let phase = PhaseId::new(5815);
        if devflow_core::test_support::in_child_test(NAME) {
            run_unasked_stop_child(phase);
            return;
        }
        let (_hold, root, _) = run_runner_stop_child_with(
            NAME,
            phase,
            "before_runner_stage",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
            &StopChildExtras {
                env: &[("DEVFLOW_TEST_UNIT_RESULT", std::ffi::OsStr::new("success"))],
                unasked: true,
                ..StopChildExtras::default()
            },
        );
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        assert_eq!(
            state.stop_reason,
            Some(crate::stop_record::unasked_stop_reason(None, libc::SIGTERM)),
            "{state:?}"
        );
        assert!(!operator_stop_recorded(&state), "{state:?}");
        let event = the_runner_stopped_event(&root);
        assert!(event.get("cause").is_none(), "{event}");
        assert_eq!(event["unit_result"].as_str(), Some("success"), "{event}");
    }

    /// D-19 ordering (b), #333: a stop whose token is set after `run_one_stage`'s
    /// pre-launch check (held at `after_stop_check` on the runner's second stage, with
    /// one stage launched) lets that one stage launch, then stops the run: two
    /// `stage_launched`, the run stopped and unfinished, one `runner_stopped`.
    #[test]
    fn a_stop_set_after_the_pre_launch_check_launches_that_stage_then_stops() {
        const NAME: &str = "pipeline_launch::tests::a_stop_set_after_the_pre_launch_check_launches_that_stage_then_stops";
        let phase = PhaseId::new(5054);
        if devflow_core::test_support::in_child_test(NAME) {
            run_runner_in_stop_child(phase, Stage::Plan, STOPPED_EXIT_CODE, "stop not recorded");
            return;
        }
        let (_hold, root, at_hold) = run_runner_stop_child(
            NAME,
            phase,
            "after_stop_check",
            SUCCESS_MARKER,
            &[devflow_core::gsd_reader::GsdStatus::Passed; 4],
            None,
        );
        assert_eq!(
            at_hold, 1,
            "the hold fired before a stage other than the second"
        );
        assert_eq!(
            stage_launched_count(&root, phase),
            2,
            "the stage past its pre-launch check did not launch, or another followed it"
        );
        let state = workflow::load_state(&root, phase).expect("a stopped run keeps its state");
        assert!(
            state.stopped && !state.finished,
            "stop not recorded: {state:?}"
        );
        assert_eq!(
            events_named(&root, "runner_stopped").len(),
            1,
            "stop not recorded: no runner_stopped event"
        );
    }

    /// Review r2 agy-3: the runner exits 0 only for a run that reads finished, stopped
    /// at its `--until` stage, or halted by a pause (#342). Every other row, including
    /// an absent state (an abort cleared it) and a stop with a pause still pending,
    /// exits 1.
    #[test]
    fn the_runner_exit_code_is_zero_only_for_a_finished_until_halted_or_paused_run() {
        let root = std::path::PathBuf::from("/nonexistent/runner-exit-code");
        let at = |stage: Stage, edit: &dyn Fn(&mut State)| {
            let mut state = State::new(
                PhaseId::new(1),
                AgentKind::Codex,
                Mode::Supervise,
                root.clone(),
            );
            state.stage = stage;
            edit(&mut state);
            state
        };
        let finished = at(Stage::Validate, &|s| {
            s.stopped = true;
            s.finished = true;
        });
        let until_halt = at(Stage::Code, &|s| {
            s.stopped = true;
            s.stop_until = Some(Stage::Code);
            s.stop_reason = Some(crate::pipeline_gate::until_halt_reason(Stage::Code));
        });
        let stopped_no_until = at(Stage::Code, &|s| s.stopped = true);
        let stopped_other_until = at(Stage::Code, &|s| {
            s.stopped = true;
            s.stop_until = Some(Stage::Plan);
        });
        let gate_pending = at(Stage::Validate, &|s| s.gate_pending = true);
        let running = at(Stage::Code, &|_| {});
        let paused_after_plan = at(Stage::Plan, &|s| {
            s.stopped = true;
            s.stop_reason = Some(crate::pipeline_gate::pause_halt_reason(Stage::Plan));
        });
        let stopped_with_pending_pause = at(Stage::Code, &|s| {
            s.stopped = true;
            s.stop_reason = Some("operator stop".to_string());
            s.pause_requested = true;
        });
        let paused_at_the_loop_back = at(Stage::Code, &|s| {
            s.stopped = true;
            s.stop_reason = Some(crate::pipeline_gate::pause_halt_reason(Stage::Validate));
            s.code_fix = Some(devflow_core::prompt::FixType::StaleReverify);
        });
        let rows: [(&str, Option<&State>, i32); 10] = [
            ("no state (an abort cleared it)", None, 1),
            ("finished", Some(&finished), 0),
            ("stopped at its --until stage", Some(&until_halt), 0),
            ("stopped with no --until", Some(&stopped_no_until), 1),
            (
                "stopped with --until another stage",
                Some(&stopped_other_until),
                1,
            ),
            ("gate pending", Some(&gate_pending), 1),
            ("running", Some(&running), 1),
            ("paused after plan", Some(&paused_after_plan), 0),
            ("paused at the loop-back", Some(&paused_at_the_loop_back), 0),
            (
                "stopped with an operator reason and a pending pause request",
                Some(&stopped_with_pending_pause),
                1,
            ),
        ];
        for (row, state, expected) in rows {
            assert_eq!(
                runner_exit_code(state),
                expected,
                "runner_exit_code row `{row}`"
            );
        }
    }

    /// W-2: a failed start names the handoff (`agent_handoff_relaunch_failed`, with the
    /// keys and reason fail_over_on_rate_limit writes) only when the launch is a failover
    /// relaunch; a plain launch's failed start is `stage_launch_failed`.
    #[test]
    fn a_failed_start_names_the_handoff_only_for_a_failover_relaunch() {
        let relaunch = HandoffRelaunch {
            from: AgentKind::Claude,
            to: AgentKind::Codex,
            rate_limit: Some("rate limited until 17:00".to_string()),
            reason: HandoffReason::RateLimited,
        };
        let (event, payload, reason) = failed_start(
            Stage::Code,
            AgentKind::Codex,
            Some(&relaunch),
            "spawn refused",
        );
        assert!(
            event == "agent_handoff_relaunch_failed"
                && payload["stage"] == "code"
                && payload["from_agent"] == "claude"
                && payload["to_agent"] == "codex"
                && payload["reason"] == "spawn refused"
                && reason
                    == "the handoff to codex could not relaunch the code stage: spawn refused \
                        (after the rate limit: rate limited until 17:00)",
            "failover relaunch not named: {event} {payload} {reason}"
        );

        let (event, payload, reason) =
            failed_start(Stage::Code, AgentKind::Codex, None, "spawn refused");
        assert!(
            event == "stage_launch_failed"
                && payload["stage"] == "code"
                && payload["agent"] == "codex"
                && payload["error"] == "spawn refused"
                && payload.get("from_agent").is_none()
                && reason == "the runner could not start the code agent: spawn refused",
            "plain launch named a handoff: {event} {payload} {reason}"
        );
    }

    /// The name of the `fn` `line` declares, if it declares one.
    fn declared_fn(line: &str) -> Option<&str> {
        let at = line.find("fn ")?;
        let before = &line[..at];
        if !(before.trim().is_empty()
            || before.ends_with(' ') && !before.trim_end().ends_with(['.', ':', '=']))
        {
            return None;
        }
        let rest = &line[at + 3..];
        let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
        (end > 0 && rest[end..].starts_with(['(', '<'])).then(|| &rest[..end])
    }

    /// Each production call of `needle` (a path ending in `(`, matched at a word
    /// boundary) in `source`, as the name of the `fn` it is in. Production is the source
    /// up to its first `mod tests {` line, with `//` lines dropped; a line declaring the
    /// called `fn` itself is not a call.
    fn call_sites(source: &str, needle: &str) -> Vec<String> {
        let called = needle
            .trim_end_matches('(')
            .rsplit("::")
            .next()
            .unwrap_or(needle);
        let mut enclosing = String::new();
        let mut sites = Vec::new();
        for line in source
            .lines()
            .take_while(|line| !line.starts_with("mod tests {"))
            .filter(|line| !line.trim_start().starts_with("//"))
        {
            if let Some(name) = declared_fn(line) {
                enclosing = name.to_string();
                if name == called {
                    continue;
                }
            }
            for (at, _) in line.match_indices(needle) {
                let boundary = line[..at]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
                if boundary {
                    sites.push(enclosing.clone());
                }
            }
        }
        sites
    }

    /// [`call_sites`] of `needle` across every CLI source file, as `file: fn`.
    fn cli_call_sites(needle: &str) -> Vec<String> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|err| panic!("read {dir}: {err}"))
            .map(|entry| entry.expect("a src entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
            .collect();
        files.sort();
        assert!(
            files.len() > 10,
            "the scan read too few CLI sources: {files:?}"
        );
        files
            .iter()
            .flat_map(|path| {
                let source = std::fs::read_to_string(path)
                    .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
                let file = path.file_name().unwrap().to_string_lossy().to_string();
                call_sites(&source, needle)
                    .into_iter()
                    .map(move |name| format!("{file}: {name}"))
            })
            .collect()
    }

    /// D-03: codex's overrides go before the prompt, claude's flag after
    /// everything; an argv of the prompt alone keeps the prompt last.
    #[test]
    fn splice_ask_args_places_codex_wiring_before_the_prompt() {
        let wiring = |placement| agents::AskWiring {
            args: vec!["-c".into(), "x".into()],
            placement,
            file: None,
        };
        let argv = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            splice_ask_args(
                argv(&["exec", "--json", "PROMPT"]),
                &wiring(agents::ArgPlacement::BeforeLast)
            ),
            argv(&["exec", "--json", "-c", "x", "PROMPT"])
        );
        assert_eq!(
            splice_ask_args(
                argv(&["-p", "--verbose"]),
                &wiring(agents::ArgPlacement::Append)
            ),
            argv(&["-p", "--verbose", "-c", "x"])
        );
        assert_eq!(
            splice_ask_args(argv(&["PROMPT"]), &wiring(agents::ArgPlacement::BeforeLast)),
            argv(&["-c", "x", "PROMPT"])
        );
    }

    /// [`call_sites`] of `needle` in every `.rs` file under `dir`, recursively, as
    /// `<path under crates/>: fn`.
    fn crate_call_sites(dir: &Path, needle: &str, sites: &mut Vec<String>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|err| panic!("read {}: {err}", dir.display()))
            .map(|entry| entry.expect("a src entry").path())
            .collect();
        entries.sort();
        let crates = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
        for path in entries {
            if path.is_dir() {
                crate_call_sites(&path, needle, sites);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let source = std::fs::read_to_string(&path)
                    .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
                let file = path
                    .strip_prefix(crates)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                sites.extend(
                    call_sites(&source, needle)
                        .into_iter()
                        .map(|name| format!("{file}: {name}")),
                );
            }
        }
    }

    /// D-02, T-53-21: the registration reaches only a real stage launch. Across
    /// both crates' non-test source, `ask_wiring(` is called in
    /// `wire_ask_registration`, which only `prepare_stage_launch` calls, and nowhere
    /// else that launches; the one other call is
    /// the driver conformance case, which launches nothing. The canary and
    /// preflight launches carry none, and the start/resume/handoff refusal asks
    /// `ask_support`. Control: a planted extra call site is reported.
    #[test]
    fn only_a_stage_launch_carries_the_ask_registration() {
        let planted = "fn prepare_stage_launch() {\n    let w = driver.ask_wiring(&reg);\n}\n\
                       fn run_delivery_canary() {\n    let w = driver.ask_wiring(&reg);\n}\n\
                       mod tests {\n    fn t() { driver.ask_wiring(&reg); }\n}\n";
        assert_eq!(
            call_sites(planted, "ask_wiring("),
            ["prepare_stage_launch", "run_delivery_canary"],
            "planted control: a second call site is reported"
        );
        let mut sites = Vec::new();
        for krate in ["devflow-cli", "devflow-core"] {
            let src = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
                .join(krate)
                .join("src");
            crate_call_sites(&src, "ask_wiring(", &mut sites);
        }
        assert_eq!(
            sites,
            [
                "devflow-cli/src/pipeline_launch.rs: wire_ask_registration",
                "devflow-core/src/agents/mod.rs: ask_declarations_agree",
            ],
            "production ask_wiring( call sites"
        );
        assert_eq!(
            cli_call_sites("wire_ask_registration("),
            ["pipeline_launch.rs: prepare_stage_launch"],
            "production wire_ask_registration( call sites"
        );
    }

    /// D-01, D-02: the runner has one production entry point, the `__runner` verb's arm
    /// in main.rs. `exactly_one_call_site_runs_a_stage` stays at one even if `start` ran
    /// the runner in-process, which this scan rules out. Control: a planted second call
    /// is listed.
    #[test]
    fn run_runner_has_one_caller_the_runner_verb() {
        let planted = "fn run() {\n    match cli.command {\n        Command::Runner { project, phase } \
                       => run_runner(&root, phase),\n    }\n}\n\
                       pub(crate) fn start(\n    root: &Path,\n) {\n    let _ = \
                       crate::pipeline_launch::run_runner(root, phase);\n}\n\
                       // run_runner(commented)\nmod tests {\n    run_runner(x);\n}\n";
        assert_eq!(
            call_sites(planted, "run_runner("),
            ["run", "start"],
            "planted control: a second run_runner( call is listed"
        );
        assert_eq!(
            cli_call_sites("run_runner("),
            ["main.rs: run"],
            "production run_runner( sites"
        );
        let main = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"))
            .expect("read main.rs");
        let arm = main
            .find("Command::Runner {")
            .and_then(|at| main[at..].find("run_runner(").map(|call| at + call))
            .expect("main.rs's Command::Runner arm calls run_runner(");
        let next_arm = main[main.find("Command::Runner {").unwrap()..]
            .find("Command::Resume {")
            .map(|at| at + main.find("Command::Runner {").unwrap())
            .expect("an arm after Command::Runner");
        assert!(
            arm < next_arm,
            "the one run_runner( call is not inside main.rs's Command::Runner arm"
        );
    }

    /// T-52.2-05, T-52.2-67 (MemPalace T-50.1-97), T-52.2-24: exactly one production call
    /// site runs a stage, the runner loop's `monitor::run_stage(` (in `run_one_stage`,
    /// which only `run_runner` calls), and no production code in the CLI calls
    /// `spawn_monitor(` (D-02: the runner loop is the only stage chain). Planted controls
    /// run through the same helper.
    #[test]
    fn exactly_one_call_site_runs_a_stage() {
        let planted_twice = "fn run_one_stage() {\n    monitor::run_stage(spec, token);\n}\n\
                             fn transition() {\n    let _ = monitor::run_stage(spec, token);\n}\n\
                             // monitor::run_stage(commented)\nmod tests {\n    monitor::run_stage(x);\n}\n";
        assert_eq!(
            call_sites(planted_twice, "run_stage("),
            ["run_one_stage", "transition"],
            "planted control: a second run_stage( call is listed"
        );
        let planted_spawn = "pub(crate) fn transition(\n    s: &mut State,\n) {\n    \
                             monitor::spawn_monitor(b);\n}\n\
                             // monitor::spawn_monitor(commented)\nmod tests {\n    \
                             monitor::spawn_monitor(x);\n}\n";
        assert_eq!(
            call_sites(planted_spawn, "spawn_monitor("),
            ["transition"],
            "planted control: a spawn_monitor( in transition is reported"
        );

        assert_eq!(
            cli_call_sites("run_stage("),
            ["pipeline_launch.rs: run_one_stage"],
            "production run_stage( sites"
        );
        assert_eq!(
            cli_call_sites("run_one_stage("),
            ["pipeline_launch.rs: run_runner"],
            "production run_one_stage( sites"
        );
        assert_eq!(
            cli_call_sites("spawn_monitor("),
            Vec::<String>::new(),
            "production spawn_monitor( sites"
        );
    }

    /// OD-1 (b), production value: every runner stage lets an open question
    /// hold the idle window for 960 s of silence, the codex cap plus its margin.
    #[test]
    fn the_runner_bounds_a_question_hold_by_the_hold_cap() {
        let root = Path::new("/work/project");
        for stage in [Stage::Plan, Stage::Code, Stage::Validate] {
            let mut state = State::new(
                PhaseId::new(7),
                AgentKind::Claude,
                Mode::Auto,
                root.to_path_buf(),
            );
            state.stage = stage;
            let spec = runner_stage_spec(StageLaunch {
                state,
                program: "claude".to_string(),
                args: Vec::new(),
                extra_env: Vec::new(),
                archived_stage: None,
                launch: StageShape::Capture,
                relaunch: None,
                overrides: Vec::new(),
            });
            assert_eq!(spec.stage, Some(stage), "{stage}");
            assert_eq!(
                spec.question_wait,
                Some(Duration::from_secs(960)),
                "{stage}: the question hold's bound"
            );
        }
    }

    /// The supervision label the runner gives `agent`'s Code stage launched
    /// with `shape`.
    fn code_launch_label(agent: AgentKind, shape: StageShape) -> &'static str {
        let mut state = State::new(
            PhaseId::new(7),
            agent,
            Mode::Auto,
            Path::new("/work/project").to_path_buf(),
        );
        state.stage = Stage::Code;
        runner_stage_spec(StageLaunch {
            state,
            program: "agent".to_string(),
            args: Vec::new(),
            extra_env: Vec::new(),
            archived_stage: None,
            launch: shape,
            relaunch: None,
            overrides: Vec::new(),
        })
        .io
        .label()
    }

    /// #378: Codex's trial verdict is `progressive` (54.7-378-TRIAL.md), so its
    /// capture launch carries the idle window.
    #[test]
    fn a_codex_code_launch_gets_the_shape_its_trial_verdict_names() {
        assert_eq!(
            code_launch_label(AgentKind::Codex, StageShape::Capture),
            "capture_idle"
        );
    }

    /// #378: pi's trial verdict is `final-only` (54.7-378-TRIAL.md): capture
    /// growth would kill its healthy long runs, so it keeps the plain capture.
    #[test]
    fn a_pi_code_launch_gets_the_shape_its_trial_verdict_names() {
        assert_eq!(
            code_launch_label(AgentKind::Pi, StageShape::Capture),
            "capture"
        );
    }

    /// Control: Claude keeps the stream shape.
    #[test]
    fn a_claude_code_launch_keeps_the_stream_shape() {
        assert_eq!(
            code_launch_label(
                AgentKind::Claude,
                StageShape::Stream {
                    prompt: "prompt".to_string()
                }
            ),
            "stream"
        );
    }

    /// Append `lines` to the event log under `root`, in order.
    fn append_events(root: &Path, lines: &[serde_json::Value]) {
        use std::io::Write as _;
        let path = devflow_core::events::events_path(root);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
    }

    /// Phase 54's `question_asked` for `question_id`.
    fn override_asked(question_id: &str) -> serde_json::Value {
        serde_json::json!({
            "v": 1, "ts": 10, "phase": 54, "event": devflow_core::events::QUESTION_ASKED,
            "question_id": question_id, "question": "Which store?",
        })
    }

    /// The operator's override of `question_id` in run `run`: option `was` to `now`.
    fn override_event(
        question_id: &str,
        override_id: &str,
        now: &str,
        was: &str,
        run: &str,
    ) -> serde_json::Value {
        serde_json::json!({
            "v": 1, "ts": 20, "phase": 54, "event": devflow_core::events::QUESTION_OVERRIDDEN,
            "question_id": question_id, "override_id": override_id,
            "answer": {"option_id": now}, "was": {"option_id": was},
            "overridden_by": "operator", "run_started_at": run,
        })
    }

    /// A saved claude Code-stage state for phase 54 whose canary is confirmed.
    fn override_launch_state(root: &Path) -> State {
        let mut state = State::new(
            PhaseId::new(54),
            AgentKind::Claude,
            Mode::Auto,
            root.to_path_buf(),
        );
        state.stage = Stage::Code;
        state.canary = Some(canary::CanaryOutcome::Confirmed);
        workflow::save_state(&state).unwrap();
        state
    }

    /// Everything a launch hands the agent: its argv and its stream prompt.
    fn delivered_text(launch: &StageLaunch) -> String {
        let mut text = launch.args.join("\n");
        if let StageShape::Stream { prompt } = &launch.launch {
            text.push('\n');
            text.push_str(prompt);
        }
        text
    }

    /// D-17: an override made since the last launch is in the next launch's
    /// prompt, with its question, both answers and the revisit instruction, and
    /// the launch records its `override_id`.
    #[test]
    fn the_next_launch_carries_the_override() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = override_launch_state(root);
        let run = state.started_at.clone();
        append_events(
            root,
            &[
                override_asked("q1"),
                override_event("q1", "o1", "b", "a", &run),
            ],
        );
        let launch = prepare_stage_launch(&mut state, "stage prompt".to_string(), None).unwrap();
        let text = delivered_text(&launch);
        for part in [
            "`q1`",
            "Which store?",
            "now option `b`",
            "replacing option `a`",
            "revisit any work that depended on the old one",
        ] {
            assert!(text.contains(part), "the launch carries {part:?}:\n{text}");
        }
        assert_eq!(launch.overrides, ["o1"]);
    }

    /// An `overrides_delivered` line of run `run` naming `ids`.
    fn delivered_event(ids: &[&str], run: &str) -> serde_json::Value {
        serde_json::json!({
            "v": 1, "ts": 20, "phase": 54, "event": devflow_core::events::OVERRIDES_DELIVERED,
            "run_started_at": run, "override_ids": ids,
        })
    }

    /// D-17: a delivered override is not carried again.
    #[test]
    fn a_launch_after_the_delivery_carries_no_override() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = override_launch_state(root);
        let run = state.started_at.clone();
        append_events(
            root,
            &[
                override_asked("q1"),
                override_event("q1", "o1", "b", "a", &run),
                delivered_event(&["o1"], &run),
            ],
        );
        let launch = prepare_stage_launch(&mut state, "stage prompt".to_string(), None).unwrap();
        let text = delivered_text(&launch);
        assert!(
            !text.contains(devflow_core::prompt::OVERRIDE_INTRODUCTION),
            "no override section:\n{text}"
        );
        assert!(launch.overrides.is_empty(), "{:?}", launch.overrides);
    }

    /// D-17 (review codex-3): delivery names the ids the prompt carried, so an
    /// override written after the prompt was built reaches the next launch.
    #[test]
    fn an_override_written_after_the_prompt_was_built_stays_pending() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = override_launch_state(root);
        let run = state.started_at.clone();
        append_events(
            root,
            &[
                override_asked("q1"),
                override_event("q1", "o1", "b", "a", &run),
            ],
        );
        let launch = prepare_stage_launch(&mut state, "stage prompt".to_string(), None).unwrap();
        assert_eq!(launch.overrides, ["o1"]);
        append_events(
            root,
            &[
                override_asked("q2"),
                override_event("q2", "o2", "d", "c", &run),
                delivered_event(&["o1"], &run),
            ],
        );
        let pending = devflow_core::history::pending_overrides(root, PhaseId::new(54), &run);
        let ids: Vec<&str> = pending.iter().map(|p| p.question_id.as_str()).collect();
        assert_eq!(ids, ["q2"]);
    }

    /// D-17: an agent that could not be spawned was given nothing, so its
    /// overrides stay pending and no `overrides_delivered` line is written.
    #[test]
    fn a_failed_spawn_delivers_nothing() {
        const NAME: &str = "pipeline_launch::tests::a_failed_spawn_delivers_nothing";
        enter_agent_free_child!(NAME, "claude");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = override_launch_state(root);
        // The failed start aborts at the infra ceiling instead of opening a gate.
        state.infra_failures = devflow_core::mode::MAX_INFRA_FAILURES - 1;
        workflow::save_state(&state).unwrap();
        let run = state.started_at.clone();
        append_events(
            root,
            &[
                override_asked("q1"),
                override_event("q1", "o1", "b", "a", &run),
            ],
        );
        let mut launch =
            prepare_stage_launch(&mut state, "stage prompt".to_string(), None).unwrap();
        assert_eq!(launch.overrides, ["o1"]);
        launch.program = root.join("no-such-agent").display().to_string();
        let phase = PhaseId::new(54);
        let _ = run_one_stage(root, phase, launch, &StopToken::for_run())
            .expect("the runner reports the failed start");
        let log = std::fs::read_to_string(devflow_core::events::events_path(root)).unwrap();
        assert!(log.contains("\"stage_launch_failed\""), "{log}");
        assert!(
            !log.contains(devflow_core::events::OVERRIDES_DELIVERED),
            "{log}"
        );
        let pending = devflow_core::history::pending_overrides(root, phase, &run);
        assert_eq!(pending.len(), 1, "{pending:?}");
        assert_eq!(pending[0].question_id, "q1");
    }

    /// The relaunch facts of a codex -> claude hop, for the item 11 tests.
    fn codex_to_claude_relaunch() -> HandoffRelaunch {
        HandoffRelaunch {
            from: AgentKind::Codex,
            to: AgentKind::Claude,
            rate_limit: Some("rate limited until 17:00".to_string()),
            reason: HandoffReason::RateLimited,
        }
    }

    /// #584 item 11: a hop's stage that the runner cannot begin (its capture archive or
    /// registration fails) records `agent_handoff_relaunch_failed` and goes through the
    /// infra route. Control: the same failure with no hop stays the runner's ordinary
    /// advance failure, with no handoff event.
    #[test]
    fn a_hop_whose_stage_cannot_begin_names_the_handoff() {
        const NAME: &str =
            "pipeline_launch::tests::a_hop_whose_stage_cannot_begin_names_the_handoff";
        enter_agent_free_child!(NAME, "claude");
        let phase = PhaseId::new(54);
        for hop in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let mut state = override_launch_state(root);
            state.infra_failures = devflow_core::mode::MAX_INFRA_FAILURES - 1;
            workflow::save_state(&state).unwrap();
            let mut launch =
                prepare_stage_launch(&mut state, "stage prompt".to_string(), None).unwrap();
            if hop {
                launch.relaunch = Some(codex_to_claude_relaunch());
            }
            BEGIN_FAILS.set(true);
            let ran = run_one_stage(root, phase, launch, &StopToken::for_run());
            BEGIN_FAILS.set(false);
            let ran = ran.expect("the runner reports the failure");
            let failed = events_named(root, "agent_handoff_relaunch_failed");
            if hop {
                assert_eq!(failed.len(), 1, "the hop's failure is named: {failed:?}");
                assert_eq!(failed[0]["from_agent"], "codex", "{}", failed[0]);
                assert_eq!(failed[0]["to_agent"], "claude", "{}", failed[0]);
            } else {
                assert!(failed.is_empty(), "control: no hop, no handoff event");
                assert!(ran.is_err(), "control: the ordinary advance failure");
            }
        }
    }

    /// #584 item 11, re-review: a preflight that refuses the relaunch after a hop
    /// records `agent_handoff_relaunch_failed` with the failing check's reason before
    /// it aborts at its retry ceiling (or opens its gate), so the event never follows
    /// the abort. Driven through the real `run_preflight`: this root has no
    /// `.planning/config.json`, which the generic checks refuse. Control: the same
    /// refusal with no hop records no handoff event.
    #[test]
    fn a_preflight_refusal_after_a_hop_names_the_handoff_before_the_abort() {
        const NAME: &str = "pipeline_launch::tests::\
                            a_preflight_refusal_after_a_hop_names_the_handoff_before_the_abort";
        enter_agent_free_child!(NAME, "claude");
        for hop in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let mut state = override_launch_state(root);
            let _ = std::fs::remove_file(root.join(".planning").join("config.json"));
            state.preflight_retries = devflow_core::mode::MAX_PREFLIGHT_RETRIES;
            workflow::save_state(&state).unwrap();
            let launched = if hop {
                relaunch_after_handoff(root, &mut state, None, codex_to_claude_relaunch())
            } else {
                launch_stage(&mut state, None, None)
            };
            assert!(
                matches!(launched, Ok(None)),
                "nothing is launched: {launched:?}"
            );
            let names: Vec<String> =
                std::fs::read_to_string(devflow_core::events::events_path(root))
                    .unwrap_or_default()
                    .lines()
                    .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                    .filter_map(|event| event["event"].as_str().map(str::to_string))
                    .collect();
            let failed_at = names
                .iter()
                .position(|name| name == "agent_handoff_relaunch_failed");
            let ceiling_at = names
                .iter()
                .position(|name| name == "preflight_retry_ceiling_reached");
            assert!(ceiling_at.is_some(), "the ceiling aborted: {names:?}");
            if hop {
                assert!(
                    failed_at.is_some() && failed_at < ceiling_at,
                    "the handoff's failure precedes the abort: {names:?}"
                );
                let failed = events_named(root, "agent_handoff_relaunch_failed");
                let reason = failed[0]["reason"].as_str().unwrap_or_default().to_string();
                assert!(
                    reason.contains("config.json"),
                    "the check's own reason: {reason}"
                );
                assert!(!reason.contains("preflight stopped"), "{reason}");
            } else {
                assert_eq!(
                    failed_at, None,
                    "control: no hop, no handoff event: {names:?}"
                );
            }
        }
    }

    /// Re-reviews 1 to 3 of #584 item 11: a launch error after a hop that the runner
    /// settles itself passes through untouched, on the run as saved: no handoff event
    /// and no infra failure charged here. That is an abort that could not be recorded,
    /// an answer whose decision could not be read, an error after the preflight already
    /// recorded the hop's refusal (the runner then settles it as any preflight gate
    /// error, with no second hop event), and an ordinary error while a stop is
    /// requested. Control: the same ordinary error, no stop and no refusal recorded, is
    /// named and counted (one below the ceiling, so it aborts rather than waiting at a
    /// gate).
    #[test]
    fn a_relaunch_passes_through_what_the_runner_settles_itself() {
        const NAME: &str =
            "pipeline_launch::tests::a_relaunch_passes_through_what_the_runner_settles_itself";
        enter_agent_free_child!(NAME, "claude");
        let ordinary = || CliError::Message("agent binary missing".to_string());
        let cases: [(&str, CliError, bool, bool); 5] = [
            (
                "an unrecorded abort",
                CliError::AbortNotRecorded("abort record lost".to_string()),
                false,
                false,
            ),
            (
                "an unreadable decision",
                CliError::GateDecisionUnreadable("decision unreadable".to_string()),
                false,
                false,
            ),
            ("an error after a recorded refusal", ordinary(), true, false),
            ("an error under a requested stop", ordinary(), false, true),
            ("control: an ordinary error", ordinary(), false, false),
        ];
        for (what, err, refusal_recorded, stop) in cases {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let mut state = override_launch_state(root);
            state.infra_failures = devflow_core::mode::MAX_INFRA_FAILURES - 1;
            workflow::save_state(&state).unwrap();
            let token = StopToken::for_run();
            let _engaged = StopTokenGuard::engage_token(token.clone());
            if stop {
                token.request_stop(devflow_core::stop::StopSource::Socket);
            }
            let stage = state.stage;
            let settled = settle_relaunch_error(
                root,
                &mut state,
                stage,
                &codex_to_claude_relaunch(),
                err,
                refusal_recorded,
            );
            let named = events_named(root, "agent_handoff_relaunch_failed").len();
            if what.starts_with("control") {
                assert_eq!(named, 1, "{what}: the hop's failure is named");
                assert!(
                    workflow::load_state(root, state.phase).is_err(),
                    "{what}: counted, at the ceiling the run aborts"
                );
            } else {
                assert!(settled.is_err(), "{what}: passed through: {settled:?}");
                assert_eq!(named, 0, "{what}: no handoff event");
                assert_eq!(
                    workflow::load_state(root, state.phase)
                        .unwrap()
                        .infra_failures,
                    devflow_core::mode::MAX_INFRA_FAILURES - 1,
                    "{what}: no infra failure counted here"
                );
            }
        }
    }

    /// Re-review 3 of #584 item 11: a stop that lands after the runner's pre-launch
    /// check, before a hop's agent fails to spawn, is the runner's to settle: no handoff
    /// event and no infra failure. The program does not exist, so the spawn fails.
    /// Control: `a_stop_before_a_hops_stage_fails_to_begin_is_left_to_the_runner`'s
    /// twin with no stop is the spawn failure `failed_start` names (its own tests).
    #[test]
    fn a_stop_before_a_hops_agent_fails_to_spawn_is_left_to_the_runner() {
        const NAME: &str = "pipeline_launch::tests::\
                            a_stop_before_a_hops_agent_fails_to_spawn_is_left_to_the_runner";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("claude");
            let hold_dir = tempfile::tempdir().unwrap();
            let hold = format!(
                "after_stop_check:{}",
                hold_dir.path().join("release").display()
            );
            let output = crate::test_support::run_hermetic_test_in_child(
                NAME,
                path_dir.path(),
                &[("DEVFLOW_TEST_HOLD", std::ffi::OsStr::new(&hold))],
            );
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let release = std::env::var("DEVFLOW_TEST_HOLD")
            .ok()
            .and_then(|hold| hold.split_once(':').map(|(_, path)| PathBuf::from(path)))
            .expect("the parent sets the hold");
        let phase = PhaseId::new(54);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = override_launch_state(root);
        workflow::save_state(&state).unwrap();
        let mut launch =
            prepare_stage_launch(&mut state, "stage prompt".to_string(), None).unwrap();
        launch.relaunch = Some(codex_to_claude_relaunch());
        launch.program = root.join("no-such-agent").display().to_string();
        let token = StopToken::for_run();
        let _engaged = StopTokenGuard::engage_token(token.clone());
        RUNNER_STAGES_BEGUN.with(|begun| begun.set(1));
        let stopper = {
            let token = token.clone();
            std::thread::spawn(move || {
                let held = PathBuf::from(format!("{}.held", release.display()));
                let deadline = std::time::Instant::now() + Duration::from_secs(30);
                while !held.exists() && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
                token.request_stop(devflow_core::stop::StopSource::Socket);
                std::fs::write(&release, "stop").unwrap();
            })
        };
        let ran = run_one_stage(root, phase, launch, &token);
        stopper.join().unwrap();
        assert!(token.stop_requested(), "the stop landed in the window");
        assert!(
            matches!(ran, Ok(Err(_))),
            "the runner settles the spawn failure: {ran:?}"
        );
        assert!(
            events_named(root, "agent_handoff_relaunch_failed").is_empty(),
            "a stopped run's failed spawn names no handoff"
        );
        assert_eq!(
            workflow::load_state(root, phase).unwrap().infra_failures,
            0,
            "no infra failure counted"
        );
    }

    /// Re-review 2 of #584 item 11: a stop that lands after the runner's pre-launch
    /// check, before a hop's stage fails to begin, is the runner's to settle: no handoff
    /// event and no infra failure. Held at `after_stop_check` with the stop handshake.
    /// Control: `a_hop_whose_stage_cannot_begin_names_the_handoff`, the same failure
    /// with no stop.
    #[test]
    fn a_stop_before_a_hops_stage_fails_to_begin_is_left_to_the_runner() {
        const NAME: &str = "pipeline_launch::tests::\
                            a_stop_before_a_hops_stage_fails_to_begin_is_left_to_the_runner";
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = agent_free_dir_with_agent_stub("claude");
            let hold_dir = tempfile::tempdir().unwrap();
            let hold = format!(
                "after_stop_check:{}",
                hold_dir.path().join("release").display()
            );
            let output = crate::test_support::run_hermetic_test_in_child(
                NAME,
                path_dir.path(),
                &[("DEVFLOW_TEST_HOLD", std::ffi::OsStr::new(&hold))],
            );
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let release = std::env::var("DEVFLOW_TEST_HOLD")
            .ok()
            .and_then(|hold| hold.split_once(':').map(|(_, path)| PathBuf::from(path)))
            .expect("the parent sets the hold");
        let phase = PhaseId::new(54);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = override_launch_state(root);
        workflow::save_state(&state).unwrap();
        let mut launch =
            prepare_stage_launch(&mut state, "stage prompt".to_string(), None).unwrap();
        launch.relaunch = Some(codex_to_claude_relaunch());
        let token = StopToken::for_run();
        let _engaged = StopTokenGuard::engage_token(token.clone());
        // The hold fires only before a stage after the runner's first.
        RUNNER_STAGES_BEGUN.with(|begun| begun.set(1));
        let stopper = {
            let token = token.clone();
            std::thread::spawn(move || {
                let held = PathBuf::from(format!("{}.held", release.display()));
                let deadline = std::time::Instant::now() + Duration::from_secs(30);
                while !held.exists() && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
                token.request_stop(devflow_core::stop::StopSource::Socket);
                std::fs::write(&release, "stop").unwrap();
            })
        };
        BEGIN_FAILS.set(true);
        let ran = run_one_stage(root, phase, launch, &token);
        BEGIN_FAILS.set(false);
        stopper.join().unwrap();
        assert!(token.stop_requested(), "the stop landed in the window");
        assert!(
            matches!(ran, Ok(Err(_))),
            "the runner's ordinary advance failure: {ran:?}"
        );
        assert!(
            events_named(root, "agent_handoff_relaunch_failed").is_empty(),
            "a stopped run's failed begin names no handoff"
        );
        assert_eq!(
            workflow::load_state(root, phase).unwrap().infra_failures,
            0,
            "no infra failure counted"
        );
    }

    /// #584 item 11: `failed_start` names a utilization hop as one, not as a rate limit.
    #[test]
    fn a_failed_start_after_a_utilization_hop_says_so() {
        let relaunch = HandoffRelaunch {
            from: AgentKind::Claude,
            to: AgentKind::Codex,
            rate_limit: None,
            reason: HandoffReason::Utilization,
        };
        let (event, payload, reason) =
            failed_start(Stage::Code, AgentKind::Codex, Some(&relaunch), "no binary");
        assert_eq!(event, "agent_handoff_relaunch_failed");
        assert!(reason.contains("after a utilization handoff"), "{reason}");
        assert!(!reason.contains("rate limit"), "{reason}");
        assert_eq!(payload["from_agent"], "claude", "{payload}");
    }

    /// The fns whose bodies write nothing to stdout before resume's follow (D-04).
    const RESUME_BODIES: [&str; 3] = ["resume", "resume_with_fallback", "resume_loaded"];

    /// Whether `code` calls `print!(` or `println!(` (not `eprint!(` / `eprintln!(`).
    fn prints_to_stdout(code: &str) -> bool {
        ["print!(", "println!("].iter().any(|needle| {
            code.match_indices(needle)
                .any(|(index, _)| !code[..index].ends_with('e'))
        })
    }

    /// Each line of [`RESUME_BODIES`] in `source` that writes to stdout: a `print!(` or
    /// `println!(` that is not an `eprint!(` or `eprintln!(`, or `io::stdout()`.
    fn resume_stdout_writers(source: &str) -> Vec<String> {
        let lines = non_test_code_lines(source);
        let owners = enclosing_top_level_fns(&lines);
        lines
            .iter()
            .zip(&owners)
            .filter_map(|(line, owner)| {
                let owner = owner.filter(|owner| RESUME_BODIES.contains(owner))?;
                let code = code_part(line);
                (prints_to_stdout(code) || code.contains("io::stdout()"))
                    .then(|| format!("{owner}: {}", line.trim()))
            })
            .collect()
    }

    /// D-04, operator decision 4: resume's own bodies write no stdout line before its
    /// follow; the follow's line is the only one.
    #[test]
    fn resume_writes_no_stdout_line_before_its_follow() {
        let mut found = resume_stdout_writers(include_str!("pipeline_launch.rs"));
        found.extend(resume_stdout_writers(include_str!("preflight.rs")));
        assert!(found.is_empty(), "stdout writers in resume: {found:#?}");
    }

    #[test]
    fn the_resume_stdout_scan_reports_a_planted_writer() {
        let planted = |body: &str| format!("fn resume_loaded() {{\n    {body}\n}}\n");
        assert_eq!(
            resume_stdout_writers(&planted("println!(\"x\");")).len(),
            1,
            "a println! is reported"
        );
        assert_eq!(
            resume_stdout_writers(&planted("let _ = writeln!(std::io::stdout(), \"x\");")).len(),
            1,
            "a stdout() writer is reported"
        );
        assert!(
            resume_stdout_writers(&planted("eprintln!(\"x\");")).is_empty(),
            "an eprintln! is not reported"
        );
        assert!(
            resume_stdout_writers(&planted("// println!(\"x\");")).is_empty(),
            "a commented println! is not reported"
        );
        assert!(
            resume_stdout_writers("fn other() {\n    println!(\"x\");\n}\n").is_empty(),
            "a writer outside resume's bodies is not reported"
        );
    }

    /// R3-C5: a refused handoff keeps its report on stdout, as before this phase; one
    /// that passes writes it to stderr, since the resume then follows.
    #[test]
    fn a_handoff_report_goes_to_stdout_on_refusal_and_stderr_when_it_passes() {
        assert_eq!(handoff_report_stream(true), ReportStream::Stdout);
        assert_eq!(handoff_report_stream(false), ReportStream::Stderr);
    }

    /// A state of `phase` at Code, saved stopped with `reason` and finished as given.
    fn save_a_stopped_code_run(root: &Path, phase: PhaseId, reason: &str, finished: bool) {
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        state.stopped = true;
        state.stop_reason = Some(reason.to_string());
        state.finished = finished;
        workflow::save_state(&state).unwrap();
    }

    /// A run token on which the operator's stop has been requested.
    fn a_stopped_token() -> StopToken {
        let token = StopToken::for_run();
        token.request_stop(StopSource::Socket);
        token
    }

    /// The `notify_fired` events naming stop `stopped`.
    fn stop_notifications(root: &Path) -> Vec<serde_json::Value> {
        events_named(root, "notify_fired")
            .into_iter()
            .filter(|event| event["stop"] == "stopped")
            .collect()
    }

    /// C4: a stop the gate wait recorded (`record_advance_stop`), which
    /// `record_runner_stop` leaves as it is, still notifies once at the runner's exit.
    #[test]
    fn a_stop_recorded_at_a_safe_point_notifies_once_at_exit() {
        const NAME: &str =
            "pipeline_launch::tests::a_stop_recorded_at_a_safe_point_notifies_once_at_exit";
        if !devflow_core::test_support::in_child_test(NAME) {
            let lines = notify_lines_from_a_child(NAME, "");
            assert_eq!(
                lines,
                vec![format!("phase 5551 stopped at code: {ADVANCE_STOP_REASON}")]
            );
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5551);
        save_a_stopped_code_run(root, phase, ADVANCE_STOP_REASON, false);

        let settled = settled_by_finish_or_stop(root, phase, &a_stopped_token());

        assert!(matches!(settled, Some(Settled::Exit(STOPPED_EXIT_CODE))));
        let fired = stop_notifications(root);
        assert_eq!(fired.len(), 1, "{fired:?}");
        assert_eq!(fired[0]["stage"], "code", "{fired:?}");
    }

    /// #374 / #527: a runner stop that landed still settles and notifies once when
    /// syncing the directory fails after the rename.
    #[test]
    fn a_runner_stop_written_but_not_known_durable_exits_143_and_notifies_once() {
        const NAME: &str = "pipeline_launch::tests::a_runner_stop_written_but_not_known_durable_exits_143_and_notifies_once";
        const REASON: &str = "stopped by the runner (Socket)";
        if !devflow_core::test_support::in_child_test(NAME) {
            assert_eq!(
                notify_lines_from_a_child(NAME, ""),
                vec![format!("phase 5861 stopped at code: {REASON}")]
            );
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5861);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        let path = workflow::state_path(root, phase);
        devflow_core::test_support::fail_next_dir_fsync_of(path.parent().unwrap());
        let settled = settled_by_finish_or_stop(root, phase, &a_stopped_token());

        let Some(Settled::Exit(code)) = settled else {
            panic!("the runner did not settle to an exit code");
        };
        assert_eq!(code, STOPPED_EXIT_CODE, "the runner misreported the stop");
        let on_disk = workflow::load_state(root, phase).unwrap();
        assert!(on_disk.stopped);
        assert_eq!(on_disk.stop_reason.as_deref(), Some(REASON));
        assert_eq!(events_named(root, "runner_stopped").len(), 1);
        assert!(events_named(root, "runner_stop_unrecorded").is_empty());
        assert_eq!(stop_notifications(root).len(), 1);
    }

    /// Control: a finished run with a stop requested exits 0 and sends no stop
    /// notification, since the finish wins.
    #[test]
    fn a_finished_run_sends_no_stop_notification() {
        const NAME: &str = "pipeline_launch::tests::a_finished_run_sends_no_stop_notification";
        if !devflow_core::test_support::in_child_test(NAME) {
            assert_eq!(notify_lines_from_a_child(NAME, ""), Vec::<String>::new());
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5552);
        save_a_stopped_code_run(root, phase, ADVANCE_STOP_REASON, true);

        let settled = settled_by_finish_or_stop(root, phase, &a_stopped_token());

        assert!(matches!(settled, Some(Settled::Exit(0))));
        assert!(events_named(root, "notify_fired").is_empty());
    }

    /// The hook's process start, its 100 ms poll and its group's reap, over a bound.
    const HOOK_CANCEL_SLACK: Duration = Duration::from_millis(500);

    /// C4: a stop notification whose hook never exits is cancelled at
    /// [`STOP_NOTIFY_BOUND`], so the runner's exit is not held by it, and the
    /// notification is still recorded.
    #[test]
    fn a_stop_notification_is_cancelled_at_its_bound() {
        const NAME: &str = "pipeline_launch::tests::a_stop_notification_is_cancelled_at_its_bound";
        if !devflow_core::test_support::in_child_test(NAME) {
            let lines = notify_lines_from_a_child(NAME, "; sleep 600");
            assert_eq!(lines.len(), 1, "the hook started: {lines:?}");
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5553);
        save_a_stopped_code_run(root, phase, ADVANCE_STOP_REASON, false);

        let started = std::time::Instant::now();
        let settled = settled_by_finish_or_stop(root, phase, &a_stopped_token());
        let took = started.elapsed();

        assert!(matches!(settled, Some(Settled::Exit(STOPPED_EXIT_CODE))));
        assert_eq!(stop_notifications(root).len(), 1);
        assert!(
            took < STOP_NOTIFY_BOUND + HOOK_CANCEL_SLACK,
            "the stop notification held the exit for {took:?}"
        );
    }

    /// #397 (D-07): the two stop-record waits (an advance's safe-point record that
    /// times out, then the runner's) together fit inside the stop budget's headroom, so
    /// the unit's SIGKILL never lands while a stop record waits on the state write lock.
    #[test]
    fn the_stop_record_waits_fit_inside_the_stop_headroom() {
        assert!(
            crate::stop_record::STOP_RECORD_WAIT * 2 < STOP_HEADROOM,
            "two stop-record waits of {:?} overrun STOP_HEADROOM ({STOP_HEADROOM:?})",
            crate::stop_record::STOP_RECORD_WAIT
        );
    }

    /// R3-M9: the runner's stop path (the agent's terminate wait, monitor's reader
    /// drain wait, the stop notification) leaves STOP_HEADROOM of the unit's stop
    /// timeout.
    #[test]
    fn the_stop_notification_fits_inside_the_units_stop_timeout() {
        assert_eq!(STOP_HEADROOM, Duration::from_secs(2));
        assert!(
            devflow_core::agent::TERMINATE_VERIFY_WAIT * 2 + STOP_NOTIFY_BOUND + STOP_HEADROOM
                <= crate::service::TIMEOUT_STOP_SEC
        );
    }

    /// A run of `phase` saved at Plan and not stopped, and the state as saved.
    fn save_a_launching_plan_run(root: &Path, phase: PhaseId) -> (State, serde_json::Value) {
        let mut state = State::new(
            phase,
            AgentKind::Claude,
            Mode::Supervise,
            root.to_path_buf(),
        );
        state.stage = Stage::Plan;
        workflow::save_state(&state).unwrap();
        let state = workflow::load_state(root, phase).unwrap();
        let written = serde_json::to_value(&state).unwrap();
        (state, written)
    }

    /// D-10: a failed `devflow resume` launch is a failure stop: the re-mark runs the
    /// hook once, after its `resume_launch_failed` record, with stop `failed`.
    #[test]
    fn a_failed_resume_launch_fires_the_hook_naming_failed() {
        const NAME: &str =
            "pipeline_launch::tests::a_failed_resume_launch_fires_the_hook_naming_failed";
        if !devflow_core::test_support::in_child_test(NAME) {
            let lines = notify_lines_from_a_child(NAME, "");
            assert_eq!(
                lines,
                vec!["phase 5571 resume launch failed: the unit did not start".to_string()]
            );
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5571);
        let (mut state, _) = save_a_launching_plan_run(root, phase);

        re_mark_stopped_after_failed_launch(
            &mut state,
            phase,
            "the unit did not start",
            false,
            None,
            None,
        );

        let names: Vec<String> = std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .map(|event| event["event"].as_str().unwrap_or_default().to_string())
            .collect();
        assert_eq!(names, ["resume_launch_failed", "notify_fired"]);
        let fired = events_named(root, "notify_fired");
        assert_eq!(fired[0]["stop"], "failed", "{fired:?}");
    }

    /// M1: the failed `resume --reviews` launch that restores the Plan cap's reason is
    /// still a failed launch, so it fires `failed` and never `until_cap`.
    #[test]
    fn a_failed_reviews_resume_launch_fires_failed_not_until_cap() {
        const NAME: &str =
            "pipeline_launch::tests::a_failed_reviews_resume_launch_fires_failed_not_until_cap";
        if !devflow_core::test_support::in_child_test(NAME) {
            assert_eq!(notify_lines_from_a_child(NAME, "").len(), 1);
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5572);
        let (mut state, written) = save_a_launching_plan_run(root, phase);

        re_mark_stopped_after_failed_launch(
            &mut state,
            phase,
            "the unit did not start",
            true,
            Some(&written),
            None,
        );

        assert_eq!(
            workflow::load_state(root, phase).unwrap().stop_reason,
            Some(crate::pipeline_gate::until_halt_reason(Stage::Plan)),
            "precondition: the branch that restores the Plan cap"
        );
        let stops: Vec<serde_json::Value> = events_named(root, "notify_fired")
            .into_iter()
            .map(|event| event["stop"].clone())
            .collect();
        assert_eq!(stops, [serde_json::json!("failed")]);
    }

    /// R3-M8: a failed resume launch's hook that never exits is cut off at
    /// [`STOP_NOTIFY_BOUND`], so it holds the failing verb about 2 s, and the
    /// notification is still recorded.
    #[test]
    fn a_failed_resume_launch_hook_is_cut_off_at_its_bound() {
        const NAME: &str =
            "pipeline_launch::tests::a_failed_resume_launch_hook_is_cut_off_at_its_bound";
        if !devflow_core::test_support::in_child_test(NAME) {
            assert_eq!(notify_lines_from_a_child(NAME, "; sleep 600").len(), 1);
            return;
        }
        crate::gate_notify::arm();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5573);
        let (mut state, _) = save_a_launching_plan_run(root, phase);

        let started = std::time::Instant::now();
        re_mark_stopped_after_failed_launch(
            &mut state,
            phase,
            "the unit did not start",
            false,
            None,
            None,
        );
        let took = started.elapsed();

        let stops: Vec<serde_json::Value> = events_named(root, "notify_fired")
            .into_iter()
            .map(|event| event["stop"].clone())
            .collect();
        assert_eq!(stops, [serde_json::json!("failed")]);
        assert!(
            took < STOP_NOTIFY_BOUND + HOOK_CANCEL_SLACK,
            "the failed launch's hook held the verb for {took:?}"
        );
    }

    // ---- #315 (D-09): a launch that fails inside the runner ends at a gate ----

    /// Run `name` in a child whose `PATH` holds only `git`, so every launch fails at
    /// `launch_stage`'s agent binary check (`ensure_agent_binary`), the seam the #315
    /// tests below use, and whose gate timeout is 20 s, so a gate nobody answers ends
    /// the child. `true` means this process is the child: run the body.
    fn in_launch_failure_child(name: &str) -> bool {
        if devflow_core::test_support::in_child_test(name) {
            return true;
        }
        let path_dir = agent_free_git_only_path_dir();
        let output = crate::test_support::run_hermetic_test_in_child(
            name,
            path_dir.path(),
            &[("DEVFLOW_GATE_TIMEOUT_SECS", std::ffi::OsStr::new("20"))],
        );
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, name);
        false
    }

    /// The `gate_fired` events recorded at `stage`, in order.
    fn gates_fired_at(root: &Path, stage: Stage) -> Vec<serde_json::Value> {
        events_named(root, "gate_fired")
            .into_iter()
            .filter(|event| event["stage"] == stage.to_string())
            .collect()
    }

    /// Settle `launch_err` as the runner's loop does, on a thread held at the gate it
    /// opens at `stage`; the state on disk at that gate, and whether `settle_advance`
    /// returned `Ok` once the gate was answered with an abort.
    fn settle_failed_launch_at_gate(
        root: &Path,
        phase: PhaseId,
        stage: Stage,
        launch_err: CliError,
    ) -> (State, bool) {
        let mut settled_ok = false;
        let at_gate = state_on_disk_at_gate(root, phase, stage, || {
            let settled = settle_advance(root, phase, &StopToken::for_run(), Err(launch_err));
            settled_ok = settled.is_ok();
        });
        (at_gate, settled_ok)
    }

    /// #315 reproduction 1: an ambiguous outcome re-drives Code and the re-drive's launch
    /// fails. The runner gates it: one `stage_failure` gate at Code naming the launch
    /// error, one `runner_advance_failed`, and `infra_failures` at 2 (the ambiguous
    /// outcome's own bump, then the failed launch's).
    #[test]
    fn a_failed_ambiguous_redrive_launch_opens_a_stage_failure_gate_naming_the_error() {
        const NAME: &str = "pipeline_launch::tests::a_failed_ambiguous_redrive_launch_opens_a_stage_failure_gate_naming_the_error";
        if !in_launch_failure_child(NAME) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5470);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        let Err(launch_err) = handle_ambiguous_outcome(
            root,
            &mut state,
            Stage::Code,
            Some("context canceled".into()),
        ) else {
            panic!("premise: the re-drive's launch must fail under a PATH with no agent");
        };
        let error_text = launch_err.to_string();
        let (at_gate, settled_ok) =
            settle_failed_launch_at_gate(root, phase, Stage::Code, launch_err);

        let fired = gates_fired_at(root, Stage::Code);
        assert_eq!(fired.len(), 1, "one gate at Code: {fired:?}");
        assert_eq!(fired[0]["gate_kind"], "stage_failure", "{fired:?}");
        assert!(
            fired[0]["context"]
                .as_str()
                .is_some_and(|context| context.contains(&error_text)),
            "the gate's context names the launch error `{error_text}`: {fired:?}"
        );
        let failed = events_named(root, "runner_advance_failed");
        assert_eq!(failed.len(), 1, "one runner_advance_failed: {failed:?}");
        assert_eq!(
            at_gate.infra_failures,
            2,
            "the ambiguous outcome and the failed launch are two infra failures; events: {:?}",
            events_named(root, "ambiguous_transport_retry")
        );
        assert!(
            settled_ok,
            "settle_advance returned an error after the gate"
        );
    }

    /// #315 reproduction 2: a transition from Code to Validate whose launch fails. The
    /// runner gates it at the stage the transition entered: one `stage_failure` gate at
    /// Validate naming the launch error, one `runner_advance_failed`, `infra_failures` 1.
    #[test]
    fn a_failed_transition_launch_opens_a_stage_failure_gate_naming_the_error() {
        const NAME: &str = "pipeline_launch::tests::a_failed_transition_launch_opens_a_stage_failure_gate_naming_the_error";
        if !in_launch_failure_child(NAME) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5471);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();

        let Err(launch_err) = crate::pipeline_gate::transition(root, &mut state, Stage::Validate)
        else {
            panic!("premise: the Validate launch must fail under a PATH with no agent");
        };
        assert_eq!(
            workflow::load_state(root, phase).unwrap().stage,
            Stage::Validate,
            "premise: the transition entered Validate before its launch failed"
        );
        let error_text = launch_err.to_string();
        let (at_gate, settled_ok) =
            settle_failed_launch_at_gate(root, phase, Stage::Validate, launch_err);

        let fired = gates_fired_at(root, Stage::Validate);
        assert_eq!(fired.len(), 1, "one gate at Validate: {fired:?}");
        assert_eq!(fired[0]["gate_kind"], "stage_failure", "{fired:?}");
        assert!(
            fired[0]["context"]
                .as_str()
                .is_some_and(|context| context.contains(&error_text)),
            "the gate's context names the launch error `{error_text}`: {fired:?}"
        );
        let failed = events_named(root, "runner_advance_failed");
        assert_eq!(failed.len(), 1, "one runner_advance_failed: {failed:?}");
        assert_eq!(failed[0]["stage"], "validate", "{failed:?}");
        assert_eq!(
            at_gate.infra_failures, 1,
            "the failed launch is one infra failure"
        );
        assert!(
            settled_ok,
            "settle_advance returned an error after the gate"
        );
    }

    /// #315 reproduction 3: a `stage_failure` gate at Code answered retry, whose relaunch
    /// fails with no canary recorded. The runner opens a second `stage_failure` gate at
    /// Code naming the launch error (answered abort here, so the run ends), never ending
    /// with an error and no gate open.
    #[test]
    fn a_failed_gate_answer_relaunch_opens_a_stage_failure_gate_naming_the_error() {
        const NAME: &str = "pipeline_launch::tests::a_failed_gate_answer_relaunch_opens_a_stage_failure_gate_naming_the_error";
        if !in_launch_failure_child(NAME) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5472);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Code;
        workflow::save_state(&state).unwrap();
        let answer = |approved: bool, abort: bool| devflow_core::gates::GateResponse {
            approved,
            abort,
            note: None,
            responded_by: Some("test".to_string()),
        };

        preanswer_gate(root, phase, Stage::Code, &answer(true, false));
        let Err(launch_err) = handle_stage_failure(
            root,
            &mut state,
            Stage::Code,
            Some("the agent failed".into()),
        ) else {
            panic!("premise: the retry's relaunch must fail under a PATH with no agent");
        };
        let error_text = launch_err.to_string();
        preanswer_gate(root, phase, Stage::Code, &answer(false, true));
        let settled = settle_advance(root, phase, &StopToken::for_run(), Err(launch_err));

        let fired = gates_fired_at(root, Stage::Code);
        assert_eq!(
            fired.len(),
            2,
            "the retried gate, then a second one: {fired:?}"
        );
        assert!(
            fired
                .iter()
                .all(|event| event["gate_kind"] == "stage_failure"),
            "{fired:?}"
        );
        assert!(
            fired[1]["context"]
                .as_str()
                .is_some_and(|context| context.contains(&error_text)),
            "the second gate's context names the launch error `{error_text}`: {fired:?}"
        );
        assert!(
            settled.is_ok(),
            "the failed relaunch ended the runner with an error instead of gating"
        );
    }
}
