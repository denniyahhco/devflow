//! Effect tests of `cleanup`'s rule (52.1 D-09.5 as amended, D-16) and of the refusals
//! that keep an unmerged branch (52.1 D-10, D-23): each test checks what is on disk
//! after the verb, not only what it printed.
//!
//! Every devflow child is built by [`common::hermetic_devflow`], so `systemctl` is the
//! fake in [`common::HermeticHome::service_bin`]: it answers, and reads every unit
//! inactive unless a test puts a marker file there.

mod common;

use devflow_core::liveness;
use devflow_core::phase_id::PhaseId;
use devflow_core::state::State;
use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// The stop reason a finished run records (D-35), as the CLI writes it.
const FINISHED_REASON: &str = "finished: Validate passed; the worktree and branch are kept";

/// The stop reason a `--until plan` halt records.
const UNTIL_PLAN_REASON: &str = "stopped after plan completed (--until plan)";

/// How long a waiting cleanup is watched before the test lets its unit go: long
/// enough for several of its unit reads.
const WAIT_OBSERVED: Duration = Duration::from_millis(1500);

/// How long a cleanup that has stopped waiting may take to exit.
const EXITS_WITHIN: Duration = Duration::from_secs(30);

/// A base branch that is not the project's `develop`.
const OTHER_BASE: &str = "workspace/example";

/// The untracked file a dirty fixture leaves in its worktree.
const SENTINEL: &str = "sentinel.txt";

/// Run git in `dir`, asserting it succeeds; its stdout, trimmed.
fn git(dir: &Path, args: &[&str]) -> String {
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

/// A repository on `develop` with one commit, and a `main` branch at it.
fn init_repo(root: &Path) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["checkout", "-q", "-b", "develop"]);
    fs::write(root.join("README.md"), "base\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "base"]);
    git(root, &["branch", "main"]);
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

/// Run `command` with its stdout the write end of a pipe whose read end is already
/// dropped, so every write fails with EPIPE (#495, D-14); its stderr is piped.
fn output_with_a_closed_stdout(mut command: Command) -> Output {
    let (reader, writer) = std::io::pipe().expect("open a pipe");
    drop(reader);
    command
        .stdout(writer)
        .stderr(Stdio::piped())
        .output()
        .expect("run devflow with a closed stdout")
}

/// Asserts `out`, a run with a closed stdout, ended quietly: no signal and no
/// `panicked` in its stderr.
fn assert_ended_quietly(out: &Output) {
    assert_eq!(
        out.status.signal(),
        None,
        "died by a signal:\n{}",
        text(out)
    );
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains("panicked"),
        "panicked:\n{}",
        text(out)
    );
}

/// A repository, one phase in it, and the scratch home its devflow children use.
struct Case {
    root: PathBuf,
    phase: PhaseId,
    _repo: tempfile::TempDir,
    /// Declared last so it drops after the rest of the case.
    home: common::HermeticHome,
}

impl Case {
    /// An initialised repository for `phase` with nothing of the phase in it.
    fn new(phase: PhaseId) -> Self {
        let repo = tempfile::tempdir().unwrap();
        // The binary canonicalizes the project root, so the case must too.
        let root = repo.path().canonicalize().unwrap();
        init_repo(&root);
        Self {
            root,
            phase,
            _repo: repo,
            home: common::HermeticHome::new(),
        }
    }

    /// A finished run whose branch has one commit not merged into `develop`, its
    /// clean worktree, a prepared state, and both lock files.
    fn finished_unmerged(phase: PhaseId) -> Self {
        let case = Self::new(phase);
        case.add_worktree("develop");
        case.commit_on_branch();
        case.save_state(finish);
        case.create_lock_files();
        case
    }

    /// [`Self::finished_unmerged`] with the branch merged into `develop`: merged,
    /// clean and finished, so cleanup removes it.
    fn finished_merged(phase: PhaseId) -> Self {
        let case = Self::finished_unmerged(phase);
        case.merge_into_develop();
        case
    }

    /// The phase's derived branch.
    fn branch(&self) -> String {
        format!("feature/phase-{}", self.phase.padded())
    }

    /// The phase's derived worktree.
    fn worktree(&self) -> PathBuf {
        devflow_core::worktree::phase_path(&self.root, self.phase)
    }

    /// The phase's run state file.
    fn state_file(&self) -> PathBuf {
        devflow_core::workflow::state_path(&self.root, self.phase)
    }

    /// Fork the phase branch from `from` and check it out in the phase worktree.
    fn add_worktree(&self, from: &str) {
        let branch = self.branch();
        git(&self.root, &["branch", &branch, from]);
        devflow_core::worktree::add(&self.root, &self.worktree(), &branch, &branch, false).unwrap();
    }

    /// Commit one file on the phase branch, in its worktree.
    fn commit_on_branch(&self) {
        let worktree = self.worktree();
        fs::write(worktree.join("work.txt"), "the run's work\n").unwrap();
        git(&worktree, &["add", "work.txt"]);
        git(&worktree, &["commit", "-q", "-m", "work"]);
    }

    /// Save a prepared state for the phase, recording its worktree when one exists,
    /// shaped by `shape`.
    fn save_state(&self, shape: impl FnOnce(&mut State)) {
        let mut state = State::new(
            self.phase,
            devflow_core::state::AgentKind::Claude,
            devflow_core::mode::Mode::Auto,
            self.root.clone(),
        );
        state.verification_baseline_captured = true;
        state.worktree_path = self.worktree().is_dir().then(|| self.worktree());
        shape(&mut state);
        devflow_core::workflow::save_state(&state).unwrap();
    }

    /// Leave an untracked file in the worktree.
    fn write_sentinel(&self) -> PathBuf {
        let sentinel = self.worktree().join(SENTINEL);
        fs::write(&sentinel, "uncommitted\n").unwrap();
        sentinel
    }

    /// Merge the phase branch into `develop` in the primary checkout.
    fn merge_into_develop(&self) {
        git(
            &self.root,
            &["merge", "-q", "--no-ff", "-m", "merge", &self.branch()],
        );
    }

    /// The phase's holder and runner lock files, as a run leaves them.
    fn lock_files(&self) -> [PathBuf; 2] {
        [
            liveness::phase_holder_path(&self.root, self.phase),
            liveness::runner_lock_path(&self.root, self.phase),
        ]
    }

    /// Create both lock files, held by nobody.
    fn create_lock_files(&self) {
        drop(liveness::claim_phase_holder(&self.root, self.phase).expect("claim the holder"));
        drop(liveness::claim_runner_lock(&self.root, self.phase).expect("claim the runner lock"));
        assert!(self.lock_files_remain(), "premise: both lock files exist");
    }

    /// Whether both lock files are still on disk.
    fn lock_files_remain(&self) -> bool {
        self.lock_files().iter().all(|lock| lock.is_file())
    }

    /// The tip of `branch`, `None` when it does not exist.
    fn tip_of(&self, branch: &str) -> Option<String> {
        let out = devflow_core::test_support::git_command(&self.root)
            .args([
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ])
            .output()
            .expect("spawn git rev-parse");
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// The tip of the phase branch, which must exist.
    fn tip(&self) -> String {
        self.tip_of(&self.branch())
            .expect("the phase branch exists")
    }

    /// Whether the worktree and the state file are both still on disk.
    fn worktree_and_state_remain(&self) -> bool {
        self.worktree().is_dir() && self.state_file().is_file()
    }

    /// A hermetic `devflow ARGS ROOT` child running in the repository.
    fn devflow(&self, args: &[&str]) -> Command {
        let mut command = common::hermetic_devflow(&self.home);
        command.args(args).arg(&self.root).current_dir(&self.root);
        command
    }

    /// `devflow cleanup` on the repository.
    fn cleanup(&self) -> Output {
        self.devflow(&["cleanup"])
            .output()
            .expect("run devflow cleanup")
    }

    /// A `devflow discard --phase N` child, plus `extra`, on the repository.
    fn discard_command(&self, extra: &[&str]) -> Command {
        let phase = self.phase.to_string();
        let mut args = vec!["discard", "--phase", phase.as_str()];
        args.extend_from_slice(extra);
        self.devflow(&args)
    }

    /// `devflow discard --phase N` plus `extra` on the repository.
    fn discard(&self, extra: &[&str]) -> Output {
        self.discard_command(extra)
            .output()
            .expect("run devflow discard")
    }

    /// [`Self::discard`] with a closed stdout (#495).
    fn discard_with_a_closed_stdout(&self, extra: &[&str]) -> Output {
        output_with_a_closed_stdout(self.discard_command(extra))
    }

    /// `devflow cleanup` with no locatable user bus: both bus variables removed.
    fn cleanup_without_a_bus(&self) -> Output {
        self.devflow(&["cleanup"])
            .env_remove("XDG_RUNTIME_DIR")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .output()
            .expect("run devflow cleanup")
    }

    /// The phase's unit name as the binary derives it (`service::unit_name`).
    fn unit(&self) -> String {
        format!(
            "devflow-{:016x}-{}.service",
            devflow_core::registry::path_digest(&self.root),
            self.phase.padded()
        )
    }
}

/// Shape a state as a finished run (D-35).
fn finish(state: &mut State) {
    state.stopped = true;
    state.finished = true;
    state.stop_reason = Some(FINISHED_REASON.to_string());
}

/// A spawned devflow child, killed and reaped on drop.
struct ChildGuard(Option<std::process::Child>);

impl ChildGuard {
    fn child(&mut self) -> &mut std::process::Child {
        self.0.as_mut().expect("the child is still owned")
    }

