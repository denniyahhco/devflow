//! `devflow start`'s refusals over work an earlier run left (52.1 D-09.1, D-10, D-11):
//! `start` has no `--force`, removes nothing, and names `devflow discard --phase N`
//! for a leftover phase worktree or branch. Every refusal comes from one guard sequence
//! (D-12, D-26): live, finished, incomplete, unloadable, orphan gate files, leftovers.

mod common;

use common::HermeticPath;
use devflow_core::phase_id::PhaseId;
use devflow_core::test_support::write_executable;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

/// The phase every test here starts; the fixture pre-bakes its CONTEXT.md and PLAN.md.
const PHASE: u32 = 12;

/// A fake agent that reports success, so a start that launches reaches a gate.
const SUCCESS_AGENT: &str = "#!/bin/sh\nprintf 'DEVFLOW_RESULT: {\"status\":\"success\"}\\n'\n";

fn git(root: &Path, args: &[&str]) -> Output {
    let output = devflow_core::test_support::git_command(root)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {args:?} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn git_stdout(root: &Path, args: &[&str]) -> String {
    String::from_utf8_lossy(&git(root, args).stdout)
        .trim()
        .to_string()
}

/// A repository on `develop` with phase 12's GSD context and a project config, as a real
/// GSD project has.
fn init_repo(root: &Path) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "tag.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["checkout", "-q", "-b", "develop"]);
    fs::write(root.join("README.md"), "base\n").unwrap();
    let dir = root.join(".planning/phases/12-test");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("12-CONTEXT.md"), "ctx\n").unwrap();
    fs::write(dir.join("12-01-PLAN.md"), "plan\n").unwrap();
    fs::write(
        root.join(".planning/config.json"),
        "{\n  \"workflow\": {\n    \"auto_advance\": false\n  }\n}\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "base"]);
}

/// `feature/phase-12` with one commit not merged into `develop`; `develop` stays checked out.
fn seed_unmerged_phase_branch(root: &Path) -> String {
    let branch = phase_branch();
    git(root, &["checkout", "-q", "-b", &branch]);
    fs::write(root.join("initial.txt"), "initial phase work\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "initial phase work"]);
    git(root, &["checkout", "-q", "develop"]);
    branch
}

fn phase_branch() -> String {
    format!("feature/phase-{}", PhaseId::new(PHASE).padded())
}

/// `branch`'s tip, or `None` when it does not exist.
fn branch_tip(root: &Path, branch: &str) -> Option<String> {
    let out = devflow_core::test_support::git_command(root)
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

struct FakeBin {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

fn fake_codex() -> FakeBin {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("codex");
    write_executable(&path, SUCCESS_AGENT);
    let path = dir.path().to_path_buf();
    FakeBin { _dir: dir, path }
}

/// `devflow start --phase 12 --agent codex --mode supervise` plus `extra` over `root`, with
/// its exit status left to the caller. A reaper is bound before the launch, so a start
/// that does launch has its run ended when the test ends.
fn start_phase(
    home: &common::HermeticHome,
    root: &Path,
    extra: &[&str],
) -> (Output, common::LaunchedRunReaper) {
    start_in_mode(home, root, "supervise", extra)
}

/// [`start_phase`] in `mode`.
fn start_in_mode(
    home: &common::HermeticHome,
    root: &Path,
    mode: &str,
    extra: &[&str],
) -> (Output, common::LaunchedRunReaper) {
    let reaper = common::LaunchedRunReaper::for_home(home, root, PhaseId::new(PHASE));
    let fake_bin = fake_codex();
    let parent = std::env::var_os("PATH").unwrap_or_default();
    let output = common::hermetic_devflow(home)
        .args(["start", "--phase", &PHASE.to_string()])
        .args(["--agent", "codex", "--mode", mode])
        .args(extra)
        .arg(root)
        .hermetic_path(format!(
            "{}:{}",
            fake_bin.path.display(),
            parent.to_string_lossy()
        ))
        .env("DEVFLOW_TEST_ROOT", root)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", "60")
        .current_dir(root)
        .output()
        .expect("run devflow start");
    (output, reaper)
}

/// Wait until phase 12's run settles at a gate or a stop, so the reaper ends a quiet run.
fn wait_for_settled(root: &Path) {
    for _ in 0..400 {
        if let Ok(state) = devflow_core::workflow::load_state(root, PhaseId::new(PHASE))
            && (state.gate_pending || state.stopped)
        {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("timed out waiting for phase {PHASE} to settle (gate or stop)");
}

fn combined(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr)
}

/// Assert `start` refused, named `devflow discard --phase 12`, offered no `--force` and no
/// raw delete, and wrote no run state.
fn assert_refused_naming_discard(root: &Path, out: &Output) {
    let text = combined(out);
    assert!(
        !out.status.success(),
        "start over a leftover must refuse: {text}"
    );
    assert!(
        text.contains(&format!("devflow discard --phase {PHASE}")),
        "refusal does not name discard: {text}"
    );
    assert!(
        !text.contains("--force"),
        "the refusal offers --force: {text}"
    );
    assert!(
        !text.contains("git branch -D"),
        "the refusal offers a raw branch delete: {text}"
    );
    assert!(
        !devflow_core::workflow::state_path(root, PhaseId::new(PHASE)).exists(),
        "a refused start leaves no run state: {text}"
    );
}

/// 52.1 D-11: `start` has no `--force`; clap rejects it as an unknown argument.
#[test]
fn start_rejects_the_removed_force_flag() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);

    let (out, _reaper) = start_phase(&home, root, &["--force"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains("unexpected argument '--force'"),
        "force accepted: exit {:?}\n{}",
        out.status.code(),
        combined(&out)
    );
}

/// 52.1 D-09.1, D-10: a phase worktree with no run state makes `start` refuse naming
/// `devflow discard --phase N`; the worktree and its unmerged branch are left as they were.
#[test]
fn start_over_a_leftover_worktree_names_discard() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    let branch = seed_unmerged_phase_branch(root);
    let wt = root.join(".worktrees/phase-12");
    devflow_core::worktree::add(root, &wt, &branch, &branch, false).unwrap();
    fs::write(wt.join("uncommitted.txt"), "work in progress\n").unwrap();
    let tip = branch_tip(root, &branch).expect("premise: the branch exists");

    let (out, _reaper) = start_phase(&home, root, &[]);
    assert_refused_naming_discard(root, &out);
    let text = combined(&out);
    assert!(
        wt.join("uncommitted.txt").is_file(),
        "the worktree and its uncommitted file are left: {text}"
    );
    assert_eq!(
        branch_tip(root, &branch).as_deref(),
        Some(tip.as_str()),
        "branch tip moved: {text}"
    );
}

/// 52.1 D-09.1, D-10: the `--no-worktree` arm: a phase branch with no run state makes
/// `start` refuse naming `devflow discard --phase N`, with the branch at its tip and the
/// primary checkout still on `develop`.
#[test]
fn start_no_worktree_over_a_leftover_branch_names_discard() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    let branch = seed_unmerged_phase_branch(root);
    let tip = branch_tip(root, &branch).expect("premise: the branch exists");

    let (out, _reaper) = start_phase(&home, root, &["--no-worktree"]);
    assert_refused_naming_discard(root, &out);
    let text = combined(&out);
    assert_eq!(
        branch_tip(root, &branch).as_deref(),
        Some(tip.as_str()),
        "branch tip moved: {text}"
    );
    assert_eq!(
        git_stdout(root, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "develop",
        "a refused start leaves the primary checkout on its branch: {text}"
    );
}

/// How far behind the base the checkout `start --no-worktree` runs from is: past the
/// removed check's 50-commit refusal.
const COMMITS_BEHIND: usize = 51;

/// 52.1 D-24: `start --no-worktree` from a branch more than 50 commits behind the base
/// succeeds with no "behind" warning, and cuts the phase branch from the base: its tip is
/// the base's tip, not the checkout's (control: the two tips differ).
#[test]
fn start_no_worktree_far_behind_the_base_cuts_the_branch_from_the_base() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    git(root, &["branch", "behind"]);
    for n in 0..COMMITS_BEHIND {
        git(
            root,
            &["commit", "-q", "--allow-empty", "-m", &format!("base {n}")],
        );
    }
    git(root, &["checkout", "-q", "behind"]);
    let base_tip = branch_tip(root, "develop").expect("premise: the base exists");
    let checkout_tip = branch_tip(root, "behind").expect("premise: the checkout's branch");
    assert_ne!(
        base_tip, checkout_tip,
        "control: the checkout is not at the base's tip"
    );
    assert_eq!(
        git_stdout(root, &["rev-list", "--count", "behind..develop"]),
        COMMITS_BEHIND.to_string(),
        "premise: the checkout is {COMMITS_BEHIND} commits behind the base"
    );

    let (out, _reaper) = start_phase(&home, root, &["--no-worktree"]);
    let text = combined(&out);
    assert!(
        out.status.success(),
        "start refused as too far behind the base: {text}"
    );
    assert!(
        !text.contains("commits ahead"),
        "start printed the removed behind-the-base warning: {text}"
    );
    assert_eq!(
        branch_tip(root, &phase_branch()).as_deref(),
        Some(base_tip.as_str()),
        "branch tip differs from base: {text}"
    );
    wait_for_settled(root);
}

/// Save phase 12's state in `root`, as `edit` leaves it over a fresh one.
fn save_phase_state(root: &Path, edit: impl FnOnce(&mut devflow_core::state::State)) {
    let mut state = devflow_core::state::State::new(
        PhaseId::new(PHASE),
        devflow_core::state::AgentKind::Codex,
        devflow_core::mode::Mode::Supervise,
        root.to_path_buf(),
    );
    edit(&mut state);
    devflow_core::workflow::save_state(&state).expect("save the planted state");
}

/// Phase 12's state file bytes; the state must exist.
fn state_bytes(root: &Path) -> Vec<u8> {
    fs::read(devflow_core::workflow::state_path(
        root,
        PhaseId::new(PHASE),
    ))
    .expect("read the state file")
}

/// Assert `start` refused, offered no `--force`, and left phase 12's state file with
/// `before`'s bytes; returns the refusal text.
fn assert_refused_leaving_the_state(root: &Path, out: &Output, before: &[u8]) -> String {
    let text = combined(out);
    assert!(
        !text.contains("--force"),
        "the refusal offers --force: {text}"
    );
    assert_eq!(
        state_bytes(root),
        before,
        "a refused start changed the state file: {text}"
    );
    text
}

/// 52.1 D-09.1: `start` over a finished run refuses, says the phase finished and names
/// the close-out and `devflow cleanup` (#643); the state is left byte-identical.
#[test]
fn start_refuses_a_finished_phase_naming_close_out_and_cleanup() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    save_phase_state(root, |state| {
        state.verification_baseline_captured = true;
        state.finished = true;
    });
    let before = state_bytes(root);

    let (out, _reaper) = start_phase(&home, root, &[]);
    assert!(
        !out.status.success(),
        "finished phase restarted: {}",
        combined(&out)
    );
    let text = assert_refused_leaving_the_state(root, &out, &before);
    assert!(
        text.contains("finished") && text.contains("close the phase out"),
        "the refusal does not say the phase finished and name the close-out: {text}"
    );
    assert!(
        text.contains("remove its run with `devflow cleanup`"),
        "refusal does not name cleanup: {text}"
    );
}

