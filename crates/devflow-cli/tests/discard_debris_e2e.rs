//! `devflow discard --phase N` on the debris a killed run can leave (D-06): gate files
//! nothing waits on and hold temps whose creator died, including a phase with no run
//! state, worktree or branch. A gate whose waiter registration is held is refused.
//!
//! Every devflow child is built by [`common::hermetic_devflow`].

mod common;

use devflow_core::gates::{GateKind, Gates};
use devflow_core::liveness;
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

/// A pid no process has: above any `pid_max` Linux allows, and inside the `1..=i32::MAX`
/// range a hold temp's name may carry, so its creator reads as dead.
const DEAD_PID: i32 = i32::MAX;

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

/// A repository with one commit on `develop`, and the scratch home its devflow
/// children use.
struct Case {
    root: PathBuf,
    phase: PhaseId,
    _repo: tempfile::TempDir,
    /// Declared last so it drops after the rest of the case.
    home: common::HermeticHome,
}

impl Case {
    /// A repository with no run state, worktree or branch for `phase`, whose phase
    /// holder and runner lock files exist unheld, as a run that ended leaves them.
    fn new(phase: PhaseId) -> Self {
        let repo = tempfile::tempdir().unwrap();
        // The binary canonicalizes the project root, so the case must too.
        let root = repo.path().canonicalize().unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["config", "user.email", "devflow@example.com"]);
        git(&root, &["config", "user.name", "DevFlow Tests"]);
        git(&root, &["config", "commit.gpgsign", "false"]);
        git(&root, &["config", "core.hooksPath", "/dev/null"]);
        git(&root, &["checkout", "-q", "-b", "develop"]);
        fs::write(root.join("README.md"), "base\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-q", "-m", "base"]);
        drop(liveness::claim_phase_holder(&root, phase).expect("create the holder file"));
        drop(liveness::claim_runner_lock(&root, phase).expect("create the runner lock file"));
        Self {
            root,
            phase,
            _repo: repo,
            home: common::HermeticHome::new(),
        }
    }

    /// `devflow discard --phase N` on the repository.
    fn discard(&self) -> Output {
        common::hermetic_devflow(&self.home)
            .args(["discard", "--phase", &self.phase.to_string()])
            .arg(&self.root)
            .current_dir(&self.root)
            .output()
            .expect("run devflow discard")
    }

    /// The phase's files in the gates directory, by name.
    fn gate_files(&self) -> Vec<String> {
        let prefix = format!("{}-", self.phase.padded());
        let Ok(entries) = fs::read_dir(Gates::dir(&self.root)) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.trim_start_matches('.').starts_with(&prefix))
            .collect();
        names.sort();
        names
    }

    /// The lock files discard must never remove: the phase holder and the runner lock.
    fn assert_lock_files_remain(&self, out: &Output) {
        for path in [
            liveness::phase_holder_path(&self.root, self.phase),
            liveness::runner_lock_path(&self.root, self.phase),
        ] {
            assert!(
                path.is_file(),
                "lock file {} removed by discard:\n{}",
                path.display(),
                text(out)
            );
        }
    }
}

