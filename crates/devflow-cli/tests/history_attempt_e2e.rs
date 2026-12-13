//! The history hint and `logs --attempt` agree on retained archive ownership.

mod common;

use common::HermeticHome;
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Output;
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

fn empty_repo() -> TempDir {
    let repo = tempfile::tempdir().unwrap();
    let git = devflow_core::test_support::git_command(repo.path())
        .args(["init", "-q"])
        .output()
        .unwrap();
    assert!(git.status.success(), "git init failed: {git:?}");

    fs::create_dir_all(repo.path().join(".devflow/history/phase-07")).unwrap();
    repo
}

fn capture_path(root: &Path, stamp: &str) -> PathBuf {
    root.join(".devflow/history/phase-07")
        .join(format!("{stamp}-stdout"))
}

fn fixture(second_marker_ts: u64) -> TempDir {
    let repo = empty_repo();
    let root = repo.path();
    fs::write(capture_path(root, FIRST_STAMP), FIRST_BYTES).unwrap();
    fs::write(capture_path(root, SECOND_STAMP), SECOND_BYTES).unwrap();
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

fn devflow_output(home: &HermeticHome, root: &Path, args: &[&str]) -> Output {
    common::hermetic_devflow(home)
        .current_dir(root)
        .env("TZ", "UTC")
        .args(args)
        .output()
        .unwrap()
}

fn run(home: &HermeticHome, root: &Path, args: &[&str], case: &str) -> Vec<u8> {
    let output = devflow_output(home, root, args);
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

fn assert_refusal(home: &HermeticHome, root: &Path, attempt: &str, kept: &str, case: &str) {
    let output = devflow_output(home, root, &["logs", "--phase", "7", "--attempt", attempt]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{case}: attempt {attempt} should refuse; stdout: {stdout:?}; stderr: {stderr:?}"
    );
    assert!(output.stdout.is_empty(), "{case}: stdout: {stdout:?}");
    assert!(!stderr.contains("== phase"), "{case}: stderr: {stderr:?}");
    assert!(
        stderr.contains(&format!(
            "phase 7 has no retained attempt {attempt}; {kept}"
        )),
        "{case}: stderr: {stderr:?}"
    );
}

fn assert_verbose_capture(home: &HermeticHome, root: &Path, stamp: &str, case: &str) {
    let history = String::from_utf8(run(home, root, &["history", "7", "--verbose"], case)).unwrap();
    let evidence = format!("  capture: {}", capture_path(root, stamp).display());
    assert!(
        history.lines().any(|line| line == evidence),
        "{case}: {history}"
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

#[test]
fn a_pruned_attempt_refuses_before_the_next_archive_marker() {
    const PUBLISHED_STAMP: &str = "200000000000-2";
    let home = HermeticHome::new();
    let before_marker = empty_repo();
    let after_marker = empty_repo();
    for repo in [&before_marker, &after_marker] {
        let root = repo.path();
        append(root, &[launch(7, 100), archive(200, FIRST_STAMP)]);
        fs::write(capture_path(root, FIRST_STAMP), FIRST_BYTES).unwrap();
        assert_capture(&home, root, "1", FIRST_BYTES, "before publication");
        assert_launch_rows(&home, root, &[("00:01", Some("1"))], "before publication");

        append(root, &[launch(7, 200)]);
        fs::write(capture_path(root, PUBLISHED_STAMP), SECOND_BYTES).unwrap();
        fs::remove_file(capture_path(root, FIRST_STAMP)).unwrap();
    }

    let confirmed = after_marker.path();
    append(confirmed, &[archive(200, PUBLISHED_STAMP)]);
    let case = "after exact marker";
    assert_refusal(&home, confirmed, "1", "it keeps attempt 2", case);
    assert_capture(&home, confirmed, "2", SECOND_BYTES, case);
    assert_launch_rows(
        &home,
        confirmed,
        &[("00:01", None), ("00:03", Some("2"))],
        case,
    );

    let pending = before_marker.path();
    let case = "before exact marker";
    assert_verbose_capture(&home, pending, PUBLISHED_STAMP, case);
    assert_refusal(&home, pending, "1", "it keeps none yet", case);
    assert_refusal(&home, pending, "2", "it keeps none yet", case);
    assert_launch_rows(&home, pending, &[("00:01", None), ("00:03", None)], case);
}

#[test]
fn an_unmarked_archive_remains_evidence_after_a_failed_marker_write() {
    const OLDER_STAMP: &str = "150000000000-1";
    const UNMARKED_STAMP: &str = "250000000000-2";
    let home = HermeticHome::new();
    let repo = empty_repo();
    let root = repo.path();
    append(
        root,
        &[launch(7, 100), archive(150, OLDER_STAMP), launch(7, 200)],
    );
    fs::write(capture_path(root, OLDER_STAMP), FIRST_BYTES).unwrap();
    let rows = [("00:01", Some("1")), ("00:03", None)];
    assert_launch_rows(&home, root, &rows, "older exact marker only");
    fs::write(capture_path(root, UNMARKED_STAMP), SECOND_BYTES).unwrap();

    let check = |case, rows: &[(&str, Option<&str>)]| {
        assert_capture(&home, root, "1", FIRST_BYTES, case);
        assert_verbose_capture(&home, root, UNMARKED_STAMP, case);
        assert_refusal(&home, root, "2", "it keeps attempt 1", case);
        assert_launch_rows(&home, root, rows, case);
    };
    check("absent marker", &rows);

    let mut log = fs::OpenOptions::new()
        .append(true)
        .open(root.join(".devflow/events.jsonl"))
        .unwrap();
    let marker = archive(250, UNMARKED_STAMP).to_string();
    log.write_all(marker.strip_suffix('}').unwrap().as_bytes())
        .unwrap();
    check("torn marker", &rows);

    log.write_all(b"\n").unwrap();
    append(root, &[launch(7, 300)]);
    check(
        "framed torn marker followed by a launch",
        &[rows[0], rows[1], ("00:05", None)],
    );
}

#[test]
fn an_archive_claimed_by_two_launches_supplies_no_attempt() {
    let home = HermeticHome::new();
    let repeated = empty_repo();
    let conflicting = empty_repo();
    for repo in [&repeated, &conflicting] {
        let root = repo.path();
        append(root, &[launch(7, 100), archive(200, FIRST_STAMP)]);
        fs::write(capture_path(root, FIRST_STAMP), FIRST_BYTES).unwrap();
        assert_capture(&home, root, "1", FIRST_BYTES, "original claim");
        assert_launch_rows(&home, root, &[("00:01", Some("1"))], "original claim");
    }

    let one_owner = repeated.path();
    append(one_owner, &[archive(210, FIRST_STAMP), launch(7, 220)]);
    let case = "repeated claim from K1";
    let k1_only = [("00:01", Some("1")), ("00:03", None)];
    assert_capture(&home, one_owner, "1", FIRST_BYTES, case);
    assert_refusal(&home, one_owner, "2", "it keeps attempt 1", case);
    assert_launch_rows(&home, one_owner, &k1_only, case);

    let two_owners = conflicting.path();
    append(two_owners, &[launch(7, 220)]);
    assert_capture(&home, two_owners, "1", FIRST_BYTES, "before claim from K2");
    assert_launch_rows(&home, two_owners, &k1_only, "before claim from K2");

    append(two_owners, &[archive(230, FIRST_STAMP)]);
    let case = "K2 also claims the same stamp";
    assert_verbose_capture(&home, two_owners, FIRST_STAMP, case);
    assert_refusal(&home, two_owners, "1", "it keeps none yet", case);
    assert_refusal(&home, two_owners, "2", "it keeps none yet", case);
    assert_launch_rows(&home, two_owners, &[("00:01", None), ("00:03", None)], case);
}

#[test]
fn pruning_one_of_two_claimed_archives_cannot_retarget_an_attempt() {
    let home = HermeticHome::new();
    let repo = empty_repo();
    let root = repo.path();
    append(root, &[launch(7, 100), archive(200, FIRST_STAMP)]);
    fs::write(capture_path(root, FIRST_STAMP), FIRST_BYTES).unwrap();
    assert_capture(&home, root, "1", FIRST_BYTES, "one capture and one claim");
    assert_launch_rows(
        &home,
        root,
        &[("00:01", Some("1"))],
        "one capture and one claim",
    );

    fs::write(capture_path(root, SECOND_STAMP), SECOND_BYTES).unwrap();
    assert_capture(&home, root, "1", FIRST_BYTES, "before second claim");
    assert_launch_rows(&home, root, &[("00:01", Some("1"))], "before second claim");

    append(root, &[archive(300, SECOND_STAMP)]);
    let case = "K1 claims two stamps";
    assert_verbose_capture(&home, root, FIRST_STAMP, case);
    assert_verbose_capture(&home, root, SECOND_STAMP, case);
    assert_refusal(&home, root, "1", "it keeps none yet", case);
    assert_launch_rows(&home, root, &[("00:01", None)], case);

    fs::remove_file(capture_path(root, FIRST_STAMP)).unwrap();
    let case = "after pruning the original capture";
    assert_verbose_capture(&home, root, SECOND_STAMP, case);
    assert_refusal(&home, root, "1", "it keeps none yet", case);
    assert_launch_rows(&home, root, &[("00:01", None)], case);
}
