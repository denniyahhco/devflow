//! `devflow init` (#261) against the real binary: what it writes in a GSD project, which
//! base branch it picks, and that a refusal changes nothing.
//!
//! Every call names the test's own temp directory. `init` commits where it runs, so a call
//! without a path would commit to the checkout that runs the tests.

mod common;

use common::{HermeticHome, HermeticPath};
use devflow_core::test_support::write_executable;
use std::path::Path;
use std::process::Command;

/// The five lines `init` adds, in its order.
const RULES: &str =
    ".planning/state.json\n.planning/milestone.lock\n.worktrees/\n.devflow/\ndevflow.toml\n";

fn git(root: &Path, args: &[&str]) {
    let out = devflow_core::test_support::git_command(root)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// What a git read gives, also when it fails: its exit code and error text then.
fn git_answer(dir: &Path, args: &[&str]) -> String {
    let out = devflow_core::test_support::git_command(dir)
        .args(args)
        .output()
        .expect("spawn git");
    if out.status.success() {
        return String::from_utf8_lossy(&out.stdout).into_owned();
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    format!("exit {:?}: {stderr}", out.status.code())
}

/// Write `text` at `path` below `root`.
fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Write `text` at `path` and commit it on the checked-out branch.
fn commit(root: &Path, path: &str, text: &str) {
    write(root, path, text);
    git(root, &["add", "-f", path]);
    git(root, &["commit", "-q", "-m", path]);
}

/// The settings every repository here needs, so neither the developer's hooks nor git's
/// background upkeep run in it.
fn configure(root: &Path) {
    for (key, value) in [
        ("user.email", "devflow@example.com"),
        ("user.name", "DevFlow Tests"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "/dev/null"),
        ("maintenance.auto", "false"),
    ] {
        git(root, &["config", key, value]);
    }
}

/// A repository with one commit on `branch` and no planning files.
fn plain_repo(root: &Path, branch: &str) {
    git(root, &["init", "-q"]);
    configure(root);
    git(root, &["checkout", "-q", "-b", branch]);
    commit(root, "README.md", "a project\n");
}

/// Commit what `/gsd-new-project` and a planned phase 1 leave on the checked-out branch.
fn commit_planning_files(root: &Path) {
    write(root, ".planning/config.json", "{}\n");
    write(root, ".planning/ROADMAP.md", "### Phase 1: First\n");
    write(root, ".planning/phases/01-first/01-CONTEXT.md", "context\n");
    git(root, &["add", ".planning"]);
    git(root, &["commit", "-q", "-m", "planning files"]);
}

/// A GSD project on `branch`: no other branch, no `.gitignore` and no `.devflow/`.
fn gsd_repo(root: &Path, branch: &str) {
    plain_repo(root, branch);
    commit_planning_files(root);
}

/// `devflow <args> <root>`. `DEVFLOW_BASE_BRANCH` is empty, which the resolver reads as
/// unset, so the developer's own value does not reach it; a test can put another over it.
fn devflow(home: &HermeticHome, args: &[&str], root: &Path) -> Command {
    let mut command = common::hermetic_devflow(home);
    command
        .args(args)
        .arg(root)
        .env("DEVFLOW_BASE_BRANCH", "")
        .current_dir(root);
    command
}

/// Whether `command` exited 0, and all it printed.
fn run(mut command: Command) -> (bool, String) {
    let out = command.output().expect("spawn devflow");
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text.into_owned())
}

/// `devflow init <args> <root>`.
fn init(home: &HermeticHome, args: &[&str], root: &Path) -> (bool, String) {
    run(devflow(home, &[&["init"], args].concat(), root))
}

/// [`init`], which must exit 0.
fn init_ok(home: &HermeticHome, args: &[&str], root: &Path) -> String {
    let (ok, text) = init(home, args, root);
    assert!(ok, "init {args:?} failed: {text}");
    text
}

/// All of `dir` that a refused `init` must leave alone, each under its name. It never
/// fails: a git read that does is kept as its answer, and a missing file as absent, so it
/// also works where there is no repository.
fn snapshot(dir: &Path) -> Vec<(&'static str, String)> {
    let file = |name: &str| match std::fs::read(dir.join(name)) {
        Ok(bytes) => format!("{bytes:?}"),
        Err(err) => format!("absent or unreadable: {:?}", err.kind()),
    };
    vec![
        ("HEAD", git_answer(dir, &["rev-parse", "HEAD"])),
        ("checkout", git_answer(dir, &["symbolic-ref", "HEAD"])),
        ("refs", git_answer(dir, &["for-each-ref"])),
        ("index", git_answer(dir, &["diff", "--cached"])),
        ("status", git_answer(dir, &["status", "--porcelain"])),
        (".gitignore", file(".gitignore")),
        ("devflow.toml", file("devflow.toml")),
        (".devflow", dir.join(".devflow").exists().to_string()),
    ]
}

/// `devflow init <args> <root>`, which must refuse, say that nothing was changed, and leave
/// [`snapshot`] as it was. Gives the message.
fn refused(home: &HermeticHome, args: &[&str], root: &Path) -> String {
    let before = snapshot(root);
    let (ok, text) = init(home, args, root);
    assert!(!ok, "init {args:?} was not refused: {text}");
    assert!(
        text.contains("init refused: ") && text.contains("nothing was changed"),
        "{text}"
    );
    assert_eq!(snapshot(root), before, "a refused init wrote: {text}");
    text
}

/// Assert that `text` holds each of `parts`.
fn assert_says(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "no {part:?} in: {text}");
    }
}

