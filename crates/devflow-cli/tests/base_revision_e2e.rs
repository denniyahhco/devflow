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

/// D-14: the CONTEXT.md, REVIEWS.md and PLAN.md checks read the branch too. For each file,
/// a tag that lacks it changes nothing, and a branch that lacks it is found out although
/// the tag has it: CONTEXT.md and REVIEWS.md refuse the start, PLAN.md warns.
#[test]
fn the_phase_file_checks_read_the_branch_and_not_the_tag() {
    let all = [
        (CONTEXT, Some("context\n")),
        (REVIEWS, Some("reviews\n")),
        (PLAN, Some("plan\n")),
    ];
    let without = |missing: &str| all.map(|(path, text)| (path, text.filter(|_| path != missing)));
    for (missing, refused, said) in [
        (CONTEXT, true, "phase 8 has no CONTEXT.md on `trunk`"),
        (REVIEWS, true, "--reviews needs the phase's review file"),
        (PLAN, false, "phase 8 has no PLAN.md on `trunk`"),
    ] {
        for lacking_on_the_branch in [true, false] {
            let case = format!("{missing} missing on the branch: {lacking_on_the_branch}");
            let home = common::HermeticHome::new();
            let repo = tempfile::tempdir().unwrap();
            let root = repo.path();
            let (branch, tag) = if lacking_on_the_branch {
                (without(missing), all)
            } else {
                (all, without(missing))
            };
            repo_with_collision(root, "trunk", &branch, &tag);

            let (out, _reaper) = start(&home, root, &["--base", "trunk", "--reviews"]);
            let text = combined(&out);
            assert_eq!(
                (out.status.success(), text.contains(said)),
                (!(refused && lacking_on_the_branch), lacking_on_the_branch),
                "{case}: (accepted, says {said:?}): {text}"
            );
        }
    }
}
