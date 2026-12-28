//! A stopped runner notifies the operator exactly once, with stop `stopped`, from
//! the one Stopped site at its exit (54.3 C4, D-10), however it was waiting: at an
//! open gate, during a gate-entry hook that never exits, or while its agent works.
//!
//! Each run is launched by `devflow start` as a runner unit through the
//! `HermeticHome`'s fake `systemd-run`, with `DEVFLOW_GATE_NOTIFY_CMD` set on the
//! `start` child only, so the runner unit carries it (D-12). `devflow stop` stops the
//! unit through the fake `systemctl --user stop`, which SIGTERMs the runner and
//! SIGKILLs it after the unit's 10 s stop timeout, as the manager does.

mod common;

use common::HermeticPath;
use devflow_core::gates::{GATE_NOTIFY_CMD_ENV, GateFile, GateId, Gates};
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, Instant};

/// How long `devflow stop` may take, end to end, for a runner stopped during a hook
/// that never exits: the unit's stop timeout (`TIMEOUT_STOP_SEC`, 10 s, service.rs)
/// minus the headroom the runner's stop path keeps (`STOP_HEADROOM`, 2 s,
/// pipeline_launch.rs).
const STOP_WITHIN: Duration = Duration::from_secs(8);

/// How long a run takes to reach the point a test stops it at.
const REACH_WAIT: Duration = Duration::from_secs(60);

/// Whether #269 is live on this code: whether a runner parked at its Plan gate
/// launches the Plan agent after the gate is approved over a `stopped` flag written
/// by hand during the wait (D-02, D-32). Pinned by
/// `approve_after_a_hand_written_stop_at_a_gate_matches_the_269_verdict`, which fails
/// when the observed launch differs in either direction; the verdict is recorded in
/// 54.8-LIVENESS.md under `## #269 verdict (D-32, plan 54.8-16)`.
///
/// `false`: 54.8-41's fix made it so. 54.8-16 recorded `true` (the approve launched the
/// Plan agent over the stop); 54.8-41 flipped it as its RED step, and its fix
/// (`stop_record::honour_a_recorded_stop` in `settle_advance`) drops a launch handed back
/// while the state on disk reads stopped.
const ISSUE_269_LIVE: bool = false;

/// A fake `codex` for the #269 cell: it answers a `--version` probe as `sleep 60`
/// does, and on any other invocation (the Plan agent's launch) writes `launched`
/// beside itself, then sleeps.
const LAUNCH_MARKING_CODEX: &str = r#"if [ "$1" = "--version" ]; then sleep 60; exit 0; fi
: > "$(dirname "$0")/launched"
sleep 60"#;

fn git(root: &Path, args: &[&str]) {
    let output = devflow_core::test_support::git_command(root)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A `develop`-only repo whose ROADMAP names `phase`. With `context` it is otherwise a
/// valid project too: it carries the phase's CONTEXT.md, a planning config and a plan
/// that needs a human, which no mode approves, so `start --mode auto` parks at its Plan
/// preflight gate (gate_notify_persist_e2e.rs `init_start_repo`); without it, it is
/// stop_e2e.rs's supervised-run repo.
fn init_repo(root: &Path, phase: PhaseId, context: bool) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["checkout", "-q", "-b", "develop"]);
    std::fs::create_dir_all(root.join(".planning")).unwrap();
    std::fs::write(root.join("README.md"), "base\n").unwrap();
    std::fs::write(
        root.join(".planning/ROADMAP.md"),
        format!("# Roadmap\n\n### Phase {phase}: stop notify fixture\n"),
    )
    .unwrap();
    git(root, &["add", "README.md", ".planning/ROADMAP.md"]);
    if context {
        let context = common::write_phase_context(root, phase);
        let [config, plan] = common::write_plan_needing_a_human(root, phase);
        git(root, &["add", &context, &config, &plan]);
    }
    git(root, &["commit", "-q", "-m", "base"]);
}

