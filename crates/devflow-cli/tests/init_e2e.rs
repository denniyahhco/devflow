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
        ("index", git_answer(dir, &["ls-files", "-v", "--stage"])),
        ("tree", git_answer(dir, &["diff"])),
        (
            "status",
            git_answer(dir, &["status", "--porcelain", "--untracked-files=all"]),
        ),
        (".gitignore", file(".gitignore")),
        ("devflow.toml", file("devflow.toml")),
        (".devflow", dir.join(".devflow").exists().to_string()),
    ]
}

/// `devflow init <args> <root>`, which must refuse, say that nothing in the checkout was changed (#679: a
/// refused `init` may have made its lock file in git's directory), and leave
/// [`snapshot`] as it was. Gives the message.
fn refused(home: &HermeticHome, args: &[&str], root: &Path) -> String {
    refused_by(devflow(home, &[&["init"], args].concat(), root), &[root])
}

/// [`refused`] for a `command` of its own, with the snapshot of each of `dirs`.
fn refused_by(command: Command, dirs: &[&Path]) -> String {
    let snapshots = || dirs.iter().map(|dir| snapshot(dir)).collect::<Vec<_>>();
    let before = snapshots();
    let (ok, text) = run(command);
    assert!(!ok, "init was not refused: {text}");
    assert!(
        text.contains("init refused: ") && text.contains("; nothing in the checkout was changed"),
        "{text}"
    );
    assert_eq!(snapshots(), before, "a refused init wrote: {text}");
    text
}

/// `devflow init <root>` with `value` as its `DEVFLOW_BASE_BRANCH`.
fn init_with_env(home: &HermeticHome, value: &str, root: &Path) -> Command {
    let mut command = devflow(home, &["init"], root);
    command.env("DEVFLOW_BASE_BRANCH", value);
    command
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
    assert_says(
        &text,
        &["`git switch -c develop refs/heads/main`", "`devflow init`"],
    );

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

/// A change to a repository.
type Edit = fn(&Path);

/// T-56-51: `init` replaces `.gitignore` as a whole, so an edit nobody committed is a
/// refusal, wherever it is and also when git was told to hide it.
#[test]
fn init_refuses_a_gitignore_with_uncommitted_changes() {
    const MINE: &str = "target/\nmine/\n";
    let edits: [(&str, bool, Edit); 4] = [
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
        let why = match name {
            "hidden" => "the index hides what `.gitignore` is on disk",
            _ => "`.gitignore` is not as `develop` has it",
        };
        assert!(text.contains(why), "{name}: {text}");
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
    assert_never_says(&text, &["nothing in the checkout was changed"]);
    let left = std::fs::read_dir(root.join(".devflow")).unwrap();
    let left: Vec<_> = left.map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(left, [".gitignore"], "a temp file stayed behind");

    git(root, &["config", "core.hooksPath", "/dev/null"]);
    std::fs::remove_dir(root.join("devflow.toml")).unwrap();
    init_ok(&home, &[], root);
    assert_eq!(commit_count(root), commits + 1, "a second commit");
    assert_eq!(
        std::fs::read_to_string(root.join("devflow.toml")).unwrap(),
        "base_branch = \"develop\"\n"
    );
}

/// T-az5-02 (#658): a hook of `init`'s commit, or an editor open meanwhile, can change
/// `devflow.toml` after `init` read it. Its newer state is kept, `init` fails and names its
/// commit, and the next `init` sets the project up with that file.
#[test]
fn an_edit_made_while_init_commits_is_kept() {
    for (before, body, after) in [
        (
            Some("# mine\n"),
            "echo '# late' >> devflow.toml",
            "# mine\n# late\n",
        ),
        (None, "echo '# late' > devflow.toml", "# late\n"),
    ] {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        if let Some(before) = before {
            write(root, "devflow.toml", before);
        }
        let hooks = tempfile::tempdir().unwrap();
        install_hook(root, hooks.path(), "post-commit", body);

        let commits = commit_count(root);
        let (ok, text) = init(&home, &[], root);
        let settings = || std::fs::read_to_string(root.join("devflow.toml")).unwrap();
        assert_eq!(settings(), after, "init lost the edit: {text}");
        assert!(!ok, "{text}");
        assert_eq!(commit_count(root), commits + 1, "{text}");
        let id = git_answer(root, &["rev-parse", "--short", "HEAD"]);
        let named = format!("init committed .gitignore on develop as {}", id.trim());
        assert_says(
            &text,
            &[
                &named,
                "devflow.toml changed while init ran",
                "newer state was kept",
                "Run `devflow init` again",
            ],
        );
        assert_never_says(&text, &["nothing in the checkout was changed"]);

        git(root, &["config", "core.hooksPath", "/dev/null"]);
        init_ok(&home, &[], root);
        assert_eq!(settings(), format!("base_branch = \"develop\"\n{after}"));
        assert_eq!(commit_count(root), commits + 1, "a second commit");
        assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
    }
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
    assert_never_says(
        &text,
        &["nothing in the checkout was changed", "init committed"],
    );
}

/// D-08: git also succeeds with nothing to commit, here because a filter gives it the
/// committed bytes again. The base still lacks the rules, and no commit is claimed.
#[test]
fn init_claims_no_commit_when_git_had_nothing_to_commit() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    commit(root, ".gitignore", "target/\n");
    commit(root, ".gitattributes", ".gitignore filter=first\n");
    git(root, &["config", "filter.first.clean", "head -n 1"]);

    let commits = commit_count(root);
    let (ok, text) = init(&home, &[], root);
    assert!(!ok, "{text}");
    assert_eq!(commit_count(root), commits, "{text}");
    assert!(!root.join("devflow.toml").exists(), "{text}");
    assert_says(
        &text,
        &[
            "wrote .gitignore",
            "`develop` still does not ignore",
            "nothing was committed",
        ],
    );
    assert_never_says(
        &text,
        &["nothing in the checkout was changed", "init committed"],
    );
}

/// D-08: the base is asked again after the commit, so `init` does not finish on a base that
/// lost the new rules at once.
#[test]
fn init_stops_when_its_commit_does_not_stay_on_the_base() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    let hooks = tempfile::tempdir().unwrap();
    let undo = "git update-ref refs/heads/develop \
                \"$(git commit-tree -p HEAD -m undone 'HEAD~1^{tree}')\"";
    install_hook(root, hooks.path(), "post-commit", undo);

    let (ok, text) = init(&home, &[], root);
    assert!(!ok, "{text}");
    assert!(!root.join("devflow.toml").exists(), "{text}");
    let named = "init committed .gitignore on develop as ";
    assert_says(&text, &[named, "`develop` still does not ignore"]);
    assert_never_says(&text, &["nothing was"]);
}

/// GSD's planning config. A base has to hold a JSON object there.
const CONFIG: &str = ".planning/config.json";

/// A clone of `origin`, with `origin`'s checked-out branch as its only local one.
fn clone(origin: &Path, into: &Path) {
    let (from, to) = (origin.to_str().unwrap(), into.to_str().unwrap());
    git(origin, &["clone", "-q", from, to]);
    configure(into);
}

/// Run `command`, a git command that `text` must name in backquotes.
fn follow(root: &Path, text: &str, command: &str) {
    assert_says(text, &[&format!("`{command}`")]);
    let words: Vec<_> = command.split(' ').skip(1).collect();
    git(root, &words);
}

/// `doctor`'s finding on the base branch.
fn doctor_base(home: &HermeticHome, root: &Path) -> serde_json::Value {
    let findings = doctor_setup(home, root).into_iter();
    let mut base = findings.filter(|finding| finding["check"] == "base branch");
    base.next().expect("a base branch check")
}

/// The repair `doctor` names for the base branch, which must have failed.
fn doctor_base_repair(home: &HermeticHome, root: &Path) -> String {
    let finding = doctor_base(home, root);
    let repair = finding["repair"].as_str();
    repair
        .unwrap_or_else(|| panic!("no repair: {finding}"))
        .to_string()
}

/// `start`'s refusal of the dry run.
fn start_refusal(home: &HermeticHome, root: &Path) -> String {
    let (ok, text) = start_dry_run(home, root);
    assert!(!ok, "the dry run was accepted: {text}");
    text
}

const DEVELOP_FROM_ORIGIN: &str = "git branch develop refs/remotes/origin/develop";

/// D-02: `init` does not guess between branches. It lists them and asks for `--base`, and
/// where `develop` waits at origin it says how to get that, also with one local branch.
#[test]
fn several_candidates_are_listed_and_refused() {
    let home = HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();

    let root = &dir.path().join("local");
    std::fs::create_dir(root).unwrap();
    gsd_repo(root, "main");
    for branch in ["feature/phase-02", "alpha", "topic/beta"] {
        git(root, &["branch", branch]);
    }
    let text = refused(&home, &[], root);
    assert_says(&text, &["`alpha`", "`topic/beta`", "--base"]);
    assert_never_says(&text, &["feature/phase-02", "git branch", "`main`"]);

    let origin = &dir.path().join("origin");
    std::fs::create_dir(origin).unwrap();
    gsd_repo(origin, "main");
    git(origin, &["branch", "develop"]);
    let root = &dir.path().join("two");
    clone(origin, root);
    git(root, &["switch", "-q", "-c", "alpha"]);
    git(root, &["branch", "beta"]);
    let named = format!("`{DEVELOP_FROM_ORIGIN}`");
    let text = refused(&home, &[], root);
    assert_says(&text, &["`alpha`", "`beta`", "--base", &named]);

    git(root, &["branch", "-q", "-D", "main"]);
    write(root, "devflow.toml", "base_branch = \"main\"\n");
    let text = refused(&home, &[], root);
    let repair = doctor_base_repair(&home, root);
    assert_says(&text, &["`alpha`", "`beta`", "--base", &named, &repair]);
    assert_never_says(&text, &["git branch main"]);

    let root = &dir.path().join("one");
    clone(origin, root);
    git(root, &["switch", "-q", "-c", "alpha"]);
    let text = refused(&home, &[], root);
    assert_says(&text, &["`alpha`", "--base", &named]);
    init_ok(&home, &["--base", "alpha"], root);
    assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
}

/// D-02: a repository without GSD's files needs GSD first, whatever its branches are.
#[test]
fn no_planning_branch_names_gsd_new_project() {
    for branch in ["main", "develop"] {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        plain_repo(repo.path(), branch);
        let text = refused(&home, &[], repo.path());
        assert_says(
            &text,
            &["`/gsd-new-project`", "`.planning/`", "`devflow init`"],
        );
        assert_never_says(&text, &["git switch -c"]);
    }
}

/// D-03: with a `develop` there already, the way on is to bring the files to it and not to
/// make another one.
#[test]
fn a_develop_without_planning_files_is_named() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    plain_repo(root, "main");
    git(root, &["branch", "develop"]);
    commit_planning_files(root);

    let text = refused(&home, &[], root);
    assert_says(&text, &["`develop` has no `.planning/config.json`"]);
    assert_never_says(&text, &["git switch -c", "/gsd-new-project"]);
    follow(root, &text, "git switch develop");
    follow(root, &text, "git merge refs/heads/main");
    init_ok(&home, &[], root);
}

/// Finding 9 of #659: git does not check `develop` out twice, so the merge that brings the
/// planning files from `main` is named where `develop` is checked out, and a switch only where
/// it is checked out nowhere. Each text is followed to a set-up project, with an ignored
/// `devflow.toml` in that checkout that `main` has one of too, which stays the operator's.
#[test]
fn the_merge_from_main_runs_where_develop_is_checked_out() {
    const MINE: &str = "capture_retention = 7\n";
    let home = HermeticHome::new();
    for holder in HOLDERS {
        for has_settings in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = &dir.path().join("project");
            std::fs::create_dir(root).unwrap();
            plain_repo(root, "main");
            commit(root, ".gitignore", RULES);
            git(root, &["branch", "develop"]);
            git(root, &["branch", "topic"]);
            commit_planning_files(root);
            if has_settings {
                commit(root, "devflow.toml", "base_branch = \"develop\"\n");
            }
            let mut there = root.clone();
            if holder == "here" {
                git(root, &["switch", "-q", "develop"]);
            } else {
                git(root, &["switch", "-q", "topic"]);
            }
            if ["below", "outside", "gone"].contains(&holder) {
                let at = match holder {
                    "outside" => dir.path().join("outside"),
                    _ => root.join(".worktrees/the base"),
                };
                let to = at.to_str().unwrap();
                git(root, &["worktree", "add", "-q", to, "develop"]);
                if holder == "gone" {
                    std::fs::remove_dir_all(&at).unwrap();
                } else {
                    there = at;
                }
            }
            write(&there, "devflow.toml", MINE);

            let text = refused(&home, &[], root);
            let from = if holder == "outside" { &there } else { root };
            assert!(
                keeps_settings(from, &there, &text, true, MINE),
                "{holder}: {text}"
            );
            let switches = ["nowhere", "gone"].contains(&holder);
            assert_eq!(text.contains("git switch"), switches, "{holder}: {text}");
            assert_eq!(says_to_move(&text), has_settings, "{holder}: {text}");
            if has_settings {
                // The base has `main`'s settings now, and here they are its own or the same.
                write(root, "devflow.toml", "base_branch = \"develop\"\n");
                assert_says(&init_ok(&home, &[], root), &["already set up"]);
            } else {
                init_ok(&home, &[], root);
            }
            assert_eq!(doctor_problems(&home, root), [""; 0], "{holder}: {text}");
        }
    }
}

