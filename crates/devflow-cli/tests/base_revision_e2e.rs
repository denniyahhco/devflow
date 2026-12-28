//! `devflow start` checks, forks from and records one commit: the one
//! `refs/heads/<base>` points to (56 D-13.1, D-14; #207, #186). Git reads a bare name as
//! a tag before a branch, and `@` as HEAD, so every fixture here puts the base branch, the
//! checked-out branch and a tag with the base's name on three different commits.

mod common;

use common::HermeticPath;
use devflow_core::phase_id::PhaseId;
use devflow_core::test_support::write_executable;
use std::fs;
use std::path::Path;
use std::process::Output;

/// The phase every test here starts.
const PHASE: u32 = 8;

/// The phase branch of [`PHASE`].
const PHASE_BRANCH: &str = "feature/phase-08";

/// A ROADMAP that names [`PHASE`], and one that does not.
const ROADMAP_WITH_PHASE: &str = "# Roadmap\n\n### Phase 8: Revision fixture\n";
const ROADMAP_WITHOUT_PHASE: &str = "# Roadmap\n\n### Phase 1: Something else\n";

const CONTEXT: &str = ".planning/phases/08-test/08-CONTEXT.md";
const PLAN: &str = ".planning/phases/08-test/08-01-PLAN.md";
const REVIEWS: &str = ".planning/phases/08-test/08-REVIEWS.md";

