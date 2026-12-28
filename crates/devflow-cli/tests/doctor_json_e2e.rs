//! `devflow doctor --json` against the real binary: `reconciliation[].gate_waiter`,
//! the machine-readable fact a script reads to learn which gate a phase has open and
//! whether a registered waiter is live, and `setup`, whether the project is set up
//! (#261).
//!
//! This is an integration test because a unit-test harness's
//! `env!("CARGO_BIN_EXE_devflow")` resolves to the harness itself, as
//! `doctor_antigravity.rs` explains. The test process holds the gate's
//! registration, so the child's probe reads another process's lock, the way an
//! operator's `doctor` reads a supervisor's.

mod common;

use devflow_core::gates::Gates;
use devflow_core::mode::Mode;
use devflow_core::phase_id::PhaseId;
use devflow_core::stage::Stage;
use devflow_core::state::{AgentKind, State};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `devflow doctor <args> <root>` with `DEVFLOW_BASE_BRANCH` empty, which the resolver
/// reads as unset, so a value in the shell that runs the tests cannot name the base.
fn doctor(home: &common::HermeticHome, root: &Path, args: &[&str]) -> std::process::Command {
    let mut command = common::hermetic_devflow(home);
    command
        .env("DEVFLOW_BASE_BRANCH", "")
        .arg("doctor")
        .args(args)
        .arg(root);
    command
}

/// What `command`, a `doctor --json`, printed. It must exit 0.
fn json(mut command: std::process::Command) -> serde_json::Value {
    let out = command.output().expect("spawn devflow doctor --json");
    assert!(
        out.status.success(),
        "doctor --json must exit 0: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap_or_else(|error| {
        panic!(
            "doctor --json must print one JSON document ({error}): {}",
            String::from_utf8_lossy(&out.stdout)
        )
    })
}

/// The `setup` entry of `document` for `check`.
fn setup_check<'a>(document: &'a serde_json::Value, check: &str) -> &'a serde_json::Value {
    document["setup"]
        .as_array()
        .unwrap_or_else(|| panic!("no setup array: {document}"))
        .iter()
        .find(|entry| entry["check"] == check)
        .unwrap_or_else(|| panic!("no {check} check: {document}"))
}

fn git(root: &Path, args: &[&str]) {
    let status = devflow_core::test_support::git_command(root)
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed");
}

/// Write `text` at `path` and commit it on the checked-out branch.
fn commit(root: &Path, path: &str, text: &str) {
    std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
    std::fs::write(root.join(path), text).unwrap();
    git(root, &["add", "-f", path]);
    git(root, &["commit", "-q", "-m", path]);
}

/// The ignore rules a set-up base has.
const RULES: &str =
    ".planning/state.json\n.planning/milestone.lock\n.worktrees/\n.devflow/\ndevflow.toml\n";

/// A repository on `develop`, whose one commit holds a planning config.
fn init_repo(root: &Path) {
    git(root, &["init", "-q"]);
    for (key, value) in [
        ("user.email", "devflow@example.com"),
        ("user.name", "DevFlow Tests"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "/dev/null"),
        // A commit starts it in the background, where it writes below `.git` while the
        // test compares the files.
        ("maintenance.auto", "false"),
    ] {
        git(root, &["config", key, value]);
    }
    git(root, &["checkout", "-q", "-b", "develop"]);
    commit(root, ".planning/config.json", "{}\n");
}

/// Every file below `root`, `.git` included, with its bytes.
fn all_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                dirs.push(entry.path());
            } else {
                files.insert(entry.path(), std::fs::read(entry.path()).unwrap());
            }
        }
    }
    files
}

/// Assert that every file below `root` is as [`all_files`] found it, naming those that are
/// not.
fn assert_unchanged(before: &BTreeMap<PathBuf, Vec<u8>>, root: &Path) {
    let after = all_files(root);
    let changed: Vec<_> = before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .collect();
    assert!(changed.is_empty(), "doctor changed {changed:?}");
}

