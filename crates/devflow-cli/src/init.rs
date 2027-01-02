//! `devflow init` (#261): set a GSD project up for DevFlow. It picks the base branch,
//! commits the ignore rules a run needs on it, and names it in `devflow.toml`.
//!
//! Gather, decide, write: [`decide`] reads the project and holds every check, so a refusal
//! has changed nothing in the checkout, and [`write`] makes the changes. It judges a project with the
//! checks of [`crate::setup`], as `doctor` and `start` do, so after an `init` that
//! succeeded they find nothing wrong.

use crate::CliError;
use crate::preflight::{
    BaseHolder, StartBaseSource, base_holder, no_switch_to, shell_word, switches_by_name,
};
use crate::setup::{self, CommittedIgnoreFile, DEVFLOW_TOML, ROOT_IGNORE};
use devflow_core::git::{GitFlow, Revision, git_command};
use devflow_core::workflow::{devflow_dir, ensure_devflow_dir};
use std::ffi::OsStr;
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

/// The subject of the one commit `init` makes.
const COMMIT_SUBJECT: &str = "chore: ignore DevFlow and GSD run files";

/// The file in git's directory that a running `init` holds a lock on.
const INIT_LOCK: &str = "devflow-init.lock";

/// What the texts call the checkout `init` runs in.
const IN_THE_PROJECT: &str = "the project's directory";

/// Why `init` stopped before its first change, and what to do about it.
#[derive(Debug)]
struct Refusal {
    why: String,
    way_on: String,
}

impl Refusal {
    fn new(why: impl Into<String>, way_on: impl Into<String>) -> Self {
        Self {
            why: why.into(),
            way_on: way_on.into(),
        }
    }

    /// A git that could not answer. There is no repair to name.
    fn unanswered(why: String) -> Self {
        Self::new(format!("the project could not be read: {why}"), "")
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = format!(
            "init refused: {}; nothing in the checkout was changed. {}",
            self.why, self.way_on
        );
        f.write_str(text.trim_end())
    }
}

/// What `init` will do, decided before it changes anything.
#[derive(Debug)]
struct Plan {
    /// The branch phases will start from.
    base: String,
    /// The new root `.gitignore`. `None` when the base needs no line.
    ignore: Option<Vec<u8>>,
    /// The edit of `devflow.toml`. `None` when it names the base already.
    settings: Option<SettingsEdit>,
    /// The commit `HEAD` is on, which tells afterwards whether git made one.
    head: Option<String>,
}

/// The edit of `devflow.toml`, with what it was made from.
#[derive(Debug, PartialEq)]
struct SettingsEdit {
    /// The bytes `init` read, `None` when there was no file.
    read: Option<Vec<u8>>,
    /// The bytes that replace them.
    target: Vec<u8>,
}

/// `devflow init [--base <branch>] [PROJECT]`. `project` is the path as given, because
/// `project_root` would turn a linked worktree or a directory below the project into the
/// main checkout, and `init` commits where it runs.
pub(crate) fn init(project: &Path, base: Option<&str>) -> Result<(), CliError> {
    let root = project
        .canonicalize()
        .map_err(|err| CliError::Message(format!("project path {}: {err}", project.display())))?;
    // Without the note below: this one sends the operator to another directory.
    ensure_top_of_main_work_tree(&root, &rerun(base))
        .map_err(|refusal| CliError::Message(refusal.to_string()))?;
    let note = directory_note(project, &root);
    let noted = |text: String| match &note {
        Some(note) => format!("{text} {note}"),
        None => text,
    };
    let refuse = |refusal: Refusal| {
        let text = refusal.to_string();
        CliError::Message(if refusal.way_on.is_empty() {
            text
        } else {
            noted(text)
        })
    };
    // Held until this returns, so no other `init` changes what `decide` reads.
    let _only = only_init(&root, &rerun(base)).map_err(refuse)?;
    let env = std::env::var_os("DEVFLOW_BASE_BRANCH");
    let plan = decide(&root, base, env.as_deref()).map_err(refuse)?;
    if plan.ignore.is_none() && plan.settings.is_none() {
        println!(
            "already set up: devflow.toml names `{0}`, the branch phases start from, and `{0}` has \
             the ignore rules",
            plan.base
        );
    } else {
        write(&root, &plan, base).map_err(|why| CliError::Message(noted(why)))?;
        println!(
            "devflow.toml names `{}`, the branch phases start from; `devflow doctor` checks the \
             setup",
            plan.base
        );
    }
    if let Some(notice) = push_notice(&root, &plan.base) {
        println!("{}", noted(notice));
    }
    Ok(())
}

/// The lock that lets one `init` at a time work in `root` (#676), released when the file is
/// dropped or the process ends. Without it one could commit the `.gitignore` the other had just
/// emptied to rewrite. The file is in git's directory: `.devflow/` may not exist yet, and a
/// refused `init` makes nothing in the checkout. It is never removed, because a `flock` belongs
/// to an inode. A git hook does not inherit it. A file that cannot be opened to read and write,
/// such as one another user's `init` left, is a refusal: it is not removed for the user, who
/// cannot know from here whether an `init` holds it.
fn only_init(root: &Path, again: &str) -> Result<std::fs::File, Refusal> {
    let path = setup::git_read(root, &["rev-parse", "--git-path", INIT_LOCK])
        .map_err(Refusal::unanswered)?;
    let path = root.join(OsStr::from_bytes(path.strip_suffix(b"\n").unwrap_or(&path)));
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|err| {
            // Advice only where the cause is known: a permission, on a regular file or for making it.
            let denied = err.kind() == std::io::ErrorKind::PermissionDenied;
            let way_on = match path.symlink_metadata() {
                Ok(there) if denied && there.file_type().is_file() => format!(
                    "`init` opens that file to read and write: its owner can change its \
                     permissions to allow that. Then run `{again}` again."
                ),
                Err(none) if denied && none.kind() == std::io::ErrorKind::NotFound => format!(
                    "`init` makes that file: allow writing in git's directory, then run \
                     `{again}` again."
                ),
                _ => format!("When that is fixed, run `{again}` again."),
            };
            Refusal::new(
                format!("the lock file `{INIT_LOCK}` in git's directory cannot be opened: {err}"),
                way_on,
            )
        })?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(Refusal::new(
            "another `devflow init` is running in this project",
            format!("When it has finished, run `{again}` again."),
        )),
        // No repair to name: the file opened.
        Err(std::fs::TryLockError::Error(err)) => Err(Refusal::new(
            format!("the lock file `{INIT_LOCK}` in git's directory cannot be locked: {err}"),
            "",
        )),
    }
}

/// Where the commands `init` and `doctor` print are to be run, when that is not here. `project`
/// is the path as it was given and `root` the top directory of the project's main checkout,
/// which for `doctor` can be another one. That one is not named, because `doctor` prints no path
/// it was not given.
pub(crate) fn directory_note(project: &Path, root: &Path) -> Option<String> {
    let here = std::env::current_dir().and_then(|here| here.canonicalize());
    if here.is_ok_and(|here| here == root) {
        return None;
    }
    if project.canonicalize().is_ok_and(|project| project != root) {
        let note = "The commands are for the project's main checkout, so change to its top \
                    directory first.";
        return Some(note.to_string());
    }
    let project = shell_word(&project.to_string_lossy());
    Some(format!(
        "The commands are for the project's directory, so run `cd {project}` first."
    ))
}

/// Every check of `init`, in order, and what they leave to write. It changes nothing.
/// `env` is `DEVFLOW_BASE_BRANCH`. Check 1, that `root` is the top of the main work tree, was
/// made before, and [`only_init`] holds its lock.
///
/// Checks 2 to 7 ask whether this setup can work, and 9 to 15 protect a write. 9 is before 11
/// and 13 because a `--no-worktree` run has its phase branch checked out, and `git switch`
/// would take the checkout from under it. 10 is before them because git switches and merges
/// nothing while it is at one of those. 11 is before 12 because the repair of 12 is a commit
/// on the base. 13 is before 14 because 14 compares `.gitignore` with the base's, which says
/// something only while the base is checked out. 15 is after it because a `.gitignore` that
/// ignores itself is one 14 refuses.
fn decide(root: &Path, flag: Option<&str>, env: Option<&OsStr>) -> Result<Plan, Refusal> {
    let again = rerun(flag);
    // 2. HEAD: a branch with a commit.
    let Some(checked_out) = checked_out(root) else {
        // Which branch is the operator's to say, so this is about any that has the file.
        let aside = setup::settings_aside_for_any_branch(root, IN_THE_PROJECT);
        let first = aside.map(|aside| {
            format!("Before a branch that has a `{DEVFLOW_TOML}` of its own, {aside}. ")
        });
        return Err(Refusal::new(
            "HEAD is detached, so no branch is checked out",
            format!(
                "{}Check one out with `git switch <branch>`, then run `{again}` again.",
                first.unwrap_or_default()
            ),
        ));
    };
    let head = head_commit(root);
    if head.is_none() {
        return Err(Refusal::new(
            "the checked-out branch has no commit yet",
            format!("Commit the project, GSD's `.planning/` included, then run `{again}` again."),
        ));
    }
    // 3. The base. devflow.toml is read before, with `--base` too: `start` refuses a broken
    // file whatever branch it would name.
    let settings = setup::read_settings(root).map_err(|why| {
        let way_on = format!(
            "To fix it, {}, then run `{again}` again.",
            setup::CORRECT_SETTINGS
        );
        Refusal::new(format!("devflow.toml {why}"), way_on)
    })?;
    let set = settings
        .as_ref()
        .and_then(|(_, parsed)| parsed.base_branch.as_deref());
    let base = choose_base(root, flag, set)?;
    let at = Revision::local_branch(&base);
    // 4. The variable that outranks devflow.toml.
    if let Some(value) = env.filter(|value| !value.is_empty() && *value != OsStr::new(&base)) {
        return Err(Refusal::new(
            format!(
                "DEVFLOW_BASE_BRANCH is `{}`, which outranks the `{base}` that devflow.toml is to \
                 name",
                value.display()
            ),
            format!("Run `unset DEVFLOW_BASE_BRANCH`, then `{again}` again."),
        ));
    }
    // 5. The base's planning config.
    // The repair of this one and the next is a commit on the base, so a merge comes first.
    let merge_first = |refusal: Refusal| match setup::merge_from_origin(root, &base, &again) {
        Ok(Some(way_on)) => Refusal { way_on, ..refusal },
        _ => refusal,
    };
    let source = if set == Some(&*base) {
        StartBaseSource::File
    } else {
        StartBaseSource::Flag
    };
    ensure_planning_config(root, &base, source, &again).map_err(merge_first)?;
    // 6. No derived file is tracked, because an ignore rule does nothing for such a file.
    let tracked = setup::tracked_derived_files(root, &at).map_err(Refusal::unanswered)?;
    if !tracked.is_empty() {
        let files = setup::quoted_list(&tracked);
        let repair = setup::untrack_repair(&base, &tracked);
        return Err(merge_first(Refusal::new(
            format!("`{base}` tracks files that GSD or DevFlow writes: {files}"),
            format!("To fix it, {repair}, then run `{again}` again."),
        )));
    }
    // 7. devflow.toml names the base or can take it.
    let text = settings.as_ref().map(|(text, _)| &**text);
    let target = decide_settings(root, text, set, &base, &again)?;
    let settings = target.map(|target| SettingsEdit {
        read: text.map(|text| text.as_bytes().to_vec()),
        target,
    });
    // 8. Already set up (D-08). What is left only protects a write.
    let missing = setup::missing_ignore_lines(root, &at, None).map_err(Refusal::unanswered)?;
    if missing.is_empty() && settings.is_none() {
        return Ok(Plan {
            base,
            ignore: None,
            settings: None,
            head,
        });
    }
    // 9. No run is live.
    ensure_no_live_run(root, &again)?;
    // 10. Git is not in the middle of something that this commit would fail in or end.
    if !missing.is_empty()
        && let Some(operation) = operation_in_progress(root).map_err(Refusal::unanswered)?
    {
        return Err(Refusal::new(
            format!(
                "a git {operation} is in progress, and a commit of init's would get in its way"
            ),
            format!(
                "Finish it, or undo it with `git {operation} --abort`, then run `{again}` again."
            ),
        ));
    }
    // 11. A commit would not make the base and origin diverge. With none to make, being
    // behind is no reason to stop.
    if !missing.is_empty()
        && let Some(way_on) =
            setup::merge_from_origin(root, &base, &again).map_err(Refusal::unanswered)?
    {
        return Err(Refusal::new(
            format!(
                "`{base}` lacks ignore rules, and with a commit of them it would diverge from \
                 `origin/{base}`"
            ),
            way_on,
        ));
    }
    // 12. The new .gitignore, which has to do its job.
    let ignore = if missing.is_empty() {
        None
    } else {
        Some(decide_ignore_file(root, &base, &missing, &again)?)
    };
    // 13. The commit lands on the base.
    if ignore.is_some() && checked_out != at.as_str() {
        return Err(base_not_checked_out(root, &base, &missing, &again));
    }
    // 14. The tree is clean.
    ensure_clean(root, &base, ignore.as_ref(), &again)?;
    // 15. Git takes the new .gitignore.
    if ignore.is_some() && is_ignored(root, ROOT_IGNORE).map_err(Refusal::unanswered)? {
        return Err(Refusal::new(
            format!("git ignores `{ROOT_IGNORE}` here, so it would not commit the new one"),
            format!(
                "`git check-ignore -v {ROOT_IGNORE}` names the rule, which is not one of the \
                 project's. Remove it, then run `{again}` again."
            ),
        ));
    }
    Ok(Plan {
        ignore: ignore.map(|change| change.target),
        settings,
        head,
        base,
    })
}