/// A fake `claude` that answers its health check and delivery canary as
/// stop_e2e.rs's does, and for the stage turn works until it is killed.
const WORKING_CLAUDE: &str = r#"if [ "$1" = "--version" ]; then echo "2.1.220 (Claude Code)"; exit 0; fi
read -r turn
case "$turn" in
  *DEVFLOW_DELIVERY_CANARY_*)
    token=$(printf '%s' "$turn" | grep -o 'DEVFLOW_DELIVERY_CANARY_[0-9a-f]*' | head -1)
    printf '{"type":"result","subtype":"success","is_error":false,"session_id":"s-fake","result":"%s"}\n' "$token"
    exit 0
    ;;
esac
: > "$(dirname "$0")/working"
while :; do sleep 0.05; done"#;

/// One live run launched by `devflow start` with an appending notify hook. Its reaper
/// is declared first so it drops before the home and repository it needs.
struct Run {
    _reaper: common::LaunchedRunReaper,
    home: common::HermeticHome,
    _repo: tempfile::TempDir,
    fake_bin: common::FakeBin,
    _scratch: tempfile::TempDir,
    root: PathBuf,
    phase: PhaseId,
    marker: PathBuf,
    /// The shell `start` appended to the notify hook, which `resume` repeats.
    tail: String,
}

impl Run {
    /// A run parked at its Plan preflight gate because a plan needs a human, whose
    /// notify hook appends the hook's context to the marker and then runs `tail`.
    /// Returns once the gate's file is there and names that reason.
    fn at_its_plan_gate(phase: u32, tail: &str) -> Self {
        Self::parked_at_plan_gate(phase, "sleep 60", tail)
    }

    /// [`Run::at_its_plan_gate`] whose fake `codex` runs `body`.
    fn parked_at_plan_gate(phase: u32, body: &str, tail: &str) -> Self {
        let mut run = Self::new(phase, "codex", body, true);
        run.tail = tail.to_string();
        let output = run.start(&["--agent", "codex", "--mode", "auto"], tail);
        let (code, line) =
            common::follow_to_a_stop(&run.home, &run.root, &phase.to_string(), output, None);
        assert_eq!(code, 0, "{line}");
        assert!(
            line.starts_with(&format!("phase {phase}: waiting at its plan gate — ")),
            "{line}"
        );
        common::wait_for(
            || Gates::gate_path(&run.root, run.phase, Stage::Plan).exists(),
            REACH_WAIT,
            "the runner's Plan gate",
        );
        common::assert_parked_on_a_human_only_plan(&run.root, run.phase);
        run
    }

    /// A supervised run whose agent is working at Plan when this returns.
    fn with_its_agent_working(phase: u32) -> Self {
        let run = Self::new(phase, "claude", WORKING_CLAUDE, false);
        let output = run.start(
            &[
                "--agent",
                "claude",
                "--mode",
                "supervise",
                "--until",
                "code",
            ],
            "",
        );
        common::the_still_running_line(&output, &phase.to_string());
        common::wait_for(
            || run.fake_bin.path.join("working").exists(),
            REACH_WAIT,
            "the agent's stage turn",
        );
        run
    }

    fn new(phase: u32, agent: &str, body: &str, context: bool) -> Self {
        let home = common::HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        let phase = PhaseId::new(phase);
        init_repo(&root, phase, context);
        let scratch = tempfile::tempdir().unwrap();
        Self {
            _reaper: common::LaunchedRunReaper::for_home(&home, &root, phase),
            home,
            _repo: repo,
            fake_bin: common::fake_bin_dir_for(agent, body),
            marker: scratch.path().join("marker"),
            _scratch: scratch,
            root,
            phase,
            tail: String::new(),
        }
    }

    /// `devflow start` for the run's phase with `args`, `--no-worktree` and the
    /// appending hook followed by `tail` in its environment.
    fn start(&self, args: &[&str], tail: &str) -> Output {
        self.launching_verb(tail)
            .args(["start", "--phase", &self.phase.to_string()])
            .args(args)
            .arg("--no-worktree")
            .arg(&self.root)
            .output()
            .expect("run devflow start")
    }

