//! Whether a project is set up for DevFlow (#261): the checks `start` refuses on, and
//! that `doctor` and `init` report on, so the three never judge one project differently.
//!
//! Each check reads a revision and not the checkout, because a run forks from the base
//! branch's commit whatever the primary checkout holds. A check git could not answer is
//! an `Err`, never a "no", and no text here holds an absolute path.

use crate::commands::{GSD_IGNORE_LINES, GSD_TRACKED_PATHS, Severity};
use crate::preflight::{
    BaseHolder, base_checkout, join_in_a_worktree, shell_word, switches_by_name,
};
use devflow_core::git::{Revision, git_command};
use std::collections::BTreeSet;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Where GSD keeps a project's planning config, from the repository's root.
pub(crate) const CONFIG_PATH: &str = ".planning/config.json";

/// The checkout's DevFlow settings, in the project root.
pub(crate) const DEVFLOW_TOML: &str = "devflow.toml";

/// The ignore rules a set-up base has in its committed tree (D-05), as (a path the rule
/// must ignore, the `.gitignore` line that does it): [`GSD_IGNORE_LINES`], then the phase
/// worktrees, DevFlow's run files and the checkout's own `devflow.toml` (D-06).
pub(crate) const SETUP_IGNORE_LINES: [(&str, &str); GSD_IGNORE_LINES.len() + 3] = {
    let mut lines = [("", ""); GSD_IGNORE_LINES.len() + 3];
    let mut at = 0;
    while at < GSD_IGNORE_LINES.len() {
        lines[at] = GSD_IGNORE_LINES[at];
        at += 1;
    }
    // The directories themselves: git says yes to one exactly when it or all in it is ignored,
    // and a rule for a file of some name in it is no such rule (#659).
    lines[at] = (".worktrees/", ".worktrees/");
    lines[at + 1] = (".devflow/", ".devflow/");
    lines[at + 2] = (DEVFLOW_TOML, DEVFLOW_TOML);
    lines
};

/// One line of `doctor`'s setup section (D-09). No field holds an absolute path
/// (T-18-01, T-56-30).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SetupFinding {
    /// Which of the setup checks this is.
    pub(crate) check: &'static str,
    /// The branch or checkout the check read.
    pub(crate) read_from: String,
    /// `Ok`, or how bad the finding is; `Info` is a check that could not run.
    pub(crate) severity: Severity,
    /// What was found.
    pub(crate) detail: String,
    /// What to do about it. `None` when nothing is wrong, or when git could not answer.
    pub(crate) repair: Option<String>,
}

/// What a revision holds at `.planning/config.json` (D-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BaseConfig {
    /// A JSON object, the only usable config.
    Object,
    /// No such file.
    Missing,
    /// Text that is not JSON, with the parser's reason.
    Unparsable(String),
    /// JSON, but not an object.
    NotAnObject,
}

/// Whether `project_root` is inside a git work tree (D-11). Whatever a git that ran
/// answers but `true` is a no, its failure outside a repository included; an `Err` is only
/// a git that could not run.
pub(crate) fn is_work_tree(project_root: &Path) -> Result<bool, String> {
    git_command(project_root)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()
        .map(|out| out.status.success() && out.stdout.trim_ascii() == b"true")
        .map_err(|err| format!("git could not be run: {err}"))
}

/// The planning config at `at`, in the repository at `project_root`. Read from the
/// repository's root, where a phase worktree has it, whatever directory below it
/// `project_root` is.
///
/// Its own test and not the runner's: `gsd_config::auto_chain_active` accepts any JSON
/// value, `[]` included (D-10).
pub(crate) fn base_config(project_root: &Path, at: &Revision) -> Result<BaseConfig, String> {
    let entry = ["ls-tree", "--full-tree", at.as_str(), "--", CONFIG_PATH];
    if git_read(project_root, &entry)?.is_empty() {
        return Ok(BaseConfig::Missing);
    }
    git_read(project_root, &["show", &format!("{at}:{CONFIG_PATH}")])
        .map(|bytes| classify_config(&bytes))
}

/// [`base_config`] over the file's bytes.
fn classify_config(bytes: &[u8]) -> BaseConfig {
    match serde_json::from_slice::<serde_json::Value>(bytes) {
        Ok(value) if value.is_object() => BaseConfig::Object,
        Ok(_) => BaseConfig::NotAnObject,
        Err(err) => BaseConfig::Unparsable(err.to_string()),
    }
}

/// What is wrong with a branch whose planning config is `config`, to follow the branch's
/// name. `None` when it is usable.
pub(crate) fn config_fault(config: &BaseConfig) -> Option<String> {
    Some(match config {
        BaseConfig::Object => return None,
        BaseConfig::Missing => format!("has no `{CONFIG_PATH}`"),
        BaseConfig::Unparsable(why) => {
            format!("has a `{CONFIG_PATH}` that does not parse as JSON ({why})")
        }
        BaseConfig::NotAnObject => format!("has a `{CONFIG_PATH}` that is not a JSON object"),
    })
}

/// What `start` tells the operator about `config` on `base`, whose name came from `source`.
/// `None` when it is usable.
pub(crate) fn base_config_problem(base: &str, source: &str, config: &BaseConfig) -> Option<String> {
    let what = config_fault(config)?;
    Some(format!(
        "base branch `{base}` (from {source}) {what}, and an unattended run needs GSD's config \
         there. Commit it on `{base}`, or run `devflow init` with `--base <branch>` to set \
         DevFlow up on the branch that has it."
    ))
}

/// The output of a read-only `git <args>` at `project_root`, or git's error.
pub(crate) fn git_read(project_root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    // An option before the verb is not it. The only one given here, `--literal-pathspecs`, takes
    // no value; one that does would have to be skipped with its value.
    let verb = args.iter().find(|arg| !arg.starts_with('-'));
    let verb = verb.copied().unwrap_or_default();
    let out = git_command(project_root)
        .args(args)
        .output()
        .map_err(|err| format!("git {verb}: {err}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    Err(git_failure(verb, &out))
}

/// What a `git <verb>` that failed said, without the absolute paths in it (T-56-30).
fn git_failure(verb: &str, out: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stderr = without_absolute_paths(stderr.trim());
    format!("git {verb}: {stderr} ({})", out.status)
}

/// `text` with `<path>` for each absolute path. One in quotes ends at the closing quote,
/// any other at the next space.
fn without_absolute_paths(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut before = ' ';
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let quoted = matches!(before, '\'' | '"' | '`');
        if c != '/' || !(quoted || before.is_whitespace() || "=:(,<".contains(before)) {
            shown.push(c);
            before = c;
            continue;
        }
        shown.push_str("<path>");
        let ends = |c: &char| {
            if quoted {
                *c == before
            } else {
                c.is_whitespace()
            }
        };
        if let Some(end) = chars.find(ends) {
            shown.push(end);
            before = end;
        }
    }
    shown
}

/// A `.gitignore` in a revision's tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommittedIgnoreFile {
    /// From the repository's root.
    pub(crate) path: String,
    /// The mode as git prints it, `100644` for a plain file.
    pub(crate) mode: String,
    /// The blob's id.
    pub(crate) blob: String,
    /// The rules. `None` unless this is a regular file, because git reads no rules through
    /// a symbolic link.
    pub(crate) bytes: Option<Vec<u8>>,
}

/// The repository's root `.gitignore`, as [`CommittedIgnoreFile::path`] spells it.
pub(crate) const ROOT_IGNORE: &str = ".gitignore";

/// The `.gitignore` files at `at` that can decide one of [`SETUP_IGNORE_LINES`]: the root
/// one, one in each directory above a probe and one in a probe that is a directory. Git
/// consults no other for these paths.
pub(crate) fn committed_ignore_files(
    root: &Path,
    at: &Revision,
) -> Result<Vec<CommittedIgnoreFile>, String> {
    ignore_files_above(root, at, SETUP_IGNORE_LINES.iter().map(|(probe, _)| *probe))
}

/// The `.gitignore` files at `at` that can decide one of `paths`: the root one, one in each
/// directory above a path and, for a path that ends in a slash, the one in that directory.
fn ignore_files_above<'a>(
    root: &Path,
    at: &Revision,
    paths: impl Iterator<Item = &'a str>,
) -> Result<Vec<CommittedIgnoreFile>, String> {
    // So many names fit on a command line, however long they are.
    const AT_ONCE: usize = 256;
    let mut wanted = BTreeSet::from([ROOT_IGNORE.to_string()]);
    for path in paths {
        let ends = path.match_indices('/').map(|(end, _)| end);
        wanted.extend(ends.map(|end| format!("{}/{ROOT_IGNORE}", &path[..end])));
    }
    let wanted: Vec<_> = wanted.iter().map(String::as_str).collect();
    let mut entries = Vec::new();
    for names in wanted.chunks(AT_ONCE) {
        // Without the option git reads a name that starts with `:` as a pattern.
        let mut args = vec!["--literal-pathspecs", "ls-tree", "-z", "--full-tree"];
        args.extend([at.as_str(), "--"]);
        args.extend(names);
        entries.extend(nul_separated(&git_read(root, &args)?));
    }
    let mut files = Vec::new();
    for entry in entries {
        // `<mode> SP <type> SP <id> TAB <path>`
        let parsed = entry.split_once('\t').and_then(|(meta, path)| {
            let mut fields = meta.split(' ');
            Some((fields.next()?, fields.next()?, fields.next()?, path))
        });
        let Some((mode, kind, blob, path)) = parsed else {
            return Err(format!("git ls-tree: unexpected entry {entry:?}"));
        };
        let bytes = if kind == "blob" && mode.starts_with("100") {
            Some(git_read(root, &["cat-file", "blob", blob])?)
        } else {
            None
        };
        files.push(CommittedIgnoreFile {
            path: path.to_string(),
            mode: mode.to_string(),
            blob: blob.to_string(),
            bytes,
        });
    }
    Ok(files)
}

/// The entries of git's `-z` output.
fn nul_separated(output: &[u8]) -> Vec<String> {
    output
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
        .map(|entry| String::from_utf8_lossy(entry).into_owned())
        .collect()
}

/// The [`SETUP_IGNORE_LINES`] whose path nothing in `at`'s committed tree ignores (D-05).
/// Git judges the rules, so a line spelled another way counts, and one a later or nested
/// `!` rule takes back does not. Rules in the working tree, in `.git/info/exclude` or in a
/// global ignore file do not count, because a phase worktree on another machine or branch
/// has only what the base tracks. A `devflow.toml` the base tracks needs no line (D-06).
///
/// With `proposed_root` those bytes stand in for the root `.gitignore` at `at`, and the
/// nested files stay as committed: `init` asks this before it writes.
pub(crate) fn missing_ignore_lines(
    root: &Path,
    at: &Revision,
    proposed_root: Option<&[u8]>,
) -> Result<Vec<&'static str>, String> {
    let files = rules(committed_ignore_files(root, at)?, proposed_root);
    let settings_tracked = has_settings(root, at)?;
    let lines: Vec<_> = SETUP_IGNORE_LINES
        .into_iter()
        .filter(|(probe, _)| !(settings_tracked && *probe == DEVFLOW_TOML))
        .collect();
    missing_in_scratch(&std::env::temp_dir(), &files, &lines)
}

/// The rules in `committed`, by the path of their file, with `proposed_root` in place of
/// those of the root file.
fn rules(
    committed: Vec<CommittedIgnoreFile>,
    proposed_root: Option<&[u8]>,
) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = committed
        .into_iter()
        .filter(|file| proposed_root.is_none() || file.path != ROOT_IGNORE)
        .filter_map(|file| Some((file.path, file.bytes?)))
        .collect();
    if let Some(bytes) = proposed_root {
        files.push((ROOT_IGNORE.to_string(), bytes.to_vec()));
    }
    files
}