/// The refusal while `base` lacks the ignore rules `missing` and is not checked out in the
/// project. Git does not check a branch out twice, so when another worktree has it the
/// commit is made there, and what is left for `init` is `devflow.toml`.
fn base_not_checked_out(root: &Path, base: &str, missing: &[&str], again: &str) -> Refusal {
    let switch = format!("`git switch {}`", shell_word(base));
    let to_base = [Revision::local_branch(base)];
    let aside = || setup::settings_aside(root, IN_THE_PROJECT, &to_base);
    let place = match base_holder(root, base) {
        BaseHolder::Nowhere | BaseHolder::Gone if !switches_by_name(base) => {
            return Refusal::new(
                format!("`{base}` lacks ignore rules, and `{base}` is not checked out"),
                format!(
                    "init commits them on the branch that is, and {}. Start phases from another \
                     branch with `devflow init --base <branch>`, or give this one another name.",
                    no_switch_to(base)
                ),
            );
        }
        BaseHolder::Nowhere => {
            return Refusal::new(
                format!("`{base}` lacks ignore rules, and `{base}` is not checked out"),
                format!(
                    "init commits them on the branch that is. {}, then `{again}` again.",
                    setup::sentence(setup::after(aside().as_deref(), &format!("run {switch}")))
                ),
            );
        }
        BaseHolder::Gone => {
            return Refusal::new(
                format!(
                    "`{base}` lacks ignore rules, and git has `{base}` checked out in a worktree \
                     that is gone"
                ),
                format!(
                    "{}, then {switch}, then `{again}` again.",
                    setup::sentence(setup::after(
                        aside().as_deref(),
                        "run `git worktree prune` to forget it"
                    ))
                ),
            );
        }
        BaseHolder::UnderRoot(path) => format!("`{}`", path.display()),
        BaseHolder::Elsewhere => "outside this directory, see `git worktree list`".to_string(),
    };
    Refusal::new(
        format!(
            "`{base}` lacks ignore rules, and another worktree has `{base}` checked out ({place})"
        ),
        format!(
            "Add these lines to `{ROOT_IGNORE}` in that worktree and commit it there: {}. Then \
             run `{again}` again here.",
            setup::quoted_list(missing)
        ),
    )
}

/// The git command that is in the middle of its work, by the file git keeps for it. Git commits
/// no single path during a merge or a cherry-pick, any commit ends a revert, and `git am
/// --abort` goes back over no commit that is not its own.
fn operation_in_progress(root: &Path) -> Result<Option<&'static str>, String> {
    for (marker, operation) in [
        ("MERGE_HEAD", "merge"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("rebase-apply/applying", "am"),
    ] {
        let path = setup::git_read(root, &["rev-parse", "--git-path", marker])?;
        let path = path.strip_suffix(b"\n").unwrap_or(&path);
        if root.join(OsStr::from_bytes(path)).exists() {
            return Ok(Some(operation));
        }
    }
    Ok(None)
}

/// Whether git ignores `path`. It ignores no path that is in the index.
fn is_ignored(root: &Path, path: &str) -> Result<bool, String> {
    let out = git_command(root)
        .args(["check-ignore", "-q", "--", path])
        .output()
        .map_err(|err| format!("git check-ignore: {err}"))?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!("git check-ignore: {}", out.status)),
    }
}

/// The command to run again after a stop.
fn rerun(flag: Option<&str>) -> String {
    match flag {
        Some(base) => format!("devflow init --base {}", shell_word(base)),
        None => "devflow init".to_string(),
    }
}

/// D-07: `root`, a canonical path, is the top directory of a repository's main work tree.
fn ensure_top_of_main_work_tree(root: &Path, again: &str) -> Result<(), Refusal> {
    let refuse = |why: String| {
        let place = "in the top directory of the project's main work tree";
        Refusal::new(why, format!("Run `{again}` {place}."))
    };
    let ask = |what: &str| {
        setup::git_read(root, &["rev-parse", what])
            .map_err(|why| refuse(format!("there is no git work tree here ({why})")))
    };
    let is = |what: &str| ask(what).map(|answer| answer.trim_ascii() == b"true");
    if !is("--is-inside-work-tree")? {
        return Err(refuse(if is("--is-bare-repository")? {
            "this repository is bare, so it has no checkout".to_string()
        } else {
            "this directory is inside the repository's `.git`".to_string()
        }));
    }
    let directory = |what: &str| {
        let answer = ask(what)?;
        // Only the newline git adds: a directory's name can hold others.
        let answer = answer.strip_suffix(b"\n").unwrap_or(&answer);
        root.join(OsStr::from_bytes(answer))
            .canonicalize()
            .map_err(|err| Refusal::unanswered(format!("git rev-parse {what}: {err}")))
    };
    if directory("--show-toplevel")? != root {
        return Err(refuse(
            "this directory is below the top directory of the repository".to_string(),
        ));
    }
    if directory("--git-dir")? != directory("--git-common-dir")? {
        return Err(refuse("this is a linked worktree".to_string()));
    }
    Ok(())
}

/// D-07, T-56-37: no run is live in the project, because `init` commits on the checkout the
/// run may be using. No answer is a refusal too.
fn ensure_no_live_run(root: &Path, again: &str) -> Result<(), Refusal> {
    use crate::commands::{RunnerLiveness, runner_liveness, status_phases};
    let phases = status_phases(root).map_err(|why| {
        Refusal::new(
            format!("whether a run is live could not be read: {why}"),
            "",
        )
    })?;
    for phase in phases {
        let (why, first) = match runner_liveness(root, phase) {
            Ok(RunnerLiveness::NotLive) => continue,
            Ok(RunnerLiveness::Live { .. }) => (
                format!("the run of phase {phase} is live"),
                format!("Wait until it has ended or run `devflow stop --phase {phase}`"),
            ),
            Ok(RunnerLiveness::Stopping { .. }) => (
                format!("the runner of phase {phase} is still exiting"),
                "Wait until it is gone".to_string(),
            ),
            Err(why) => {
                return Err(Refusal::new(
                    format!("whether a run of phase {phase} is live could not be read: {why}"),
                    "",
                ));
            }
        };
        return Err(Refusal::new(
            why,
            format!("{first}, then run `{again}` again."),
        ));
    }
    Ok(())
}

/// D-07: nothing is uncommitted or untracked, but for what the new rules will cover, and
/// for `.gitignore` when `change` replaces it, which has a rule of its own. This is the
/// unfiltered read, because `read_tree` hides a change to a GSD runtime file.
fn ensure_clean(
    root: &Path,
    base: &str,
    change: Option<&IgnoreChange>,
    again: &str,
) -> Result<(), Refusal> {
    let entries =
        crate::pipeline_outcomes::exact_tree_entries(root).map_err(Refusal::unanswered)?;
    let proposed = change.map(|change| &*change.target);
    let mut in_the_way = uncovered(root, base, proposed, &[], entries);
    in_the_way.retain(|(_, path)| change.is_none() || path != ROOT_IGNORE);
    if !in_the_way.is_empty() {
        let paths: Vec<_> = in_the_way.iter().map(|(_, path)| path).collect();
        let files = setup::quoted_list(&paths);
        // Check 6 refuses a base that tracks these, so they are not to be committed.
        let of_gsd = |(state, path): &&(String, String)| state == "??" && is_below_gsd(path);
        let count = in_the_way.iter().filter(of_gsd).count();
        let mut steps = Vec::new();
        if count < in_the_way.len() {
            let which = if count == 0 { "them" } else { "the others" };
            steps.push(format!("Commit or remove {which}"));
        }
        if count > 0 {
            // The first newline ends a last line that has none (#658).
            steps.push(
                "GSD writes the files under `.gsd/`, and the base must not track them: remove \
                 them, or keep them and run `printf '\\n*\\n' >> .gsd/.gitignore`"
                    .to_string(),
            );
        }
        return Err(Refusal::new(
            format!("the checkout has uncommitted or untracked files: {files}"),
            format!("{}, then run `{again}` again.", steps.join(". ")),
        ));
    }
    if change.is_some()
        && let Some(command) = unhide_command(root).map_err(Refusal::unanswered)?
    {
        return Err(Refusal::new(
            format!(
                "the index hides what `{ROOT_IGNORE}` is on disk, by the flag that \
                 `git ls-files -v {ROOT_IGNORE}` shows"
            ),
            format!("Run `{command}`, then `{again}` again."),
        ));
    }
    if let Some(change) = change
        && !is_committed_or_target(root, change).map_err(Refusal::unanswered)?
    {
        return Err(Refusal::new(
            format!("`{ROOT_IGNORE}` is not as `{base}` has it"),
            format!("Commit the change on `{base}` or undo it, then run `{again}` again."),
        ));
    }
    Ok(())
}