/// T-az5-04 (#658): the commands `init` names on the way to its base, and its push line, work
/// in a repository with tags `main`, `develop` and `origin/develop`, which git reads before
/// the branches of those names.
#[test]
fn init_repairs_work_beside_tags_of_the_same_name() {
    let home = HermeticHome::new();
    for has_develop in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (origin, root) = (&dir.path().join("origin"), &dir.path().join("project"));
        std::fs::create_dir(origin).unwrap();
        std::fs::create_dir(root).unwrap();
        git(origin, &["init", "-q", "--bare"]);
        plain_repo(root, "main");
        for tag in ["main", "develop", "origin/develop"] {
            git(root, &["update-ref", &format!("refs/tags/{tag}"), "HEAD"]);
        }
        if has_develop {
            git(root, &["branch", "develop", "refs/heads/main"]);
        }
        commit_planning_files(root);
        git(root, &["remote", "add", "origin", origin.to_str().unwrap()]);

        follow_all(root, &refused(&home, &[], root));
        let tips = ["refs/heads/develop", "refs/heads/main"];
        let tips = tips.map(|branch| git_answer(root, &["rev-parse", branch]));
        assert_eq!(tips[0], tips[1], "develop is there already: {has_develop}");
        let text = init_ok(&home, &[], root);
        follow_all(root, &text);
        assert_eq!(doctor_unpushed(&home, root)["severity"], "ok");
        assert_eq!(
            git_answer(origin, &["for-each-ref", "--format=%(refname)"]),
            "refs/heads/develop\n"
        );
    }
}

const PUSH: &str = "`git push -u origin refs/heads/develop`";

/// D-03: a commit that only this clone has is one that `start` will refuse over later, so
/// `init` says to push it. It pushes nothing itself.
#[test]
fn init_prints_the_push_line_when_the_base_is_ahead() {
    for pushed_before in [true, false] {
        let home = HermeticHome::new();
        let dir = tempfile::tempdir().unwrap();
        let (origin, root) = (&dir.path().join("origin"), &dir.path().join("project"));
        std::fs::create_dir_all(origin).unwrap();
        std::fs::create_dir_all(root).unwrap();
        git(origin, &["init", "-q", "--bare"]);
        gsd_repo(root, "develop");
        git(root, &["remote", "add", "origin", origin.to_str().unwrap()]);
        if pushed_before {
            git(root, &["push", "-q", "origin", "develop"]);
        }
        let at_origin = git_answer(origin, &["for-each-ref"]);

        let text = init_ok(&home, &[], root);
        assert_says(&text, &[PUSH, "diverged", "pull request"]);
        // As long as nobody pushes, also when there is nothing left to set up.
        let text = init_ok(&home, &[], root);
        assert_says(&text, &["already set up", PUSH]);
        assert_eq!(git_answer(origin, &["for-each-ref"]), at_origin, "a push");

        follow(root, &text, "git push -u origin refs/heads/develop");
        let text = init_ok(&home, &[], root);
        assert_never_says(&text, &["git push"]);
    }

    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    gsd_repo(repo.path(), "develop");
    let text = init_ok(&home, &[], repo.path());
    assert_never_says(&text, &["push", "origin"]);
}

/// D-09: a file of that name is not enough; it must be the JSON object `start` asks for.
#[test]
fn init_refuses_a_base_without_a_usable_planning_config() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    plain_repo(root, "develop");
    git(root, &["branch", "bare"]);
    commit_planning_files(root);
    let settings = root.join("devflow.toml");

    for (config, what) in [("[]", "not a JSON object"), ("{bad", "does not parse")] {
        commit(root, CONFIG, config);
        let text = refused(&home, &[], root);
        assert_says(&text, &["`develop`", CONFIG, what]);
    }
    for by_flag in [true, false] {
        let args: &[&str] = if by_flag { &["--base", "bare"] } else { &[] };
        if !by_flag {
            write(root, "devflow.toml", "base_branch = \"bare\"\n");
        }
        let text = refused(&home, args, root);
        assert_says(&text, &["`bare` has no `.planning/config.json`"]);
    }

    std::fs::remove_file(settings).unwrap();
    commit(root, CONFIG, "{}");
    init_ok(&home, &[], root);
}

/// D-03, D-24: what the push line warns of. The base has `init`'s commit, origin gets
/// another one, and `start` refuses.
#[test]
fn a_remote_commit_after_init_makes_start_refuse_as_diverged() {
    let home = HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let (origin, root) = (&dir.path().join("origin"), &dir.path().join("project"));
    std::fs::create_dir(origin).unwrap();
    gsd_repo(origin, "develop");
    clone(origin, root);
    let text = init_ok(&home, &[], root);
    assert_says(&text, &[PUSH, "`devflow start` refuses", "diverged"]);
    commit(origin, "another.txt", "someone else's work\n");

    let phase = devflow_core::phase_id::PhaseId::new(1);
    let _reaper = common::LaunchedRunReaper::for_home(&home, root, phase);
    let bin = common::fake_bin_dir_for("codex", "exit 0");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let args = [
        "start", "--phase", "1", "--agent", "codex", "--mode", "auto",
    ];
    let mut start = devflow(&home, &args, root);
    let path = format!("{}:{}", bin.path.display(), path.to_string_lossy());
    start.hermetic_path(path);
    let (ok, text) = run(start);
    assert!(!ok, "start was accepted: {text}");
    assert_says(&text, &["diverged", "`develop`"]);
}

/// Where the base is checked out in a test: in the project, nowhere, in a worktree below or
/// outside it, or in one whose directory is gone.
const HOLDERS: [&str; 5] = ["here", "nowhere", "below", "outside", "gone"];

/// Each way to be behind origin: whether the base also has a commit of its own, and its
/// holder.
fn behind_cases() -> impl Iterator<Item = (bool, &'static str)> {
    let holders = HOLDERS.into_iter();
    holders.flat_map(|holder| [(false, holder), (true, holder)])
}

/// A commit of origin's that has nothing to do with the setup.
const OTHER_WORK: (&str, &str) = ("another.txt", "someone else's work\n");

/// A project below `dir` whose `develop` is behind its `origin/develop`, which has the
/// commit of `theirs`, and with `ahead` has a commit of its own too. Both have `rules`, a
/// `.gitignore`. `holder` is one of [`HOLDERS`]; where it is not `here`, `topic` is checked out. Gives the project and the
/// directory that has `develop`.
fn behind_origin(
    dir: &Path,
    ahead: bool,
    holder: &str,
    rules: Option<&str>,
    theirs: (&str, &str),
) -> (std::path::PathBuf, std::path::PathBuf) {
    let origin = dir.join("origin");
    std::fs::create_dir(&origin).unwrap();
    gsd_repo(&origin, "develop");
    if let Some(rules) = rules {
        commit(&origin, ".gitignore", rules);
    }
    behind_this_origin(dir, ahead, holder, theirs)
}

/// [`behind_origin`] with the repository that is at `origin` below `dir`.
fn behind_this_origin(
    dir: &Path,
    ahead: bool,
    holder: &str,
    theirs: (&str, &str),
) -> (std::path::PathBuf, std::path::PathBuf) {
    let (origin, root) = (dir.join("origin"), dir.join("project"));
    clone(&origin, &root);
    commit(&origin, theirs.0, theirs.1);
    git(&root, &["fetch", "-q", "origin"]);
    if ahead {
        commit(&root, "ours.txt", "not pushed\n");
    }
    if holder == "here" {
        return (root.clone(), root);
    }
    git(&root, &["switch", "-q", "-c", "topic"]);
    let at = match holder {
        "nowhere" => return (root.clone(), root),
        "below" | "gone" => root.join(".worktrees/the base"),
        _ => dir.join("outside"),
    };
    git(
        &root,
        &["worktree", "add", "-q", at.to_str().unwrap(), "develop"],
    );
    if holder == "gone" {
        std::fs::remove_dir_all(&at).unwrap();
        return (root.clone(), root);
    }
    (root, at)
}

/// Run each command that `text` names in backquotes and that starts with `git` or `printf`,
/// as a shell in `dir` does with a copied line.
fn follow_all(dir: &Path, text: &str) {
    let named = text.split('`').skip(1).step_by(2);
    let commands: Vec<_> = named
        .filter(|command| command.starts_with("git ") || command.starts_with("printf "))
        .collect();
    assert!(!commands.is_empty(), "no command to follow in: {text}");
    for command in commands {
        let out = devflow_core::git::hermetic_command("sh", dir)
            .args(["-c", command])
            .env("GIT_EDITOR", "true")
            .output()
            .expect("spawn sh");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "`{command}` failed: {said}\nnamed in: {text}"
        );
    }
}

/// `doctor`'s finding on how the base stands to origin.
fn doctor_unpushed(home: &HermeticHome, root: &Path) -> serde_json::Value {
    let findings = doctor_setup(home, root).into_iter();
    let mut found = findings.filter(|finding| finding["check"] == "unpushed commits");
    found.next().expect("an unpushed commits check")
}

/// `doctor`'s finding on the ignore rules.
fn doctor_rules(home: &HermeticHome, root: &Path) -> serde_json::Value {
    let findings = doctor_setup(home, root).into_iter();
    let mut found = findings.filter(|finding| finding["check"] == "ignore rules");
    found.next().expect("an ignore rules check")
}

/// WR-51: a commit on a base that lacks commits of origin's would make the two diverge. So
/// `init` refuses and names the merge, wherever the base is checked out, and what it names
/// leads to a set-up project whose commits origin takes.
#[test]
fn init_does_not_commit_on_a_base_that_is_behind_origin() {
    let home = HermeticHome::new();
    for (ahead, holder) in behind_cases() {
        let case = format!("ahead: {ahead}, develop is checked out {holder}");
        let dir = tempfile::tempdir().unwrap();
        let theirs = (".gitignore", RULES);
        let (root, at) = &behind_origin(dir.path(), ahead, holder, None, theirs);

        let text = refused(&home, &[], root);
        let merge = if ahead {
            "merge refs/remotes/origin/develop`"
        } else {
            "merge --ff-only refs/remotes/origin/develop`"
        };
        assert!(text.contains(merge), "{case}: {text}");
        assert_says(&text, &["last fetched `origin/develop` has 1 commit"]);
        assert_never_says(&text, &["git push"]);

        follow_all(if holder == "outside" { at } else { root }, &text);
        let lacks = git_answer(
            root,
            &[
                "rev-list",
                "refs/heads/develop..refs/remotes/origin/develop",
            ],
        );
        assert_eq!(lacks, "", "{case}: the merge did not take origin's commit");
        let text = init_ok(&home, &[], root);
        assert_eq!(text.contains("git push"), ahead, "{case}: {text}");
        if ahead {
            git(&dir.path().join("origin"), &["switch", "-q", "--detach"]);
            follow_all(root, &text);
        }
        assert_eq!(doctor_problems(&home, root), [""; 0], "{case}");
        assert_eq!(doctor_unpushed(&home, root)["severity"], "ok", "{case}");
    }

    // Origin's commit has no rules, so one of `init`'s own is still to come after it.
    let dir = tempfile::tempdir().unwrap();
    let (root, _) = &behind_origin(dir.path(), false, "here", None, OTHER_WORK);
    follow_all(root, &refused(&home, &[], root));
    assert_says(&init_ok(&home, &[], root), &["committed .gitignore", PUSH]);
}