/// Those of `paths`, each from the repository's root, that the rules of `at` ignore, with
/// `proposed_root` as in [`missing_ignore_lines`]. Git judges them, at whatever depth they are:
/// a rule such as `/.devflow/` holds at the root alone (#658).
pub(crate) fn ignored_paths(
    root: &Path,
    at: &Revision,
    proposed_root: Option<&[u8]>,
    paths: &BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    if paths.is_empty() {
        return Ok(BTreeSet::new());
    }
    let committed = ignore_files_above(root, at, paths.iter().map(String::as_str))?;
    let scratch = scratch_repository(&std::env::temp_dir(), &rules(committed, proposed_root))?;
    // From a file, so that git waits for no reader. With `./` git reads no name that starts
    // with `:` as a pattern.
    let list = scratch.0.join(".git/devflow-paths");
    let asked: String = paths.iter().map(|path| format!("./{path}\0")).collect();
    std::fs::write(&list, asked).map_err(unwritten)?;
    let out = git_command(&scratch.0)
        .args(["-c", "core.excludesFile=/dev/null", "check-ignore"])
        .args(["--no-index", "-z", "--stdin"])
        .stdin(std::fs::File::open(&list).map_err(unwritten)?)
        .output()
        .map_err(|err| format!("git check-ignore: {err}"))?;
    match out.status.code() {
        // 1 is that it ignores none.
        Some(0 | 1) => Ok(nul_separated(&out.stdout)
            .iter()
            .filter_map(|path| path.strip_prefix("./"))
            .map(str::to_string)
            .collect()),
        _ => Err(git_failure("check-ignore", &out)),
    }
}

/// Whether `at` has a `devflow.toml`.
fn has_settings(root: &Path, at: &Revision) -> Result<bool, String> {
    let entry = ["ls-tree", "--full-tree", at.as_str(), "--", DEVFLOW_TOML];
    git_read(root, &entry).map(|entry| !entry.is_empty())
}

/// Whether git tracks `devflow.toml`, in the index of this checkout or at `at`.
pub(crate) fn tracks_settings(root: &Path, at: &Revision) -> Result<bool, String> {
    let in_index = !git_read(root, &["ls-files", "--", DEVFLOW_TOML])?.is_empty();
    Ok(in_index || has_settings(root, at)?)
}

/// Whether `checkout` has something at `devflow.toml` that git does not track there. An index
/// git cannot read counts as one that lacks it, because the answer decides on a warning.
pub(crate) fn has_untracked_settings(checkout: &Path) -> bool {
    std::fs::symlink_metadata(checkout.join(DEVFLOW_TOML)).is_ok()
        && git_read(checkout, &["ls-files", "--", DEVFLOW_TOML])
            .map_or(true, |entry| entry.is_empty())
}

/// What goes before a printed git command that brings the commits of `incoming` into
/// `checkout`, which the text calls `place`: to move `devflow.toml` out of it, when git does
/// not track that file there and one of the commits has its own (#659). Git replaces an ignored
/// file without a word, and a merge of diverged branches does so whatever flag it is given.
/// "Out of" the checkout, because a copy left in it is an untracked file `init` refuses over.
pub(crate) fn settings_aside(
    checkout: &Path,
    place: &str,
    incoming: &[Revision],
) -> Option<String> {
    if !has_untracked_settings(checkout) {
        return None;
    }
    let has_one = |at: &&Revision| has_settings(checkout, at).unwrap_or(false);
    let theirs = incoming.iter().find(has_one)?;
    let base = lost_base(checkout, incoming.iter().filter(has_one)).map(|base| {
        format!(
            "; yours names the base `{base}`, so give `devflow start` and `devflow init` \
             `--base {}` until the `{DEVFLOW_TOML}` there names it",
            shell_word(&base)
        )
    });
    Some(format!(
        "move `{DEVFLOW_TOML}` out of {place} (git does not track it there, `{theirs}` has its \
         own, and git can replace yours without asking; what you still want of its settings you \
         can take over afterwards{})",
        base.unwrap_or_default()
    ))
}

/// The base that the `devflow.toml` in `checkout` names, when the one of any of `incoming` in
/// its place would make it another, or cannot be read. `start` then takes that other base, the
/// default one without a word (#662).
fn lost_base<'a>(
    checkout: &Path,
    mut incoming: impl Iterator<Item = &'a Revision>,
) -> Option<String> {
    let (_, mine) = read_settings(checkout).ok()??;
    let mine = mine.base_branch?;
    let keeps_it = |at: &Revision| {
        let theirs = git_read(checkout, &["show", &format!("{at}:{DEVFLOW_TOML}")]);
        let theirs = theirs.ok().and_then(|bytes| String::from_utf8(bytes).ok());
        let theirs = theirs.and_then(|text| parse_settings(&text).ok());
        theirs.is_some_and(|theirs| {
            let base = theirs.base_branch.as_deref();
            base.unwrap_or(devflow_core::config::DEVELOP) == mine
        })
    };
    incoming.any(|at| !keeps_it(at)).then_some(mine)
}

/// Where a printed command that joins `joined` to `base` runs, and what [`settings_aside`] says
/// goes before it. Where no worktree has `base`, the command switches the project's checkout to
/// it first.
pub(crate) fn place_to_join(
    root: &Path,
    base: &str,
    joined: &Revision,
) -> (BaseHolder, Option<String>) {
    let (holder, checkout) = base_checkout(root, base);
    let mut incoming = vec![joined.clone()];
    if matches!(holder, BaseHolder::Nowhere | BaseHolder::Gone) {
        if !switches_by_name(base) {
            // What is named then changes no checkout.
            return (holder, None);
        }
        incoming.insert(0, Revision::local_branch(base));
    }
    let aside = settings_aside(&checkout, &holder.place(base), &incoming);
    (holder, aside)
}

/// `step`, an instruction, after `aside` where there is one.
pub(crate) fn after(aside: Option<&str>, step: &str) -> String {
    match aside {
        Some(aside) => format!("{aside}, then {step}"),
        None => step.to_string(),
    }
}