/// stdout and stderr of `out`, for failure messages.
fn text(out: &Output) -> String {
    format!(
        "status {:?}\n--- stdout ---\n{}\n--- stderr ---\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// A hold temp beside `final_path`, as a creator with `pid` leaves one mid-take.
fn hold_temp(final_path: &Path, pid: i32) -> PathBuf {
    let name = final_path.file_name().unwrap().to_string_lossy();
    let temp = final_path.with_file_name(format!(".{name}.{pid}.0{}", liveness::HOLD_TEMP_SUFFIX));
    fs::create_dir_all(temp.parent().unwrap()).unwrap();
    fs::write(&temp, "").unwrap();
    temp
}

/// D-06: a phase with nothing but a gate request and an abandoned waiter registration
/// (no state, worktree or branch) is not refused: discard lists the gate files, removes
/// them and exits 0.
#[test]
fn discard_removes_the_orphan_gate_files_of_a_gate_only_phase() {
    let case = Case::new(PhaseId::new(71));
    let gate = Gates::open_gate(
        &case.root,
        case.phase,
        Stage::Code,
        GateKind::StageFailure,
        "a gate a killed run left",
    )
    .expect("open the gate")
    .gate_id;
    drop(Gates::register_waiter(&case.root, case.phase, Stage::Code, &gate).expect("register"));
    let request = Gates::gate_path(&case.root, case.phase, Stage::Code);
    assert_eq!(case.gate_files().len(), 2, "fixture: request and waiter");

    let out = case.discard();
    assert!(out.status.success(), "discard refused:\n{}", text(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let listing = stdout.split("\nremoved ").next().unwrap_or_default();
    assert!(
        listing.contains(&request.display().to_string()),
        "the listing names the gate request before any removal:\n{}",
        text(&out)
    );
    assert!(
        case.gate_files().is_empty(),
        "gate file left: {:?}\n{}",
        case.gate_files(),
        text(&out)
    );
    case.assert_lock_files_remain(&out);
}

/// #557: a question server's pickup receipt (`NN-{stage}.{gate_id}.taken.json`), left
/// behind when its event could not be appended, is a gate file `start` refuses over and
/// points at discard for. No gate close removes it (core does not own it), so discard
/// removes it itself: a phase with nothing else is discarded, exit 0, the file gone and
/// named as removed.
#[test]
fn discard_removes_a_pickup_receipt_left_behind() {
    let case = Case::new(PhaseId::new(72));
    let gates = Gates::dir(&case.root);
    fs::create_dir_all(&gates).unwrap();
    let name = format!("{}-code.00000000000000a1.taken.json", case.phase.padded());
    let receipt = gates.join(&name);
    fs::write(&receipt, "{}\n").unwrap();
    assert_eq!(case.gate_files(), [name], "fixture: only the receipt");

    let out = case.discard();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("is still there"),
        "discard left the receipt it listed:\n{}",
        text(&out)
    );
    assert!(out.status.success(), "discard failed:\n{}", text(&out));
    assert!(
        stdout.contains(&format!("removed gate file {}", receipt.display())),
        "the removed receipt is not named:\n{}",
        text(&out)
    );
    assert!(
        case.gate_files().is_empty(),
        "gate file left: {:?}\n{}",
        case.gate_files(),
        text(&out)
    );
    case.assert_lock_files_remain(&out);
}

/// #557 (review round 2): a file that only ends like a pickup receipt
/// (`NN-{stage}.notes.taken.json`: `notes` is no gate id) is not one DevFlow wrote, so
/// discard does not delete it. It is reported as still there, as any other file of the
/// phase a gate close leaves, and discard exits non-zero.
#[test]
fn discard_leaves_a_taken_json_that_is_not_a_pickup_receipt() {
    let case = Case::new(PhaseId::new(73));
    let gates = Gates::dir(&case.root);
    fs::create_dir_all(&gates).unwrap();
    let name = format!("{}-code.notes.taken.json", case.phase.padded());
    let notes = gates.join(&name);
    fs::write(&notes, "an operator's file\n").unwrap();

    let out = case.discard();
    assert!(
        notes.is_file(),
        "discard deleted a file that is not a pickup receipt:\n{}",
        text(&out)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains(&format!(
            "warning: the gate file {} is still there",
            notes.display()
        )),
        "the file left is not reported:\n{}",
        text(&out)
    );
    assert!(!out.status.success(), "discard exited 0:\n{}", text(&out));
}

/// #557 (review round 2): a question server closing its question has finished its
/// waiter registration but still holds the stage's ask lock, with its pickup receipt
/// on disk. Discard must not unlink that receipt under it: while the stage's ask lock
/// is held, discard refuses, names the receipt, and removes nothing. Once the lock is
/// free the receipt is a leftover, and discard removes it.
#[test]
fn discard_refuses_a_pickup_receipt_whose_question_server_is_still_closing() {
    let case = Case::new(PhaseId::new(74));
    let gates = Gates::dir(&case.root);
    fs::create_dir_all(&gates).unwrap();
    let name = format!("{}-code.00000000000000a1.taken.json", case.phase.padded());
    let receipt = gates.join(&name);
    fs::write(&receipt, "{}\n").unwrap();
    let closing = liveness::claim_ask_lock(&case.root, case.phase, Stage::Code)
        .expect("probe the ask lock")
        .expect("hold the stage's ask lock, as a closing question server does");

    let out = case.discard();
    assert!(
        receipt.is_file(),
        "discard removed the receipt of a question server still closing:\n{}",
        text(&out)
    );
    assert!(
        !out.status.success(),
        "discard exited 0 with a question server still closing:\n{}",
        text(&out)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("refusing to discard phase 74")
            && stderr.contains(&receipt.display().to_string())
            && stderr.contains("question server")
            && stderr.contains("nothing was removed"),
        "the refusal does not name the receipt and the closing question server:\n{}",
        text(&out)
    );

    drop(closing);
    let out = case.discard();
    assert!(
        out.status.success() && !receipt.exists(),
        "control: with the ask lock free, discard removes the leftover receipt:\n{}",
        text(&out)
    );
}

/// #557 (review round 2): a pickup receipt discard cannot remove is a failure with
/// one warning naming it: no "removed gate file" line for it, no second warning, and a
/// non-zero exit. The fixture is a non-empty directory under the receipt's name, which
/// no user can unlink, so the test does not depend on file permissions.
#[test]
fn a_pickup_receipt_discard_cannot_remove_is_one_warning_and_a_failure() {
    let case = Case::new(PhaseId::new(75));
    let gates = Gates::dir(&case.root);
    let name = format!("{}-code.00000000000000a1.taken.json", case.phase.padded());
    let receipt = gates.join(&name);
    fs::create_dir_all(&receipt).unwrap();
    fs::write(receipt.join("held"), "").unwrap();

    let out = case.discard();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let about_it: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains(&name))
        .filter(|line| line.starts_with("warning:") || line.starts_with("removed "))
        .collect();
    assert!(
        matches!(about_it[..], [line] if line.starts_with(&format!(
            "warning: could not remove the pickup receipt {}",
            receipt.display()
        ))),
        "expected exactly one warning about the receipt and no removed line, found \
         {about_it:?}:\n{}",
        text(&out)
    );
    assert!(
        !out.status.success(),
        "discard exited 0 with a receipt it could not remove:\n{}",
        text(&out)
    );
    assert!(receipt.is_dir(), "the fixture is gone:\n{}", text(&out));
}

/// D-06: discard removes the phase's hold temps whose creator died, in `.devflow/` and
/// in the gates directory, on a phase with nothing else. Control: a temp of the same
/// phase whose creator is this live test process is kept.
#[test]
fn discard_removes_a_phases_hold_temps() {
    let case = Case::new(PhaseId::new(72));
    let holder = liveness::phase_holder_path(&case.root, case.phase);
    let waiter = Gates::dir(&case.root).join(format!("{}-code.abc.waiter", case.phase.padded()));
    let dead = [hold_temp(&holder, DEAD_PID), hold_temp(&waiter, DEAD_PID)];
    let own_pid = i32::try_from(std::process::id()).unwrap();
    let alive = hold_temp(&liveness::runner_lock_path(&case.root, case.phase), own_pid);

    let out = case.discard();
    assert!(out.status.success(), "discard refused:\n{}", text(&out));
    for temp in &dead {
        assert!(
            !temp.exists(),
            "hold temp left: {}\n{}",
            temp.display(),
            text(&out)
        );
    }
    assert!(
        alive.exists(),
        "control: a temp whose creator is alive was removed:\n{}",
        text(&out)
    );
    case.assert_lock_files_remain(&out);
}

/// D-06, T-52.2-22: a gate whose waiter registration is held is refused, and its gate
/// file stays. Control: once the waiter lets go, the same discard removes it.
#[test]
fn discard_refuses_a_gate_whose_waiter_is_live() {
    let case = Case::new(PhaseId::new(73));
    let gate = Gates::open_gate(
        &case.root,
        case.phase,
        Stage::Plan,
        GateKind::StageFailure,
        "a gate something still waits on",
    )
    .expect("open the gate")
    .gate_id;
    let registration =
        Gates::register_waiter(&case.root, case.phase, Stage::Plan, &gate).expect("register");
    let request = Gates::gate_path(&case.root, case.phase, Stage::Plan);

    let out = case.discard();
    assert!(
        request.is_file(),
        "live waiter's gate removed:\n{}",
        text(&out)
    );
    assert!(!out.status.success(), "discard exited 0:\n{}", text(&out));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("live waiter") && stderr.contains("nothing was removed"),
        "the refusal names the live waiter and that nothing was removed:\n{}",
        text(&out)
    );
    case.assert_lock_files_remain(&out);

    drop(registration);
    let out = case.discard();
    assert!(
        out.status.success(),
        "control: discard proceeds:\n{}",
        text(&out)
    );
    assert!(
        case.gate_files().is_empty(),
        "control: gate file left once the waiter let go: {:?}\n{}",
        case.gate_files(),
        text(&out)
    );
    case.assert_lock_files_remain(&out);
}

/// A [`Case`] with a saved, stopped run state for `phase` and two answered
/// questions in the event log: `q-run` of that run and `q-other` of an
/// earlier one. Returns the run's `started_at`.
fn case_with_a_run(phase: PhaseId) -> (Case, String) {
    let case = Case::new(phase);
    let mut state = devflow_core::state::State::new(
        phase,
        devflow_core::state::AgentKind::Claude,
        devflow_core::mode::Mode::Auto,
        case.root.clone(),
    );
    state.stopped = true;
    devflow_core::workflow::save_state(&state).unwrap();
    let started_at = state.started_at.clone();
    let phase_number = phase.to_string().parse::<u64>().unwrap();
    let options = serde_json::json!([{"id": "a", "label": "A"}, {"id": "b", "label": "B"}]);
    let mut lines = String::new();
    for (ts, question_id, run) in [(10, "q-run", started_at.as_str()), (12, "q-other", "1")] {
        let asked = serde_json::json!({
            "v": 1, "ts": ts, "phase": phase_number, "event": "question_asked",
            "stage": "code", "question_id": question_id, "kind": "decision",
            "question": "Which?", "options": options, "run_started_at": run,
            "triage": {"outcome": "decided", "top_option": "a"},
        });
        let answered = serde_json::json!({
            "v": 1, "ts": ts + 1, "phase": phase_number, "event": "question_answered",
            "stage": "code", "question_id": question_id, "answer": {"option_id": "a"},
            "policy": "triage", "answered_by": "triage:jev",
        });
        lines.push_str(&format!("{asked}\n{answered}\n"));
    }
    fs::write(devflow_core::events::events_path(&case.root), lines).unwrap();
    (case, started_at)
}

impl Case {
    /// `devflow <args>` on the repository, as the operator.
    fn devflow(&self, args: &[&str]) -> Output {
        common::hermetic_devflow(&self.home)
            .args(args)
            .env_remove("DEVFLOW_ANSWERED_BY")
            .current_dir(&self.root)
            .output()
            .expect("run devflow")
    }

    fn log(&self) -> String {
        fs::read_to_string(devflow_core::events::events_path(&self.root)).unwrap()
    }

    /// `devflow ledger override` of `question_id` to option `b`.
    fn override_to_b(&self, question_id: &str) -> Output {
        let phase = self.phase.to_string();
        let root = self.root.display().to_string();
        let args = ["ledger", "override", &phase, "--question-id", question_id];
        self.devflow(&[&args[..], &["--option", "b", "--project", &root]].concat())
    }
}

/// The `run_discarded` events in `log`.
fn run_discarded_events(log: &str) -> Vec<serde_json::Value> {
    log.lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|event| event["event"] == "run_discarded")
        .collect()
}

