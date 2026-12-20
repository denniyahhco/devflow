//! Behavioural tests for the workspace-only review command `scripts/review-diff.sh`
//! (55.1 D-06): the wrapper a dogfood run's `[review] command` points at.
//!
//! Each test builds a scratch git repository holding a phase directory and three
//! commits, a review directory outside it, and fake `agy`, `codex`, `pi` and
//! `record-external-review` commands that answer from `FAKE_*` variables and record
//! what they saw in a control directory. The wrapper runs with a cleared
//! environment and a `PATH` of the fakes plus symlinks to the host tools it needs,
//! so no real reviewer CLI is reachable. It is spawned by its path in its own
//! process group, as DevFlow spawns it, with stdout and stderr in files.

use std::collections::BTreeMap;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use devflow_core::test_support::write_executable;
use serde_json::{Value, json};

const SCRIPT: &str = "scripts/review-diff.sh";
const PHASE: &str = "7.1";
const PHASE_DIR: &str = "7.1-pause";
/// How long a run that should end on its own may take.
const RUN_LIMIT: Duration = Duration::from_secs(60);

/// Host tools the wrapper and the fakes run, linked into the test's `PATH`. No
/// reviewer CLI is listed, so the real `agy`, `codex` and `pi` stay unreachable.
const HOST_TOOLS: &[&str] = &[
    "bash", "sh", "env", "git", "jq", "timeout", "tar", "date", "cat", "grep", "sed", "mkdir",
    "rm", "mv", "cp", "chmod", "wc", "tr", "ls", "readlink", "sleep", "head", "tail", "sort",
    "basename", "dirname", "mktemp", "touch", "printf",
];

/// A fake review lane. `@LANE@` and `@MODE_VAR@` are filled per lane.
const FAKE_LANE: &str = r#"#!/bin/sh
# A fake review lane: answers from $@MODE_VAR@ and records what it saw in $FAKE_CTL.
lane=@LANE@
mode="${@MODE_VAR@:-clean}"
ctl="$FAKE_CTL"
: > "$ctl/$lane.ran"
readlink /proc/self/fd/0 > "$ctl/$lane.stdin"
printf '%s\n' "$PWD" > "$ctl/$lane.cwd"
prompt=""
last=""
take=""
for arg in "$@"; do
    if [ -n "$take" ]; then prompt="$arg"; take=""; continue; fi
    case "$arg" in --print|-p) take=1 ;; esac
    last="$arg"
done
[ -n "$prompt" ] || prompt="$last"
if [ -n "${FAKE_CAPTURE:-}" ]; then
    printf '%s' "$prompt" > "$ctl/$lane.prompt"
    rm -rf "$ctl/$lane-review"
    if [ -d .review ]; then cp -R .review "$ctl/$lane-review"; fi
fi
if [ -n "${FAKE_WRITE:-}" ]; then
    printf 'scratch\n' > scratch.txt
    mkdir -p target
    printf 'built\n' > target/out
fi
case "$mode" in
    critical) printf '[CRITICAL] result read before exit src/review.rs:10\n' ;;
    major) printf '[MAJOR] gate never opens src/x.rs:4\n' ;;
    minor) printf '[MINOR] naming src/a.rs:3\n' ;;
    clean) printf 'Read src/lib.rs:1 and the diff.\n\nNO FINDINGS\n' ;;
    empty) ;;
    partial_fail) printf '[MAJOR] partial output src/x.rs:4\n'; exit 3 ;;
    fail) printf 'lane crashed\n'; exit 3 ;;
    sleep)
        printf '%s\n' "$$" > "$ctl/$lane.pid.tmp"
        mv "$ctl/$lane.pid.tmp" "$ctl/$lane.pid"
        exec sleep 300
        ;;
    nomarkers) printf 'The change looks reasonable.\nConsider more tests.\n' ;;
    fixed) printf '[FIXED] [CRITICAL] result read before exit src/review.rs:10\nNO FINDINGS\n' ;;
    trailing) printf 'NO FINDINGS\nThat said, the tests could be broader.\n' ;;
    bulleted) printf '  - [MAJOR] gate never opens src/x.rs:4\n' ;;
    emphasis) printf -- '- [MINOR] naming src/a.rs:3\n**[CRITICAL]** result read before exit src/review.rs:10\n' ;;
    heading) printf -- '- [MINOR] naming src/a.rs:3\n### [CRITICAL] result read before exit src/review.rs:10\n' ;;
    numbered) printf -- '- [MINOR] naming src/a.rs:3\n1. [CRITICAL] result read before exit src/review.rs:10\n' ;;
    starred) printf -- '- [MINOR] naming src/a.rs:3\n* __[MAJOR]__ gate never opens src/x.rs:4\n' ;;
    severityfixed) printf '[CRITICAL] result read before exit \342\200\224 FIXED\n' ;;
    *) printf 'unknown fake mode %s\n' "$mode" >&2; exit 64 ;;