/// WR-51: other refusals send the operator to commit on the base too. While it is behind
/// they name the merge first, which here brings the repair.
#[test]
fn a_repair_by_commit_waits_for_the_merge() {
    let home = HermeticHome::new();
    for (path, broken, repaired) in [
        (CONFIG, "[]\n", Some("{}\n")),
        (".planning/state.json", "{}\n", None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (origin, root) = (&dir.path().join("origin"), &dir.path().join("project"));
        std::fs::create_dir(origin).unwrap();
        gsd_repo(origin, "develop");
        commit(origin, path, broken);
        clone(origin, root);
        let own = refused(&home, &[], root);
        assert_never_says(&own, &["git merge"]);
        match repaired {
            Some(text) => commit(origin, path, text),
            None => {
                git(origin, &["rm", "-q", path]);
                git(origin, &["commit", "-q", "-m", "untrack"]);
            }
        }
        git(root, &["fetch", "-q", "origin"]);

        let text = refused(&home, &[], root);
        // WR-82: `doctor` says so too, or following it in order makes the two diverge.
        let check = match repaired {
            Some(_) => "base branch",
            None => "ignore rules",
        };
        let found = doctor_setup(&home, root).into_iter();
        let found = found.filter(|finding| finding["check"] == check);
        let repair: Vec<_> = found.map(|one| one["repair"].to_string()).collect();
        assert_says(&text, &[path]);
        for text in [&text, &repair[0]] {
            assert_says(text, &["`git merge --ff-only refs/remotes/origin/develop`"]);
            assert_never_says(text, &["git rm", "and commit"]);
        }
        follow_all(root, &repair[0]);
        assert_eq!(doctor_unpushed(&home, root)["severity"], "ok");
        init_ok(&home, &[], root);
    }
}

/// WR-81: a clone from before the project was set up with GSD has a `develop` that only
/// lacks origin's commits. `init` and `doctor` name the merge, wherever `develop` is checked
/// out, and not a second `/gsd-new-project`; the merge is all it takes. A `develop` with a
/// commit of its own gets no merge (#659).
#[test]
fn planning_files_that_wait_at_origin_are_merged_and_not_made_again() {
    let home = HermeticHome::new();
    let old_clone = |dir: &Path, ahead, holder| {
        let origin = dir.join("origin");
        std::fs::create_dir(&origin).unwrap();
        plain_repo(&origin, "develop");
        commit(&origin, ".gitignore", RULES);
        behind_this_origin(dir, ahead, holder, (CONFIG, "{}\n"))
    };
    for (ahead, holder) in behind_cases() {
        let case = format!("ahead: {ahead}, develop is checked out {holder}");
        let dir = tempfile::tempdir().unwrap();
        let (root, at) = &old_clone(dir.path(), ahead, holder);
        let there = if holder == "outside" { at } else { root };

        let text = refused(&home, &[], root);
        let repair = doctor_base_repair(&home, root);
        for text in [&text, &repair] {
            assert_eq!(
                text.contains("git merge"),
                !ahead && holder != "below",
                "{case}: {text}"
            );
            assert_eq!(text.contains(" merge --ff-only "), !ahead, "{case}: {text}");
            assert_never_says(text, &["/gsd-new-project", "git push"]);
        }
        if ahead {
            assert_eq!(repair, "run `devflow init`", "{case}");
            assert_says(&text, &["Bring the planning files to `develop`"]);
            continue;
        }
        follow_all(there, if holder == "here" { &repair } else { &text });
        init_ok(&home, &[], root);
        assert_eq!(doctor_problems(&home, root), [""; 0], "{case}");
    }

    // `main` has the files too. Bringing them from there would leave `develop` behind.
    let dir = tempfile::tempdir().unwrap();
    let (root, _) = &old_clone(dir.path(), false, "here");
    git(root, &["branch", "main", "origin/develop"]);
    let text = refused(&home, &[], root);
    assert_says(
        &text,
        &["`git merge --ff-only refs/remotes/origin/develop`"],
    );
    assert_never_says(&text, &["git merge main", "git merge refs/heads/main"]);

    // With `develop` set by name.
    write(root, "devflow.toml", "base_branch = \"develop\"\n");
    for text in [refused(&home, &[], root), doctor_base_repair(&home, root)] {
        assert_says(
            &text,
            &["`git merge --ff-only refs/remotes/origin/develop`"],
        );
    }

    // D-02: also while `topic` is the one local branch that has the files. `--base` and
    // devflow.toml still choose it, and after the merge `develop` is the base.
    std::fs::remove_file(root.join("devflow.toml")).unwrap();
    git(root, &["switch", "-q", "-c", "topic", "origin/develop"]);
    let text = refused(&home, &[], root);
    assert_says(&text, &["`devflow init --base <branch>`"]);
    let repair = doctor_base_repair(&home, root);
    for text in [&text, &repair] {
        assert_says(
            text,
            &["`git switch develop` and then `git merge --ff-only refs/remotes/origin/develop`"],
        );
    }
    let names_topic = &["devflow.toml names `topic`"];
    assert_says(&init_ok(&home, &["--base", "topic"], root), names_topic);
    // It names `topic` now, which is then the base without the flag.
    assert_says(&init_ok(&home, &[], root), names_topic);
    std::fs::remove_file(root.join("devflow.toml")).unwrap();
    follow_all(root, &text);
    let text = init_ok(&home, &[], root);
    assert_says(&text, &["devflow.toml names `develop`"]);

    // Control: origin's commits do not bring the files.
    let dir = tempfile::tempdir().unwrap();
    let origin = dir.path().join("origin");
    std::fs::create_dir(&origin).unwrap();
    plain_repo(&origin, "develop");
    let (root, _) = &behind_this_origin(dir.path(), false, "here", OTHER_WORK);
    assert_says(&refused(&home, &[], root), &["`/gsd-new-project`"]);
    assert_eq!(doctor_base_repair(&home, root), "run `devflow init`");
}

/// A project below `dir` whose local `develop` has the ignore rules and no planning files. It is
/// strictly `behind` origin's, has `diverged` with a commit of its own, took the files in and
/// `deleted` them, is `level` with origin's, or is `absent` from this clone. `at_origin` is whether origin's `develop` has the files, `None` for no
/// origin. The branches `others` have them. `holder` is as in [`behind_origin`], and with
/// `develop` absent a `main` without the files is checked out. Gives the project and the
/// directory that has `develop`.
fn choice_project(
    dir: &Path,
    at_origin: Option<bool>,
    develop: &str,
    others: &[&str],
    holder: &str,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let (origin, root) = (dir.join("origin"), dir.join("project"));
    std::fs::create_dir(&origin).unwrap();
    plain_repo(&origin, "develop");
    commit(&origin, ".gitignore", RULES);
    git(&origin, &["switch", "-q", "-c", "files"]);
    commit_planning_files(&origin);
    git(&origin, &["switch", "-q", "develop"]);
    clone(&origin, &root);
    for other in others {
        git(&root, &["branch", "-q", other, "refs/remotes/origin/files"]);
    }
    git(&root, &["branch", "-q", "main", "develop"]);
    match develop {
        "diverged" => commit(&root, "ours.txt", "not pushed\n"),
        "deleted" => {
            git(&root, &["merge", "-q", "refs/remotes/origin/files"]);
            git(&root, &["rm", "-q", "-r", ".planning"]);
            git(&root, &["commit", "-q", "-m", "without the files"]);
        }
        "absent" => {
            git(&root, &["switch", "-q", "main"]);
            git(&root, &["branch", "-q", "-D", "develop"]);
        }
        _ => {}
    }
    match at_origin {
        Some(true) => git(&origin, &["merge", "-q", "files"]),
        Some(false) => {}
        None => git(&root, &["remote", "remove", "origin"]),
    }
    if at_origin.is_some() {
        git(&origin, &["branch", "-q", "-D", "files"]);
        git(&root, &["fetch", "-q", "--prune", "origin"]);
    }
    if develop == "absent" || holder == "here" {
        return (root.clone(), root);
    }
    git(&root, &["switch", "-q", "main"]);
    let at = match holder {
        "nowhere" => return (root.clone(), root),
        "below" | "gone" => root.join(".worktrees/the base"),
        _ => dir.join("outside"),
    };
    let to = at.to_str().unwrap();
    git(&root, &["worktree", "add", "-q", to, "develop"]);
    if holder == "gone" {
        std::fs::remove_dir_all(&at).unwrap();
        return (root.clone(), root);
    }
    (root, at)
}

/// The commands in `text` that a shell runs with git.
fn git_commands(text: &str) -> Vec<&str> {
    let named = text.split('`').skip(1).step_by(2);
    named.filter(|part| part.starts_with("git ")).collect()
}

/// D-02 [operator 2026-12-29, #659 A]: without `--base` and a usable `base_branch`, `init` takes
/// `develop` or nothing. The refusal lists the local branches that have the planning files, one
/// or several, and says whether origin's `develop` has them. Each way it names, and `doctor`'s
/// repair for the base, is followed to a set-up project.
#[test]
fn init_takes_no_branch_but_develop_on_its_own() {
    let home = HermeticHome::new();
    let (has, lacks, gone) = (
        "the last fetched `origin/develop` has it",
        "the last fetched `origin/develop` does not have it",
        "`origin/develop` is not in this clone",
    );
    let makes_develop = format!("run `{DEVELOP_FROM_ORIGIN}`");
    let mut rows = Vec::new();
    for others in [&["alpha"][..], &["alpha", "beta"], &[]] {
        if !others.is_empty() {
            for (at_origin, develop, said) in [
                (Some(false), "level", lacks),
                (Some(false), "absent", lacks),
                (None, "level", gone),
                (None, "absent", gone),
            ] {
                rows.push((at_origin, develop, others, "nowhere", said, "base"));
            }
        }
        for holder in HOLDERS {
            rows.push((Some(true), "behind", others, holder, has, "merge"));
        }
        rows.push((Some(true), "absent", others, "here", has, "branch"));
        for develop in ["diverged", "deleted"] {
            rows.push((Some(true), develop, others, "here", has, "bring"));
        }
    }
    for (at_origin, develop, others, holder, said, way) in rows {
        let case = format!("{at_origin:?}, {develop} {holder}, others: {others:?}");
        for by_doctor in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (root, at) = &choice_project(dir.path(), at_origin, develop, others, holder);
            let there = if holder == "outside" { at } else { root };
            let text = refused(&home, &[], root);
            assert!(text.contains(said), "{case}: no {said:?}: {text}");
            for other in others {
                assert!(text.contains(&format!("`{other}`")), "{case}: {text}");
            }
            if others.is_empty() {
                assert_says(
                    &text,
                    &["no local branch that phases can start from has it"],
                );
            }
            assert_never_says(&text, &["`main`", "/gsd-new-project"]);
            assert_says(&text, &["`devflow init --base <branch>`"]);
            let named = git_commands(&text);
            let is_named = |what: &str| named.iter().any(|command| command.contains(what));
            assert_eq!(is_named("merge "), way == "merge", "{case}: {text}");
            assert_eq!(is_named("git branch "), way == "branch", "{case}: {text}");
            let repair = doctor_base_repair(&home, root);
            // It says how to get a `develop` that is only at origin, also one without the files.
            let by_init = way == "bring" || (way == "base" && repair != makes_develop);
            assert_eq!(repair == "run `devflow init`", by_init, "{case}: {repair}");
            let only_at_origin = at_origin.is_some() && develop == "absent";
            assert_eq!(repair == makes_develop, only_at_origin, "{case}: {repair}");

            // The other way: a branch the refusal listed.
            if let Some(other) = others.last() {
                let text = init_ok(&home, &["--base", other], root);
                assert_says(&text, &[&format!("devflow.toml names `{other}`")]);
                assert_eq!(doctor_problems(&home, root), [""; 0], "{case}");
                std::fs::remove_file(root.join("devflow.toml")).unwrap();
            }
            match way {
                "base" => continue,
                // By hand, since no command is sure to do it.
                "bring" => {
                    assert_eq!(named, [""; 0], "{case}: {text}");
                    assert_says(&text, &["Bring the planning files to `develop`"]);
                    let files = "refs/remotes/origin/develop";
                    git(there, &["checkout", "-q", files, "--", ".planning"]);
                    git(there, &["commit", "-q", "-m", "the files"]);
                }
                _ if by_doctor => follow_all(there, &repair),
                _ => follow_all(there, &text),
            }
            init_ok(&home, &[], root);
            let settings = std::fs::read_to_string(root.join("devflow.toml")).unwrap();
            assert_eq!(settings, "base_branch = \"develop\"\n", "{case}");
            assert_eq!(doctor_problems(&home, root), [""; 0], "{case}");
        }
    }

    // With no branch to offer, what is missing is said as before, now with the two facts.
    for (at_origin, develop, said) in [
        (None, "level", gone),
        (Some(false), "level", lacks),
        (Some(false), "absent", lacks),
        (None, "absent", gone),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (root, _) = &choice_project(dir.path(), at_origin, develop, &[], "here");
        let text = refused(&home, &[], root);
        assert_says(
            &text,
            &["no local branch that phases can start from has it", said],
        );
        let make = at_origin.is_some() && develop == "absent";
        assert_eq!(text.contains(DEVELOP_FROM_ORIGIN), make, "{text}");
        assert_eq!(text.contains("/gsd-new-project"), !make, "{text}");
        assert_never_says(&text, &["git merge"]);
    }
}

/// Finding 2 of #659: `develop` deleted the planning files and origin only has other commits.
/// The merge of the two succeeds and keeps the deletion, so neither `init` nor `doctor` names it
/// as the way to the files. Control: that merge, run here.
#[test]
fn a_merge_that_would_not_bring_the_planning_files_is_not_named() {
    let home = HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let (root, _) = &choice_project(dir.path(), Some(true), "deleted", &[], "here");
    commit(&dir.path().join("origin"), OTHER_WORK.0, OTHER_WORK.1);
    git(root, &["fetch", "-q", "origin"]);

    let text = refused(&home, &[], root);
    for text in [&text, &doctor_base_repair(&home, root)] {
        assert_never_says(text, &["git merge", "git rebase", "git switch"]);
        assert_says(text, &["`devflow init`"]);
    }
    let bring = "Bring the planning files to `develop`";
    assert_says(&text, &["the last fetched `origin/develop` has it", bring]);

    git(
        root,
        &["merge", "-q", "--no-edit", "refs/remotes/origin/develop"],
    );
    assert!(root.join(OTHER_WORK.0).exists());
    assert!(!root.join(CONFIG).exists(), "control: the merge brought it");
    refused(&home, &[], root);
}

/// WR-51, IN-55: an `init` with nothing to commit goes on behind origin, since it cannot
/// make the two diverge. It and `doctor` name the merge and not a push git would reject.
#[test]
fn a_set_up_base_that_is_behind_is_told_to_merge() {
    let home = HermeticHome::new();
    for (ahead, holder) in behind_cases() {
        let case = format!("ahead: {ahead}, develop is checked out {holder}");
        let dir = tempfile::tempdir().unwrap();
        let (root, at) = &behind_origin(dir.path(), ahead, holder, Some(RULES), OTHER_WORK);
        let there = if holder == "outside" { at } else { root };

        let text = init_ok(&home, &[], root);
        assert_says(&text, &["devflow.toml names `develop`", "`git "]);
        let finding = doctor_unpushed(&home, root);
        assert_eq!(finding["severity"], "warn", "{case}: {finding}");
        let repair = finding["repair"].as_str().unwrap();
        for text in [&*text, repair] {
            let merge = text.find("merge ");
            let push = text.find("git push");
            assert!(merge.is_some(), "{case}: {text}");
            assert_eq!(push.is_some(), ahead, "{case}: {text}");
            assert!(push.is_none() || merge < push, "{case}: {text}");
        }
        assert_says(&init_ok(&home, &[], root), &["already set up", "merge "]);

        git(&dir.path().join("origin"), &["switch", "-q", "--detach"]);
        follow_all(there, repair);
        assert_eq!(doctor_unpushed(&home, root)["severity"], "ok", "{case}");
        let text = init_ok(&home, &[], root);
        assert_never_says(&text, &["merge", "git push"]);
    }
}