/// D-09: the rules must be on the base, which phase worktrees get; the checked-out branch
/// says nothing about them. Both directions on one repository, and `doctor` writes neither
/// in the project nor leaves anything in the temp directory.
#[test]
fn doctor_judges_the_base_and_not_the_topic_checkout() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let scratch = tempfile::tempdir().unwrap();
    init_repo(root);
    git(root, &["checkout", "-q", "-b", "topic"]);
    commit(root, ".gitignore", RULES);
    let ignore_check = || {
        let before = all_files(root);
        let mut command = doctor(&home, root, &["--json"]);
        command.env("TMPDIR", scratch.path());
        let document = json(command);
        assert_unchanged(&before, root);
        assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 0);
        setup_check(&document, "ignore rules").clone()
    };

    let found = ignore_check();
    assert_eq!(found["severity"], "problem", "{found}");
    assert_eq!(found["read_from"], "branch `develop`", "{found}");
    assert_eq!(found["repair"], "run `devflow init`", "{found}");
    for line in RULES.lines() {
        let detail = found["detail"].as_str().unwrap();
        assert!(detail.contains(&format!("`{line}`")), "{line}: {detail}");
    }

    git(root, &["checkout", "-q", "develop"]);
    commit(root, ".gitignore", RULES);
    git(root, &["checkout", "-q", "-b", "without", "develop~1"]);
    assert!(!root.join(".gitignore").exists(), "premise");
    let found = ignore_check();
    assert_eq!(found["severity"], "ok", "{found}");
    assert_eq!(found["read_from"], "branch `develop`", "{found}");
}

/// The `gate_waiter` of every `reconciliation` entry for phase 1, from one real
/// `devflow doctor --json <root>`.
fn phase_one_gate_waiters(home: &common::HermeticHome, root: &Path) -> Vec<serde_json::Value> {
    let document = json(doctor(home, root, &["--json"]));
    let entries = document["reconciliation"]
        .as_array()
        .unwrap_or_else(|| panic!("no reconciliation array: {document}"));
    let waiters: Vec<serde_json::Value> = entries
        .iter()
        .filter(|entry| entry["phase"] == 1)
        .map(|entry| {
            entry
                .get("gate_waiter")
                .unwrap_or_else(|| panic!("a phase-1 entry has no gate_waiter: {entry}"))
                .clone()
        })
        .collect();
    assert!(
        !waiters.is_empty(),
        "the state saved for phase 1 must produce an entry: {document}"
    );
    waiters
}

/// Every phase-1 entry names the open Plan gate: `live` while this process holds
/// its registration, `absent` once it finishes. `finish` removes the registration
/// file, so the second run reads it missing, with no wait on a lock's release.
/// `devflow status` is refused `--json`, so a consumer of the wrong command fails
/// loudly.
#[test]
fn doctor_json_names_the_open_gates_waiter() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let phase = PhaseId::new(1);
    let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
    state.stage = Stage::Plan;
    state.gate_pending = true;
    devflow_core::workflow::save_state(&state).unwrap();
    let (opened, registration) = Gates::open_registered(
        root,
        phase,
        Stage::Plan,
        devflow_core::gates::GateKind::StageFailure,
        "approve the plan",
    )
    .unwrap();
    let gate_id = opened.gate_id.as_str();

    let expected =
        |status: &str| serde_json::json!({"stage": "plan", "gate_id": gate_id, "status": status});
    for waiter in phase_one_gate_waiters(&home, root) {
        assert_eq!(waiter, expected("live"), "while the registration is held");
    }

    registration.finish();
    for waiter in phase_one_gate_waiters(&home, root) {
        assert_eq!(waiter, expected("absent"), "after the registration ended");
    }

    let refused = common::hermetic_devflow(&home)
        .args(["status", "--json"])
        .arg(root)
        .output()
        .expect("spawn devflow status --json");
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        !refused.status.success(),
        "status must refuse --json: {}",
        String::from_utf8_lossy(&refused.stdout)
    );
    assert!(
        stderr.contains("unexpected argument '--json'"),
        "the refusal must be clap's: {stderr}"
    );
}