/// 52.1 D-09.1: `start` over an incomplete run refuses and names
/// `devflow resume --phase N`; the state is left byte-identical.
#[test]
fn start_refuses_an_incomplete_phase_naming_resume() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    save_phase_state(root, |state| {
        state.verification_baseline_captured = true;
        state.stage = devflow_core::stage::Stage::Code;
    });
    let before = state_bytes(root);

    let (out, _reaper) = start_phase(&home, root, &[]);
    assert!(
        !out.status.success(),
        "an incomplete phase restarted: {}",
        combined(&out)
    );
    let text = assert_refused_leaving_the_state(root, &out, &before);
    assert!(
        text.contains(&format!("devflow resume --phase {PHASE}")),
        "the incomplete-run refusal does not name resume: {text}"
    );
}

/// Bytes no state deserializes.
const UNLOADABLE_STATE: &[u8] = b"{ this is not a state";

/// 52.1 D-20: a state file that does not load makes `start` refuse naming
/// `devflow discard --phase N`; the file stays as it was and no copy of it is written.
#[test]
fn start_refuses_an_unloadable_state_naming_discard_and_leaves_it_in_place() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    let state_file = devflow_core::workflow::state_path(root, PhaseId::new(PHASE));
    fs::create_dir_all(state_file.parent().unwrap()).unwrap();
    fs::write(&state_file, UNLOADABLE_STATE).unwrap();

    let (out, _reaper) = start_phase(&home, root, &[]);
    assert!(
        !out.status.success(),
        "start replaced an unloadable state: {}",
        combined(&out)
    );
    let text = assert_refused_leaving_the_state(root, &out, UNLOADABLE_STATE);
    assert!(
        text.contains(&format!("devflow discard --phase {PHASE}")),
        "the unloadable-state refusal does not name discard: {text}"
    );
    let copies: Vec<String> = fs::read_dir(root.join(".devflow"))
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("unloadable-state-"))
        .collect();
    assert!(
        copies.is_empty(),
        "a copy of the state was written: {copies:?}\n{text}"
    );
}

/// 52.1 D-20: a state that only a killed `start`'s reservation left (it never prepared
/// the run) counts as no run, so `start` proceeds and prepares a new one.
#[test]
fn start_proceeds_over_a_reservation_only_state() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    save_phase_state(root, |state| {
        assert!(
            !state.verification_baseline_captured,
            "premise: a fresh state is reservation-only"
        );
    });

    let (out, _reaper) = start_phase(&home, root, &[]);
    let text = combined(&out);
    assert!(
        out.status.success(),
        "start refused a reservation-only state: {text}"
    );
    let state = devflow_core::workflow::load_state(root, PhaseId::new(PHASE))
        .expect("the new run's state loads");
    assert!(
        state.verification_baseline_captured,
        "the start did not prepare a new run over the reservation: {text}"
    );
    wait_for_settled(root);
}

/// D-09a: gate files with no run make `start` refuse naming `devflow discard --phase N`;
/// the gate file is left in place and no run state is written.
#[test]
fn start_refuses_orphan_gate_files_naming_discard() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    let gate = devflow_core::gates::Gates::open_gate(
        root,
        PhaseId::new(PHASE),
        devflow_core::stage::Stage::Code,
        devflow_core::gates::GateKind::StageFailure,
        "planted orphan Code gate",
    )
    .expect("plant an orphan gate");

    let (out, _reaper) = start_phase(&home, root, &[]);
    assert_refused_naming_discard(root, &out);
    assert!(
        gate.path.is_file(),
        "the orphan gate file was removed: {}",
        combined(&out)
    );
}

/// `devflow resume --phase 12` over `root`, with the fake agent on `PATH` and a reaper
/// bound before it, so a resume that does launch has its run ended when the test ends.
fn resume_phase(
    home: &common::HermeticHome,
    root: &Path,
    extra: &[&str],
) -> (Output, common::LaunchedRunReaper) {
    let reaper = common::LaunchedRunReaper::for_home(home, root, PhaseId::new(PHASE));
    let fake_bin = fake_codex();
    let parent = std::env::var_os("PATH").unwrap_or_default();
    let output = common::hermetic_devflow(home)
        .args(["resume", "--phase", &PHASE.to_string()])
        .args(extra)
        .arg(root)
        .hermetic_path(format!(
            "{}:{}",
            fake_bin.path.display(),
            parent.to_string_lossy()
        ))
        .env("DEVFLOW_TEST_ROOT", root)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", "60")
        .current_dir(root)
        .output()
        .expect("run devflow resume");
    (output, reaper)
}

/// Assert a refusal names only verbs that exist: no `--force` and no removed `recover`.
fn assert_no_removed_verb(text: &str) {
    assert!(
        !text.contains("--force"),
        "the refusal offers --force: {text}"
    );
    assert!(
        !text.contains("devflow recover"),
        "the refusal names the removed recover: {text}"
    );
}

/// 52.1 D-09.1: `resume` over a finished run refuses, saying the phase finished and
/// naming the close-out and `devflow cleanup`, not `start`; the state is left
/// byte-identical.
#[test]
fn resume_refuses_a_finished_run_naming_close_out_or_discard() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    save_phase_state(root, |state| {
        state.verification_baseline_captured = true;
        state.finished = true;
    });
    let before = state_bytes(root);

    let (out, _reaper) = resume_phase(&home, root, &[]);
    let text = combined(&out);
    assert!(
        !out.status.success(),
        "resume relaunched a finished run: {text}"
    );
    assert_eq!(
        state_bytes(root),
        before,
        "a refused resume changed the state: {text}"
    );
    assert_no_removed_verb(&text);
    assert!(
        text.contains("close the phase out"),
        "the refusal does not name the close-out: {text}"
    );
    assert!(
        text.contains("remove its run with `devflow cleanup`"),
        "the refusal does not name cleanup: {text}"
    );
    assert!(
        !text.contains("devflow start"),
        "the refusal names start, which refuses a finished phase: {text}"
    );
}

/// Restrictive verbs, through the binary: `resume --reviews` on a run stopped in Code is
/// refused before any write, naming why and the plain resume, even with a REVIEWS.md.
#[test]
fn resume_reviews_on_a_run_stopped_in_code_is_refused() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    fs::write(
        root.join(".planning/phases/12-test/12-REVIEWS.md"),
        "# reviews\n",
    )
    .unwrap();
    save_phase_state(root, |state| {
        state.verification_baseline_captured = true;
        state.stage = devflow_core::stage::Stage::Code;
        state.stopped = true;
        state.stop_reason = Some("stopped via `devflow stop`".to_string());
    });
    let before = state_bytes(root);

    let (out, _reaper) = resume_phase(&home, root, &["--reviews"]);
    let text = combined(&out);
    assert!(
        !out.status.success()
            && text.contains("halted after Plan")
            && text.contains(&format!("devflow resume --phase {PHASE}")),
        "resume --reviews on a run stopped in Code was not refused naming why: {text}"
    );
    assert_eq!(
        state_bytes(root),
        before,
        "a refused resume --reviews changed the state: {text}"
    );
}

/// 52.1 D-09.1: `resume` with no run state refuses, naming `devflow start --phase N`,
/// and writes no state.
#[test]
fn resume_with_no_state_names_start() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);

    let (out, _reaper) = resume_phase(&home, root, &[]);
    let text = combined(&out);
    assert!(
        !out.status.success(),
        "resume with no state succeeded: {text}"
    );
    assert_no_removed_verb(&text);
    assert!(
        text.contains(&format!("devflow start --phase {PHASE}")),
        "the refusal does not name start: {text}"
    );
    assert!(
        !devflow_core::workflow::state_path(root, PhaseId::new(PHASE)).exists(),
        "a refused resume wrote a state: {text}"
    );
}

/// Every file under `root`'s `.devflow/` with its bytes, sorted by path; empty when the
/// directory does not exist.
fn devflow_tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, base, out);
            } else {
                let bytes = fs::read(&path).unwrap_or_default();
                out.push((path.strip_prefix(base).unwrap().to_path_buf(), bytes));
            }
        }
    }
    let mut files = Vec::new();
    let dir = root.join(".devflow");
    walk(&dir, &dir, &mut files);
    files.sort();
    files
}

/// `.devflow/`'s files and every ref in `root`, the two things a start writes.
fn repo_snapshot(root: &Path) -> (Vec<(PathBuf, Vec<u8>)>, String) {
    (devflow_tree(root), git_stdout(root, &["for-each-ref"]))
}