fn git(root: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// The commit `full_ref` points to, or `None` when there is no such ref.
fn tip(root: &Path, full_ref: &str) -> Option<String> {
    let out = devflow_core::test_support::git_command(root)
        .args(["rev-parse", "--verify", "--quiet", full_ref])
        .output()
        .expect("spawn git rev-parse");
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// A repository on `develop` with a project config and [`PHASE`]'s CONTEXT.md and PLAN.md.
fn init_repo(root: &Path) {
    git(root, &["init", "-q", "-b", "develop"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "tag.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    commit_files(
        root,
        "base",
        &[
            (CONTEXT, Some("context\n")),
            (PLAN, Some("plan\n")),
            (
                ".planning/config.json",
                Some("{\n  \"workflow\": {\n    \"auto_advance\": false\n  }\n}\n"),
            ),
        ],
    );
}

/// Commit `files` on the checked-out branch with `message`, `None` standing for a file that
/// must not be there; the new commit's id. The commit is made also when no file changes.
fn commit_files(root: &Path, message: &str, files: &[(&str, Option<&str>)]) -> String {
    for (path, text) in files {
        let path = root.join(path);
        match text {
            Some(text) => {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            None => {
                let _ = fs::remove_file(&path);
                assert!(!path.exists(), "premise: {} is gone", path.display());
            }
        }
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", message]);
    git(root, &["rev-parse", "HEAD"])
}

/// The three commits a base name could mean.
struct Collision {
    /// `refs/heads/<base>`: the one a run must use.
    branch: String,
    /// `refs/tags/<base>`.
    tag: String,
    /// `develop`, which stays checked out.
    head: String,
}

/// [`init_repo`] with a branch and a tag both named `base`, each on a commit of its own
/// holding the files given for it, and `develop` checked out on a third commit. The refs
/// are written by their full names, since `git branch` refuses to create `@`.
fn repo_with_collision(
    root: &Path,
    base: &str,
    on_branch: &[(&str, Option<&str>)],
    on_tag: &[(&str, Option<&str>)],
) -> Collision {
    init_repo(root);
    let start = git(root, &["rev-parse", "HEAD"]);
    // The messages differ, so the commits do too when both sides hold the same files.
    git(root, &["checkout", "-q", "--detach", &start]);
    let branch = commit_files(root, "on the branch", on_branch);
    git(root, &["checkout", "-q", "--detach", &start]);
    let tag = commit_files(root, "on the tag", on_tag);
    git(
        root,
        &["update-ref", &format!("refs/heads/{base}"), &branch],
    );
    git(root, &["update-ref", &format!("refs/tags/{base}"), &tag]);
    git(root, &["checkout", "-q", "develop"]);
    let head = commit_files(root, "on develop", &[]);
    assert!(
        branch != tag && branch != head && tag != head,
        "premise: branch, tag and HEAD are three commits"
    );
    Collision { branch, tag, head }
}

/// `devflow start --phase 8 --agent codex --mode supervise` plus `extra` over `root`, with
/// a fake agent that reports success. The reaper is bound before the launch.
fn start(
    home: &common::HermeticHome,
    root: &Path,
    extra: &[&str],
) -> (Output, common::LaunchedRunReaper) {
    let reaper = common::LaunchedRunReaper::for_home(home, root, PhaseId::new(PHASE));
    let agents = tempfile::tempdir().unwrap();
    write_executable(
        &agents.path().join("codex"),
        "#!/bin/sh\nprintf 'DEVFLOW_RESULT: {\"status\":\"success\"}\\n'\n",
    );
    let parent = std::env::var_os("PATH").unwrap_or_default();
    let output = common::hermetic_devflow(home)
        .args(["start", "--phase", &PHASE.to_string()])
        .args(["--agent", "codex", "--mode", "supervise"])
        .args(extra)
        .arg(root)
        .hermetic_path(format!(
            "{}:{}",
            agents.path().display(),
            parent.to_string_lossy()
        ))
        .env("DEVFLOW_TEST_ROOT", root)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", "60")
        .current_dir(root)
        .output()
        .expect("run devflow start");
    // The launch is over only when the run settles, and until then the runner needs the
    // agent this function owns.
    if output.status.success() {
        wait_for_settled(root);
    }
    (output, reaper)
}

/// Wait until the run settles at a gate or a stop, so the reaper ends a quiet run.
fn wait_for_settled(root: &Path) {
    common::wait_for(
        || {
            devflow_core::workflow::load_state(root, PhaseId::new(PHASE))
                .is_ok_and(|state| state.gate_pending || state.stopped)
        },
        std::time::Duration::from_secs(10),
        "the run to settle at a gate or a stop",
    );
}

fn combined(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr)
}

/// The commit the phase branch was created at: the oldest entry of its reflog, so a commit
/// the run makes after the fork cannot hide where it forked.
fn forked_at(root: &Path) -> Option<String> {
    let log = devflow_core::test_support::git_command(root)
        .args(["reflog", "show", "--format=%H"])
        .arg(format!("refs/heads/{PHASE_BRANCH}"))
        .output()
        .expect("spawn git reflog");
    String::from_utf8_lossy(&log.stdout)
        .lines()
        .last()
        .map(str::to_string)
}

/// The `base_fork_commit` in the run's state.
fn recorded_fork(root: &Path) -> Option<String> {
    devflow_core::workflow::load_state(root, PhaseId::new(PHASE))
        .ok()?
        .base_fork_commit
}

/// Assert a refused start left no phase branch, no phase worktree and no run state.
fn assert_nothing_created(root: &Path, text: &str) {
    assert_eq!(
        tip(root, &format!("refs/heads/{PHASE_BRANCH}")),
        None,
        "a refused start created the phase branch: {text}"
    );
    assert!(
        !root.join(".worktrees/phase-08").exists(),
        "a refused start created the phase worktree: {text}"
    );
    assert!(
        !devflow_core::workflow::state_path(root, PhaseId::new(PHASE)).exists(),
        "a refused start left run state: {text}"
    );
}

/// D-13.1, D-14 (T-56-17): with the base branch, HEAD and a tag of the base's name on three
/// commits, the phase branch is created at the branch's commit and the state records that
/// commit, for a plain name and for `@`, in both fork modes. Control: git itself reads the
/// bare name as the tag's commit, and `@` as HEAD's.
#[test]
fn the_fork_uses_the_branch_and_not_the_tag() {
    let mut wrong = Vec::new();
    for base in ["trunk", "@"] {
        for mode in [&[][..], &["--no-worktree"][..]] {
            let home = common::HermeticHome::new();
            let repo = tempfile::tempdir().unwrap();
            let root = repo.path();
            let commits = repo_with_collision(root, base, &[], &[]);
            assert_eq!(
                git(root, &["rev-parse", base]),
                if base == "@" {
                    commits.head
                } else {
                    commits.tag
                },
                "control: git reads the bare `{base}` as another commit than the branch's"
            );

            let (out, _reaper) = start(&home, root, &[&["--base", base], mode].concat());
            let text = combined(&out);
            if !out.status.success() {
                wrong.push(format!("{base} {mode:?}: refused: {text}"));
                continue;
            }
            let expected = Some(commits.branch);
            for (what, got) in [
                ("forked at", forked_at(root)),
                ("recorded", recorded_fork(root)),
            ] {
                if got != expected {
                    wrong.push(format!("{base} {mode:?}: {what} {got:?}, not {expected:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// D-14: whether the phase is on the base is read from the branch. The branch's ROADMAP
/// names the phase and the tag's does not: the start is accepted. With the two swapped it
/// is refused as not reachable, and creates nothing.
#[test]
fn reachability_reads_the_branch_and_not_the_tag() {
    let with_phase = [(".planning/ROADMAP.md", Some(ROADMAP_WITH_PHASE))];
    let without_phase = [(".planning/ROADMAP.md", Some(ROADMAP_WITHOUT_PHASE))];

    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    repo_with_collision(root, "trunk", &with_phase, &without_phase);
    let (out, _reaper) = start(&home, root, &["--base", "trunk"]);
    let text = combined(&out);
    assert!(
        out.status.success(),
        "a phase on the base branch was refused over the tag's ROADMAP: {text}"
    );

    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    repo_with_collision(root, "trunk", &without_phase, &with_phase);
    let (out, _reaper) = start(&home, root, &["--base", "trunk"]);
    let text = combined(&out);
    assert!(
        !out.status.success() && text.contains("phase 8 is not reachable from `trunk`"),
        "a phase that only the tag has was not refused, naming the base: {text}"
    );
    assert_nothing_created(root, &text);
}

/// D-14: `--reviews` looks for the phase's REVIEWS.md on the branch. A file only the tag
/// has refuses the start, which creates nothing; one only the branch has is accepted.
#[test]
fn the_reviews_check_reads_the_branch_and_not_the_tag() {
    let with_reviews = [(REVIEWS, Some("reviews\n"))];
    let without_reviews = [(REVIEWS, None)];

    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    repo_with_collision(root, "trunk", &without_reviews, &with_reviews);
    let (out, _reaper) = start(&home, root, &["--base", "trunk", "--reviews"]);
    let text = combined(&out);
    assert!(
        !out.status.success()
            && text.contains("--reviews needs the phase's review file")
            && text.contains("on `trunk`, and it is not there"),
        "a REVIEWS.md that only the tag has was not refused, naming the base: {text}"
    );
    assert_nothing_created(root, &text);

    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    repo_with_collision(root, "trunk", &with_reviews, &without_reviews);
    let (out, _reaper) = start(&home, root, &["--base", "trunk", "--reviews"]);
    let text = combined(&out);
    assert!(
        out.status.success(),
        "a REVIEWS.md on the base branch was refused: {text}"
    );
}

/// D-13, D-13.2: a run stacked on a phase branch that is checked out in its own worktree
/// starts in both fork modes, forks at that branch's tip and records it, and leaves the
/// other worktree as it was. The note says what the run is measured against and nothing
/// about merging back. Control: git refuses to check that branch out a second time.
#[test]
fn a_run_stacked_on_a_phase_branch_starts_in_both_fork_modes() {
    const BASE: &str = "feature/phase-07";
    for mode in [&[][..], &["--no-worktree"][..]] {
        let home = common::HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        init_repo(root);
        let holder = root.join(".worktrees/phase-07");
        let holder_arg = holder.to_str().unwrap();
        git(root, &["worktree", "add", "-q", "-b", BASE, holder_arg]);
        let base_tip = commit_files(&holder, "phase 7", &[("phase-07.txt", Some("work\n"))]);
        assert_ne!(
            tip(root, "refs/heads/develop").as_ref(),
            Some(&base_tip),
            "premise: phase 7 has work of its own"
        );
        let second = devflow_core::test_support::git_command(root)
            .args(["checkout", "-q", BASE])
            .output()
            .expect("spawn git checkout");
        assert!(
            !second.status.success(),
            "control: git checked `{BASE}` out while a worktree holds it"
        );

        let (out, _reaper) = start(&home, root, &[&["--base", BASE], mode].concat());
        let text = combined(&out);
        assert!(out.status.success(), "{mode:?}: refused: {text}");
        assert_eq!(
            (forked_at(root), recorded_fork(root)),
            (Some(base_tip.clone()), Some(base_tip.clone())),
            "{mode:?}: (forked at, recorded): {text}"
        );
        let notes: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("note: the run forks from"))
            .collect();
        assert_eq!(
            notes,
            [
                "note: the run forks from `feature/phase-07` and is measured against it \
              (source: `--base`)"
            ],
            "{mode:?}"
        );
        assert!(
            !text.contains("merge") && !text.contains("back into"),
            "{mode:?}: start says that work merges back: {text}"
        );
        assert_eq!(
            (
                git(&holder, &["symbolic-ref", "HEAD"]),
                git(&holder, &["rev-parse", "HEAD"]),
                git(&holder, &["status", "--porcelain"]),
            ),
            (format!("refs/heads/{BASE}"), base_tip, String::new()),
            "{mode:?}: the worktree that holds the base changed"
        );
    }
}

/// D-14, T-56-22: the remote's `trunk` moved and the remote has a tag of that name on the
/// old commit. The start fetches the branch, fast-forwards the local base, and forks from
/// and records the remote branch's tip. Control: `git fetch origin trunk` brings the tag
/// and leaves the remote-tracking ref on the old commit.
#[test]
fn a_stale_base_is_fast_forwarded_and_the_run_forks_from_its_new_tip() {
    let home = common::HermeticHome::new();
    let remote = tempfile::tempdir().unwrap();
    let remote = remote.path();
    init_repo(remote);
    git(remote, &["checkout", "-q", "-b", "trunk"]);
    let old = commit_files(remote, "old trunk", &[]);
    git(remote, &["checkout", "-q", "develop"]);

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    git(root, &["clone", "-q", remote.to_str().unwrap(), "."]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["branch", "-q", "trunk", "origin/trunk"]);

    git(remote, &["update-ref", "refs/tags/trunk", &old]);
    git(remote, &["checkout", "-q", "trunk", "--"]);
    let new = commit_files(remote, "new trunk", &[("new.txt", Some("new\n"))]);
    git(root, &["fetch", "-q", "origin", "trunk"]);
    assert_eq!(
        (
            tip(root, "refs/remotes/origin/trunk"),
            tip(remote, "refs/heads/trunk")
        ),
        (Some(old), Some(new.clone())),
        "control: fetching the bare name moved the remote-tracking ref"
    );

    let (out, _reaper) = start(&home, root, &["--base", "trunk"]);
    let text = combined(&out);
    assert!(out.status.success(), "refused: {text}");
    let expected = Some(new);
    assert_eq!(
        (
            forked_at(root),
            recorded_fork(root),
            tip(root, "refs/heads/trunk")
        ),
        (expected.clone(), expected.clone(), expected),
        "(forked at, recorded, the local base): {text}"
    );
}