/// The operator's `devflow.toml`, which git ignores, and the one an incoming commit tracks.
const MINE: &str = "base_branch = \"develop\"\ncapture_retention = 7\n";
const THEIRS: &str = "base_branch = \"develop\"\ncapture_retention = 3\n";

/// Whether `text` says to move `devflow.toml` out of the checkout first.
fn says_to_move(text: &str) -> bool {
    text.contains("ove `devflow.toml` out of ")
}

/// Do what `text` says about the checkout `there`, whose `devflow.toml` is the operator's: move
/// it out where the text says so and the operator `heeds` that, then run the commands in `from`.
/// Gives whether the operator still has `mine`, moved or in place.
fn keeps_settings(from: &Path, there: &Path, text: &str, heeds: bool, mine: &str) -> bool {
    let elsewhere = tempfile::tempdir().unwrap();
    let (file, moved) = (
        there.join("devflow.toml"),
        elsewhere.path().join("mine.toml"),
    );
    if heeds && says_to_move(text) {
        std::fs::rename(&file, &moved).unwrap();
    }
    follow_all(from, text);
    let is_mine = |path: &Path| std::fs::read_to_string(path).is_ok_and(|text| text == mine);
    is_mine(&file) || is_mine(&moved)
}

/// #661 item 3: on a detached `HEAD`, `init` names `git switch <branch>`, and git makes a local
/// branch from one that only a remote has, whatever the remote and the branch are called and
/// wherever the clone keeps its branches. So the move is named when any ref leads to one.
/// Control: without the move the same switch loses the operator's file. Second control: with no
/// file there is nothing to move.
#[test]
fn a_switch_from_a_detached_head_keeps_an_untracked_devflow_toml() {
    let home = HermeticHome::new();
    const ELSEWHERE: &str = "+refs/heads/*:refs/kept/origin/*";
    let cases = [
        ("origin", "develop", None),
        ("upstream", "develop", None),
        ("origin", "topic/HEAD", None),
        ("origin", "develop", Some(ELSEWHERE)),
    ];
    for ((remote, branch, refspec), heeds) in cases
        .into_iter()
        .flat_map(|case| [(case, true), (case, false)])
    {
        let case = format!("{branch} of {remote}, fetched by {refspec:?}, moved: {heeds}");
        let dir = tempfile::tempdir().unwrap();
        let (theirs, root) = (dir.path().join("theirs"), dir.path().join("project"));
        std::fs::create_dir(&theirs).unwrap();
        gsd_repo(&theirs, "main");
        git(&theirs, &["switch", "-q", "-c", branch]);
        commit(&theirs, "devflow.toml", THEIRS);
        git(&theirs, &["switch", "-q", "main"]);
        let (from, to) = (theirs.to_str().unwrap(), root.to_str().unwrap());
        git(dir.path(), &["clone", "-q", "-o", remote, from, to]);
        configure(&root);
        git(&root, &["switch", "-q", "--detach"]);
        if let Some(refspec) = refspec {
            git(
                &root,
                &["config", &format!("remote.{remote}.fetch"), refspec],
            );
            git(&root, &["fetch", "-q", remote]);
            git(
                &root,
                &[
                    "update-ref",
                    "-d",
                    &format!("refs/remotes/{remote}/{branch}"),
                ],
            );
        }
        write(&root, ".git/info/exclude", "devflow.toml\n");
        assert!(!says_to_move(&refused(&home, &[], &root)), "{case}");
        write(&root, "devflow.toml", MINE);

        let text = refused(&home, &[], &root);
        assert_says(&text, &["HEAD is detached", "`git switch <branch>`"]);
        assert!(says_to_move(&text), "{case}: {text}");
        let text = text.replace("<branch>", branch);
        let kept = keeps_settings(&root, &root, &text, heeds, MINE);
        assert_eq!(kept, heeds, "{case}: {text}");
    }
}

/// A place where `init` or `doctor` names a merge of origin's `develop`.
#[derive(Debug, Clone, Copy)]
enum MergeSite {
    /// The planning config of `develop` cannot be used, and origin has commits.
    Config,
    /// `develop` tracks a derived file, and origin has commits.
    Derived,
    /// `develop` lacks the ignore rules, and origin has commits.
    Rules,
    /// Nothing is to be set up: `init`'s notice.
    Notice,
    /// Origin has the planning files.
    PlanningFiles,
}

/// The project of `site` below `dir`, as [`behind_origin`] gives it, where origin's last commit
/// tracks [`THEIRS`] and the repository ignores a `devflow.toml` by a rule of its own.
fn merge_project(
    dir: &Path,
    site: MergeSite,
    ahead: bool,
    holder: &str,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let origin = dir.join("origin");
    let (root, there) = match site {
        MergeSite::PlanningFiles => choice_project(dir, Some(true), "behind", &[], holder),
        MergeSite::Rules => behind_origin(dir, ahead, holder, None, OTHER_WORK),
        MergeSite::Notice => behind_origin(dir, ahead, holder, Some(RULES), OTHER_WORK),
        MergeSite::Config | MergeSite::Derived => {
            std::fs::create_dir(&origin).unwrap();
            gsd_repo(&origin, "develop");
            commit(&origin, ".gitignore", RULES);
            match site {
                MergeSite::Config => commit(&origin, CONFIG, "[]\n"),
                _ => commit(&origin, ".planning/state.json", "{}\n"),
            }
            behind_this_origin(dir, ahead, holder, OTHER_WORK)
        }
    };
    commit(&origin, "devflow.toml", THEIRS);
    git(&root, &["fetch", "-q", "origin"]);
    write(&root, ".git/info/exclude", "devflow.toml\n");
    (root, there)
}

/// #659 B, finding 1: git replaces an ignored `devflow.toml` in silence when a merge or a switch
/// brings one, and no flag stops it for diverged branches. So where `init` or `doctor` names
/// such a command, whoever does what the text says keeps the file. The file is the operator's
/// all along and never removed here. Controls: without the move the same commands lose it; and
/// one that is only in the project's directory is not named for a merge in another worktree.
#[test]
fn no_command_of_init_or_doctor_replaces_an_untracked_devflow_toml() {
    use MergeSite as Site;
    let sites = [
        Site::Config,
        Site::Derived,
        Site::Rules,
        Site::Notice,
        Site::PlanningFiles,
    ];
    let merges = |site: Site| {
        let home = HermeticHome::new();
        for (ahead, holder) in behind_cases() {
            // No merge is named for a diverged `develop` without the files.
            if ahead && matches!(site, Site::PlanningFiles) {
                continue;
            }
            for by_doctor in [false, true] {
                for heeds in [true, false] {
                    let case = format!(
                        "{site:?}, ahead: {ahead}, develop is checked out {holder}, by doctor: \
                         {by_doctor}, moved: {heeds}"
                    );
                    let dir = tempfile::tempdir().unwrap();
                    let (root, there) = &merge_project(dir.path(), site, ahead, holder);
                    let from = if holder == "outside" { there } else { root };
                    // For the files that wait at origin no base may be named.
                    let mine = match site {
                        Site::PlanningFiles => "capture_retention = 7\n",
                        _ => MINE,
                    };
                    let answer = || {
                        if !by_doctor {
                            return match site {
                                Site::Notice => init_ok(&home, &[], root),
                                _ => refused(&home, &[], root),
                            };
                        }
                        let finding = match site {
                            Site::Config | Site::PlanningFiles => doctor_base(&home, root),
                            Site::Derived => doctor_rules(&home, root),
                            Site::Rules | Site::Notice => doctor_unpushed(&home, root),
                        };
                        finding["repair"].as_str().unwrap().to_string()
                    };
                    write(root, "devflow.toml", mine);
                    if there != root {
                        let text = answer();
                        assert!(!says_to_move(&text), "{case}: {text}");
                        write(there, "devflow.toml", mine);
                    }
                    let mut text = answer();
                    // A push of `doctor`'s or of the notice's is not what this is about.
                    if let Some(push) = text.find("then run `git push").or(text.find("push it: `"))
                    {
                        text.truncate(push);
                    }
                    let kept = keeps_settings(from, there, &text, heeds, mine);
                    assert_eq!(kept, heeds, "{case}: {text}");
                }
            }
        }
    };
    std::thread::scope(|scope| {
        for site in sites {
            scope.spawn(move || merges(site));
        }
    });

    let home = HermeticHome::new();
    // `develop` has the file and lacks the rules, and is checked out nowhere or in a worktree
    // that is gone.
    for (holder, heeds) in [
        ("nowhere", true),
        ("nowhere", false),
        ("gone", true),
        ("gone", false),
    ] {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        git(root, &["branch", "topic"]);
        commit(root, "devflow.toml", THEIRS);
        git(root, &["switch", "-q", "topic"]);
        if holder == "gone" {
            let at = root.join(".worktrees/base");
            git(
                root,
                &["worktree", "add", "-q", at.to_str().unwrap(), "develop"],
            );
            std::fs::remove_dir_all(&at).unwrap();
        }
        write(root, ".git/info/exclude", "devflow.toml\n");
        write(root, "devflow.toml", MINE);
        let text = refused(&home, &[], root);
        assert_says(&text, &["`git switch develop`"]);
        assert_eq!(
            keeps_settings(root, root, &text, heeds, MINE),
            heeds,
            "{holder}: {text}"
        );
    }

    // Only `main` has the planning files, and it has the file too, with and without a `develop`.
    const NO_BASE: &str = "capture_retention = 7\n";
    for (has_develop, heeds) in [(true, true), (true, false), (false, true), (false, false)] {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        plain_repo(root, "main");
        git(root, &["branch", "topic"]);
        if has_develop {
            git(root, &["branch", "develop"]);
        }
        commit_planning_files(root);
        commit(root, "devflow.toml", "capture_retention = 3\n");
        git(root, &["switch", "-q", "topic"]);
        write(root, ".git/info/exclude", "devflow.toml\n");
        write(root, "devflow.toml", NO_BASE);
        let text = refused(&home, &[], root);
        let kept = keeps_settings(root, root, &text, heeds, NO_BASE);
        assert_eq!(kept, heeds, "develop is there: {has_develop}: {text}");
    }

    // No branch is checked out, and which one to check out is the operator's choice.
    for heeds in [true, false] {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        git(root, &["branch", "topic"]);
        commit(root, "devflow.toml", THEIRS);
        git(root, &["switch", "-q", "--detach", "topic"]);
        write(root, ".git/info/exclude", "devflow.toml\n");
        write(root, "devflow.toml", MINE);
        let text = refused(&home, &[], root);
        assert_says(&text, &["`git switch <branch>`"]);
        let text = text.replace("<branch>", "develop");
        assert_eq!(
            keeps_settings(root, root, &text, heeds, MINE),
            heeds,
            "{text}"
        );
        // Control: no branch has the file.
        git(root, &["switch", "-q", "--detach", "topic"]);
        git(root, &["branch", "-q", "-D", "develop"]);
        write(root, "devflow.toml", MINE);
        let text = refused(&home, &[], root);
        assert!(!says_to_move(&text), "{text}");
    }
}