    /// `devflow resume --phase N <root>`, with the run's PATH and the notify hook
    /// `start` had.
    fn resume(&self) -> Output {
        self.launching_verb(&self.tail)
            .args(["resume", "--phase", &self.phase.to_string()])
            .arg(&self.root)
            .output()
            .expect("run devflow resume")
    }

    /// A `devflow` command in the run's root with the fake agent first on PATH and the
    /// appending notify hook followed by `tail`, for a verb that launches a runner.
    fn launching_verb(&self, tail: &str) -> std::process::Command {
        let existing = std::env::var_os("PATH").unwrap_or_default();
        let path = format!(
            "{}:{}",
            self.fake_bin.path.display(),
            existing.to_string_lossy()
        );
        let mut command = common::hermetic_devflow(&self.home);
        command.current_dir(&self.root).hermetic_path(path).env(
            GATE_NOTIFY_CMD_ENV,
            format!(
                "printf '%s\\n' \"$DEVFLOW_GATE_CONTEXT\" >> '{}'{tail}",
                self.marker.display()
            ),
        );
        command
    }

    /// `devflow gate <args> --project <root>`.
    fn gate(&self, args: &[&str]) -> Output {
        common::hermetic_devflow(&self.home)
            .arg("gate")
            .args(args)
            .arg("--project")
            .arg(&self.root)
            .current_dir(&self.root)
            .output()
            .expect("run devflow gate")
    }

    /// The `gate_id` `stage`'s gate file names, `None` while there is no readable one.
    fn gate_id(&self, stage: Stage) -> Option<String> {
        let contents =
            std::fs::read_to_string(Gates::gate_path(&self.root, self.phase, stage)).ok()?;
        serde_json::from_str::<GateFile>(&contents)
            .ok()
            .map(|gate| gate.gate_id)
    }

    /// `devflow stop --phase N` and how long it took; asserts it reported the unit
    /// stopped.
    fn stop(&self) -> Duration {
        let started = Instant::now();
        let output = common::hermetic_devflow(&self.home)
            .args(["stop", "--phase", &self.phase.to_string()])
            .current_dir(&self.root)
            .output()
            .expect("run devflow stop");
        let took = started.elapsed();
        let shown = format!(
            "exit {:?}\nstdout: {}\nstderr: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "devflow stop: {shown}");
        assert!(
            shown.contains(&format!("stop: phase {} stopped (", self.phase)),
            "devflow stop reports the recorded stop: {shown}"
        );
        took
    }

    /// Whether a runner the fake `systemd-run` recorded for this run still runs the
    /// runner verb.
    fn a_runner_runs(&self) -> bool {
        let Ok(entries) = std::fs::read_dir(self.home.service_bin()) else {
            return false;
        };
        entries
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "pid"))
            .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
            .filter_map(|text| text.trim().parse::<u32>().ok())
            .any(common::runs_the_runner_verb)
    }

    fn events(&self) -> Vec<Value> {
        std::fs::read_to_string(devflow_core::events::events_path(&self.root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect()
    }

    /// The marker's lines.
    fn marker_lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.marker)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Exactly one `notify_fired` with stop `stopped`, after the run's `recorded`
    /// event, and exactly one marker line naming the stop.
    fn assert_one_stop_notification(&self, recorded: &str) {
        let events = self.events();
        let names: Vec<&str> = events
            .iter()
            .map(|event| event["event"].as_str().unwrap_or_default())
            .collect();
        let recorded_at = names
            .iter()
            .position(|name| *name == recorded)
            .unwrap_or_else(|| panic!("no `{recorded}` event: {names:?}"));
        let stops: Vec<usize> = events
            .iter()
            .enumerate()
            .filter(|(_, event)| event["event"] == "notify_fired" && event["stop"] == "stopped")
            .map(|(at, _)| at)
            .collect();
        assert_eq!(stops.len(), 1, "one stop notification: {names:?}");
        assert!(
            stops[0] > recorded_at,
            "notified after `{recorded}`: {names:?}"
        );
        let prefix = format!("phase {} stopped at ", self.phase);
        let lines = self.marker_lines();
        let stop_lines: Vec<&String> = lines
            .iter()
            .filter(|line| line.starts_with(&prefix))
            .collect();
        assert_eq!(
            stop_lines.len(),
            1,
            "one stop line in the hook's marker: {lines:?}"
        );
    }
}