/// D-16: discard keeps the event log, every earlier line unchanged, and adds
/// one `run_discarded` naming the run; the ledger still lists its questions.
#[test]
fn the_ledger_survives_discard() {
    let (case, started_at) = case_with_a_run(PhaseId::new(81));
    let before = case.log();

    let out = case.discard();
    assert!(out.status.success(), "discard refused:\n{}", text(&out));
    let after = case.log();
    assert!(
        after.starts_with(&before),
        "earlier lines changed:\n{after}"
    );
    let discarded = run_discarded_events(&after);
    assert_eq!(discarded.len(), 1, "{after}");
    assert_eq!(discarded[0]["started_at"], started_at.as_str(), "{after}");

    let root = case.root.display().to_string();
    let ledger = case.devflow(&["ledger", "81", &root, "--json"]);
    assert!(ledger.status.success(), "ledger failed:\n{}", text(&ledger));
    let json: serde_json::Value = serde_json::from_slice(&ledger.stdout).unwrap();
    let ids: Vec<&str> = json["decided"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["question_id"].as_str())
        .collect();
    assert_eq!(ids, ["q-run", "q-other"], "{json}");
}

/// D-16: `.devflow/calibration.jsonl` survives `devflow discard` byte for
/// byte, like the event log. Control: the gate request and waiter planted
/// beside it are removed and the log gains one `run_discarded`, so the
/// discard ran and removed what it removes.
#[test]
fn the_calibration_history_survives_discard() {
    let (case, _) = case_with_a_run(PhaseId::new(83));
    let gate = Gates::open_gate(
        &case.root,
        case.phase,
        Stage::Code,
        GateKind::StageFailure,
        "a gate a killed run left",
    )
    .expect("open the gate")
    .gate_id;
    drop(Gates::register_waiter(&case.root, case.phase, Stage::Code, &gate).expect("register"));
    assert_eq!(case.gate_files().len(), 2, "fixture: request and waiter");
    let history = devflow_core::calibration::calibration_path(&case.root);
    let proposal = serde_json::json!({
        "v": 1, "record": "proposal", "proposal_id": "a1b2c3d4e5f60718", "ts": 1,
        "model": devflow_core::auto_answer::DEFAULT_MODEL, "labels_total": 20,
        "window_labels": 20, "last_label": "20:q20", "outcome": "escalate_all",
        "pre_check_threshold": null, "threshold": null,
        "rule_pre_check": {"choice": "none_qualifies"},
        "rule_option": {"choice": "not_computed"},
        "proposed_pre_check": null, "proposed_option": null, "bounded_by": [],
        "in_force_threshold": 0.92, "in_force_pre_check_threshold": 0.37,
        "explicit_threshold": null, "explicit_pre_check_threshold": null,
    });
    fs::write(&history, format!("{proposal}\n")).unwrap();
    let before = fs::read(&history).unwrap();

    let out = case.discard();
    assert!(out.status.success(), "discard refused:\n{}", text(&out));
    assert_eq!(fs::read(&history).unwrap(), before, "the history changed");
    assert!(case.gate_files().is_empty(), "{:?}", case.gate_files());
    let after = case.log();
    assert_eq!(run_discarded_events(&after).len(), 1, "{after}");
}