/// D-09, D-11: `doctor`, `start` and `init` send the operator the same way, and that way
/// works: each command they name is run and the next answer shows it.
#[test]
fn doctor_start_and_init_name_the_same_way_out() {
    let home = HermeticHome::new();

    // Only origin has `develop`, and `main` is checked out, with and without the files.
    for on_main in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (origin, root) = (&dir.path().join("origin"), &dir.path().join("project"));
        std::fs::create_dir(origin).unwrap();
        plain_repo(origin, "main");
        if on_main {
            commit_planning_files(origin);
        }
        git(origin, &["switch", "-q", "-c", "develop"]);
        if !on_main {
            commit_planning_files(origin);
        }
        git(origin, &["branch", "trunk"]);
        git(origin, &["switch", "-q", "main"]);
        clone(origin, root);

        let named = format!("`{DEVELOP_FROM_ORIGIN}`");
        assert_says(&doctor_base_repair(&home, root), &[&named]);
        assert_says(&start_refusal(&home, root), &[&named]);
        let text = refused(&home, &[], root);
        assert_says(&text, &["`devflow init`"]);
        assert_never_says(&text, &["git switch -c", "/gsd-new-project"]);

        // The same clone with a base that only origin has.
        write(root, "devflow.toml", "base_branch = \"trunk\"\n");
        let command = "git branch trunk refs/remotes/origin/trunk";
        let named = format!("`{command}`");
        assert_says(&doctor_base_repair(&home, root), &[&named]);
        assert_says(&start_refusal(&home, root), &[&named]);
        follow(root, &refused(&home, &[], root), command);
        assert_eq!(doctor_base(&home, root)["severity"], "ok");
        std::fs::remove_file(root.join("devflow.toml")).unwrap();
        git(root, &["branch", "-q", "-D", "trunk"]);

        follow(root, &text, DEVELOP_FROM_ORIGIN);
        git(root, &["switch", "-q", "develop"]);
        init_ok(&home, &[], root);
    }

    // `develop` has no planning files, and `trunk`, which is checked out, has them.
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    plain_repo(root, "develop");
    git(root, &["switch", "-q", "-c", "trunk"]);
    commit_planning_files(root);
    assert_says(&doctor_base_repair(&home, root), &["`devflow init`"]);
    assert_says(&start_refusal(&home, root), &["`devflow init`"]);
    // The same, with `develop` named by the operator: the file has to come to it.
    write(root, "devflow.toml", "base_branch = \"develop\"\n");
    let repair = doctor_base_repair(&home, root);
    assert_says(&repair, &["correct `.planning/config.json` on `develop`"]);
    assert_says(&refused(&home, &[], root), &[&repair]);
    assert_says(&start_refusal(&home, root), &["`devflow init`"]);
    std::fs::remove_file(root.join("devflow.toml")).unwrap();

    // `init` takes no branch but `develop` without being told (#659).
    let text = refused(&home, &[], root);
    assert_says(&text, &["`trunk`", "`devflow init --base <branch>`"]);
    init_ok(&home, &["--base", "trunk"], root);
    assert_eq!(
        std::fs::read_to_string(root.join("devflow.toml")).unwrap(),
        "base_branch = \"trunk\"\n"
    );
    assert_eq!(doctor_base(&home, root)["severity"], "ok");

    // The rest has a local `develop` that is checked out and has the files.
    let dir = tempfile::tempdir().unwrap();
    let (origin, root) = (&dir.path().join("origin"), &dir.path().join("project"));
    std::fs::create_dir(origin).unwrap();
    gsd_repo(origin, "develop");
    git(origin, &["branch", "trunk"]);
    git(origin, &["branch", "main"]);
    clone(origin, root);

    // `devflow.toml` names a branch that only origin has. Making it is the way on.
    write(root, "devflow.toml", "base_branch = \"trunk\"\n");
    let command = "git branch trunk refs/remotes/origin/trunk";
    let named = format!("`{command}`");
    assert_says(&doctor_base_repair(&home, root), &[&named]);
    assert_says(&start_refusal(&home, root), &[&named]);
    let text = refused(&home, &[], root);
    assert_says(
        &text,
        &["`trunk`, which devflow.toml names, is only at origin"],
    );
    assert_eq!(git_commands(&text), [command]);
    follow(root, &text, command);
    git(root, &["switch", "-q", "trunk"]);
    init_ok(&home, &[], root);
    assert_eq!(
        std::fs::read_to_string(root.join("devflow.toml")).unwrap(),
        "base_branch = \"trunk\"\n"
    );
    git(root, &["switch", "-q", "develop"]);

    // It names `main`, which only origin has too. That one must not be made.
    write(root, "devflow.toml", "base_branch = \"main\"\n");
    let repair = doctor_base_repair(&home, root);
    assert_says(
        &repair,
        &["set `base_branch` in devflow.toml", "remove that line"],
    );
    let start = start_refusal(&home, root);
    assert_says(&start, &["`main` is the production branch"]);
    let text = refused(&home, &[], root);
    assert_says(&text, &["`main`", "`develop`", &repair]);
    for text in [&repair, &start, &text] {
        assert_never_says(text, &["git branch main"]);
    }
    std::fs::remove_file(root.join("devflow.toml")).unwrap();
    init_ok(&home, &[], root);

    // It names the right base beside a value of the wrong type.
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    let quoted = "base_branch = \"develop\"\ncapture_retention = \"5\"\n";
    write(root, "devflow.toml", quoted);
    let fix = "correct devflow.toml";
    for finding in &doctor_setup(&home, root)[..2] {
        assert_eq!(finding["repair"], fix, "{finding}");
    }
    assert_says(&start_refusal(&home, root), &["devflow.toml"]);
    assert_says(&refused(&home, &[], root), &[fix]);
    let text = refused_by(init_with_env(&home, "develop", root), &[root]);
    assert_says(&text, &[fix]);
    write(root, "devflow.toml", &quoted.replace("\"5\"", "5"));
    init_ok(&home, &[], root);
    assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
}

/// The file may be kept from other users, so the one that replaces it is too. No usual umask
/// gives a new file this mode.
#[test]
fn an_edited_devflow_toml_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    write(root, "devflow.toml", "# mine\n");
    let path = root.join("devflow.toml");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o604)).unwrap();
    init_ok(&home, &[], root);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o604);
}

/// D-07: `init` commits on the checked-out branch of the directory it is given, so it takes
/// only the top of the main work tree, with a branch and a commit there.
#[test]
fn init_refuses_the_wrong_place() {
    let home = HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        path
    };

    let plain = at("plain");
    let text = refused(&home, &[], &plain);
    assert_says(&text, &["no git work tree here", "not a git repository"]);

    let bare = at("bare");
    git(&bare, &["init", "-q", "--bare"]);
    let text = refused(&home, &[], &bare);
    assert_says(&text, &["this repository is bare"]);

    let root = at("project");
    gsd_repo(&root, "develop");
    let below = root.join("sub");
    std::fs::create_dir(&below).unwrap();
    let text = refused_by(devflow(&home, &["init"], &below), &[&root, &below]);
    assert_says(&text, &["below the top directory of the repository"]);
    let text = refused(&home, &[], &root.join(".git"));
    assert_says(&text, &["inside the repository's `.git`"]);

    // Each of these has the files `init` looks for, so nothing else can refuse them.
    let linked = dir.path().join("linked");
    let to = linked.to_str().unwrap();
    git(&root, &["worktree", "add", "-q", "-b", "topic", to]);
    let text = refused_by(devflow(&home, &["init"], &linked), &[&root, &linked]);
    assert_says(&text, &["a linked worktree"]);

    git(&root, &["switch", "-q", "--detach"]);
    let text = refused(&home, &[], &root);
    assert_says(&text, &["HEAD is detached", "`git switch <branch>`"]);
    git(&root, &["switch", "-q", "develop"]);

    let unborn = at("unborn");
    git(&unborn, &["init", "-q", "-b", "develop"]);
    let text = refused(&home, &[], &unborn);
    assert_says(&text, &["no commit yet"]);

    // Control: the same project, at its top and on its branch.
    init_ok(&home, &[], &root);
}

/// D-07: `init` commits, so nobody else's work may lie around. It names the files, GSD's
/// own runtime files included, and leaves out what the new ignore rules will cover.
#[test]
fn init_refuses_a_dirty_tree_naming_the_files() {
    let staged: Edit = |root| {
        write(root, "staged.txt", "mine\n");
        git(root, &["add", "staged.txt"]);
    };
    let unstaged: Edit = |root| write(root, "README.md", "mine\n");
    let untracked: Edit = |root| write(root, "notes/new.txt", "mine\n");
    for (edits, named) in [
        (&[staged][..], &["`staged.txt`"][..]),
        (&[unstaged], &["`README.md`"]),
        (&[untracked], &["`notes/new.txt`"]),
        (
            &[staged, unstaged, untracked],
            &["`staged.txt`", "`README.md`", "`notes/new.txt`"],
        ),
    ] {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        for edit in edits {
            edit(root);
        }
        let text = refused(&home, &[], root);
        assert_says(&text, &["uncommitted or untracked", "Commit or remove"]);
        assert_says(&text, named);
    }

    // The status `read_tree` hides: a changed GSD runtime file that the branch tracks.
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    commit(root, ".gitignore", RULES);
    git(root, &["switch", "-q", "-c", "topic"]);
    commit(root, ".planning/state.json", "{}\n");
    write(root, ".planning/state.json", "{\"changed\": 1}\n");
    let text = refused(&home, &[], root);
    let named = "uncommitted or untracked files: `.planning/state.json`;";
    assert_says(&text, &[named]);

    // `.gitignore` is a file like any other when `init` has no line to add to it.
    git(root, &["checkout", "-q", "--", ".planning/state.json"]);
    write(root, ".gitignore", &format!("{RULES}mine/\n"));
    let text = refused(&home, &[], root);
    assert_says(&text, &["uncommitted or untracked files: `.gitignore`;"]);

    // Control: what the new rules cover is in nobody's way.
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    for path in [
        ".planning/state.json",
        ".planning/milestone.lock",
        ".worktrees/phase-01/\u{e9}.txt",
        ".devflow/notes.txt",
        "sub/devflow.toml",
    ] {
        write(root, path, "{}\n");
    }
    let listed = git_answer(root, &["status", "--porcelain", "--untracked-files=all"]);
    assert_eq!(listed.lines().count(), 5, "control: {listed}");
    init_ok(&home, &[], root);
    assert_eq!(git_answer(root, &["status", "--porcelain"]), "");
}

/// D-07, #658: a rule such as `/.devflow/` holds at the root alone, and `init` adds no rule
/// for a `devflow.toml` that the base tracks. A nested file of that name is then one that
/// `git status` lists, so `init` names it and `doctor` counts it.
#[test]
fn nested_run_files_that_an_anchored_rule_misses_are_named() {
    let home = HermeticHome::new();
    let named = |root: &Path, nested: &[&str]| {
        for path in nested {
            write(root, path, "mine\n");
        }
        let status = git_answer(root, &["status", "--porcelain", "--untracked-files=all"]);
        assert_eq!(status.lines().count(), nested.len(), "control: {status}");
        let text = refused(&home, &[], root);
        for path in nested {
            assert_says(&text, &[&format!("`{path}`")]);
        }
        let findings = doctor_setup(&home, root);
        let checkout = findings.iter().find(|one| one["check"] == "clean checkout");
        let count = format!("{} uncommitted or untracked file(s)", nested.len());
        assert_eq!(checkout.unwrap()["detail"], count.as_str(), "{status}");
        // Control: without them nothing is in the way.
        for path in nested {
            std::fs::remove_file(root.join(path)).unwrap();
        }
        init_ok(&home, &[], root);
    };

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    let anchored: String = RULES.lines().map(|line| format!("/{line}\n")).collect();
    commit(root, ".gitignore", &anchored);
    named(
        root,
        &[
            "sub/.devflow/notes.txt",
            "sub/.worktrees/notes.txt",
            "sub/devflow.toml",
        ],
    );

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    commit(root, "devflow.toml", "base_branch = \"develop\"\n");
    named(root, &["sub/devflow.toml"]);
}

/// Finding 5 of #659: a rule for files called `x` says nothing of the run directories. Alone in
/// the base's `.gitignore` it leaves all five lines to commit, and beside rules that hold at the
/// root alone it covers no nested run file.
#[test]
fn a_rule_named_x_hides_no_run_file() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    commit(root, ".gitignore", "x\n");
    init_ok(&home, &[], root);
    let rules = std::fs::read_to_string(root.join(".gitignore")).unwrap();
    assert_eq!(rules, format!("x\n{RULES}"));

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    let anchored: String = RULES.lines().map(|line| format!("/{line}\n")).collect();
    commit(root, ".gitignore", &format!("x\n{anchored}"));
    init_ok(&home, &[], root);
    write(root, "sub/.devflow/notes", "mine\n");
    std::fs::remove_file(root.join("devflow.toml")).unwrap();
    assert_says(&refused(&home, &[], root), &["`sub/.devflow/notes`"]);
    let count = "1 uncommitted or untracked file(s)";
    assert_eq!(doctor_checkout(&home, root)["detail"], count);
}