/// `text` with its first letter, an ASCII one, as a capital.
pub(crate) fn sentence(mut text: String) -> String {
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

/// The `lines` whose probe no rule in `files` ignores, asked of git in a repository of its
/// own below `parent` that holds only those files and is removed again.
fn missing_in_scratch(
    parent: &Path,
    files: &[(String, Vec<u8>)],
    lines: &[(&str, &'static str)],
) -> Result<Vec<&'static str>, String> {
    let scratch = scratch_repository(parent, files)?;
    let mut missing = Vec::new();
    for (probe, line) in lines {
        let out = git_command(&scratch.0)
            .args(["-c", "core.excludesFile=/dev/null", "check-ignore", "-q"])
            .args(["--no-index", "--", probe])
            .output()
            .map_err(|err| format!("git check-ignore: {err}"))?;
        match out.status.code() {
            Some(0) => {}
            Some(1) => missing.push(*line),
            _ => return Err(git_failure("check-ignore", &out)),
        }
    }
    Ok(missing)
}

/// A repository below `parent` that holds only `files`, the rules to ask git about.
fn scratch_repository(parent: &Path, files: &[(String, Vec<u8>)]) -> Result<ScratchDir, String> {
    let scratch = ScratchDir::create(parent).map_err(unwritten)?;
    for (path, bytes) in files {
        let path = scratch.0.join(path);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(unwritten)?;
        }
        std::fs::write(path, bytes).map_err(unwritten)?;
    }
    // No template, so no `info/exclude` and no hooks from this machine.
    git_read(&scratch.0, &["init", "-q", "--template="])?;
    Ok(scratch)
}

/// The error for a file of a [`scratch_repository`].
fn unwritten(err: std::io::Error) -> String {
    format!("could not write a scratch repository in the temp directory: {err}")
}

/// A directory of this process alone, removed with everything in it on drop.
struct ScratchDir(PathBuf);

impl ScratchDir {
    /// Make one below `parent`. The temp directory is shared, so a name that exists is
    /// never used (T-56-29), and nobody else may look in.
    fn create(parent: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let since_epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let dir = parent.join(format!(
            "devflow-ignore-{}-{}-{}",
            std::process::id(),
            since_epoch.as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The paths a base must not track: [`GSD_TRACKED_PATHS`], the phase worktrees and DevFlow's
/// run files, without the closing slash, which would hide a symbolic link of that name.
fn derived_paths() -> impl Iterator<Item = &'static str> {
    GSD_TRACKED_PATHS
        .iter()
        .chain(&[".worktrees/", ".devflow/"])
        .map(|path| path.trim_end_matches('/'))
}

/// Every file of GSD's or DevFlow's own that `at` tracks (D-05): an ignore rule does
/// nothing for it.
pub(crate) fn tracked_derived_files(root: &Path, at: &Revision) -> Result<Vec<String>, String> {
    let mut args = vec!["ls-tree", "-r", "-z", "--name-only", "--full-tree"];
    args.extend([at.as_str(), "--"]);
    for path in derived_paths() {
        args.push(path);
    }
    git_read(root, &args).map(|out| nul_separated(&out))
}

/// The command that makes git forget `files`, which [`tracked_derived_files`] gave. It
/// names the directory and not each file below it, so no file name needs quoting.
fn untrack_command(files: &[String]) -> String {
    let below = |file: &str, dir: &str| {
        file.strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
    };
    let tracked: Vec<_> = derived_paths()
        .filter(|path| files.iter().any(|file| file == path || below(file, path)))
        .collect();
    let recursive = files.iter().any(|file| !tracked.contains(&file.as_str()));
    let flag = if recursive { "-r " } else { "" };
    format!("git rm {flag}--cached {}", tracked.join(" "))
}

/// What to do about `files`, which `base` tracks and must not. `init` prints the same text.
pub(crate) fn untrack_repair(base: &str, files: &[String]) -> String {
    let command = untrack_command(files);
    format!("on `{base}`, run `{command}` and commit")
}

/// How the local branch `base` stands to `origin/base`, by the last fetched state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Standing {
    /// How many commits only `base` has.
    pub(crate) ahead: usize,
    /// How many commits only `origin/base` has.
    pub(crate) behind: usize,
}

/// The [`Standing`] of `base`. This asks no remote. `None` when either branch is not in this
/// clone.
pub(crate) fn standing_to_origin(root: &Path, base: &str) -> Result<Option<Standing>, String> {
    let (local, origin) = (Revision::local_branch(base), Revision::origin_branch(base));
    if !ref_exists(root, &origin) || !ref_exists(root, &local) {
        return Ok(None);
    }
    let count = |from: &Revision, to: &Revision| {
        let count = git_read(root, &["rev-list", "--count", &from.range_to(to)])?;
        let count = String::from_utf8_lossy(&count).trim().parse();
        count.map_err(|err| format!("git rev-list: {err}"))
    };
    Ok(Some(Standing {
        ahead: count(&origin, &local)?,
        behind: count(&local, &origin)?,
    }))
}

/// The instruction to run `git <args>` on `base`, where `holder` has it checked out, or after a
/// switch to it. `None` when git does not switch to it and no worktree has it.
fn run_on_base(base: &str, args: &str, holder: &BaseHolder) -> Option<String> {
    match holder {
        BaseHolder::UnderRoot(path) if path == Path::new(".") => Some(format!("run `git {args}`")),
        BaseHolder::Nowhere => switches_by_name(base).then(|| {
            format!(
                "run `git switch {}` and then `git {args}`",
                shell_word(base)
            )
        }),
        _ => holder.run_there(base, args),
    }
}

/// The step that merges the branch `from` into `base`, for the project at `root`: where `base` is
/// checked out, and with what goes before it.
pub(crate) fn merge_local(root: &Path, base: &str, from: &Revision) -> String {
    let (holder, aside) = place_to_join(root, base, from);
    let args = format!("merge {}", shell_word(from.as_str()));
    let step = run_on_base(base, &args, &holder)
        .unwrap_or_else(|| format!("merge `{from}` in a worktree that has `{base}` checked out"));
    after(aside.as_deref(), &step)
}

/// The step that takes the commits only `origin/base` has into `base`, where `holder` has
/// it checked out. `None` when there are none. With them missing git rejects a push, and one
/// more commit on `base` makes the two diverge. The merge names the full ref: beside a tag
/// `origin/base` git would merge that and report success (#658). `aside` goes before it, and
/// [`place_to_join`] gives both it and the holder.
pub(crate) fn merge_step(
    base: &str,
    standing: Standing,
    holder: &BaseHolder,
    aside: Option<&str>,
) -> Option<String> {
    if standing.behind == 0 {
        return None;
    }
    let only_forward = if standing.ahead == 0 {
        "--ff-only "
    } else {
        ""
    };
    let origin = Revision::origin_branch(base);
    let args = format!("merge {only_forward}{}", shell_word(origin.as_str()));
    let step = run_on_base(base, &args, holder).unwrap_or_else(|| {
        let step = if standing.ahead == 0 {
            // Nothing is lost by moving a base that is only behind.
            let (base, origin) = (shell_word(base), shell_word(origin.as_str()));
            format!("run `git branch -f {base} {origin}`")
        } else {
            join_in_a_worktree(base)
        };
        holder.after_prune(base, &step)
    });
    Some(after(aside, &step))
}

/// [`merge_step`] for `base` as it is in the project at `root`.
pub(crate) fn merge_step_at(root: &Path, base: &str, standing: Standing) -> Option<String> {
    let (holder, aside) = place_to_join(root, base, &Revision::origin_branch(base));
    merge_step(base, standing, &holder, aside.as_deref())
}

/// That `origin/base` has commits which `base` lacks, to go before [`merge_step`].
pub(crate) fn behind_origin(base: &str, standing: Standing) -> String {
    format!(
        "the last fetched `origin/{base}` has {} commit(s) that `{base}` lacks",
        standing.behind
    )
}

/// The way on when `base` lacks commits that the last fetched `origin/base` has, and `None`
/// when it lacks none. It goes before any repair that is a commit on `base`, and `again` is
/// the command that then says what is left. `init` and `doctor` print the same text.
pub(crate) fn merge_from_origin(
    root: &Path,
    base: &str,
    again: &str,
) -> Result<Option<String>, String> {
    let Some(standing) = standing_to_origin(root, base)? else {
        return Ok(None);
    };
    let step = merge_step_at(root, base, standing);
    Ok(step.map(|step| {
        let behind = behind_origin(base, standing);
        format!("First, {step}, because {behind}. Then run `{again}` again.")
    }))
}

/// Whether the branch `at` names exists in this clone. A git that cannot run reads as a no.
pub(crate) fn ref_exists(root: &Path, at: &Revision) -> bool {
    git_command(root)
        .args(["show-ref", "--verify", "--quiet", at.as_str()])
        .output()
        .is_ok_and(|out| out.status.success())
}

/// What to do about `base`, whose name came from `source` and whose planning config is
/// `config`, a missing or unusable one. A branch without the file is likely the wrong one,
/// so the way to another name comes first where there is one. `init` prints the same text.
pub(crate) fn unusable_config_repair(
    base: &str,
    config: &BaseConfig,
    source: crate::preflight::StartBaseSource,
) -> String {
    use crate::preflight::StartBaseSource as Source;
    let correct = format!(
        "correct `{CONFIG_PATH}` on `{base}`, which must hold a JSON object, and commit it there"
    );
    match (config, source) {
        (BaseConfig::Missing, Source::Default) => another_base_repair(source),
        (BaseConfig::Missing, Source::Environment | Source::File) => {
            format!("{}, or {correct}", another_base_repair(source))
        }
        _ => correct,
    }
}

/// What to do about a `devflow.toml` the resolver cannot read.
pub(crate) const CORRECT_SETTINGS: &str = "correct devflow.toml";

/// The setup section of `doctor` (#261, D-09): five checks, in the order of D-09. `None`
/// outside a git work tree. It reads only: the one thing it writes is a scratch repository
/// in the temp directory.
pub(crate) fn setup_findings(root: &Path) -> Option<Vec<SetupFinding>> {
    match is_work_tree(root) {
        Ok(true) => {}
        Ok(false) => return None,
        Err(why) => {
            return Some(vec![SetupFinding {
                check: BASE_CHECK,
                read_from: PRIMARY_CHECKOUT.to_string(),
                severity: Severity::Problem,
                detail: format!("no setup check could run: {why}"),
                repair: Some("install git and put it on PATH".to_string()),
            }]);
        }
    }
    let settings = check_settings(root);
    let (base_finding, base) = check_base(root, settings.severity == Severity::Ok);
    let (rules, unpushed) = match &base {
        Some(base) => (check_ignore_rules(root, base), check_unpushed(root, base)),
        None => {
            let not_checked = |check| SetupFinding {
                check,
                read_from: base_finding.read_from.clone(),
                severity: Severity::Info,
                detail: "not checked, because there is no base branch to read".to_string(),
                repair: None,
            };
            (not_checked(IGNORE_CHECK), not_checked(UNPUSHED_CHECK))
        }
    };
    let checkout = check_checkout(root, base.as_deref());
    Some(vec![base_finding, settings, rules, unpushed, checkout])
}

/// The command that says what is left after a repair.
const DOCTOR: &str = "devflow doctor";

/// The names of the setup checks, in `doctor`'s text and in its JSON.
const BASE_CHECK: &str = "base branch";
const SETTINGS_CHECK: &str = "devflow.toml";
const IGNORE_CHECK: &str = "ignore rules";
const UNPUSHED_CHECK: &str = "unpushed commits";
const CHECKOUT_CHECK: &str = "clean checkout";

/// The checkout `doctor` runs on, in a [`SetupFinding::read_from`].
const PRIMARY_CHECKOUT: &str = "the primary checkout";

/// D-09.1: the base is a local branch with a usable planning config. Also gives the base's
/// name when that branch exists, for the checks that read it. `settings_ok` is what
/// [`check_settings`] found.
fn check_base(root: &Path, settings_ok: bool) -> (SetupFinding, Option<String>) {
    use crate::preflight::StartBaseSource as Source;
    let finding = |read_from: String, severity, detail, repair| SetupFinding {
        check: BASE_CHECK,
        read_from,
        severity,
        detail,
        repair,
    };
    // The resolver reads the variable the same way: empty is unset.
    let from_env = std::env::var("DEVFLOW_BASE_BRANCH").is_ok_and(|value| !value.is_empty());
    // With the variable set the resolver does not open the file.
    let settings_broken = !settings_ok && !from_env;
    let resolved = match devflow_core::config::base_branch(root) {
        Ok(resolved) => resolved,
        Err(why) => {
            let (read_from, source) = if from_env {
                ("the environment", Source::Environment)
            } else {
                (PRIMARY_CHECKOUT, Source::File)
            };
            let (detail, repair) = if settings_broken {
                let detail = "the base is not known, because devflow.toml cannot be read";
                (detail.to_string(), CORRECT_SETTINGS.to_string())
            } else {
                (why, another_base_repair(source))
            };
            let read_from = read_from.to_string();
            let finding = finding(read_from, Severity::Problem, detail, Some(repair));
            return (finding, None);
        }
    };
    let (base, source) = (resolved.value, Source::from(resolved.source));
    let at = Revision::local_branch(&base);
    let named = format!("the base `{base}` (from {})", source.label());
    let read_from = format!("branch `{base}`");

    if !ref_exists(root, &at) {
        let detail = format!("{named} is not a local branch");
        let repair = if settings_broken {
            CORRECT_SETTINGS.to_string()
        } else {
            match branch_from_origin(root, &base) {
                Some(command) => format!("run `{command}`"),
                None => another_base_repair(source),
            }
        };
        let finding = finding(read_from, Severity::Problem, detail, Some(repair));
        return (finding, None);
    }
    let config = match base_config(root, &at) {
        Ok(config) => config,
        Err(why) => {
            let detail = format!("{named} could not be checked: {why}");
            return (
                finding(read_from, Severity::Problem, detail, None),
                Some(base),
            );
        }
    };
    let Some(fault) = config_fault(&config) else {
        let detail = format!("{named} has a usable `{CONFIG_PATH}`");
        return (finding(read_from, Severity::Ok, detail, None), Some(base));
    };
    let repair = if settings_broken {
        CORRECT_SETTINGS.to_string()
    } else {
        let merge = match (&config, source) {
            // The repair is `init`, which may name another branch.
            (BaseConfig::Missing, Source::Default) => {
                crate::init::merge_for_planning_files(root, DOCTOR)
            }
            _ => merge_from_origin(root, &base, DOCTOR).ok().flatten(),
        };
        merge.unwrap_or_else(|| unusable_config_repair(&base, &config, source))
    };
    let detail = format!("{named} {fault}");
    let finding = finding(read_from, Severity::Problem, detail, Some(repair));
    (finding, Some(base))
}

/// The way to another base than the one `source` names, or, for the default, to any.
pub(crate) fn another_base_repair(source: crate::preflight::StartBaseSource) -> String {
    use crate::preflight::StartBaseSource as Source;
    match source {
        Source::Default => "run `devflow init`".to_string(),
        Source::Environment => "run `unset DEVFLOW_BASE_BRANCH`".to_string(),
        // `doctor` has no `--base`; the flag is `start`'s alone.
        Source::File | Source::Flag => change_settings_repair("devflow init"),
    }
}

/// What to do about a `base_branch` that is the wrong name. `init` is the command that names
/// another once the line is gone.
pub(crate) fn change_settings_repair(init: &str) -> String {
    format!(
        "set `base_branch` in devflow.toml to the branch that holds the planning files, or remove \
         that line and run `{init}`"
    )
}

/// The command that makes the local branch `base` from the one at origin, when that is the
/// way out (D-11): `base` can be a base, there is no such local branch and this clone has
/// `origin/<base>`. `init` prints the same command. The start point is a full ref, because
/// git refuses the short name beside a tag `origin/<base>` (#658).
pub(crate) fn branch_from_origin(root: &Path, base: &str) -> Option<String> {
    // A clone has `origin/HEAD`, and git makes no branch of that name.
    let waiting = base != "HEAD"
        && devflow_core::config::validate_base_branch(base).is_ok()
        && !ref_exists(root, &Revision::local_branch(base))
        && ref_exists(root, &Revision::origin_branch(base));
    waiting.then(|| {
        let origin = Revision::origin_branch(base);
        format!(
            "git branch {} {}",
            shell_word(base),
            shell_word(origin.as_str())
        )
    })
}

/// D-09.2: `devflow.toml` parses as the settings the base resolver reads. A `toml::Table`
/// would accept a wrong-typed key that the resolver refuses.
fn check_settings(root: &Path) -> SetupFinding {
    let finding = |severity, detail: String, repair: Option<&str>| SetupFinding {
        check: SETTINGS_CHECK,
        read_from: PRIMARY_CHECKOUT.to_string(),
        severity,
        detail,
        repair: repair.map(str::to_string),
    };
    match read_settings(root) {
        Ok(Some(_)) => finding(Severity::Ok, "parses".to_string(), None),
        Ok(None) => {
            let detail = "there is none, so the defaults apply".to_string();
            finding(Severity::Ok, detail, None)
        }
        Err(detail) => finding(Severity::Problem, detail, Some(CORRECT_SETTINGS)),
    }
}

/// The text of `devflow.toml` and the settings in it, `None` when there is no such file, or
/// what is wrong with it. Read here and not through `config::load_config`, which gives the
/// defaults for a bad file, nor `config::base_branch`, which does not open it while
/// `DEVFLOW_BASE_BRANCH` is set.
pub(crate) fn read_settings(
    root: &Path,
) -> Result<Option<(String, devflow_core::config::DevflowConfig)>, String> {
    let text = match std::fs::read_to_string(root.join(DEVFLOW_TOML)) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("cannot be read as text: {err}")),
    };
    let settings = parse_settings(&text)?;
    Ok(Some((text, settings)))
}

/// `text` as the settings the base resolver reads, or why it is not.
pub(crate) fn parse_settings(text: &str) -> Result<devflow_core::config::DevflowConfig, String> {
    toml::from_str(text).map_err(|err| {
        // One line, without the excerpt of the file that `Display` adds.
        let why: Vec<_> = err.message().split_whitespace().collect();
        format!("does not parse: {}", why.join(" "))
    })
}

/// D-09.4: neither the base nor `origin` has a commit the other lacks. A run forks from the
/// local base and is refused once the two have diverged (D-03), or while the base is behind
/// and checked out.
fn check_unpushed(root: &Path, base: &str) -> SetupFinding {
    let finding = |severity, detail, repair| SetupFinding {
        check: UNPUSHED_CHECK,
        read_from: format!("branch `{base}`"),
        severity,
        detail,
        repair,
    };
    let standing = match standing_to_origin(root, base) {
        Ok(Some(standing)) => standing,
        Ok(None) => {
            let detail = format!("this clone has no `origin/{base}` to compare with");
            return finding(Severity::Ok, detail, None);
        }
        Err(why) => {
            let detail = format!("could not be checked: {why}");
            return finding(Severity::Warn, detail, None);
        }
    };
    let ahead = standing.ahead;
    // The full ref: git rejects the plain name beside a tag of that name (#658).
    let branch = Revision::local_branch(base);
    let push = format!("`git push origin {}`", shell_word(branch.as_str()));
    let merge = merge_step_at(root, base, standing);
    let (detail, repair) = match merge {
        None if ahead == 0 => {
            let detail = format!("none, by the last fetched `origin/{base}`");
            return finding(Severity::Ok, detail, None);
        }
        None => (
            format!(
                "{ahead} not on the last fetched `origin/{base}`; once `origin` moves on too, \
                 `devflow start` refuses the base as diverged"
            ),
            format!("run {push}"),
        ),
        Some(merge) if ahead == 0 => (
            format!(
                "none, but {}; `devflow start` refuses the base as behind while it is checked out",
                behind_origin(base, standing)
            ),
            merge,
        ),
        Some(merge) => (
            format!(
                "{ahead}, and {}; `devflow start` refuses the base as diverged",
                behind_origin(base, standing)
            ),
            format!("{merge}, then run {push}"),
        ),
    };
    finding(Severity::Warn, detail, Some(repair))
}

/// D-09.5: nothing is uncommitted. Only a warning, since that is normal between runs. An
/// untracked file that the rules of `base` cover is none, also while a branch without them is
/// checked out: `init` leaves it out too, and its own `devflow.toml` is one.
fn check_checkout(root: &Path, base: Option<&str>) -> SetupFinding {
    let read = crate::pipeline_outcomes::exact_tree_entries(root);
    let count = read.map(|entries| {
        let absent = base.and_then(|base| Some((base, lines_without_effect(root, base).ok()?)));
        match absent {
            Some((base, absent)) => {
                crate::init::uncovered(root, base, None, &absent, entries).len()
            }
            None => entries.len(),
        }
    });
    let (severity, detail, repair) = match count {
        Ok(0) => (Severity::Ok, "nothing is uncommitted".to_string(), None),
        Ok(count) => (
            Severity::Warn,
            format!("{count} uncommitted or untracked file(s)"),
            Some("commit or remove the changes".to_string()),
        ),
        Err(why) => {
            let why = without_absolute_paths(&why);
            (Severity::Warn, format!("could not be checked: {why}"), None)
        }
    };
    SetupFinding {
        check: CHECKOUT_CHECK,
        read_from: PRIMARY_CHECKOUT.to_string(),
        severity,
        detail,
        repair,
    }
}

/// The [`SETUP_IGNORE_LINES`] that do nothing on `base`: the missing ones, and the one for a
/// `devflow.toml` that it tracks.
fn lines_without_effect(root: &Path, base: &str) -> Result<Vec<&'static str>, String> {
    let at = Revision::local_branch(base);
    let mut lines = missing_ignore_lines(root, &at, None)?;
    if has_settings(root, &at)? {
        lines.push(DEVFLOW_TOML);
    }
    Ok(lines)
}