/// Every ref, every worktree and phase 12's state file, the things a refused real start
/// must leave as they were. Not [`repo_snapshot`]: a real start claims the phase's holder
/// under `.devflow/` before it resolves the base, so that differs after a correct refusal.
fn start_snapshot(root: &Path) -> (String, String, Option<Vec<u8>>) {
    (
        git_stdout(root, &["for-each-ref"]),
        git_stdout(root, &["worktree", "list", "--porcelain"]),
        fs::read(devflow_core::workflow::state_path(
            root,
            PhaseId::new(PHASE),
        ))
        .ok(),
    )
}

/// 52.1 D-26: `start --dry-run` over a finished phase prints the refusal a real
/// `start` prints, and fails as it does.
#[test]
fn a_dry_run_over_a_finished_phase_prints_starts_refusal() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    save_phase_state(root, |state| {
        state.verification_baseline_captured = true;
        state.finished = true;
    });

    let (real, _reaper) = start_phase(&home, root, &[]);
    assert!(
        !real.status.success(),
        "premise: start refuses a finished phase: {}",
        combined(&real)
    );
    let (dry, _dry_reaper) = start_phase(&home, root, &["--dry-run"]);
    assert!(
        !dry.status.success(),
        "dry run text differs from start: the dry run passed a phase start refuses\n\
         start:\n{}\ndry run:\n{}",
        combined(&real),
        combined(&dry)
    );
    assert_eq!(
        String::from_utf8_lossy(&dry.stderr),
        String::from_utf8_lossy(&real.stderr),
        "dry run text differs from start"
    );
}

/// 52.1 D-26: a dry run that passes writes nothing: `.devflow/` and every ref are as
/// they were. Control: a real start over the same repository changes both.
#[test]
fn a_dry_run_writes_nothing() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);

    let before = repo_snapshot(root);
    let (dry, _dry_reaper) = start_phase(&home, root, &["--dry-run"]);
    assert!(
        dry.status.success(),
        "premise: the dry run passes: {}",
        combined(&dry)
    );
    let after = repo_snapshot(root);
    assert_eq!(
        after.0,
        before.0,
        "dry run wrote under .devflow/: {}",
        combined(&dry)
    );
    assert_eq!(after.1, before.1, "dry run wrote a ref: {}", combined(&dry));

    let (real, _reaper) = start_phase(&home, root, &[]);
    // Rule case 3 (#376): the real start follows its run to the Validate gate the
    // succeeding fake agent reaches (exit 0, the gate line as its one stdout line).
    let shown_real = combined(&real);
    let (code, line) = common::follow_to_a_stop(&home, root, &PHASE.to_string(), real, None);
    assert_eq!(
        code, 0,
        "control: a real start launches: {line}\n{shown_real}"
    );
    assert!(
        line.starts_with(&format!("phase {PHASE}: waiting at its validate gate — ")),
        "control: a real start launches: {line}\n{shown_real}"
    );
    wait_for_settled(root);
    let started = repo_snapshot(root);
    assert_ne!(
        started.0, before.0,
        "control: a real start wrote no .devflow/ file"
    );
    assert_ne!(started.1, before.1, "control: a real start wrote no ref");
}

/// `devflow start --phase 12 --agent codex --mode supervise` plus `extra` over `root`,
/// with `path` after the fake service manager on `PATH` and `envs` set.
fn start_phase_on_path(
    home: &common::HermeticHome,
    root: &Path,
    extra: &[&str],
    path: &std::ffi::OsStr,
    envs: &[(&str, &str)],
) -> (Output, common::LaunchedRunReaper) {
    let reaper = common::LaunchedRunReaper::for_home(home, root, PhaseId::new(PHASE));
    let mut command = common::hermetic_devflow(home);
    command
        .args(["start", "--phase", &PHASE.to_string()])
        .args(["--agent", "codex", "--mode", "supervise"])
        .args(extra)
        .arg(root)
        .hermetic_path(path)
        .env("DEVFLOW_TEST_ROOT", root)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", "60")
        .current_dir(root);
    for (key, value) in envs {
        command.env(key, value);
    }
    let output = command.output().expect("run devflow start");
    (output, reaper)
}

/// A `PATH` dir holding only a `git` link: no agent binary.
fn git_only_dir() -> tempfile::TempDir {
    let parent = std::env::var_os("PATH").unwrap_or_default();
    let git = std::env::split_paths(&parent)
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file())
        .expect("git on PATH");
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(git, dir.path().join("git")).unwrap();
    dir
}

/// Assert `dry` failed with `real`'s stderr, naming `check` when it did not.
fn assert_same_refusal(check: &str, real: &Output, dry: &Output) {
    assert!(
        !real.status.success(),
        "premise: start refuses on the {check}: {}",
        combined(real)
    );
    assert!(
        !dry.status.success(),
        "the {check} text differs: the dry run passed what start refuses\nstart:\n{}\ndry run:\n{}",
        combined(real),
        combined(dry)
    );
    assert_eq!(
        String::from_utf8_lossy(&dry.stderr),
        String::from_utf8_lossy(&real.stderr),
        "the {check} text differs between the dry run and start"
    );
}

/// 52.1 D-27: with no agent binary on `PATH`, the dry run refuses as `start` does.
#[test]
fn a_dry_run_refuses_a_missing_agent_binary_like_start() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    let path_dir = git_only_dir();

    let path = path_dir.path().as_os_str();
    let (real, _reaper) = start_phase_on_path(&home, root, &[], path, &[]);
    let (dry, _dry_reaper) = start_phase_on_path(&home, root, &["--dry-run"], path, &[]);
    assert_same_refusal("agent binary check", &real, &dry);
    assert!(
        String::from_utf8_lossy(&dry.stderr).contains("agent binary `codex` not found"),
        "the agent binary check text is missing: {}",
        combined(&dry)
    );
}

/// 52.1 D-27: a configured base that is not a local branch refuses the dry run as it
/// refuses `start`.
#[test]
fn a_dry_run_refuses_an_unresolvable_base_like_start() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    let fake_bin = fake_codex();
    let parent = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", fake_bin.path.display(), parent.to_string_lossy());
    let envs = [("DEVFLOW_BASE_BRANCH", "nonexistent-base-xyz")];

    let (real, _reaper) = start_phase_on_path(&home, root, &[], path.as_ref(), &envs);
    let (dry, _dry_reaper) = start_phase_on_path(&home, root, &["--dry-run"], path.as_ref(), &envs);
    assert_same_refusal("base resolution", &real, &dry);
    assert!(
        String::from_utf8_lossy(&dry.stderr).contains("nonexistent-base-xyz"),
        "the base resolution text does not name the base: {}",
        combined(&dry)
    );
}

/// 52.1 D-27: a dry run that passes prints one line naming every start check it skipped.
#[test]
fn a_dry_run_names_every_check_it_skipped() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);

    let (dry, _reaper) = start_phase(&home, root, &["--dry-run"]);
    let text = combined(&dry);
    assert!(dry.status.success(), "premise: the dry run passes: {text}");
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("not checked"))
        .collect();
    assert_eq!(lines.len(), 1, "no one skipped-checks line: {text}");
    for check in [
        "base currency",
        "phase reachability",
        "CONTEXT.md",
        "PLAN.md",
    ] {
        assert!(
            lines[0].contains(check),
            "the skipped line does not name {check}: {}",
            lines[0]
        );
    }
}

/// A dir holding one success-reporting stub per program in `programs`.
fn fake_agents(programs: &[&str]) -> FakeBin {
    let dir = tempfile::tempdir().unwrap();
    for program in programs {
        let path = dir.path().join(program);
        write_executable(&path, SUCCESS_AGENT);
    }
    let path = dir.path().to_path_buf();
    FakeBin { _dir: dir, path }
}

/// `devflow start --phase 12 --mode supervise` plus `args` over `root`, with stubs of
/// `programs` on the hermetic `PATH`.
fn start_with_agents(
    home: &common::HermeticHome,
    root: &Path,
    programs: &[&str],
    args: &[&str],
) -> (Output, common::LaunchedRunReaper) {
    let reaper = common::LaunchedRunReaper::for_home(home, root, PhaseId::new(PHASE));
    let fake_bin = fake_agents(programs);
    let parent = std::env::var_os("PATH").unwrap_or_default();
    let output = common::hermetic_devflow(home)
        .args([
            "start",
            "--phase",
            &PHASE.to_string(),
            "--mode",
            "supervise",
        ])
        .args(args)
        .arg(root)
        .hermetic_path(format!(
            "{}:{}",
            fake_bin.path.display(),
            parent.to_string_lossy()
        ))
        .env("DEVFLOW_TEST_ROOT", root)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", "60")
        .current_dir(root)
        .output()
        .expect("run devflow start");
    (output, reaper)
}

/// Whether the fake service manager launched any unit for `home`.
fn no_unit_started(home: &common::HermeticHome) -> bool {
    !common::entries_under(&home.service_bin())
        .iter()
        .any(|path| path.extension().is_some_and(|ext| ext == "pid"))
}

/// Assert `out` refused naming `agent` and `devflow_ask`, not as a missing binary, and
/// that no unit started.
fn assert_refused_without_registration(home: &common::HermeticHome, out: &Output, agent: &str) {
    let text = combined(out);
    assert!(
        !out.status.success(),
        "start with {agent} must refuse: {text}"
    );
    assert!(
        text.contains(agent) && text.contains("devflow_ask"),
        "the refusal does not name {agent} and devflow_ask: {text}"
    );
    assert!(
        !text.contains("not found — is it installed?"),
        "the missing-binary refusal fired first for {agent}: {text}"
    );
    assert!(
        no_unit_started(home),
        "a unit was started for {agent}: {text}"
    );
}

/// Operator answers (2) and OD-2: `start` refuses antigravity,
/// with its program stubbed so only the ask check can refuse, before any unit
/// starts.
#[test]
fn start_refuses_an_agent_without_an_ask_registration() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    let (out, _reaper) = start_with_agents(&home, root, &["agy"], &["--agent", "antigravity"]);
    assert_refused_without_registration(&home, &out, "antigravity");
}