/// Findings 6 and 7 of #659: git judges each run file by its own path. Nested rules of the base
/// cover GSD's files at any depth and DevFlow's in a directory whose name git escapes, so `init`
/// on a topic checkout and `doctor` count none of them. Without those rules both name or count
/// each, by the name it has on disk, with a control character in it escaped.
#[test]
fn nested_and_unusual_names_are_judged_by_the_bases_rules() {
    let home = HermeticHome::new();
    let files = [
        "sub/.planning/state.json",
        "sub/.planning/milestone.lock",
        "caf\u{e9}/.devflow/x.txt",
    ];
    for has_rules in [true, false] {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        git(root, &["branch", "topic"]);
        let anchored: String = RULES.lines().map(|line| format!("/{line}\n")).collect();
        commit(root, ".gitignore", &anchored);
        if has_rules {
            let of_gsd = ".planning/state.json\n.planning/milestone.lock\n";
            commit(root, "sub/.gitignore", of_gsd);
            commit(root, "caf\u{e9}/.gitignore", ".devflow/\n");
        }
        git(root, &["switch", "-q", "topic"]);
        for path in files {
            write(root, path, "mine\n");
        }
        if has_rules {
            init_ok(&home, &[], root);
            let detail = doctor_checkout(&home, root)["detail"].to_string();
            assert_eq!(detail, "\"nothing is uncommitted\"");
        } else {
            let text = refused(&home, &[], root);
            for path in files {
                assert_says(&text, &[&format!("`{path}`")]);
            }
            let detail = doctor_checkout(&home, root)["detail"].to_string();
            assert_eq!(detail, "\"3 uncommitted or untracked file(s)\"");
            write(root, "a\n\u{1b}[31mb \"c\"", "mine\n");
            let text = refused(&home, &[], root);
            assert_says(&text, &[r#"`a\n\u{1b}[31mb "c"`"#]);
            assert_never_says(&text, &["\u{1b}"]);
        }
    }
}

/// `doctor`'s finding on the files of the primary checkout.
fn doctor_checkout(home: &HermeticHome, root: &Path) -> serde_json::Value {
    let findings = doctor_setup(home, root).into_iter();
    let mut found = findings.filter(|finding| finding["check"] == "clean checkout");
    found.next().expect("a clean checkout check")
}

/// A checkout of `topic`, whose own `.gitignore` has the rules that `develop` lacks.
fn rules_on_topic_only(root: &Path) {
    gsd_repo(root, "develop");
    git(root, &["switch", "-q", "-c", "topic"]);
    commit(root, ".gitignore", RULES);
}

/// D-07: the commit has to land on the base, and rules on another branch give the base
/// none.
#[test]
fn init_refuses_when_the_base_is_not_checked_out() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    rules_on_topic_only(root);

    let text = refused(&home, &[], root);
    assert_says(&text, &["`develop` is not checked out", "`devflow init`"]);
    let by_flag = refused(&home, &["--base", "develop"], root);
    assert_says(&by_flag, &["`devflow init --base develop`"]);
    follow(root, &text, "git switch develop");
    init_ok(&home, &[], root);
}

/// WR-52: git does not check the base out a second time, so with another worktree on it the
/// commit is made there. Each text is followed to a set-up project, also when that worktree's
/// directory is gone and git only remembers it.
#[test]
fn init_names_a_way_when_a_worktree_holds_the_base() {
    let home = HermeticHome::new();
    for (holder, gone) in [
        ("below", false),
        ("outside", false),
        ("below", true),
        ("outside", true),
    ] {
        let case = format!("develop is checked out {holder}, gone: {gone}");
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("project");
        std::fs::create_dir(root).unwrap();
        gsd_repo(root, "develop");
        // It has one of the rules, so not all of them are missing.
        commit(root, ".gitignore", "target/\n.devflow/\n");
        git(root, &["switch", "-q", "-c", "topic"]);
        let at = match holder {
            "below" => root.join(".worktrees/base"),
            _ => dir.path().join("outside"),
        };
        let to = at.to_str().unwrap();
        git(root, &["worktree", "add", "-q", to, "develop"]);
        if gone {
            std::fs::remove_dir_all(&at).unwrap();
        }

        let text = refused(&home, &[], root);
        assert_never_says(&text, &[dir.path().to_str().unwrap()]);
        if gone {
            assert_says(&text, &["`git worktree prune`"]);
            follow_all(root, &text);
            init_ok(&home, &[], root);
        } else {
            assert_says(&text, &["another worktree has `develop` checked out"]);
            assert_never_says(&text, &["git switch", "`.devflow/`"]);
            let place = if holder == "below" {
                "`.worktrees/base`"
            } else {
                "`git worktree list`"
            };
            assert!(text.contains(place), "{case}: {text}");
            let missing: Vec<_> = RULES.lines().filter(|line| *line != ".devflow/").collect();
            for line in &missing {
                assert_says(&text, &[&format!("`{line}`")]);
            }
            let rules = format!("target/\n.devflow/\n{}\n", missing.join("\n"));
            commit(&at, ".gitignore", &rules);
            let commits = git_answer(root, &["rev-list", "--count", "--all"]);
            init_ok(&home, &[], root);
            let after = git_answer(root, &["rev-list", "--count", "--all"]);
            assert_eq!(after, commits, "{case}: init made a commit");
            // IN-83: `doctor` does not ask to remove what the base's rules cover, which here
            // is `devflow.toml` and the worktree below. Control: another file still counts.
            let clean = || {
                let findings = doctor_setup(&home, root).into_iter();
                let mut found = findings.filter(|finding| finding["check"] == "clean checkout");
                found.next().expect("a clean checkout check")
            };
            let status = git_answer(root, &["status", "--porcelain"]);
            assert!(status.contains("?? devflow.toml"), "control: {status}");
            assert_eq!(clean()["severity"], "ok", "{case}: {}", clean());
            write(root, "new.txt", "");
            let one = "1 uncommitted or untracked file(s)";
            assert_eq!(clean()["detail"], one, "{case}");
        }
        assert_eq!(doctor_problems(&home, root), [""; 0], "{case}");
    }
}

/// D-07: with the rules on the base there is nothing to commit, so the checked-out branch
/// does not matter.
#[test]
fn init_on_a_topic_checkout_writes_only_the_config() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    rules_on_topic_only(root);
    git(root, &["branch", "-q", "-f", "develop", "topic"]);

    let kept = |mut all: Vec<(&'static str, String)>| {
        all.retain(|(name, _)| !["devflow.toml", ".devflow"].contains(name));
        all
    };
    let before = kept(snapshot(root));
    init_ok(&home, &[], root);
    assert_eq!(kept(snapshot(root)), before);
    assert_eq!(git_answer(root, &["status", "--porcelain"]), "");
    assert_eq!(
        std::fs::read_to_string(root.join("devflow.toml")).unwrap(),
        "base_branch = \"develop\"\n"
    );
}

/// D-07: `DEVFLOW_BASE_BRANCH` outranks the file `init` writes, so another value there
/// would undo the setup, also in a project that has it.
#[test]
fn init_refuses_a_differing_environment_base() {
    for set_up in [false, true] {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        git(root, &["branch", "topic"]);
        if set_up {
            init_ok(&home, &[], root);
        }
        let text = refused_by(init_with_env(&home, "topic", root), &[root]);
        assert_says(&text, &["`unset DEVFLOW_BASE_BRANCH`", "`topic`"]);
        assert_never_says(&text, &["already set up"]);

        let before = snapshot(root);
        let (ok, text) = run(init_with_env(&home, "develop", root));
        assert!(ok, "the same value was refused: {text}");
        if set_up {
            assert_eq!(snapshot(root), before, "{text}");
        }
        assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
    }
}

/// D-05: an ignore rule does nothing for a file git tracks. Untracking it is the
/// operator's step, and `init` names the command.
#[test]
fn init_refuses_a_derived_file_tracked_on_the_base() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    commit(root, ".planning/state.json", "{}\n");

    let text = refused(&home, &[], root);
    assert_says(
        &text,
        &["`develop` tracks files that GSD or DevFlow writes"],
    );
    let tracked = git_answer(root, &["ls-files", ".planning/state.json"]);
    assert_eq!(tracked, ".planning/state.json\n");
    follow(root, &text, "git rm --cached .planning/state.json");
    git(root, &["commit", "-q", "-m", "untrack"]);
    init_ok(&home, &[], root);
    assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
}

/// D-05, #658: a base must not track what is in a phase worktree either. Neither a file there
/// nor a worktree that was added by mistake, which git tracks as one entry, is ignored by the
/// new rules.
#[test]
fn a_base_that_tracks_a_file_under_worktrees_is_refused() {
    for a_worktree in [false, true] {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        if a_worktree {
            git(
                root,
                &["worktree", "add", "-q", "-b", "p1", ".worktrees/p1"],
            );
            git(root, &["add", ".worktrees/p1"]);
            git(root, &["commit", "-q", "-m", "a worktree"]);
        } else {
            commit(root, ".worktrees/notes.txt", "mine\n");
        }

        let text = refused(&home, &[], root);
        assert_says(
            &text,
            &["`develop` tracks files that GSD or DevFlow writes"],
        );
        let command = "git rm -r --cached .worktrees";
        let findings = doctor_setup(&home, root);
        let rules = findings.iter().find(|one| one["check"] == "ignore rules");
        let repair = rules.unwrap()["repair"].as_str().unwrap();
        assert_says(repair, &[&format!("`{command}`")]);

        follow(root, &text, command);
        git(root, &["commit", "-q", "-m", "untrack"]);
        init_ok(&home, &[], root);
        assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
        assert_eq!(git_answer(root, &["status", "--porcelain"]), "");
        let kept = if a_worktree {
            "p1/README.md"
        } else {
            "notes.txt"
        };
        assert!(root.join(".worktrees").join(kept).exists());
    }
}

/// WR-53: once untracked, a file under `.gsd/` is one that no rule of `init` covers (D-27)
/// and that must not be committed again. Following each text ends in a set-up project, with
/// the files kept or removed.
#[test]
fn a_tracked_gsd_file_does_not_lead_in_a_circle() {
    for (keep, also) in [(true, None), (false, None), (true, Some("notes.txt"))] {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        commit(root, ".gsd/a b.json", "{}\n");

        follow(root, &refused(&home, &[], root), "git rm -r --cached .gsd");
        git(root, &["commit", "-q", "-m", "untrack"]);
        if let Some(also) = also {
            write(root, also, "mine\n");
        }
        let text = refused(&home, &[], root);
        assert_says(&text, &["`.gsd/a b.json`", "GSD writes"]);
        // Control: another file is one to commit, and only then is that word there.
        assert_eq!(text.contains("Commit or remove"), also.is_some(), "{text}");
        if let Some(also) = also {
            assert_says(&text, &[&format!("`{also}`")]);
            commit(root, also, "mine\n");
        }
        if keep {
            follow_all(root, &text);
            assert!(root.join(".gsd/a b.json").exists(), "{text}");
        } else {
            assert_says(&text, &["remove"]);
            std::fs::remove_dir_all(root.join(".gsd")).unwrap();
        }
        init_ok(&home, &[], root);
        assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
        assert_eq!(git_answer(root, &["status", "--porcelain"]), "");
        assert_eq!(git_answer(root, &["ls-files", ".gsd"]), "");
    }
}

/// D-07, T-56-37: no commit under a live run. A `--no-worktree` run has its phase branch
/// checked out, and `git switch` would take the checkout from under it.
#[test]
fn init_refuses_while_a_run_is_live() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    git(root, &["switch", "-q", "-c", "feature/phase-01"]);
    let phase = devflow_core::phase_id::PhaseId::new(1);
    let hold = devflow_core::liveness::claim_runner_lock(root, phase).expect("hold the lock");

    let text = refused(&home, &[], root);
    assert_says(&text, &["phase 1", "is live", "`devflow stop --phase 1`"]);
    assert_never_says(&text, &["git switch"]);

    // Control: the same checkout once the run is gone.
    drop(hold);
    let text = refused(&home, &[], root);
    assert_says(&text, &["`git switch develop`"]);
}

/// D-08: a commit that a hook refuses leaves the new `.gitignore` staged. `init` gives the
/// hook's words and the line to run again, and that run commits each rule once.
#[test]
fn a_rejecting_hook_then_a_second_init_ends_set_up() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    commit(root, ".gitignore", "target/");
    let hooks = tempfile::tempdir().unwrap();
    let body = "echo 'no commits today' >&2; exit 1";
    install_hook(root, hooks.path(), "pre-commit", body);
    let commits = commit_count(root);

    // The line to run again has the flag that was given. A second refusal adds nothing.
    for (args, again) in [
        (&["--base", "develop"][..], "`devflow init --base develop`"),
        (&[], "`devflow init`"),
    ] {
        let (ok, text) = init(&home, args, root);
        assert!(!ok, "{text}");
        let again = format!("run {again} again");
        assert_says(
            &text,
            &["no commits today", "nothing was committed", &again],
        );
        assert_eq!(commit_count(root), commits, "{text}");
        assert!(!root.join("devflow.toml").exists(), "{text}");
        let staged = git_answer(root, &["diff", "--cached", "--name-only"]);
        assert_eq!(staged, ".gitignore\n");
    }

    git(root, &["config", "core.hooksPath", "/dev/null"]);
    init_ok(&home, &[], root);
    assert_eq!(commit_count(root), commits + 1);
    let committed = git_answer(root, &["show", "HEAD:.gitignore"]);
    assert_eq!(committed, format!("target/\n{RULES}"));
    for rule in RULES.lines() {
        let times = committed.lines().filter(|line| *line == rule).count();
        assert_eq!(times, 1, "{rule}: {committed}");
    }
    assert_eq!(git_answer(root, &["status", "--porcelain"]), "");
    assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
}

/// Finding 9 of #658: the command that keeps GSD's files out of git works whatever
/// `.gsd/.gitignore` is before it: missing, empty, or with a last line that a new line must
/// not join. The rules that were there still hold.
#[test]
fn the_gsd_ignore_command_works_without_a_closing_newline() {
    for before in [None, Some(""), Some("cache/\n"), Some("cache/")] {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        write(root, ".gsd/dispatch.jsonl", "{}\n");
        if let Some(text) = before {
            write(root, ".gsd/.gitignore", text);
        }

        let text = refused(&home, &[], root);
        let mut commands = text.split('`').filter(|part| part.contains(" >> .gsd/"));
        let command = commands.next().expect("a command for .gsd/.gitignore");
        let out = devflow_core::git::hermetic_command("sh", root)
            .args(["-c", command])
            .output()
            .expect("spawn sh");
        assert!(out.status.success(), "`{command}`: {out:?}");

        let after = std::fs::read_to_string(root.join(".gsd/.gitignore")).unwrap();
        let lines: Vec<_> = after.lines().filter(|line| !line.is_empty()).collect();
        let kept = before.unwrap_or_default().lines();
        let expected: Vec<_> = kept.chain(["*"]).collect();
        assert_eq!(lines, expected, "from {before:?}, after `{command}`");
        init_ok(&home, &[], root);
        assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
    }
}

/// D-07: only a `.gitignore` that `init` itself left there is accepted.
#[test]
fn a_gitignore_with_other_edits_is_still_dirty() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    commit(root, ".gitignore", "target/\n");
    let ours = format!("target/\n{RULES}");
    for edited in [
        format!("{ours}mine/\n"),
        ours.replace("target/", "dist/"),
        ours.replace(".worktrees/\n", ""),
    ] {
        write(root, ".gitignore", &edited);
        let text = refused(&home, &[], root);
        assert_says(&text, &["`.gitignore` is not as `develop` has it"]);
    }
    // Control: `init`'s own lines and nothing else.
    write(root, ".gitignore", &ours);
    init_ok(&home, &[], root);
}