    /// Wait for the child to exit within `within`, returning its output.
    fn output_within(mut self, within: Duration) -> Output {
        let deadline = Instant::now() + within;
        while self.child().try_wait().expect("poll the child").is_none() {
            assert!(
                Instant::now() < deadline,
                "the child did not exit within {within:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        self.0
            .take()
            .unwrap()
            .wait_with_output()
            .expect("collect the child's output")
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// D-16: a finished run on an unmerged branch keeps its worktree, an untracked file in
/// it, its state and its branch's exact tip, and cleanup names `devflow cleanup` again (#643).
#[test]
fn cleanup_keeps_a_finished_unmerged_run_with_its_exact_branch_tip() {
    let case = Case::finished_unmerged(PhaseId::new(81));
    let sentinel = case.write_sentinel();
    let tip = case.tip();
    let state_before = fs::read(case.state_file()).unwrap();

    let out = case.cleanup();
    assert!(
        case.worktree().is_dir(),
        "worktree removed while unmerged:\n{}",
        text(&out)
    );
    assert!(
        sentinel.is_file(),
        "the untracked file is gone:\n{}",
        text(&out)
    );
    assert_eq!(
        fs::read(case.state_file()).ok(),
        Some(state_before),
        "the state changed:\n{}",
        text(&out)
    );
    assert_eq!(case.tip(), tip, "branch tip moved:\n{}", text(&out));
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("run `devflow cleanup` again")
            && !String::from_utf8_lossy(&out.stdout).contains("discard"),
        "the keep line names `devflow cleanup` again and never `discard` (#643):\n{}",
        text(&out)
    );
    assert!(
        out.status.success(),
        "a kept run is not a failure:\n{}",
        text(&out)
    );
}

/// D-16 control: the same run, once its untracked file is gone and its branch merged
/// into the base, is removed with its state; the lock files are never removed.
#[test]
fn cleanup_removes_a_finished_run_after_its_branch_is_merged() {
    let case = Case::finished_unmerged(PhaseId::new(82));
    let sentinel = case.write_sentinel();
    fs::remove_file(&sentinel).unwrap();
    case.merge_into_develop();

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert!(
        !case.worktree().exists() && !case.state_file().exists(),
        "merged run kept:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of(&case.branch()),
        None,
        "the merged branch is deleted:\n{}",
        text(&out)
    );
    assert!(
        case.lock_files_remain(),
        "a lock file was removed:\n{}",
        text(&out)
    );
}

/// #495 (D-14, REVIEWS finding 3): cleanup prints while it removes, and a closed stdout
/// must not stop it part-way. With stdout closed it removes the merged run's worktree,
/// state and branch and keeps the lock files, as
/// `cleanup_removes_a_finished_run_after_its_branch_is_merged` does with stdout open.
#[test]
fn cleanup_with_a_closed_stdout_removes_the_merged_run_whole() {
    let case = Case::finished_unmerged(PhaseId::new(72));
    let sentinel = case.write_sentinel();
    fs::remove_file(&sentinel).unwrap();
    case.merge_into_develop();

    let out = output_with_a_closed_stdout(case.devflow(&["cleanup"]));
    assert!(
        !case.worktree().exists() && !case.state_file().exists(),
        "cleanup with a closed stdout kept part of the run (worktree {}, state {}):\n{}",
        case.worktree().exists(),
        case.state_file().exists(),
        text(&out)
    );
    assert_eq!(
        case.tip_of(&case.branch()),
        None,
        "cleanup with a closed stdout kept the merged branch:\n{}",
        text(&out)
    );
    assert_ended_quietly(&out);
    assert_eq!(
        out.status.code(),
        Some(0),
        "cleanup with a closed stdout did not exit 0:\n{}",
        text(&out)
    );
    assert!(
        case.lock_files_remain(),
        "a lock file was removed:\n{}",
        text(&out)
    );
}

/// D-09.5's clean rule: a merged, finished run whose worktree holds an untracked file
/// is kept, naming the uncommitted change and `devflow cleanup` again (#643).
#[test]
fn cleanup_keeps_a_merged_run_whose_worktree_is_dirty() {
    let case = Case::finished_unmerged(PhaseId::new(83));
    let sentinel = case.write_sentinel();
    case.merge_into_develop();
    let tip = case.tip();
    let state_before = fs::read(case.state_file()).unwrap();

    let out = case.cleanup();
    assert!(
        case.worktree().is_dir() && sentinel.is_file(),
        "dirty worktree removed:\n{}",
        text(&out)
    );
    assert_eq!(
        fs::read(case.state_file()).ok(),
        Some(state_before),
        "the state changed:\n{}",
        text(&out)
    );
    assert_eq!(case.tip(), tip, "branch tip moved:\n{}", text(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("1 uncommitted change")
            && stdout.contains("run `devflow cleanup` again")
            && !stdout.contains("discard"),
        "the keep line names the uncommitted change and `devflow cleanup` again (#643):\n{}",
        text(&out)
    );
}

/// D-07, plan check W-3: with no locatable user bus and a manager that does not
/// answer, cleanup keeps the phase, prints the cause with systemctl's stderr and exits
/// non-zero.
#[test]
fn cleanup_keeps_a_phase_when_the_user_bus_cannot_be_located() {
    let case = Case::finished_merged(PhaseId::new(84));
    fs::write(case.home.service_bin().join("version.fail"), "").unwrap();

    let out = case.cleanup_without_a_bus();
    assert!(
        case.worktree_and_state_remain(),
        "phase removed while the user bus could not be located:\n{}",
        text(&out)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("XDG_RUNTIME_DIR") && stderr.contains("DBUS_SESSION_BUS_ADDRESS"),
        "bus variables not named:\n{}",
        text(&out)
    );
    assert!(
        stderr.contains("No medium found"),
        "systemctl stderr missing from the cleanup output:\n{}",
        text(&out)
    );
    assert!(
        !out.status.success(),
        "cleanup exited 0 with an unreachable manager:\n{}",
        text(&out)
    );
}

/// Control for the test above: the same fixture and environment with a manager that
/// answers, so the keep above comes from the unreachable manager.
#[test]
fn cleanup_removes_the_same_phase_when_the_user_manager_answers() {
    let case = Case::finished_merged(PhaseId::new(85));

    let out = case.cleanup_without_a_bus();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert!(
        !case.worktree().exists() && !case.state_file().exists(),
        "merged run kept while the manager answered:\n{}",
        text(&out)
    );
    assert!(
        case.lock_files_remain(),
        "a lock file was removed:\n{}",
        text(&out)
    );
}

/// Review r3 codex-8 = agy-4: a dead start's reservation (a state no start prepared)
/// with no worktree is removed; the lock files stay.
#[test]
fn cleanup_removes_a_dead_starts_state_that_has_no_worktree() {
    let case = Case::new(PhaseId::new(86));
    case.save_state(|state| state.verification_baseline_captured = false);
    case.create_lock_files();

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert_eq!(
        line_naming(&out, &case.state_file()),
        format!(
            "removed run state {} for phase 86: the start that reserved it never prepared its run, and it has no worktree",
            case.state_file().display()
        )
    );
    assert!(
        !case.state_file().exists(),
        "state-only dead start kept:\n{}",
        text(&out)
    );
    assert!(
        case.lock_files_remain(),
        "a lock file was removed:\n{}",
        text(&out)
    );
}

/// A dead reservation can outlive worktree setup without recording the worktree.
#[test]
fn cleanup_names_the_kept_worktree_when_it_clears_a_dead_reservation() {
    let case = Case::new(PhaseId::new(99));
    case.add_worktree("develop");
    case.save_state(|state| {
        state.verification_baseline_captured = false;
        state.worktree_path = None;
    });

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert_eq!(
        line_naming(&out, &case.state_file()),
        format!(
            "removed run state {} for phase 99: the start that reserved it never prepared its run; its worktree {} is kept (no run record names it)",
            case.state_file().display(),
            case.worktree().display()
        ),
        "{}",
        text(&out)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.contains("has no worktree") && !stdout.contains("with no worktree"));
    assert!(!case.state_file().exists());
    assert!(case.worktree().is_dir());
    assert!(case.tip_of(&case.branch()).is_some());
    let worktree_line = line_naming(&out, &case.worktree());
    assert!(
        worktree_line.contains("no DevFlow run record names it")
            && worktree_line.contains("devflow discard --phase 99"),
        "{worktree_line}"
    );
}

/// A state that does not load can have a derived worktree that cleanup keeps.
#[test]
fn cleanup_names_the_kept_worktree_of_a_state_that_does_not_load() {
    let case = Case::new(PhaseId::new(100));
    case.add_worktree("develop");
    case.save_state(|_| {});
    fs::write(case.state_file(), "not json").unwrap();

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    let keep_line = line_naming(&out, &case.state_file());
    assert!(
        keep_line.starts_with(&format!(
            "keeping run state {} for phase 100: its run state does not load",
            case.state_file().display()
        )),
        "{keep_line}"
    );
    assert!(!keep_line.contains("with no worktree"), "{keep_line}");
    assert!(
        keep_line.contains(&format!(
            "; its worktree {} is kept (no run record names it); run `devflow discard --phase 100` to remove the run's state and the branch",
            case.worktree().display()
        )),
        "{keep_line}"
    );
    assert!(case.worktree_and_state_remain());
}

/// A state that does not load is kept even when its derived worktree is absent.
#[test]
fn cleanup_says_an_unloadable_state_has_no_worktree_when_none_is_on_disk() {
    let case = Case::new(PhaseId::new(101));
    case.save_state(|_| {});
    fs::write(case.state_file(), "not json").unwrap();

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    let keep_line = line_naming(&out, &case.state_file());
    assert!(
        keep_line.contains(", with no worktree; run `devflow discard --phase 101`"),
        "{keep_line}"
    );
    assert!(!keep_line.contains("is kept (no run record names it)"));
    assert!(case.state_file().is_file());
}

/// The derived path can contain a plain directory with no registered worktree.
#[test]
fn cleanup_does_not_call_a_plain_directory_a_worktree() {
    let case = Case::new(PhaseId::new(102));
    case.save_state(|_| {});
    fs::write(case.state_file(), "not json").unwrap();
    fs::create_dir_all(case.worktree()).unwrap();

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    let keep_line = line_naming(&out, &case.state_file());
    assert!(
        keep_line.contains(", with no worktree; run `devflow discard --phase 102`"),
        "{keep_line}"
    );
    assert!(!keep_line.contains("is kept (no run record names it)"));
    assert!(
        !String::from_utf8_lossy(&out.stdout)
            .lines()
            .any(|line| line.starts_with("keeping worktree")),
        "{}",
        text(&out)
    );
    assert!(case.worktree_and_state_remain());
}

/// The same reservation as phase 86 while its runner lock is held is
/// kept, naming `devflow stop --phase`.
#[test]
fn cleanup_keeps_a_state_only_phase_while_its_runner_lock_is_held() {
    let case = Case::new(PhaseId::new(87));
    case.save_state(|state| state.verification_baseline_captured = false);
    let hold = liveness::claim_runner_lock(&case.root, case.phase).expect("hold the runner lock");

    let out = case.cleanup();
    assert!(
        case.state_file().is_file(),
        "state-only phase removed under a held runner lock:\n{}",
        text(&out)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("devflow stop --phase 87"),
        "the keep line names `devflow stop --phase`:\n{}",
        text(&out)
    );
    drop(hold);
}

/// #497 (54.8 D-14): a run confirmed live (its runner lock held) is a keep, not a
/// failure. Cleanup keeps phase 61, naming `devflow stop --phase 61`, removes the
/// merged, finished, clean phase 60, and exits 0.
#[test]
fn cleanup_exits_zero_keeping_a_live_run_and_removing_a_merged_finished_one() {
    let case = Case::finished_merged(PhaseId::new(60));
    let live = PhaseId::new(61);
    let hold = liveness::claim_runner_lock(&case.root, live).expect("hold phase 61's runner lock");

    let out = case.cleanup();
    assert!(
        !case.worktree().exists() && !case.state_file().exists(),
        "the merged, finished phase was kept:\n{}",
        text(&out)
    );
    assert!(
        liveness::runner_lock_path(&case.root, live).is_file(),
        "the live phase's runner lock was removed:\n{}",
        text(&out)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("devflow stop --phase 61"),
        "the keep line names `devflow stop --phase 61`:\n{}",
        text(&out)
    );
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("no worktrees to clean up"),
        "cleanup said there was nothing to clean:\n{}",
        text(&out)
    );
    assert!(
        out.status.success(),
        "keeping a live run made cleanup fail:\n{}",
        text(&out)
    );
    drop(hold);
}

/// Control for the test above (#497, D-14): only a run confirmed live is a keep. A
/// merged, finished, clean phase whose worktree git refuses to remove (it is locked) is
/// kept with its state, and cleanup still exits non-zero.
#[test]
fn cleanup_still_exits_non_zero_when_a_merged_runs_worktree_cannot_be_removed() {
    let case = Case::finished_merged(PhaseId::new(62));
    let worktree = case.worktree();
    git(
        &case.root,
        &["worktree", "lock", worktree.to_str().expect("a UTF-8 path")],
    );

    let out = case.cleanup();
    assert!(
        case.worktree_and_state_remain(),
        "the locked worktree or its state was removed:\n{}",
        text(&out)
    );
    assert!(
        !out.status.success(),
        "a removal that failed let cleanup exit 0:\n{}",
        text(&out)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("could not remove worktree") && stderr.contains("cleanup kept 1 item(s)"),
        "the failed removal is not named:\n{}",
        text(&out)
    );
}

/// Hold `branch`'s ref lock, so a `git branch -D` of it fails (as root too).
fn hold_ref_lock(case: &Case, branch: &str) -> PathBuf {
    let lock = case
        .root
        .join(".git/refs/heads")
        .join(format!("{branch}.lock"));
    fs::write(&lock, "").expect("hold the ref lock");
    lock
}

/// #552, #560: a merged run whose worktree is removed but whose branch cannot be deleted
/// is not removed whole, so cleanup names it and exits non-zero (OPERATIONS.md cleanup
/// row). The run is merged only into the base it recorded ([`OTHER_BASE`], which has a
/// commit `develop` lacks), so the kept run state is what lets the `devflow cleanup`
/// retry count the branch as merged afterwards: against `develop` it would be kept.
#[test]
fn cleanup_exits_non_zero_when_a_merged_runs_branch_cannot_be_deleted() {
    let case = Case::new(PhaseId::new(103));
    git(&case.root, &["checkout", "-q", "-b", OTHER_BASE]);
    fs::write(case.root.join("planning.txt"), "only on the other base\n").unwrap();
    git(&case.root, &["add", "."]);
    git(&case.root, &["commit", "-q", "-m", "planning"]);
    git(&case.root, &["checkout", "-q", "develop"]);
    phase_on_other_base(&case, case.phase, Some(OTHER_BASE));
    let tip = case.tip();
    assert_ne!(
        case.tip_of("develop"),
        Some(tip.clone()),
        "premise: the branch has a commit develop lacks"
    );
    hold_ref_lock(&case, &case.branch());

    let out = case.cleanup();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(
        case.tip_of(&case.branch()),
        Some(tip),
        "premise: the held ref lock keeps the branch:\n{}",
        text(&out)
    );
    assert!(
        !out.status.success(),
        "a branch delete that failed let cleanup exit 0:\n{}",
        text(&out)
    );
    assert!(
        stderr.contains("cleanup kept 1 item(s)"),
        "the failed removal is not counted:\n{}",
        text(&out)
    );
    assert!(
        !case.worktree().exists(),
        "premise: the worktree was removed before the branch delete failed:\n{}",
        text(&out)
    );
    assert!(
        stderr.contains(&format!("keeping phase 103's branch {}", case.branch())),
        "the kept branch is not named on stderr:\n{}",
        text(&out)
    );
    assert!(
        case.state_file().is_file(),
        "the run state went although its branch was kept, so a retry loses the run's base:\n{}",
        text(&out)
    );
    // #643: the run finished, so the kept-state line names a `devflow cleanup` retry,
    // never `discard`, which would drop the run's results.
    let kept_state: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("keeping run state "))
        .collect();
    let [kept_state] = kept_state[..] else {
        panic!(
            "expected one kept-run-state line, found {kept_state:?}:\n{}",
            text(&out)
        );
    };
    assert!(
        kept_state.contains("`devflow cleanup` again") && !kept_state.contains("discard"),
        "the kept run state does not name the cleanup retry alone: {kept_state}"
    );

    // The recovery the line names: once the branch can be deleted, cleanup removes the
    // kept branch and run state, counting the branch against the recorded base.
    fs::remove_file(
        case.root
            .join(".git/refs/heads")
            .join(format!("{}.lock", case.branch())),
    )
    .expect("release the ref lock");
    let recovered = case.cleanup();
    assert!(
        recovered.status.success() && !text(&recovered).contains("discard"),
        "cleanup did not recover the part-removed phase:\n{}",
        text(&recovered)
    );
    assert!(
        case.tip_of(&case.branch()).is_none() && !case.state_file().exists(),
        "cleanup left the kept branch or run state:\n{}",
        text(&recovered)
    );
}

/// #552: the merged-branch sweep's failed delete makes cleanup exit non-zero too.
#[test]
fn cleanup_exits_non_zero_when_the_sweep_cannot_delete_a_merged_branch() {
    let case = Case::new(PhaseId::new(104));
    git(&case.root, &["branch", &case.branch(), "develop"]);
    devflow_core::registry::register_in(&case.home.cache_dir(), &case.root, case.phase)
        .expect("register the phase");
    hold_ref_lock(&case, &case.branch());

    let out = case.cleanup();
    assert!(
        case.tip_of(&case.branch()).is_some(),
        "premise: the held ref lock keeps the branch:\n{}",
        text(&out)
    );
    assert!(
        !out.status.success(),
        "a sweep delete that failed let cleanup exit 0:\n{}",
        text(&out)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains(&format!("could not delete merged branch {}", case.branch())),
        "the failed sweep delete is not named on stderr:\n{}",
        text(&out)
    );
    // #561: the summary follows the sweep and counts the branch it kept.
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("no worktrees to clean up"),
        "cleanup kept a merged branch and also said there was nothing to clean up:\n{}",
        text(&out)
    );
    assert!(
        stdout.contains("removed nothing; kept 1 "),
        "the summary does not count the branch the sweep kept:\n{}",
        text(&out)
    );
}

/// #553: a registry-only phase whose runner lock is held is kept by the per-phase pass,
/// and the merged-branch sweep must not then delete its merged branch.
#[test]
fn cleanup_keeps_the_merged_branch_of_a_registry_phase_whose_runner_is_live() {
    let case = Case::new(PhaseId::new(105));
    git(&case.root, &["branch", &case.branch(), "develop"]);
    devflow_core::registry::register_in(&case.home.cache_dir(), &case.root, case.phase)
        .expect("register the phase");
    let hold = liveness::claim_runner_lock(&case.root, case.phase).expect("hold the runner lock");

    let out = case.cleanup();
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("devflow stop --phase 105"),
        "premise: the per-phase pass keeps the live phase:\n{}",
        text(&out)
    );
    assert!(
        case.tip_of(&case.branch()).is_some(),
        "the sweep deleted the branch of a phase cleanup kept as live:\n{}",
        text(&out)
    );
    assert!(
        out.status.success(),
        "keeping a live run made cleanup exit non-zero (#497):\n{}",
        text(&out)
    );
    drop(hold);
}

/// #553: the sweep takes the phase's foreground holder before deleting, so a branch
/// whose phase another verb holds is kept, named, and cleanup exits non-zero.
#[test]
fn cleanup_keeps_the_merged_branch_of_a_registry_phase_another_verb_holds() {
    let case = Case::new(PhaseId::new(106));
    git(&case.root, &["branch", &case.branch(), "develop"]);
    devflow_core::registry::register_in(&case.home.cache_dir(), &case.root, case.phase)
        .expect("register the phase");
    let holder = liveness::claim_phase_holder(&case.root, case.phase).expect("hold the phase");

    let out = case.cleanup();
    assert!(
        case.tip_of(&case.branch()).is_some(),
        "the sweep deleted the branch of a phase another verb holds:\n{}",
        text(&out)
    );
    assert!(
        !out.status.success(),
        "a held phase's branch kept by the sweep let cleanup exit 0:\n{}",
        text(&out)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(&format!(
            "keeping merged branch {} of phase 106",
            case.branch()
        )),
        "the sweep's keep is not named on stderr:\n{}",
        text(&out)
    );
    drop(holder);
}

/// #553: the sweep reads the phase's liveness under its holder, so a registry-only
/// phase whose liveness cannot be read (no locatable user bus) keeps its merged branch,
/// names why, and makes cleanup exit non-zero. The control is
/// `cleanup_sweeps_a_merged_branch_a_registry_entry_names`, the same phase with a bus.
#[test]
fn cleanup_keeps_the_merged_branch_of_a_registry_phase_whose_liveness_does_not_read() {
    let case = Case::new(PhaseId::new(107));
    git(&case.root, &["branch", &case.branch(), "develop"]);
    devflow_core::registry::register_in(&case.home.cache_dir(), &case.root, case.phase)
        .expect("register the phase");
    fs::write(case.home.service_bin().join("version.fail"), "").unwrap();

    let out = case.cleanup_without_a_bus();
    assert!(
        case.tip_of(&case.branch()).is_some(),
        "the sweep deleted a branch whose phase's liveness did not read:\n{}",
        text(&out)
    );
    assert!(
        !out.status.success(),
        "an unread liveness let cleanup exit 0:\n{}",
        text(&out)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(&format!(
            "keeping merged branch {} of phase 107",
            case.branch()
        )),
        "the sweep's keep is not named on stderr:\n{}",
        text(&out)
    );
}

/// #552: a run state that records its worktree through a symlinked path is the state
/// of the worktree cleanup removes, so it goes with it. The match is judged while the
/// worktree exists; after its removal the alias no longer resolves.
#[test]
fn cleanup_removes_a_state_that_records_its_worktree_through_a_symlink() {
    let case = Case::finished_merged(PhaseId::new(108));
    let links = tempfile::tempdir().unwrap();
    let alias = links.path().join("alias");
    std::os::unix::fs::symlink(&case.root, &alias).expect("link the project");
    let mut state = devflow_core::workflow::load_state(&case.root, case.phase).unwrap();
    state.worktree_path = Some(alias.join(".worktrees").join("phase-108"));
    devflow_core::workflow::save_state(&state).unwrap();

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert!(
        !case.worktree().exists(),
        "premise: the recorded worktree was removed:\n{}",
        text(&out)
    );
    assert!(
        !case.state_file().exists(),
        "the state of the removed worktree was left behind:\n{}",
        text(&out)
    );
}

/// 52.1 D-09.5 amendment: an incomplete stopped run is kept even when its branch is
/// merged and its worktree clean, naming `devflow resume` and `devflow discard`.
#[test]
fn cleanup_keeps_an_incomplete_stopped_run_even_when_merged_naming_resume_and_discard() {
    let case = Case::new(PhaseId::new(88));
    case.add_worktree("develop");
    case.save_state(|state| {
        state.stopped = true;
        state.stop_reason = Some(UNTIL_PLAN_REASON.to_string());
    });
    let state_before = fs::read(case.state_file()).unwrap();

    let out = case.cleanup();
    assert!(
        case.worktree().is_dir(),
        "incomplete stopped run's worktree removed:\n{}",
        text(&out)
    );
    assert_eq!(
        fs::read(case.state_file()).ok(),
        Some(state_before),
        "the state changed:\n{}",
        text(&out)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("devflow resume --phase 88")
            && stdout.contains("devflow discard --phase 88"),
        "the keep line names `devflow resume` and `devflow discard`:\n{}",
        text(&out)
    );
    assert!(
        stdout.contains(UNTIL_PLAN_REASON),
        "the stop reason:\n{}",
        text(&out)
    );
}

/// A run stopped with `devflow stop` is kept naming its own stop reason, never
/// `--until`; its merged branch survives the merged-branch sweep; and cleanup says it
/// removed nothing and kept one, not that there was nothing to clean up.
#[test]
fn cleanup_keeps_a_stopped_run_without_saying_there_was_nothing_to_clean() {
    const STOP_REASON: &str = "stopped via `devflow stop`";
    let case = Case::new(PhaseId::new(78));
    case.add_worktree("develop");
    case.save_state(|state| {
        state.stopped = true;
        state.stop_reason = Some(STOP_REASON.to_string());
    });

    let out = case.cleanup();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stdout.contains(STOP_REASON),
        "the keep line names the stop reason:\n{}",
        text(&out)
    );
    assert!(
        !stdout.contains("--until") && !stderr.contains("--until"),
        "a run stopped with `devflow stop` is described as an `--until` halt:\n{}",
        text(&out)
    );
    assert!(
        !stdout.contains("no worktrees to clean up"),
        "cleanup kept a worktree and also said there was nothing to clean up:\n{}",
        text(&out)
    );
    assert!(
        stdout.contains("removed nothing; kept 1"),
        "the summary counts the kept run:\n{}",
        text(&out)
    );
    assert!(
        !git(&case.root, &["branch", "--list", &case.branch()]).is_empty(),
        "the kept run's merged branch was swept:\n{}",
        text(&out)
    );
}