/// Operator answer (2): a fallback agent without a registration is refused at `start`
/// (`validate_fallback_agent`), before any unit starts.
#[test]
fn start_refuses_a_fallback_agent_without_an_ask_registration() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    let (out, _reaper) = start_with_agents(
        &home,
        root,
        &["codex", "agy"],
        &["--agent", "codex", "--fallback-agent", "antigravity"],
    );
    assert_refused_without_registration(&home, &out, "antigravity");
}

/// The text of `start --reviews`'s refusal when the phase's REVIEWS.md is missing.
const REVIEWS_REFUSAL: &str = "--reviews needs the phase's review file";

/// D-04 (#250): `start --reviews` probes the base the run forks from, not the primary
/// checkout: a REVIEWS.md only in the primary checkout's working tree is refused, before
/// any run state, worktree or phase branch exists.
#[test]
fn start_reviews_with_the_reviews_file_only_in_the_primary_checkout_is_refused() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    fs::write(
        root.join(".planning/phases/12-test/12-REVIEWS.md"),
        "reviews\n",
    )
    .unwrap();

    let (out, _reaper) = start_phase(&home, root, &["--reviews"]);
    let text = combined(&out);
    assert!(
        !out.status.success(),
        "start --reviews accepted a REVIEWS.md the base does not have: {text}"
    );
    assert!(
        text.contains("12-REVIEWS.md") && text.contains("`develop`"),
        "the refusal does not name 12-REVIEWS.md and the base: {text}"
    );
    assert!(
        !devflow_core::workflow::state_path(root, PhaseId::new(PHASE)).exists(),
        "a refused start --reviews left run state: {text}"
    );
    assert!(
        !root.join(".worktrees/phase-12").exists(),
        "a refused start --reviews created a worktree: {text}"
    );
    assert_eq!(
        branch_tip(root, &phase_branch()),
        None,
        "a refused start --reviews created the phase branch: {text}"
    );
}

/// D-04 control: a REVIEWS.md committed on the base is accepted even when the primary
/// checkout's working tree lacks it, and the run's Plan reaches the agent as the reviews
/// pass. Asserted on the agent's argv, not the state: the flag is spent once Plan
/// completes, which the stub agent does at once.
#[test]
fn start_reviews_with_the_reviews_file_only_on_the_base_is_accepted() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    git(root, &["branch", "before-reviews"]);
    fs::write(
        root.join(".planning/phases/12-test/12-REVIEWS.md"),
        "reviews\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "reviews"]);
    git(root, &["checkout", "-q", "before-reviews"]);
    assert!(
        !root.join(".planning/phases/12-test/12-REVIEWS.md").exists(),
        "premise: the primary checkout lacks the REVIEWS.md"
    );

    let agents = tempfile::tempdir().unwrap();
    let argv_file = agents.path().join("codex-argv");
    write_executable(
        &agents.path().join("codex"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n{}",
            argv_file.display(),
            SUCCESS_AGENT.trim_start_matches("#!/bin/sh\n")
        ),
    );
    let parent = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", agents.path().display(), parent.to_string_lossy());

    let (out, _reaper) = start_phase_on_path(&home, root, &["--reviews"], path.as_ref(), &[]);
    let text = combined(&out);
    assert!(
        out.status.success() && !text.contains(REVIEWS_REFUSAL),
        "start --reviews refused a REVIEWS.md that is on the base: {text}"
    );
    wait_for_settled(root);
    let argv = fs::read_to_string(&argv_file).unwrap_or_default();
    assert!(
        argv.contains(&format!("plan-phase.md for phase {PHASE} --reviews")),
        "start --reviews did not run Plan as a reviews pass: {argv}"
    );
}

/// D-04 (F02): `start --reviews` accepts only `.planning/phases/NN-<slug>/NN-REVIEWS.md`
/// on the base: a REVIEWS.md elsewhere under the phase directory, or one named for a plan
/// rather than the phase, is refused before any run state, worktree or phase branch exists.
#[test]
fn start_reviews_with_only_lookalike_reviews_files_on_the_base_is_refused() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    let dir = root.join(".planning/phases/12-test");
    fs::create_dir_all(dir.join("archive")).unwrap();
    fs::write(dir.join("archive/old-REVIEWS.md"), "old reviews\n").unwrap();
    fs::write(dir.join("01-REVIEWS.md"), "plan reviews\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "lookalike reviews"]);

    let (out, _reaper) = start_phase(&home, root, &["--reviews"]);
    let text = combined(&out);
    assert!(
        !out.status.success() && text.contains(REVIEWS_REFUSAL),
        "start --reviews accepted lookalike REVIEWS.md files on the base: {text}"
    );
    assert!(
        !devflow_core::workflow::state_path(root, PhaseId::new(PHASE)).exists(),
        "a refused start --reviews left run state: {text}"
    );
    assert!(
        !root.join(".worktrees/phase-12").exists(),
        "a refused start --reviews created a worktree: {text}"
    );
    assert_eq!(
        branch_tip(root, &phase_branch()),
        None,
        "a refused start --reviews created the phase branch: {text}"
    );
}

/// D-13 (F01): the #285 warning comes after every refusal, so a refused start, here a
/// `--reviews` start whose REVIEWS.md is only in the primary checkout, in a repo whose
/// ignore rules lack GSD's derived files, prints none.
#[test]
fn a_refused_start_prints_no_gitignore_warning() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    fs::write(
        root.join(".planning/phases/12-test/12-REVIEWS.md"),
        "reviews\n",
    )
    .unwrap();

    let (out, _reaper) = start_phase(&home, root, &["--reviews"]);
    let text = combined(&out);
    assert!(
        !out.status.success() && text.contains(REVIEWS_REFUSAL),
        "premise: start --reviews is refused: {text}"
    );
    assert!(
        !text.contains(".gitignore"),
        "a refused start printed the .gitignore warning: {text}"
    );
}

/// D-13 (F03): an accepted start reads the ignore rules of the tree the run forks (its
/// worktree, from the base), so a `.gitignore` only in the primary checkout's working
/// tree does not silence the warning.
#[test]
fn start_warns_about_gsd_derived_files_from_the_run_checkout() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    fs::write(
        root.join(".gitignore"),
        ".planning/state.json\n.planning/milestone.lock\n",
    )
    .unwrap();

    let (out, _reaper) = start_phase(&home, root, &[]);
    let text = combined(&out);
    assert!(
        out.status.success(),
        "premise: the start is accepted: {text}"
    );
    wait_for_settled(root);
    let to_add: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.contains("add these lines to .gitignore"))
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .map(str::trim)
        .collect();
    assert_eq!(
        to_add,
        [".planning/state.json", ".planning/milestone.lock"],
        "start read the primary checkout's .gitignore, not the run's tree: {text}"
    );
}

/// D-04, 52.1 D-27: of the base's tree the dry run reads only the planning config (56
/// D-10), so with `--reviews` it names the REVIEWS.md check among those it skips. Without
/// the flag its line is the one below, which says which tip that config was read from.
#[test]
fn dry_run_with_reviews_names_the_reviews_check_as_not_checked() {
    let not_checked_line = |extra: &[&str]| {
        let home = common::HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        init_repo(root);
        let (dry, _reaper) = start_phase(&home, root, extra);
        let text = combined(&dry);
        assert!(dry.status.success(), "premise: the dry run passes: {text}");
        let line = text
            .lines()
            .find(|line| line.contains("not checked by the dry run"))
            .unwrap_or_else(|| panic!("no skipped-checks line: {text}"))
            .to_string();
        (line, text)
    };

    let (line, out) = not_checked_line(&["--dry-run", "--reviews"]);
    assert!(
        line.contains("REVIEWS.md check on `develop`"),
        "the dry run did not say it skips the REVIEWS.md check: {out}"
    );
    let (plain, _) = not_checked_line(&["--dry-run"]);
    assert_eq!(
        plain,
        "not checked by the dry run: base currency (`develop` against its remote; the \
         planning config was read from the local `develop`, which was not brought up to date \
         first), phase reachability (phase 12 on `develop`), and the CONTEXT.md/PLAN.md checks on \
         `develop`; a real start runs them after these checks",
        "without --reviews the skipped-checks line changed"
    );
}

/// [`init_repo`] with a second local branch `other`: `develop` and `other` each have one
/// commit the other lacks, both carry phase 12, and `develop` stays checked out.
fn init_repo_with_other(root: &Path) {
    init_repo(root);
    git(root, &["checkout", "-q", "-b", "other"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "on other"]);
    git(root, &["checkout", "-q", "develop"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "on develop"]);
    assert_ne!(
        branch_tip(root, "other"),
        branch_tip(root, "develop"),
        "premise: the two bases are on different commits"
    );
}

/// [`start_phase`] with `envs` set over it.
fn start_phase_with_env(
    home: &common::HermeticHome,
    root: &Path,
    extra: &[&str],
    envs: &[(&str, &str)],
) -> (Output, common::LaunchedRunReaper) {
    let fake_bin = fake_codex();
    let parent = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", fake_bin.path.display(), parent.to_string_lossy());
    start_phase_on_path(home, root, extra, path.as_ref(), envs)
}

/// The base note's lines on `out`'s stderr.
fn base_notes(out: &Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|line| line.starts_with("note: ") && line.contains("forks from"))
        .map(str::to_string)
        .collect()
}

/// The one base note a run forked from `base` prints, with `source` as its source.
fn base_note(base: &str, source: &str) -> String {
    format!("note: the run forks from `{base}` and is measured against it (source: `{source}`)")
}

/// Assert `out` launched phase 12 from `base`'s tip and recorded `base` in its state.
fn assert_forked_from(root: &Path, out: &Output, base: &str) {
    let text = combined(out);
    assert!(out.status.success(), "start was refused: {text}");
    let tip = branch_tip(root, base).expect("premise: the base exists");
    assert_eq!(
        branch_tip(root, &phase_branch()).as_deref(),
        Some(tip.as_str()),
        "the phase branch is not at `{base}`'s commit: {text}"
    );
    let state = devflow_core::workflow::load_state(root, PhaseId::new(PHASE))
        .expect("the run's state loads");
    assert_eq!(
        state.base_branch.as_deref(),
        Some(base),
        "the state records another base: {text}"
    );
}