/// The command that makes git look at the `.gitignore` on disk again, when a flag in the index
/// keeps it from that: `S` for a file left out of a sparse checkout or flagged by hand, a
/// lower-case letter for one assumed unchanged. `git status` then shows no change of it, and
/// a missing one is no deletion.
fn unhide_command(root: &Path) -> Result<Option<&'static str>, String> {
    let entry = setup::git_read(root, &["ls-files", "-v", "--", ROOT_IGNORE])?;
    let is_set = |key: &str| {
        setup::git_read(root, &["config", "--type=bool", "--get", key])
            .is_ok_and(|value| value.trim_ascii() == b"true")
    };
    Ok(match entry.first() {
        // A cone always has the files at the top, so there the flag was set by hand.
        Some(b'S' | b's')
            if is_set("core.sparseCheckout") && !is_set("core.sparseCheckoutCone") =>
        {
            Some("git sparse-checkout add /.gitignore")
        }
        Some(b'S' | b's') => Some("git update-index --no-skip-worktree .gitignore"),
        Some(tag) if tag.is_ascii_lowercase() => {
            Some("git update-index --no-assume-unchanged .gitignore")
        }
        _ => None,
    })
}

/// Whether `path` is GSD's `.gsd/` or below it, which no rule of `init` covers (D-27).
fn is_below_gsd(path: &str) -> bool {
    path.strip_prefix(".gsd")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `entries`, as [`crate::pipeline_outcomes::exact_tree_entries`] reads them, without the
/// untracked files of GSD and DevFlow that the rules of `base` cover, where `proposed_root`
/// stands in for its root `.gitignore`. Git is asked about the path of each. The `missing` ones
/// of [`setup::SETUP_IGNORE_LINES`] cover nothing, and neither does a rule that git could not be
/// asked about.
pub(crate) fn uncovered(
    root: &Path,
    base: &str,
    proposed_root: Option<&[u8]>,
    missing: &[&str],
    entries: Vec<(String, String)>,
) -> Vec<(String, String)> {
    let is_run_file =
        |(state, path): &(String, String)| state == "??" && is_for_a_line(path, missing);
    let asked = entries.iter().filter(|entry| is_run_file(entry));
    let asked = asked.map(|(_, path)| path.clone()).collect();
    let at = Revision::local_branch(base);
    let ignored = setup::ignored_paths(root, &at, proposed_root, &asked).unwrap_or_default();
    entries
        .into_iter()
        .filter(|entry| !is_run_file(entry) || !ignored.contains(&entry.1))
        .collect()
}

/// Whether one of [`setup::SETUP_IGNORE_LINES`] but the `missing` ones names `path` or a
/// directory above it, at any depth. Which rule holds there is for git to say: this only keeps
/// a rule for another file from hiding one that is none of GSD's or DevFlow's.
fn is_for_a_line(path: &str, missing: &[&str]) -> bool {
    let path = format!("/{path}");
    let lines = setup::SETUP_IGNORE_LINES.iter().map(|(_, line)| *line);
    lines.filter(|line| !missing.contains(line)).any(|line| {
        // `/<line>` with the end of a name after it. A line for a directory ends in a slash.
        let whole = |(at, name): (usize, &str)| {
            let rest = &path[at + name.len()..];
            name.ends_with('/') || rest.is_empty() || rest.starts_with('/')
        };
        path.match_indices(&format!("/{line}")).any(whole)
    })
}

/// The new `devflow.toml` for `text`, the one that is there, which sets `set` (D-04).
/// `None` when that is `base` already.
fn decide_settings(
    root: &Path,
    text: Option<&str>,
    set: Option<&str>,
    base: &str,
    again: &str,
) -> Result<Option<Vec<u8>>, Refusal> {
    let edited = settings_with_base(text.unwrap_or_default().as_bytes(), base);
    let edited = edited.map_err(|why| {
        let way_on = match set {
            Some(set) => another_value_way_on(root, set, base, again),
            None => String::new(),
        };
        Refusal::new(format!("devflow.toml {why}"), way_on)
    })?;
    if edited.is_none() {
        return Ok(None);
    }
    let line = format!("base_branch = {}", toml::Value::String(base.to_string()));
    let path = root.join(DEVFLOW_TOML);
    if std::fs::symlink_metadata(path).is_ok_and(|file| file.is_symlink()) {
        return Err(Refusal::new(
            "devflow.toml is a symbolic link, which init would replace with a file",
            format!("Add `{line}` at the top of the file it points to, then run `{again}` again."),
        ));
    }
    let at = Revision::local_branch(base);
    if setup::tracks_settings(root, &at).map_err(Refusal::unanswered)? {
        return Err(Refusal::new(
            "git tracks devflow.toml, and init would leave its edit of it uncommitted",
            format!(
                "Add `{line}` at the top of devflow.toml and commit it, then run `{again}` again."
            ),
        ));
    }
    Ok(edited)
}

/// `bytes`, a `devflow.toml`, with `base` as its `base_branch` in a line of its own at the
/// start, where any TOML document takes it, and no other byte changed (D-04, D-25). `None`
/// when it is set to `base` already. The error is what stands in the way.
fn settings_with_base(bytes: &[u8], base: &str) -> Result<Option<Vec<u8>>, String> {
    const BOM: &[u8] = b"\xef\xbb\xbf";
    let text =
        std::str::from_utf8(bytes).map_err(|err| format!("cannot be read as text: {err}"))?;
    match setup::parse_settings(text)?.base_branch {
        Some(set) if set == base => return Ok(None),
        Some(set) => {
            return Err(format!(
                "sets `base_branch` to `{set}`, and init would set it to `{base}`"
            ));
        }
        None => {}
    }
    // Rendered by the TOML writer, so no name can end the string it is in (T-56-33).
    let value = toml::Value::String(base.to_string());
    let (bom, rest) = match bytes.strip_prefix(BOM) {
        Some(rest) => (BOM, rest),
        None => (&[][..], bytes),
    };
    let line = format!("base_branch = {value}\n");
    Ok(Some([bom, line.as_bytes(), rest].concat()))
}

/// What to do when `devflow.toml` sets `set` and the base would be `base`. Which of the two
/// is right is for the operator to say.
fn another_value_way_on(root: &Path, set: &str, base: &str, again: &str) -> String {
    if let Some(command) = setup::branch_from_origin(root, set) {
        return format!(
            "To keep `{set}`, run `{command}`, then `devflow init`. Or change that line to `{base}`."
        );
    }
    unusable(root, set, again).unwrap_or_else(|| {
        format!(
            "Change that line to `{base}`, or run `devflow init` without `--base` to keep `{set}`."
        )
    })
}

/// The branch phases start from (D-02): `flag`, else `set`, which is what `devflow.toml`
/// names, when it can be a base, else `develop` when it has the planning files. A `set` that is
/// only at origin comes before `develop`, as a refusal of its own, because the operator named
/// it. No other branch is taken, also not the only one with the files: every topic branch has
/// them too, so which is meant is for the operator to say (#659).
fn choose_base(root: &Path, flag: Option<&str>, set: Option<&str>) -> Result<String, Refusal> {
    use devflow_core::config::{DEVELOP, validate_base_branch};
    let is_branch = |name: &str| setup::ref_exists(root, &Revision::local_branch(name));
    if let Some(name) = flag {
        validate_base_branch(name).map_err(|why| Refusal::new(format!("--base: {why}"), ""))?;
        if !is_branch(name) {
            let way_on = match setup::branch_from_origin(root, name) {
                Some(command) => format!("Run `{command}`, then `{}`.", rerun(flag)),
                None => "Name a local branch that holds the planning files.".to_string(),
            };
            let why = format!("`{name}` (from --base) is not a local branch");
            return Err(Refusal::new(why, way_on));
        }
        return Ok(name.to_string());
    }
    if let Some(name) = set {
        if validate_base_branch(name).is_ok() && is_branch(name) {
            return Ok(name.to_string());
        }
        if let Some(command) = setup::branch_from_origin(root, name) {
            return Err(Refusal::new(
                format!("`{name}`, which devflow.toml names, is only at origin in this clone"),
                format!("Run `{command}`, then `devflow init`."),
            ));
        }
    }
    if tracks_planning_config(root, &Revision::local_branch(DEVELOP)) {
        return Ok(DEVELOP.to_string());
    }
    let mut refusal = no_base(root)?;
    if let Some(note) = set.and_then(|name| unusable(root, name, &rerun(flag))) {
        refusal.way_on = format!("{} {note}", refusal.way_on);
    }
    Err(refusal)
}

/// The refusal while `develop` has no planning files and the operator named no branch (D-02):
/// which local branches have them, whether origin's `develop` has, and the ways on. A merge is
/// one only when it is sure to bring the files.
fn no_base(root: &Path) -> Result<Refusal, Refusal> {
    use devflow_core::config::{DEVELOP, MAIN};
    let config = setup::CONFIG_PATH;
    let candidates = candidates(root)?;
    let is_here = setup::ref_exists(root, &Revision::local_branch(DEVELOP));
    let origin = Revision::origin_branch(DEVELOP);
    let is_at_origin = setup::ref_exists(root, &origin);
    let origin_has_it = is_at_origin && tracks_planning_config(root, &origin);

    let here = if is_here {
        format!("`{DEVELOP}` has no `{config}`")
    } else {
        format!("there is no local `{DEVELOP}` with GSD's `{config}`")
    };
    let names: Vec<_> = candidates.iter().map(|name| format!("`{name}`")).collect();
    let others = match &names[..] {
        [] => "no local branch that phases can start from has it".to_string(),
        [name] => format!("the one local branch that has it is {name}"),
        names => format!("the local branches that have it are {}", names.join(", ")),
    };
    let at_origin = match (is_at_origin, origin_has_it) {
        (false, _) => format!("`origin/{DEVELOP}` is not in this clone"),
        (true, true) => format!("the last fetched `origin/{DEVELOP}` has it"),
        (true, false) => format!("the last fetched `origin/{DEVELOP}` does not have it"),
    };
    let why = format!("{here}, {others}, and {at_origin}");

    let another = "start phases from another branch with `devflow init --base <branch>`";
    let from_origin = setup::branch_from_origin(root, DEVELOP);
    let way_on = if origin_has_it {
        if let Some(merge) = merge_for_planning_files(root, "devflow init") {
            format!("{merge} Or {another}.")
        } else if let Some(command) = from_origin {
            format!("Run `{command}`, then `devflow init`. Or {another}.")
        } else {
            format!(
                "Bring the planning files to `{DEVELOP}` and commit them there, then run `devflow \
                 init`. It has commits that `origin/{DEVELOP}` lacks, so joining the two may leave \
                 the files out. Or {another}."
            )
        }
    } else if !candidates.is_empty() {
        "Name the branch phases start from with `devflow init --base <branch>`.".to_string()
    } else if let Some(command) = from_origin {
        // A new `develop` could diverge from the one that waits at origin (D-11).
        format!("Run `{command}`, then `devflow init`.")
    } else if !tracks_planning_config(root, &Revision::local_branch(MAIN)) {
        "Set the project up with GSD's `/gsd-new-project` and commit its `.planning/`, then run \
         `devflow init`."
            .to_string()
    } else if is_here {
        let merge = setup::merge_local(root, DEVELOP, &Revision::local_branch(MAIN));
        format!(
            "Only `{MAIN}` has it. To bring the planning files to `{DEVELOP}`, you can {merge}. \
             Then run `devflow init`."
        )
    } else {
        let main = Revision::local_branch(MAIN);
        let make = format!("run `git switch -c {DEVELOP} {main}`");
        let aside = setup::settings_aside(root, IN_THE_PROJECT, &[main]);
        format!(
            "Only `{MAIN}` has it, and DevFlow needs an integration branch other than `{MAIN}`, \
             the production branch. Making one changes this repository's branching model. To do \
             it, {}, then `devflow init`.",
            setup::after(aside.as_deref(), &make)
        )
    };
    Ok(Refusal::new(why, way_on))
}

/// Why the `name` that `devflow.toml` sets cannot be the base, and `doctor`'s repair with
/// `again` as the `init` to run. `None` when it can, or when it only has to be made from origin.
fn unusable(root: &Path, name: &str, again: &str) -> Option<String> {
    let why = match devflow_core::config::validate_base_branch(name) {
        Err(why) => why,
        Ok(()) if setup::ref_exists(root, &Revision::local_branch(name)) => return None,
        Ok(()) if setup::branch_from_origin(root, name).is_some() => return None,
        Ok(()) => format!("`{name}` is not a local branch"),
    };
    let repair = setup::change_settings_repair(again);
    Some(format!(
        "The `base_branch` in devflow.toml has to change: {why}. To do that, {repair}."
    ))
}

/// The local branches with a planning config that could be the base: not `main` and no
/// phase branch.
fn candidates(root: &Path) -> Result<Vec<String>, Refusal> {
    let phase_branches = format!("{}phase-", devflow_core::config::FEATURE_PREFIX);
    Ok(local_branches(root)?
        .into_iter()
        .filter(|name| name != devflow_core::config::MAIN && !name.starts_with(&phase_branches))
        .filter(|name| tracks_planning_config(root, &Revision::local_branch(name)))
        .collect())
}

/// The names of the local branches.
fn local_branches(root: &Path) -> Result<Vec<String>, Refusal> {
    let refs = setup::git_read(root, &["for-each-ref", "--format=%(refname)", "refs/heads"]);
    let refs = refs.map_err(Refusal::unanswered)?;
    Ok(String::from_utf8_lossy(&refs)
        .lines()
        .filter_map(|full| full.strip_prefix("refs/heads/"))
        .map(str::to_string)
        .collect())
}

/// The way on when a merge is sure to bring `develop` GSD's planning files (#655): origin's has
/// them and `develop` is strictly behind it. A `develop` with commits of its own may have
/// deleted them, and a merge keeps that (#659). To set GSD up here would make a second setup.
/// `doctor` prints the same text where it would name `init`.
pub(crate) fn merge_for_planning_files(root: &Path, again: &str) -> Option<String> {
    use devflow_core::config::DEVELOP;
    let standing = setup::standing_to_origin(root, DEVELOP).ok()??;
    let brings =
        standing.ahead == 0 && tracks_planning_config(root, &Revision::origin_branch(DEVELOP));
    let merge = brings.then(|| setup::merge_from_origin(root, DEVELOP, again));
    merge?.ok()?
}

/// D-09: refuse a base whose planning config `start` and `doctor` would not accept.
/// `source` says whether devflow.toml names it. Then the repair may be another name there, and
/// a `--base` with this one would be in its way.
fn ensure_planning_config(
    root: &Path,
    base: &str,
    source: StartBaseSource,
    again: &str,
) -> Result<(), Refusal> {
    let again = match source {
        StartBaseSource::File => "devflow init",
        _ => again,
    };
    let config = setup::base_config(root, &Revision::local_branch(base));
    let config = config.map_err(Refusal::unanswered)?;
    match setup::config_fault(&config) {
        None => Ok(()),
        Some(fault) => Err(Refusal::new(
            format!("`{base}` {fault}"),
            format!(
                "To fix it, {}, then run `{again}` again.",
                setup::unusable_config_repair(base, &config, source)
            ),
        )),
    }
}

/// Whether `at` has a planning config, of whatever content.
fn tracks_planning_config(root: &Path, at: &Revision) -> bool {
    let config = format!("{at}:{}", setup::CONFIG_PATH);
    git_command(root)
        .args(["cat-file", "-e", &config])
        .output()
        .is_ok_and(|out| out.status.success())
}

/// The change of the base's root `.gitignore`.
struct IgnoreChange {
    /// The file as the base has it.
    committed: Option<CommittedIgnoreFile>,
    /// What it becomes.
    target: Vec<u8>,
}

/// The root `.gitignore` that gives `base` the lines it is `missing` (D-05). Refuses when
/// that file would not do it.
fn decide_ignore_file(
    root: &Path,
    base: &str,
    missing: &[&str],
    again: &str,
) -> Result<IgnoreChange, Refusal> {
    let at = Revision::local_branch(base);
    let files = setup::committed_ignore_files(root, &at).map_err(Refusal::unanswered)?;
    let committed = files.into_iter().find(|file| file.path == ROOT_IGNORE);
    let bytes = match &committed {
        None => &[][..],
        Some(CommittedIgnoreFile {
            bytes: Some(bytes), ..
        }) => bytes,
        // Git reads no rules through a link, and the write would follow it.
        Some(_) => {
            return Err(Refusal::new(
                format!("`{ROOT_IGNORE}` on `{base}` is not a regular file"),
                format!("Commit a regular `{ROOT_IGNORE}` there, then run `{again}` again."),
            ));
        }
    };
    let target = gitignore_target(bytes, missing);
    let beaten = setup::missing_ignore_lines(root, &at, Some(&target));
    if let Some(line) = beaten.map_err(Refusal::unanswered)?.first() {
        // The new lines are the last of the root file, so only a file nearer to the path
        // can take one back.
        let nested = Path::new(line).with_file_name(ROOT_IGNORE);
        let nested = nested.display();
        return Err(Refusal::new(
            format!(
                "`{line}` would still not be ignored on `{base}`, because a rule in `{nested}` \
                 takes it back"
            ),
            format!("Remove that rule from `{nested}`, commit it, then run `{again}` again."),
        ));
    }
    Ok(IgnoreChange { committed, target })
}

/// Whether `.gitignore` is, in the index and on disk, what the base has or what `init` would
/// write, which a commit that failed leaves behind (D-07, D-08). The file is replaced as a
/// whole and its staged version goes with it, so anything else would be lost (T-56-36,
/// T-56-51). The base is checked out here. The columns of `git status` prove none of this.
fn is_committed_or_target(root: &Path, change: &IgnoreChange) -> Result<bool, String> {
    let committed = change.committed.as_ref();
    // No file is as committed only where the base has none; elsewhere it is a deletion.
    let is_ours = |bytes: Option<&[u8]>| {
        bytes == committed.and_then(|file| file.bytes.as_deref())
            || bytes == Some(change.target.as_slice())
    };

    let entry = setup::git_read(
        root,
        &["ls-files", "-v", "--stage", "-z", "--", ROOT_IGNORE],
    )?;
    let staged = if entry.is_empty() {
        None
    } else {
        // `<tag> <mode> <blob> <stage>`. Stages 1 to 3 are a conflict. Git hides an edit to
        // a file tagged `S` (skip-worktree) or with a lower-case letter (assume-unchanged).
        let entry = String::from_utf8_lossy(&entry);
        let one = entry
            .strip_prefix("H ")
            .and_then(|entry| entry.strip_suffix(&format!(" 0\t{ROOT_IGNORE}\0")))
            .and_then(|entry| entry.split_once(' '));
        let Some((_, blob)) = one else {
            return Ok(false);
        };
        Some(setup::git_read(root, &["cat-file", "blob", blob])?)
    };
    if !is_ours(staged.as_deref()) {
        return Ok(false);
    }

    // `:<old mode> <new mode> <old id> <new id> <state>`. Another mode is a link, a deletion
    // or a changed executable bit; whether that bit counts is `core.fileMode`'s to say.
    let mode = committed.map_or("100644", |file| &file.mode);
    let keeps_mode =
        |diff: &str| diff.is_empty() || diff.split(' ').nth(1).is_some_and(|new| new == mode);
    let diff = |args: &[&str]| {
        setup::git_read(root, args).map(|out| String::from_utf8_lossy(&out).into_owned())
    };
    let in_index = diff(&["diff", "--cached", "--raw", "--", ROOT_IGNORE])?;
    let on_disk = diff(&["diff", "--raw", "--", ROOT_IGNORE])?;
    if !keeps_mode(&in_index) || !keeps_mode(&on_disk) {
        return Ok(false);
    }
    if staged.is_some() && on_disk.is_empty() {
        // Git compared them, with its own rules for line endings.
        return Ok(true);
    }
    let path = root.join(ROOT_IGNORE);
    let unread = |err: std::io::Error| format!("{ROOT_IGNORE}: {err}");
    match std::fs::symlink_metadata(&path) {
        Ok(file) if file.is_file() => {
            let bytes = std::fs::read(&path).map_err(unread)?;
            Ok(is_ours(Some(&bytes)))
        }
        Ok(_) => Ok(false),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(is_ours(None)),
        Err(err) => Err(unread(err)),
    }
}

/// What the base's root `.gitignore` becomes: its committed bytes, a newline when they do
/// not end in one, then a line for each missing rule. The file on disk is no input, so an
/// `init` that is run again computes the same file and adds no line twice (D-08).
fn gitignore_target(committed: &[u8], missing: &[&str]) -> Vec<u8> {
    let mut target = committed.to_vec();
    if !target.is_empty() && !target.ends_with(b"\n") {
        target.push(b'\n');
    }
    for line in missing {
        target.extend_from_slice(line.as_bytes());
        target.push(b'\n');
    }
    target
}

/// The commit `HEAD` is on, or `None` when there is none.
fn head_commit(root: &Path) -> Option<String> {
    let id = setup::git_read(root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]);
    let id = String::from_utf8(id.ok()?).ok()?;
    Some(id.trim().to_string())
}