esac
"#;

/// A fake `record-external-review`: logs its arguments, exits `$FAKE_RECORD_EXIT`.
const FAKE_RECORD: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_CTL/record.log"
exit "${FAKE_RECORD_EXIT:-0}"
"#;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repo root")
}

/// The first executable called `name` on the host `PATH`.
fn host_tool(name: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("host tool {name} is not on PATH"))
}

/// One wrapper run: exit status, captured streams, how long it took.
struct Run {
    status: ExitStatus,
    stdout: String,
    stderr: String,
    elapsed: Duration,
}

impl Run {
    fn describe(&self) -> String {
        format!(
            "status {:?}, after {:?}, stdout {:?}, stderr {:?}",
            self.status.code(),
            self.elapsed,
            self.stdout,
            self.stderr
        )
    }

    fn assert_ok(&self) {
        assert!(
            self.status.success(),
            "expected exit 0: {}",
            self.describe()
        );
    }
}

/// Kills a process group on drop, so a failing test leaves no lane behind.
struct GroupGuard(i32);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        // SAFETY: killpg only sends a signal; a group already gone returns ESRCH.
        unsafe {
            libc::killpg(self.0, libc::SIGKILL);
        }
    }
}

/// Kills recorded lane pids on drop: a lane that escaped the wrapper's group (the
/// regression the group-kill test catches) must not outlive the failing test.
struct PidGuard(Vec<i32>);

impl Drop for PidGuard {
    fn drop(&mut self) {
        for pid in &self.0 {
            if proc_state(*pid).is_some_and(|(state, _)| state != 'Z') {
                // SAFETY: kill only sends a signal to a lane pid this test recorded.
                unsafe {
                    libc::kill(*pid, libc::SIGKILL);
                }
            }
        }
    }
}

/// A scratch repository with a phase directory and three commits, a review
/// directory outside it, a control directory and the fakes.
struct Fixture {
    _scratch: tempfile::TempDir,
    root: PathBuf,
    base: String,
    child: String,
    head: String,
}

impl Fixture {
    fn new() -> Self {
        Self::with_phase_dir(PHASE_DIR)
    }

    /// `phase_dir` is the name of the phase directory under `.planning/phases/`.
    fn with_phase_dir(phase_dir: &str) -> Self {
        let scratch = tempfile::tempdir().expect("create scratch dir");
        let root = scratch.path().canonicalize().expect("canonicalize scratch");
        for dir in [
            "repo",
            "review",
            "ctl",
            "fakes",
            "hostbin",
            "home/.config",
            "logs",
        ] {
            std::fs::create_dir_all(root.join(dir)).expect("create fixture dir");
        }
        let mut fixture = Self {
            _scratch: scratch,
            root,
            base: String::new(),
            child: String::new(),
            head: String::new(),
        };
        fixture.build_path();
        fixture.build_repo(phase_dir);
        fixture
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    fn review_dir(&self) -> PathBuf {
        self.root.join("review")
    }

    fn ctl(&self) -> PathBuf {
        self.root.join("ctl")
    }

    fn fakes(&self) -> PathBuf {
        self.root.join("fakes")
    }

    fn build_path(&self) {
        for tool in HOST_TOOLS {
            std::os::unix::fs::symlink(host_tool(tool), self.root.join("hostbin").join(tool))
                .expect("link host tool");
        }
        for (lane, var) in [
            ("agy", "FAKE_AGY"),
            ("codex", "FAKE_CODEX"),
            ("pi", "FAKE_PI"),
        ] {
            let body = FAKE_LANE.replace("@LANE@", lane).replace("@MODE_VAR@", var);
            write_executable(&self.fakes().join(lane), &body);
        }
        write_executable(&self.fakes().join("record-external-review"), FAKE_RECORD);
    }

    fn path_value(&self) -> std::ffi::OsString {
        std::env::join_paths([self.fakes(), self.root.join("hostbin")]).expect("join PATH")
    }

    /// A command with a cleared environment: scratch `HOME`, no git config, the test `PATH`.
    fn hermetic(&self, program: &Path, cwd: &Path) -> Command {
        let home = self.root.join("home");
        let mut cmd = Command::new(program);
        cmd.current_dir(cwd)
            .env_clear()
            .env("PATH", self.path_value())
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("FAKE_CTL", self.ctl());
        cmd
    }

    fn git(&self, args: &[&str]) -> String {
        let out = self
            .hermetic(&self.root.join("hostbin/git"), &self.repo())
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).expect("utf-8 git output")
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.repo().join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
        std::fs::write(path, text).expect("write file");
    }

    fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }

    fn build_repo(&mut self, phase_dir: &str) {
        self.git(&["init", "-q", "-b", "develop"]);
        self.git(&["config", "user.email", "test@example.com"]);
        self.git(&["config", "user.name", "test"]);
        let prefix = phase_dir.split('-').next().expect("phase prefix");
        self.write(
            &format!(".planning/phases/{phase_dir}/{prefix}-PLAN.md"),
            "# Plan\n",
        );
        self.write("src/lib.rs", "pub fn a() {}\n");
        self.base = self.commit("chore: base");
        self.write("src/lib.rs", "pub fn a() {}\npub fn b() {}\n");
        self.child = self.commit("feat: add b");
        self.write(
            "src/lib.rs",
            "pub fn a() {}\npub fn b() {}\npub fn c() {}\n",
        );
        self.head = self.commit("feat: add c");
    }

    /// The DEVFLOW_REVIEW_* contract for round 1 of phase 7.1, cap 3, min lanes 2,
    /// with a fixed off-peak Eastern clock, then `overrides`.
    fn env(&self, overrides: &[(&str, &str)]) -> BTreeMap<String, String> {
        let review = self.review_dir();
        let mut env: BTreeMap<String, String> = [
            (
                "DEVFLOW_REVIEW_RESULT",
                review.join("result.json").display().to_string(),
            ),
            ("DEVFLOW_REVIEW_DIR", review.display().to_string()),
            ("DEVFLOW_REVIEW_BASE", self.base.clone()),
            ("DEVFLOW_REVIEW_FROM", self.base.clone()),
            ("DEVFLOW_REVIEW_HEAD", self.head.clone()),
            ("DEVFLOW_REVIEW_ROUND", "1".to_owned()),
            ("DEVFLOW_REVIEW_CAP", "3".to_owned()),
            ("DEVFLOW_REVIEW_MIN_LANES", "2".to_owned()),
            ("DEVFLOW_REVIEW_PHASE", PHASE.to_owned()),
            ("DEVFLOW_REVIEWERS", String::new()),
            ("REVIEW_DIFF_EASTERN_HHMM", "1200".to_owned()),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
        for (key, value) in overrides {
            env.insert((*key).to_owned(), (*value).to_owned());
        }
        env
    }

    /// The wrapper, spawned by its path in its own process group, stdin closed,
    /// stdout and stderr in the fixture's log files.
    fn spawn(&self, overrides: &[(&str, &str)]) -> Child {
        let logs = self.root.join("logs");
        let stdout = std::fs::File::create(logs.join("stdout")).expect("create stdout log");
        let stderr = std::fs::File::create(logs.join("stderr")).expect("create stderr log");
        let mut cmd = self.hermetic(&repo_root().join(SCRIPT), &self.repo());
        cmd.envs(self.env(overrides))
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr)
            .process_group(0);
        cmd.spawn().expect("spawn scripts/review-diff.sh")
    }

    /// Runs the wrapper to its end; panics when it is still running after `RUN_LIMIT`.
    fn run(&self, overrides: &[(&str, &str)]) -> Run {
        let started = Instant::now();
        let mut child = self.spawn(overrides);
        let guard = GroupGuard(i32::try_from(child.id()).expect("pid fits i32"));
        let status = loop {
            if let Some(status) = child.try_wait().expect("poll the wrapper") {
                break status;
            }
            assert!(
                started.elapsed() < RUN_LIMIT,
                "scripts/review-diff.sh still running after {RUN_LIMIT:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        drop(guard);
        let logs = self.root.join("logs");
        Run {
            status,
            stdout: std::fs::read_to_string(logs.join("stdout")).unwrap_or_default(),
            stderr: std::fs::read_to_string(logs.join("stderr")).unwrap_or_default(),
            elapsed: started.elapsed(),
        }
    }

    /// Runs the wrapper, requires exit 0, and returns the parsed result JSON.
    fn run_result(&self, overrides: &[(&str, &str)]) -> Value {
        let run = self.run(overrides);
        run.assert_ok();
        self.result(&run)
    }

    fn result(&self, run: &Run) -> Value {
        let path = self.review_dir().join("result.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}; {}", path.display(), run.describe()));
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("parse {text:?}: {error}"))
    }

    fn ctl_file(&self, name: &str) -> PathBuf {
        self.ctl().join(name)
    }

    fn ctl_text(&self, name: &str) -> String {
        std::fs::read_to_string(self.ctl_file(name))
            .unwrap_or_else(|error| panic!("read ctl/{name}: {error}"))
    }
}