/// Control: with no worktree and no state, cleanup says there was nothing to clean up.
#[test]
fn cleanup_with_nothing_to_remove_says_there_was_nothing_to_clean() {
    let case = Case::new(PhaseId::new(77));

    let out = case.cleanup();
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("no worktrees to clean up"),
        "an empty project's cleanup does not say there was nothing to clean up:\n{}",
        text(&out)
    );
}

/// A phase whose state cleanup keeps (here an incomplete stopped run with no worktree)
/// keeps its merged branch through the merged-branch sweep, though no checkout holds it.
#[test]
fn cleanup_keeps_the_merged_branch_of_a_kept_state_only_run() {
    let case = Case::new(PhaseId::new(79));
    git(&case.root, &["branch", &case.branch(), "develop"]);
    case.save_state(|state| {
        state.stopped = true;
        state.stop_reason = Some(UNTIL_PLAN_REASON.to_string());
    });
    let tip = case.tip();

    let out = case.cleanup();
    assert!(
        case.state_file().is_file(),
        "premise: cleanup keeps the stopped run's state:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of(&case.branch()),
        Some(tip),
        "the kept run's merged branch was swept:\n{}",
        text(&out)
    );
}

/// D-40.1 rewrite (#177, D-05; was `cleanup_sweeps_the_same_merged_branch_when_no_state_names_it`):
/// the same merged branch with no state and no registry entry is named by no run record,
/// so cleanup keeps it at its tip and names no deletion.
#[test]
fn cleanup_keeps_a_merged_phase_branch_no_run_record_names() {
    let case = Case::new(PhaseId::new(80));
    git(&case.root, &["branch", &case.branch(), "develop"]);
    let tip = case.tip();

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert_eq!(
        case.tip_of(&case.branch()),
        Some(tip),
        "a merged branch no run record names was deleted or moved:\n{}",
        text(&out)
    );
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("deleted merged branch"),
        "cleanup names a deleted branch:\n{}",
        text(&out)
    );
}