/// T-54-35: a discard whose `run_discarded` record cannot be written removes
/// nothing. Control: the same fixture with a writable log is removed and
/// gains the record.
#[test]
fn a_discard_whose_record_cannot_be_written_removes_nothing() {
    let (case, _) = case_with_a_run(PhaseId::new(82));
    let log = devflow_core::events::events_path(&case.root);
    fs::remove_file(&log).unwrap();
    fs::create_dir(&log).unwrap();
    let state = devflow_core::workflow::state_path(&case.root, case.phase);

    let out = case.discard();
    assert!(!out.status.success(), "discard succeeded:\n{}", text(&out));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("events.jsonl"), "{}", text(&out));
    assert!(stderr.contains("nothing was removed"), "{}", text(&out));
    assert!(state.exists(), "the run state was removed:\n{}", text(&out));

    let (control, _) = case_with_a_run(PhaseId::new(82));
    let out = control.discard();
    assert!(
        out.status.success(),
        "control: discard refused:\n{}",
        text(&out)
    );
    assert!(
        !devflow_core::workflow::state_path(&control.root, control.phase).exists(),
        "control: the run state was kept:\n{}",
        text(&out)
    );
    assert_eq!(run_discarded_events(&control.log()).len(), 1);
}

/// D-16: after discard, an override of a question of the discarded run is
/// refused naming discard and writes nothing. Control: a question of another
/// run is accepted.
#[test]
fn an_override_from_a_discarded_run_names_discard() {
    let (case, _) = case_with_a_run(PhaseId::new(83));
    let out = case.discard();
    assert!(out.status.success(), "discard refused:\n{}", text(&out));
    let before = case.log();

    let out = case.override_to_b("q-run");
    assert!(
        !out.status.success(),
        "the override was accepted:\n{}",
        text(&out)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("devflow discard"), "{}", text(&out));
    assert_eq!(case.log(), before, "the refused override wrote to the log");

    let out = case.override_to_b("q-other");
    assert!(
        out.status.success(),
        "control: the override was refused:\n{}",
        text(&out)
    );
}

/// Discarding a phase removes its machine-global roots registry entry once the
/// run state is cleared. Control: a sibling phase's entry in the same project
/// remains.
#[test]
fn discard_removes_the_phases_roots_registry_entry() {
    let (case, _) = case_with_a_run(PhaseId::new(84));
    let sibling = PhaseId::new(85);
    let cache = case.home.cache_dir();
    devflow_core::registry::register_in(&cache, &case.root, case.phase)
        .expect("register discarded phase");
    devflow_core::registry::register_in(&cache, &case.root, sibling)
        .expect("register sibling phase");
    let ours = devflow_core::registry::entry_path_in(&cache, &case.root, case.phase);
    let theirs = devflow_core::registry::entry_path_in(&cache, &case.root, sibling);
    assert!(ours.is_file(), "fixture: phase entry must exist");
    assert!(theirs.is_file(), "fixture: sibling entry must exist");

    let out = case.discard();
    assert!(out.status.success(), "discard refused:\n{}", text(&out));
    assert!(
        !ours.exists(),
        "discard left the phase's roots registry entry behind: {}\n{}",
        ours.display(),
        text(&out)
    );
    assert!(
        theirs.is_file(),
        "control: discard removed a sibling phase's roots registry entry: {}\n{}",
        theirs.display(),
        text(&out)
    );
}

/// A refused discard removes nothing, including the phase's roots registry
/// entry.
#[test]
fn a_refused_discard_keeps_the_phases_roots_registry_entry() {
    let (case, _) = case_with_a_run(PhaseId::new(86));
    let cache = case.home.cache_dir();
    devflow_core::registry::register_in(&cache, &case.root, case.phase).expect("register phase");
    let entry = devflow_core::registry::entry_path_in(&cache, &case.root, case.phase);
    let log = devflow_core::events::events_path(&case.root);
    fs::remove_file(&log).unwrap();
    fs::create_dir(&log).unwrap();

    let out = case.discard();
    assert!(!out.status.success(), "discard succeeded:\n{}", text(&out));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("nothing was removed"), "{}", text(&out));
    assert!(
        entry.is_file(),
        "a refused discard removed the roots registry entry: {}\n{}",
        entry.display(),
        text(&out)
    );
}

/// #421 (D-10): a roots registry entry discard cannot remove (a directory, which
/// `unlink` refuses with EISDIR even as root) fails the discard, naming the entry,
/// after the rest of the discard ran.
#[test]
fn a_failed_registry_deregister_exits_non_zero_naming_the_entry() {
    let (case, _) = case_with_a_run(PhaseId::new(87));
    let entry =
        devflow_core::registry::entry_path_in(&case.home.cache_dir(), &case.root, case.phase);
    fs::create_dir_all(&entry).unwrap();
    let state = devflow_core::workflow::state_path(&case.root, case.phase);

    let out = case.discard();
    assert!(
        !out.status.success(),
        "a discard that left its registry entry exited 0:\n{}",
        text(&out)
    );
    let all = text(&out);
    assert!(all.contains(&entry.display().to_string()), "{all}");
    assert!(
        all.contains("could not remove the roots registry entry"),
        "{all}"
    );
    assert!(
        !state.exists(),
        "the rest of the discard did not run:\n{all}"
    );
}