/// D-12, D-13: `--base other` forks this run from `other`, records it, and names it and
/// the flag in the note, with `devflow.toml` untouched. Control: without the flag the
/// same start forks from `develop`, although `other` is the checked-out branch.
#[test]
fn start_base_forks_from_the_named_branch() {
    const TOML: &str = "# mine\ncapture_retention = 3\n";
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_other(root);
    fs::write(root.join("devflow.toml"), TOML).unwrap();

    let (out, _reaper) = start_phase(&home, root, &["--base", "other"]);
    assert_forked_from(root, &out, "other");
    assert_eq!(base_notes(&out), [base_note("other", "--base")]);
    assert_eq!(
        fs::read_to_string(root.join("devflow.toml")).unwrap(),
        TOML,
        "--base changed devflow.toml"
    );
    wait_for_settled(root);

    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_other(root);
    git(root, &["checkout", "-q", "other"]);
    let (out, _reaper) = start_phase(&home, root, &[]);
    assert_forked_from(root, &out, "develop");
    wait_for_settled(root);
}

/// D-12: `--base` decides the fork of a `--no-worktree` run too.
#[test]
fn start_base_with_no_worktree_forks_from_the_named_branch() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_other(root);

    let (out, _reaper) = start_phase(&home, root, &["--no-worktree", "--base", "other"]);
    assert_forked_from(root, &out, "other");
    assert_eq!(
        git_stdout(root, &["symbolic-ref", "--short", "HEAD"]),
        phase_branch(),
        "a --no-worktree run is not in the primary checkout"
    );
    wait_for_settled(root);
}

/// D-13 (review R9): `--base develop` over another configured base still says where the
/// base came from. Control: `develop` with no flag and no configured base prints no note.
#[test]
fn start_base_develop_names_its_source() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_other(root);
    fs::write(root.join("devflow.toml"), "base_branch = \"other\"\n").unwrap();

    let (out, _reaper) = start_phase(&home, root, &["--base", "develop"]);
    assert_forked_from(root, &out, "develop");
    assert_eq!(base_notes(&out), [base_note("develop", "--base")]);
    wait_for_settled(root);

    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_other(root);
    let (out, _reaper) = start_phase(&home, root, &[]);
    assert_forked_from(root, &out, "develop");
    assert_eq!(base_notes(&out), [""; 0], "the default base printed a note");
    wait_for_settled(root);
}

/// D-12: `--dry-run --base other` names `other` as the base its skipped checks would
/// read, and creates no branch, worktree or state.
#[test]
fn dry_run_with_base_names_the_flags_branch() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_other(root);
    let before = repo_snapshot(root);

    let (dry, _reaper) = start_phase(&home, root, &["--dry-run", "--base", "other"]);
    let text = combined(&dry);
    assert!(dry.status.success(), "the dry run was refused: {text}");
    let line = text
        .lines()
        .find(|line| line.contains("not checked by the dry run"))
        .unwrap_or_else(|| panic!("no skipped-checks line: {text}"));
    assert!(
        line.contains("phase 12 on `other`") && !line.contains("`develop`"),
        "the preview does not name the flag's branch: {line}"
    );
    assert_eq!(repo_snapshot(root), before, "the dry run wrote: {text}");
    assert!(
        !root.join(".worktrees").exists(),
        "the dry run created a worktree: {text}"
    );
}

/// D-12: a valid `--base` is neither refused nor warned about over a bad base in the
/// environment or in `devflow.toml`, with a leftover phase worktree too, where the guards
/// name the base `discard` falls back to over that value (WR-03, #655). Control: without the flag each setup is refused over that value. A
/// `devflow.toml` that does not parse is a broken file, not a bad base, and is refused
/// whatever the flag says.
#[test]
fn start_base_is_silent_about_bad_values_it_outranks() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_other(root);
    fs::write(root.join("devflow.toml"), "base_branch = \"main\"\n").unwrap();
    let both: &[(&str, &str)] = &[("DEVFLOW_BASE_BRANCH", "main")];
    let file_only: &[(&str, &str)] = &[("DEVFLOW_BASE_BRANCH", "")];
    let assert_silent = |case: &str, out: &Output| {
        let text = combined(out);
        for bad in ["main`", "DEVFLOW_BASE_BRANCH", "base_branch", "invalid"] {
            assert!(!text.contains(bad), "{case}: start names {bad:?}: {text}");
        }
    };
    let assert_refused_over_main = |case: &str, out: &Output, source: &str| {
        let text = combined(out);
        assert!(
            !out.status.success()
                && text.contains(&format!("{source}: base branch `main` is the production")),
            "control, {case}: start did not refuse the bad base: {text}"
        );
    };

    for (case, envs, source) in [
        ("environment and file", both, "DEVFLOW_BASE_BRANCH"),
        ("file only", file_only, "devflow.toml `base_branch`"),
    ] {
        let (out, _reaper) = start_phase_with_env(&home, root, &[], envs);
        assert_refused_over_main(case, &out, source);
        let (dry, _reaper) =
            start_phase_with_env(&home, root, &["--dry-run", "--base", "other"], envs);
        assert!(dry.status.success(), "{case}: {}", combined(&dry));
        assert_silent(case, &dry);
    }

    let wt = root.join(".worktrees/phase-12");
    devflow_core::worktree::add(root, &wt, &phase_branch(), "develop", true).unwrap();
    for (case, envs, source) in [
        ("leftover, both", both, "DEVFLOW_BASE_BRANCH"),
        (
            "leftover, file only",
            file_only,
            "devflow.toml `base_branch`",
        ),
    ] {
        let (out, _reaper) = start_phase_with_env(&home, root, &[], envs);
        assert_refused_over_main(case, &out, source);
        let (out, _reaper) = start_phase_with_env(&home, root, &["--base", "other"], envs);
        assert_refused_naming_discard(root, &out);
        assert!(
            combined(&out).contains("not merged into the project's base `develop`"),
            "{case}: the refusal does not name the base discard falls back to: {}",
            combined(&out)
        );
        assert_silent(case, &out);
    }
    git(
        root,
        &["worktree", "remove", "--force", wt.to_str().unwrap()],
    );
    git(root, &["branch", "-q", "-D", &phase_branch()]);

    fs::write(root.join("devflow.toml"), "base_branch = \"main\n").unwrap();
    let (out, _reaper) = start_phase(&home, root, &["--base", "other"]);
    let text = combined(&out);
    assert!(
        !out.status.success() && text.contains("devflow.toml"),
        "start accepted a devflow.toml that does not parse: {text}"
    );
    assert_eq!(branch_tip(root, &phase_branch()), None, "{text}");

    fs::write(root.join("devflow.toml"), "base_branch = \"main\"\n").unwrap();
    let (out, _reaper) = start_phase_with_env(&home, root, &["--base", "other"], both);
    assert_forked_from(root, &out, "other");
    assert_silent("a real start", &out);
    wait_for_settled(root);
}

/// WR-03 (#655): over a leftover, `start --base other` names the base `devflow discard`
/// then compares with, which is the project's and not the flag's, whichever source sets it.
/// Control: the leftover has no commit beyond `other`, and `discard` still refuses it.
#[test]
fn start_base_over_a_leftover_names_the_base_discard_uses() {
    for (toml, project_base) in [(None, "develop"), (Some("trunk"), "trunk")] {
        for mode in FORK_MODES {
            let home = common::HermeticHome::new();
            let repo = tempfile::tempdir().unwrap();
            let root = repo.path();
            init_repo_with_other(root);
            git(root, &["branch", "trunk", "develop"]);
            if let Some(base) = toml {
                fs::write(
                    root.join("devflow.toml"),
                    format!("base_branch = \"{base}\"\n"),
                )
                .unwrap();
            }
            git(root, &["branch", &phase_branch(), "other"]);

            let extra = [mode, &["--base", "other"]].concat();
            let (out, _reaper) = start_phase(&home, root, &extra);
            assert_refused_naming_discard(root, &out);
            let named = format!("not merged into the project's base `{project_base}`");
            let refusal = combined(&out);
            assert!(
                refusal.contains(&named) && !refusal.contains("`other`"),
                "{toml:?}, {mode:?}: {refusal}"
            );

            let discard = common::hermetic_devflow(&home)
                .args(["discard", "--phase", &PHASE.to_string()])
                .arg(root)
                .env("DEVFLOW_TEST_ROOT", root)
                .current_dir(root)
                .output()
                .expect("run devflow discard");
            let text = combined(&discard);
            assert!(
                !discard.status.success()
                    && text.contains(&format!("1 commit not merged into `{project_base}`")),
                "{toml:?}, {mode:?}: discard compared with another base: {text}"
            );
        }
    }
}

/// D-12, T-56-14, T-56-15: `--base` passes the checks of a configured base. Production
/// under any spelling, an empty or flag-shaped name, a revision and a missing branch are
/// refused, each with its own text naming `--base`, by the start and its dry run alike,
/// with every ref, worktree and state as it was.
#[test]
fn start_base_refuses_what_a_configured_base_refuses() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_other(root);
    git(root, &["branch", "main"]);
    let commit = branch_tip(root, "other").expect("premise: other exists");
    let snapshot = || {
        (
            git_stdout(root, &["for-each-ref"]),
            git_stdout(root, &["worktree", "list", "--porcelain"]),
            devflow_core::workflow::state_path(root, PhaseId::new(PHASE)).exists(),
        )
    };
    let before = snapshot();
    let not_local =
        |name: &str| format!("base branch `{name}` (from --base) is not a local branch");

    for (value, expected) in [
        (
            "main",
            "--base: base branch `main` is the production branch".to_string(),
        ),
        ("", "--base: base branch is empty".to_string()),
        ("-x", "--base: base branch `-x` begins with `-`".to_string()),
        (commit.as_str(), not_local(&commit)),
        ("refs/heads/main", not_local("refs/heads/main")),
        ("missing", not_local("missing")),
        (
            "other~1",
            "base branch `other~1` (from --base) is not a well-formed branch name".to_string(),
        ),
    ] {
        let flag = format!("--base={value}");
        let (real, _reaper) = start_phase(&home, root, &[&flag]);
        let text = combined(&real);
        assert!(!real.status.success(), "{flag} was accepted: {text}");
        assert!(
            text.contains(&expected),
            "{flag}: the refusal does not say {expected:?}: {text}"
        );
        let (dry, _reaper) = start_phase(&home, root, &["--dry-run", &flag]);
        assert_same_refusal("--base check", &real, &dry);
        assert_eq!(snapshot(), before, "{flag}: a refused start wrote: {text}");
    }
}