/// D-05 control: the merged derived branch of a phase a dead start's state names is
/// still swept once cleanup has removed that state.
#[test]
fn cleanup_sweeps_the_merged_branch_a_dead_starts_state_names() {
    let case = Case::new(PhaseId::new(65));
    git(&case.root, &["branch", &case.branch(), "develop"]);
    case.save_state(|state| state.verification_baseline_captured = false);

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert!(
        !case.state_file().exists(),
        "premise: the dead start's state was removed:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of(&case.branch()),
        None,
        "the recorded phase's merged branch was kept:\n{}",
        text(&out)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains(&format!("deleted merged branch {}", case.branch())),
        "the sweep names the branch it deleted:\n{}",
        text(&out)
    );
}

/// D-05 control: a registry entry for this project, with no state, names its phase's
/// derived branch, so the merged branch is swept.
#[test]
fn cleanup_sweeps_a_merged_branch_a_registry_entry_names() {
    let case = Case::new(PhaseId::new(66));
    git(&case.root, &["branch", &case.branch(), "develop"]);
    devflow_core::registry::register_in(&case.home.cache_dir(), &case.root, case.phase)
        .expect("register the phase");

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert_eq!(
        case.tip_of(&case.branch()),
        None,
        "the merged branch a registry entry names was kept:\n{}",
        text(&out)
    );
    // #561: the summary follows the sweep and counts it, so a cleanup whose only work
    // was the sweep's delete prints that one line and no "nothing removed" summary.
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [format!(
            "deleted merged branch {} (merged into `develop`, the project's base)",
            case.branch()
        )],
        "cleanup's stdout is not exactly the sweep's delete line:\n{}",
        text(&out)
    );
}