/// The full name of the checked-out branch, or `None` when `HEAD` is detached. Only git's
/// newline is cut off, because a name can end in white space beyond ASCII (#658).
fn checked_out(root: &Path) -> Option<String> {
    let name = setup::git_read(root, &["symbolic-ref", "--quiet", "HEAD"]).ok()?;
    let name = String::from_utf8_lossy(&name);
    Some(name.trim_end_matches('\n').to_string())
}

/// `<branch> as <short id>` of the commit `HEAD` is on now, which is where git put `init`'s.
fn commit_name(root: &Path) -> String {
    let branch = checked_out(root);
    let branch = branch
        .as_deref()
        .and_then(|full| full.strip_prefix("refs/heads/"));
    let id = setup::git_read(root, &["rev-parse", "--short", "HEAD"]);
    let id = id.map(|id| String::from_utf8_lossy(&id).trim().to_string());
    format!(
        "{} as {}",
        branch.unwrap_or("a detached HEAD"),
        id.as_deref().unwrap_or("HEAD")
    )
}

/// Carry `plan` out (D-08): `.gitignore` first and `devflow.toml` last, because that file is
/// what says the project is set up. The error says how far `init` got; only a [`Refusal`]
/// says that nothing in the checkout was changed.
fn write(root: &Path, plan: &Plan, flag: Option<&str>) -> Result<(), String> {
    // First, while nothing else has changed: a new project has no `.devflow/`, and the temp
    // file below needs it.
    let run_files = devflow_dir(root);
    ensure_devflow_dir(&run_files).map_err(|err| {
        format!(
            "init could not make .devflow/: {err}. .gitignore and devflow.toml were not written, \
             and nothing was committed."
        )
    })?;

    let mut committed = None;
    if let Some(target) = &plan.ignore {
        let made = || head_commit(root) != plan.head;
        let stopped = |why: String| {
            if made() {
                stopped_after_commit(root, &why, flag)
            } else {
                format!(
                    "init wrote .gitignore, but {why}; nothing was committed, and devflow.toml was \
                     not written. Once that is fixed, run `{}` again.",
                    rerun(flag)
                )
            }
        };
        commit_ignore_file(root, target).map_err(&stopped)?;
        // `commit_path` also succeeds when git had nothing to commit, and the commit is
        // wherever `HEAD` was. So the base itself is asked.
        let base = &plan.base;
        let missing = setup::missing_ignore_lines(root, &Revision::local_branch(base), None)
            .map_err(|why| stopped(format!("the rules of `{base}` could not be read: {why}")))?;
        if !missing.is_empty() {
            let missing = missing.join("`, `");
            return Err(stopped(format!(
                "`{base}` still does not ignore `{missing}`"
            )));
        }
        if made() {
            committed = Some(commit_name(root));
        }
    }

    if let Some(edit) = &plan.settings {
        replace_settings(root, &run_files, edit).map_err(|err| match err {
            NotReplaced::Failed(err) => {
                let why = format!("devflow.toml could not be replaced ({err})");
                match committed {
                    Some(_) => stopped_after_commit(root, &why, flag),
                    None => format!(
                        "init stopped: {why}, so devflow.toml was not written. Nothing was \
                         committed."
                    ),
                }
            }
            NotReplaced::Changed => {
                let done = match &committed {
                    Some(name) => format!("init committed .gitignore on {name}, then stopped"),
                    None => "init stopped and committed nothing".to_string(),
                };
                format!(
                    "{done}: devflow.toml changed while init ran. Its newer state was kept, and \
                     devflow.toml was not written. Run `{}` again.",
                    rerun(flag)
                )
            }
        })?;
    }

    if let Some(name) = committed {
        println!("committed .gitignore on {name}");
    }
    Ok(())
}

