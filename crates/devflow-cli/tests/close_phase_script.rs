//! Behavioural tests for the workspace-only phase close-out script
//! `scripts/close-phase.sh`: its `pr` and `finish` modes against a scratch origin, a
//! scratch main checkout on a workspace branch with a registered phase
//! worktree, and fake `gh`, `cargo`, `devflow` and `sleep` commands that log their
//! arguments and answer from files the test writes. The cut script is replaced
//! through `CLOSE_PHASE_CUTTER`.
//!
//! Every spawned command gets scratch `HOME`, `XDG_*`, no global or system git
//! config and no inherited repository-local `GIT_*` variable.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use devflow_core::test_support::{
    ALSO_REDIRECTING_GIT_VARS, REPO_LOCAL_GIT_VARS, write_executable,
};

const SCRIPT: &str = "scripts/close-phase.sh";
const SYNC_SCRIPT: &str = "scripts/sync-workspace.sh";
/// Never run here (the cutter is a fake): close-phase.sh reads its never-upstream list.
const CUT_SCRIPT: &str = "scripts/cut-pr-branch.sh";
const PHASE: &str = "7.1";
const PHASE_BRANCH: &str = "feature/phase-7.1";
const PR_BRANCH: &str = "feature/phase-7.1-pr";
const VERIFICATION: &str = ".planning/phases/7.1-pause/7.1-VERIFICATION.md";
const LEARNINGS: &str = ".planning/phases/7.1-pause/7.1-LEARNINGS.md";
const REVIEW_R1: &str = ".planning/phases/7.1-pause/7.1-REVIEW-R1.md";
const REVIEW_R2: &str = ".planning/phases/7.1-pause/7.1-REVIEW-R2.md";
const RUNTIME_R1: &str = ".devflow/reviews/phase-07.1/round-1/report.md";
const RUNTIME_R2: &str = ".devflow/reviews/phase-07.1/round-2/report.md";
const ROADMAP: &str = ".planning/ROADMAP.md";
const ROADMAP_TEXT: &str =
    "# Roadmap\n\n### Phase 7.1: Pause thing\n\n**Goal**: Do the thing\n\n### Phase 8: Other\n";
const PRIOR_HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const STALE_VERSION: &str = "devflow 4.0.0 (0000000000000000000000000000000000000000, clean)";