/// #177 (D-05): a merged `recovery/*` branch no run record names survives cleanup at its
/// tip; cleanup never deletes a branch by its merge state alone.
#[test]
fn cleanup_keeps_a_merged_recovery_branch() {
    let case = Case::new(PhaseId::new(63));
    let recovery = "recovery/phase-63-before-reset";
    git(&case.root, &["branch", recovery, "develop"]);
    let tip = case.tip_of(recovery).expect("premise: the branch exists");

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert_eq!(
        case.tip_of(recovery),
        Some(tip),
        "the merged recovery branch was deleted or moved:\n{}",
        text(&out)
    );
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("deleted merged branch recovery/"),
        "cleanup names a deleted recovery branch:\n{}",
        text(&out)
    );
}

/// #177 (D-05, review finding 1's branch side): a recorded phase's branch is its derived
/// `feature/phase-NN`, compared byte for byte. With a dead start's state for phase 07,
/// the hand-made merged `feature/phase-7` and `feature/phase-07-manual` are not its
/// branch, so both survive while the state is removed.
#[test]
fn cleanup_keeps_a_merged_branch_whose_name_only_resembles_a_recorded_phase() {
    let case = Case::new(PhaseId::new(7));
    case.save_state(|state| state.verification_baseline_captured = false);
    let lookalikes = ["feature/phase-7", "feature/phase-07-manual"];
    let tips: Vec<(&str, String)> = lookalikes
        .iter()
        .map(|branch| {
            git(&case.root, &["branch", branch, "develop"]);
            (
                *branch,
                case.tip_of(branch).expect("premise: the branch exists"),
            )
        })
        .collect();

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert!(
        !case.state_file().exists(),
        "premise: the dead start's state was removed:\n{}",
        text(&out)
    );
    for (branch, tip) in &tips {
        assert_eq!(
            case.tip_of(branch).as_ref(),
            Some(tip),
            "the look-alike branch {branch} was deleted or moved:\n{}",
            text(&out)
        );
    }
}

/// D-07a: with the runner lock free and the unit `deactivating`, cleanup waits and
/// removes nothing of the phase until the unit reads inactive; then it removes it.
#[test]
fn cleanup_waits_for_a_deactivating_unit_before_removing() {
    let case = Case::finished_merged(PhaseId::new(89));
    let marker = case
        .home
        .service_bin()
        .join(format!("{}.deactivating", case.unit()));
    fs::write(&marker, "").unwrap();
    let mut guard = ChildGuard(Some(
        case.devflow(&["cleanup"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn devflow cleanup"),
    ));

    std::thread::sleep(WAIT_OBSERVED);
    let still_waiting = guard.child().try_wait().expect("poll cleanup").is_none();
    assert!(
        case.worktree_and_state_remain(),
        "removed before the unit read inactive"
    );
    assert!(
        still_waiting,
        "cleanup exited while the unit read deactivating"
    );

    fs::remove_file(&marker).unwrap();
    let out = guard.output_within(EXITS_WITHIN);
    assert!(
        out.status.success(),
        "cleanup failed after the wait:\n{}",
        text(&out)
    );
    assert!(
        !case.worktree().exists() && !case.state_file().exists(),
        "merged run kept after the unit read inactive:\n{}",
        text(&out)
    );
}

/// Review pi-4: a clean phase worktree with no state, on a branch with commits not in
/// the base, is kept at its exact tip, naming the worktree and `devflow discard`.
#[test]
fn cleanup_keeps_a_stateless_worktree_on_an_unmerged_branch() {
    let case = Case::new(PhaseId::new(90));
    case.add_worktree("develop");
    case.commit_on_branch();
    let tip = case.tip();

    let out = case.cleanup();
    assert!(
        case.worktree().is_dir(),
        "stateless worktree removed while unmerged:\n{}",
        text(&out)
    );
    assert_eq!(case.tip(), tip, "branch tip moved:\n{}", text(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(&case.worktree().display().to_string())
            && stdout.contains("devflow discard --phase 90"),
        "the keep line names the worktree and `devflow discard`:\n{}",
        text(&out)
    );
}

/// D-40.1 rewrite (#177, D-05; was `cleanup_removes_a_stateless_worktree_after_its_branch_is_merged`):
/// the same worktree once its branch is merged is still named by no run record, so
/// cleanup keeps it and its branch, naming `devflow discard --phase 91`. Then discard,
/// the explicit operator verb that removes a phase's derived worktree (D-05 as amended
/// 2026-12-11), removes both. The lock files stay throughout.
#[test]
fn cleanup_keeps_a_merged_stateless_worktree_no_run_record_names() {
    let case = Case::new(PhaseId::new(91));
    case.add_worktree("develop");
    case.commit_on_branch();
    case.create_lock_files();
    case.merge_into_develop();
    let tip = case.tip();

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert!(
        case.worktree().is_dir(),
        "a merged stateless worktree no run record names was removed:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of(&case.branch()),
        Some(tip),
        "its branch was deleted or moved:\n{}",
        text(&out)
    );
    assert!(
        line_naming(&out, &case.worktree()).contains("devflow discard --phase 91"),
        "the keep line names the worktree and `devflow discard`:\n{}",
        text(&out)
    );
    assert!(
        case.lock_files_remain(),
        "a lock file was removed:\n{}",
        text(&out)
    );

    let out = case.discard(&[]);
    assert!(out.status.success(), "discard failed:\n{}", text(&out));
    assert!(
        !case.worktree().exists(),
        "discard kept the derived worktree:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of(&case.branch()),
        None,
        "discard kept the derived branch:\n{}",
        text(&out)
    );
    assert!(
        case.lock_files_remain(),
        "a lock file was removed:\n{}",
        text(&out)
    );
}

/// D-10: no cleanup path deletes an unmerged branch: not the finished run's worktree
/// pass, not the removal of a dead start's state, and not a worktree no phase owns.
#[test]
fn cleanup_never_deletes_an_unmerged_branch() {
    // A finished run, clean, on an unmerged branch.
    let case = Case::finished_unmerged(PhaseId::new(92));
    // A dead start's state, whose phase branch has a commit and no worktree.
    let reserved = PhaseId::new(93);
    let reserved_branch = format!("feature/phase-{}", reserved.padded());
    let scratch = case.root.join("scratch");
    git(
        &case.root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            &reserved_branch,
            scratch.to_str().unwrap(),
        ],
    );
    fs::write(scratch.join("reserved.txt"), "work\n").unwrap();
    git(&scratch, &["add", "reserved.txt"]);
    git(&scratch, &["commit", "-q", "-m", "reserved work"]);
    git(
        &case.root,
        &["worktree", "remove", scratch.to_str().unwrap()],
    );
    let mut state = State::new(
        reserved,
        devflow_core::state::AgentKind::Claude,
        devflow_core::mode::Mode::Auto,
        case.root.clone(),
    );
    state.verification_baseline_captured = false;
    devflow_core::workflow::save_state(&state).unwrap();
    // A worktree under .worktrees/ that names no phase, on an unmerged feature branch.
    let unowned_branch = "feature/unowned";
    let unowned = case.root.join(".worktrees").join("unowned");
    git(&case.root, &["branch", unowned_branch, "develop"]);
    devflow_core::worktree::add(&case.root, &unowned, unowned_branch, unowned_branch, false)
        .unwrap();
    fs::write(unowned.join("unowned.txt"), "work\n").unwrap();
    git(&unowned, &["add", "unowned.txt"]);
    git(&unowned, &["commit", "-q", "-m", "unowned work"]);
    let tips: Vec<(String, String)> = [
        case.branch(),
        reserved_branch.clone(),
        unowned_branch.to_string(),
    ]
    .into_iter()
    .map(|branch| {
        let tip = case.tip_of(&branch).expect("premise: the branch exists");
        (branch, tip)
    })
    .collect();

    let out = case.cleanup();
    assert!(
        !devflow_core::workflow::state_path(&case.root, reserved).exists(),
        "premise: the dead start's state was removed:\n{}",
        text(&out)
    );
    for (branch, tip) in &tips {
        assert_eq!(
            case.tip_of(branch).as_ref(),
            Some(tip),
            "unmerged branch {branch} deleted or moved:\n{}",
            text(&out)
        );
    }
}

/// The stdout line of `out` that names `path`, which must exist.
fn line_naming(out: &Output, path: &Path) -> String {
    let path = path.display().to_string();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find(|line| line.contains(&path))
        .unwrap_or_else(|| panic!("no stdout line names {path}:\n{}", text(out)))
        .to_string()
}

/// #177 (D-05): a recovery worktree under `.worktrees/` that no run record names
/// survives cleanup with its branch, and cleanup names it.
#[test]
fn cleanup_keeps_a_recovery_worktree_under_worktrees() {
    let case = Case::new(PhaseId::new(64));
    git(
        &case.root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "recovery/x",
            ".worktrees/recovery-x",
            "develop",
        ],
    );
    let recovery = case.root.join(".worktrees").join("recovery-x");
    let tip = case
        .tip_of("recovery/x")
        .expect("premise: the branch exists");

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert!(
        recovery.is_dir(),
        "the recovery worktree was removed:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of("recovery/x"),
        Some(tip),
        "the recovery branch was deleted or moved:\n{}",
        text(&out)
    );
    assert!(
        line_naming(&out, &recovery).contains("no DevFlow run record names it"),
        "the keep line names the worktree and why:\n{}",
        text(&out)
    );
}

/// #177 (D-05): a finished run's recorded worktree that has a hand-made `feature/*`
/// branch checked out is removed with its state, and takes no branch with it: only the
/// phase's derived branch goes with a removed worktree.
#[test]
fn cleanup_keeps_another_branch_a_recorded_worktree_holds() {
    let case = Case::new(PhaseId::new(67));
    let hand_made = "feature/hand-made";
    git(&case.root, &["branch", hand_made, "develop"]);
    devflow_core::worktree::add(&case.root, &case.worktree(), hand_made, hand_made, false).unwrap();
    case.save_state(finish);
    let tip = case.tip_of(hand_made).expect("premise: the branch exists");

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert!(
        !case.worktree().exists() && !case.state_file().exists(),
        "premise: the recorded worktree and its state were removed:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of(hand_made),
        Some(tip),
        "the hand-made branch the worktree held was deleted or moved:\n{}",
        text(&out)
    );
}

/// #177 (D-05, review finding 1): cleanup removes a worktree only at the exact path a
/// loaded run state recorded. Phase 68's recorded `.worktrees/phase-68` goes with its
/// branch and state; the hand-made `.worktrees/phase-68-manual` beside it, whose name
/// only resembles the phase's, survives with its branch, and its keep line names
/// `git worktree remove`, not `devflow discard`.
#[test]
fn cleanup_removes_only_the_worktree_path_the_run_record_names() {
    let case = Case::finished_merged(PhaseId::new(68));
    git(
        &case.root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "manual/phase-68",
            ".worktrees/phase-68-manual",
            "develop",
        ],
    );
    let manual = case.root.join(".worktrees").join("phase-68-manual");
    let tip = case
        .tip_of("manual/phase-68")
        .expect("premise: the branch exists");

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert!(
        !case.worktree().exists() && !case.state_file().exists(),
        "the recorded worktree or its state was kept:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of(&case.branch()),
        None,
        "the recorded phase's branch was kept:\n{}",
        text(&out)
    );
    assert!(
        manual.is_dir(),
        "the hand-made worktree was removed:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of("manual/phase-68"),
        Some(tip),
        "the hand-made worktree's branch was deleted or moved:\n{}",
        text(&out)
    );
    let line = line_naming(&out, &manual);
    assert!(
        line.contains("no DevFlow run record names it") && line.contains("git worktree remove"),
        "the keep line names the worktree, why, and `git worktree remove`:\n{}",
        text(&out)
    );
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("devflow discard --phase 68"),
        "cleanup names discard for a worktree discard does not remove:\n{}",
        text(&out)
    );
}