/// C4: a runner stopped while it waits at an open gate, whose stop the gate wait
/// records (`advance_stopped`), sends one `stopped` notification.
#[test]
fn a_runner_stopped_at_an_open_gate_notifies_once() {
    let run = Run::at_its_plan_gate(141, "");
    common::wait_for(
        || !run.marker_lines().is_empty(),
        REACH_WAIT,
        "the gate entry's hook line",
    );

    run.stop();

    run.assert_one_stop_notification("advance_stopped");
}

/// R2-C2, R3-M9: a stop during a gate-entry hook that never exits cuts the hook off,
/// the gate wait records the stop, the one `stopped` notification is cut off at its
/// bound, and `devflow stop` returns well inside the unit's stop timeout.
#[test]
fn a_runner_stopped_during_a_hanging_gate_hook_records_its_stop_and_notifies_once() {
    let run = Run::at_its_plan_gate(142, "; sleep 30");
    common::wait_for(
        || !run.marker_lines().is_empty(),
        REACH_WAIT,
        "the gate entry's hook line",
    );

    let took = run.stop();

    assert!(
        took < STOP_WITHIN,
        "devflow stop took {took:?} with a hanging hook"
    );
    run.assert_one_stop_notification("advance_stopped");
}

/// C4: a runner stopped while its agent works, whose stop the runner records
/// (`runner_stopped`), sends one `stopped` notification.
#[test]
fn a_runner_stopped_while_its_agent_works_notifies_once() {
    let run = Run::with_its_agent_working(143);

    run.stop();

    run.assert_one_stop_notification("runner_stopped");
}

/// D-32: a run stopped with `devflow stop` while it waits at its Plan gate, then
/// resumed with `devflow resume`, parks at a new gate, and `devflow gate approve` with
/// the old gate's id is refused with the gate-changed message. Nothing is published
/// for the old id anywhere an answer can land: no answer file at the old id's or the
/// new id's path, and no set-aside answer labelled with the old id (an answer
/// published and then set aside by the writer's re-check would leave one). The new
/// gate stays open.
#[test]
fn a_stop_at_an_open_gate_then_resume_refuses_the_old_gate_id() {
    let run = Run::at_its_plan_gate(146, "");
    let old = run
        .gate_id(Stage::Plan)
        .expect("the parked run's Plan gate id");

    run.stop();
    let output = run.resume();
    let (code, line) = common::follow_to_a_stop(&run.home, &run.root, "146", output, None);
    assert_eq!(code, 0, "{line}");
    assert!(
        line.starts_with("phase 146: waiting at its plan gate — "),
        "{line}"
    );
    common::wait_for(
        || run.gate_id(Stage::Plan).is_some_and(|id| id != old),
        REACH_WAIT,
        "the resumed run's new Plan gate",
    );
    common::assert_parked_on_a_human_only_plan(&run.root, run.phase);
    let new = run
        .gate_id(Stage::Plan)
        .expect("the resumed run's Plan gate id");

    let approve = run.gate(&["approve", "146", "--stage", "plan", "--gate-id", &old]);
    let shown = format!(
        "exit {:?}\nstdout: {}\nstderr: {}",
        approve.status.code(),
        String::from_utf8_lossy(&approve.stdout),
        String::from_utf8_lossy(&approve.stderr)
    );

    // No publication first, so a break that reaches the publication fails here and
    // not only on the message below.
    for id in [&old, &new] {
        let path = Gates::answer_path(
            &run.root,
            run.phase,
            Stage::Plan,
            &GateId::parse(id).expect("a gate id the runner wrote"),
        );
        assert!(
            !path.exists(),
            "an answer was published at {}: {shown}",
            path.display()
        );
    }
    let set_aside: Vec<_> = Gates::quarantined(&run.root)
        .into_iter()
        .filter(|answer| answer.label == old)
        .collect();
    assert!(
        set_aside.is_empty(),
        "an answer for the old gate {old} was published and set aside: {set_aside:?}\n{shown}"
    );

    let stderr = String::from_utf8_lossy(&approve.stderr);
    assert!(
        !approve.status.success(),
        "the old gate id answered: {shown}"
    );
    assert!(
        stderr.contains(&format!("not gate {old}")) && stderr.contains("nothing was written"),
        "not the gate-changed refusal: {shown}"
    );
    assert_eq!(
        run.gate_id(Stage::Plan).as_deref(),
        Some(new.as_str()),
        "the new gate stays open: {shown}"
    );
}