/// D-03: the command that pushes `base`, and why it matters, when origin lacks a commit of it
/// or the branch. When `base` lacks commits of origin's, the merge comes first, because git
/// would reject the push. `init` runs none of this itself. `None` without an `origin`, where
/// there is nothing to push to and nothing to diverge from.
fn push_notice(root: &Path, base: &str) -> Option<String> {
    let remotes = setup::git_read(root, &["remote"]).ok()?;
    let has_origin = String::from_utf8_lossy(&remotes)
        .lines()
        .any(|name| name == "origin");
    if !has_origin {
        return None;
    }
    let standing = setup::standing_to_origin(root, base).ok().flatten();
    // The full ref: git rejects the plain name beside a tag of that name (#658).
    let branch = Revision::local_branch(base);
    let push = format!("`git push -u origin {}`", shell_word(branch.as_str()));
    let by_request =
        format!("If `{base}` is protected, take the commit there with a pull request.");
    if let Some(standing) = standing
        && let Some(step) = setup::merge_step_at(root, base, standing)
    {
        let behind = setup::behind_origin(base, standing);
        return Some(if standing.ahead == 0 {
            format!(
                "{behind}: {step}. `devflow start` refuses a base that is behind while it is \
                 checked out."
            )
        } else {
            format!(
                "{behind}, and the reverse: {step}, then push it: {push}. `devflow start` refuses \
                 the two as diverged. {by_request}"
            )
        });
    }
    // A count git could not give is no reason to say nothing.
    let level = standing.is_some_and(|standing| standing.ahead == 0);
    (!level).then(|| {
        format!(
            "push `{base}` now: {push}. Once `origin/{base}` has a commit that `{base}` lacks, \
             `devflow start` refuses the two as diverged. {by_request}"
        )
    })
}

/// The text of an `init` that stopped after its commit: the commit stays, so it is named.
fn stopped_after_commit(root: &Path, why: &str, flag: Option<&str>) -> String {
    format!(
        "init committed .gitignore on {}, then stopped: {why}. devflow.toml was not written. Once \
         that is fixed, run `{}` again.",
        commit_name(root),
        rerun(flag)
    )
}

/// Write `target` to `.gitignore`, in place so that the file keeps its mode, and commit that
/// one path.
fn commit_ignore_file(root: &Path, target: &[u8]) -> Result<(), String> {
    std::fs::write(root.join(ROOT_IGNORE), target)
        .map_err(|err| format!("not all of it ({err})"))?;
    GitFlow::new(root)
        .commit_path(ROOT_IGNORE, COMMIT_SUBJECT)
        .map_err(|err| format!("git did not commit it ({err})"))
}

/// Why `devflow.toml` is still what it was before [`replace_settings`].
#[derive(Debug)]
enum NotReplaced {
    /// It is not what `init` read any more.
    Changed,
    Failed(std::io::Error),
}

/// Whether `path` is still what was read: no file for `None`, else a regular file with those
/// bytes. One that cannot be read counts as changed, because it could be read before.
fn is_as_read(path: &Path, read: Option<&[u8]>) -> bool {
    match (std::fs::symlink_metadata(path), read) {
        (Err(err), None) => err.kind() == std::io::ErrorKind::NotFound,
        (Ok(file), Some(read)) => {
            file.is_file() && std::fs::read(path).is_ok_and(|now| now == read)
        }
        _ => false,
    }
}