/// D-12: `start`'s refusals keep their order: the run guards answer before the check that
/// the base is a local branch, for a finished phase and for a leftover branch.
#[test]
fn run_guards_refuse_before_the_base_check() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    seed_unmerged_phase_branch(root);
    let (out, _reaper) = start_phase(&home, root, &["--base", "missing"]);
    assert_refused_naming_discard(root, &out);
    assert!(
        !combined(&out).contains("is not a local branch"),
        "the base check answered before the leftover guard: {}",
        combined(&out)
    );

    save_phase_state(root, |state| {
        state.verification_baseline_captured = true;
        state.finished = true;
    });
    let before = state_bytes(root);
    let (out, _reaper) = start_phase(&home, root, &["--base", "missing"]);
    let text = assert_refused_leaving_the_state(root, &out, &before);
    assert!(
        !out.status.success() && text.contains("phase 12 finished"),
        "the finished phase was not the refusal: {text}"
    );
    assert!(
        !text.contains("missing"),
        "the base check answered before the finished guard: {text}"
    );
}

/// D-12: `resume` keeps the recorded base and has no `--base`; clap rejects it.
#[test]
fn resume_has_no_base_flag() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);

    let (out, _reaper) = resume_phase(&home, root, &["--base", "develop"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains("unexpected argument '--base'"),
        "resume accepted --base: {}",
        combined(&out)
    );
}

/// [`init_repo`] whose one plan needs a human, so an auto run that gets past `start`'s
/// checks parks at its Plan gate and launches no agent. `config` replaces the base's
/// `.planning/config.json`; `None` removes it.
fn init_repo_with_config(root: &Path, config: Option<&str>) {
    init_repo(root);
    fs::write(
        root.join(".planning/phases/12-test/12-01-PLAN.md"),
        "---\nphase: 12\nplan: 01\n---\n\n<task type=\"checkpoint:human-action\">\n</task>\n",
    )
    .unwrap();
    commit_config(root, config);
}

/// Commit `config` as the checked-out branch's `.planning/config.json`, or its removal.
fn commit_config(root: &Path, config: Option<&str>) {
    let path = root.join(".planning/config.json");
    match config {
        Some(text) => fs::write(path, text).unwrap(),
        None => fs::remove_file(path).unwrap(),
    }
    git(root, &["add", "-A", ".planning"]);
    git(root, &["commit", "-q", "-m", "planning config"]);
}

/// [`start_phase`] in auto mode.
fn start_auto(
    home: &common::HermeticHome,
    root: &Path,
    extra: &[&str],
) -> (Output, common::LaunchedRunReaper) {
    start_in_mode(home, root, "auto", extra)
}

/// The `error: ` line `out` ended with.
fn error_line(out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    stderr
        .lines()
        .find(|line| line.starts_with("error: "))
        .unwrap_or_else(|| panic!("no error line: {stderr}"))
        .to_string()
}

/// Assert `out` launched phase 12 from `develop` and its run parked on the plan that needs
/// a human, so nothing about the planning config stopped it.
fn assert_started_and_parked(home: &common::HermeticHome, root: &Path, out: Output) {
    let shown = combined(&out);
    let (_, line) = common::follow_to_a_stop(home, root, &PHASE.to_string(), out, None);
    assert!(
        branch_tip(root, &phase_branch()).is_some(),
        "the start made no phase branch: {line}\n{shown}"
    );
    wait_for_settled(root);
    common::assert_parked_on_a_human_only_plan(root, PhaseId::new(PHASE));
}

/// D-10: an auto start, real or dry, refuses a base whose tip has no planning config, one
/// that does not parse and one that is not an object. It names the base, where its name
/// came from and `devflow init`, and leaves nothing behind. Control: with `{}` on the base
/// the same start launches.
#[test]
fn start_auto_refuses_a_base_without_a_usable_config() {
    for (config, what) in [
        (None, "has no `.planning/config.json`"),
        (Some("not json\n"), "does not parse"),
        (Some("[]\n"), "is not a JSON object"),
    ] {
        let home = common::HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        init_repo_with_config(root, config);

        let before = repo_snapshot(root);
        let (dry, _dry_reaper) = start_auto(&home, root, &["--dry-run"]);
        assert_eq!(
            repo_snapshot(root),
            before,
            "{config:?}: the refused dry run wrote: {}",
            combined(&dry)
        );
        let before = start_snapshot(root);
        let (real, _reaper) = start_auto(&home, root, &[]);
        for (run, out) in [("dry run", &dry), ("start", &real)] {
            let text = combined(out);
            assert!(
                !out.status.success(),
                "{config:?}: the {run} was not refused: {text}"
            );
            for part in [what, "`develop`", "built-in default", "`devflow init`"] {
                assert!(
                    text.contains(part),
                    "{config:?}: the {run}'s refusal does not say {part:?}: {text}"
                );
            }
            assert!(
                !text.contains(&root.display().to_string()),
                "{config:?}: the {run}'s refusal holds an absolute path: {text}"
            );
        }
        // The refusals alone: a real start also warns that it could not check the remote.
        assert_eq!(
            error_line(&dry),
            error_line(&real),
            "{config:?}: the dry run and the start refuse in different words"
        );
        let after = start_snapshot(root);
        assert_eq!(after, before, "{config:?}: the refused start wrote");
        assert_eq!(after.2, None, "{config:?}: the refused start left a state");
        assert!(
            !root.join(".worktrees").exists(),
            "{config:?}: the refused start left a worktree directory"
        );
    }

    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_config(root, Some("{}\n"));
    let (dry, _dry_reaper) = start_auto(&home, root, &["--dry-run"]);
    assert!(
        dry.status.success(),
        "control: a base with a config was refused by the dry run: {}",
        combined(&dry)
    );
    let (real, _reaper) = start_auto(&home, root, &[]);
    assert_started_and_parked(&home, root, real);
}

/// D-10: in supervise mode the same finding is one note on stderr, for the dry run too, and
/// the run starts.
#[test]
fn start_supervise_notes_an_unusable_config_and_starts() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_config(root, None);

    let (dry, _dry_reaper) = start_phase(&home, root, &["--dry-run"]);
    let (real, _reaper) = start_phase(&home, root, &[]);
    for (run, out) in [("dry run", &dry), ("start", &real)] {
        let text = combined(out);
        assert!(out.status.success(), "the {run} was refused: {text}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        let notes: Vec<&str> = stderr
            .lines()
            .filter(|line| line.contains(".planning/config.json"))
            .collect();
        assert_eq!(notes.len(), 1, "the {run} did not print one note: {text}");
        for part in ["note: ", "`develop`", "built-in default", "`devflow init`"] {
            assert!(
                notes[0].contains(part),
                "the {run}'s note does not say {part:?}: {}",
                notes[0]
            );
        }
    }
    assert!(
        branch_tip(root, &phase_branch()).is_some(),
        "the start made no phase branch: {}",
        combined(&real)
    );
    wait_for_settled(root);
}

/// D-10, D-13.1, T-56-26: the config that counts is the one on the forked commit. One that
/// is only in the primary checkout's working tree and on a tag named like the base does not
/// pass. A config the remote base has does, for a real start, which brings the base up to
/// date first; the dry run reads the local tip and refuses.
#[test]
fn the_config_is_read_from_the_forked_commit() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_config(root, None);
    git(root, &["checkout", "-q", "-b", "elsewhere"]);
    commit_config(root, Some("{}\n"));
    git(root, &["tag", "develop"]);
    git(root, &["checkout", "-q", "develop", "--"]);
    fs::write(root.join(".planning/config.json"), "{}\n").unwrap();
    let before = start_snapshot(root);
    let (dry, _dry_reaper) = start_auto(&home, root, &["--dry-run"]);
    let (real, _reaper) = start_auto(&home, root, &[]);
    for out in [&dry, &real] {
        let text = combined(out);
        assert!(
            !out.status.success() && text.contains("has no `.planning/config.json`"),
            "a config the forked commit lacks was accepted: {text}"
        );
    }
    assert_eq!(start_snapshot(root), before, "the refused start wrote");

    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "-q", "--bare"]);
    init_repo_with_config(root, None);
    commit_config(root, Some("{}\n"));
    let url = remote.path().display().to_string();
    git(root, &["remote", "add", "origin", &url]);
    git(root, &["push", "-q", "origin", "develop"]);
    git(root, &["reset", "-q", "--hard", "HEAD~1"]);
    // A start fast-forwards the base only while no checkout holds it.
    git(root, &["checkout", "-q", "-b", "elsewhere"]);
    let (dry, _dry_reaper) = start_auto(&home, root, &["--dry-run"]);
    assert!(
        !dry.status.success() && combined(&dry).contains("has no `.planning/config.json`"),
        "the dry run did not read the local tip: {}",
        combined(&dry)
    );
    let (real, _reaper) = start_auto(&home, root, &[]);
    assert_started_and_parked(&home, root, real);
}