/// #421, review finding 10: an entry whose metadata read fails with anything but
/// NotFound (here ENOTDIR, from a regular file where `roots/` belongs) refuses the
/// discard before its first removal, naming the entry's path.
#[test]
fn a_discard_refuses_a_registry_entry_it_cannot_read() {
    let (case, _) = case_with_a_run(PhaseId::new(79));
    let cache = case.home.cache_dir();
    let roots = devflow_core::registry::roots_dir_in(&cache);
    if roots.is_dir() {
        fs::remove_dir_all(&roots).unwrap();
    }
    fs::create_dir_all(&cache).unwrap();
    fs::write(&roots, "not a directory").unwrap();
    let entry = devflow_core::registry::entry_path_in(&cache, &case.root, case.phase);
    let state = devflow_core::workflow::state_path(&case.root, case.phase);

    let out = case.discard();
    assert!(
        !out.status.success(),
        "a discard went on past an unreadable registry entry:\n{}",
        text(&out)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&entry.display().to_string()),
        "{}",
        text(&out)
    );
    assert!(stderr.contains("could not be read"), "{}", text(&out));
    assert!(stderr.contains("nothing was removed"), "{}", text(&out));
    assert!(state.exists(), "the run state was removed:\n{}", text(&out));
}

/// #421 (D-10): the roots registry entry is a discard item, so a discard retried after
/// everything else is gone reaches it: listed, removed, exit 0. Control: the same phase
/// with no entry left still refuses with nothing to discard.
#[test]
fn a_discard_retry_removes_a_registry_entry_left_behind() {
    let case = Case::new(PhaseId::new(88));
    let cache = case.home.cache_dir();
    devflow_core::registry::register_in(&cache, &case.root, case.phase).expect("register phase");
    let entry = devflow_core::registry::entry_path_in(&cache, &case.root, case.phase);

    let out = case.discard();
    assert!(out.status.success(), "discard refused:\n{}", text(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let listing = stdout.split("\nremoved ").next().unwrap_or_default();
    assert!(
        listing.contains(&entry.display().to_string()),
        "the listing does not name the entry:\n{}",
        text(&out)
    );
    assert!(
        stdout.contains("removed roots registry entry"),
        "{}",
        text(&out)
    );
    assert!(!entry.exists(), "the entry is still there:\n{}", text(&out));

    let out = case.discard();
    assert!(
        !out.status.success(),
        "control: a discard with nothing left succeeded:\n{}",
        text(&out)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("nothing to discard"),
        "control: {}",
        text(&out)
    );
}

/// #421 (D-10): the `state_gone` guard. A discard that could not remove the run state
/// (here a directory where `.devflow/state-89.json` belongs) keeps the roots registry
/// entry, says why, and exits non-zero.
#[test]
fn a_discard_that_cannot_clear_the_state_keeps_the_registry_entry() {
    let (case, _) = case_with_a_run(PhaseId::new(89));
    let cache = case.home.cache_dir();
    devflow_core::registry::register_in(&cache, &case.root, case.phase).expect("register phase");
    let entry = devflow_core::registry::entry_path_in(&cache, &case.root, case.phase);
    let state = devflow_core::workflow::state_path(&case.root, case.phase);
    fs::remove_file(&state).unwrap();
    fs::create_dir(&state).unwrap();
    fs::write(state.join("keep"), "").unwrap();

    let out = case.discard();
    assert!(
        !out.status.success(),
        "a discard that kept the run state exited 0:\n{}",
        text(&out)
    );
    let all = text(&out);
    assert!(all.contains("could not remove the run state"), "{all}");
    assert!(all.contains("kept the roots registry entry"), "{all}");
    assert!(
        entry.is_file(),
        "the registry entry of a run state that could not be removed was removed: {}\n{all}",
        entry.display()
    );
}

/// The base the runs below record, a branch most of them delete.
const TRUNK: &str = "trunk";

/// The uncommitted file each run below leaves in its worktree.
const UNSAVED: &str = "unsaved.txt";

/// Run git in `dir`, asserting it succeeds; its stdout, trimmed.
fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = devflow_core::test_support::git_command(dir)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A [`Case`] whose run forked from [`TRUNK`] and has work to lose: a commit that only the
/// phase branch holds, and [`UNSAVED`] in its worktree. The state records `base`, and the
/// run finished or stopped. Returns the fork commit too.
fn case_with_work(phase: PhaseId, base: Option<&str>, finished: bool) -> (Case, String) {
    let case = Case::new(phase);
    let branch = case.branch();
    git(&case.root, &["branch", TRUNK, "develop"]);
    git(&case.root, &["branch", &branch, TRUNK]);
    let worktree = devflow_core::worktree::phase_path(&case.root, phase);
    devflow_core::worktree::add(&case.root, &worktree, &branch, &branch, false).unwrap();
    git(
        &worktree,
        &["commit", "-q", "--allow-empty", "-m", "the run's work"],
    );
    fs::write(worktree.join(UNSAVED), "not committed\n").unwrap();
    let fork = git_out(&case.root, &["rev-parse", "refs/heads/trunk"]);
    let mut state = devflow_core::state::State::new(
        phase,
        devflow_core::state::AgentKind::Claude,
        devflow_core::mode::Mode::Auto,
        case.root.clone(),
    );
    state.worktree_path = Some(worktree);
    state.base_branch = base.map(str::to_string);
    state.base_fork_commit = Some(fork.clone());
    state.stopped = true;
    state.finished = finished;
    devflow_core::workflow::save_state(&state).unwrap();
    (case, fork)
}

impl Case {
    /// The phase's derived branch.
    fn branch(&self) -> String {
        format!("feature/phase-{}", self.phase.padded())
    }

    /// `devflow discard --phase N`, with `--delete-unmerged-branch <named>` when given.
    fn discard_naming(&self, named: Option<&str>) -> Output {
        let mut command = self.discard_command();
        if let Some(named) = named {
            command.args(["--delete-unmerged-branch", named]);
        }
        command.output().expect("run devflow discard")
    }

    /// A `devflow discard --phase N` child on the repository.
    fn discard_command(&self) -> std::process::Command {
        let mut command = common::hermetic_devflow(&self.home);
        command
            .args(["discard", "--phase", &self.phase.to_string()])
            .arg(&self.root)
            .current_dir(&self.root);
        command
    }

    /// What a discard could take: the branch's tip, [`UNSAVED`]'s bytes, the state's.
    fn work(&self) -> (Option<String>, Option<Vec<u8>>, Option<Vec<u8>>) {
        let worktree = devflow_core::worktree::phase_path(&self.root, self.phase);
        let tip = devflow_core::test_support::git_command(&self.root)
            .args(["rev-parse", "--verify", "--quiet"])
            .arg(format!("refs/heads/{}", self.branch()))
            .output()
            .expect("spawn git rev-parse");
        (
            tip.status
                .success()
                .then(|| String::from_utf8_lossy(&tip.stdout).trim().to_string()),
            fs::read(worktree.join(UNSAVED)).ok(),
            fs::read(devflow_core::workflow::state_path(&self.root, self.phase)).ok(),
        )
    }

    /// Asserts `out` refused with everything in `before` still there and no discard
    /// recorded.
    fn assert_kept(
        &self,
        out: &Output,
        before: &(Option<String>, Option<Vec<u8>>, Option<Vec<u8>>),
        why: &str,
    ) {
        assert_eq!(&self.work(), before, "{why}: work was lost:\n{}", text(out));
        assert!(!out.status.success(), "{why}: not refused:\n{}", text(out));
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("nothing was removed"),
            "{why}:\n{}",
            text(out)
        );
        let log = fs::read_to_string(devflow_core::events::events_path(&self.root));
        assert!(
            run_discarded_events(&log.unwrap_or_default()).is_empty(),
            "{why}: a refused discard is recorded"
        );
    }
}

/// D-13.5: with the recorded base deleted, nothing says whether the branch is merged, and
/// naming the branch does not change that: discard refuses with the flag and without it,
/// for a finished run and for one that stopped, and says to recreate the base. The run has
/// a commit and an uncommitted file to lose.
#[test]
fn discard_refuses_when_the_base_branch_is_gone_even_with_the_branch_named() {
    for finished in [true, false] {
        let (case, _) = case_with_work(PhaseId::new(80), Some(TRUNK), finished);
        git(&case.root, &["branch", "-q", "-D", TRUNK]);
        let before = case.work();
        assert!(
            before.0.is_some() && before.1.is_some() && before.2.is_some(),
            "premise: a branch, an uncommitted file and a state"
        );
        for named in [None, Some(case.branch())] {
            let why = format!("finished: {finished}, named: {named:?}");
            let out = case.discard_naming(named.as_deref());
            case.assert_kept(&out, &before, &why);
            let stderr = String::from_utf8_lossy(&out.stderr);
            for fragment in [
                "cannot be checked for a merge, because the base branch `trunk` no longer exists",
                "`git branch trunk <commit>`",
                "run the same command again",
            ] {
                assert!(
                    stderr.contains(fragment),
                    "{why}: the refusal lacks {fragment:?}:\n{}",
                    text(&out)
                );
            }
            assert!(
                String::from_utf8_lossy(&out.stdout).contains(&format!(
                    "  branch {} (merge not checked, because `trunk` no longer exists)",
                    case.branch()
                )),
                "{why}: the listing does not say the merge was not checked:\n{}",
                text(&out)
            );
            for absent in ["--delete-unmerged-branch", "Make `trunk` resolve"] {
                assert!(
                    !text(&out).contains(absent),
                    "{why}: the output names {absent:?}:\n{}",
                    text(&out)
                );
            }
        }
        // The check of the name itself still comes first.
        let out = case.discard_naming(Some("feature/phase-99"));
        case.assert_kept(&out, &before, "another phase's branch named");
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("--delete-unmerged-branch names feature/phase-99"),
            "{}",
            text(&out)
        );
    }
}