/// #177 (D-05, review finding 1): a worktree that only has a recorded phase's derived
/// branch checked out is not joined to that phase. The dead start's state of phase 69 is
/// removed; `.worktrees/scratch-69` and `feature/phase-69` survive.
#[test]
fn cleanup_keeps_a_worktree_joined_to_a_record_only_by_its_branch() {
    let case = Case::new(PhaseId::new(69));
    case.save_state(|state| state.verification_baseline_captured = false);
    git(
        &case.root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            &case.branch(),
            ".worktrees/scratch-69",
            "develop",
        ],
    );
    let scratch = case.root.join(".worktrees").join("scratch-69");
    let tip = case.tip();

    let out = case.cleanup();
    assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    assert!(
        !case.state_file().exists(),
        "premise: the dead start's state was removed:\n{}",
        text(&out)
    );
    assert!(
        scratch.is_dir(),
        "the worktree joined by its branch was removed:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of(&case.branch()),
        Some(tip),
        "the branch it holds was deleted or moved:\n{}",
        text(&out)
    );
    assert!(
        line_naming(&out, &scratch).contains("git worktree remove"),
        "the keep line names `git worktree remove`:\n{}",
        text(&out)
    );
}

/// D-10: discard without `--delete-unmerged-branch` refuses an unmerged branch and
/// removes nothing, naming the flag with the branch.
#[test]
fn discard_without_the_branch_name_refuses_an_unmerged_branch() {
    let case = Case::finished_unmerged(PhaseId::new(94));
    let tip = case.tip();

    let out = case.discard(&[]);
    assert!(!out.status.success(), "discard exited 0:\n{}", text(&out));
    assert!(
        case.worktree_and_state_remain(),
        "discard removed something:\n{}",
        text(&out)
    );
    assert_eq!(case.tip(), tip, "branch tip moved:\n{}", text(&out));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--delete-unmerged-branch feature/phase-94"),
        "the refusal names the flag and the branch:\n{}",
        text(&out)
    );
}

/// D-23: discard with a name that is not the phase's branch refuses and removes nothing.
#[test]
fn discard_with_a_wrong_branch_name_refuses() {
    let case = Case::finished_unmerged(PhaseId::new(95));
    let tip = case.tip();

    let out = case.discard(&["--delete-unmerged-branch", "feature/phase-99"]);
    assert!(!out.status.success(), "discard exited 0:\n{}", text(&out));
    assert!(
        case.worktree_and_state_remain(),
        "discard removed something:\n{}",
        text(&out)
    );
    assert_eq!(case.tip(), tip, "branch tip moved:\n{}", text(&out));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("names feature/phase-99"),
        "the refusal names the wrong branch:\n{}",
        text(&out)
    );
}

/// #495 (D-14, REVIEWS finding 3): discard prints its listing before it removes
/// anything, and a closed stdout must not stop it part-way. With stdout closed it
/// removes the whole phase and exits 0, as the stdout-open control does on the same
/// fixture.
#[test]
fn discard_with_a_closed_stdout_removes_the_whole_phase() {
    let control = Case::finished_unmerged(PhaseId::new(70));
    let control_branch = control.branch();
    let out = control.discard(&["--delete-unmerged-branch", &control_branch]);
    assert!(
        out.status.success(),
        "control discard failed:\n{}",
        text(&out)
    );
    assert!(
        !control.worktree().exists() && !control.state_file().exists(),
        "control discard kept part of the phase:\n{}",
        text(&out)
    );
    assert_eq!(
        control.tip_of(&control_branch),
        None,
        "control discard kept the branch:\n{}",
        text(&out)
    );

    let case = Case::finished_unmerged(PhaseId::new(71));
    let branch = case.branch();
    let out = case.discard_with_a_closed_stdout(&["--delete-unmerged-branch", &branch]);
    assert!(
        !case.worktree().exists() && !case.state_file().exists(),
        "discard with a closed stdout kept part of the phase (worktree {}, state {}):\n{}",
        case.worktree().exists(),
        case.state_file().exists(),
        text(&out)
    );
    assert_eq!(
        case.tip_of(&branch),
        None,
        "discard with a closed stdout kept the branch:\n{}",
        text(&out)
    );
    assert_ended_quietly(&out);
    assert_eq!(
        out.status.code(),
        Some(0),
        "discard with a closed stdout did not exit 0:\n{}",
        text(&out)
    );
    assert_eq!(
        case.lock_files_remain(),
        control.lock_files_remain(),
        "the lock files differ from the control's:\n{}",
        text(&out)
    );
}