/// The lane called `name` in a result.
fn lane<'a>(result: &'a Value, name: &str) -> &'a Value {
    result["lanes"]
        .as_array()
        .unwrap_or_else(|| panic!("no lanes array: {result}"))
        .iter()
        .find(|lane| lane["name"] == name)
        .unwrap_or_else(|| panic!("no lane {name}: {result}"))
}

fn assert_lane(result: &Value, name: &str, outcome: &str) {
    assert_eq!(
        lane(result, name)["outcome"],
        outcome,
        "lane {name}: {result}"
    );
}

fn assert_dropped(result: &Value, name: &str, reason: &str) {
    assert_lane(result, name, "dropped");
    let actual = lane(result, name)["reason"]
        .as_str()
        .unwrap_or_else(|| panic!("lane {name} has no reason: {result}"));
    assert!(
        actual.contains(reason),
        "lane {name}: reason {actual:?} should contain {reason:?}: {result}"
    );
}

/// `Some(state)` from `/proc/<pid>/stat`, `None` when the process is gone.
fn proc_state(pid: i32) -> Option<(char, i32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = &stat[stat.rfind(')')? + 2..];
    let mut fields = after.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let _ppid = fields.next()?;
    let pgrp = fields.next()?.parse().ok()?;
    Some((state, pgrp))
}

fn gone_or_zombie(pid: i32) -> bool {
    proc_state(pid).is_none_or(|(state, _)| state == 'Z')
}

fn read_pid(fixture: &Fixture, lane: &str) -> i32 {
    fixture
        .ctl_text(&format!("{lane}.pid"))
        .trim()
        .parse()
        .expect("a pid")
}

#[test]
fn critical_or_major_findings_block() {
    let fixture = Fixture::new();
    let result = fixture.run_result(&[
        ("FAKE_AGY", "critical"),
        ("FAKE_CODEX", "minor"),
        ("FAKE_PI", "clean"),
    ]);
    assert_eq!(result["blocking"], true, "{result}");
    assert_lane(&result, "agy", "findings");
    assert_eq!(lane(&result, "agy")["citations"], 1, "{result}");
    assert_lane(&result, "codex", "findings");
    assert_lane(&result, "pi", "clean");
    assert_eq!(
        result["blocking_findings"],
        json!(["agy: [CRITICAL] result read before exit src/review.rs:10"]),
        "{result}"
    );
    let report = fixture.review_dir().join("report.md");
    assert_eq!(result["report"], report.display().to_string(), "{result}");
    assert!(report.is_file(), "the report exists");

    let result = fixture.run_result(&[
        ("FAKE_AGY", "minor"),
        ("FAKE_CODEX", "minor"),
        ("FAKE_PI", "clean"),
    ]);
    assert_eq!(
        result["blocking"], false,
        "minor findings do not block: {result}"
    );
    assert_eq!(result["blocking_findings"], json!([]), "{result}");

    let result = fixture.run_result(&[
        ("FAKE_AGY", "major"),
        ("FAKE_CODEX", "clean"),
        ("FAKE_PI", "clean"),
    ]);
    assert_eq!(result["blocking"], true, "a major finding blocks: {result}");
}