/// D-13.5: the refusal's advice works. With the base recreated by the command it names, at
/// the fork commit, the same command goes on: with the branch named it removes the run,
/// and without it (control) it is refused over the unmerged branch, as today.
#[test]
fn recreating_the_base_as_discard_says_lets_discard_go_on() {
    let (case, fork) = case_with_work(PhaseId::new(81), Some(TRUNK), true);
    git(&case.root, &["branch", "-q", "-D", TRUNK]);
    let before = case.work();
    let branch = case.branch();
    let refused = case.discard_naming(Some(&branch));
    case.assert_kept(&refused, &before, "the base is gone");
    let stderr = String::from_utf8_lossy(&refused.stderr).into_owned();
    let command = stderr
        .split('`')
        .find(|part| part.starts_with("git branch "))
        .unwrap_or_else(|| panic!("no `git branch` command:\n{}", text(&refused)))
        .replace("<commit>", &fork);
    let args: Vec<&str> = command.split(' ').skip(1).collect();
    git(&case.root, &args);

    let out = case.discard_naming(None);
    case.assert_kept(&out, &before, "control: the branch is not named");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("1 commit not merged into `trunk`"),
        "control: not today's refusal over an unmerged branch:\n{}",
        text(&out)
    );

    let out = case.discard_naming(Some(&branch));
    assert_eq!(
        case.work(),
        (None, None, None),
        "(branch, uncommitted file, state):\n{}",
        text(&out)
    );
    assert!(out.status.success(), "{}", text(&out));
}

/// D-13.5: a refusal over a phase branch the primary checkout holds names a switch that
/// can be made: not to a base that is gone. Control: with the base there it names it.
#[test]
fn discard_of_a_checked_out_branch_names_a_possible_switch_when_the_base_is_gone() {
    for base_gone in [true, false] {
        let case = Case::new(PhaseId::new(82));
        git(&case.root, &["branch", TRUNK, "develop"]);
        git(&case.root, &["checkout", "-q", "-b", &case.branch(), TRUNK]);
        let mut state = devflow_core::state::State::new(
            case.phase,
            devflow_core::state::AgentKind::Claude,
            devflow_core::mode::Mode::Auto,
            case.root.clone(),
        );
        state.stopped = true;
        state.base_branch = Some(TRUNK.to_string());
        devflow_core::workflow::save_state(&state).unwrap();
        if base_gone {
            git(&case.root, &["branch", "-q", "-D", TRUNK]);
        }
        let before = case.work();

        let out = case.discard_naming(None);
        case.assert_kept(&out, &before, &format!("base gone: {base_gone}"));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("is checked out in the primary checkout"),
            "{}",
            text(&out)
        );
        assert_eq!(
            (
                stderr.contains("`git switch trunk`"),
                stderr.contains("Switch that checkout to another branch"),
            ),
            (!base_gone, base_gone),
            "base gone: {base_gone}: (names the base, names any other branch):\n{}",
            text(&out)
        );
    }
}