/// D-09.3: the base's committed tree ignores GSD's and DevFlow's own files and the
/// checkout's settings, and tracks none of the first two.
fn check_ignore_rules(root: &Path, base: &str) -> SetupFinding {
    let at = Revision::local_branch(base);
    let finding = |severity, detail, repair| SetupFinding {
        check: IGNORE_CHECK,
        read_from: format!("branch `{base}`"),
        severity,
        detail,
        repair,
    };
    let read = missing_ignore_lines(root, &at, None)
        .and_then(|missing| Ok((missing, tracked_derived_files(root, &at)?)));
    let (missing, tracked) = match read {
        Ok(read) => read,
        Err(why) => {
            let detail = format!("could not be checked: {why}");
            return finding(Severity::Problem, detail, None);
        }
    };
    let mut wrong = Vec::new();
    let mut steps = Vec::new();
    if !tracked.is_empty() {
        wrong.push(format!(
            "it tracks files that GSD or DevFlow writes: {}",
            quoted_list(&tracked)
        ));
        steps.push(untrack_repair(base, &tracked));
    }
    if !missing.is_empty() {
        wrong.push(format!(
            "its committed `.gitignore` files do not ignore {}",
            quoted_list(&missing)
        ));
        steps.push("run `devflow init`".to_string());
    }
    if wrong.is_empty() {
        let detail = "GSD's and DevFlow's own files are ignored and untracked".to_string();
        return finding(Severity::Ok, detail, None);
    }
    // To untrack a file is a commit on the base. `init` makes one too, and refuses by itself.
    let merge = match &tracked[..] {
        [] => None,
        _ => merge_from_origin(root, base, DOCTOR).ok().flatten(),
    };
    let repair = merge.unwrap_or_else(|| steps.join(", then "));
    finding(Severity::Problem, wrong.join(", and "), Some(repair))
}