/// #605: a blocking severity written with Markdown emphasis, as a heading or
/// in a numbered or starred list blocks the round, also beside a plain minor
/// finding. Control: `critical_or_major_findings_block` keeps a round of minor
/// findings non-blocking.
#[test]
fn a_blocking_severity_in_markdown_markup_blocks() {
    let fixture = Fixture::new();
    for (mode, title) in [
        (
            "emphasis",
            "agy: [CRITICAL] result read before exit src/review.rs:10",
        ),
        (
            "heading",
            "agy: [CRITICAL] result read before exit src/review.rs:10",
        ),
        (
            "numbered",
            "agy: [CRITICAL] result read before exit src/review.rs:10",
        ),
        ("starred", "agy: [MAJOR] gate never opens src/x.rs:4"),
    ] {
        let result = fixture.run_result(&[
            ("FAKE_AGY", mode),
            ("FAKE_CODEX", "clean"),
            ("FAKE_PI", "clean"),
        ]);
        assert_lane(&result, "agy", "findings");
        assert_eq!(result["blocking"], true, "{mode}: {result}");
        assert_eq!(
            result["blocking_findings"],
            json!([title]),
            "{mode}: {result}"
        );
    }
}

#[test]
fn a_crashed_lanes_partial_findings_do_not_block() {
    let fixture = Fixture::new();
    let result = fixture.run_result(&[
        ("FAKE_AGY", "clean"),
        ("FAKE_CODEX", "partial_fail"),
        ("FAKE_PI", "clean"),
    ]);
    assert_dropped(&result, "codex", "exit 3");
    assert_lane(&result, "agy", "clean");
    assert_lane(&result, "pi", "clean");
    assert_eq!(result["blocking"], false, "{result}");
    assert_eq!(result["blocking_findings"], json!([]), "{result}");
}

#[test]
fn a_lane_without_severity_markers_is_dropped() {
    let fixture = Fixture::new();
    let result = fixture.run_result(&[
        ("FAKE_AGY", "clean"),
        ("FAKE_CODEX", "nomarkers"),
        ("FAKE_PI", "clean"),
    ]);
    assert_dropped(&result, "codex", "no severity markers");
    assert_lane(&result, "agy", "clean");
    assert_lane(&result, "pi", "clean");
    assert_eq!(result["blocking"], false, "{result}");
}

#[test]
fn pi_is_skipped_in_deepseek_peak_hours() {
    let fixture = Fixture::new();
    let marker = fixture.ctl_file("pi.ran");
    for hhmm in ["2000", "2259", "0100", "0459"] {
        let _ = std::fs::remove_file(&marker);
        let result = fixture.run_result(&[("REVIEW_DIFF_EASTERN_HHMM", hhmm)]);
        assert_lane(&result, "pi", "skipped");
        assert_eq!(
            lane(&result, "pi")["reason"],
            "DeepSeek peak hours",
            "{hhmm}: {result}"
        );
        assert!(!marker.exists(), "{hhmm}: pi must not run in peak hours");
    }
    for hhmm in ["1959", "2300", "0059", "0500"] {
        let _ = std::fs::remove_file(&marker);
        let result = fixture.run_result(&[("REVIEW_DIFF_EASTERN_HHMM", hhmm)]);
        assert_lane(&result, "pi", "clean");
        assert!(marker.exists(), "{hhmm}: pi runs outside peak hours");
    }
}

#[test]
fn a_lane_that_times_out_is_dropped() {
    let fixture = Fixture::new();
    let run = fixture.run(&[
        ("REVIEW_DIFF_LANE_TIMEOUT", "2s"),
        ("FAKE_AGY", "sleep"),
        ("FAKE_CODEX", "clean"),
        ("FAKE_PI", "clean"),
    ]);
    run.assert_ok();
    assert!(run.elapsed < RUN_LIMIT, "{}", run.describe());
    let result = fixture.result(&run);
    assert_dropped(&result, "agy", "timed out");
    assert_lane(&result, "codex", "clean");
    assert_lane(&result, "pi", "clean");
    for lane in ["agy", "codex", "pi"] {
        assert_eq!(
            fixture.ctl_text(&format!("{lane}.stdin")).trim(),
            "/dev/null",
            "lane {lane} stdin"
        );
    }
    let pid = read_pid(&fixture, "agy");
    let _lane = PidGuard(vec![pid]);
    assert!(
        gone_or_zombie(pid),
        "the timed-out lane {pid} is still running: {:?}",
        proc_state(pid)
    );
}