/// D-10: a config git cannot read is not taken as a good one: an auto start, real or dry,
/// refuses with git's error, and not as if the file were missing.
#[test]
fn start_auto_refuses_a_config_git_cannot_read() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo_with_config(root, Some("{}\n"));
    let blob = git_stdout(root, &["rev-parse", "develop:.planning/config.json"]);
    let (dir, file) = blob.split_at(2);
    fs::remove_file(root.join(".git/objects").join(dir).join(file)).unwrap();
    let before = start_snapshot(root);

    let (dry, _dry_reaper) = start_auto(&home, root, &["--dry-run"]);
    let (real, _reaper) = start_auto(&home, root, &[]);
    for out in [&dry, &real] {
        let refusal = error_line(out);
        for part in ["could not be read: git show", "`develop`", "`devflow init`"] {
            assert!(refusal.contains(part), "no {part:?}: {refusal}");
        }
    }
    assert_eq!(start_snapshot(root), before, "the refused start wrote");
}

/// A repository on `main` with phase 12 and a config, and no local `develop`.
fn init_repo_without_develop(root: &Path) {
    init_repo(root);
    git(root, &["branch", "-q", "-m", "develop", "main"]);
}

/// D-11: with no local `develop` and no other base named, `start` and its dry run refuse
/// before the currency check, naming `devflow init`, and leave nothing. The remote does
/// have a `develop` this clone never fetched, so a fetch would show.
#[test]
fn start_refuses_a_missing_develop_before_anything_else() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "-q", "--bare"]);
    init_repo_without_develop(root);
    git(
        root,
        &[
            "push",
            "-q",
            remote.path().to_str().unwrap(),
            "main:develop",
        ],
    );
    git(
        root,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );

    let before = repo_snapshot(root);
    let (dry, _dry_reaper) = start_phase(&home, root, &["--dry-run"]);
    assert_eq!(
        repo_snapshot(root),
        before,
        "the refused dry run wrote: {}",
        combined(&dry)
    );
    let before = start_snapshot(root);
    let (real, _reaper) = start_phase(&home, root, &[]);
    assert_same_refusal("missing develop", &real, &dry);
    let refusal = error_line(&real);
    assert!(
        refusal.contains("`develop`") && refusal.contains("`devflow init`"),
        "the refusal does not name the base and the fix: {refusal}"
    );
    let after = start_snapshot(root);
    assert_eq!(after, before, "the refused start wrote");
    assert_eq!(after.2, None, "the refused start left a state");
    assert!(
        !root.join(".worktrees").exists() && !root.join(".git/FETCH_HEAD").exists(),
        "the refused start left a worktree directory or fetched"
    );
}

/// D-11: in a clone where only origin has `develop`, both refusals name the command that
/// makes it, and once that command has run the dry run passes.
#[test]
fn start_names_the_remote_develop_when_it_exists() {
    let home = common::HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let upstream = dir.path().join("upstream");
    fs::create_dir(&upstream).unwrap();
    init_repo(&upstream);
    git(&upstream, &["checkout", "-q", "-b", "main"]);
    git(dir.path(), &["clone", "-q", "upstream", "clone"]);
    let root = &dir.path().join("clone");
    assert_eq!(
        branch_tip(root, "develop"),
        None,
        "premise: a local develop"
    );

    let before = start_snapshot(root);
    let (dry, _dry_reaper) = start_phase(&home, root, &["--dry-run"]);
    let (real, _reaper) = start_phase(&home, root, &[]);
    assert_same_refusal("missing develop", &real, &dry);
    assert_eq!(start_snapshot(root), before, "the refused start wrote");
    let refusal = error_line(&real);
    let command = refusal
        .split('`')
        .find(|part| part.starts_with("git branch "))
        .unwrap_or_else(|| panic!("the refusal names no git branch command: {refusal}"));
    assert_eq!(command, "git branch develop refs/remotes/origin/develop");

    git(root, &command.split(' ').skip(1).collect::<Vec<_>>());
    let (dry, _dry_reaper) = start_phase(&home, root, &["--dry-run"]);
    assert!(
        dry.status.success(),
        "the dry run refuses after the command it named: {}",
        combined(&dry)
    );
}

/// Finding 8 of #658: a base that the flag, the variable or `devflow.toml` names and that is
/// no local branch gets a `git branch` command only when this clone has the branch from
/// origin, and that command then works. Otherwise git would refuse the command, so none is
/// printed. Neither is one for a name that is no branch at all.
#[test]
fn a_named_base_that_origin_lacks_gets_no_command_that_fails() {
    let dir = tempfile::tempdir().unwrap();
    let upstream = dir.path().join("upstream");
    fs::create_dir(&upstream).unwrap();
    init_repo(&upstream);
    git(&upstream, &["branch", "there"]);
    for source in ["--base", "DEVFLOW_BASE_BRANCH", "devflow.toml"] {
        let home = common::HermeticHome::new();
        let name = source.trim_start_matches('-');
        let root = &dir.path().join(name);
        git(dir.path(), &["clone", "-q", "upstream", name]);
        let fake_bin = fake_codex();
        let parent = std::env::var_os("PATH").unwrap_or_default();
        let path = format!("{}:{}", fake_bin.path.display(), parent.to_string_lossy());
        let dry_run = |base: &str| {
            let (mut args, mut variable) = (vec!["--dry-run"], "");
            match source {
                "--base" => args.extend(["--base", base]),
                "DEVFLOW_BASE_BRANCH" => variable = base,
                _ => {
                    let line = format!("base_branch = \"{base}\"\n");
                    fs::write(root.join("devflow.toml"), line).unwrap();
                }
            }
            let envs = [("DEVFLOW_BASE_BRANCH", variable)];
            start_phase_on_path(&home, root, &args, path.as_ref(), &envs).0
        };

        for base in ["absent", "HEAD", "origin/there", "refs/heads/develop"] {
            let out = dry_run(base);
            let refusal = error_line(&out);
            assert!(!out.status.success(), "{source}, {base}: {refusal}");
            assert!(!refusal.contains("`git "), "{source}, {base}: {refusal}");
            for part in [
                &format!("base branch `{base}` (from {source}"),
                &format!("no branch `origin/{base}`"),
                "Name a local branch",
                "fetch",
            ] {
                assert!(refusal.contains(part), "{source}, no {part:?}: {refusal}");
            }
        }

        let out = dry_run("there");
        let refusal = error_line(&out);
        assert!(!out.status.success(), "{source}: {refusal}");
        let command = refusal.split('`').find(|part| part.starts_with("git "));
        let command = command.unwrap_or_else(|| panic!("{source}: no command in {refusal}"));
        git(root, &command.split(' ').skip(1).collect::<Vec<_>>());
        let out = dry_run("there");
        assert!(out.status.success(), "{source}: {}", combined(&out));
    }
}

/// D-11: a directory that is not a git work tree gets its own refusal, not the base's, from
/// a real start and a dry run, and neither leaves a `.devflow/` there. Control: a real
/// start refused in a repository does leave one, so its absence says the check came first.
#[test]
fn start_refuses_a_directory_that_is_not_a_work_tree() {
    let home = common::HermeticHome::new();
    let plain = tempfile::tempdir().unwrap();
    let root = plain.path();
    for extra in [&[][..], &["--dry-run"][..]] {
        let (out, _reaper) = start_phase(&home, root, extra);
        let text = combined(&out);
        assert!(
            !out.status.success() && text.contains("not a git work tree"),
            "{extra:?}: no work-tree refusal: {text}"
        );
        assert!(
            !text.contains("`develop`"),
            "{extra:?}: the base was judged outside a repository: {text}"
        );
        assert!(
            !root.join(".devflow").exists(),
            "{extra:?}: the refused start left a .devflow/: {text}"
        );
    }

    let repo = tempfile::tempdir().unwrap();
    init_repo_without_develop(repo.path());
    let (out, _reaper) = start_phase(&home, repo.path(), &[]);
    assert!(
        !out.status.success() && repo.path().join(".devflow").exists(),
        "control: a start refused in a repository left no .devflow/: {}",
        combined(&out)
    );
}

/// D-11: a git that cannot run is not read as a directory without git: `start` and its dry
/// run say that they could not tell, and leave nothing.
#[test]
fn start_says_when_git_cannot_be_run() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    let no_git = fake_codex();
    for extra in [&[][..], &["--dry-run"][..]] {
        let (out, _reaper) = start_phase_on_path(&home, root, extra, no_git.path.as_os_str(), &[]);
        let refusal = error_line(&out);
        assert!(
            refusal.contains("could not tell whether") && !refusal.contains("is not a git"),
            "{extra:?}: {refusal}"
        );
        assert!(
            !root.join(".devflow").exists(),
            "{extra:?}: the refused start left a .devflow/: {refusal}"
        );
    }
}

/// Make git run `script` as `root`'s `post-checkout` hook, from a directory outside the
/// repository; the hook lasts as long as the returned directory.
fn set_post_checkout_hook(root: &Path, script: &str) -> tempfile::TempDir {
    let hooks = tempfile::tempdir().unwrap();
    write_executable(
        &hooks.path().join("post-checkout"),
        &format!("#!/bin/sh\n{script}\n"),
    );
    git(
        root,
        &["config", "core.hooksPath", hooks.path().to_str().unwrap()],
    );
    hooks
}

/// The two fork modes of `start`, as extra arguments.
const FORK_MODES: [&[&str]; 2] = [&["--no-worktree"], &[]];

/// WR-01 (#655): git reports a failing `post-checkout` hook, such as git-lfs's where
/// `git-lfs` is not installed, after it created the branch and the worktree, and again on
/// the undo's own checkout. The refused start still leaves neither behind, says so, puts
/// the checkout back, and the next start is not refused as a leftover.
#[test]
fn a_start_refused_by_a_failing_checkout_hook_leaves_nothing_behind() {
    for mode in FORK_MODES {
        let home = common::HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        init_repo(root);
        let _hooks = set_post_checkout_hook(root, "exit 1");

        for attempt in ["first", "second"] {
            let (out, _reaper) = start_phase(&home, root, mode);
            let text = combined(&out);
            assert!(!out.status.success(), "{mode:?}, {attempt}: {text}");
            assert_eq!(
                branch_tip(root, &phase_branch()),
                None,
                "{mode:?}, {attempt}: the refused start left its branch: {text}"
            );
            assert!(
                !root.join(".worktrees/phase-12").exists(),
                "{mode:?}, {attempt}: the refused start left its worktree: {text}"
            );
            assert_eq!(
                git_stdout(root, &["symbolic-ref", "HEAD"]),
                "refs/heads/develop",
                "{mode:?}, {attempt}: the checkout is not back: {text}"
            );
            assert!(
                text.contains("removed the branch `feature/phase-12`")
                    && text.contains("post-checkout"),
                "{mode:?}, {attempt}: start does not say what it undid and why: {text}"
            );
            assert!(
                !text.contains("could not restore") && !text.contains("left from an earlier run"),
                "{mode:?}, {attempt}: {text}"
            );
        }
    }
}