/// The first five of `items` in backquotes, and how many more there are. A control character
/// in one is shown escaped, because a file's name can hold any and this goes to a terminal.
pub(crate) fn quoted_list<T: std::fmt::Display>(items: &[T]) -> String {
    const SHOWN: usize = 5;
    let shown = |c: char| {
        if c.is_control() {
            c.escape_default().to_string()
        } else {
            c.to_string()
        }
    };
    let mut list: Vec<_> = items
        .iter()
        .take(SHOWN)
        .map(|item| {
            format!(
                "`{}`",
                item.to_string().chars().map(shown).collect::<String>()
            )
        })
        .collect();
    if items.len() > SHOWN {
        list.push(format!("and {} more", items.len() - SHOWN));
    }
    list.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn git(root: &Path, args: &[&str]) {
        let status = devflow_core::test_support::git_command(root)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    /// Commit `text` as the checked-out branch's planning config.
    fn commit_config(root: &Path, text: &str) {
        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(CONFIG_PATH), text).unwrap();
        git(root, &["add", CONFIG_PATH]);
        git(root, &["commit", "-q", "-m", "config"]);
    }

    /// D-11: a repository's work tree and a directory below it are; a plain directory, a
    /// bare repository and the `.git` directory are not. None of them is an error, since
    /// git answered.
    #[test]
    fn only_a_work_tree_is_a_work_tree() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let below = root.join("below");
        std::fs::create_dir(&below).unwrap();
        assert_eq!(is_work_tree(root), Ok(true));
        assert_eq!(is_work_tree(&below), Ok(true));

        let bare = tempfile::tempdir().unwrap();
        git(bare.path(), &["init", "-q", "--bare"]);
        let plain = tempfile::tempdir().unwrap();
        for path in [plain.path(), bare.path(), &root.join(".git")] {
            assert_eq!(is_work_tree(path), Ok(false), "{}", path.display());
        }
    }

    /// D-10: only a JSON object is a config; `[]`, `1`, `null` and `"x"`, which the
    /// runner's own check accepts, are not. A git that cannot answer is an error, so a
    /// caller never reads it as a missing file.
    #[test]
    fn a_non_object_config_is_refused() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let develop = Revision::local_branch("develop");

        assert_eq!(base_config(root, &develop), Ok(BaseConfig::Missing));
        for text in ["[]", "1", "null", "\"x\""] {
            commit_config(root, text);
            assert_eq!(
                base_config(root, &develop),
                Ok(BaseConfig::NotAnObject),
                "{text}"
            );
        }
        commit_config(root, "{");
        assert!(
            matches!(base_config(root, &develop), Ok(BaseConfig::Unparsable(_))),
            "{:?}",
            base_config(root, &develop)
        );
        commit_config(root, "{}");
        assert_eq!(base_config(root, &develop), Ok(BaseConfig::Object));

        let gone = base_config(root, &Revision::local_branch("gone"));
        assert!(gone.is_err(), "a missing revision was read as {gone:?}");
        let plain = tempfile::tempdir().unwrap();
        let outside = base_config(plain.path(), &develop);
        assert!(outside.is_err(), "no repository was read as {outside:?}");
    }

    /// The file is found from the repository's root, where a phase worktree has it, also
    /// when the project root is a directory below it.
    #[test]
    fn the_config_is_read_from_the_repository_root() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let develop = Revision::local_branch("develop");
        let below = root.join("below");
        std::fs::create_dir_all(below.join(".planning")).unwrap();
        std::fs::write(below.join(CONFIG_PATH), "{}").unwrap();
        git(root, &["add", "below"]);
        git(root, &["commit", "-q", "-m", "a config below the root"]);
        assert_eq!(base_config(&below, &develop), Ok(BaseConfig::Missing));

        commit_config(root, "[]");
        assert_eq!(base_config(&below, &develop), Ok(BaseConfig::NotAnObject));
    }

    /// Every unusable config names the base, where its name came from and `devflow init`;
    /// a usable one says nothing.
    #[test]
    fn every_unusable_config_names_the_base_its_source_and_the_fix() {
        let unusable = [
            BaseConfig::Missing,
            BaseConfig::Unparsable("expected value".to_string()),
            BaseConfig::NotAnObject,
        ];
        for config in &unusable {
            let text = base_config_problem("trunk", "--base", config).expect("a problem");
            for part in ["`trunk`", "--base", CONFIG_PATH, "`devflow init`"] {
                assert!(text.contains(part), "{config:?} without {part}: {text}");
            }
        }
        assert_eq!(
            base_config_problem("trunk", "--base", &BaseConfig::Object),
            None
        );
    }

    /// Any JSON value, a few levels deep.
    fn json() -> impl Strategy<Value = serde_json::Value> {
        let leaf = prop_oneof![
            Just(serde_json::Value::Null),
            any::<bool>().prop_map(serde_json::Value::from),
            any::<i64>().prop_map(serde_json::Value::from),
            ".{0,8}".prop_map(serde_json::Value::from),
        ];
        leaf.prop_recursive(3, 16, 4, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4).prop_map(serde_json::Value::from),
                prop::collection::btree_map(".{0,4}", inner, 0..4)
                    .prop_map(|map| map.into_iter().collect()),
            ]
        })
    }

    /// D-10, T-56-27: exactly the JSON objects are usable, cut-off text never is, and no
    /// bytes panic.
    #[test]
    fn only_a_json_object_is_usable() {
        let config = proptest::test_runner::Config {
            failure_persistence: None,
            ..proptest::test_runner::Config::with_cases(256)
        };
        proptest!(config, |(value in json(), noise in any::<Vec<u8>>())| {
            let text = value.to_string();
            prop_assert_eq!(
                classify_config(text.as_bytes()) == BaseConfig::Object,
                value.is_object(),
                "{}", text
            );
            if value.is_object() || value.is_array() {
                let cut = classify_config(&text.as_bytes()[..text.len() - 1]);
                prop_assert!(matches!(cut, BaseConfig::Unparsable(_)), "{}: {:?}", text, cut);
            }
            let parsed = serde_json::from_slice::<serde_json::Value>(&noise);
            prop_assert_eq!(
                classify_config(&noise) == BaseConfig::Object,
                parsed.is_ok_and(|value| value.is_object())
            );
        });
    }

    /// The five lines a set-up base ignores, as `init` writes them.
    const ALL_LINES: &str =
        ".planning/state.json\n.planning/milestone.lock\n.worktrees/\n.devflow/\ndevflow.toml\n";

    /// Every line, in the order they are reported.
    fn all_missing() -> Vec<&'static str> {
        ALL_LINES.lines().collect()
    }

    /// Make the checked-out branch's tree exactly `files`, and commit it.
    fn commit_only(root: &Path, files: &[(&str, &str)]) {
        git(root, &["rm", "-rfq", "--ignore-unmatch", "."]);
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            git(root, &["add", "-f", path.to_str().unwrap()]);
        }
        git(root, &["commit", "-q", "--allow-empty", "-m", "tree"]);
    }

    /// D-05, D-09: rules are judged by what they do, as git judges them, and only the
    /// committed ones count. The child has a global ignore file with every line, which the
    /// last premise shows git reading in the project.
    #[test]
    fn ignore_rules_are_judged_by_effect() {
        const NAME: &str = "setup::tests::ignore_rules_are_judged_by_effect";
        if !devflow_core::test_support::in_child_test(NAME) {
            let home = tempfile::tempdir().unwrap();
            std::fs::create_dir(home.path().join("git")).unwrap();
            std::fs::write(home.path().join("git/ignore"), ALL_LINES).unwrap();
            let path_dir = crate::test_support::agent_free_git_only_path_dir();
            let home = home.path().as_os_str();
            let output = crate::test_support::run_hermetic_test_in_child(
                NAME,
                path_dir.path(),
                &[("HOME", home), ("XDG_CONFIG_HOME", home)],
            );
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let develop = Revision::local_branch("develop");
        let missing = || missing_ignore_lines(root, &develop, None);

        let by_effect =
            ".planning/*.json\n.planning/milestone.lock\n/.worktrees/\n.dev*/\n*.toml\n";
        commit_only(root, &[(".gitignore", by_effect)]);
        assert_eq!(missing(), Ok(vec![]), "other spellings of the same rules");

        let later = format!("{ALL_LINES}!.planning/state.json\n");
        commit_only(root, &[(".gitignore", &later)]);
        assert_eq!(
            missing(),
            Ok(vec![".planning/state.json"]),
            "a later ! rule"
        );

        commit_only(
            root,
            &[
                (".gitignore", ALL_LINES),
                (".planning/.gitignore", "!state.json\n"),
            ],
        );
        assert_eq!(
            missing(),
            Ok(vec![".planning/state.json"]),
            "a nested ! rule"
        );

        commit_only(root, &[(".gitignore", ""), ("devflow.toml", "")]);
        assert_eq!(
            missing(),
            Ok(all_missing()[..4].to_vec()),
            "a tracked devflow.toml needs no line (D-06)"
        );

        commit_only(root, &[("rules", ALL_LINES)]);
        std::os::unix::fs::symlink("rules", root.join(".gitignore")).unwrap();
        git(root, &["add", "-f", ".gitignore"]);
        git(root, &["commit", "-q", "-m", "a symbolic link"]);
        assert_eq!(missing(), Ok(all_missing()), "a symlinked .gitignore");

        commit_only(root, &[("README.md", "")]);
        std::fs::create_dir_all(root.join(".git/info")).unwrap();
        std::fs::write(root.join(".git/info/exclude"), ALL_LINES).unwrap();
        assert_eq!(
            missing(),
            Ok(all_missing()),
            "excluded and globally ignored only"
        );
        std::fs::remove_file(root.join(".git/info/exclude")).unwrap();
        git(root, &["check-ignore", "-q", "--no-index", "devflow.toml"]);

        std::fs::write(root.join(".gitignore"), ALL_LINES).unwrap();
        assert_eq!(missing(), Ok(all_missing()), "in the working tree only");

        let gone = missing_ignore_lines(root, &Revision::local_branch("gone"), None);
        assert!(gone.is_err(), "a missing revision was read as {gone:?}");
    }

    /// D-05: proposed bytes stand in for the root file alone, so a nested file on the base
    /// still decides.
    #[test]
    fn proposed_root_rules_are_judged_with_the_nested_files() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let develop = Revision::local_branch("develop");
        let proposed = Some(ALL_LINES.as_bytes());
        assert_eq!(
            missing_ignore_lines(root, &develop, None),
            Ok(all_missing())
        );
        assert_eq!(missing_ignore_lines(root, &develop, proposed), Ok(vec![]));

        commit_only(root, &[(".planning/.gitignore", "!state.json\n")]);
        assert_eq!(
            missing_ignore_lines(root, &develop, None),
            Ok(all_missing())
        );
        assert_eq!(
            missing_ignore_lines(root, &develop, proposed),
            Ok(vec![".planning/state.json"])
        );

        commit_only(root, &[(".gitignore", ALL_LINES)]);
        assert_eq!(
            missing_ignore_lines(root, &develop, Some(b"")),
            Ok(all_missing()),
            "the committed root file is replaced, not added to"
        );
    }

    /// Any set of the five lines leaves exactly the others missing, in the reported order.
    #[test]
    fn exactly_the_absent_lines_are_missing() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let develop = Revision::local_branch("develop");
        let lines = all_missing();
        for set in 0..1_u32 << lines.len() {
            let (there, absent): (Vec<_>, Vec<_>) = (0..lines.len())
                .map(|at| (set >> at & 1 == 1, lines[at]))
                .partition(|(there, _)| *there);
            let proposed: String = there.iter().rev().map(|(_, l)| format!("{l}\n")).collect();
            let absent: Vec<_> = absent.into_iter().map(|(_, line)| line).collect();
            assert_eq!(
                missing_ignore_lines(root, &develop, Some(proposed.as_bytes())),
                Ok(absent),
                "with only {proposed:?}"
            );
        }
    }

    /// The root file and the one in each probe's directory are read with the mode and id
    /// git has for them; one anywhere else is not, and a symbolic link has no bytes.
    #[test]
    fn the_ignore_files_that_decide_a_line_are_read() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let develop = Revision::local_branch("develop");
        assert_eq!(committed_ignore_files(root, &develop), Ok(vec![]));

        commit_only(
            root,
            &[
                (".gitignore", "a\n"),
                (".planning/.gitignore", "b\n"),
                (".planning/phases/.gitignore", "c\n"),
                ("src/.gitignore", "d\n"),
            ],
        );
        std::fs::create_dir(root.join(".devflow")).unwrap();
        std::os::unix::fs::symlink("../rules", root.join(".devflow/.gitignore")).unwrap();
        git(root, &["add", "-f", ".devflow/.gitignore"]);
        git(root, &["commit", "-q", "-m", "a symbolic link"]);
        let mut found = committed_ignore_files(root, &develop).unwrap();
        found.sort_by(|a, b| a.path.cmp(&b.path));
        let short: Vec<_> = found
            .iter()
            .map(|f| (f.path.as_str(), f.mode.as_str(), f.bytes.as_deref()))
            .collect();
        assert_eq!(
            short,
            [
                (".devflow/.gitignore", "120000", None),
                (".gitignore", "100644", Some(&b"a\n"[..])),
                (".planning/.gitignore", "100644", Some(&b"b\n"[..])),
            ]
        );
        // `git hash-object` of "a\n", which git itself computed.
        assert_eq!(found[1].blob, "78981922613b2afb6025042ff6bd878ac1994e85");
    }

    /// #658: the committed `.gitignore` files of the directories above a path decide too, also
    /// with a proposed root file, whatever a directory is called.
    #[test]
    fn a_nested_ignore_file_decides_for_its_directory() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let develop = Revision::local_branch("develop");
        commit_only(
            root,
            &[
                (".gitignore", "/.devflow/\n"),
                ("adds/.gitignore", ".devflow/\n"),
                (":x/.gitignore", ".devflow/\n"),
                ("adds/takes back/.gitignore", "!.devflow/\n"),
            ],
        );
        let set = |paths: &[&str]| paths.iter().map(ToString::to_string).collect();
        let asked = set(&[
            ".devflow/x",
            "adds/sub/.devflow/x",
            ":x/.devflow/x",
            ":(glob)y/.devflow/x",
            "adds/takes back/.devflow/x",
            "other/.devflow/x",
        ]);
        let ignored = |proposed| ignored_paths(root, &develop, proposed, &asked);
        let at_the_root = set(&[".devflow/x", ":x/.devflow/x", "adds/sub/.devflow/x"]);
        assert_eq!(ignored(None), Ok(at_the_root));
        let mut all_but_one = asked.clone();
        all_but_one.remove("adds/takes back/.devflow/x");
        assert_eq!(ignored(Some(b".devflow/\n")), Ok(all_but_one));
        assert_eq!(
            ignored_paths(root, &develop, None, &set(&["a"])),
            Ok(set(&[]))
        );

        // Rules that cannot be read cover nothing.
        let gone = Revision::local_branch("gone");
        assert!(ignored_paths(root, &gone, None, &asked).is_err());
        let entries = vec![("??".to_string(), ".devflow/x".to_string())];
        let left = |base, missing| {
            crate::init::uncovered(root, base, None, missing, entries.clone()).len()
        };
        assert_eq!(left("gone", &[]), 1);
        assert_eq!(left("develop", &[]), 0);
        assert_eq!(left("develop", &[".devflow/"]), 1);
    }

    /// Finding 5 of #659: the rules count for a run directory exactly when git ignores the
    /// directory or all that is in it. A rule that only covers a file of some name in it, such as
    /// `x`, does not. The rows were checked with git 2.56.1.
    #[test]
    fn a_rule_for_another_name_covers_no_run_directory() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let develop = Revision::local_branch("develop");
        let is_missing = |rules: &str, line: &str| {
            let missing = missing_ignore_lines(root, &develop, Some(rules.as_bytes()));
            missing.unwrap().contains(&line)
        };
        let mut wrong = Vec::new();
        for (rules, covered) in [
            (".worktrees/", true),
            (".worktrees", true),
            ("/.worktrees/", true),
            ("**/.worktrees/", true),
            (".worktrees/*", true),
            (".worktrees/**", true),
            (".worktrees/*\n!.worktrees/keep", true),
            ("*", true),
            ("*/", true),
            (".w*/", true),
            ("x", false),
            ("?", false),
            (".worktrees/x", false),
            (".worktrees/\n!.worktrees/", false),
        ] {
            if is_missing(rules, ".worktrees/") == covered {
                wrong.push(format!("{rules:?} covers it: {covered}"));
            }
        }
        // Only a file in the run directory itself.
        for (rules, covered) in [("*\n", true), ("x\n", false)] {
            commit_only(root, &[(".devflow/.gitignore", rules)]);
            if is_missing("", ".devflow/") == covered {
                wrong.push(format!("{rules:?} in `.devflow/` covers it: {covered}"));
            }
        }
        assert_eq!(wrong, [""; 0]);
    }

    /// Finding 10 of #659: the error of a git that failed names its verb and not an option that
    /// stands before it.
    #[test]
    fn a_git_error_names_the_verb() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        for args in [
            &["ls-tree", "gone"][..],
            &["--literal-pathspecs", "ls-tree", "gone"],
        ] {
            let why = git_read(root, args).expect_err("there is no such branch");
            assert!(why.starts_with("git ls-tree: "), "{args:?}: {why}");
        }
        let asked = BTreeSet::from(["a/b".to_string()]);
        let gone = Revision::local_branch("gone");
        let why = ignored_paths(root, &gone, None, &asked).expect_err("there is no such branch");
        assert!(why.starts_with("git ls-tree: "), "{why}");
    }

    /// T-56-29: the scratch directory is gone after an answer, after a git that refused and
    /// after a file that could not be written.
    #[test]
    fn the_scratch_directory_is_removed_on_every_path() {
        let parent = tempfile::tempdir().unwrap();
        let left = || std::fs::read_dir(parent.path()).unwrap().count();
        let file = |path: &str| (path.to_string(), b"x\n".to_vec());

        let answer = missing_in_scratch(
            parent.path(),
            &[file(".gitignore")],
            &[("x", "x"), ("y", "y")],
        );
        assert_eq!(answer, Ok(vec!["y"]));
        assert_eq!(left(), 0, "after an answer");

        let refused = missing_in_scratch(parent.path(), &[], &[("../x", "x")]);
        assert!(refused.is_err(), "git answered outside: {refused:?}");
        assert_eq!(left(), 0, "after git refused");

        let unwritten = missing_in_scratch(
            parent.path(),
            &[file(".planning"), file(".planning/a")],
            &[],
        );
        assert!(unwritten.is_err(), "wrote below a file: {unwritten:?}");
        assert_eq!(left(), 0, "after a failed write");
    }

    /// D-05: what the revision tracks of GSD's and DevFlow's own files, whatever their
    /// names, and nothing else.
    #[test]
    fn tracked_derived_files_are_read_from_the_revision() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        let develop = Revision::local_branch("develop");
        commit_only(
            root,
            &[(".planning/config.json", "{}"), ("devflow.toml", "")],
        );
        assert_eq!(tracked_derived_files(root, &develop), Ok(vec![]));

        commit_only(
            root,
            &[
                (".planning/state.json", "{}"),
                (".gsd/a \u{e4}", ""),
                (".devflow/state-07.json", "{}"),
            ],
        );
        git(root, &["rm", "-q", "--cached", ".planning/state.json"]);
        assert_eq!(
            tracked_derived_files(root, &develop),
            Ok(vec![
                ".devflow/state-07.json".to_string(),
                ".gsd/a \u{e4}".to_string(),
                ".planning/state.json".to_string(),
            ]),
            "the index does not count"
        );
        commit_only(root, &[]);
        std::os::unix::fs::symlink("elsewhere", root.join(".devflow")).unwrap();
        git(root, &["add", "-f", ".devflow"]);
        git(root, &["commit", "-q", "-m", "a symbolic link"]);
        let tracked = tracked_derived_files(root, &develop);
        assert_eq!(tracked, Ok(vec![".devflow".to_string()]));

        let gone = tracked_derived_files(root, &Revision::local_branch("gone"));
        assert!(gone.is_err(), "a missing revision was read as {gone:?}");
    }

    /// T-56-30: git's error texts reach `doctor`'s report without the paths in them.
    #[test]
    fn no_absolute_path_survives() {
        for (text, expected) in [
            (
                "fatal: '../x' is outside repository at '/tmp/my dir/x'",
                "fatal: '../x' is outside repository at '<path>'",
            ),
            (
                "warning: unable to access /home/me/.config: denied",
                "warning: unable to access <path> denied",
            ),
            (
                "error: object file .git/objects/12/34 is empty",
                "error: object file .git/objects/12/34 is empty",
            ),
        ] {
            assert_eq!(without_absolute_paths(text), expected);
        }
        let config = proptest::test_runner::Config {
            failure_persistence: None,
            ..proptest::test_runner::Config::with_cases(256)
        };
        let words = prop::collection::vec("[a-z.]{1,6}", 0..4);
        let names = prop::collection::vec("[A-Z]{1,6}( [A-Z]{1,6})?", 1..4);
        proptest!(config, |(before in words.clone(), names in names, after in words)| {
            let path = format!("/{}", names.join("/"));
            let text = format!("{} '{path}' {}", before.join(" "), after.join("/"));
            let shown = without_absolute_paths(&text);
            prop_assert!(!shown.contains(|c: char| c.is_ascii_uppercase()), "{}", shown);
            prop_assert_eq!(
                shown,
                format!("{} '<path>' {}", before.join(" "), after.join("/"))
            );
        });
    }

    /// A project `init` set up, without a `devflow.toml`: `develop` is checked out and
    /// clean, has the config and every ignore rule, and is level with `origin/develop`.
    /// `main` holds the same, for the rows that take `develop` away.
    fn set_up_project() -> tempfile::TempDir {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        crate::test_support::init_repo(root);
        commit_only(root, &[(CONFIG_PATH, "{}"), (".gitignore", ALL_LINES)]);
        git(root, &["branch", "-f", "main", "develop"]);
        level_with_origin(root);
        repo
    }

    /// Make `origin/develop` what `develop` is, as a push would.
    fn level_with_origin(root: &Path) {
        let (origin, local) = ("refs/remotes/origin/develop", "refs/heads/develop");
        git(root, &["update-ref", origin, local]);
    }

    /// Commit the removal of `develop`'s planning config.
    fn drop_config(root: &Path) {
        git(root, &["rm", "-q", CONFIG_PATH]);
        git(root, &["commit", "-q", "-m", "no config"]);
        level_with_origin(root);
    }

    /// Delete the local `develop`.
    fn drop_develop(root: &Path) {
        git(root, &["checkout", "-q", "main"]);
        git(root, &["branch", "-q", "-D", "develop"]);
    }

    fn write_settings(root: &Path, text: &str) {
        std::fs::write(root.join(DEVFLOW_TOML), text).unwrap();
    }

    /// Run the test `$name` in a child whose `DEVFLOW_BASE_BRANCH` is empty, which
    /// `config::base_branch` reads as unset, and return from it in this process.
    macro_rules! without_a_base_in_the_environment {
        ($name:expr) => {
            if !devflow_core::test_support::in_child_test($name) {
                let path_dir = crate::test_support::agent_free_git_only_path_dir();
                let output = crate::test_support::run_hermetic_test_in_child(
                    $name,
                    path_dir.path(),
                    &[("DEVFLOW_BASE_BRANCH", std::ffi::OsStr::new(""))],
                );
                devflow_core::test_support::assert_child_ran_exactly_one_passing_test(
                    &output, $name,
                );
                return;
            }
        };
    }

    const BASE: &str = "base branch";
    const SETTINGS: &str = "devflow.toml";
    const RULES: &str = "ignore rules";
    const AHEAD: &str = "unpushed commits";
    const CLEAN: &str = "clean checkout";

    /// One broken setup, and what `doctor` must say about it.
    struct Broken {
        name: &'static str,
        break_it: fn(&Path),
        /// The checks that fail, each with the repair below.
        fails: &'static [&'static str],
        severity: Severity,
        read_from: &'static str,
        repair: &'static str,
    }

    /// D-09: each check fails when its own thing is broken and only then, says which branch
    /// or checkout it read, and names a repair that fits.
    #[test]
    fn each_setup_check_fails_alone() {
        without_a_base_in_the_environment!("setup::tests::each_setup_check_fails_alone");
        const DEVELOP: &str = "branch `develop`";
        const CHECKOUT: &str = "the primary checkout";
        const CORRECT_CONFIG: &str = "correct `.planning/config.json` on `develop`, which must \
                                      hold a JSON object, and commit it there";
        const SET_ANOTHER: &str = "set `base_branch` in devflow.toml to the branch that holds \
                                   the planning files, or remove that line and run `devflow init`";
        const SET_ANOTHER_OR_CORRECT: &str = "set `base_branch` in devflow.toml to the branch that holds the planning files, or \
             remove that line and run `devflow init`, or correct `.planning/config.json` on \
             `develop`, which must hold a JSON object, and commit it there";
        let problem = Severity::Problem;
        let warn = Severity::Warn;
        let rows = [
            Broken {
                name: "the default develop lacks the config",
                break_it: drop_config,
                fails: &[BASE],
                severity: problem,
                read_from: DEVELOP,
                repair: "run `devflow init`",
            },
            Broken {
                name: "there is no develop",
                break_it: |root| {
                    drop_develop(root);
                    git(root, &["update-ref", "-d", "refs/remotes/origin/develop"]);
                },
                fails: &[BASE],
                severity: problem,
                read_from: DEVELOP,
                repair: "run `devflow init`",
            },
            Broken {
                name: "only origin has develop",
                break_it: drop_develop,
                fails: &[BASE],
                severity: problem,
                read_from: DEVELOP,
                repair: "run `git branch develop refs/remotes/origin/develop`",
            },
            Broken {
                name: "develop's config is not an object",
                break_it: |root| {
                    commit_config(root, "[]");
                    level_with_origin(root);
                },
                fails: &[BASE],
                severity: problem,
                read_from: DEVELOP,
                repair: CORRECT_CONFIG,
            },
            Broken {
                name: "a set develop lacks the config",
                break_it: |root| {
                    drop_config(root);
                    write_settings(root, "base_branch = \"develop\"\n");
                },
                fails: &[BASE],
                severity: problem,
                read_from: DEVELOP,
                repair: SET_ANOTHER_OR_CORRECT,
            },
            Broken {
                name: "a set branch exists nowhere",
                break_it: |root| write_settings(root, "base_branch = \"trunk\"\n"),
                fails: &[BASE],
                severity: problem,
                read_from: "branch `trunk`",
                repair: SET_ANOTHER,
            },
            Broken {
                name: "main is set",
                break_it: |root| write_settings(root, "base_branch = \"main\"\n"),
                fails: &[BASE],
                severity: problem,
                read_from: CHECKOUT,
                repair: SET_ANOTHER,
            },
            Broken {
                name: "devflow.toml is broken text",
                break_it: |root| write_settings(root, "base_branch = \"dev\nx"),
                fails: &[BASE, SETTINGS],
                severity: problem,
                read_from: CHECKOUT,
                repair: "correct devflow.toml",
            },
            Broken {
                name: "devflow.toml has a wrong-typed key",
                break_it: |root| write_settings(root, "capture_retention = \"5\"\n"),
                fails: &[BASE, SETTINGS],
                severity: problem,
                read_from: CHECKOUT,
                repair: "correct devflow.toml",
            },
            Broken {
                name: "the base lacks a rule",
                break_it: |root| {
                    let rules = ALL_LINES.replace(".worktrees/\n", "");
                    commit_only(root, &[(CONFIG_PATH, "{}"), (".gitignore", &rules)]);
                    level_with_origin(root);
                },
                fails: &[RULES],
                severity: problem,
                read_from: DEVELOP,
                repair: "run `devflow init`",
            },
            Broken {
                name: "the base tracks a derived file",
                break_it: |root| {
                    std::fs::write(root.join(".planning/state.json"), "{}").unwrap();
                    git(root, &["add", "-f", ".planning/state.json"]);
                    git(root, &["commit", "-q", "-m", "state"]);
                    level_with_origin(root);
                },
                fails: &[RULES],
                severity: problem,
                read_from: DEVELOP,
                repair: "on `develop`, run `git rm --cached .planning/state.json` and commit",
            },
            Broken {
                name: "the base is ahead of origin",
                break_it: |root| git(root, &["commit", "-q", "--allow-empty", "-m", "ahead"]),
                fails: &[AHEAD],
                severity: warn,
                read_from: DEVELOP,
                repair: "run `git push origin refs/heads/develop`",
            },
            Broken {
                name: "the base is behind origin",
                break_it: |root| {
                    git(root, &["commit", "-q", "--allow-empty", "-m", "theirs"]);
                    level_with_origin(root);
                    git(root, &["reset", "-q", "--hard", "HEAD~1"]);
                },
                fails: &[AHEAD],
                severity: warn,
                read_from: DEVELOP,
                repair: "run `git merge --ff-only refs/remotes/origin/develop`",
            },
            Broken {
                name: "the base has diverged from origin",
                break_it: |root| {
                    git(root, &["commit", "-q", "--allow-empty", "-m", "theirs"]);
                    level_with_origin(root);
                    git(root, &["reset", "-q", "--hard", "HEAD~1"]);
                    git(root, &["commit", "-q", "--allow-empty", "-m", "ours"]);
                },
                fails: &[AHEAD],
                severity: warn,
                read_from: DEVELOP,
                repair: "run `git merge refs/remotes/origin/develop`, then run `git push origin \
                         refs/heads/develop`",
            },
            Broken {
                name: "the checkout is dirty",
                break_it: |root| std::fs::write(root.join("new.txt"), "").unwrap(),
                fails: &[CLEAN],
                severity: warn,
                read_from: CHECKOUT,
                repair: "commit or remove the changes",
            },
        ];

        let whole = set_up_project();
        for finding in setup_findings(whole.path()).unwrap() {
            assert_eq!(finding.severity, Severity::Ok, "set up: {finding:?}");
            assert_eq!(finding.repair, None, "set up: {finding:?}");
        }
        for row in rows {
            let repo = set_up_project();
            let root = repo.path();
            (row.break_it)(root);
            let findings = setup_findings(root).unwrap();
            let checks: Vec<_> = findings.iter().map(|f| f.check).collect();
            assert_eq!(
                checks,
                [BASE, SETTINGS, RULES, AHEAD, CLEAN],
                "{}",
                row.name
            );
            for finding in &findings {
                let shown = format!("{}: {finding:?}", row.name);
                assert!(!shown.contains(root.to_str().unwrap()), "{shown}");
                if row.fails.contains(&finding.check) {
                    assert_eq!(finding.severity, row.severity, "{shown}");
                    assert_eq!(finding.read_from, row.read_from, "{shown}");
                    assert_eq!(finding.repair.as_deref(), Some(row.repair), "{shown}");
                } else {
                    let skipped = finding.severity == Severity::Info
                        && finding.detail.starts_with("not checked");
                    assert!(finding.severity == Severity::Ok || skipped, "{shown}");
                    assert_eq!(finding.repair, None, "{shown}");
                }
            }
        }
    }

    /// IN-83: the checkout check leaves out exactly the untracked files that the base's own
    /// rules cover, whatever branch is checked out. A change of a tracked file always counts.
    #[test]
    fn what_the_bases_rules_cover_is_not_uncommitted() {
        let repo = set_up_project();
        let root = repo.path();
        git(root, &["switch", "-q", "-c", "topic"]);
        git(root, &["rm", "-q", "--cached", ".gitignore"]);
        git(root, &["commit", "-q", "-m", "no rules"]);
        std::fs::remove_file(root.join(".gitignore")).unwrap();
        write_settings(root, "");
        let count = |base| {
            let finding = check_checkout(root, base);
            let count = finding.detail.split(' ').next().unwrap();
            count.parse::<usize>().unwrap_or(0)
        };
        assert_eq!(count(Some("develop")), 0);
        assert_eq!(count(Some("topic")), 1, "topic has no rules");
        assert_eq!(count(None), 1, "no base is known");
        std::fs::write(root.join("new.txt"), "").unwrap();
        assert_eq!(count(Some("develop")), 1);
        std::fs::remove_file(root.join("new.txt")).unwrap();

        // Tracked here, so its change is one, whatever the rules say.
        git(root, &["add", "-f", DEVFLOW_TOML]);
        assert_eq!(count(Some("develop")), 1);
        git(root, &["commit", "-q", "-m", "settings"]);
        assert_eq!(count(Some("develop")), 0);

        // A base that tracks the file does not ignore it, and git would not switch to it.
        git(root, &["branch", "tracks"]);
        git(root, &["rm", "-q", "--cached", DEVFLOW_TOML]);
        git(root, &["commit", "-q", "-m", "no settings"]);
        assert_eq!(count(Some("tracks")), 1);
        assert_eq!(count(Some("develop")), 0);
    }

    /// The order of check 1's repairs where more than one could apply, and the settings a
    /// broken row of the table above does not reach.
    #[test]
    fn the_repair_that_works_comes_first() {
        without_a_base_in_the_environment!("setup::tests::the_repair_that_works_comes_first");
        let repair_of = |check: &str, root: &Path| {
            let findings = setup_findings(root).unwrap();
            let found = findings.into_iter().find(|f| f.check == check);
            let found = found.unwrap_or_else(|| panic!("no {check} check"));
            assert_ne!(found.severity, Severity::Ok, "{found:?}");
            found.repair.unwrap()
        };

        let repo = set_up_project();
        let root = repo.path();
        git(
            root,
            &["update-ref", "refs/remotes/origin/trunk", "develop"],
        );
        git(root, &["update-ref", "refs/remotes/origin/HEAD", "develop"]);
        write_settings(root, "base_branch = \"trunk\"\n");
        assert_eq!(
            repair_of(BASE, root),
            "run `git branch trunk refs/remotes/origin/trunk`"
        );
        write_settings(root, "base_branch = \"HEAD\"\n");
        assert!(
            repair_of(BASE, root).starts_with("set `base_branch` in devflow.toml"),
            "git makes no branch named HEAD"
        );

        // A file that is no text: the resolver falls back to `develop`, which is not here.
        std::fs::write(root.join(DEVFLOW_TOML), b"\xff\xfe").unwrap();
        assert_eq!(repair_of(SETTINGS, root), "correct devflow.toml");
        drop_config(root);
        assert_eq!(repair_of(BASE, root), "correct devflow.toml");
        drop_develop(root);
        assert_eq!(repair_of(BASE, root), "correct devflow.toml");

        let repo = set_up_project();
        let root = repo.path();
        commit_only(
            root,
            &[
                (CONFIG_PATH, "{}"),
                (".gsd/a b", ""),
                (".planning/state.json", "{}"),
            ],
        );
        assert_eq!(
            repair_of(RULES, root),
            "on `develop`, run `git rm -r --cached .planning/state.json .gsd` and commit, then \
             run `devflow init`",
            "init refuses while a derived file is tracked"
        );
    }

    /// The git commands in the repairs do what the repair is for. `origin` is a real
    /// repository, so the push is one too.
    #[test]
    fn the_git_repairs_clear_their_finding() {
        without_a_base_in_the_environment!("setup::tests::the_git_repairs_clear_their_finding");
        let origin = tempfile::tempdir().unwrap();
        git(origin.path(), &["init", "-q", "--bare"]);
        let repo = set_up_project();
        let root = repo.path();
        let url = origin.path().to_str().unwrap();
        git(root, &["remote", "add", "origin", url]);
        git(root, &["push", "-q", "origin", "develop"]);
        let find = |check: &str| {
            let findings = setup_findings(root).unwrap();
            findings.into_iter().find(|f| f.check == check).unwrap()
        };
        let run_repair_of = |check: &str| {
            let repair = find(check).repair.expect("a repair");
            let command = repair.split('`').find(|part| part.starts_with("git "));
            let words: Vec<_> = command.expect("a command").split(' ').skip(1).collect();
            git(root, &words);
        };

        commit_only(
            root,
            &[
                (CONFIG_PATH, "{}"),
                (".gitignore", ALL_LINES),
                (".gsd/a b", ""),
                (".planning/state.json", "{}"),
            ],
        );
        run_repair_of(RULES);
        git(root, &["commit", "-q", "-m", "untrack"]);
        assert_eq!(find(RULES).severity, Severity::Ok, "{:?}", find(RULES));

        assert_eq!(find(AHEAD).severity, Severity::Warn);
        run_repair_of(AHEAD);
        assert_eq!(find(AHEAD).severity, Severity::Ok, "{:?}", find(AHEAD));

        drop_develop(root);
        run_repair_of(BASE);
        assert_eq!(find(BASE).severity, Severity::Ok, "{:?}", find(BASE));
    }

    /// T-az5-04 (#658): the git commands `init` and `doctor` name for the base do their job
    /// beside tags `develop` and `origin/develop` on an old commit, one of them at origin
    /// too. Git reads a short name as such a tag, and then it refuses, or merges nothing and
    /// reports success.
    #[test]
    fn printed_setup_repairs_work_beside_tags_of_the_same_name() {
        const TRACKING: &str = "refs/remotes/origin/develop";
        const LOCAL: &str = "refs/heads/develop";
        let origin = tempfile::tempdir().unwrap();
        git(origin.path(), &["init", "-q", "--bare"]);
        let repo = set_up_project();
        let root = repo.path();
        let url = origin.path().to_str().unwrap();
        git(root, &["remote", "add", "origin", url]);
        for tag in ["refs/tags/develop", "refs/tags/origin/develop"] {
            git(root, &["update-ref", tag, LOCAL]);
        }
        git(root, &["push", "-q", "origin", LOCAL, "refs/tags/develop"]);
        let commit = |message: &str| {
            git(root, &["commit", "-q", "--allow-empty", "-m", message]);
        };
        let at = |dir: &Path, rev: &str| {
            let id = git_read(dir, &["rev-parse", "--verify", rev]).unwrap();
            String::from_utf8(id).unwrap()
        };
        let mut wrong = Vec::new();
        // The commands in `text`, run by a shell as they are printed.
        let mut follow = |text: &str| {
            let named = text.split('`').skip(1).step_by(2);
            for command in named.filter(|part| part.starts_with("git ")) {
                let out = devflow_core::git::hermetic_command("sh", root)
                    .args(["-c", command])
                    .env("GIT_EDITOR", "true")
                    .output()
                    .unwrap();
                if !out.status.success() {
                    let said = String::from_utf8_lossy(&out.stderr);
                    wrong.push(format!("`{command}` failed: {said}"));
                }
            }
        };

        // Ahead: the push.
        commit("ours");
        follow(&check_unpushed(root, "develop").repair.unwrap());
        let pushed = at(origin.path(), LOCAL) == at(root, LOCAL);

        // Behind, and then diverged: the merge, as `init` and `doctor` name it.
        let mut merged = Vec::new();
        for diverged in [false, true] {
            commit("theirs");
            level_with_origin(root);
            git(root, &["reset", "-q", "--hard", "HEAD~1"]);
            if diverged {
                commit("ours too");
            }
            follow(&merge_from_origin(root, "develop", DOCTOR).unwrap().unwrap());
            let standing = standing_to_origin(root, "develop").unwrap().unwrap();
            merged.push(standing.behind == 0);
        }

        // Only at origin: the branch.
        drop_develop(root);
        follow(&format!(
            "`{}`",
            branch_from_origin(root, "develop").unwrap()
        ));
        let made = ref_exists(root, &Revision::local_branch("develop"))
            && at(root, LOCAL) == at(root, TRACKING);

        let done = (pushed, merged, made);
        assert_eq!(done, (true, vec![true, true], true), "{}", wrong.join("\n"));
        assert_eq!(wrong, [""; 0]);
    }

    /// WR-83 of #662, over every pair of files that can come in: the words about the file say
    /// which base it names exactly when it names one and what replaces it would make the base
    /// another, or cannot be read. A file that names none changes no base.
    #[test]
    fn the_base_a_moved_devflow_toml_names_is_said_exactly_when_it_is_lost() {
        const NOTE: &str = "yours names the base";
        // What each file's text makes the base: `None` where it cannot be known.
        let files = [
            ("capture_retention = 7\n", Some("develop")),
            ("base_branch = \"develop\"\n", Some("develop")),
            ("base_branch = \"trunk\"\n", Some("trunk")),
            ("base_branch = \"wip;$x\"\n", Some("wip;$x")),
            ("base_branch = [\n", None),
        ];
        let project = set_up_project();
        let root = project.path();
        std::fs::write(root.join(".git/info/exclude"), "devflow.toml\n").unwrap();
        let branch = |number: usize| format!("theirs-{number}");
        for (number, (theirs, _)) in files.iter().enumerate() {
            git(root, &["switch", "-q", "-c", &branch(number), "develop"]);
            write_settings(root, theirs);
            git(root, &["add", "-f", "devflow.toml"]);
            git(root, &["commit", "-q", "-m", "theirs"]);
        }
        git(root, &["switch", "-q", "develop"]);
        let revisions: Vec<_> = (0..files.len())
            .map(|number| Revision::local_branch(&branch(number)))
            .collect();

        for (mine, my_base) in files {
            write_settings(root, mine);
            let names_one = my_base.filter(|_| mine.contains("base_branch"));
            for (first, (_, one)) in files.iter().enumerate() {
                for (second, (_, other)) in files.iter().enumerate() {
                    let incoming = [revisions[first].clone(), revisions[second].clone()];
                    let text = settings_aside(root, "here", &incoming).unwrap();
                    let lost = names_one.filter(|_| *one != my_base || *other != my_base);
                    let case = format!("{mine:?} for {one:?} and {other:?}: {text}");
                    assert_eq!(text.contains(NOTE), lost.is_some(), "{case}");
                    if let Some(base) = lost {
                        let flag = format!("`--base {}`", shell_word(base));
                        assert!(text.contains(&flag), "{case}");
                    }
                }
            }
        }
    }

    /// The invariant of #659 B, over every state: a text that names a merge says to move
    /// `devflow.toml` aside exactly when it is untracked where the merge runs and the incoming
    /// commit has one. Without those words the merge leaves the operator's bytes as they are, a
    /// tracked file's uncommitted edit included. With them the merge refuses or replaces what is
    /// there.
    #[test]
    fn an_untracked_devflow_toml_is_named_exactly_when_git_would_replace_it() {
        const MINE: &str = "capture_retention = 7\n";
        let states = [
            "nothing",
            "ignored",
            "untracked",
            "tracked",
            "link",
            "directory",
        ];
        for (state, incoming, diverged) in states.into_iter().flat_map(|state| {
            let rest = [(false, false), (false, true), (true, false), (true, true)];
            rest.map(|(incoming, diverged)| (state, incoming, diverged))
        }) {
            let case = format!("{state}, incoming has one: {incoming}, diverged: {diverged}");
            let repo = tempfile::tempdir().unwrap();
            let elsewhere = tempfile::tempdir().unwrap();
            let root = repo.path();
            crate::test_support::init_repo(root);
            let commit = |path: &str, text: &str| {
                std::fs::write(root.join(path), text).unwrap();
                git(root, &["add", "-f", path]);
                git(root, &["commit", "-q", "-m", path]);
            };
            if state == "tracked" {
                commit(DEVFLOW_TOML, "capture_retention = 1\n");
            }
            git(root, &["branch", "-q", "ours"]);
            commit("theirs.txt", "theirs\n");
            if incoming {
                commit(DEVFLOW_TOML, "capture_retention = 3\n");
            } else if state == "tracked" {
                git(root, &["rm", "-q", DEVFLOW_TOML]);
                git(root, &["commit", "-q", "-m", "gone"]);
            }
            level_with_origin(root);
            git(root, &["reset", "-q", "--hard", "ours"]);
            if diverged {
                commit("ours.txt", "ours\n");
            }
            let file = root.join(DEVFLOW_TOML);
            match state {
                "nothing" => {}
                "link" => {
                    let target = elsewhere.path().join("mine.toml");
                    std::fs::write(&target, MINE).unwrap();
                    std::os::unix::fs::symlink(target, &file).unwrap();
                }
                "directory" => {
                    std::fs::create_dir(&file).unwrap();
                    std::fs::write(file.join("mine"), MINE).unwrap();
                }
                _ => std::fs::write(&file, MINE).unwrap(),
            }
            if ["ignored", "link", "directory"].contains(&state) {
                std::fs::write(root.join(".git/info/exclude"), "devflow.toml\n").unwrap();
            }
            let here = || match state {
                "link" => format!("{:?}", std::fs::read_link(&file).ok()),
                "directory" => format!("{:?}", std::fs::read(file.join("mine")).ok()),
                _ => format!("{:?}", std::fs::read(&file).ok()),
            };
            let before = here();

            let text = merge_from_origin(root, "develop", DOCTOR).unwrap().unwrap();
            let named = text.contains("move `devflow.toml` out of the project's directory");
            let merge = text.split('`').find(|part| part.starts_with("git merge "));
            let words: Vec<_> = merge.unwrap().split(' ').skip(1).collect();
            let out = devflow_core::test_support::git_command(root)
                .args(words)
                .env("GIT_EDITOR", "true")
                .output()
                .unwrap();
            let kept = here() == before;
            // With nothing there, the file the merge brings replaces none.
            let replaces = state != "nothing" && (!kept || !out.status.success());
            let is_untracked = !["nothing", "tracked"].contains(&state);
            if named {
                assert!(replaces, "{case}: git left it alone: {out:?}");
            } else {
                assert!(
                    kept || state == "nothing",
                    "{case}: lost without a word: {text}"
                );
            }
            assert_eq!(named, is_untracked && incoming, "{case}: {text}");
        }
    }

    /// A project that was never pushed has nothing to compare with, and says so. A tag with
    /// the base's name changes no count.
    #[test]
    fn the_standing_to_origin_counts_both_ways() {
        let repo = set_up_project();
        let root = repo.path();
        let stands = |ahead, behind| Ok(Some(Standing { ahead, behind }));
        // The message keeps the commits of the two sides apart, whatever the clock says.
        let commit_twice = |message| {
            for _ in 0..2 {
                git(root, &["commit", "-q", "--allow-empty", "-m", message]);
            }
        };
        assert_eq!(standing_to_origin(root, "develop"), stands(0, 0));
        commit_twice("theirs");
        git(root, &["tag", "develop", "develop~2"]);
        assert_eq!(standing_to_origin(root, "develop"), stands(2, 0));
        level_with_origin(root);
        git(root, &["reset", "-q", "--hard", "refs/heads/develop~2"]);
        assert_eq!(standing_to_origin(root, "develop"), stands(0, 2));
        commit_twice("ours");
        git(root, &["reset", "-q", "--hard", "HEAD~1"]);
        assert_eq!(standing_to_origin(root, "develop"), stands(1, 2));

        git(root, &["update-ref", "-d", "refs/remotes/origin/develop"]);
        assert_eq!(standing_to_origin(root, "develop"), Ok(None));
        assert_eq!(check_unpushed(root, "develop").severity, Severity::Ok);

        level_with_origin(root);
        git(root, &["update-ref", "refs/remotes/origin/trunk", "main"]);
        let trunk = standing_to_origin(root, "trunk");
        assert_eq!(trunk, Ok(None), "only origin has it");
    }

    /// WR-51, for any counts, name and holder: a merge is named exactly when origin has
    /// commits the base lacks, it only goes forward exactly when the base has none of its
    /// own, it names origin's branch by its full ref (#658), and the shell reads the names in
    /// it as one word each. For a base named `@` that no worktree has, no checkout or switch is
    /// named, and a command only while nothing is lost by moving the base (#659).
    #[test]
    fn a_merge_is_named_exactly_when_the_base_is_behind() {
        let config = proptest::test_runner::Config {
            failure_persistence: None,
            ..proptest::test_runner::Config::with_cases(256)
        };
        let holder = prop_oneof![
            Just(BaseHolder::Nowhere),
            Just(BaseHolder::Elsewhere),
            Just(BaseHolder::Gone),
            Just(BaseHolder::UnderRoot(".".into())),
            "[a-z ;$]{1,8}".prop_map(|path| BaseHolder::UnderRoot(path.into())),
        ];
        // `@` is the one name git makes a branch of and does not switch to (#659).
        let base = prop_oneof![1 => Just("@".to_string()), 3 => "[a-z;$&]{1,8}"];
        proptest!(config, |(ahead in 0..3usize, behind in 0..3usize, base in base,
                            holder in holder)| {
            let step = merge_step(&base, Standing { ahead, behind }, &holder, None);
            prop_assert_eq!(step.is_some(), behind > 0);
            let to_switch = [BaseHolder::Nowhere, BaseHolder::Gone].contains(&holder);
            if let Some(step) = step.as_ref().filter(|_| base == "@" && to_switch) {
                prop_assert!(!step.contains("git switch") && !step.contains("git checkout"));
                prop_assert!(!step.contains("git merge") && !step.contains("push"), "{}", step);
                let moves = step.contains("`git branch -f '@' 'refs/remotes/origin/@'`");
                prop_assert_eq!(moves, ahead == 0, "{}", step);
                let prunes = step.contains("`git worktree prune`");
                prop_assert_eq!(prunes, holder == BaseHolder::Gone, "{}", step);
            } else if let Some(step) = step {
                let origin = shell_word(&format!("refs/remotes/origin/{base}"));
                prop_assert_eq!(step.contains(" --ff-only "), ahead == 0, "{}", step);
                prop_assert!(step.contains(&format!(" {origin}`")), "{}", step);
                prop_assert!(!step.contains("push"), "{}", step);
                let switch = format!("`git switch {}`", shell_word(&base));
                prop_assert_eq!(step.contains(&switch), to_switch, "{}", step);
                let prunes = step.contains("`git worktree prune`");
                prop_assert_eq!(prunes, holder == BaseHolder::Gone, "{}", step);
            }
        });
    }

    /// Outside a repository there is no setup section. A git that cannot run is not that
    /// answer: it is a failed check.
    #[test]
    fn a_git_that_cannot_run_is_a_finding() {
        const NAME: &str = "setup::tests::a_git_that_cannot_run_is_a_finding";
        let plain = tempfile::tempdir().unwrap();
        if !devflow_core::test_support::in_child_test(NAME) {
            assert_eq!(setup_findings(plain.path()), None);
            let empty = tempfile::tempdir().unwrap();
            let output = crate::test_support::run_hermetic_test_in_child(NAME, empty.path(), &[]);
            devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
            return;
        }
        let findings = setup_findings(plain.path()).expect("a section");
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].severity, Severity::Problem);
        assert!(
            findings[0].detail.contains("git could not be run"),
            "{findings:?}"
        );
    }
}