#[test]
fn killing_the_wrapper_group_kills_every_lane() {
    let fixture = Fixture::new();
    let mut child = fixture.spawn(&[
        ("FAKE_AGY", "sleep"),
        ("FAKE_CODEX", "sleep"),
        ("FAKE_PI", "sleep"),
    ]);
    let pgid = i32::try_from(child.id()).expect("pid fits i32");
    let guard = GroupGuard(pgid);
    let started = Instant::now();
    while !["agy", "codex", "pi"]
        .iter()
        .all(|lane| fixture.ctl_file(&format!("{lane}.pid")).exists())
    {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the three lanes did not start"
        );
        if let Some(status) = child.try_wait().expect("poll the wrapper") {
            panic!("the wrapper ended before the lanes started: {status:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let pids: Vec<i32> = ["agy", "codex", "pi"]
        .iter()
        .map(|lane| read_pid(&fixture, lane))
        .collect();
    let _lanes = PidGuard(pids.clone());
    for pid in &pids {
        let (_, pgrp) = proc_state(*pid).expect("the lane is running");
        assert_eq!(pgrp, pgid, "lane {pid} is outside the wrapper's group");
    }
    // SAFETY: killpg only sends a signal to the wrapper's own process group.
    let killed = unsafe { libc::killpg(pgid, libc::SIGKILL) };
    assert_eq!(killed, 0, "killpg failed");
    child.wait().expect("reap the wrapper");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !pids.iter().all(|pid| gone_or_zombie(*pid)) {
        assert!(
            Instant::now() < deadline,
            "lanes survived the group kill: {:?}",
            pids.iter()
                .map(|pid| (pid, proc_state(*pid)))
                .collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(guard);
}

#[test]
fn the_wrapper_leaves_the_worktree_clean() {
    let fixture = Fixture::new();
    let result = fixture.run_result(&[("FAKE_WRITE", "1")]);
    assert_lane(&result, "codex", "clean");
    let snapshot = fixture.review_dir().join("snapshot");
    assert_eq!(
        fixture.ctl_text("codex.cwd").trim(),
        snapshot.display().to_string(),
        "the lanes run in the snapshot"
    );
    assert_eq!(
        fixture.git(&["status", "--porcelain", "--untracked-files=all"]),
        "",
        "the worktree stays clean"
    );
    assert!(!snapshot.exists(), "the snapshot is removed on exit");
}

#[test]
fn fixed_findings_do_not_block_and_clean_needs_a_final_no_findings_line() {
    let fixture = Fixture::new();
    let result = fixture.run_result(&[
        ("FAKE_AGY", "fixed"),
        ("FAKE_CODEX", "trailing"),
        ("FAKE_PI", "clean"),
    ]);
    assert_lane(&result, "agy", "clean");
    assert_dropped(&result, "codex", "no severity markers");
    assert_eq!(
        result["blocking"], false,
        "a [FIXED] line does not block: {result}"
    );

    let result = fixture.run_result(&[
        ("FAKE_AGY", "clean"),
        ("FAKE_CODEX", "clean"),
        ("FAKE_PI", "bulleted"),
    ]);
    assert_lane(&result, "pi", "findings");
    assert_eq!(
        result["blocking"], true,
        "a bulleted major blocks: {result}"
    );
    assert_eq!(
        result["blocking_findings"],
        json!(["pi: [MAJOR] gate never opens src/x.rs:4"]),
        "{result}"
    );

    let result = fixture.run_result(&[
        ("FAKE_AGY", "severityfixed"),
        ("FAKE_CODEX", "clean"),
        ("FAKE_PI", "clean"),
    ]);
    assert_eq!(
        result["blocking"], true,
        "a severity first still blocks, whatever follows: {result}"
    );
}

#[test]
fn a_later_round_reviews_the_delta_with_the_previous_report() {
    let fixture = Fixture::new();
    let previous = fixture.root.join("previous-report.md");
    let planted = "# Round 1\n\n[CRITICAL] result read before exit src/review.rs:10\n";
    std::fs::write(&previous, planted).expect("plant the previous report");
    let previous_value = previous.display().to_string();
    fixture.run_result(&[
        ("DEVFLOW_REVIEW_ROUND", "2"),
        ("DEVFLOW_REVIEW_FROM", &fixture.child),
        ("DEVFLOW_REVIEW_PREVIOUS_REPORT", &previous_value),
        ("FAKE_CAPTURE", "1"),
    ]);
    let captured = fixture.ctl().join("codex-review");
    let delta = fixture.git(&["diff", &fixture.child, &fixture.head]);
    let whole = fixture.git(&["diff", &fixture.base, &fixture.head]);
    assert_ne!(delta, whole, "the fixture's two ranges differ");
    let diff = std::fs::read_to_string(captured.join("diff.patch")).expect("diff.patch");
    assert_eq!(diff, delta, "round 2 reviews FROM..HEAD");
    let commits = std::fs::read_to_string(captured.join("commits.txt")).expect("commits.txt");
    assert!(
        commits.contains("feat: add c") && !commits.contains("feat: add b"),
        "commits.txt covers FROM..HEAD: {commits:?}"
    );
    assert_eq!(
        std::fs::read(captured.join("previous-report.md")).expect("previous-report.md"),
        planted.as_bytes(),
        "the previous report is copied byte for byte"
    );
    let prompt = fixture.ctl_text("codex.prompt");
    assert!(
        prompt.contains(".review/previous-report.md"),
        "the prompt names the previous report: {prompt}"
    );
    assert!(
        prompt.contains("[FIXED]"),
        "the prompt asks for [FIXED]: {prompt}"
    );

    fixture.run_result(&[
        ("DEVFLOW_REVIEW_PREVIOUS_REPORT", &previous_value),
        ("FAKE_CAPTURE", "1"),
    ]);
    let diff = std::fs::read_to_string(captured.join("diff.patch")).expect("diff.patch");
    assert_eq!(diff, whole, "round 1 reviews BASE..HEAD");
    assert!(
        !captured.join("previous-report.md").exists(),
        "round 1 has no previous report"
    );
    let prompt = fixture.ctl_text("codex.prompt");
    assert!(
        !prompt.contains("[FIXED]"),
        "round 1 asks for no [FIXED]: {prompt}"
    );
}

#[test]
fn missing_unknown_and_empty_lanes_are_dropped() {
    let fixture = Fixture::new();
    std::fs::remove_file(fixture.fakes().join("pi")).expect("remove the fake pi");
    assert!(
        std::env::split_paths(&fixture.path_value()).all(|dir| !dir.join("pi").exists()),
        "the test PATH must hold no pi"
    );
    let run = fixture.run(&[
        ("DEVFLOW_REVIEWERS", "agy,codex,pi,zed"),
        ("FAKE_AGY", "clean"),
        ("FAKE_CODEX", "empty"),
    ]);
    run.assert_ok();
    let result = fixture.result(&run);
    assert_lane(&result, "agy", "clean");
    assert_dropped(&result, "codex", "empty output");
    assert_dropped(&result, "pi", "not installed");
    assert_dropped(&result, "zed", "unknown lane");
    assert_eq!(
        result["lanes"].as_array().map(Vec::len),
        Some(4),
        "{result}"
    );
    assert_eq!(result["blocking"], false, "{result}");
}

#[test]
fn the_note_is_recorded_only_for_a_non_blocking_round() {
    let peak = ("REVIEW_DIFF_EASTERN_HHMM", "2100");
    for (dir, prefix) in [("7.1-pause", "7.1"), ("07.1-pause", "07.1")] {
        let fixture = Fixture::with_phase_dir(dir);
        let result = fixture.run_result(&[peak]);
        assert_eq!(result["blocking"], false);
        assert_eq!(
            fixture.ctl_text("record.log").trim_end(),
            format!(
                "{} --lanes agy,codex --report .planning/phases/{dir}/{prefix}-REVIEW-R1.md",
                fixture.head
            )
        );
    }

    for control in [("FAKE_AGY", "critical"), ("FAKE_CODEX", "empty")] {
        let fixture = Fixture::new();
        fixture.run_result(&[peak, control]);
        assert!(!fixture.ctl().join("record.log").exists());
    }

    let fixture = Fixture::new();
    fixture.run_result(&[peak, ("FAKE_RECORD_EXIT", "1")]);
    let report =
        std::fs::read_to_string(fixture.review_dir().join("report.md")).expect("read round report");
    assert!(report.contains("record-external-review failed (exit 1)"));
}