/// WR-01 (#655): what a failing hook left in the new checkout is not lost. A branch the
/// hook committed to is kept in both modes, and a worktree it left an uncommitted file in
/// is kept with its branch; each line names `devflow discard`.
#[test]
fn a_start_refused_by_a_failing_checkout_hook_keeps_what_holds_work() {
    const COMMITS: &str = "git commit -q --allow-empty -m 'from the hook'\nexit 1";
    const WRITES: &str = "echo work > from-the-hook.txt\nexit 1";
    for (mode, script) in [
        (FORK_MODES[0], COMMITS),
        (FORK_MODES[1], COMMITS),
        (FORK_MODES[1], WRITES),
    ] {
        let home = common::HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        init_repo(root);
        // The undo's checkout must not commit too, so the hook acts on the phase branch only.
        let guard = "[ \"$(git symbolic-ref HEAD)\" = refs/heads/feature/phase-12 ] || exit 1";
        let _hooks = set_post_checkout_hook(root, &format!("{guard}\n{script}"));

        let (out, _reaper) = start_phase(&home, root, mode);
        let text = combined(&out);
        assert!(!out.status.success(), "{mode:?}: {text}");
        let tip = branch_tip(root, &phase_branch());
        assert!(
            tip.is_some(),
            "{mode:?}, {script}: the work is gone: {text}"
        );
        if script == COMMITS {
            assert_ne!(tip, branch_tip(root, "develop"), "control: {text}");
        } else {
            assert!(
                root.join(".worktrees/phase-12/from-the-hook.txt").is_file(),
                "the uncommitted file is gone: {text}"
            );
        }
        assert!(
            text.contains("start: kept the") && text.contains("devflow discard --phase 12"),
            "{mode:?}, {script}: start does not name what it left: {text}"
        );
        assert_eq!(
            git_stdout(root, &["symbolic-ref", "HEAD"]),
            "refs/heads/develop",
            "{mode:?}, {script}: {text}"
        );
    }
}

/// IN-81 (#655): where git keeps no reflog, `start` cannot tell that the branch is its own,
/// so it keeps it. It names the worktree git made with it too, and `discard` removes both.
#[test]
fn a_start_that_cannot_prove_its_branch_names_all_it_kept() {
    for mode in FORK_MODES {
        let home = common::HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        init_repo(root);
        git(root, &["config", "core.logAllRefUpdates", "false"]);
        let _hooks = set_post_checkout_hook(root, "exit 1");

        let (out, _reaper) = start_phase(&home, root, mode);
        let text = combined(&out);
        assert!(!out.status.success(), "{mode:?}: {text}");
        assert!(branch_tip(root, &phase_branch()).is_some(), "{text}");
        let kept = text.lines().find(|line| line.contains("start: kept the"));
        let kept = kept.unwrap_or_else(|| panic!("{mode:?}: nothing kept: {text}"));
        assert!(kept.contains("`feature/phase-12`"), "{mode:?}: {kept}");
        let worktree = root.join(".worktrees/phase-12");
        assert_eq!(
            kept.contains(".worktrees/phase-12"),
            worktree.exists(),
            "{mode:?}: {kept}"
        );
        assert_eq!(worktree.exists(), mode.is_empty(), "{mode:?}: {text}");
    }
}

/// WR-01 (#655): `git worktree add -b` creates the branch first, so it is left also when
/// git then cannot create the worktree. That branch is undone too.
#[test]
fn a_start_whose_worktree_cannot_be_created_leaves_no_branch() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    fs::write(root.join(".worktrees"), "a file, not a directory\n").unwrap();

    let (out, _reaper) = start_phase(&home, root, &[]);
    let text = combined(&out);
    assert!(!out.status.success(), "{text}");
    assert!(
        text.contains("Not a directory"),
        "premise: git failed to create the worktree: {text}"
    );
    assert_eq!(branch_tip(root, &phase_branch()), None, "{text}");
}

/// Control for WR-01: a `--no-worktree` start git refuses before it creates the branch,
/// over a local edit the switch would overwrite, removes nothing and keeps the edit.
#[test]
fn a_no_worktree_start_git_refuses_over_a_local_edit_changes_nothing() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    git(root, &["checkout", "-q", "-b", "elsewhere"]);
    fs::write(root.join("README.md"), "elsewhere\n").unwrap();
    git(root, &["commit", "-q", "-a", "-m", "elsewhere"]);
    fs::write(root.join("README.md"), "a local edit\n").unwrap();

    let (out, _reaper) = start_phase(&home, root, &["--no-worktree"]);
    let text = combined(&out);
    assert!(!out.status.success(), "{text}");
    assert!(
        text.contains("would be overwritten by checkout"),
        "premise: git refused the switch: {text}"
    );
    assert!(!text.contains("start: removed"), "{text}");
    assert_eq!(branch_tip(root, &phase_branch()), None, "{text}");
    assert_eq!(
        git_stdout(root, &["symbolic-ref", "HEAD"]),
        "refs/heads/elsewhere",
        "{text}"
    );
    assert_eq!(
        fs::read_to_string(root.join("README.md")).unwrap(),
        "a local edit\n"
    );
}

/// T-az5-01 (#658): a `--no-worktree` start whose base tracks a file that the checkout ignores
/// is refused naming the file, and changes nothing. Git would replace such a file without a
/// word, here the project's own settings.
#[test]
fn a_no_worktree_start_keeps_the_ignored_settings_its_base_tracks() {
    const SETTINGS: &str = "# mine\ncapture_retention = 7\n";
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    init_repo(root);
    git(root, &["checkout", "-q", "-b", "alternate"]);
    fs::write(root.join("devflow.toml"), "# theirs\n").unwrap();
    git(root, &["add", "devflow.toml"]);
    git(root, &["commit", "-q", "-m", "tracked settings"]);
    git(root, &["checkout", "-q", "develop"]);
    fs::write(root.join(".gitignore"), "devflow.toml\n.devflow/\n").unwrap();
    git(root, &["add", ".gitignore"]);
    git(root, &["commit", "-q", "-m", "ignore the settings"]);
    fs::write(root.join("devflow.toml"), SETTINGS).unwrap();
    let head = git_stdout(root, &["rev-parse", "HEAD"]);

    let (out, _reaper) = start_phase(&home, root, &["--no-worktree", "--base", "alternate"]);
    let text = combined(&out);
    assert_eq!(
        fs::read_to_string(root.join("devflow.toml")).unwrap(),
        SETTINGS,
        "start replaced the operator's settings: {text}"
    );
    assert!(!out.status.success(), "{text}");
    assert!(
        text.contains("would be overwritten by checkout") && text.contains("devflow.toml"),
        "the refusal does not name the file: {text}"
    );
    assert!(!text.contains("restored the checkout"), "{text}");
    assert_eq!(git_stdout(root, &["rev-parse", "HEAD"]), head, "{text}");
    assert_eq!(
        git_stdout(root, &["symbolic-ref", "HEAD"]),
        "refs/heads/develop",
        "{text}"
    );
    assert_eq!(branch_tip(root, &phase_branch()), None, "{text}");
}

/// WR-83 of #662: whoever follows the refusal of a base that is behind, and then runs the
/// command it names, starts from the same base, also when the `devflow.toml` that named it had
/// to go for origin's. Control: the plain command then takes `develop` without a word.
#[test]
fn the_steps_of_a_stale_base_refusal_keep_the_base() {
    let home = common::HermeticHome::new();
    let (remote, clone) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (origin, root) = (remote.path(), clone.path());
    init_repo_with_other(origin);
    git(origin, &["checkout", "-q", "other"]);
    git(root, &["clone", "-q", origin.to_str().unwrap(), "."]);
    git(root, &["branch", "develop", "refs/remotes/origin/develop"]);
    fs::write(origin.join("devflow.toml"), "capture_retention = 3\n").unwrap();
    git(origin, &["add", "devflow.toml"]);
    git(origin, &["commit", "-q", "-m", "settings"]);
    fs::write(root.join(".git/info/exclude"), "devflow.toml\n").unwrap();
    fs::write(root.join("devflow.toml"), "base_branch = \"other\"\n").unwrap();

    let (out, _reaper) = start_phase(&home, root, &[]);
    let text = combined(&out);
    assert!(!out.status.success(), "{text}");
    assert!(text.contains("yours names the base `other`"), "{text}");
    let named: Vec<_> = text.split('`').skip(1).step_by(2).collect();
    let merge = named.iter().find(|quoted| quoted.starts_with("git "));
    let words: Vec<_> = merge.unwrap().split(' ').skip(1).collect();
    fs::rename(root.join("devflow.toml"), origin.join("kept.toml")).unwrap();
    git(root, &words);
    let again = named.last().unwrap().strip_prefix("devflow start");
    let flags: Vec<_> = again.expect("no command").split_whitespace().collect();

    let not_checked = |flags: &[&str]| {
        let flags = [&["--dry-run"], flags].concat();
        let (dry, _reaper) = start_phase(&home, root, &flags);
        let text = combined(&dry);
        assert!(dry.status.success(), "{text}");
        assert!(!text.contains("commit(s) behind"), "{text}");
        let line = text.lines().find(|line| line.contains("not checked by"));
        line.unwrap().to_string()
    };
    let control = not_checked(&[]);
    assert!(control.contains("on `develop`"), "control: {control}");
    let line = not_checked(&flags);
    assert!(line.contains("on `other`"), "{again:?}: {line}");
}
