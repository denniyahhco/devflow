//! `devflow init` (#261): set a GSD project up for DevFlow. It picks the base branch,
//! commits the ignore rules a run needs on it, and names it in `devflow.toml`.
//!
//! Gather, decide, write: [`decide`] reads the project and holds every check, so a refusal
//! has changed nothing, and [`write`] makes the changes. It judges a project with the
//! checks of [`crate::setup`], as `doctor` and `start` do, so after an `init` that
//! succeeded they find nothing wrong.

use crate::CliError;
use crate::setup::{self, CommittedIgnoreFile, DEVFLOW_TOML, ROOT_IGNORE};
use devflow_core::git::{GitFlow, Revision, git_command};
use devflow_core::workflow::{devflow_dir, ensure_devflow_dir};
use std::ffi::OsStr;
use std::io::Write as _;
use std::path::Path;

/// The subject of the one commit `init` makes.
const COMMIT_SUBJECT: &str = "chore: ignore DevFlow and GSD run files";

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
            "init refused: {}; nothing was changed. {}",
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
    /// The new `devflow.toml`. `None` when it names the base already.
    settings: Option<Vec<u8>>,
    /// The commit `HEAD` is on, which tells afterwards whether git made one.
    head: Option<String>,
}

/// `devflow init [--base <branch>] [PROJECT]`. `project` is the path as given, because
/// `project_root` would turn a linked worktree or a directory below the project into the
/// main checkout, and `init` commits where it runs.
pub(crate) fn init(project: &Path, base: Option<&str>) -> Result<(), CliError> {
    let root = project
        .canonicalize()
        .map_err(|err| CliError::Message(format!("project path {}: {err}", project.display())))?;
    let env = std::env::var_os("DEVFLOW_BASE_BRANCH");
    let plan = decide(&root, base, env.as_deref())
        .map_err(|refusal| CliError::Message(refusal.to_string()))?;
    write(&root, &plan, base).map_err(CliError::Message)
}

/// Every check of `init`, in order, and what they leave to write. It changes nothing.
/// `env` is `DEVFLOW_BASE_BRANCH`.
fn decide(root: &Path, flag: Option<&str>, _env: Option<&OsStr>) -> Result<Plan, Refusal> {
    // Read before the base is chosen, with `--base` too: `start` refuses a broken file
    // whatever branch it would name.
    let settings = setup::read_settings(root).map_err(|why| {
        let way_on = format!(
            "To fix it, {}, then run `devflow init` again.",
            setup::CORRECT_SETTINGS
        );
        Refusal::new(format!("devflow.toml {why}"), way_on)
    })?;
    let set = settings
        .as_ref()
        .and_then(|(_, parsed)| parsed.base_branch.as_deref());
    let base = choose_base(root, flag, set)?;
    ensure_planning_config(root, &base)?;
    let settings = decide_settings(root, settings.as_ref().map(|(text, _)| &**text), set, &base)?;
    Ok(Plan {
        ignore: decide_ignore_file(root, &base)?,
        settings,
        head: head_commit(root),
        base,
    })
}