/// Assert that `text` holds none of `parts`.
fn assert_never_says(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(!text.contains(part), "{part:?} in: {text}");
    }
}

/// `doctor --json`'s `setup` findings.
fn doctor_setup(home: &HermeticHome, root: &Path) -> Vec<serde_json::Value> {
    let out = devflow(home, &["doctor", "--json"], root).output().unwrap();
    assert!(out.status.success(), "doctor failed: {out:?}");
    let document: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    document["setup"].as_array().expect("a setup array").clone()
}

/// The names of `doctor`'s failed setup checks.
fn doctor_problems(home: &HermeticHome, root: &Path) -> Vec<String> {
    let findings = doctor_setup(home, root).into_iter();
    let failed = findings.filter(|finding| finding["severity"] == "problem");
    failed.map(|finding| finding["check"].to_string()).collect()
}

/// `devflow start --phase 1 --mode auto --dry-run`, with an agent to find on `PATH`.
fn start_dry_run(home: &HermeticHome, root: &Path) -> (bool, String) {
    let bin = common::fake_bin_dir_for("codex", "exit 0");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let args = [
        "start",
        "--phase",
        "1",
        "--agent",
        "codex",
        "--mode",
        "auto",
        "--dry-run",
    ];
    let mut command = devflow(home, &args, root);
    command.hermetic_path(format!("{}:{}", bin.path.display(), path.to_string_lossy()));
    run(command)
}

/// The commits on the checked-out branch.
fn commit_count(root: &Path) -> usize {
    let count = git_answer(root, &["rev-list", "--count", "HEAD"]);
    count.trim().parse().unwrap()
}

/// #261's case: a new GSD project that has only `main` is told which branch to make, and
/// after that one command `init` sets it up for `doctor` and `start`.
#[test]
fn a_main_only_project_is_refused_then_set_up() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "main");

    let text = refused(&home, &[], root);
    assert_says(&text, &["`git switch -c develop main`", "`devflow init`"]);

    git(root, &["switch", "-q", "-c", "develop", "main"]);
    assert!(
        !doctor_problems(&home, root).is_empty(),
        "control: nothing is wrong before init"
    );
    let commits = commit_count(root);
    init_ok(&home, &[], root);

    assert_eq!(commit_count(root), commits + 1);
    let touched = git_answer(root, &["show", "--format=", "--name-only", "HEAD"]);
    assert_eq!(touched, ".gitignore\n");
    assert_eq!(
        std::fs::read_to_string(root.join(".gitignore")).unwrap(),
        RULES
    );
    assert_eq!(
        std::fs::read_to_string(root.join("devflow.toml")).unwrap(),
        "base_branch = \"develop\"\n"
    );
    assert_eq!(git_answer(root, &["status", "--porcelain"]), "");
    let left: Vec<_> = std::fs::read_dir(root.join(".devflow"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, [".gitignore"], "init left a temp file");
    assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
    let (ok, text) = start_dry_run(&home, root);
    assert!(ok, "the dry run was refused: {text}");
}