const FAKE_GH: &str = r#"#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE_DIR/gh.log"
resolve() {
    case "$1" in
        @pr-tip) git -C "$FAKE_REPO" rev-parse refs/heads/feature/phase-7.1-pr ;;
        @develop) git -C "$FAKE_REPO" rev-parse refs/remotes/origin/develop ;;
        *) printf '%s\n' "$1" ;;
    esac
}
emit() {
    if [ -f "$FAKE_DIR/$1" ]; then resolve "$(cat "$FAKE_DIR/$1")"; fi
    return 0
}
case "$1 $2" in
    "pr list") emit gh-pr-list ;;
    "pr create")
        if [ -f "$FAKE_DIR/gh-pr-list-after-create" ]; then cp "$FAKE_DIR/gh-pr-list-after-create" "$FAKE_DIR/gh-pr-list"; fi
        echo https://example.invalid/pull/7 ;;
    "pr checks")
        case "$*" in
            *--watch*) exit 0 ;;
            *workflow,bucket*) emit gh-workflow-checks ;;
            *) emit gh-checks ;;
        esac ;;
    "pr view")
        case "$*" in
            *mergeCommit*) emit gh-view-merge ;;
            *headRefOid*) emit gh-view-head ;;
            *state*) emit gh-view-state ;;
        esac ;;
    "api "*)
        case "$*" in
            *check-runs*) emit gh-checkruns ;;
            *reviews*) emit gh-reviews ;;
            *rules/branches*) emit gh-rules ;;
            *repositories/*) emit gh-repo ;;
            *contents/*) emit gh-workflow-content ;;
        esac ;;
    *) echo "fake gh: unexpected arguments: $*" >&2; exit 2 ;;
esac
"#;

const FAKE_CARGO: &str = r#"#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE_DIR/cargo.log"
if [ "$1" = install ] && [ -f "$FAKE_DIR/cargo-updates" ]; then
    echo @head-clean > "$FAKE_DIR/devflow-version"
fi
"#;

const FAKE_DEVFLOW: &str = r#"#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE_DIR/devflow.log"
if [ "$1" = --version ]; then
    version="$(cat "$FAKE_DIR/devflow-version")"
    if [ "$version" = @head-clean ]; then
        echo "devflow 4.0.0 ($(git -C "$FAKE_REPO" rev-parse HEAD), clean)"
    else
        echo "$version"
    fi
fi
"#;

const FAKE_SLEEP: &str = "#!/usr/bin/env bash\nprintf '%s\\n' \"$*\" >> \"$FAKE_DIR/sleep.log\"\n";

const FAKE_CUTTER: &str = r#"#!/usr/bin/env bash
printf '%s|%s\n' "$PWD" "$*" >> "$FAKE_DIR/cutter.log"
if [ -f "$FAKE_DIR/cutter-replay" ]; then
    tree='feature/phase-7.1^{tree}'
    if [ -f "$FAKE_DIR/cutter-replay-tree" ]; then tree="$(cat "$FAKE_DIR/cutter-replay-tree")"; fi
    replayed="$(git commit-tree "$tree" -p 'feature/phase-7.1^' -m 'feat(7.1-01): phase work, replayed')"
    git branch -f feature/phase-7.1-pr "$replayed"
else
    git branch -f feature/phase-7.1-pr feature/phase-7.1
fi
# The real cutter replays an included commit instead of reporting it skipped.
case " $* " in
    *" --include "*) ;;
    *) if [ -f "$FAKE_DIR/cutter-out" ]; then cat "$FAKE_DIR/cutter-out"; fi ;;
esac
if [ -f "$FAKE_DIR/cutter-log-to-dir" ]; then
    log="$(cat "$FAKE_DIR/cutter-log-to-dir")"
    rm -f "$log" && mkdir "$log"
fi
if [ -f "$FAKE_DIR/cutter-exit" ]; then exit "$(cat "$FAKE_DIR/cutter-exit")"; fi
"#;

const PRE_PUSH_COUNTER: &str = r#"#!/bin/sh
cat > /dev/null
if [ -f "$FAKE_DIR/pre-push-exit" ]; then exit "$(cat "$FAKE_DIR/pre-push-exit")"; fi
echo pushed >> "$FAKE_DIR/push-count"
"#;

/// How long a `pr` run whose cut log is lost may take before the test calls it hung.
const LOST_LOG_RUN_LIMIT: Duration = Duration::from_secs(60);
/// `timeout` exits 124 when the limit expires and 137 when it has to SIGKILL.
const TIMEOUT_EXPIRED_CODES: [i32; 2] = [124, 137];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repo root")
}

fn describe(out: &Output) -> String {
    format!(
        "status {:?}, stdout {:?}, stderr {:?}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn combined(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Asserts the run failed and printed `needle` on stdout or stderr.
fn assert_refused(out: &Output, needle: &str) {
    assert!(
        !out.status.success(),
        "expected a refusal: {}",
        describe(out)
    );
    assert!(
        combined(out).contains(needle),
        "expected {needle:?} in: {}",
        describe(out)
    );
}

fn assert_succeeded(out: &Output) {
    assert!(out.status.success(), "expected success: {}", describe(out));
}

/// A scratch origin, main checkout on `workspace/x` and phase worktree, plus fakes.
struct Fixture {
    _scratch: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    /// The phase branch's VERIFICATION.md carries `phase_status`; the workspace's copy says passed.
    fn new(phase_status: &str) -> Self {
        let scratch = tempfile::tempdir().expect("create scratch dir");
        let root = scratch.path().canonicalize().expect("canonicalize scratch");
        let fixture = Self {
            _scratch: scratch,
            root,
        };
        fixture.build_origin_and_repo();
        fixture.build_phase_branch(phase_status);
        fixture.build_fakes();
        fixture
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    fn ctl_dir(&self) -> PathBuf {
        self.root.join("ctl")
    }

    fn worktree(&self) -> PathBuf {
        self.repo().join(".worktrees/phase-7.1")
    }

    fn build_origin_and_repo(&self) {
        std::fs::create_dir_all(self.root.join("home/.config")).expect("create scratch home");
        std::fs::create_dir_all(self.ctl_dir()).expect("create ctl dir");
        self.git_in(
            &self.root,
            &["init", "-q", "--bare", "-b", "develop", "origin.git"],
        );
        self.git_in(&self.root, &["init", "-q", "-b", "develop", "repo"]);
        let repo = self.repo();
        self.git_in(&repo, &["config", "user.email", "test@example.com"]);
        self.git_in(&repo, &["config", "user.name", "test"]);
        for script in [SCRIPT, SYNC_SCRIPT, CUT_SCRIPT] {
            self.write(script, &read_repo_file(script));
        }
        self.write(ROADMAP, ROADMAP_TEXT);
        self.write(VERIFICATION, "---\nstatus: passed\n---\n");
        self.write("f.txt", "base\n");
        self.git_in(&repo, &["add", "-A"]);
        self.git_in(&repo, &["commit", "-q", "-m", "chore: base"]);
        let origin = self.root.join("origin.git");
        self.git_in(
            &repo,
            &["remote", "add", "origin", &origin.to_string_lossy()],
        );
        self.git_in(&repo, &["push", "-q", "origin", "develop"]);
        self.git_in(&repo, &["checkout", "-q", "-b", "workspace/x"]);
        std::fs::write(repo.join(".git/info/exclude"), ".worktrees/\n").expect("write exclude");
        let hooks = self.root.join("hooks");
        std::fs::create_dir_all(&hooks).expect("create hooks dir");
        write_executable(&hooks.join("pre-push"), PRE_PUSH_COUNTER);
        self.git_in(
            &repo,
            &["config", "core.hooksPath", &hooks.to_string_lossy()],
        );
    }

    fn build_phase_branch(&self, phase_status: &str) {
        let repo = self.repo();
        self.git_in(&repo, &["branch", PHASE_BRANCH]);
        self.git_in(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                ".worktrees/phase-7.1",
                PHASE_BRANCH,
            ],
        );
        let worktree = self.worktree();
        std::fs::write(worktree.join("phase.txt"), "phase work\n").expect("write phase work");
        std::fs::write(
            worktree.join(VERIFICATION),
            format!("---\nstatus: {phase_status}\n---\n"),
        )
        .expect("write phase verification");
        std::fs::write(worktree.join(LEARNINGS), "# Learnings\n").expect("write phase learnings");
        self.git_in(&worktree, &["add", "-A"]);
        self.git_in(
            &worktree,
            &["commit", "-q", "-m", "feat(7.1-01): phase work"],
        );
        self.git_in(
            &worktree,
            &[
                "notes",
                "--ref=external-review",
                "add",
                "-m",
                "lanes: codex",
                "HEAD",
            ],
        );
        self.git_in(
            &worktree,
            &[
                "push",
                "-q",
                "--no-verify",
                "origin",
                "refs/notes/external-review",
            ],
        );
    }

    fn build_fakes(&self) {
        let fakes = self.root.join("fakes");
        std::fs::create_dir_all(&fakes).expect("create fakes dir");
        for (name, body) in [
            ("gh", FAKE_GH),
            ("cargo", FAKE_CARGO),
            ("devflow", FAKE_DEVFLOW),
            ("sleep", FAKE_SLEEP),
            ("cutter", FAKE_CUTTER),
        ] {
            write_executable(&fakes.join(name), body);
        }
        self.ctl("gh-pr-list-after-create", "7");
        self.ctl("gh-view-head", "@pr-tip");
        self.ctl("gh-checks", "ci\tpass");
        self.ctl("gh-checkruns", "completed");
        self.ctl("devflow-version", STALE_VERSION);
    }

    /// Sets what a fake answers with (a file under the ctl dir).
    fn ctl(&self, name: &str, content: &str) {
        std::fs::write(self.ctl_dir().join(name), content).expect("write ctl file");
    }

    fn ctl_log(&self, name: &str) -> String {
        std::fs::read_to_string(self.ctl_dir().join(name)).unwrap_or_default()
    }

    fn log_lines(&self, name: &str) -> usize {
        self.ctl_log(name).lines().count()
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.repo().join(rel);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
        std::fs::write(path, text).expect("write file");
    }

    fn write_review_state(&self, finished: bool, reports: &[&str]) {
        self.write(
            ".devflow/state-07.1.json",
            &serde_json::json!({"finished": finished, "review_reports": reports}).to_string(),
        );
    }

    fn write_review_round(&self, round: usize, text: &str) {
        let dir = format!(".devflow/reviews/phase-07.1/round-{round}");
        self.write(&format!("{dir}/report.md"), text);
        self.write(&format!("{dir}/result.json"), r#"{"blocking":true}"#);
    }

    /// A command that reads no config or repository state from outside the scratch directory.
    fn hermetic(&self, program: &str, cwd: &Path) -> Command {
        let home = self.root.join("home");
        let original_path = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(
            std::iter::once(self.root.join("fakes")).chain(std::env::split_paths(&original_path)),
        )
        .expect("join PATH");
        let mut cmd = Command::new(program);
        cmd.current_dir(cwd)
            .env("PATH", path)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // A caller's locale the host cannot load makes every Bash warn on stderr (#603).
            .env("LC_ALL", "C")
            .env("FAKE_DIR", self.ctl_dir())
            .env("FAKE_REPO", self.repo())
            .env("CLOSE_PHASE_CUTTER", self.root.join("fakes/cutter"));
        for name in REPO_LOCAL_GIT_VARS.iter().chain(ALSO_REDIRECTING_GIT_VARS) {
            cmd.env_remove(name);
        }
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_CONFIG",
            "GIT_PREFIX",
        ] {
            cmd.env_remove(name);
        }
        cmd
    }

    fn git_in(&self, dir: &Path, args: &[&str]) -> String {
        let out = self
            .hermetic("git", dir)
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("run git {args:?}: {error}"));
        assert!(out.status.success(), "git {args:?}: {}", describe(&out));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn git(&self, args: &[&str]) -> String {
        self.git_in(&self.repo(), args)
    }

    fn run(&self, mode: &str) -> Output {
        self.run_with(mode, &[])
    }

    /// `run` with `extra` arguments after the phase number.
    fn run_with(&self, mode: &str, extra: &[&str]) -> Output {
        self.hermetic("bash", &self.repo())
            .args([SCRIPT, mode, PHASE])
            .args(extra)
            .output()
            .expect("run close-phase.sh")
    }

    /// `run` bounded by `limit`: `timeout` signals the script's whole process group, so a
    /// `grep` it started dies with it. Panics when the bound expired.
    fn run_within(&self, mode: &str, limit: Duration) -> Output {
        let out = self
            .hermetic("timeout", &self.repo())
            .args(["--kill-after=5", &limit.as_secs().to_string(), "bash"])
            .args([SCRIPT, mode, PHASE])
            .output()
            .expect("run close-phase.sh under timeout");
        let code = out.status.code();
        assert!(
            !code.is_some_and(|c| TIMEOUT_EXPIRED_CODES.contains(&c)),
            "close-phase.sh {mode} did not finish within {limit:?}: cut_step read a lost cut.log back without end; {}",
            describe(&out)
        );
        out
    }

    /// The state dir's `cut.log`, created before the run so the script finds it in place.
    fn cut_log_path(&self) -> PathBuf {
        let state = self.state_dir();
        std::fs::create_dir_all(&state).expect("create state dir");
        state.join("cut.log")
    }

    /// Where the script keeps this phase's state, outside the repository.
    fn state_dir(&self) -> PathBuf {
        let hashed = self
            .hermetic("sh", &self.root)
            .args(["-c", "printf %s \"$1\" | sha256sum | cut -c1-12", "sh"])
            .arg(self.repo())
            .output()
            .expect("hash the repo path");
        let hash = String::from_utf8_lossy(&hashed.stdout).trim().to_owned();
        self.root
            .join("home/state/devflow-close-out")
            .join(hash)
            .join(PHASE)
    }

    /// Records a verified PR (what a successful `pr` run leaves) and sets gh to report it merged.
    fn record_merged_pr(&self, recorded_head: &str, reported_head: &str) {
        let state = self.state_dir();
        std::fs::create_dir_all(&state).expect("create state dir");
        let tip = self.git(&["rev-parse", PHASE_BRANCH]);
        std::fs::write(
            state.join("pr"),
            format!("number=7\nhead={recorded_head}\nphase_tip={tip}\n"),
        )
        .expect("write pr state");
        self.ctl("gh-view-state", "MERGED");
        self.ctl("gh-view-head", reported_head);
        self.ctl("gh-view-merge", "@develop");
    }

    fn cargo_updates_version(&self) {
        self.ctl("cargo-updates", "yes");
    }
}

fn read_repo_file(rel: &str) -> String {
    let path = repo_root().join(rel);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

#[test]
fn pr_refuses_when_the_phase_branch_verification_needs_a_human() {
    let fixture = Fixture::new("human_needed");
    let out = fixture.run("pr");
    assert_refused(&out, "status 'human_needed', expected 'passed'");
    assert!(
        fixture.ctl_log("cutter.log").is_empty(),
        "the cutter must not run: {}",
        describe(&out)
    );
}

#[test]
fn pr_runs_the_cutter_for_the_phase_when_verification_passed() {
    let fixture = Fixture::new("passed");
    let out = fixture.run("pr");
    let cutter_log = fixture.ctl_log("cutter.log");
    assert!(
        cutter_log.contains("--phase 7.1"),
        "cutter log {cutter_log:?}: {}",
        describe(&out)
    );
    assert!(
        cutter_log.contains(".worktrees/phase-7.1|"),
        "the cutter runs in the phase worktree: {cutter_log:?}"
    );
}

#[test]
fn pr_copies_round_reports_into_the_phase_directory_before_the_cut() {
    let fixture = Fixture::new("passed");
    fixture.write_review_round(1, "first\n");
    fixture.write_review_round(2, "second\n");
    fixture.write_review_state(true, &[RUNTIME_R1, RUNTIME_R2]);
    std::fs::write(fixture.worktree().join("unrelated"), "staged\n").unwrap();
    fixture.git_in(&fixture.worktree(), &["add", "unrelated"]);

    let out = fixture.run("pr");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("these are the report paths the rounds' review notes name"),
        "{}",
        describe(&out)
    );
    for (path, expected) in [(REVIEW_R1, "first"), (REVIEW_R2, "second")] {
        assert!(stdout.contains(path), "{stdout}");
        assert_eq!(
            fixture.git(&["show", &format!("{PHASE_BRANCH}:{path}")]),
            expected
        );
    }
    assert_eq!(
        fixture.git(&["log", "-1", "--format=%s", PHASE_BRANCH]),
        "docs(7.1): add external review round reports"
    );
    assert_eq!(
        fixture.git(&[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-r",
            PHASE_BRANCH
        ]),
        format!("{REVIEW_R1}\n{REVIEW_R2}")
    );
    assert_eq!(
        fixture.git_in(&fixture.worktree(), &["diff", "--cached", "--name-only"]),
        "unrelated"
    );
    let source = fixture.git(&["rev-parse", PHASE_BRANCH]);
    let cut = std::fs::read_to_string(fixture.state_dir().join("cut.ok")).expect("cut recorded");
    assert!(
        cut.lines().any(|line| line == format!("source={source}")),
        "{cut}"
    );
}

#[test]
fn pr_refuses_a_directory_at_a_review_report_destination() {
    let fixture = Fixture::new("passed");
    fixture.write_review_round(1, "report\n");
    fixture.write_review_state(true, &[RUNTIME_R1]);
    let dest = fixture.worktree().join(REVIEW_R1);
    std::fs::create_dir(&dest).unwrap();
    std::fs::write(dest.join("unrelated"), "inside the destination\n").unwrap();
    std::fs::write(fixture.worktree().join("unrelated"), "staged\n").unwrap();
    fixture.git_in(&fixture.worktree(), &["add", "unrelated"]);
    let before = fixture.git(&["rev-parse", PHASE_BRANCH]);

    let out = fixture.run("pr");
    assert_refused(&out, "review report destination is not a regular file");
    assert_eq!(fixture.git(&["rev-parse", PHASE_BRANCH]), before);
    assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 1);
    assert_eq!(
        fixture.git_in(&fixture.worktree(), &["diff", "--cached", "--name-only"]),
        "unrelated"
    );
}

#[test]
fn pr_validates_later_review_destinations_before_copying() {
    let fixture = Fixture::new("passed");
    fixture.write_review_round(1, "first\n");
    fixture.write_review_round(2, "second\n");
    fixture.write_review_state(true, &[RUNTIME_R1, RUNTIME_R2]);
    std::fs::create_dir(fixture.worktree().join(REVIEW_R2)).unwrap();

    let out = fixture.run("pr");

    assert_refused(&out, "review report destination is not a regular file");
    assert!(!fixture.worktree().join(REVIEW_R1).exists());
}

#[test]
fn pr_preserves_locally_edited_review_reports() {
    let fixture = Fixture::new("passed");
    fixture.write_review_round(1, "first\n");
    fixture.write_review_round(2, "second\n");
    fixture.write_review_state(true, &[RUNTIME_R1, RUNTIME_R2]);
    let wt = fixture.worktree();
    let dest = wt.join(REVIEW_R2);
    std::fs::write(&dest, "previous report\n").unwrap();
    fixture.git_in(&wt, &["add", REVIEW_R2]);
    fixture.git_in(&wt, &["commit", "-qm", "Add previous report"]);
    std::fs::write(&dest, "local edit\n").unwrap();

    let out = fixture.run("pr");

    assert_refused(&out, "review report destination has local edits");
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "local edit\n");
    assert!(!wt.join(REVIEW_R1).exists());
}

#[test]
fn pr_copies_only_the_rounds_the_finished_run_accepted() {
    let fixture = Fixture::new("passed");
    for round in [1, 2, 3, 10] {
        fixture.write_review_round(round, &format!("round {round}\n"));
    }
    fixture.write_review_state(true, &[RUNTIME_R1, RUNTIME_R2]);
    let out = fixture.run("pr");
    assert!(
        fixture.worktree().join(REVIEW_R1).is_file()
            && fixture.worktree().join(REVIEW_R2).is_file(),
        "accepted reports missing: {}",
        describe(&out)
    );
    for round in [3, 10] {
        assert!(
            !fixture
                .worktree()
                .join(REVIEW_R1.replace("R1.md", &format!("R{round}.md")))
                .exists(),
            "unaccepted round {round} copied"
        );
    }

    let fixture = Fixture::new("passed");
    fixture.write_review_round(2, "wrong position\n");
    fixture.write_review_round(3, "placeholder\n");
    fixture.write("outside.md", "outside\n");
    let report = ".devflow/reviews/phase-07.1/round-3/report.md";
    std::fs::remove_file(fixture.repo().join(report)).unwrap();
    std::os::unix::fs::symlink(
        fixture.repo().join("outside.md"),
        fixture.repo().join(report),
    )
    .unwrap();
    fixture.write_review_state(
        true,
        &[
            RUNTIME_R2,
            ".devflow/reviews/phase-07.1/round-2/../../../outside.md",
            report,
        ],
    );
    let before = fixture.git(&["rev-parse", PHASE_BRANCH]);
    let out = fixture.run("pr");
    let stdout = String::from_utf8_lossy(&out.stdout);
    for round in 1..=3 {
        assert!(
            stdout.lines().any(|line| line
                .contains(&format!("Review reports: round {round} report"))
                && line.ends_with("skipped")),
            "{stdout}"
        );
    }
    assert_eq!(fixture.git(&["rev-parse", PHASE_BRANCH]), before);

    let fixture = Fixture::new("passed");
    let outside = fixture.root.join("outside-round");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("report.md"), "outside\n").unwrap();
    let round = fixture
        .repo()
        .join(RUNTIME_R1)
        .parent()
        .unwrap()
        .to_path_buf();
    std::fs::create_dir_all(round.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(outside, round).unwrap();
    fixture.write_review_state(true, &[RUNTIME_R1]);
    let out = fixture.run("pr");
    assert_succeeded(&out);
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains("outside its round directory or missing; skipped"),
        "{}",
        describe(&out)
    );
    assert!(!fixture.worktree().join(REVIEW_R1).exists());

    for (finished, message) in [
        (
            Some(false),
            "Review reports: the phase's run has not finished",
        ),
        (None, "Review reports: no run state"),
    ] {
        let fixture = Fixture::new("passed");
        fixture.write_review_round(1, "unused\n");
        if let Some(finished) = finished {
            fixture.write_review_state(finished, &[RUNTIME_R1]);
        }
        let before = fixture.git(&["rev-parse", PHASE_BRANCH]);
        let out = fixture.run("pr");
        assert!(out.status.success(), "{}", describe(&out));
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(message),
            "{}",
            describe(&out)
        );
        assert_eq!(fixture.git(&["rev-parse", PHASE_BRANCH]), before);
    }
}

#[test]
fn pr_with_no_round_reports_copies_nothing_and_says_so() {
    let fixture = Fixture::new("passed");
    write_executable(
        &fixture.root.join("fakes/jq"),
        "#!/bin/sh\nprintf 'called\\n' >> \"$FAKE_DIR/jq-calls\"\nexit 1\n",
    );
    let before = fixture.git(&["rev-parse", PHASE_BRANCH]);
    let out = fixture.run("pr");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("Review reports: none"),
        "{}",
        describe(&out)
    );
    assert_eq!(fixture.git(&["rev-parse", PHASE_BRANCH]), before);
    assert!(fixture.ctl_log("cutter.log").contains("--phase 7.1"));
    assert!(fixture.ctl_log("jq-calls").is_empty());
    let script = read_repo_file(SCRIPT);
    let (_, body) = script.split_once("require_prerequisites() {").unwrap();
    let (body, _) = body.split_once("\n}").unwrap();
    assert!(
        !body
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|word| word == "jq")
    );
}

#[test]
fn a_rerun_of_pr_makes_no_second_reports_commit() {
    let fixture = Fixture::new("passed");
    fixture.write_review_round(1, "first\n");
    fixture.write_review_state(true, &[RUNTIME_R1]);
    let first = fixture.run("pr");
    assert!(
        fixture.worktree().join(REVIEW_R1).exists(),
        "{}",
        describe(&first)
    );
    let second = fixture.run("pr");
    assert!(
        String::from_utf8_lossy(&second.stdout).contains("Review reports: already committed"),
        "{}",
        describe(&second)
    );
    assert_eq!(
        fixture.git(&["rev-list", "--count", PHASE_BRANCH, "--", REVIEW_R1]),
        "1"
    );
}

#[test]
fn pr_names_the_hand_recorded_note_after_a_recorded_cap_approval() {
    let started = serde_json::json!({"phase": "7.1", "event": "review_started"});
    let approval = serde_json::json!({
        "phase": "7.1",
        "event": "review_cap_approved",
        "report": RUNTIME_R1,
        "round": 1,
    });
    let finished = serde_json::json!({"phase": "7.1", "event": "workflow_finished"});
    let reviewed = serde_json::json!({
        "phase": "7.1",
        "event": "review_finished",
        "report": RUNTIME_R1,
        "lanes": [
            {"name": "codex", "outcome": "findings"},
            {"name": "pi", "outcome": "dropped"},
        ],
    });
    let mut other_phase = approval.clone();
    other_phase["phase"] = serde_json::json!("8.1");
    for (events, expected) in [
        (vec![&started, &reviewed, &approval, &finished], true),
        (vec![&started, &finished], false),
        (vec![&approval, &started, &finished], false),
        (vec![&started, &other_phase, &finished], false),
    ] {
        let fixture = Fixture::new("passed");
        fixture.write_review_round(1, "blocking report\n");
        let head = fixture.git(&["rev-parse", PHASE_BRANCH]);
        fixture.write(
            ".devflow/state-07.1.json",
            &serde_json::json!({"finished": true, "review_reports": [RUNTIME_R1], "review_head": head})
                .to_string(),
        );
        fixture.write(
            ".devflow/events.jsonl",
            &events
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let out = fixture.run("pr");
        assert_succeeded(&out);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let line = stdout.lines().find(|line| line.contains("cap approval"));
        assert_eq!(line.is_some(), expected, "{stdout}");
        if let Some(line) = line {
            assert!(
                line.contains(&format!(
                    "record-external-review {head} --lanes codex --report {REVIEW_R1}"
                )),
                "{line}"
            );
        }
    }
}

#[test]
fn pr_reads_a_passed_status_from_a_report_larger_than_a_pipe_buffer() {
    const PIPE_BUFFER_OVERRUN_BYTES: usize = 256 * 1024;
    let body = "evidence line\n".repeat(PIPE_BUFFER_OVERRUN_BYTES / "evidence line\n".len());
    let fixture = Fixture::new(&format!("passed\n---\n{body}"));
    let out = fixture.run("pr");
    let cutter_log = fixture.ctl_log("cutter.log");
    assert!(
        cutter_log.contains("--phase 7.1"),
        "a large passed report still reaches the cutter: {}",
        describe(&out)
    );
}

#[test]
fn pr_stops_on_a_skipped_commit_line_and_pushes_nothing() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "  skipped abc1234 fix(x): y\n");
    let out = fixture.run("pr");
    assert_refused(&out, "skipped abc1234 fix(x): y");
    assert!(
        !fixture.state_dir().join("cut.ok").exists(),
        "cut.ok must be absent"
    );
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
}

#[test]
fn pr_stops_on_a_skipped_commit_made_on_the_phase_branch() {
    let fixture = Fixture::new("passed");
    let phase_commit = fixture.git(&["rev-parse", "--short", PHASE_BRANCH]);
    let line = format!("  skipped {} fix(x): y", phase_commit.trim());
    fixture.ctl("cutter-out", &format!("{line}\n"));
    let out = fixture.run("pr");
    assert_refused(&out, &line);
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
}

#[test]
fn pr_ignores_a_skipped_commit_made_before_the_phase_forked() {
    let fixture = Fixture::new("passed");
    let fork = fixture.git(&["merge-base", "HEAD", PHASE_BRANCH]);
    let short = &fork.trim()[..7];
    fixture.ctl(
        "cutter-out",
        &format!("  skipped {short} chore: workspace history\n"),
    );
    let out = fixture.run("pr");
    assert!(
        fixture.state_dir().join("cut.ok").exists(),
        "an inherited workspace commit must not stop the cut: {}",
        describe(&out)
    );
}

/// Merges a new develop commit into the workspace and the phase branch after the fork, so
/// they have two merge bases and git prints develop's. Returns a workspace commit from
/// before the fork, which that merge base does not contain.
fn sync_develop_into_both_branches(fixture: &Fixture) -> String {
    let worktree = fixture.worktree();
    fixture.write("workspace.txt", "workspace history\n");
    fixture.git(&["add", "workspace.txt"]);
    fixture.git(&["commit", "-q", "-m", "chore: workspace history"]);
    let old = fixture.git(&["rev-parse", "HEAD"]);
    fixture.git_in(&worktree, &["rebase", "-q", "workspace/x"]);

    fixture.git(&["checkout", "-q", "develop"]);
    fixture.write("develop.txt", "develop moved\n");
    fixture.git(&["add", "develop.txt"]);
    // git prints the newest merge base first.
    let commit = fixture
        .hermetic("git", &fixture.repo())
        .env("GIT_COMMITTER_DATE", "2099-01-01T00:00:00Z")
        .args(["commit", "-q", "-m", "feat: develop moved"])
        .output()
        .expect("commit on develop");
    assert!(commit.status.success(), "{}", describe(&commit));
    let develop = fixture.git(&["rev-parse", "HEAD"]);
    fixture.git(&["checkout", "-q", "workspace/x"]);
    fixture.git(&["merge", "-q", "--no-ff", "--no-edit", "develop"]);
    fixture.git_in(
        &worktree,
        &["merge", "-q", "--no-ff", "--no-edit", "develop"],
    );
    assert_eq!(
        fixture.git(&["merge-base", "workspace/x", PHASE_BRANCH]),
        develop,
        "the fixture must make git print develop's merge base"
    );
    old
}

/// #664: with develop merged into both branches, a workspace commit from before the fork
/// is still not the phase's to replay.
#[test]
fn pr_ignores_old_workspace_commits_after_develop_was_merged_into_both_branches() {
    let fixture = Fixture::new("passed");
    let old = sync_develop_into_both_branches(&fixture);
    fixture.ctl(
        "cutter-out",
        &format!("  skipped {} chore: workspace history\n", &old[..7]),
    );
    let out = fixture.run("pr");
    assert!(
        fixture.state_dir().join("cut.ok").exists(),
        "an old workspace commit must not stop the cut: {}",
        describe(&out)
    );
}

/// #664 control: in the same history, a skipped commit made on the phase branch still stops
/// the cut, and only that commit is reported.
#[test]
fn pr_still_stops_on_a_phase_commit_after_develop_was_merged_into_both_branches() {
    let fixture = Fixture::new("passed");
    let old = sync_develop_into_both_branches(&fixture);
    let sha = commit_on_phase(&fixture, "stray.txt", "stray\n", "fix(x): y");
    let line = format!("  skipped {} fix(x): y", &sha[..7]);
    fixture.ctl(
        "cutter-out",
        &format!("  skipped {} chore: workspace history\n{line}\n", &old[..7]),
    );
    let out = fixture.run("pr");
    assert_refused(&out, &line);
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains(&old[..7]),
        "{}",
        describe(&out)
    );
    assert!(!fixture.state_dir().join("cut.ok").exists());
}

/// Commits `content` to `file` on the phase branch and returns the commit id.
fn commit_on_phase(fixture: &Fixture, file: &str, content: &str, subject: &str) -> String {
    let worktree = fixture.worktree();
    std::fs::write(worktree.join(file), content).expect("write phase file");
    fixture.git_in(&worktree, &["add", "-A"]);
    fixture.git_in(&worktree, &["commit", "-q", "-m", subject]);
    fixture.git_in(&worktree, &["rev-parse", "HEAD"])
}

/// A fixture whose `pr` run passed with a replayed cut (new commit ids), and the PR tip
/// it pushed.
fn fixture_with_an_open_pr() -> (Fixture, String) {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-replay", "");
    assert_succeeded(&fixture.run("pr"));
    let tip = fixture.git(&["rev-parse", PR_BRANCH]);
    assert_eq!(remote_pr_tip(&fixture), tip);
    (fixture, tip)
}

fn remote_pr_tip(fixture: &Fixture) -> String {
    let line = fixture.git(&["ls-remote", "origin", &format!("refs/heads/{PR_BRANCH}")]);
    line.split('\t').next().unwrap_or_default().to_owned()
}

/// Asserts `pr` was refused for `needle` with the cutter not run again and the PR branch
/// on origin and locally still at the given tips.
fn assert_fix_refused(fixture: &Fixture, needle: &str, local: &str, remote: &str) {
    let out = fixture.run("pr");
    assert_refused(&out, needle);
    assert_eq!(fixture.log_lines("cutter.log"), 1, "{}", describe(&out));
    assert_eq!(fixture.git(&["rev-parse", PR_BRANCH]), local);
    assert_eq!(remote_pr_tip(fixture), remote);
    assert!(
        !fixture.repo().join(".worktrees/_close-out-push").exists(),
        "the scratch worktree must be removed: {}",
        describe(&out)
    );
}

/// #666: commits made on the phase branch after the PR was cut land on top of the PR branch,
/// without their never-upstream paths, and `finish` accepts the merged PR.
#[test]
fn pr_replays_a_fix_made_after_the_cut_and_finish_accepts_it() {
    let (fixture, first) = fixture_with_an_open_pr();
    std::fs::write(fixture.worktree().join("CLAUDE.md"), "agent file\n").expect("write agent file");
    std::fs::write(fixture.worktree().join(LEARNINGS), "# More\n").expect("write learnings");
    commit_on_phase(
        &fixture,
        "phase.txt",
        "phase work, fixed\n",
        "fix(7.1-fix): one",
    );
    std::fs::write(fixture.worktree().join(LEARNINGS), "# Even more\n").expect("write learnings");
    fixture.git_in(&fixture.worktree(), &["commit", "-qam", "docs(7.1): notes"]);
    commit_on_phase(&fixture, "two.txt", "two\n", "fix(anything): two");

    let out = fixture.run("pr");
    assert_succeeded(&out);
    assert_eq!(fixture.log_lines("cutter.log"), 1, "{}", describe(&out));
    let tip = fixture.git(&["rev-parse", PR_BRANCH]);
    assert_eq!(remote_pr_tip(&fixture), tip);
    let range = format!("{first}..{tip}");
    assert_eq!(
        fixture.git(&["log", "--reverse", "--format=%s", &range]),
        "fix(7.1-fix): one\nfix(anything): two"
    );
    assert_eq!(
        fixture.git(&["diff", "--name-only", &first, &tip]),
        "phase.txt\ntwo.txt",
        "never-upstream paths must stay off the PR"
    );
    assert_eq!(
        fixture.git(&["show", &format!("{tip}:phase.txt")]),
        "phase work, fixed"
    );
    fixture.git(&["merge-base", "--is-ancestor", &first, &tip]);

    fixture.ctl("gh-view-state", "MERGED");
    fixture.ctl("gh-view-merge", "@develop");
    fixture.cargo_updates_version();
    assert_succeeded(&fixture.run("finish"));
    fixture.git(&["merge-base", "--is-ancestor", PHASE_BRANCH, "HEAD"]);
}

/// #666: a planning-only commit after the cut leaves the PR as it is and is recorded, so
/// `finish` does not refuse the moved phase branch.
#[test]
fn pr_records_a_planning_only_commit_made_after_the_cut() {
    let (fixture, first) = fixture_with_an_open_pr();
    let phase_tip = commit_on_phase(&fixture, LEARNINGS, "# More\n", "docs(7.1): notes");
    assert_succeeded(&fixture.run("pr"));
    assert_eq!(remote_pr_tip(&fixture), first);
    let recorded = std::fs::read_to_string(fixture.state_dir().join("pr")).expect("read pr state");
    assert_eq!(
        recorded,
        format!("number=7\nhead={first}\nphase_tip={phase_tip}\n")
    );
}

/// #666: a replay that never reached origin does not block the next fix.
#[test]
fn pr_replays_a_second_fix_after_the_first_failed_to_push() {
    let (fixture, first) = fixture_with_an_open_pr();
    commit_on_phase(&fixture, "one.txt", "one\n", "fix(7.1): one");
    fixture.ctl("pre-push-exit", "1");
    assert_refused(&fixture.run("pr"), "pushing feature/phase-7.1-pr exited");
    assert_eq!(remote_pr_tip(&fixture), first);
    std::fs::remove_file(fixture.ctl_dir().join("pre-push-exit")).expect("let pushes pass");
    commit_on_phase(&fixture, "two.txt", "two\n", "fix(7.1): two");
    assert_succeeded(&fixture.run("pr"));
    assert_eq!(
        fixture.git(&[
            "log",
            "--reverse",
            "--format=%s",
            &format!("{first}..origin/{PR_BRANCH}")
        ]),
        "fix(7.1): one\nfix(7.1): two"
    );
}

/// #666 control: a PR branch someone else moved on origin is still refused.
#[test]
fn pr_refuses_a_fix_when_the_pr_branch_moved_on_origin() {
    let (fixture, first) = fixture_with_an_open_pr();
    let foreign = fixture.git(&[
        "commit-tree",
        &format!("{first}^{{tree}}"),
        "-p",
        &first,
        "-m",
        "foreign",
    ]);
    fixture.git(&[
        "push",
        "-q",
        "--no-verify",
        "origin",
        &format!("{foreign}:refs/heads/{PR_BRANCH}"),
    ]);
    commit_on_phase(&fixture, "one.txt", "one\n", "fix(7.1): one");
    assert_fix_refused(
        &fixture,
        "that this script did not approve",
        &first,
        &foreign,
    );
}

/// #666 control: a rewritten phase branch no longer contains what the PR was cut from.
#[test]
fn pr_refuses_a_fix_when_the_phase_branch_was_rewritten() {
    let (fixture, first) = fixture_with_an_open_pr();
    fixture.git_in(
        &fixture.worktree(),
        &["commit", "-q", "--amend", "-m", "feat(7.1-01): reworded"],
    );
    assert_fix_refused(&fixture, "was rewritten since", &first, &first);
}

/// #666 control: a merge made after the cut may carry changes no single commit holds.
#[test]
fn pr_refuses_a_fix_when_the_phase_branch_gained_a_merge() {
    let (fixture, first) = fixture_with_an_open_pr();
    fixture.write("workspace.txt", "more\n");
    fixture.git(&["add", "workspace.txt"]);
    fixture.git(&["commit", "-q", "-m", "chore: workspace"]);
    fixture.git_in(
        &fixture.worktree(),
        &["merge", "-q", "--no-ff", "--no-edit", "workspace/x"],
    );
    assert_fix_refused(&fixture, "gained a merge commit", &first, &first);
}

/// #666 control: a fix that does not apply to the PR branch stops with its commit named, and
/// the fix before it is not left on the PR branch.
#[test]
fn pr_refuses_a_fix_that_conflicts_with_the_pr_branch() {
    let fixture = Fixture::new("passed");
    // The cut lacks this file, as when a commit was left out of the PR.
    fixture.ctl("cutter-replay", "");
    commit_on_phase(&fixture, "absent.txt", "a\n", "chore: not in the PR");
    fixture.ctl("cutter-replay-tree", "feature/phase-7.1^^{tree}");
    assert_succeeded(&fixture.run("pr"));
    let first = fixture.git(&["rev-parse", PR_BRANCH]);
    commit_on_phase(&fixture, "one.txt", "one\n", "fix(7.1): one");
    let bad = commit_on_phase(&fixture, "absent.txt", "b\n", "fix(7.1): two");
    assert_fix_refused(&fixture, &format!("{bad} does not apply"), &first, &first);
}

/// Review of d175cf4: the last `only` line counts without a trailing newline, and a PR
/// branch without the phase's planning files stays without them.
#[test]
fn pr_keeps_declared_workspace_paths_off_a_replayed_fix() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-replay", "");
    fixture.ctl("cutter-replay-tree", "develop^{tree}");
    assert_refused(&fixture.run("pr"), "record-external-review");
    let first = fixture.git(&["rev-parse", PR_BRANCH]);
    fixture.git(&[
        "notes",
        "--ref=external-review",
        "add",
        "-m",
        "lanes: codex",
        &first,
    ]);
    fixture.git(&[
        "push",
        "-q",
        "--no-verify",
        "origin",
        "refs/notes/external-review",
    ]);
    assert_succeeded(&fixture.run("pr"));
    let worktree = fixture.worktree();
    std::fs::write(
        worktree.join(".workspace-divergence"),
        "only one.sh\nonly private",
    )
    .expect("write manifest");
    std::fs::write(worktree.join("one.sh"), "x\n").expect("write workspace-only file");
    std::fs::write(worktree.join("private"), "x\n").expect("write workspace-only file");
    std::fs::write(worktree.join(LEARNINGS), "# More\n").expect("write learnings");
    commit_on_phase(&fixture, "code.txt", "fix\n", "fix(7.1): one");
    assert_succeeded(&fixture.run("pr"));
    assert_eq!(
        fixture.git(&["diff", "--name-only", &first, PR_BRANCH]),
        "code.txt"
    );
}

/// Review of d175cf4: a PR branch someone moved back on origin is not the one this script
/// pushed, although it is an ancestor of it.
#[test]
fn pr_refuses_a_fix_when_the_pr_branch_was_moved_back_on_origin() {
    let (fixture, first) = fixture_with_an_open_pr();
    let older = fixture.git(&["rev-parse", &format!("{first}^")]);
    fixture.git(&[
        "push",
        "-q",
        "--no-verify",
        "--force",
        "origin",
        &format!("{older}:refs/heads/{PR_BRANCH}"),
    ]);
    commit_on_phase(&fixture, "one.txt", "one\n", "fix(7.1): one");
    assert_fix_refused(&fixture, "that this script did not approve", &first, &older);
}

/// Review of d175cf4: a fix that failed the pre-push hook may be amended, since origin never
/// had it.
#[test]
fn pr_replays_an_amended_fix_after_its_push_failed() {
    let (fixture, first) = fixture_with_an_open_pr();
    commit_on_phase(&fixture, "one.txt", "bad\n", "fix(7.1): one");
    fixture.ctl("pre-push-exit", "1");
    assert_refused(&fixture.run("pr"), "pushing feature/phase-7.1-pr exited");
    std::fs::remove_file(fixture.ctl_dir().join("pre-push-exit")).expect("let pushes pass");
    std::fs::write(fixture.worktree().join("one.txt"), "good\n").expect("write fix");
    fixture.git_in(
        &fixture.worktree(),
        &["commit", "-qa", "--amend", "--no-edit"],
    );
    assert_succeeded(&fixture.run("pr"));
    let tip = remote_pr_tip(&fixture);
    assert_eq!(fixture.git(&["rev-parse", &format!("{tip}^")]), first);
    assert_eq!(fixture.git(&["show", &format!("{tip}:one.txt")]), "good");
}

/// Review of d175cf4: a run killed after the PR branch moved, before `cut.ok` was written,
/// does not block the next one.
#[test]
fn pr_recovers_from_a_replay_interrupted_before_it_was_recorded() {
    let (fixture, first) = fixture_with_an_open_pr();
    let cut_ok = fixture.state_dir().join("cut.ok");
    let before = std::fs::read(&cut_ok).expect("read cut.ok");
    commit_on_phase(&fixture, "one.txt", "one\n", "fix(7.1): one");
    fixture.ctl("pre-push-exit", "1");
    assert_refused(&fixture.run("pr"), "pushing feature/phase-7.1-pr exited");
    std::fs::remove_file(fixture.ctl_dir().join("pre-push-exit")).expect("let pushes pass");
    std::fs::write(&cut_ok, before).expect("restore the earlier cut.ok");
    assert_succeeded(&fixture.run("pr"));
    let tip = remote_pr_tip(&fixture);
    assert_eq!(fixture.git(&["rev-parse", &format!("{tip}^")]), first);
}

/// Review of d175cf4: moving a branch checked out elsewhere would leave that worktree with
/// the fix staged in reverse.
#[test]
fn pr_refuses_a_fix_while_the_pr_branch_is_checked_out() {
    let (fixture, first) = fixture_with_an_open_pr();
    let other = fixture.root.join("review");
    fixture.git(&["worktree", "add", "-q", &other.to_string_lossy(), PR_BRANCH]);
    commit_on_phase(&fixture, "one.txt", "one\n", "fix(7.1): one");
    assert_fix_refused(&fixture, "is checked out in", &first, &first);
    assert_eq!(fixture.git_in(&other, &["status", "--porcelain"]), "");
}

/// Review of d175cf4: an unreachable origin is reported as that, once.
#[test]
fn pr_names_an_unreachable_origin_when_a_fix_waits() {
    let (fixture, _) = fixture_with_an_open_pr();
    commit_on_phase(&fixture, "one.txt", "one\n", "fix(7.1): one");
    fixture.git(&["remote", "set-url", "origin", "/nonexistent"]);
    let out = fixture.run("pr");
    assert_refused(&out, "cannot reach origin");
    assert_eq!(
        combined(&out).matches("cannot reach origin").count(),
        1,
        "{}",
        describe(&out)
    );
}

/// Makes every later git call with `argument` among its arguments exit 128.
fn break_git(fixture: &Fixture, argument: &str) {
    let found = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .expect("find git");
    let git = String::from_utf8_lossy(&found.stdout).trim().to_owned();
    write_executable(
        &fixture.root.join("fakes/git"),
        &format!(
            "#!/bin/sh\ncase \" $* \" in *\" {argument} \"*) echo 'fake git: broken' >&2; exit 128 ;; esac\nexec {git} \"$@\"\n"
        ),
    );
}

/// Review round 2: without a new phase commit, a PR branch moved back on origin is refused
/// too, not pushed forward again.
#[test]
fn pr_refuses_an_unchanged_rerun_when_the_pr_branch_was_moved_back_on_origin() {
    let (fixture, first) = fixture_with_an_open_pr();
    let older = fixture.git(&["rev-parse", &format!("{first}^")]);
    fixture.git(&[
        "push",
        "-q",
        "--no-verify",
        "--force",
        "origin",
        &format!("{older}:refs/heads/{PR_BRANCH}"),
    ]);
    assert_fix_refused(&fixture, "that this script did not push", &first, &older);
}

/// Review round 2: a run killed between its push and the cut.pushed record, then a fix whose
/// push fails and is amended, still leaves a PR branch the script knows.
#[test]
fn pr_recovers_when_the_push_was_never_recorded_and_the_next_one_fails() {
    let (fixture, first) = fixture_with_an_open_pr();
    std::fs::remove_file(fixture.state_dir().join("cut.pushed")).expect("lose the push record");
    commit_on_phase(&fixture, "one.txt", "bad\n", "fix(7.1): one");
    fixture.ctl("pre-push-exit", "1");
    assert_refused(&fixture.run("pr"), "pushing feature/phase-7.1-pr exited");
    std::fs::remove_file(fixture.ctl_dir().join("pre-push-exit")).expect("let pushes pass");
    std::fs::write(fixture.worktree().join("one.txt"), "good\n").expect("write fix");
    fixture.git_in(
        &fixture.worktree(),
        &["commit", "-qa", "--amend", "--no-edit"],
    );
    assert_succeeded(&fixture.run("pr"));
    let tip = remote_pr_tip(&fixture);
    assert_eq!(fixture.git(&["rev-parse", &format!("{tip}^")]), first);
    assert_eq!(fixture.git(&["show", &format!("{tip}:one.txt")]), "good");
}

/// Review round 2: a remote that cannot be read just before the push stops the run.
#[test]
fn pr_stops_when_the_remote_tip_cannot_be_read_before_the_push() {
    let (fixture, _) = fixture_with_an_open_pr();
    break_git(
        &fixture,
        &format!("ls-remote origin refs/heads/{PR_BRANCH}"),
    );
    let pushes = fixture.log_lines("push-count");
    let out = fixture.run("pr");
    assert_refused(&out, "cannot reach origin");
    assert_eq!(
        fixture.log_lines("push-count"),
        pushes,
        "{}",
        describe(&out)
    );
}

/// Review round 2: a caller's literal pathspec mode must not turn the replay into nothing.
#[test]
fn pr_replays_a_fix_under_literal_pathspecs() {
    let (fixture, first) = fixture_with_an_open_pr();
    commit_on_phase(&fixture, "one.txt", "one\n", "fix(7.1): one");
    let out = fixture
        .hermetic("bash", &fixture.repo())
        .env("GIT_LITERAL_PATHSPECS", "1")
        .args([SCRIPT, "pr", PHASE])
        .output()
        .expect("run close-phase.sh");
    assert_succeeded(&out);
    assert_eq!(
        fixture.git(&["diff", "--name-only", &first, PR_BRANCH]),
        "one.txt"
    );
}

/// Review of d175cf4: when git cannot answer the merge question, the replay stops.
#[test]
fn pr_stops_when_the_merge_check_itself_fails() {
    let (fixture, first) = fixture_with_an_open_pr();
    commit_on_phase(&fixture, "one.txt", "one\n", "fix(7.1): one");
    break_git(&fixture, "--merges");
    assert_fix_refused(&fixture, "fake git: broken", &first, &first);
}

/// The foreign-branch control under D-23 (#522): a PR branch made by hand before any
/// run is not one this script cut, so it is refused and the cutter never runs. (Before
/// D-23 this test asserted the opposite case: a re-run refusing the script's own cut.)
#[test]
fn pr_rerun_refuses_a_pr_branch_it_did_not_approve() {
    let fixture = Fixture::new("passed");
    fixture.git(&["branch", PR_BRANCH, "develop"]);
    let out = fixture.run("pr");
    assert_refused(&out, "exists that this script did not approve");
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    assert!(
        fixture.ctl_log("cutter.log").is_empty(),
        "the cutter must not run: {}",
        describe(&out)
    );
}

/// #522 (D-23): the 54.7 shape. A cut skips two out-of-scope commits made on the phase
/// branch; the re-run passes one `--include` for each, the cutter gets them after
/// `--phase`, and the script goes on over the PR branch its own first run cut.
#[test]
fn pr_rerun_with_include_completes_the_cut_it_stopped() {
    let fixture = Fixture::new("passed");
    let worktree = fixture.worktree();
    let mut lines = Vec::new();
    let mut shas = Vec::new();
    for (file, subject) in [
        ("one.txt", "fix(x): out of scope one"),
        ("two.txt", "fix(y): out of scope two"),
    ] {
        std::fs::write(worktree.join(file), format!("{subject}\n")).expect("write commit file");
        fixture.git_in(&worktree, &["add", file]);
        fixture.git_in(&worktree, &["commit", "-q", "-m", subject]);
        let sha = fixture.git_in(&worktree, &["rev-parse", "HEAD"]);
        lines.push(format!("  skipped {} {subject}", &sha[..7]));
        shas.push(sha);
    }
    fixture.ctl("cutter-out", &format!("{}\n", lines.join("\n")));
    let first = fixture.run("pr");
    for line in &lines {
        assert_refused(&first, line);
    }
    assert!(
        !fixture.state_dir().join("cut.ok").exists(),
        "a cut that skipped commits writes no cut.ok: {}",
        describe(&first)
    );

    let out = fixture.run_with("pr", &["--include", &shas[0], "--include", &shas[1]]);
    assert_succeeded(&out);
    let cutter_log = fixture.ctl_log("cutter.log");
    let runs: Vec<&str> = cutter_log.lines().collect();
    assert_eq!(runs.len(), 2, "the cutter ran again: {cutter_log:?}");
    let wanted = format!("--phase 7.1 --include {} --include {}", shas[0], shas[1]);
    assert!(
        runs[1].contains(&wanted),
        "expected {wanted:?} in the second cutter run: {cutter_log:?}"
    );
    assert!(
        fixture.state_dir().join("cut.ok").exists(),
        "{}",
        describe(&out)
    );
}

/// #522 (D-23), without `--include`: a re-run cuts again over the PR branch the first
/// run cut, and stops on the cutter's report, not on its own branch.
#[test]
fn pr_rerun_cuts_again_over_the_pr_branch_it_cut() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "  skipped abc1234 fix(x): y\n");
    assert_refused(&fixture.run("pr"), "skipped abc1234");
    let out = fixture.run("pr");
    assert!(
        !combined(&out).contains("did not approve"),
        "the script's own PR branch must be accepted: {}",
        describe(&out)
    );
    assert_eq!(
        fixture.log_lines("cutter.log"),
        2,
        "the cutter must run again: {}",
        describe(&out)
    );
    assert_refused(&out, "skipped abc1234 fix(x): y");
    assert_refused(&out, "close-phase.sh pr 7.1 --include <sha>");
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
}

/// Asserts a re-run after a cut that stopped on a skipped line is refused for the PR
/// branch and the cutter ran only the first time.
fn assert_rerun_refused_for_the_pr_branch(fixture: &Fixture, out: &Output) {
    assert_refused(out, "exists that this script did not approve");
    assert_eq!(
        fixture.log_lines("cutter.log"),
        1,
        "the cutter must not run again: {}",
        describe(out)
    );
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(out));
}

/// #522 control: the script's own cut, moved by hand afterwards, is no longer its own.
#[test]
fn pr_rerun_refuses_its_pr_branch_once_moved_by_hand() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "  skipped abc1234 fix(x): y\n");
    assert_refused(&fixture.run("pr"), "skipped abc1234");
    fixture.git(&["branch", "-f", PR_BRANCH, "develop"]);
    let out = fixture.run("pr");
    assert_rerun_refused_for_the_pr_branch(&fixture, &out);
}

/// #522 control: the script's own cut, once on origin, is refused; cutting over it would
/// need a force-push, which the script never does.
#[test]
fn pr_rerun_refuses_its_pr_branch_once_on_origin() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "  skipped abc1234 fix(x): y\n");
    assert_refused(&fixture.run("pr"), "skipped abc1234");
    fixture.git(&["push", "-q", "--no-verify", "origin", PR_BRANCH]);
    let out = fixture.run("pr");
    assert_rerun_refused_for_the_pr_branch(&fixture, &out);
}

/// #522 (T-54.8-06): only a 4 to 64 hex character value reaches the cutter as an
/// `--include`; anything else, and any other extra argument, is refused before the cut.
#[test]
fn pr_refuses_an_include_that_is_not_a_commit_id() {
    let fixture = Fixture::new("passed");
    for (extra, needle) in [
        (
            &["--include", "--force"][..],
            "'--force' is not a commit id",
        ),
        (&["--include"][..], "--include needs a commit id"),
        (&["--include", "abc;x"][..], "'abc;x' is not a commit id"),
        (&["--include=12"][..], "'12' is not a commit id"),
        (&["--bogus"][..], "usage: scripts/close-phase.sh pr <N>"),
    ] {
        let out = fixture.run_with("pr", extra);
        assert_refused(&out, needle);
        assert!(
            fixture.ctl_log("cutter.log").is_empty(),
            "{extra:?} must be refused before the cutter runs: {}",
            describe(&out)
        );
    }
}

#[test]
fn finish_refuses_extra_arguments() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    let out = fixture.run_with("finish", &["--include", "abc1234"]);
    assert_refused(
        &out,
        "usage: scripts/close-phase.sh pr <N> [--include <sha>]... | finish <N>",
    );
    assert!(
        fixture.ctl_log("gh.log").is_empty(),
        "finish must stop before it reads the PR: {}",
        describe(&out)
    );
}

#[test]
fn pr_stops_when_the_pr_head_differs_from_the_local_pr_branch() {
    let fixture = Fixture::new("passed");
    fixture.ctl("gh-pr-list", "7");
    fixture.ctl("gh-view-head", OTHER_HEAD);
    let out = fixture.run("pr");
    assert_refused(&out, "does not match local feature/phase-7.1-pr tip");
    assert!(!fixture.ctl_log("gh.log").contains("pr checks"));
}

#[test]
fn pr_fails_when_no_required_checks_are_reported() {
    let fixture = Fixture::new("passed");
    fixture.ctl("gh-checks", "");
    assert_refused(&fixture.run("pr"), "no required checks");
}

#[test]
fn pr_fails_when_a_required_check_is_failing() {
    let fixture = Fixture::new("passed");
    fixture.ctl("gh-checks", "ci\tfail");
    assert_refused(&fixture.run("pr"), "required checks not passing");
}

/// Asserts the `pr` run was refused for `needle` and pushed nothing.
fn assert_refused_before_push(fixture: &Fixture, out: &Output, needle: &str) {
    assert_refused(out, needle);
    assert_refused(out, "record-external-review");
    assert!(
        fixture.ctl_log("push-count").is_empty(),
        "nothing may be pushed: {}",
        describe(out)
    );
    assert!(!fixture.ctl_log("gh.log").contains("pr create"));
}

#[test]
fn pr_refuses_before_push_when_the_review_note_exists_only_locally() {
    let fixture = Fixture::new("passed");
    fixture.git(&[
        "push",
        "-q",
        "--no-verify",
        "origin",
        ":refs/notes/external-review",
    ]);
    let out = fixture.run("pr");
    assert_refused_before_push(&fixture, &out, "origin has no refs/notes/external-review");
}

#[test]
fn pr_refuses_before_push_when_the_only_note_is_outside_the_pr_range() {
    let fixture = Fixture::new("passed");
    fixture.git(&["notes", "--ref=external-review", "remove", PHASE_BRANCH]);
    fixture.git(&[
        "notes",
        "--ref=external-review",
        "add",
        "-m",
        "lanes: codex",
        "develop",
    ]);
    fixture.git(&[
        "push",
        "-q",
        "--no-verify",
        "--force",
        "origin",
        "refs/notes/external-review",
    ]);
    let out = fixture.run("pr");
    assert_refused_before_push(&fixture, &out, "carries an external-review note on origin");
}

#[test]
fn pr_carries_the_review_note_to_a_code_identical_replay_and_pushes() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-replay", "");
    let reviewed = fixture.git(&["rev-parse", PHASE_BRANCH]);
    let out = fixture.run("pr");
    assert_succeeded(&out);
    let tip = fixture.git(&["rev-parse", PR_BRANCH]);
    assert_ne!(tip, reviewed, "the fake cutter must replay under a new id");
    fixture.git(&[
        "fetch",
        "-q",
        "origin",
        "+refs/notes/external-review:refs/notes/check-origin",
    ]);
    let note = fixture.git(&["notes", "--ref=check-origin", "show", &tip]);
    assert!(
        note.contains(&format!("carried-from: {reviewed}")) && note.contains("lanes: codex"),
        "origin's note on the replay {tip}: {note:?}; {}",
        describe(&out)
    );
    assert!(
        !fixture.ctl_log("push-count").is_empty(),
        "{}",
        describe(&out)
    );
}

#[test]
fn pr_refuses_before_push_when_the_replay_of_the_reviewed_commit_differs() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-replay", "");
    fixture.ctl("cutter-replay-tree", "feature/phase-7.1^^{tree}");
    let out = fixture.run("pr");
    assert_refused_before_push(&fixture, &out, "carries an external-review note on origin");
}

#[test]
fn pr_refuses_before_the_cut_when_the_phase_has_no_committed_learnings() {
    let fixture = Fixture::new("passed");
    fixture.git_in(&fixture.worktree(), &["rm", "-q", LEARNINGS]);
    fixture.git_in(
        &fixture.worktree(),
        &["commit", "-q", "-m", "docs(7.1): drop learnings"],
    );
    let out = fixture.run("pr");
    assert_refused(&out, "7.1-LEARNINGS.md");
    assert!(
        fixture.ctl_log("cutter.log").is_empty(),
        "the cutter must not run: {}",
        describe(&out)
    );
}

#[test]
fn pr_pushes_when_a_pr_commit_carries_a_review_note_on_origin() {
    let fixture = Fixture::new("passed");
    let out = fixture.run("pr");
    assert_succeeded(&out);
    let tip = fixture.git(&["rev-parse", PR_BRANCH]);
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains(&format!("External review: recorded on origin for {tip}")),
        "{}",
        describe(&out)
    );
    assert!(
        !fixture.ctl_log("push-count").is_empty(),
        "{}",
        describe(&out)
    );
}

/// Makes develop's rules require the org workflow `merge-guard`, whose check reports `bucket`.
fn require_merge_guard(fixture: &Fixture, bucket: &str) {
    fixture.ctl(
        "gh-rules",
        "1\t.github/workflows/merge-guard.yml\trefs/heads/main",
    );
    fixture.ctl("gh-repo", "org/merge-guard");
    fixture.ctl("gh-workflow-content", "bmFtZTogbWVyZ2UtZ3VhcmQK");
    fixture.ctl("gh-workflow-checks", bucket);
}

#[test]
fn pr_fails_when_a_ruleset_workflow_check_is_failing() {
    let fixture = Fixture::new("passed");
    require_merge_guard(&fixture, "fail");
    let out = fixture.run("pr");
    assert_refused(&out, "ruleset workflow 'merge-guard' is not passing");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("gh pr merge"));
}

#[test]
fn pr_fails_when_a_ruleset_workflow_never_reports_a_check() {
    let fixture = Fixture::new("passed");
    require_merge_guard(&fixture, "");
    let out = fixture.run("pr");
    assert_refused(&out, "ruleset workflow 'merge-guard' reported no check");
}

#[test]
fn pr_reports_a_passing_ruleset_workflow_before_the_merge_command() {
    let fixture = Fixture::new("passed");
    require_merge_guard(&fixture, "pass");
    let out = fixture.run("pr");
    assert_succeeded(&out);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Ruleset workflow 'merge-guard' passed"),
        "{}",
        describe(&out)
    );
    assert!(stdout.contains("gh pr merge 7"), "{}", describe(&out));
}

#[test]
fn pr_prints_the_merge_command_for_the_head_without_running_it() {
    let fixture = Fixture::new("passed");
    let out = fixture.run("pr");
    assert_succeeded(&out);
    let tip = fixture.git(&["rev-parse", PR_BRANCH]);
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains(&format!("gh pr merge 7 --merge --match-head-commit {tip}")),
        "{}",
        describe(&out)
    );
    let gh_log = fixture.ctl_log("gh.log");
    assert!(gh_log.contains("pr create"), "gh log {gh_log:?}");
    assert!(gh_log.contains("pr checks"), "gh log {gh_log:?}");
    assert!(!gh_log.contains("pr merge"), "gh log {gh_log:?}");
    let devflow_log = fixture.ctl_log("devflow.log");
    assert!(!devflow_log.contains("discard"), "{devflow_log:?}");
    assert!(!devflow_log.contains("cleanup"), "{devflow_log:?}");
}

#[test]
fn finish_refuses_a_pr_that_is_not_merged() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    fixture.ctl("gh-view-state", "OPEN");
    assert_refused(&fixture.run("finish"), "PR #7 is OPEN, expected MERGED");
}

#[test]
fn finish_refuses_a_pr_merged_at_a_different_head() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, OTHER_HEAD);
    assert_refused(&fixture.run("finish"), "merged at head bbbb");
}

#[test]
fn finish_stops_on_a_merge_conflict_and_leaves_head_alone() {
    let fixture = Fixture::new("passed");
    let worktree = fixture.worktree();
    std::fs::write(worktree.join("f.txt"), "phase\n").expect("write phase f.txt");
    fixture.git_in(
        &worktree,
        &["commit", "-q", "-am", "feat(7.1-02): change f"],
    );
    fixture.write("f.txt", "workspace\n");
    fixture.git(&["commit", "-q", "-am", "chore: change f"]);
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    let head = fixture.git(&["rev-parse", "HEAD"]);
    let out = fixture.run("finish");
    assert_refused(&out, "conflicts in");
    assert!(combined(&out).contains("f.txt"), "{}", describe(&out));
    assert_eq!(
        fixture.git(&["rev-parse", "HEAD"]),
        head,
        "HEAD must not move"
    );
}

#[test]
fn finish_fails_when_the_installed_devflow_names_another_commit() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    let out = fixture.run("finish");
    assert_refused(&out, "installed devflow reports");
    assert!(combined(&out).contains(STALE_VERSION), "{}", describe(&out));
    assert_eq!(
        fixture.log_lines("cargo.log"),
        1,
        "the install must have run"
    );
}

#[test]
fn finish_passes_when_the_installed_devflow_already_names_head() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    fixture.ctl("devflow-version", "@head-clean");
    let out = fixture.run("finish");
    assert_succeeded(&out);
    assert!(
        combined(&out).contains("Install: skipped"),
        "{}",
        describe(&out)
    );
    assert_eq!(fixture.log_lines("cargo.log"), 0);
}

#[test]
fn finish_points_to_the_phase_close_skill_instead_of_listing_its_steps() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    fixture.ctl("devflow-version", "@head-clean");
    let out = fixture.run("finish");
    assert_succeeded(&out);
    let text = combined(&out);
    assert!(text.contains("phase-close skill"), "{}", describe(&out));
    assert!(text.contains("  devflow cleanup "), "{}", describe(&out));
    // #643: discard drops a finished run's Jev results from the recalibration check.
    assert!(!text.contains("devflow discard"), "{}", describe(&out));
    assert!(
        !text.contains("/gsd-extract-learnings"),
        "{}",
        describe(&out)
    );
}

#[test]
fn finish_twice_merges_pushes_and_installs_only_once() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    fixture.cargo_updates_version();
    let before = fixture.git(&["rev-parse", "HEAD"]);
    assert_succeeded(&fixture.run("finish"));
    let merged = fixture.git(&["rev-parse", "HEAD"]);
    assert_ne!(merged, before, "the first run must merge the phase back");
    assert_eq!(fixture.log_lines("push-count"), 1);
    assert_eq!(fixture.log_lines("cargo.log"), 1);

    let second = fixture.run("finish");
    assert_succeeded(&second);
    assert_eq!(
        fixture.git(&["rev-parse", "HEAD"]),
        merged,
        "no second merge"
    );
    assert!(
        combined(&second).contains("Merge back: skipped"),
        "{}",
        describe(&second)
    );
    assert_eq!(fixture.log_lines("push-count"), 1, "no second push");
    assert_eq!(fixture.log_lines("cargo.log"), 1, "no second install");
}

#[test]
fn finish_dies_naming_a_failed_push_before_install() {
    let fixture = Fixture::new("passed");
    fixture.record_merged_pr(PRIOR_HEAD, PRIOR_HEAD);
    fixture.cargo_updates_version();
    fixture.ctl("pre-push-exit", "1");
    let out = fixture.run("finish");
    assert_refused(&out, "pushing workspace/x exited 1");
    assert_eq!(
        fixture.log_lines("cargo.log"),
        0,
        "no install after a failed push: {}",
        describe(&out)
    );
}

#[test]
fn pr_stops_before_push_when_the_cut_log_cannot_be_written() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "Cut: done\n");
    let cut_log = fixture.cut_log_path();
    std::os::unix::fs::symlink("/dev/full", &cut_log).expect("link cut.log to /dev/full");
    let out = fixture.run_within("pr", LOST_LOG_RUN_LIMIT);
    assert_refused(&out, "could not write");
    assert!(
        combined(&out).contains(&cut_log.display().to_string()),
        "the error names the cut log: {}",
        describe(&out)
    );
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
}

#[test]
fn pr_stops_before_push_when_the_cut_log_cannot_be_created() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "Cut: done\n");
    let cut_log = fixture.cut_log_path();
    std::fs::create_dir(&cut_log).expect("make cut.log a directory");
    let out = fixture.run_within("pr", LOST_LOG_RUN_LIMIT);
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    assert_refused(&out, "could not write");
    assert!(
        combined(&out).contains(&cut_log.display().to_string()),
        "the error names the cut log: {}",
        describe(&out)
    );
}

#[test]
fn pr_stops_when_the_cutter_exits_non_zero() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "Cut: failed\n");
    fixture.ctl("cutter-exit", "3");
    let out = fixture.run("pr");
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    assert_refused(&out, "the cut exited 3");
}

#[test]
fn pr_proceeds_when_a_silent_cutter_exits_zero() {
    let fixture = Fixture::new("passed");
    let out = fixture.run("pr");
    assert_eq!(
        fixture.log_lines("push-count"),
        1,
        "the push after the cut ran: {}",
        describe(&out)
    );
    let cut_log = std::fs::metadata(fixture.state_dir().join("cut.log")).expect("cut.log exists");
    assert_eq!(cut_log.len(), 0, "a silent step leaves an empty log");
}

#[test]
fn pr_stops_when_a_silent_cutter_exits_three() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-exit", "3");
    let out = fixture.run("pr");
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    assert_refused(&out, "the cut exited 3");
}

#[test]
fn pr_stops_when_the_cut_log_cannot_be_read_back() {
    // The cutter swaps cut.log for a directory once it has written: the directory stands
    // in for any log the script cannot read back after the cut exited 0.
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "Cut: done\n");
    let cut_log = fixture.cut_log_path();
    fixture.ctl("cutter-log-to-dir", &cut_log.display().to_string());
    let out = fixture.run("pr");
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    assert_refused(&out, "could not read");
    assert!(
        combined(&out).contains(&cut_log.display().to_string()),
        "the error names the cut log: {}",
        describe(&out)
    );
}

/// #486 item 5 (D-19): the cutter made the PR branch, then its log could not be read
/// back. The refusal names a step, and following it (the log's cause gone, the log path
/// made a writable file again, then the named re-run) completes `pr`.
#[test]
fn pr_after_an_unreadable_cut_log_names_a_step_that_works() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "Cut: done\n");
    let cut_log = fixture.cut_log_path();
    fixture.ctl("cutter-log-to-dir", &cut_log.display().to_string());
    let out = fixture.run("pr");
    let step = format!(
        "make {} a file this script can write and read (remove it if it is not one), then re-run scripts/close-phase.sh pr 7.1",
        cut_log.display()
    );
    assert_refused(&out, &step);
    assert!(
        !fixture.git(&["branch", "--list", PR_BRANCH]).is_empty(),
        "the cutter made the PR branch before the log was lost: {}",
        describe(&out)
    );
    std::fs::remove_file(fixture.ctl_dir().join("cutter-log-to-dir"))
        .expect("the log's cause goes away");
    std::fs::remove_dir(&cut_log).expect("remove the log path, as the step says");
    let out = fixture.run("pr");
    assert_succeeded(&out);
    assert_eq!(
        fixture.log_lines("cutter.log"),
        2,
        "the re-run cut again over the script's own PR branch: {}",
        describe(&out)
    );
    assert_eq!(fixture.log_lines("push-count"), 1, "{}", describe(&out));
}

/// #486 item 5 (D-19): when the cutter ran and exited 0 but its log could not be
/// written, the refusal names the log write and the cutter's own status, not `the cut
/// exited 1`; the named re-run then completes `pr` over the PR branch the cutter made.
#[test]
fn pr_reports_a_cut_log_write_failure_as_such() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-out", "Cut: done\n");
    let cut_log = fixture.cut_log_path();
    std::os::unix::fs::symlink("/dev/full", &cut_log).expect("link cut.log to /dev/full");
    let out = fixture.run_within("pr", LOST_LOG_RUN_LIMIT);
    assert_refused(
        &out,
        &format!(
            "could not write the cut log {} (the cutter exited 0)",
            cut_log.display()
        ),
    );
    assert!(
        !combined(&out).contains("the cut exited"),
        "a log-write failure must not read as the cut's exit status: {}",
        describe(&out)
    );
    assert_refused(&out, "then re-run scripts/close-phase.sh pr 7.1");
    assert_eq!(fixture.log_lines("push-count"), 0, "{}", describe(&out));
    std::fs::remove_file(&cut_log).expect("remove the log path, as the step says");
    let out = fixture.run("pr");
    assert_succeeded(&out);
    assert_eq!(fixture.log_lines("push-count"), 1, "{}", describe(&out));
}

/// #486 item 5 (D-19): a cutter that exits non-zero after making the PR branch leaves
/// no cut.made, so a plain re-run would refuse the branch; the refusal names deleting
/// it first, and following that completes `pr`.
#[test]
fn pr_after_a_failed_cut_names_a_step_that_works() {
    let fixture = Fixture::new("passed");
    fixture.ctl("cutter-exit", "3");
    let out = fixture.run("pr");
    assert_refused(&out, "the cut exited 3");
    assert_refused(
        &out,
        "(git branch -D feature/phase-7.1-pr), then re-run scripts/close-phase.sh pr 7.1",
    );
    std::fs::remove_file(fixture.ctl_dir().join("cutter-exit")).expect("the cut's cause goes away");
    fixture.git(&["branch", "-D", PR_BRANCH]);
    let out = fixture.run("pr");
    assert_succeeded(&out);
    assert_eq!(fixture.log_lines("push-count"), 1, "{}", describe(&out));
}