/// D-32, D-02: #269's deciding cell. A runner parked at its Plan gate has `stopped`
/// written to its state by hand (through `workflow::update_state`, as the issue's
/// repro wrote it, not through `devflow stop`), the gate is approved, and the test
/// observes whether the Plan agent launches: the fake agent's `launched` file or a
/// Plan `stage_launched` after the approve is a launch; the runner ending with
/// neither is none. Neither within [`REACH_WAIT`] is an undecided run and fails. The
/// observation must equal [`ISSUE_269_LIVE`].
#[test]
fn approve_after_a_hand_written_stop_at_a_gate_matches_the_269_verdict() {
    let run = Run::parked_at_plan_gate(147, LAUNCH_MARKING_CODEX, "");
    let launched_file = run.fake_bin.path.join("launched");
    assert!(
        !launched_file.exists(),
        "the agent launched while the run was parked at its gate"
    );

    devflow_core::workflow::update_state(&run.root, run.phase, |state| {
        state.stopped = true;
        state.stop_reason = Some("hand-written stop (D-32 #269 cell)".to_string());
        Ok::<(), devflow_core::workflow::WorkflowError>(())
    })
    .expect("write the hand-written stop");
    let events_before = run.events().len();

    let approve = run.gate(&["approve", "147", "--stage", "plan"]);
    let shown = format!(
        "approve exit {:?}\nstdout: {}\nstderr: {}",
        approve.status.code(),
        String::from_utf8_lossy(&approve.stdout),
        String::from_utf8_lossy(&approve.stderr)
    );

    let plan_launched_after = |events: &[Value]| {
        events.iter().skip(events_before).any(|event| {
            event["event"] == "stage_launched" && event["stage"] == Stage::Plan.to_string()
        })
    };
    let started = Instant::now();
    let launched = loop {
        if launched_file.exists() || plan_launched_after(&run.events()) {
            break true;
        }
        if !run.a_runner_runs() {
            // The runner is gone: one last look for a launch it made on its way out.
            break launched_file.exists() || plan_launched_after(&run.events());
        }
        assert!(
            started.elapsed() < REACH_WAIT,
            "#269 cell undecided after {REACH_WAIT:?}: no launch and the runner still runs; \
             events after the approve: {:?}\n{shown}",
            event_names(&run.events()[events_before..])
        );
        std::thread::sleep(Duration::from_millis(25));
    };

    assert_eq!(
        launched,
        ISSUE_269_LIVE,
        "#269 cell: the Plan agent {} after the approve over a hand-written stop \
         (ISSUE_269_LIVE = {ISSUE_269_LIVE}); events after the approve: {:?}\n{shown}",
        if launched {
            "launched"
        } else {
            "did not launch"
        },
        event_names(&run.events()[events_before..])
    );
}

/// The `event` names of `events`, in order.
fn event_names(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|event| event["event"].as_str().unwrap_or_default().to_string())
        .collect()
}