/// T-56-36: the commit would take a staged version with it, so a file on disk that looks
/// right says nothing about the one in the index.
#[test]
fn a_staged_custom_gitignore_is_refused_under_a_matching_file() {
    const MINE: &str = "mine/\n";
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    write(root, ".gitignore", MINE);
    git(root, &["add", ".gitignore"]);
    write(root, ".gitignore", RULES);

    let text = refused(&home, &[], root);
    assert_says(&text, &["`.gitignore` is not as `develop` has it"]);
    assert_eq!(git_answer(root, &["show", ":.gitignore"]), MINE);
    // Control: the same with `init`'s own version staged.
    git(root, &["add", ".gitignore"]);
    init_ok(&home, &[], root);
}

/// D-05, D-07: a `devflow.toml` that nothing ignores yet is what the new rules are for, so
/// it is not in the way.
#[test]
fn a_hand_written_devflow_toml_is_accepted() {
    const MINE: &str = "# mine\ncapture_retention = 7\n";
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    write(root, "devflow.toml", MINE);
    let listed = git_answer(root, &["status", "--porcelain"]);
    assert_eq!(listed, "?? devflow.toml\n", "control: git lists it");

    init_ok(&home, &[], root);
    assert_eq!(
        std::fs::read_to_string(root.join("devflow.toml")).unwrap(),
        format!("base_branch = \"develop\"\n{MINE}")
    );
    assert_eq!(git_answer(root, &["status", "--porcelain"]), "");
}

/// D-08: with nothing left to do `init` says so and writes nothing, whatever the checkout
/// is busy with. A `devflow.toml` that `start` would refuse is not a finished setup.
#[test]
fn a_set_up_project_is_left_alone() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    init_ok(&home, &[], root);
    write(root, ".devflow/state-01.json", "{}\n");
    let left_alone = |what: &str| {
        let before = snapshot(root);
        let text = init_ok(&home, &[], root);
        assert!(text.contains("already set up"), "{what}: {text}");
        assert_eq!(snapshot(root), before, "{what}: {text}");
    };
    left_alone("run files");

    write(root, "README.md", "changed\n");
    git(root, &["switch", "-q", "-c", "topic"]);
    left_alone("a changed file on another branch");
    let phase = devflow_core::phase_id::PhaseId::new(1);
    let hold = devflow_core::liveness::claim_runner_lock(root, phase).expect("hold the lock");
    left_alone("a live run");
    drop(hold);

    let broken = "base_branch = \"develop\"\ncapture_retention = \"5\"\n";
    write(root, "devflow.toml", broken);
    let text = refused(&home, &[], root);
    assert_says(&text, &["correct devflow.toml"]);
    assert_never_says(&text, &["already set up"]);
}

/// D-09: a base with a config that `start` refuses is not set up, and an `init` that is run
/// again does not commit on it. Control: with the config repaired each state goes on.
#[test]
fn a_broken_planning_config_is_refused_before_set_up_and_before_a_retry() {
    /// Commit `text` as the config of `develop`, and nothing else that is staged.
    fn commit_config(root: &Path, text: &str) {
        let branch = git_answer(root, &["branch", "--show-current"]);
        git(root, &["switch", "-q", "develop"]);
        write(root, CONFIG, text);
        git(root, &["commit", "-q", "-m", "config", "--", CONFIG]);
        git(root, &["switch", "-q", branch.trim()]);
    }
    for (state, repaired) in [
        ("set up", "already set up"),
        ("rejected commit", "committed .gitignore"),
        ("topic", "`git switch develop`"),
    ] {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let hooks = tempfile::tempdir().unwrap();
        if state == "topic" {
            rules_on_topic_only(root);
        } else {
            gsd_repo(root, "develop");
        }
        if state == "rejected commit" {
            install_hook(root, hooks.path(), "pre-commit", "exit 1");
            let (ok, text) = init(&home, &[], root);
            assert!(!ok, "{text}");
            git(root, &["config", "core.hooksPath", "/dev/null"]);
        } else if state == "set up" {
            init_ok(&home, &[], root);
        }

        commit_config(root, "[]\n");
        let text = refused(&home, &[], root);
        assert_says(&text, &["`develop`", CONFIG, "not a JSON object"]);
        assert_never_says(&text, &["already set up", "git switch"]);
        commit_config(root, "{}\n");
        let (_, text) = init(&home, &[], root);
        assert!(text.contains(repaired), "{state}: {text}");
    }
}

/// D-24: the operator sees the rules in the checkout, but phases start from a branch that
/// lacks them.
#[test]
fn rules_only_on_a_topic_checkout_do_not_count_as_set_up() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    rules_on_topic_only(root);
    write(root, "devflow.toml", "base_branch = \"develop\"\n");

    let text = refused(&home, &[], root);
    assert_says(&text, &["`develop` lacks ignore rules"]);
    assert_never_says(&text, &["already set up"]);
    // Control: the same checkout once the base has them.
    git(root, &["branch", "-q", "-f", "develop", "topic"]);
    assert_says(&init_ok(&home, &[], root), &["already set up"]);
}

/// D-08, T-56-50: two at once may get in each other's way and one of them may stop, but
/// there is never a second commit or a second line.
#[test]
fn two_inits_at_once_leave_one_commit_and_one_line() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    let commits = commit_count(root);
    let both = [(); 2].map(|()| {
        let mut command = devflow(&home, &["init"], root);
        command.stdout(std::process::Stdio::null());
        command.stderr(std::process::Stdio::null());
        command.spawn().expect("spawn devflow")
    });
    for mut one in both {
        one.wait().unwrap();
    }

    let text = init_ok(&home, &[], root);
    let log = git_answer(root, &["log", "-p", "--", ".gitignore"]);
    assert_eq!(commit_count(root), commits + 1, "{text}\n{log}");
    assert_eq!(git_answer(root, &["show", "HEAD:.gitignore"]), RULES);
    assert_eq!(
        std::fs::read_to_string(root.join("devflow.toml")).unwrap(),
        "base_branch = \"develop\"\n"
    );
}

/// An `init` that a hook holds until the file `go` exists. Dropping it lets `init` go on and
/// waits for it, so a failed assertion does not wait without end. One that is stuck
/// elsewhere or slow is killed after ten seconds; a git or hook it started then ends alone.
struct HeldInit {
    child: std::process::Child,
    go: std::path::PathBuf,
}

impl HeldInit {
    fn finish(&mut self) -> std::process::ExitStatus {
        std::fs::write(&self.go, "").unwrap();
        self.child.wait().unwrap()
    }
}

impl Drop for HeldInit {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.go, "");
        for _ in 0..200 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// #676: while one `init` is at its commit, another is refused and changes nothing, so neither
/// commits a `.gitignore` the other is writing. Control: when the first has ended, the next one
/// goes on, though the lock file is still there.
#[test]
fn a_second_init_is_refused_while_one_is_running() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    let commits = commit_count(root);
    let hooks = tempfile::tempdir().unwrap();
    let (reached, go) = (hooks.path().join("reached"), hooks.path().join("go"));
    // The wait has an end, for a test that is killed.
    let body = format!(
        "touch '{}'\ni=0\nwhile [ ! -e '{}' ] && [ $i -lt 1200 ]; do sleep 0.05; i=$((i + 1)); done",
        reached.display(),
        go.display()
    );
    install_hook(root, hooks.path(), "pre-commit", &body);

    let child = devflow(&home, &["init"], root)
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("spawn devflow");
    let mut first = HeldInit { child, go };
    let started = std::time::Instant::now();
    while !reached.exists() {
        assert!(
            first.child.try_wait().unwrap().is_none() && started.elapsed().as_secs() < 60,
            "the first init never reached its commit"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let text = refused(&home, &[], root);
    assert_says(
        &text,
        &[
            "another `devflow init` is running in this project",
            "When it has finished, run `devflow init` again.",
        ],
    );
    // The lock comes before the other checks, which would refuse this base for itself.
    let text = refused(&home, &["--base", "no-such-branch"], root);
    assert_says(
        &text,
        &["another `devflow init` is running in this project"],
    );

    assert!(first.finish().success());
    assert!(root.join(".git/devflow-init.lock").exists());
    assert_eq!(commit_count(root), commits + 1);
    assert_eq!(git_answer(root, &["show", "HEAD:.gitignore"]), RULES);
    assert_says(&init_ok(&home, &[], root), &["already set up"]);
}

/// #676: a lock file that cannot be opened is a refusal that names the error, with advice only
/// for a permission: on the file when one is there, on git's directory when none is. A
/// directory in the file's place is no permission and fails for root too. Permissions do not
/// stop root, which CI's tests run as, so those two cases run only for another user.
#[test]
fn a_lock_file_that_cannot_be_opened_is_refused_with_advice_that_fits() {
    use std::os::unix::fs::PermissionsExt;
    /// Gives the path its mode back, also when an assertion fails, so it can be removed.
    struct Restored(std::path::PathBuf, u32);
    impl Drop for Restored {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(self.1));
        }
    }
    let limit = |path: &Path, mode| {
        let restored = Restored(
            path.to_path_buf(),
            path.metadata().unwrap().permissions().mode(),
        );
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        restored
    };
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, "develop");
    let git_dir = root.join(".git");
    let lock = git_dir.join("devflow-init.lock");
    let opened = "the lock file `devflow-init.lock` in git's directory cannot be opened: ";
    let (file_advice, directory_advice) = (
        "`init` opens that file to read and write: its owner can change its permissions to allow \
         that. Then run `devflow init` again.",
        "`init` makes that file: allow writing in git's directory, then run `devflow init` again.",
    );

    std::fs::create_dir(&lock).unwrap();
    let text = refused(&home, &[], root);
    assert_says(
        &text,
        &[
            opened,
            "(os error ",
            "When that is fixed, run `devflow init` again.",
        ],
    );
    assert_never_says(&text, &["permissions", "allow writing"]);
    std::fs::remove_dir(&lock).unwrap();

    let limited = limit(&git_dir, 0o555);
    let probe = git_dir.join("probe");
    if std::fs::write(&probe, "").is_ok() {
        std::fs::remove_file(&probe).unwrap();
        drop(limited);
    } else {
        let text = refused(&home, &[], root);
        assert_says(&text, &[opened, "(os error ", directory_advice]);
        assert_never_says(&text, &[file_advice]);
        assert!(!lock.exists());
        drop(limited);

        std::fs::write(&lock, "").unwrap();
        let limited = limit(&lock, 0o444);
        let text = refused(&home, &[], root);
        assert_says(&text, &[opened, "(os error ", file_advice]);
        assert_never_says(&text, &[directory_advice]);
        drop(limited);
    }
    init_ok(&home, &[], root);
}

/// IN-51: a base that `devflow.toml` names and that never had planning files is more likely
/// the wrong name than a branch to repair, so `doctor` and `init` say how to change the
/// name first. Following that ends in a set-up project.
#[test]
fn a_named_base_without_planning_files_may_be_the_wrong_name() {
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    plain_repo(root, "trunk");
    git(root, &["switch", "-q", "-c", "develop"]);
    commit_planning_files(root);
    write(root, "devflow.toml", "base_branch = \"trunk\"\n");

    let text = refused(&home, &[], root);
    for text in [&doctor_base_repair(&home, root), &text] {
        assert_says(text, &["remove that line and run `devflow init`"]);
        let (name, file) = (
            text.find("set `base_branch`"),
            text.find("correct `.planning"),
        );
        assert!(name.is_some() && name < file, "{text}");
    }
    // Control: a name given with `--base` is not in the file.
    std::fs::remove_file(root.join("devflow.toml")).unwrap();
    let by_flag = refused(&home, &["--base", "trunk"], root);
    assert_never_says(&by_flag, &["remove that line"]);
    init_ok(&home, &[], root);
    assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
}

/// IN-52, IN-85: during a merge, a cherry-pick or a revert git refuses to commit one path, or
/// the commit would end the revert, and `git am --abort` does not go back over one. So `init` says so before it writes. Control: with nothing to
/// commit it goes on, and leaves the merge as it is.
#[test]
fn init_makes_no_commit_during_a_merge_a_pick_a_revert_or_an_am() {
    let begin: [(&str, &str, Edit); 4] = [
        ("rebase-apply/applying", "`git am --abort`", |root| {
            // Of a file that is not here, so git stops and exits 128.
            let patch = "From: A <a@example.com>\nSubject: change\n\n---\n\
                         diff --git a/gone.txt b/gone.txt\n--- a/gone.txt\n+++ b/gone.txt\n\
                         @@ -1 +1 @@\n-old\n+new\n";
            write(root, ".git/change.patch", patch);
            git_answer(root, &["am", ".git/change.patch"]);
        }),
        ("MERGE_HEAD", "`git merge --abort`", |root| {
            git(root, &["merge", "-q", "--no-commit", "--no-ff", "side"]);
        }),
        ("CHERRY_PICK_HEAD", "`git cherry-pick --abort`", |root| {
            // Empty, so git stops and exits 1.
            git_answer(root, &["cherry-pick", "side"]);
        }),
        ("REVERT_HEAD", "`git revert --abort`", |root| {
            git(root, &["revert", "-n", "develop"]);
            git(root, &["checkout", "-q", "HEAD", "--", "."]);
        }),
    ];
    for (marker, abort, begin) in begin {
        for has_rules in [false, true] {
            let home = HermeticHome::new();
            let repo = tempfile::tempdir().unwrap();
            let root = repo.path();
            gsd_repo(root, "develop");
            if has_rules {
                commit(root, ".gitignore", RULES);
            }
            git(root, &["switch", "-q", "-c", "side"]);
            git(root, &["commit", "-q", "--allow-empty", "-m", "side"]);
            git(root, &["switch", "-q", "develop"]);
            commit(root, "README.md", "another project\n");
            begin(root);
            let marked = root.join(".git").join(marker);
            assert!(marked.exists(), "control: no {marker}");
            assert_eq!(git_answer(root, &["status", "--porcelain"]), "");

            if has_rules {
                init_ok(&home, &[], root);
                assert!(marked.exists(), "init ended it: {marker}");
                continue;
            }
            let text = refused(&home, &[], root);
            assert_says(&text, &["is in progress", abort]);
            follow_all(root, &text);
            init_ok(&home, &[], root);
        }
    }
}