/// Finding 7 of #658: the base of a stacked run is another phase's branch, and a worktree may
/// have it checked out. Git switches no second checkout to it, so the refusal over a phase
/// branch in the primary checkout names `git switch <base>` only where git accepts it, and
/// after a prune where that worktree is gone. What it names is run, and discard then goes on.
/// Control: a base that no worktree has is named as before.
#[test]
fn discard_of_a_stacked_run_names_a_switch_git_accepts() {
    const BASE: &str = "feature/phase-07";
    for holder in ["nowhere", "below", "outside", "gone", "itself"] {
        let case = Case::new(PhaseId::new(84));
        let (root, branch) = (&case.root, case.branch());
        git(root, &["branch", BASE, "develop"]);
        git(root, &["checkout", "-q", "-b", &branch, BASE]);
        let outside = tempfile::tempdir().unwrap();
        let at = match holder {
            "below" | "gone" => Some(root.join(".worktrees/phase-07")),
            "outside" => Some(outside.path().join("phase-07")),
            _ => None,
        };
        if let Some(at) = &at {
            git(root, &["worktree", "add", "-q", at.to_str().unwrap(), BASE]);
        }
        if holder == "gone" {
            fs::remove_dir_all(at.unwrap()).unwrap();
        }
        let mut state = devflow_core::state::State::new(
            case.phase,
            devflow_core::state::AgentKind::Claude,
            devflow_core::mode::Mode::Auto,
            root.clone(),
        );
        state.stopped = true;
        let base = if holder == "itself" { &branch } else { BASE };
        state.base_branch = Some(base.to_string());
        devflow_core::workflow::save_state(&state).unwrap();
        let switch = ["switch", "-q", BASE];
        let accepted = |args: &[&str]| {
            let out = devflow_core::test_support::git_command(root)
                .args(args)
                .output();
            out.expect("spawn git").status.success()
        };
        if ["below", "outside", "gone"].contains(&holder) {
            assert!(!accepted(&switch), "premise: git switches to it, {holder}");
        }
        let before = case.work();

        let out = case.discard_naming(None);
        case.assert_kept(&out, &before, holder);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let named: Vec<_> = stderr.split('`').skip(1).step_by(2).collect();
        let named: Vec<_> = named
            .into_iter()
            .filter(|c| c.starts_with("git "))
            .collect();
        let to_base = format!("git switch {BASE}");
        let expected = match holder {
            "nowhere" => vec![&*to_base],
            "gone" => vec!["git worktree prune", &to_base],
            _ => vec![],
        };
        assert_eq!(named, expected, "{holder}: {stderr}");
        if expected.is_empty() {
            assert!(
                stderr.contains("witch that checkout to another branch"),
                "{holder}: {stderr}"
            );
            let says_why = stderr.contains(&format!("`{BASE}` is checked out in another worktree"));
            assert_eq!(says_why, holder != "itself", "{holder}: {stderr}");
            git(root, &["switch", "-q", "develop"]);
        }
        for command in expected {
            git(root, &command.split(' ').skip(1).collect::<Vec<_>>());
        }
        if holder == "itself" {
            continue;
        }
        let out = case.discard_naming(None);
        assert!(out.status.success(), "{holder}: {}", text(&out));
        assert_eq!(case.work(), (None, None, None), "{holder}: {}", text(&out));
    }
}

/// #659 B: the switch that discard names for the primary checkout can bring in a `devflow.toml`
/// of the base's over one that git does not track and ignores. The refusal says to move that
/// file out first, and whoever does keeps it and finishes the discard. Controls: without the
/// move the same switch loses the bytes, and a base without the file gets no such words.
#[test]
fn discard_names_the_devflow_toml_its_switch_would_replace() {
    const MINE: &str = "capture_retention = 7\n";
    for (base_has_one, heeds) in [(true, true), (true, false), (false, false)] {
        for gone in [false, true] {
            let why = format!("base has one: {base_has_one}, moved: {heeds}, gone: {gone}");
            let case = Case::new(PhaseId::new(86));
            let root = &case.root;
            git(root, &["checkout", "-q", "-b", &case.branch()]);
            git(root, &["branch", TRUNK, "develop"]);
            let at = root.join(".worktrees/trunk");
            git(
                root,
                &["worktree", "add", "-q", at.to_str().unwrap(), TRUNK],
            );
            if base_has_one {
                fs::write(at.join("devflow.toml"), "capture_retention = 3\n").unwrap();
                git(&at, &["add", "devflow.toml"]);
                git(&at, &["commit", "-q", "-m", "settings"]);
            }
            if gone {
                fs::remove_dir_all(&at).unwrap();
            } else {
                git(root, &["worktree", "remove", at.to_str().unwrap()]);
            }
            let mut state = devflow_core::state::State::new(
                case.phase,
                devflow_core::state::AgentKind::Claude,
                devflow_core::mode::Mode::Auto,
                root.clone(),
            );
            state.stopped = true;
            state.base_branch = Some(TRUNK.to_string());
            devflow_core::workflow::save_state(&state).unwrap();
            fs::write(root.join(".git/info/exclude"), "devflow.toml\n").unwrap();
            let file = root.join("devflow.toml");
            fs::write(&file, MINE).unwrap();
            let before = case.work();

            let out = case.discard_naming(None);
            case.assert_kept(&out, &before, &why);
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            let says_so = stderr.contains("ove `devflow.toml` out of ");
            let elsewhere = tempfile::tempdir().unwrap();
            let kept_at = elsewhere.path().join("kept.toml");
            if says_so && heeds {
                fs::rename(&file, &kept_at).unwrap();
            }
            let named = stderr.split('`').skip(1).step_by(2);
            for command in named.filter(|quoted| quoted.starts_with("git ")) {
                git(root, &command.split(' ').skip(1).collect::<Vec<_>>());
            }
            let has_mine = |path: &Path| fs::read_to_string(path).is_ok_and(|text| text == MINE);
            let kept = has_mine(&file) || has_mine(&kept_at);
            assert_eq!(kept, heeds || !base_has_one, "{why}: {stderr}");
            assert_eq!(says_so, base_has_one, "{why}: {stderr}");
            let out = case.discard_naming(None);
            assert!(out.status.success(), "{why}: {}", text(&out));
            assert_eq!(case.work(), (None, None, None), "{why}: {}", text(&out));
        }
    }
}