/// Replace `devflow.toml` by `edit` in one step (T-56-34), through a temp file in
/// `run_files`, where the ignore rules cover it if this process dies. The new file has the
/// mode of the one it replaces. A hook of `init`'s commit or an editor can change the file
/// after `init` read it, so it is compared with that right before it is replaced (#658).
fn replace_settings(root: &Path, run_files: &Path, edit: &SettingsEdit) -> Result<(), NotReplaced> {
    let temp = run_files.join(format!(".{DEVFLOW_TOML}.{}.tmp", std::process::id()));
    let path = root.join(DEVFLOW_TOML);
    let written = std::fs::File::create(&temp).and_then(|mut file| {
        if let Ok(replaced) = std::fs::metadata(&path) {
            file.set_permissions(replaced.permissions())?;
        }
        file.write_all(&edit.target)?;
        file.sync_all()
    });
    let replaced = written.map_err(NotReplaced::Failed).and_then(|()| {
        if !is_as_read(&path, edit.read.as_deref()) {
            return Err(NotReplaced::Changed);
        }
        std::fs::rename(&temp, &path).map_err(NotReplaced::Failed)
    });
    if replaced.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    replaced
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestError, TestRunner};

    /// D-05, D-08: the new file is the committed bytes, a newline when they lack one, and
    /// one line for each missing rule. Nothing else goes in, so a second run over the same
    /// commit gives the same file.
    #[test]
    fn the_target_is_the_committed_bytes_plus_the_missing_lines() {
        let two = [".devflow/", "devflow.toml"];
        let rows: [(&[u8], &[&str], &[u8]); 5] = [
            (b"", &two, b".devflow/\ndevflow.toml\n"),
            (b"target/\n", &two, b"target/\n.devflow/\ndevflow.toml\n"),
            (b"target/", &two, b"target/\n.devflow/\ndevflow.toml\n"),
            (
                b".devflow/\n# mine\n.worktrees/\n",
                &[".planning/state.json", "devflow.toml"],
                b".devflow/\n# mine\n.worktrees/\n.planning/state.json\ndevflow.toml\n",
            ),
            (b"\xff\r\n", &[".devflow/"], b"\xff\r\n.devflow/\n"),
        ];
        for (committed, missing, target) in rows {
            assert_eq!(
                gitignore_target(committed, missing),
                target,
                "{:?}",
                String::from_utf8_lossy(committed)
            );
        }
    }

    fn git(root: &Path, args: &[&str]) {
        let status = devflow_core::test_support::git_command(root)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    /// Commit a planning config on the checked-out branch.
    fn commit_config(root: &Path) {
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(setup::CONFIG_PATH), "{}").unwrap();
        git(root, &["add", setup::CONFIG_PATH]);
        git(root, &["commit", "-q", "-m", "config"]);
    }

    /// D-02: `--base`, then the `base_branch` that is set, where one that is only at origin is
    /// refused as itself, then `develop`. No other branch is taken without the operator's word
    /// (#659), also not a lone one that is checked out: the refusal lists it, and never a phase
    /// branch or `main`. A merge is named only while it is sure to bring the files.
    #[test]
    fn the_base_choice_follows_the_order() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        // `main` and a checked-out `develop`, both without planning files.
        crate::test_support::init_repo(root);
        git(root, &["branch", "bare"]);
        let choose = |flag, set| choose_base(root, flag, set).map_err(|why| why.to_string());
        let chosen = |name: &str| Ok(name.to_string());
        let refusal = |flag, set| choose(flag, set).expect_err("a base was chosen");
        let says = |text: &str, parts: &[&str], never: &[&str]| {
            for part in parts {
                assert!(text.contains(part), "no {part}: {text}");
            }
            for part in never {
                assert!(!text.contains(part), "{part}: {text}");
            }
        };
        let (by_name, not_here) = (
            "`devflow init --base <branch>`",
            "`origin/develop` is not in this clone",
        );

        // Nothing has the files.
        let text = refusal(None, None);
        says(
            &text,
            &["/gsd-new-project", "no local branch", not_here],
            &[],
        );
        assert_eq!(choose(Some("bare"), None), chosen("bare"));
        assert_eq!(choose(None, Some("bare")), chosen("bare"));

        // `develop` has none, and one other branch does. It is checked out, and only listed.
        git(root, &["switch", "-q", "-c", "topic"]);
        commit_config(root);
        for never in ["feature/phase-03", "feature/phase-12.1"] {
            git(root, &["branch", never]);
        }
        git(root, &["branch", "-f", "main"]);
        let not_listed = &["phase-", "`main`", "git merge", "/gsd-new-project"];
        says(
            &refusal(None, None),
            &["`topic`", by_name, not_here],
            not_listed,
        );
        assert_eq!(choose(None, Some("bare")), chosen("bare"));
        assert_eq!(choose(Some("develop"), Some("bare")), chosen("develop"));
        assert_eq!(choose(Some("topic"), None), chosen("topic"));

        // A `base_branch` that is only at origin is the branch the operator named, whatever
        // else there is: another branch with the files, several, or none.
        let away = &["`away`", "`git branch away refs/remotes/origin/away`"];
        git(root, &["update-ref", "refs/remotes/origin/away", "main"]);
        says(&refusal(None, Some("away")), away, &["--base", "`topic`"]);
        git(root, &["branch", "other"]);
        says(&refusal(None, Some("away")), away, &["--base", "`topic`"]);

        // Several are listed the same way as one.
        let text = refusal(None, None);
        says(&text, &["`other`, `topic`", by_name, not_here], not_listed);
        assert_eq!(choose(None, Some("other")), chosen("other"));
        git(root, &["branch", "-q", "-D", "other"]);

        // Origin's `develop` has them and `develop` is strictly behind it.
        let merge = "`git merge --ff-only refs/remotes/origin/develop`";
        let waiting = "refs/remotes/origin/develop";
        let has_it = "the last fetched `origin/develop` has it";
        git(root, &["update-ref", waiting, "main"]);
        for (set, named) in [(None, by_name), (Some("gone"), "`gone`")] {
            let text = refusal(None, set);
            says(&text, &[merge, named, by_name, has_it, "`topic`"], &[]);
        }
        says(&refusal(None, Some("away")), away, &["git merge"]);
        for set in ["topic", "bare"] {
            assert_eq!(choose(None, Some(set)), chosen(set));
        }
        // It has diverged, or it deleted the files: a merge may not bring them.
        git(root, &["switch", "-q", "develop"]);
        git(root, &["commit", "-q", "--allow-empty", "-m", "ours"]);
        let no_merge = &["git merge", "git rebase", "git branch"];
        let bring = "Bring the planning files to `develop`";
        says(
            &refusal(None, None),
            &[bring, by_name, has_it, "`topic`"],
            no_merge,
        );
        git(root, &["reset", "-q", "--hard", waiting]);
        git(root, &["rm", "-q", setup::CONFIG_PATH]);
        git(root, &["commit", "-q", "-m", "without the files"]);
        says(
            &refusal(None, None),
            &[bring, by_name, has_it, "`topic`"],
            no_merge,
        );
        // Origin's `develop` has none either.
        git(root, &["update-ref", waiting, "develop"]);
        let lacks_it = "the last fetched `origin/develop` does not have it";
        says(
            &refusal(None, None),
            &["`topic`", by_name, lacks_it],
            no_merge,
        );
        git(root, &["update-ref", "-d", waiting]);

        // No `develop` anywhere, then one at origin only.
        git(root, &["switch", "-q", "topic"]);
        git(root, &["branch", "-q", "-D", "develop"]);
        says(
            &refusal(None, None),
            &["`topic`", by_name, not_here],
            no_merge,
        );
        git(root, &["update-ref", waiting, "main"]);
        let make = "`git branch develop refs/remotes/origin/develop`";
        says(
            &refusal(None, None),
            &["`topic`", make, by_name, has_it],
            &["git merge"],
        );
        assert_eq!(choose(Some("topic"), None), chosen("topic"));
        assert_eq!(choose(None, Some("topic")), chosen("topic"));
        assert!(refusal(None, Some("gone")).contains("`gone`"));

        // `develop` has them too, while `topic` is still the checked-out branch.
        git(root, &["branch", "develop", "main"]);
        assert_eq!(choose(None, None), chosen("develop"));
        assert_eq!(choose(None, Some("topic")), chosen("topic"));
        says(&refusal(None, Some("away")), away, &["--base"]);
        for unusable in ["main", "gone", "", "-x"] {
            assert_eq!(
                choose(None, Some(unusable)),
                chosen("develop"),
                "{unusable}"
            );
        }
        for (flag, why) in [
            ("main", "production branch"),
            ("gone", "not a local branch"),
            ("refs/heads/topic", "not a local branch"),
            ("-x", "option"),
            ("", "empty"),
        ] {
            let text = refusal(Some(flag), Some("topic"));
            assert!(
                text.contains("--base") && text.contains(why),
                "{flag}: {text}"
            );
        }
        says(&refusal(Some("away"), None), &away[1..], &[]);
    }

    /// A project on `develop`, which has the planning files, with `settings` as its
    /// `devflow.toml`.
    fn project_with(settings: &[u8]) -> tempfile::TempDir {
        let repo = tempfile::tempdir().unwrap();
        crate::test_support::init_repo(repo.path());
        commit_config(repo.path());
        std::fs::write(repo.path().join(DEVFLOW_TOML), settings).unwrap();
        repo
    }

    /// D-04: a file with another base, one the resolver cannot read and one git tracks are
    /// for the operator to change. Only a `base_branch` at the top level counts as set.
    #[test]
    fn a_devflow_toml_init_cannot_edit_is_refused() {
        const BROKEN: &str = "correct devflow.toml";
        let rows: [(&[u8], &[&str]); 8] = [
            (b"base_branch = \"trunk\"\n", &["`trunk`", "`develop`"]),
            (b"[base_branch]\nname = \"develop\"\n", &[BROKEN]),
            (b"capture_retention = \n", &["does not parse", BROKEN]),
            (b"# \xff\xfe\n", &["cannot be read as text", BROKEN]),
            (b"capture_retention = \"5\"\n", &["does not parse", BROKEN]),
            (
                b"base_branch = \"develop\"\ncapture_retention = \"5\"\n",
                &["does not parse", BROKEN],
            ),
            (
                b"base_branch = \"develop\"\nbase_branch = \"develop\"\n",
                &[BROKEN],
            ),
            (
                b"base_branch = \"main\"\n",
                &["`develop`", "production branch", "remove that line"],
            ),
        ];
        for (settings, says) in rows {
            let repo = project_with(settings);
            for flag in [None, Some("develop")] {
                let shown = String::from_utf8_lossy(settings);
                let refusal = decide(repo.path(), flag, None);
                let text = refusal.expect_err(&shown).to_string();
                for part in says {
                    assert!(text.contains(part), "{shown:?}: no {part:?} in: {text}");
                }
            }
        }

        // `--base` against a branch that would do.
        let repo = project_with(b"base_branch = \"develop\"\n");
        git(repo.path(), &["branch", "topic"]);
        let text = decide(repo.path(), Some("topic"), None)
            .expect_err("another value")
            .to_string();
        assert!(
            text.contains("`develop`") && text.contains("`topic`"),
            "{text}"
        );

        // In a commit and the index, in the index only, and in the base's commit only.
        let record: &[&str] = &["commit", "-q", "-m", "settings"];
        let unstage: &[&str] = &["rm", "-q", "--cached", DEVFLOW_TOML];
        let rows: [(&str, &[&[&str]]); 4] = [
            ("", &[record]),
            ("capture_retention = 5\n", &[record]),
            ("", &[]),
            ("", &[record, unstage]),
        ];
        for (tracked, steps) in rows {
            let repo = project_with(tracked.as_bytes());
            git(repo.path(), &["add", "-f", DEVFLOW_TOML]);
            for step in steps {
                git(repo.path(), step);
            }
            let text = decide(repo.path(), None, None)
                .expect_err("tracked")
                .to_string();
            for part in [
                "git tracks devflow.toml",
                "`base_branch = \"develop\"`",
                "commit",
            ] {
                assert!(text.contains(part), "no {part:?} in: {text}");
            }
        }

        let elsewhere = b"[other]\nbase_branch = \"trunk\"\n";
        let repo = project_with(elsewhere);
        let plan = decide(repo.path(), None, None).expect("a key in another table");
        let line = b"base_branch = \"develop\"\n";
        let edit = plan.settings.expect("an edit");
        assert_eq!(edit.read.as_deref(), Some(&elsewhere[..]));
        assert_eq!(edit.target, [&line[..], elsewhere].concat());
        let repo = project_with(line);
        assert_eq!(decide(repo.path(), None, None).expect("set").settings, None);
        // Nothing to write is no reason to refuse a tracked file.
        git(repo.path(), &["add", "-f", DEVFLOW_TOML]);
        git(repo.path(), record);
        assert_eq!(
            decide(repo.path(), None, None).expect("tracked").settings,
            None
        );
    }

    /// IN-87: `init --base <branch>` that refuses names itself as the command to run again.
    /// Without the flag that could set the project up on another branch.
    #[test]
    fn a_refusal_of_a_named_base_keeps_the_name_in_the_rerun() {
        const LINK: &str = "a link";
        let commit = |root: &Path, path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            if text == LINK {
                std::os::unix::fs::symlink("elsewhere", path).unwrap();
            } else {
                std::fs::write(path, text).unwrap();
            }
            git(root, &["add", "-A", "-f"]);
            git(root, &["commit", "-q", "-m", "a change"]);
        };
        type Break<'a> = &'a dyn Fn(&Path);
        let rows: [(&str, Break); 7] = [
            ("does not parse", &|root| {
                std::fs::write(root.join(DEVFLOW_TOML), "base_branch = \n").unwrap();
            }),
            ("not a local branch", &|root| {
                std::fs::write(root.join(DEVFLOW_TOML), "base_branch = \"gone\"\n").unwrap();
            }),
            ("symbolic link", &|root| {
                std::os::unix::fs::symlink("elsewhere", root.join(DEVFLOW_TOML)).unwrap();
            }),
            ("git tracks devflow.toml", &|root| {
                commit(root, DEVFLOW_TOML, "")
            }),
            ("not a JSON object", &|root| {
                commit(root, setup::CONFIG_PATH, "[]")
            }),
            ("not a regular file", &|root| {
                commit(root, ROOT_IGNORE, LINK)
            }),
            ("takes it back", &|root| {
                commit(root, ".planning/.gitignore", "!state.json\n");
            }),
        ];
        for (why, break_it) in rows {
            let repo = tempfile::tempdir().unwrap();
            let root = repo.path();
            crate::test_support::init_repo(root);
            commit_config(root);
            git(root, &["switch", "-q", "-c", "trunk"]);
            break_it(root);
            let text = decide(root, Some("trunk"), None)
                .expect_err(why)
                .to_string();
            for part in [why, "`devflow init --base trunk`"] {
                assert!(text.contains(part), "no {part:?} in: {text}");
            }
            assert!(!text.contains("`devflow init`"), "{text}");
        }

        // Dropped where that is the point: to keep the branch that devflow.toml names, and
        // where devflow.toml names the same one and is what may have to change.
        let repo = project_with(b"base_branch = \"develop\"\n");
        let root = repo.path();
        git(root, &["branch", "topic"]);
        let refusal = |flag| decide(root, Some(flag), None).expect_err(flag).to_string();
        assert!(refusal("topic").contains("run `devflow init` without `--base`"));
        git(root, &["rm", "-q", setup::CONFIG_PATH]);
        git(root, &["commit", "-q", "-m", "no config"]);
        let text = refusal("develop");
        assert!(text.contains("then run `devflow init` again"), "{text}");
    }

    /// T-56-34: a link is not replaced by a file, not even one that points nowhere.
    #[test]
    fn a_symlinked_devflow_toml_is_refused() {
        for target in ["settings.toml", "nowhere.toml"] {
            let repo = project_with(b"");
            let root = repo.path();
            std::fs::remove_file(root.join(DEVFLOW_TOML)).unwrap();
            std::fs::write(root.join("settings.toml"), "capture_retention = 5\n").unwrap();
            std::os::unix::fs::symlink(target, root.join(DEVFLOW_TOML)).unwrap();
            let text = decide(root, None, None).expect_err(target).to_string();
            assert!(text.contains("symbolic link"), "{text}");
        }
    }

    /// D-07, T-56-36: `.gitignore` is accepted, in the index and on disk, only as the base
    /// has it or as `init` would write it. Every row is a state of a real repository, and a
    /// refused one is still there afterwards.
    #[test]
    fn only_the_committed_or_target_bytes_are_accepted() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        const COMMITTED: &str = "target/\n";
        const TARGET: &str = "target/\n.planning/state.json\n.planning/milestone.lock\n\
                              .worktrees/\n.devflow/\ndevflow.toml\n";
        /// The target where the base has no file.
        const NEW: &str = ".planning/state.json\n.planning/milestone.lock\n.worktrees/\n\
                           .devflow/\ndevflow.toml\n";
        const MINE: &str = "target/\nmine/\n";
        fn put(root: &Path, text: &str) {
            std::fs::write(root.join(ROOT_IGNORE), text).unwrap();
        }
        fn stage(root: &Path, text: &str) {
            put(root, text);
            git(root, &["add", ROOT_IGNORE]);
        }
        fn remove(root: &Path) {
            std::fs::remove_file(root.join(ROOT_IGNORE)).unwrap();
        }
        fn put_executable(root: &Path, text: &str) {
            devflow_core::test_support::write_executable(&root.join(ROOT_IGNORE), text);
        }
        /// A link to a file with `text`, which is where the new rules cover it.
        fn link(root: &Path, text: &str) {
            std::fs::create_dir_all(root.join(".devflow")).unwrap();
            std::fs::write(root.join(".devflow/rules"), text).unwrap();
            let _ = std::fs::remove_file(root.join(ROOT_IGNORE));
            symlink(".devflow/rules", root.join(ROOT_IGNORE)).unwrap();
        }
        /// The three stages of a conflict, each with the committed bytes.
        fn unmerge(root: &Path) {
            let entry = setup::git_read(root, &["ls-files", "--stage", ROOT_IGNORE]).unwrap();
            let entry = String::from_utf8(entry).unwrap();
            let stages = [1, 2, 3].map(|n| entry.replace(" 0\t", &format!(" {n}\t")));
            let input = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(input.path(), stages.concat()).unwrap();
            git(root, &["rm", "-q", "--cached", ROOT_IGNORE]);
            let status = devflow_core::test_support::git_command(root)
                .args(["update-index", "--index-info"])
                .stdin(std::fs::File::open(input.path()).unwrap())
                .status()
                .unwrap();
            assert!(status.success());
        }
        fn hide(root: &Path, flag: &str) {
            git(root, &["update-index", flag, ROOT_IGNORE]);
            put(root, MINE);
        }

        type Edit = fn(&Path);
        // (the state, whether the base has the file, whether it is accepted, how it is made)
        let rows: [(&str, bool, bool, Edit); 24] = [
            ("untouched", true, true, |_| {}),
            ("checked out with other line endings", true, true, |root| {
                git(root, &["config", "core.autocrlf", "true"]);
                put(root, "target/\r\n");
            }),
            ("no file", false, true, |_| {}),
            ("the target staged", true, true, |root| stage(root, TARGET)),
            ("the target on disk", true, true, |root| put(root, TARGET)),
            (
                "the target staged under the committed file",
                true,
                true,
                |root| {
                    stage(root, TARGET);
                    put(root, COMMITTED);
                },
            ),
            ("the target untracked", false, true, |root| put(root, NEW)),
            ("the target staged as a new file", false, true, |root| {
                stage(root, NEW);
            }),
            ("an edit staged", true, false, |root| stage(root, MINE)),
            (
                "an edit staged under the committed file",
                true,
                false,
                |root| {
                    stage(root, MINE);
                    put(root, COMMITTED);
                },
            ),
            ("an edit on disk", true, false, |root| put(root, MINE)),
            ("an edit on the staged target", true, false, |root| {
                stage(root, TARGET);
                put(root, MINE);
            }),
            (
                "an untracked file of the operator's",
                false,
                false,
                |root| {
                    put(root, MINE);
                },
            ),
            (
                "an empty new file staged under the target",
                false,
                false,
                |root| {
                    stage(root, "");
                    put(root, NEW);
                },
            ),
            ("deleted on disk", true, false, remove),
            ("deleted in the index", true, false, |root| {
                git(root, &["rm", "-q", "--cached", ROOT_IGNORE]);
            }),
            ("deleted in both", true, false, |root| {
                git(root, &["rm", "-q", ROOT_IGNORE]);
            }),
            ("unmerged", true, false, unmerge),
            ("a link to the target", true, false, |root| {
                link(root, TARGET)
            }),
            ("an untracked link to the target", false, false, |root| {
                link(root, NEW);
            }),
            ("executable", true, false, |root| {
                put_executable(root, COMMITTED)
            }),
            ("the target staged as executable", true, false, |root| {
                put_executable(root, TARGET);
                git(root, &["add", ROOT_IGNORE]);
            }),
            ("hidden by skip-worktree", true, false, |root| {
                hide(root, "--skip-worktree");
            }),
            ("hidden by assume-unchanged", true, false, |root| {
                hide(root, "--assume-unchanged");
            }),
        ];
        let state = |root: &Path| {
            let path = root.join(ROOT_IGNORE);
            let mode = std::fs::symlink_metadata(&path).map(|file| file.permissions().mode());
            let index = setup::git_read(root, &["ls-files", "-v", "--stage"]).unwrap();
            (index, mode.ok(), std::fs::read(&path).ok())
        };
        for (name, on_the_base, accepted, edit) in rows {
            let repo = project_with(b"");
            let root = repo.path();
            if on_the_base {
                stage(root, COMMITTED);
                git(root, &["commit", "-q", "-m", "rules"]);
            }
            edit(root);
            let before = state(root);
            match decide(root, None, None) {
                Ok(plan) => {
                    assert!(accepted, "{name}: accepted");
                    let target = if on_the_base { TARGET } else { NEW };
                    assert_eq!(plan.ignore.as_deref(), Some(target.as_bytes()), "{name}");
                }
                Err(why) => {
                    let why = why.to_string();
                    assert!(!accepted, "{name}: {why}");
                    let named = if name.starts_with("hidden") {
                        "the index hides what `.gitignore` is on disk"
                    } else {
                        "`.gitignore` is not as `develop` has it"
                    };
                    assert!(why.contains(named), "{name}: {why}");
                }
            }
            assert_eq!(state(root), before, "{name}");
        }
    }

    /// Whether one of the setup lines is for `path` or for a directory above it, at any depth.
    /// Written without the production code, whose choice of paths it checks.
    fn is_a_run_file(path: &str) -> bool {
        let names: Vec<_> = path.split('/').collect();
        let is_in = |at: usize| {
            let below = names.get(at + 1);
            match names[at] {
                "devflow.toml" => true,
                ".worktrees" | ".devflow" => below.is_some(),
                ".planning" => matches!(below, Some(&("state.json" | "milestone.lock"))),
                _ => false,
            }
        };
        (0..names.len()).any(is_in)
    }

    /// D-07, #658, #659: of GSD's and DevFlow's own files the clean-tree check leaves out an
    /// untracked one exactly when `git status` does under the same rules, whatever form they have
    /// and wherever the file is. It leaves out no other file, whatever git does. Control: the
    /// names alone, with nothing asked of git, find a counterexample.
    #[test]
    fn a_path_is_covered_exactly_when_git_would_ignore_it() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        git(root, &["rm", "-rfq", "."]);
        git(root, &["commit", "-q", "--allow-empty", "-m", "no file"]);
        // The developer's own rules are none of the base's.
        git(root, &["config", "core.excludesFile", "/dev/null"]);
        let lines = setup::SETUP_IGNORE_LINES.map(|(_, line)| line);

        // Each line: as it is, at the root alone, below `a` or `\u{e9}`, or not there. A line
        // with a slash in it holds at the root alone as it is too. The rest are rules for names
        // that are none of ours.
        let forms = prop::sample::select(vec!["", "/", "a/", "\u{e9}/", "**/", "#"]);
        let forms = prop::collection::vec(forms, lines.len());
        let others = prop::sample::subsequence(vec!["x", "state.json"], 0..=2);
        let rules = (forms, others).prop_map(move |(forms, others)| {
            let ours = forms
                .iter()
                .zip(lines)
                .map(|(form, line)| form.to_string() + line);
            let others = others.into_iter().map(str::to_string);
            ours.chain(others).collect::<Vec<_>>().join("\n")
        });
        let mut parts = vec![
            "a",
            ":x",
            "x",
            "x y",
            "\u{e9}",
            "state.json.bak",
            ".devflowx",
        ];
        parts.extend(lines.iter().flat_map(|line| line.split('/')));
        parts.retain(|part| !part.is_empty());
        let any_path = prop::collection::vec(prop::sample::select(parts), 1..5);
        // The lines themselves, below some directory or none, and what is below them, so that
        // both answers are common.
        let above = prop::sample::select(vec!["", "a/", "\u{e9}/", "x y/"]);
        let a_line = prop::sample::select(lines.to_vec());
        let near = (above, a_line, any_path.clone()).prop_map(|(above, line, below)| {
            let below = if line.ends_with('/') { below[0] } else { "" };
            format!("{above}{line}{below}")
        });
        let path = prop_oneof![any_path.prop_map(|parts| parts.join("/")), near];
        let paths = prop::collection::vec(path, 1..20);

        let status = || crate::pipeline_outcomes::exact_tree_entries(root).unwrap();
        type Entries = Vec<(String, String)>;
        let check = |rule: &dyn Fn(&str, Entries) -> Entries| {
            let config = Config {
                cases: 128,
                failure_persistence: None,
                ..Config::default()
            };
            TestRunner::new(config).run(&(rules.clone(), paths.clone()), |(rules, paths)| {
                for entry in std::fs::read_dir(root).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() && !path.ends_with(".git") {
                        std::fs::remove_dir_all(path).unwrap();
                    } else if path.is_file() {
                        std::fs::remove_file(path).unwrap();
                    }
                }
                for path in paths {
                    let path = root.join(path);
                    // One path can need as a directory what is a file for another.
                    if std::fs::create_dir_all(path.parent().unwrap()).is_ok() {
                        let _ = std::fs::write(path, "");
                    }
                }
                let entries = status();
                std::fs::write(root.join(ROOT_IGNORE), &rules).unwrap();
                let listed = status();
                let expected: Entries = entries
                    .iter()
                    .filter(|entry| !is_a_run_file(&entry.1) || listed.contains(entry))
                    .cloned()
                    .collect();
                prop_assert_eq!(rule(&rules, entries), expected, "under {:?}", rules);
                Ok(())
            })
        };
        check(&|rules, entries| uncovered(root, "develop", Some(rules.as_bytes()), &[], entries))
            .unwrap();
        let by_name = check(&|_, mut entries| {
            entries.retain(|(_, path)| !is_a_run_file(path));
            entries
        });
        assert!(
            matches!(by_name, Err(TestError::Fail(..))),
            "the control found no counterexample: {by_name:?}"
        );
    }

    /// D-07, T-56-37: whether a run is live is asked before a write, and no answer is not
    /// a no. A runner that is still exiting is not gone either.
    #[test]
    fn an_unreadable_liveness_is_a_refusal() {
        use crate::service::{ManagerUnavailableKind, double};
        let repo = project_with(b"");
        let run_files = devflow_dir(repo.path());
        ensure_devflow_dir(&run_files).unwrap();
        // The lock file of a phase whose runner is gone: the user manager is asked too.
        std::fs::write(run_files.join(".runner-03"), "").unwrap();
        decide(repo.path(), None, None).expect("control: no run is live");

        double::set_unit_state(Ok("deactivating"));
        let refusal = decide(repo.path(), None, None);
        double::set_unit_state(Ok("inactive"));
        let text = refusal.expect_err("still exiting").to_string();
        assert!(
            text.contains("the runner of phase 3 is still exiting"),
            "{text}"
        );

        double::set_manager(Some(ManagerUnavailableKind::Unreachable));
        let refusal = decide(repo.path(), None, None);
        double::set_manager(None);
        let text = refusal.expect_err("no answer").to_string();
        assert!(
            text.contains("whether a run of phase 3 is live could not be read"),
            "{text}"
        );

        std::fs::remove_dir_all(&run_files).unwrap();
        std::fs::write(&run_files, "not a directory").unwrap();
        let refusal = decide(repo.path(), None, None);
        let text = refusal.expect_err("no phase list").to_string();
        assert!(
            text.contains("whether a run is live could not be read"),
            "{text}"
        );
    }

    /// T-az5-02 (#658): `init` replaces `devflow.toml` only while it is what `init` read. For
    /// any two states of the file, each no file or some bytes, equal ones end with the new
    /// text, and any others keep what is there and are an error. A link and a directory are
    /// never what was read. No temp file stays behind.
    #[test]
    fn settings_are_replaced_only_while_they_are_as_they_were_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run_files = devflow_dir(root);
        ensure_devflow_dir(&run_files).unwrap();
        let path = root.join(DEVFLOW_TOML);
        let files = || std::fs::read_dir(&run_files).unwrap().count();
        let at_first = files();
        let edit = |read: &Option<Vec<u8>>| SettingsEdit {
            read: read.clone(),
            target: b"base_branch = \"develop\"\n".to_vec(),
        };

        let state = || prop::option::of(prop::collection::vec(any::<u8>(), 0..6));
        let states = (state(), state(), any::<bool>())
            .prop_map(|(read, now, same)| (read.clone(), if same { read } else { now }));
        proptest!(|((read, now) in states)| {
            let _ = std::fs::remove_file(&path);
            if let Some(now) = &now {
                std::fs::write(&path, now).unwrap();
            }
            let edit = edit(&read);
            let result = replace_settings(root, &run_files, &edit);
            let left = std::fs::read(&path).ok();
            if read == now {
                prop_assert!(result.is_ok(), "{:?}", result);
                prop_assert_eq!(left, Some(edit.target));
            } else {
                prop_assert_eq!(left, now, "read: {:?}", read);
                prop_assert!(matches!(result, Err(NotReplaced::Changed)), "{:?}", result);
            }
            prop_assert_eq!(files(), at_first, "a temp file stayed behind");
        });

        let _ = std::fs::remove_file(&path);
        let read = Some(b"# mine\n".to_vec());
        std::fs::write(root.join("elsewhere"), "# mine\n").unwrap();
        std::os::unix::fs::symlink("elsewhere", &path).unwrap();
        for read in [&read, &None] {
            let result = replace_settings(root, &run_files, &edit(read));
            let kept = std::fs::read_link(&path).ok();
            assert_eq!(kept.as_deref(), Some(Path::new("elsewhere")), "{read:?}");
            assert!(matches!(result, Err(NotReplaced::Changed)), "{result:?}");
        }
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        for read in [&read, &None] {
            let result = replace_settings(root, &run_files, &edit(read));
            assert!(matches!(result, Err(NotReplaced::Changed)), "{result:?}");
            assert!(path.is_dir());
        }
        std::fs::remove_dir(&path).unwrap();
        assert_eq!(files(), at_first, "a temp file stayed behind");
    }

    /// #658: where the base needed no commit, an `init` that finds `devflow.toml` changed
    /// says that it committed nothing.
    #[test]
    fn a_changed_devflow_toml_without_a_commit_says_so() {
        let repo = project_with(b"# newer\n");
        let plan = Plan {
            base: "develop".to_string(),
            ignore: None,
            settings: Some(SettingsEdit {
                read: Some(b"# mine\n".to_vec()),
                target: b"base_branch = \"develop\"\n# mine\n".to_vec(),
            }),
            head: head_commit(repo.path()),
        };
        let text = write(repo.path(), &plan, Some("develop")).unwrap_err();
        for part in [
            "devflow.toml changed while init ran",
            "newer state was kept",
            "committed nothing",
            "Run `devflow init --base develop` again",
        ] {
            assert!(text.contains(part), "{part:?} in: {text}");
        }
        let left = std::fs::read(repo.path().join(DEVFLOW_TOML)).unwrap();
        assert_eq!(left, b"# newer\n");
    }

    const BOM: &str = "\u{feff}";

    /// A `devflow.toml` without a top-level `base_branch`: keys and comments, then tables,
    /// some of which hold that key or its text, with either line ending, with and without a
    /// BOM and a last newline.
    fn document() -> impl Strategy<Value = String> {
        let top = prop::sample::select(vec![
            "# a comment",
            "",
            "# base_branch = \"no\"",
            "capture_retention = 7",
            "external_verify_enabled = false",
            "\"base branch\" = 'no'",
            "note = \"\"\"\nbase_branch = \"no\"\n\"\"\"",
            "list = [\n  1, # one\n  2,\n]",
        ]);
        let table = prop::sample::select(vec![
            "[other]\nbase_branch = \"no\"",
            "[a.b]",
            "[[rule]]\nid = \"é\"\n[[rule]]\nbase_branch = 1",
            "# base_branch",
        ]);
        let lines = prop::collection::btree_set(top, 0..6);
        let tables = prop::collection::btree_set(table, 0..4);
        (lines, tables, any::<(bool, bool, bool)>()).prop_map(
            |(lines, tables, (bom, crlf, last_newline))| {
                let parts: Vec<_> = lines.into_iter().chain(tables).collect();
                let mut text = parts.join("\n");
                if last_newline {
                    text.push('\n');
                }
                if crlf {
                    text = text.replace('\n', "\r\n");
                }
                format!("{}{text}", if bom { BOM } else { "" })
            },
        )
    }

    /// A branch name that git and DevFlow both accept.
    fn branch_name() -> impl Strategy<Value = String> {
        let part = prop::sample::select(vec![
            "a", "trunk", "é", "日本", "\"", "'", "'''", "\"\"\"", "/", "-", ".", "{", "}", "$",
            "#", "=", "@", "\u{a0}", "true",
        ]);
        prop::collection::vec(part, 1..7)
            .prop_map(|parts| parts.concat())
            .prop_filter("no legal base name", |name| is_legal(name))
    }

    fn is_legal(name: &str) -> bool {
        // The temp directory is no repository, so git expands no `@{-1}` there.
        let out = devflow_core::test_support::git_command(&std::env::temp_dir())
            .args(["check-ref-format", "--branch", name])
            .output()
            .unwrap();
        out.status.success() && devflow_core::config::validate_base_branch(name).is_ok()
    }

    /// Whether `edit` puts `name` where the production resolver finds it, and adds one line
    /// and nothing else.
    fn reads_back(
        root: &Path,
        edit: fn(&str, &str) -> String,
        text: &str,
        name: &str,
    ) -> Result<(), TestCaseError> {
        let edited = edit(text, name);
        std::fs::write(root.join(DEVFLOW_TOML), &edited).unwrap();
        let resolved = devflow_core::config::base_branch(root);
        prop_assert_eq!(
            resolved,
            Ok(devflow_core::config::ResolvedBaseBranch {
                value: name.to_string(),
                source: devflow_core::config::BaseBranchSource::ConfigFile,
            }),
            "{:?}",
            edited
        );
        let bom = if edited.starts_with(BOM) { BOM } else { "" };
        let after = edited[bom.len()..].split_once('\n').map(|(_, rest)| rest);
        let original = after.map(|rest| format!("{bom}{rest}"));
        prop_assert_eq!(original.as_deref(), Some(text));
        Ok(())
    }

    /// D-25, T-56-33: for any `devflow.toml` without a `base_branch` that the production
    /// resolver accepts, and any legal branch name, the resolver gives that name after the
    /// edit, and without the inserted line the file is what it was, byte for byte. Control:
    /// the same property over an edit that does not quote the name finds a counterexample.
    #[test]
    fn an_inserted_base_branch_reads_back_and_comes_out_clean() {
        const NAME: &str = "init::tests::an_inserted_base_branch_reads_back_and_comes_out_clean";
        // The resolver reads `DEVFLOW_BASE_BRANCH` before the file; empty is unset.
        if !devflow_core::test_support::in_child_test(NAME) {
            let path_dir = crate::test_support::agent_free_git_only_path_dir();
            let output = crate::test_support::run_hermetic_test_in_child(
                NAME,
                path_dir.path(),
                &[("DEVFLOW_BASE_BRANCH", std::ffi::OsStr::new(""))],
            );
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let edit: fn(&str, &str) -> String = |text, name| {
            let edited = settings_with_base(text.as_bytes(), name);
            let edited = edited.expect("a file init edits").expect("an edit");
            String::from_utf8(edited).unwrap()
        };
        let unquoted: fn(&str, &str) -> String =
            |text, name| format!("base_branch = {name}\n{text}");
        let check = |edit| {
            let mut runner = TestRunner::new(Config {
                cases: 64,
                failure_persistence: None,
                ..Config::default()
            });
            runner.run(&(document(), branch_name()), |(text, name)| {
                reads_back(root, edit, &text, &name)
            })
        };

        for name in ["a'b", "a\"b", "a'b\"c", "'''\"\"\"", "日本/é", "\u{a0}x"] {
            assert!(is_legal(name), "{name}");
            for text in ["", BOM, "[t]\r\n"] {
                let result = reads_back(root, edit, text, name);
                assert!(result.is_ok(), "{name:?} in {text:?}: {result:?}");
            }
        }
        check(edit).unwrap();
        let control = check(unquoted);
        assert!(
            matches!(control, Err(TestError::Fail(..))),
            "the control found no counterexample: {control:?}"
        );
    }

    /// Finding 17 of #658: a branch name is legal with Unicode white space at either end, and
    /// each reader of the checked-out branch gives it back as git has it. One that cut it off
    /// would name a branch that is not there, or count a base that is checked out as free.
    #[test]
    fn a_branch_name_is_read_back_as_git_has_it() {
        const SPACES: [char; 11] = [
            '\u{85}', '\u{a0}', '\u{1680}', '\u{2000}', '\u{2003}', '\u{200a}', '\u{2028}',
            '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}',
        ];
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let commit = head_commit(root).unwrap();
        let git = |args: &[&str]| setup::git_read(root, args).is_ok();
        let spaces = || proptest::collection::vec(proptest::sample::select(&SPACES[..]), 0..3);
        let spaces = || spaces().prop_map(String::from_iter);
        let name = (spaces(), "[a-z]{1,4}", spaces());
        let name = name.prop_map(|(before, name, after)| format!("{before}{name}{after}"));
        let config = proptest::test_runner::Config {
            failure_persistence: None,
            ..proptest::test_runner::Config::with_cases(64)
        };
        proptest!(config, |(name in name)| {
            let full = format!("refs/heads/{name}");
            prop_assume!(git(&["check-ref-format", &full]));
            prop_assert!(git(&["update-ref", &full, &commit]));
            prop_assert!(git(&["symbolic-ref", "HEAD", &full]));
            let read = (
                checked_out(root),
                crate::run_ownership::current_checkout(root),
                crate::preflight::base_is_checked_out_anywhere(root, &name),
            );
            prop_assert_eq!(read, (Some(full), Some(name), true));
        });
    }
}