/// IN-52: git does not add an untracked `.gitignore` that a rule outside the project
/// ignores, however often `init` is run. The rule is the operator's to remove. Control: a
/// tracked one is not ignored.
#[test]
fn init_refuses_a_gitignore_that_git_ignores() {
    for tracked in [false, true] {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        if tracked {
            commit(root, ".gitignore", "target/\n");
        }
        write(root, ".git/info/exclude", ".gitignore\n");
        if !tracked {
            let text = refused(&home, &[], root);
            assert_says(&text, &["git ignores `.gitignore`"]);
            // The command names the rule and its file.
            follow_all(root, &text);
            write(root, ".git/info/exclude", "");
        }
        init_ok(&home, &[], root);
    }
}

/// IN-53: a `.gitignore` that the index hides may have no change at all, and `git status`
/// shows none. So `init` names the flag and the command that clears it, for a sparse
/// checkout too. Each is followed to a set-up project.
#[test]
fn init_names_what_hides_the_gitignore() {
    let hide: [(&str, &str, Edit); 3] = [
        ("S", "`git sparse-checkout add /.gitignore`", |root| {
            let only = ["/README.md", "/.planning/"];
            git(
                root,
                &[&["sparse-checkout", "set", "--no-cone"][..], &only].concat(),
            );
            assert!(!root.join(".gitignore").exists(), "control: not sparse");
        }),
        (
            "S",
            "`git update-index --no-skip-worktree .gitignore`",
            |root| git(root, &["update-index", "--skip-worktree", ".gitignore"]),
        ),
        (
            "h",
            "`git update-index --no-assume-unchanged .gitignore`",
            |root| git(root, &["update-index", "--assume-unchanged", ".gitignore"]),
        ),
    ];
    for (tag, command, hide) in hide {
        let home = HermeticHome::new();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "develop");
        commit(root, ".gitignore", "target/\n");
        hide(root);
        let flagged = git_answer(root, &["ls-files", "-v", ".gitignore"]);
        assert_eq!(flagged, format!("{tag} .gitignore\n"), "control");
        assert_eq!(git_answer(root, &["status", "--porcelain"]), "");

        let text = refused(&home, &[], root);
        assert_says(&text, &["`git ls-files -v .gitignore`", command]);
        assert_never_says(&text, &["Commit the change"]);
        follow_all(root, &text);
        init_ok(&home, &[], root);
        assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
    }
}

/// IN-54: a branch name git accepts can hold what a shell would split or run. Each command
/// is run by a shell as it is printed.
#[test]
fn printed_commands_quote_the_branch_name() {
    const NAME: &str = "a;b$(id)";
    let home = HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let (origin, root) = (&dir.path().join("origin"), &dir.path().join("project"));
    std::fs::create_dir(origin).unwrap();
    plain_repo(origin, "main");
    git(origin, &["switch", "-q", "-c", NAME]);
    commit_planning_files(origin);
    git(origin, &["switch", "-q", "main"]);
    clone(origin, root);
    let args = ["--base", NAME];

    // Made from origin's, checked out, and pushed.
    follow_all(root, &refused(&home, &args, root));
    let text = refused(&home, &args, root);
    assert_says(&text, &["`devflow init --base 'a;b$(id)'`"]);
    follow_all(root, &text);
    let text = init_ok(&home, &args, root);
    assert_says(&text, &["`git push -u origin 'refs/heads/a;b$(id)'`"]);
    let repair = doctor_unpushed(&home, root)["repair"].to_string();
    assert_says(&repair, &["`git push origin 'refs/heads/a;b$(id)'`"]);
    follow_all(root, &text);
    assert_eq!(doctor_unpushed(&home, root)["severity"], "ok");
}

/// Finding 4 of #659: git reads `@` as `HEAD` where it would switch to a branch of that name.
/// `init` names no switch to such a base: neither when it lacks the ignore rules and is checked
/// out nowhere, nor when it is behind origin's, where following `init` and `doctor` moves the
/// base and leaves the checked-out `topic`. Control: the switch that any other base gets fails.
#[test]
fn no_command_switches_to_a_base_named_at() {
    let home = HermeticHome::new();
    let args = ["--base", "@"];
    let no_switch = &["git switch", "git checkout", "git merge", "git rebase"];
    let is_refused = |root: &Path| {
        let out = devflow_core::test_support::git_command(root)
            .args(["switch", "@"])
            .output()
            .expect("spawn git");
        assert!(!out.status.success(), "control: git switched to `@`");
    };

    for gone in [false, true] {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        gsd_repo(root, "topic");
        git(root, &["update-ref", "refs/heads/@", "topic"]);
        if gone {
            let at = root.join(".worktrees/at");
            git(root, &["worktree", "add", "-q", at.to_str().unwrap(), "@"]);
            std::fs::remove_dir_all(at).unwrap();
        }
        let text = refused(&home, &args, root);
        assert_never_says(&text, no_switch);
        assert_says(&text, &["as `HEAD`", "`devflow init --base <branch>`"]);
        is_refused(root);
    }

    for (diverged, gone) in [(false, false), (true, false), (false, true), (true, true)] {
        let case = format!("diverged: {diverged}, gone: {gone}");
        for by_doctor in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (origin, root) = (&dir.path().join("origin"), &dir.path().join("project"));
            std::fs::create_dir(origin).unwrap();
            gsd_repo(origin, "develop");
            commit(origin, ".gitignore", RULES);
            clone(origin, root);
            git(root, &["update-ref", "refs/heads/@", "develop"]);
            commit(origin, OTHER_WORK.0, OTHER_WORK.1);
            git(origin, &["update-ref", "refs/heads/@", "develop"]);
            git(root, &["fetch", "-q", "origin"]);
            if diverged {
                commit(root, "ours.txt", "not pushed\n");
                git(root, &["update-ref", "refs/heads/@", "develop"]);
            }
            git(root, &["switch", "-q", "-c", "topic"]);
            commit(root, "topic.txt", "mine\n");
            if gone {
                let at = root.join(".worktrees/at");
                git(root, &["worktree", "add", "-q", at.to_str().unwrap(), "@"]);
                std::fs::remove_dir_all(at).unwrap();
            }
            let stands = || {
                let topic = git_answer(root, &["rev-parse", "refs/heads/topic"]);
                (topic, git_answer(root, &["symbolic-ref", "HEAD"]))
            };
            let before = stands();
            let mut text = init_ok(&home, &args, root);
            assert_says(&text, &["devflow.toml names `@`"]);
            if by_doctor {
                let finding = doctor_unpushed(&home, root);
                text = finding["repair"].as_str().unwrap().to_string();
            }
            assert_never_says(&text, no_switch);
            assert_eq!(text.contains("as `HEAD`"), diverged, "{case}: {text}");
            if !diverged {
                follow_all(root, &text);
                let base = git_answer(root, &["rev-parse", "refs/heads/@"]);
                let tip = git_answer(origin, &["rev-parse", "refs/heads/@"]);
                assert_eq!(base, tip, "{case}: {text}");
            }
            assert_eq!(stands(), before, "{case}: {text}");
            git(root, &["worktree", "prune"]);
            is_refused(root);
        }
    }
}

/// Finding 17 of #658: git allows a branch whose name ends in a no-break space, and `init`
/// takes it as it is. With the space cut off it would ask to switch to the branch that is
/// checked out.
#[test]
fn init_takes_a_base_whose_name_ends_in_a_no_break_space() {
    const NAME: &str = "trunk\u{a0}";
    let home = HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    gsd_repo(root, NAME);

    let text = init_ok(&home, &["--base", NAME], root);
    let committed = format!("committed .gitignore on {NAME} as ");
    assert_says(
        &text,
        &[&committed, &format!("devflow.toml names `{NAME}`")],
    );
    assert_eq!(doctor_problems(&home, root), Vec::<String>::new());
}

/// IN-54: `init` takes the project's path, and the commands it prints are for that
/// directory. Run from another one, it says to go there.
#[test]
fn init_from_another_directory_says_where_its_commands_run() {
    let home = HermeticHome::new();
    let dir = tempfile::tempdir().unwrap();
    let (origin, root) = (&dir.path().join("origin"), &dir.path().join("my project"));
    let elsewhere = dir.path().join("elsewhere");
    for made in [origin, &elsewhere] {
        std::fs::create_dir(made).unwrap();
    }
    gsd_repo(origin, "develop");
    clone(origin, root);
    git(root, &["switch", "-q", "-c", "topic"]);
    let from = |dir: &Path, project: &str| {
        let mut command = common::hermetic_devflow(&home);
        command.args(["init", project]).current_dir(dir);
        command.env("DEVFLOW_BASE_BRANCH", "");
        command
    };
    let there = "`cd '../my project'`";

    let text = refused_by(from(&elsewhere, "../my project"), &[root]);
    assert_says(&text, &["`git switch develop`", there]);
    let text = refused_by(from(root, "."), &[root]);
    assert_never_says(&text, &["`cd "]);
    git(root, &["switch", "-q", "develop"]);
    let (ok, text) = run(from(&elsewhere, "../my project"));
    assert!(ok, "{text}");
    assert_says(&text, &[PUSH, there]);

    // IN-86: `doctor` too, in its text and not in its JSON.
    let doctor = |dir: &Path, args: &[&str]| {
        let mut command = common::hermetic_devflow(&home);
        command.arg("doctor").args(args).current_dir(dir);
        command.env("DEVFLOW_BASE_BRANCH", "");
        let (ok, text) = run(command);
        assert!(ok, "{text}");
        text
    };
    let text = doctor(&elsewhere, &["../my project"]);
    assert_says(&text, &["`git push origin refs/heads/develop`", there]);
    assert_never_says(&doctor(root, &[]), &["`cd "]);
    let json = ["--json", "../my project"];
    assert_never_says(&doctor(&elsewhere, &json), &["`cd "]);
    // It also takes a directory below the project, where `cd` to that is not enough.
    std::fs::create_dir(root.join("below")).unwrap();
    for (dir, args) in [
        (&elsewhere, &["../my project/below"][..]),
        (&root.join("below"), &[]),
    ] {
        let text = doctor(dir, args);
        assert_says(&text, &["the project's main checkout", "top directory"]);
        assert_never_says(&text, &["`cd "]);
    }
    // With no repair there is no command to run there.
    git(origin, &["switch", "-q", "--detach"]);
    follow_all(root, &doctor(root, &[]));
    assert_never_says(&doctor(&elsewhere, &["../my project"]), &["`cd "]);

    // Where it is no project directory, going there does not help.
    std::fs::create_dir(root.join("sub")).unwrap();
    let text = refused_by(from(&elsewhere, "../my project/sub"), &[root]);
    assert_never_says(&text, &["`cd "]);
}

/// #658: in a linked worktree of a project with no `.devflow/` yet, `doctor` checks the main
/// checkout, which is what its setup lines say, what `init` sets up and what runs start from.
#[test]
fn doctor_in_a_linked_worktree_checks_the_primary_checkout() {
    for (separate_git_dir, below) in [(false, false), (false, true), (true, false)] {
        let case = format!("separate git dir: {separate_git_dir}, below the top: {below}");
        let home = HermeticHome::new();
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("project");
        std::fs::create_dir(root).unwrap();
        if separate_git_dir {
            let git_dir = dir.path().join("elsewhere.git");
            let option = format!("--separate-git-dir={}", git_dir.display());
            git(root, &["init", "-q", &option]);
        }
        gsd_repo(root, "develop");
        commit(root, ".gitignore", ".worktrees/\n");
        let worktree = root.join(".worktrees/other");
        let at = worktree.to_str().unwrap();
        git(root, &["worktree", "add", "-q", "-b", "topic", at]);
        let from = if below {
            worktree.join("sub")
        } else {
            worktree.clone()
        };
        std::fs::create_dir_all(&from).unwrap();
        for (checkout, files) in [(root, &["one", "two"][..]), (&worktree, &["three"])] {
            for file in files {
                write(checkout, file, "mine\n");
            }
        }

        let findings = doctor_setup(&home, &from);
        let checkout = findings.iter().find(|one| one["check"] == "clean checkout");
        let count = "2 uncommitted or untracked file(s)";
        assert_eq!(checkout.unwrap()["detail"], count, "{case}");
        let (ok, text) = run(devflow(&home, &["doctor"], &from));
        assert!(ok, "{case}: {text}");
        assert_says(&text, &["the project's main checkout", "`devflow init`"]);
        assert_never_says(&text, &["`cd ", root.to_str().unwrap()]);

        // Control: run in the main checkout, the same report needs no note.
        let mut command = devflow(&home, &["doctor"], &from);
        command.current_dir(root);
        assert_never_says(&run(command).1, &["main checkout"]);

        for file in ["one", "two"] {
            std::fs::remove_file(root.join(file)).unwrap();
        }
        init_ok(&home, &[], root);
        assert_eq!(doctor_problems(&home, &from), [""; 0], "{case}");
    }
}