/// The new `devflow.toml` for `text`, the one that is there, which sets `set` (D-04).
/// `None` when that is `base` already.
fn decide_settings(
    root: &Path,
    text: Option<&str>,
    set: Option<&str>,
    base: &str,
) -> Result<Option<Vec<u8>>, Refusal> {
    let edited = settings_with_base(text.unwrap_or_default().as_bytes(), base);
    let edited = edited.map_err(|why| {
        let way_on = match set {
            Some(set) => another_value_way_on(root, set, base),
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
            format!(
                "Add `{line}` at the top of the file it points to, then run `devflow init` again."
            ),
        ));
    }
    let at = Revision::local_branch(base);
    if setup::tracks_settings(root, &at).map_err(Refusal::unanswered)? {
        return Err(Refusal::new(
            "git tracks devflow.toml, and init would leave its edit of it uncommitted",
            format!(
                "Add `{line}` at the top of devflow.toml and commit it, then run `devflow init` \
                 again."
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
fn another_value_way_on(root: &Path, set: &str, base: &str) -> String {
    if let Some(command) = setup::branch_from_origin(root, set) {
        return format!(
            "To keep `{set}`, run `{command}`, then `devflow init`. Or change that line to `{base}`."
        );
    }
    unusable(root, set).unwrap_or_else(|| {
        format!(
            "Change that line to `{base}`, or run `devflow init` without `--base` to keep `{set}`."
        )
    })
}

/// The branch phases start from (D-02): `flag`, else `set`, which is what `devflow.toml`
/// names, when it can be a base, else `develop` when it has the planning files, else the
/// only branch that has them. The checked-out branch gets no preference, because every
/// topic branch has those files too. More than one is a question for the operator, and so
/// is a lone one while `develop` waits at origin.
fn choose_base(root: &Path, flag: Option<&str>, set: Option<&str>) -> Result<String, Refusal> {
    use devflow_core::config::{DEVELOP, MAIN, validate_base_branch};
    let is_branch = |name: &str| setup::ref_exists(root, &Revision::local_branch(name));
    if let Some(name) = flag {
        validate_base_branch(name).map_err(|why| Refusal::new(format!("--base: {why}"), ""))?;
        if !is_branch(name) {
            let way_on = match setup::branch_from_origin(root, name) {
                Some(command) => format!("Run `{command}`, then `devflow init --base {name}`."),
                None => "Name a local branch that holds the planning files.".to_string(),
            };
            let why = format!("`{name}` (from --base) is not a local branch");
            return Err(Refusal::new(why, way_on));
        }
        return Ok(name.to_string());
    }
    if let Some(name) = set
        && validate_base_branch(name).is_ok()
        && is_branch(name)
    {
        return Ok(name.to_string());
    }
    if tracks_planning_config(root, DEVELOP) {
        return Ok(DEVELOP.to_string());
    }

    let mut candidates = candidates(root)?;
    let develop_from_origin = setup::branch_from_origin(root, DEVELOP);
    if candidates.len() == 1 && develop_from_origin.is_none() {
        return Ok(candidates.remove(0));
    }
    // No base. A branch that waits at origin comes before anything else `init` could say:
    // a new `develop` could diverge from that one (D-11).
    let from_origin = set
        .and_then(|name| Some((name, setup::branch_from_origin(root, name)?)))
        .or(develop_from_origin.map(|command| (DEVELOP, command)));
    let config = setup::CONFIG_PATH;
    let mut refusal = if !candidates.is_empty() {
        let names: Vec<_> = candidates.iter().map(|name| format!("`{name}`")).collect();
        let why = format!(
            "which branch phases start from is not clear: `{config}` is on {}",
            names.join(", ")
        );
        let by_name = "ame that branch with `devflow init --base <branch>`.";
        match from_origin {
            Some((name, command)) => Refusal::new(
                format!("{why}, and `{name}` is only at origin in this clone"),
                format!("Run `{command}`, then `devflow init`. Or n{by_name}"),
            ),
            None => Refusal::new(why, format!("N{by_name}")),
        }
    } else if let Some((name, command)) = from_origin {
        Refusal::new(
            format!("`{name}`, the branch phases start from, is only at origin in this clone"),
            format!("Run `{command}`, then `devflow init`."),
        )
    } else if !tracks_planning_config(root, MAIN) {
        Refusal::new(
            format!("no local branch that phases can start from holds GSD's `{config}`"),
            "Set the project up with GSD's `/gsd-new-project` and commit its `.planning/`, then \
             run `devflow init`.",
        )
    } else if is_branch(DEVELOP) {
        Refusal::new(
            format!("`{DEVELOP}` has no `{config}`, only `{MAIN}` has it"),
            format!(
                "Bring the planning files to `{DEVELOP}`, for example with `git switch {DEVELOP}` \
                 and `git merge {MAIN}`, then run `devflow init`."
            ),
        )
    } else {
        Refusal::new(
            format!(
                "only `{MAIN}` holds the planning files, and DevFlow needs an integration branch \
                 other than `{MAIN}`, the production branch"
            ),
            format!(
                "Making one changes this repository's branching model. To do it, run \
                 `git switch -c {DEVELOP} {MAIN}`, then `devflow init`."
            ),
        )
    };
    // A `develop` that is not here yet is the branch the text above is about.
    if let Some(note) = set
        .filter(|name| *name != DEVELOP)
        .and_then(|name| unusable(root, name))
    {
        refusal.way_on = format!("{} {note}", refusal.way_on);
    }
    Err(refusal)
}

/// Why the `name` that `devflow.toml` sets cannot be the base, and `doctor`'s repair. `None`
/// when it can, or when it only has to be made from origin.
fn unusable(root: &Path, name: &str) -> Option<String> {
    let why = match devflow_core::config::validate_base_branch(name) {
        Err(why) => why,
        Ok(()) if setup::ref_exists(root, &Revision::local_branch(name)) => return None,
        Ok(()) if setup::branch_from_origin(root, name).is_some() => return None,
        Ok(()) => format!("`{name}` is not a local branch"),
    };
    let repair = setup::another_base_repair(crate::preflight::StartBaseSource::File);
    Some(format!(
        "The `base_branch` in devflow.toml has to change: {why}. To do that, {repair}."
    ))
}

/// The local branches with a planning config that could be the base: not `main` and no
/// phase branch.
fn candidates(root: &Path) -> Result<Vec<String>, Refusal> {
    let refs = setup::git_read(root, &["for-each-ref", "--format=%(refname)", "refs/heads"]);
    let refs = refs.map_err(Refusal::unanswered)?;
    let phase_branches = format!("{}phase-", devflow_core::config::FEATURE_PREFIX);
    Ok(String::from_utf8_lossy(&refs)
        .lines()
        .filter_map(|full| full.strip_prefix("refs/heads/"))
        .filter(|name| *name != devflow_core::config::MAIN && !name.starts_with(&phase_branches))
        .filter(|name| tracks_planning_config(root, name))
        .map(str::to_string)
        .collect())
}

/// D-09: refuse a base whose planning config `start` and `doctor` would not accept.
fn ensure_planning_config(root: &Path, base: &str) -> Result<(), Refusal> {
    let config = setup::base_config(root, &Revision::local_branch(base));
    match setup::config_fault(&config.map_err(Refusal::unanswered)?) {
        None => Ok(()),
        Some(fault) => Err(Refusal::new(
            format!("`{base}` {fault}"),
            format!(
                "To fix it, {}, then run `devflow init` again.",
                setup::config_repair(base)
            ),
        )),
    }
}

/// Whether the tip of the local branch `name` has a planning config, of whatever content.
fn tracks_planning_config(root: &Path, name: &str) -> bool {
    let config = format!("{}:{}", Revision::local_branch(name), setup::CONFIG_PATH);
    git_command(root)
        .args(["cat-file", "-e", &config])
        .output()
        .is_ok_and(|out| out.status.success())
}

/// The root `.gitignore` that gives `base` every line it lacks (D-05), or `None` when it
/// lacks none. Refuses when that file would not do it, and when writing it would lose an
/// edit nobody committed.
fn decide_ignore_file(root: &Path, base: &str) -> Result<Option<Vec<u8>>, Refusal> {
    let at = Revision::local_branch(base);
    let files = setup::committed_ignore_files(root, &at).map_err(Refusal::unanswered)?;
    let committed = files.iter().find(|file| file.path == ROOT_IGNORE);
    let bytes = match committed {
        None => &[][..],
        Some(CommittedIgnoreFile {
            bytes: Some(bytes), ..
        }) => bytes,
        // Git reads no rules through a link, and the write would follow it.
        Some(_) => {
            return Err(Refusal::new(
                format!("`{ROOT_IGNORE}` on `{base}` is not a regular file"),
                format!("Commit a regular `{ROOT_IGNORE}` there, then run `devflow init` again."),
            ));
        }
    };
    let missing = setup::missing_ignore_lines(root, &at, None).map_err(Refusal::unanswered)?;
    if missing.is_empty() {
        return Ok(None);
    }
    let target = gitignore_target(bytes, &missing);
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
            format!("Remove that rule from `{nested}`, commit it, then run `devflow init` again."),
        ));
    }
    ensure_as_committed(root, base, committed)?;
    Ok(Some(target))
}

/// Refuse unless `.gitignore` is, in the index and on disk, what `base` has committed. The
/// file is replaced as a whole, so any other content would be lost (T-56-51).
fn ensure_as_committed(
    root: &Path,
    base: &str,
    committed: Option<&CommittedIgnoreFile>,
) -> Result<(), Refusal> {
    let read = |args: &[&str]| {
        setup::git_read(root, args)
            .map(|out| String::from_utf8_lossy(&out).into_owned())
            .map_err(Refusal::unanswered)
    };
    // `H <mode> <blob> <stage>`. The tag counts: git hides an edit to a file tagged `S`
    // (skip-worktree) or with a lower-case letter (assume-unchanged).
    let entry = read(&["ls-files", "-v", "--stage", "-z", "--", ROOT_IGNORE])?;
    let as_committed = match committed {
        Some(CommittedIgnoreFile { mode, blob, .. }) => {
            entry == format!("H {mode} {blob} 0\t{ROOT_IGNORE}\0")
                && read(&["diff", "--raw", "--", ROOT_IGNORE])?.is_empty()
        }
        None => {
            let on_disk = std::fs::symlink_metadata(root.join(ROOT_IGNORE));
            entry.is_empty() && on_disk.is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
        }
    };
    if as_committed {
        return Ok(());
    }
    Err(Refusal::new(
        format!("`{ROOT_IGNORE}` is not as `{base}` has it"),
        format!("Commit the change on `{base}` or undo it, then run `devflow init` again."),
    ))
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

/// `<branch> as <short id>` of the commit `HEAD` is on now, which is where git put `init`'s.
fn commit_name(root: &Path) -> String {
    let read = |args: &[&str]| {
        let out = setup::git_read(root, args).ok()?;
        Some(String::from_utf8_lossy(&out).trim().to_string())
    };
    let branch = read(&["symbolic-ref", "--quiet", "HEAD"]);
    let branch = branch
        .as_deref()
        .and_then(|full| full.strip_prefix("refs/heads/"));
    let id = read(&["rev-parse", "--short", "HEAD"]);
    format!(
        "{} as {}",
        branch.unwrap_or("a detached HEAD"),
        id.as_deref().unwrap_or("HEAD")
    )
}

/// Carry `plan` out (D-08): `.gitignore` first and `devflow.toml` last, because that file is
/// what says the project is set up. The error says how far `init` got; only a [`Refusal`]
/// says that nothing was changed.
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
                     not written."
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

    if let Some(settings) = &plan.settings {
        replace_settings(root, &run_files, settings).map_err(|err| {
            let why = format!("devflow.toml could not be replaced ({err})");
            match committed {
                Some(_) => stopped_after_commit(root, &why, flag),
                None => format!(
                    "init stopped: {why}, so devflow.toml was not written. Nothing was committed."
                ),
            }
        })?;
    }

    if let Some(name) = committed {
        println!("committed .gitignore on {name}");
    }
    println!(
        "devflow.toml names `{}`, the branch phases start from; `devflow doctor` checks the setup",
        plan.base
    );
    if let Some(notice) = push_notice(root, &plan.base) {
        println!("{notice}");
    }
    Ok(())
}

/// D-03: the command that pushes `base`, and why it matters, when origin lacks a commit of it
/// or the branch. `init` pushes nothing itself. `None` without an `origin`, where there is
/// nothing to push to and nothing to diverge from.
fn push_notice(root: &Path, base: &str) -> Option<String> {
    let remotes = setup::git_read(root, &["remote"]).ok()?;
    let has_origin = String::from_utf8_lossy(&remotes)
        .lines()
        .any(|name| name == "origin");
    // A count git could not give is no reason to say nothing.
    let level = setup::commits_ahead_of_origin(root, base) == Ok(Some(0));
    (has_origin && !level).then(|| {
        format!(
            "push `{base}` now: `git push -u origin {base}`. Once `origin/{base}` has a commit \
             that `{base}` lacks, `devflow start` refuses the two as diverged. If `{base}` is \
             protected, take the commit there with a pull request."
        )
    })
}

/// The text of an `init` that stopped after its commit: the commit stays, so it is named.
fn stopped_after_commit(root: &Path, why: &str, flag: Option<&str>) -> String {
    let again = match flag {
        Some(base) => format!("devflow init --base {base}"),
        None => "devflow init".to_string(),
    };
    format!(
        "init committed .gitignore on {}, then stopped: {why}. devflow.toml was not written. Once \
         that is fixed, run `{again}` again.",
        commit_name(root)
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

/// Replace `devflow.toml` with `bytes` in one step (T-56-34), through a temp file in
/// `run_files`, where the ignore rules cover it if this process dies. The new file has the
/// mode of the one it replaces.
fn replace_settings(root: &Path, run_files: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temp = run_files.join(format!(".{DEVFLOW_TOML}.{}.tmp", std::process::id()));
    let path = root.join(DEVFLOW_TOML);
    let written = std::fs::File::create(&temp).and_then(|mut file| {
        if let Ok(replaced) = std::fs::metadata(&path) {
            file.set_permissions(replaced.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()
    });
    let replaced = written.and_then(|()| std::fs::rename(&temp, &path));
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

    /// D-02: `--base`, then the `base_branch` that is set, then `develop`, then the only
    /// branch with the planning files. The checked-out branch gets no preference, a phase
    /// branch and `main` are never offered, and a `develop` that waits at origin is asked
    /// about before a lone branch is taken for it.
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

        // Nothing has the files.
        assert!(refusal(None, None).contains("/gsd-new-project"));
        assert_eq!(choose(Some("bare"), None), chosen("bare"));
        assert_eq!(choose(None, Some("bare")), chosen("bare"));

        // `develop` has none, and one other branch does. It is checked out.
        git(root, &["switch", "-q", "-c", "topic"]);
        commit_config(root);
        for never in ["feature/phase-03", "feature/phase-12.1"] {
            git(root, &["branch", never]);
        }
        git(root, &["branch", "-f", "main"]);
        assert_eq!(choose(None, None), chosen("topic"));
        assert_eq!(choose(None, Some("bare")), chosen("bare"));
        assert_eq!(choose(Some("develop"), Some("bare")), chosen("develop"));

        // A second one makes it a question.
        git(root, &["branch", "other"]);
        let text = refusal(None, None);
        assert!(
            text.contains("`other`, `topic`") && !text.contains("phase-"),
            "{text}"
        );
        assert!(!text.contains("`main`"), "{text}");
        assert_eq!(choose(None, Some("other")), chosen("other"));
        assert_eq!(choose(Some("topic"), None), chosen("topic"));

        // No `develop` anywhere, then one at origin only.
        git(root, &["branch", "-q", "-D", "other", "develop"]);
        assert_eq!(choose(None, None), chosen("topic"));
        git(root, &["update-ref", "refs/remotes/origin/develop", "main"]);
        let text = refusal(None, None);
        for part in ["`topic`", "`git branch develop origin/develop`", "--base"] {
            assert!(text.contains(part), "no {part}: {text}");
        }
        assert_eq!(choose(Some("topic"), None), chosen("topic"));
        assert_eq!(choose(None, Some("topic")), chosen("topic"));
        assert!(refusal(None, Some("gone")).contains("`gone`"));

        // `develop` has them too, while `topic` is still the checked-out branch.
        git(root, &["branch", "develop", "main"]);
        assert_eq!(choose(None, None), chosen("develop"));
        assert_eq!(choose(None, Some("topic")), chosen("topic"));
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
        git(root, &["update-ref", "refs/remotes/origin/away", "main"]);
        let text = refusal(Some("away"), None);
        assert!(text.contains("`git branch away origin/away`"), "{text}");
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
        assert_eq!(plan.settings, Some([&line[..], elsewhere].concat()));
        let repo = project_with(line);
        assert_eq!(decide(repo.path(), None, None).expect("set").settings, None);
        // Nothing to write is no reason to refuse a tracked file.
        git(repo.path(), &["add", "-f", DEVFLOW_TOML]);
        assert_eq!(
            decide(repo.path(), None, None).expect("tracked").settings,
            None
        );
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

    /// D-07, T-56-37: whether a run is live is asked before a write, and no answer is not
    /// a no.
    #[test]
    fn an_unreadable_liveness_is_a_refusal() {
        use crate::service::{ManagerUnavailableKind, double};
        let repo = project_with(b"");
        let run_files = devflow_dir(repo.path());
        ensure_devflow_dir(&run_files).unwrap();
        // The lock file of a phase whose runner is gone: the user manager is asked too.
        std::fs::write(run_files.join(".runner-03"), "").unwrap();
        decide(repo.path(), None, None).expect("control: no run is live");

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
}