/// Finding 4 of #659: git switches to no branch named `@`, so for a run whose base is that one
/// the refusal over a phase branch in the primary checkout asks for another branch. Control: git
/// refuses the switch that any other base gets.
#[test]
fn discard_names_no_switch_to_a_base_named_at() {
    for gone in [false, true] {
        let case = Case::new(PhaseId::new(87));
        let root = &case.root;
        git(root, &["update-ref", "refs/heads/@", "develop"]);
        git(root, &["checkout", "-q", "-b", &case.branch()]);
        if gone {
            let at = root.join(".worktrees/at");
            git(root, &["worktree", "add", "-q", at.to_str().unwrap(), "@"]);
            fs::remove_dir_all(at).unwrap();
        }
        let mut state = devflow_core::state::State::new(
            case.phase,
            devflow_core::state::AgentKind::Claude,
            devflow_core::mode::Mode::Auto,
            root.clone(),
        );
        state.stopped = true;
        state.base_branch = Some("@".to_string());
        devflow_core::workflow::save_state(&state).unwrap();
        let before = case.work();

        let out = case.discard_naming(None);
        case.assert_kept(&out, &before, "a base named `@`");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !stderr.contains("git switch") && stderr.contains("Switch that checkout to another"),
            "gone: {gone}: {stderr}"
        );
        git(root, &["worktree", "prune"]);
        let switch = devflow_core::test_support::git_command(root)
            .args(["switch", "@"])
            .output();
        assert!(!switch.expect("spawn git").status.success(), "control");
        git(root, &["switch", "-q", "develop"]);
        let out = case.discard_naming(None);
        assert!(out.status.success(), "gone: {gone}: {}", text(&out));
        assert_eq!(case.work(), (None, None, None), "{}", text(&out));
    }
}

/// D-13.5: with the run's state gone, discard compares against the project's base and
/// names it on a line of its own; once that base is gone too, the refusal names it.
/// Control: a base the run recorded is not called the project's.
#[test]
fn discard_prints_the_project_base_when_the_state_is_gone() {
    let line = "no run state of phase 83 records a base, so discard uses the project's base \
                `develop`";
    let (case, _) = case_with_work(PhaseId::new(83), Some(TRUNK), false);
    let out = case.discard_naming(None);
    assert!(
        !text(&out).contains("project's base"),
        "control:\n{}",
        text(&out)
    );

    fs::remove_file(devflow_core::workflow::state_path(&case.root, case.phase)).unwrap();
    git(&case.root, &["checkout", "-q", TRUNK]);
    let before = case.work();
    let out = case.discard_naming(None);
    case.assert_kept(&out, &before, "unmerged");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.lines().any(|said| said == line),
        "no line names the project's base:\n{}",
        text(&out)
    );

    git(&case.root, &["branch", "-q", "-D", "develop"]);
    let out = case.discard_naming(Some(&case.branch()));
    case.assert_kept(&out, &before, "the project's base is gone");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("because the project's base `develop` no longer exists")
            && stderr.contains("`git branch develop <commit>`"),
        "{}",
        text(&out)
    );

    // A branch is all that is left: it is still something, and still kept.
    let worktree = devflow_core::worktree::phase_path(&case.root, case.phase);
    let path = worktree.to_str().unwrap();
    git(&case.root, &["worktree", "remove", "--force", path]);
    let before = case.work();
    let out = case.discard_naming(None);
    case.assert_kept(&out, &before, "only the branch is left");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("`develop` no longer exists"),
        "{}",
        text(&out)
    );
}

/// A run's recorded base outranks the project's, so discard says nothing about a bad
/// project base it does not use. Control: with no recorded base it still warns.
#[test]
fn discard_does_not_warn_about_a_bad_project_base_the_run_outranks() {
    for (recorded, warns) in [(Some(TRUNK), false), (None, true)] {
        let (case, _) = case_with_work(PhaseId::new(84), recorded, false);
        let before = case.work();
        let out = case
            .discard_command()
            .env("DEVFLOW_BASE_BRANCH", "main")
            .output()
            .expect("run devflow discard");
        case.assert_kept(&out, &before, "the branch is unmerged");
        assert_eq!(
            text(&out).contains("the base branch configuration is invalid"),
            warns,
            "recorded base {recorded:?}:\n{}",
            text(&out)
        );
    }
}

/// A merge check that fails for another reason keeps today's refusal, with the branch
/// named too: the branch's history has a hole, or the base is a ref to an object the
/// repository lacks, which git answers neither "yes" nor "no" for.
#[test]
fn discard_still_refuses_on_an_unreadable_count() {
    for hole_in_the_branch in [true, false] {
        let (case, _) = case_with_work(PhaseId::new(85), Some(TRUNK), false);
        let worktree = devflow_core::worktree::phase_path(&case.root, case.phase);
        if hole_in_the_branch {
            let lost = git_out(&worktree, &["rev-parse", "HEAD"]);
            git(&worktree, &["commit", "-q", "--allow-empty", "-m", "more"]);
            let (dir, file) = lost.split_at(2);
            fs::remove_file(case.root.join(".git/objects").join(dir).join(file)).unwrap();
        } else {
            let base = case.root.join(".git/refs/heads").join(TRUNK);
            fs::write(base, format!("{}\n", "1".repeat(40))).unwrap();
        }
        let before = case.work();
        for named in [None, Some(case.branch())] {
            let why = format!("hole in the branch: {hole_in_the_branch}, named: {named:?}");
            let out = case.discard_naming(named.as_deref());
            case.assert_kept(&out, &before, &why);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                stderr.contains("could not be checked for commits not merged into `trunk` (")
                    && stderr.contains("Make `trunk` resolve")
                    && !stderr.contains("no longer exists"),
                "{why}: not today's refusal:\n{}",
                text(&out)
            );
        }
    }
}