/// A finished phase of `case`'s repository whose branch is forked from [`OTHER_BASE`]:
/// merged into that base, with one commit `develop` lacks. The state records
/// `recorded_base`.
fn phase_on_other_base(case: &Case, phase: PhaseId, recorded_base: Option<&str>) -> PathBuf {
    let branch = format!("feature/phase-{}", phase.padded());
    git(&case.root, &["branch", &branch, OTHER_BASE]);
    let worktree = devflow_core::worktree::phase_path(&case.root, phase);
    devflow_core::worktree::add(&case.root, &worktree, &branch, &branch, false).unwrap();
    let mut state = State::new(
        phase,
        devflow_core::state::AgentKind::Claude,
        devflow_core::mode::Mode::Auto,
        case.root.clone(),
    );
    state.verification_baseline_captured = true;
    state.worktree_path = Some(worktree.clone());
    state.base_branch = recorded_base.map(str::to_string);
    finish(&mut state);
    devflow_core::workflow::save_state(&state).unwrap();
    worktree
}

/// D-10: cleanup and discard count "merged" against the base the run recorded. A
/// branch merged into a recorded non-default base is removed by cleanup and discarded
/// without its name; the same branch with no recorded base counts against `develop`,
/// where it is unmerged, so cleanup keeps it.
#[test]
fn cleanup_and_discard_use_a_non_default_base() {
    let case = Case::new(PhaseId::new(96));
    git(&case.root, &["checkout", "-q", "-b", OTHER_BASE]);
    fs::write(case.root.join("planning.txt"), "only on the other base\n").unwrap();
    git(&case.root, &["add", "."]);
    git(&case.root, &["commit", "-q", "-m", "planning"]);
    git(&case.root, &["checkout", "-q", "develop"]);
    let removed = phase_on_other_base(&case, PhaseId::new(96), Some(OTHER_BASE));
    let kept = phase_on_other_base(&case, PhaseId::new(97), None);
    let discarded = phase_on_other_base(&case, PhaseId::new(98), Some(OTHER_BASE));
    fs::write(discarded.join(SENTINEL), "uncommitted\n").unwrap();
    let base_tip = case.tip_of(OTHER_BASE).expect("premise: the base exists");

    let out = case.cleanup();
    assert!(
        !removed.exists(),
        "a run merged into its recorded base was kept:\n{}",
        text(&out)
    );
    assert!(
        kept.is_dir() && case.tip_of("feature/phase-97").is_some(),
        "a run unmerged into develop was removed:\n{}",
        text(&out)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("1 commit not merged into `develop`"),
        "the keep line counts against develop:\n{}",
        text(&out)
    );
    assert!(
        discarded.is_dir(),
        "premise: the dirty run is kept:\n{}",
        text(&out)
    );

    let out = common::hermetic_devflow(&case.home)
        .args(["discard", "--phase", "98"])
        .arg(&case.root)
        .current_dir(&case.root)
        .output()
        .expect("run devflow discard");
    assert!(out.status.success(), "discard refused:\n{}", text(&out));
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains("branch feature/phase-98 (merged into `workspace/example`)"),
        "discard counts against the recorded base:\n{}",
        text(&out)
    );
    assert!(
        !discarded.exists(),
        "discard kept the worktree:\n{}",
        text(&out)
    );
    assert_eq!(
        case.tip_of(OTHER_BASE),
        Some(base_tip),
        "the base branch moved:\n{}",
        text(&out)
    );
}

/// The base of the runs below, a branch each of them deletes.
const GONE_BASE: &str = "trunk";

/// What a run whose base is gone still has of its worktree.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// The worktree, on the phase branch.
    OnTheBranch,
    /// The worktree, its HEAD detached.
    Detached,
    /// No worktree: the state and the branch.
    StateOnly,
}

/// A run of `phase` forked from [`GONE_BASE`], with nothing committed since, whose base
/// was then deleted. Counted from the fork commit it recorded, or against `develop`, its
/// branch would read as merged.
fn run_whose_base_is_gone(phase: PhaseId, shape: Shape, finished: bool) -> Case {
    let case = Case::new(phase);
    git(&case.root, &["branch", GONE_BASE, "develop"]);
    case.add_worktree(GONE_BASE);
    let worktree = case.worktree();
    match shape {
        Shape::OnTheBranch => {}
        Shape::Detached => drop(git(&worktree, &["checkout", "-q", "--detach"])),
        Shape::StateOnly => {
            let path = worktree.to_str().unwrap();
            drop(git(&case.root, &["worktree", "remove", path]));
        }
    }
    let fork = case.tip();
    case.save_state(|state| {
        state.base_branch = Some(GONE_BASE.to_string());
        state.base_fork_commit = Some(fork);
        if finished {
            finish(state);
        } else {
            state.verification_baseline_captured = false;
        }
    });
    git(&case.root, &["branch", "-q", "-D", GONE_BASE]);
    case
}

/// What cleanup must leave of a run it keeps: the branch tip, the state's bytes, and
/// whether the worktree is there.
fn remains(case: &Case) -> (Option<String>, Option<Vec<u8>>, bool) {
    (
        case.tip_of(&case.branch()),
        fs::read(case.state_file()).ok(),
        case.worktree().is_dir(),
    )
}

/// The one line cleanup printed, on either stream, that keeps `case`'s run.
fn keep_line(case: &Case, out: &Output) -> String {
    let text = text(out);
    let named = format!("for phase {}", case.phase);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("keeping ") && line.contains(&named))
        .collect();
    let [line] = lines[..] else {
        panic!("expected one keep line for {named}, found {lines:?}:\n{text}");
    };
    line.to_string()
}

/// Asserts `out` said that `named`, the base as cleanup calls it, no longer exists, that
/// the way on is to recreate `base` and run cleanup again, and no word of `discard`.
fn assert_names_the_gone_base(case: &Case, out: &Output, named: &str, base: &str, why: &str) {
    let line = keep_line(case, out);
    for fragment in [
        &format!("{named} no longer exists"),
        &format!("`git branch {base} <commit>`"),
        "run `devflow cleanup` again",
    ] {
        assert!(
            line.contains(fragment),
            "{why}: the line lacks {fragment:?}: {line}"
        );
    }
    assert!(
        !text(out).contains("discard"),
        "{why}: a finished run's cleanup names discard (#643):\n{}",
        text(out)
    );
    assert!(
        out.status.success(),
        "{why}: a kept run is not a failure:\n{}",
        text(out)
    );
}

/// Run the `git branch <base> <commit>` the keep line names, with `commit` filled in.
fn recreate_the_base_as_told(case: &Case, out: &Output, commit: &str) {
    let line = keep_line(case, out);
    let command = line
        .split('`')
        .find(|part| part.starts_with("git branch "))
        .unwrap_or_else(|| panic!("the line names no `git branch` command: {line}"));
    let words = command.replace("<commit>", commit);
    let args: Vec<&str> = words.split(' ').skip(1).collect();
    git(&case.root, &args);
}

/// D-13.5: once the recorded base is deleted, nothing says whether the branch is merged,
/// so cleanup keeps the branch, the worktree and the state and says why. The branch has
/// no commit beyond its recorded fork commit, so a count from there would delete it.
#[test]
fn cleanup_keeps_a_run_whose_base_branch_is_gone() {
    for (phase, shape) in [(110, Shape::OnTheBranch), (111, Shape::Detached)] {
        let case = run_whose_base_is_gone(PhaseId::new(phase), shape, true);
        let before = remains(&case);
        assert!(before.2, "premise: the worktree is there");

        let out = case.cleanup();
        assert_eq!(remains(&case), before, "{shape:?}:\n{}", text(&out));
        let named = format!("the base branch `{GONE_BASE}`");
        assert_names_the_gone_base(&case, &out, &named, GONE_BASE, &format!("{shape:?}"));
    }
}

/// D-13.5: the same for a finished run with no worktree, which cleanup keeps without
/// failing, since asking again would not change the answer.
#[test]
fn cleanup_keeps_a_finished_state_only_run_whose_base_branch_is_gone() {
    let case = run_whose_base_is_gone(PhaseId::new(112), Shape::StateOnly, true);
    let before = remains(&case);
    assert!(!before.2, "premise: the worktree is gone");

    let out = case.cleanup();
    assert_eq!(remains(&case), before, "{}", text(&out));
    let named = format!("the base branch `{GONE_BASE}`");
    assert_names_the_gone_base(&case, &out, &named, GONE_BASE, "state only");
}

