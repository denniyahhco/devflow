//! The history hint and `logs --attempt` agree even when the clock steps back.

mod common;

use common::HermeticHome;
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::Path;
use tempfile::TempDir;

const FIRST_STAMP: &str = "200000000000-1";
const SECOND_STAMP: &str = "300000000000-2";
const FIRST_BYTES: &[u8] = b"launch 1 bytes\n";
const SECOND_BYTES: &[u8] = b"launch 2 bytes\n";

fn launch(phase: u32, ts: u64) -> Value {
    json!({"v": 1, "phase": phase, "ts": ts, "event": "stage_launched",
        "stage": "code", "agent": "claude", "launch": "stream", "runner_pid": 1})
}

fn archive(ts: u64, stamp: &str) -> Value {
    json!({"v": 1, "phase": 7, "ts": ts, "event": "capture_archived",
        "stage": "code", "to_stage": "code", "stamp": stamp})
}

fn append(root: &Path, rows: &[Value]) {
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join(".devflow/events.jsonl"))
        .unwrap();
    for row in rows {
        writeln!(log, "{row}").unwrap();
    }
}

fn fixture(second_marker_ts: u64) -> TempDir {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let git = devflow_core::test_support::git_command(root)
        .args(["init", "-q"])
        .output()
        .unwrap();
    assert!(git.status.success(), "git init failed: {git:?}");

    let captures = root.join(".devflow/history/phase-07");
    fs::create_dir_all(&captures).unwrap();
    fs::write(captures.join(format!("{FIRST_STAMP}-stdout")), FIRST_BYTES).unwrap();
    fs::write(
        captures.join(format!("{SECOND_STAMP}-stdout")),
        SECOND_BYTES,
    )
    .unwrap();
    append(
        root,
        &[
            launch(7, 100),
            launch(8, 150),
            archive(200, FIRST_STAMP),
            launch(7, 200),
            archive(second_marker_ts, SECOND_STAMP),
            launch(7, 300),
        ],
    );
    repo
}

fn run(home: &HermeticHome, root: &Path, args: &[&str], case: &str) -> Vec<u8> {
    let output = common::hermetic_devflow(home)
        .current_dir(root)
        .env("TZ", "UTC")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{case}: devflow {args:?} exited {}; stdout: {:?}; stderr: {:?}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    output.stdout
}

fn assert_capture(home: &HermeticHome, root: &Path, attempt: &str, expected: &[u8], case: &str) {
    let payload = run(
        home,
        root,
        &["logs", "--phase", "7", "--attempt", attempt],
        case,
    );
    assert_eq!(
        payload,
        expected,
        "{case}: attempt {attempt} printed {:?}; expected {:?}",
        String::from_utf8_lossy(&payload),
        String::from_utf8_lossy(expected),
    );
}

fn assert_launch_rows(
    home: &HermeticHome,
    root: &Path,
    expected: &[(&str, Option<&str>)],
    case: &str,
) {
    let history = String::from_utf8(run(home, root, &["history", "7"], case)).unwrap();
    let rows: Vec<_> = history
        .lines()
        .filter(|line| line.contains("launched: "))
        .collect();
    assert_eq!(
        rows.len(),
        expected.len(),
        "{case}: launch rows in {history}"
    );
    for (row, (clock, attempt)) in rows.into_iter().zip(expected) {
        assert!(
            row.trim_start().starts_with(clock),
            "{case}: expected {clock} in {row:?}"
        );
        let hint = row.split_once(" · output: ").map(|(_, hint)| hint);
        let expected_hint = attempt.map(|k| format!("devflow logs --phase 7 --attempt {k}"));
        assert_eq!(hint, expected_hint.as_deref(), "{case}: hint on {row:?}");
    }
}

const BASE_ROWS: [(&str, Option<&str>); 3] =
    [("00:01", Some("1")), ("00:03", Some("2")), ("00:05", None)];

#[test]
fn appending_an_earlier_launch_preserves_the_existing_attempt() {
    let home = HermeticHome::new();
    let normal = fixture(300);
    let rollback = fixture(300);
    for repo in [&normal, &rollback] {
        assert_launch_rows(&home, repo.path(), &BASE_ROWS, "before append");
        assert_capture(&home, repo.path(), "2", SECOND_BYTES, "before append");
    }

    append(normal.path(), &[launch(7, 400)]);
    assert_capture(
        &home,
        normal.path(),
        "1",
        FIRST_BYTES,
        "normal launch clock",
    );
    assert_capture(
        &home,
        normal.path(),
        "2",
        SECOND_BYTES,
        "normal launch clock",
    );
    let mut rows = BASE_ROWS.to_vec();
    rows.push(("00:06", None));
    assert_launch_rows(&home, normal.path(), &rows, "normal launch clock");

    append(rollback.path(), &[launch(7, 50)]);
    assert_capture(
        &home,
        rollback.path(),
        "2",
        SECOND_BYTES,
        "rolled-back launch clock",
    );
    assert_capture(
        &home,
        rollback.path(),
        "1",
        FIRST_BYTES,
        "rolled-back launch clock",
    );
    rows.pop();
    rows.insert(0, ("00:00", None));
    assert_launch_rows(&home, rollback.path(), &rows, "rolled-back launch clock");
}

#[test]
fn an_earlier_archive_marker_keeps_its_append_order_owner() {
    let home = HermeticHome::new();
    let normal = fixture(300);
    assert_capture(
        &home,
        normal.path(),
        "2",
        SECOND_BYTES,
        "normal marker clock",
    );
    assert_launch_rows(&home, normal.path(), &BASE_ROWS, "normal marker clock");

    let rollback = fixture(50);
    assert_capture(
        &home,
        rollback.path(),
        "2",
        SECOND_BYTES,
        "rolled-back marker clock",
    );
    assert_launch_rows(
        &home,
        rollback.path(),
        &BASE_ROWS,
        "rolled-back marker clock",
    );
}