/// D-05, D-09: a nested `!` rule wins over the root lines, so `init` could commit them and
/// still not be set up. It says so before it writes. The control has another rule in that
/// file.
#[test]
fn a_nested_rule_that_beats_the_new_lines_is_refused_before_any_write() {
    for (rule, beats) in [("!state.json\n", true), ("*.tmp\n", false)] {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        commit(root, ".planning/.gitignore", rule);
        if beats {
            let text = refused(&home, &[], root);
            assert_says(&text, &["`.planning/state.json`", "`.planning/.gitignore`"]);
        } else {
            init_ok(&home, &[], root);
            assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
        }
    }
}

/// T-56-51: `init` replaces `.gitignore` as a whole, so an edit nobody committed is a
/// refusal, wherever it is and also when git was told to hide it.
#[test]
fn init_refuses_a_gitignore_with_uncommitted_changes() {
    const MINE: &str = "target/\nmine/\n";
    let edits: [(&str, bool, fn(&Path)); 4] = [
        ("staged", true, |root| {
            write(root, ".gitignore", MINE);
            git(root, &["add", ".gitignore"]);
        }),
        ("only on disk", true, |root| write(root, ".gitignore", MINE)),
        ("hidden", true, |root| {
            git(root, &["update-index", "--assume-unchanged", ".gitignore"]);
            write(root, ".gitignore", MINE);
        }),
        ("not in the base", false, |root| {
            write(root, ".gitignore", MINE);
        }),
    ];
    for (name, on_the_base, edit) in edits {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        if on_the_base {
            commit(root, ".gitignore", "target/\n");
        }
        edit(root);
        let text = refused(&home, &[], root);
        assert!(
            text.contains("`.gitignore` is not as `develop` has it"),
            "{name}: {text}"
        );
    }
}

/// T-56-52: git reads no rules through a symbolic link, and a write would follow it.
#[test]
fn init_refuses_a_symlinked_gitignore() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    commit(root, "rules", "target/\n");
    std::os::unix::fs::symlink("rules", root.join(".gitignore")).unwrap();
    git(root, &["add", ".gitignore"]);
    git(root, &["commit", "-q", "-m", "a link"]);
    let text = refused(&home, &[], root);
    assert_says(&text, &["`.gitignore` on `develop` is not a regular file"]);
}

/// Make `body` the hook `name` of `root`, in the test's own `hooks` directory.
fn install_hook(root: &Path, hooks: &Path, name: &str, body: &str) {
    write_executable(&hooks.join(name), &format!("#!/bin/sh\n{body}\n"));
    let hooks = hooks.to_str().unwrap();
    git(root, &["config", "core.hooksPath", hooks]);
}

/// D-08: once the commit exists, a failure names it and does not say that nothing was
/// changed; the second `init` writes what is missing and commits nothing.
#[test]
fn init_names_its_commit_when_a_later_step_fails() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    let hooks = tempfile::tempdir().unwrap();
    install_hook(root, hooks.path(), "post-commit", "mkdir devflow.toml");

    let commits = commit_count(root);
    let (ok, text) = init(&home, &[], root);
    assert!(!ok, "{text}");
    assert_eq!(commit_count(root), commits + 1, "{text}");
    let id = git_answer(root, &["rev-parse", "--short", "HEAD"]);
    let named = format!("init committed .gitignore on develop as {}", id.trim());
    assert_says(&text, &[&named, "devflow.toml was not written"]);
    assert_never_says(&text, &["nothing was changed"]);

    git(root, &["config", "core.hooksPath", "/dev/null"]);
    std::fs::remove_dir(root.join("devflow.toml")).unwrap();
    init_ok(&home, &[], root);
    assert_eq!(commit_count(root), commits + 1, "a second commit");
    assert_eq!(
        std::fs::read_to_string(root.join("devflow.toml")).unwrap(),
        "base_branch = \"develop\"\n"
    );
}

/// D-08: a commit git refuses is reported with git's own words, what was written, and that
/// there is no commit.
#[test]
fn init_says_what_it_wrote_when_the_commit_fails() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    let hooks = tempfile::tempdir().unwrap();
    let body = "echo 'no commits today' >&2; exit 1";
    install_hook(root, hooks.path(), "pre-commit", body);

    let commits = commit_count(root);
    let (ok, text) = init(&home, &[], root);
    assert!(!ok, "{text}");
    assert_eq!(commit_count(root), commits, "{text}");
    assert!(!root.join("devflow.toml").exists(), "{text}");
    assert_says(
        &text,
        &[
            "no commits today",
            "wrote .gitignore",
            "nothing was committed",
            "devflow.toml was not written",
        ],
    );
    assert_never_says(&text, &["nothing was changed", "init committed"]);
}