/// D-13.5: the advice of both keep lines works. With the base recreated by the command
/// the line names, at a commit that holds the work, cleanup removes the run. Control: a
/// base recreated one commit behind the branch keeps it, as an unmerged one.
#[test]
fn recreating_the_base_as_cleanup_says_lets_cleanup_finish() {
    for (phase, shape) in [
        (113, Shape::OnTheBranch),
        (114, Shape::Detached),
        (115, Shape::StateOnly),
    ] {
        let case = run_whose_base_is_gone(PhaseId::new(phase), shape, true);
        recreate_the_base_as_told(&case, &case.cleanup(), &case.tip());
        if shape == Shape::Detached {
            // The rest of that line's advice.
            git(&case.worktree(), &["checkout", "-q", &case.branch()]);
        }

        let out = case.cleanup();
        assert_eq!(
            remains(&case),
            (None, None, false),
            "{shape:?}: (branch, state, worktree):\n{}",
            text(&out)
        );
        assert!(out.status.success(), "{shape:?}:\n{}", text(&out));
    }

    for (phase, shape) in [(116, Shape::OnTheBranch), (117, Shape::StateOnly)] {
        let case = run_whose_base_is_gone(PhaseId::new(phase), shape, true);
        let fork = case.tip();
        let tree = format!("{fork}^{{tree}}");
        let work = git(
            &case.root,
            &["commit-tree", "-p", &fork, "-m", "work", &tree],
        );
        let branch = format!("refs/heads/{}", case.branch());
        git(&case.root, &["update-ref", &branch, &work]);
        let before = remains(&case);
        recreate_the_base_as_told(&case, &case.cleanup(), &fork);

        let out = case.cleanup();
        assert_eq!(remains(&case), before, "{shape:?}:\n{}", text(&out));
        let line = keep_line(&case, &out);
        assert!(
            line.contains(&format!("has 1 commit not merged into `{GONE_BASE}`;")),
            "control, {shape:?}: not today's unmerged text: {line}"
        );
    }
}

/// D-13.5: a run whose state records no base is counted against the project's base, and
/// the keep line calls it that, both for a count and once that base is deleted.
#[test]
fn cleanup_names_the_project_base_when_the_state_records_none() {
    let case = Case::new(PhaseId::new(118));
    git(&case.root, &["checkout", "-q", "-b", OTHER_BASE]);
    git(
        &case.root,
        &["commit", "-q", "--allow-empty", "-m", "planning"],
    );
    git(&case.root, &["checkout", "-q", "develop"]);
    phase_on_other_base(&case, case.phase, None);
    let before = remains(&case);
    assert!(before.2, "premise: the worktree is there");

    let out = case.cleanup();
    assert_eq!(remains(&case), before, "{}", text(&out));
    let line = keep_line(&case, &out);
    assert!(
        line.contains("1 commit not merged into `develop`, the project's base"),
        "the count does not say which base it is against: {line}"
    );

    git(&case.root, &["checkout", "-q", OTHER_BASE]);
    git(&case.root, &["branch", "-q", "-D", "develop"]);
    let out = case.cleanup();
    assert_eq!(remains(&case), before, "{}", text(&out));
    let named = "the project's base `develop`";
    assert_names_the_gone_base(&case, &out, named, "develop", "no recorded base");
}

/// Review R2: cleanup compares no branch for a worktree no loaded state records, so its
/// line claims no comparison, whether or not the project's base exists.
#[test]
fn cleanup_compares_nothing_for_a_worktree_without_a_state() {
    let case = Case::new(PhaseId::new(119));
    case.add_worktree("develop");
    case.commit_on_branch();
    git(&case.root, &["checkout", "-q", "main"]);
    let path = case.worktree().display().to_string();
    let today = format!(
        "keeping worktree {path}: no DevFlow run record names it, so cleanup leaves it; run \
         devflow discard --phase 119 to remove the worktree and its branch"
    );
    for develop_exists in [true, false] {
        if !develop_exists {
            git(&case.root, &["branch", "-q", "-D", "develop"]);
        }
        let before = remains(&case);
        let out = case.cleanup();
        assert_eq!(remains(&case), before, "{}", text(&out));
        assert_eq!(
            line_naming(&out, &case.worktree()),
            today,
            "develop exists: {develop_exists}"
        );
        let said = text(&out);
        assert!(
            !said.contains("merge") && !said.contains("develop"),
            "develop exists: {develop_exists}: cleanup claims a comparison:\n{said}"
        );
    }
}

/// Give the phase branch two commits beyond [`GONE_BASE`], recreated at the fork, and
/// delete the first one's object: the base exists and its commits cannot be counted.
fn break_the_count(case: &Case) {
    let fork = case.tip();
    let tree = format!("{fork}^{{tree}}");
    let child = |parent: &str| {
        git(
            &case.root,
            &["commit-tree", "-p", parent, "-m", "work", &tree],
        )
    };
    let lost = child(&fork);
    let branch = format!("refs/heads/{}", case.branch());
    git(&case.root, &["update-ref", &branch, &child(&lost)]);
    git(&case.root, &["branch", GONE_BASE, &fork]);
    let (dir, file) = lost.split_at(2);
    fs::remove_file(case.root.join(".git/objects").join(dir).join(file)).unwrap();
}

/// A merge check that fails for another reason keeps today's text: the branch's history
/// has a hole, or the base is a ref to an object the repository lacks, which git answers
/// neither "yes" nor "no" for.
#[test]
fn cleanup_still_reports_an_unreadable_count() {
    for (phase, shape) in [(120, Shape::OnTheBranch), (121, Shape::StateOnly)] {
        for hole_in_the_branch in [true, false] {
            let case = run_whose_base_is_gone(PhaseId::new(phase), shape, true);
            if hole_in_the_branch {
                break_the_count(&case);
            } else {
                let base = case.root.join(".git/refs/heads").join(GONE_BASE);
                fs::write(base, format!("{}\n", "1".repeat(40))).unwrap();
            }
            let why = format!("{shape:?}, hole in the branch: {hole_in_the_branch}");
            let before = remains(&case);

            let out = case.cleanup();
            assert_eq!(remains(&case), before, "{why}:\n{}", text(&out));
            let line = keep_line(&case, &out);
            assert!(
                line.contains(&format!(
                    "could not be checked for commits not merged into `{GONE_BASE}` ("
                )) && !line.contains("no longer exists"),
                "{why}: {line}"
            );
            assert!(!text(&out).contains("discard"), "{}", text(&out));
        }
    }
}

/// D-13.5: a dead start's worktree is `discard`'s to remove, and discard refuses while the
/// base is gone, so the line says to recreate the base first. Carried out, it works.
#[test]
fn cleanup_sends_a_dead_start_to_discard_after_the_base_is_recreated() {
    for (phase, shape) in [(122, Shape::OnTheBranch), (123, Shape::Detached)] {
        let case = run_whose_base_is_gone(PhaseId::new(phase), shape, false);
        let before = remains(&case);

        let out = case.cleanup();
        assert_eq!(remains(&case), before, "{shape:?}:\n{}", text(&out));
        let line = keep_line(&case, &out);
        let recreate = line.find(&format!("`git branch {GONE_BASE} <commit>`"));
        let discard = line.find(&format!("`devflow discard --phase {phase}`"));
        assert!(
            recreate.is_some() && recreate < discard,
            "{shape:?}: the line does not name the base's recreation before discard: {line}"
        );
        assert!(
            line.contains(&format!("the base branch `{GONE_BASE}` no longer exists"))
                && !line.contains("unless you name it")
                && !line.contains("--delete-unmerged-branch"),
            "{shape:?}: {line}"
        );

        recreate_the_base_as_told(&case, &out, &case.tip());
        if shape == Shape::Detached {
            git(&case.worktree(), &["checkout", "-q", &case.branch()]);
        }
        let out = case.discard(&[]);
        assert_eq!(
            remains(&case),
            (None, None, false),
            "{shape:?}: (branch, state, worktree):\n{}",
            text(&out)
        );
    }
}

/// D-13.5, review R2: a branch only a registry entry names is compared with the project's
/// base. Once that base is gone the sweep keeps the branch, which holds a commit nothing
/// else does, says so and how to go on, and does not fail; carried out, the advice lets it
/// delete the branch. Control: with the base there and one commit behind, it says nothing.
#[test]
fn the_sweep_says_when_the_projects_base_is_gone() {
    for develop_exists in [true, false] {
        let case = Case::new(PhaseId::new(124));
        git(&case.root, &["checkout", "-q", "-b", &case.branch()]);
        git(&case.root, &["commit", "-q", "--allow-empty", "-m", "work"]);
        git(&case.root, &["checkout", "-q", "main"]);
        devflow_core::registry::register_in(&case.home.cache_dir(), &case.root, case.phase)
            .expect("register the phase");
        if !develop_exists {
            git(&case.root, &["branch", "-q", "-D", "develop"]);
        }
        let tip = case.tip();

        let out = case.cleanup();
        assert_eq!(case.tip(), tip, "the branch moved:\n{}", text(&out));
        assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
        if develop_exists {
            assert!(
                !text(&out).contains(&case.branch()),
                "control: an unmerged branch is passed over without a line:\n{}",
                text(&out)
            );
            continue;
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        let line = stderr
            .lines()
            .find(|line| line.contains(&case.branch()))
            .unwrap_or_else(|| panic!("no stderr line names the branch:\n{}", text(&out)));
        for fragment in [
            "of phase 124",
            "cannot be checked for a merge, because the project's base `develop` no longer exists",
            "`git branch develop <commit>`",
            "run `devflow cleanup` again",
        ] {
            assert!(
                line.contains(fragment),
                "the line lacks {fragment:?}: {line}"
            );
        }
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("removed nothing; kept 1 "),
            "the summary does not count the kept branch:\n{}",
            text(&out)
        );

        git(&case.root, &["branch", "develop", &tip]);
        let out = case.cleanup();
        assert_eq!(
            case.tip_of(&case.branch()),
            None,
            "the recreated base did not let the sweep finish:\n{}",
            text(&out)
        );
        assert!(out.status.success(), "cleanup failed:\n{}", text(&out));
    }
}
