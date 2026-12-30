//! Git-flow operations implemented with plain `git` commands.

use crate::config::GitFlowConfig;
use crate::phase_id::PhaseId;
use std::path::{Path, PathBuf};
use std::process::Command;
use tracing::{debug, info, warn};

/// Errors produced by git-flow operations.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    /// Spawning git failed.
    #[error("failed to execute git: {0}")]
    Io(#[from] std::io::Error),
    /// Git returned a non-success status.
    #[error("git command failed: {0}")]
    Command(String),
}

/// Git's own list of repository-local environment variables, as reported by
/// `git rev-parse --local-env-vars` (15 entries on git 2.55).
///
/// Kept as a constant rather than shelled out per call so building a command
/// stays free of process spawns; `local_env_vars_match_git` asserts it still
/// agrees with the installed git, so a version that adds one fails loudly
/// instead of silently reopening the hole.
pub const REPO_LOCAL_GIT_VARS: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// Variables that are not repository-local — and so absent from
/// `--local-env-vars` — but still redirect where git reads or writes.
///
/// `GIT_CEILING_DIRECTORIES` is included for completeness rather than
/// because a live path needs it (27-REVIEW WR-02): every production call
/// site passes an explicit `current_dir` that is already a repository root,
/// so git's upward discovery — the only thing this variable constrains —
/// never runs. Scrubbing an unset variable costs nothing, and including it
/// means no future call site that *does* rely on discovery has to
/// rediscover the reasoning.
pub const ALSO_REDIRECTING_GIT_VARS: &[&str] = &[
    "GIT_NAMESPACE",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    "GIT_CEILING_DIRECTORIES",
];

/// A `git` command pinned to `repo` **and** stripped of every inherited
/// variable that could redirect it somewhere else.
///
/// Use this for every production git invocation instead of building
/// `Command::new("git")` directly. `GIT_EXEC_PATH` is deliberately left
/// alone: it only locates git's own helper binaries and cannot change
/// which repository git acts on.
///
/// Clearing `GIT_CONFIG_COUNT` is sufficient to neutralize any inherited
/// `GIT_CONFIG_KEY_n`/`GIT_CONFIG_VALUE_n` pair — git only reads those when
/// the count is set — so they need no separate sweep.
pub fn git_command(repo: &Path) -> Command {
    hermetic_command("git", repo)
}

/// As [`git_command`], for a program that is not `git` itself but will
/// shell out to it — `cargo`, whose build scripts invoke `git`, is the
/// motivating case. The redirecting variables are inherited all the way
/// down a process tree, so scrubbing only the direct `git` calls would
/// leave that path open.
///
/// The scrub is unconditional: there is no bypass parameter, no
/// environment variable, and no config lookup that can turn it back on.
/// There is no legitimate reason a DevFlow-issued command should silently
/// redirect via an inherited variable — an operator who wants DevFlow to
/// act on a different repository passes it a different path (D-01).
pub fn hermetic_command(program: &str, dir: &Path) -> Command {
    hermetic_command_at(Path::new(program), dir)
}

/// As [`hermetic_command`], for a program named by a path rather than a
/// UTF-8 string: the GSD launcher found under the operator's home
/// (`gsd_reader`). A path without a separator still resolves through `PATH`,
/// exactly as [`hermetic_command`]'s `&str` does, so the two build the same
/// command for the same program.
pub(crate) fn hermetic_command_at(program: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(dir);
    scrub_git_redirects(&mut cmd);
    cmd
}

/// Removes every inherited variable in [`REPO_LOCAL_GIT_VARS`] and
/// [`ALSO_REDIRECTING_GIT_VARS`] from `cmd`: the one scrub list for every
/// spawn that can reach git, whether DevFlow's own git calls or an
/// operator-configured shell command (the gate notify hook, external
/// verification) that may run git itself (D-39.3, #252).
///
/// It sets no working directory, so each caller keeps its own.
pub(crate) fn scrub_git_redirects(cmd: &mut Command) -> &mut Command {
    for var in REPO_LOCAL_GIT_VARS.iter().chain(ALSO_REDIRECTING_GIT_VARS) {
        cmd.env_remove(var);
    }
    cmd
}

/// A git revision that names one thing, whatever tag or other ref shares a
/// branch's short name (D-14, #207).
///
/// Git reads a bare name as a tag, or as a ref directly under `refs/`, before
/// it reads it as a branch, and `@` as `HEAD`. So a branch name goes to git as
/// a revision only through this type, on both sides of a range. A plain name
/// stays right where git wants a branch name: checkout, branch creation and
/// deletion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision(String);

impl Revision {
    /// The local branch `name`: `refs/heads/<name>`.
    pub fn local_branch(name: &str) -> Self {
        Self(format!("refs/heads/{name}"))
    }

    /// The last fetched state of the branch `name` at `origin`:
    /// `refs/remotes/origin/<name>`.
    pub fn origin_branch(name: &str) -> Self {
        Self(format!("refs/remotes/origin/{name}"))
    }

    /// A commit, by the full object id git printed. Operator text never goes
    /// here: a branch name passed as a commit is the bare name this type
    /// exists to rule out (#207).
    pub fn commit(id: &str) -> Self {
        Self(id.to_string())
    }

    /// The text to pass to git.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The range `<self>..<tip>`: the commits `tip` has and `self` does not.
    pub fn range_to(&self, tip: &Revision) -> String {
        format!("{self}..{tip}")
    }
}

impl std::fmt::Display for Revision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Repository helper bound to a project root.
#[derive(Debug, Clone)]
pub struct GitFlow {
    root: PathBuf,
    config: GitFlowConfig,
}

/// Summary of a feature branch for `devflow status`'s open-branch list.
#[derive(Debug, Clone)]
pub struct BranchInfo {
    /// Branch name (e.g. "feature/phase-05").
    pub name: String,
    /// Number of commits this branch has that develop doesn't.
    pub ahead: usize,
    /// Number of commits develop has that this branch doesn't.
    pub behind: usize,
    /// ISO-8601 date of the last commit on this branch.
    pub last_commit: String,
}

impl GitFlow {
    /// Create a git-flow helper for a project root, using the hardcoded
    /// git-flow constants (`main`, `develop`, `feature/`).
    ///
    /// Behaviourally unchanged since before 45-01, deliberately: library
    /// callers with no project context keep the defaults. When the caller
    /// DOES have a project root and the operation touches the trunk, prefer
    /// [`Self::for_project`], which resolves `develop` from the project's
    /// `base_branch` configuration (D-01 / AUTO-01). This constructor is
    /// still correct for trunk-irrelevant work such as `commit_path`.
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
            config: GitFlowConfig::default(),
        }
    }

    /// Create a git-flow helper with an explicitly supplied branch model.
    ///
    /// The constructor for a caller with a resolved branch model, so every
    /// git operation it runs uses that model instead of a silent default.
    pub fn with_config(root: impl AsRef<Path>, config: GitFlowConfig) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
            config,
        }
    }

    /// Create a git-flow helper whose trunk is resolved from the project's
    /// configuration (`base_branch` / `DEVFLOW_BASE_BRANCH`), falling back to
    /// the built-in constants when nothing is configured.
    pub fn for_project(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        let config = crate::config::git_flow_for_project(root);
        Self::with_config(root, config)
    }

    /// Create a feature branch from the develop branch.
    ///
    /// Returns an error if the branch already exists (use
    /// [`Self::feature_start_force`] to overwrite).
    pub fn feature_start(&self, phase: PhaseId) -> Result<String, GitError> {
        let branch = format!("{}phase-{}", self.config.feature_prefix, phase.padded());
        info!("creating feature branch: {branch}");
        self.git(["checkout", &self.config.develop])?;
        let base = Revision::local_branch(&self.config.develop);
        self.git(["checkout", "-b", &branch, base.as_str()])?;
        Ok(branch)
    }

    /// Create a feature branch at `start` and check it out, in one step.
    ///
    /// Unlike [`Self::feature_start`] this never checks the base out, so it
    /// works while a linked worktree holds the base (D-13.2). Returns an error
    /// if the branch already exists.
    ///
    /// Also an error, and nothing changes, when `start` tracks a file that is
    /// here but ignored: `--no-overwrite-ignore` keeps the operator's file,
    /// which git replaces without a word by default (#658).
    pub fn feature_start_at(&self, phase: PhaseId, start: &Revision) -> Result<String, GitError> {
        let branch = format!("{}phase-{}", self.config.feature_prefix, phase.padded());
        info!("creating feature branch: {branch} at {start}");
        self.git([
            "checkout",
            "--no-overwrite-ignore",
            "-b",
            &branch,
            start.as_str(),
        ])?;
        Ok(branch)
    }

    /// The commit the local branch `name` points to now (D-13.1).
    ///
    /// A run resolves its base once and uses this one commit from then on, so a
    /// base that moves meanwhile changes nothing. A name that is no local branch
    /// is an error naming it, also when a tag has that name.
    pub fn resolve_local_branch(&self, name: &str) -> Result<Revision, GitError> {
        let commit = format!("{}^{{commit}}", Revision::local_branch(name));
        let output = git_command(&self.root)
            .args(["rev-parse", "--verify", "--quiet", &commit])
            .output()?;
        let id = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !output.status.success() || id.is_empty() {
            return Err(GitError::Command(format!(
                "cannot resolve the local branch `{name}` to a commit: {}",
                stderr_or_status(&output)
            )));
        }
        Ok(Revision::commit(&id))
    }

    /// Create or reset a feature branch, overwriting it if it already exists.
    pub fn feature_start_force(&self, phase: PhaseId) -> Result<String, GitError> {
        let branch = format!("{}phase-{}", self.config.feature_prefix, phase.padded());
        warn!("force-creating feature branch: {branch}");
        self.git(["checkout", &self.config.develop])?;
        let base = Revision::local_branch(&self.config.develop);
        self.git(["checkout", "-B", &branch, base.as_str()])?;
        Ok(branch)
    }

    /// Merge a feature branch into develop without deleting it.
    ///
    /// Default DevFlow runs keep the feature branch checked out in a linked
    /// worktree, so deletion belongs to the later best-effort cleanup hook.
    pub fn merge_feature_into_develop(&self, phase: PhaseId) -> Result<String, GitError> {
        let branch = format!("{}phase-{}", self.config.feature_prefix, phase.padded());
        info!("merging feature branch: {branch}");
        self.git(["checkout", &self.config.develop])?;
        let tip = Revision::local_branch(&branch);
        // Git's own subject would quote the full ref.
        let subject = format!("Merge branch '{branch}' into {}", self.config.develop);
        self.git(["merge", "--no-ff", "-m", &subject, tip.as_str()])?;
        Ok(branch)
    }

    /// Whether a phase feature branch has nothing left to merge into develop.
    ///
    /// An absent branch is not proof of a merge. Callers must fail closed
    /// rather than treating a deleted or never-created branch as shipped.
    ///
    /// Compares the two branches and never a run's recorded fork commit
    /// (D-13.5): a fork commit is an ancestor of the branch whatever was
    /// merged.
    pub fn is_merged_into_develop(&self, phase: PhaseId) -> bool {
        let branch = format!("{}phase-{}", self.config.feature_prefix, phase.padded());
        if !self.branch_exists(&branch) {
            return false;
        }

        git_command(&self.root)
            .args([
                "merge-base",
                "--is-ancestor",
                Revision::local_branch(&branch).as_str(),
                Revision::local_branch(&self.config.develop).as_str(),
            ])
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    /// How many commits `branch` has that the trunk (`develop`, as configured)
    /// does not: `0` means every commit on it is merged into the trunk, so
    /// force-deleting it loses nothing.
    ///
    /// Takes the branch name rather than a phase, unlike
    /// [`Self::is_merged_into_develop`], so a caller can ask about the branch a
    /// worktree actually has checked out. An absent branch or trunk is an
    /// error, never `0`: callers deciding whether to delete must fail closed.
    ///
    /// Counts from the trunk and never from a run's recorded fork commit
    /// (D-13.5): a fork commit does not move, so a merge could never bring that
    /// count to `0`.
    pub fn commits_not_in_develop(&self, branch: &str) -> Result<usize, GitError> {
        let range =
            Revision::local_branch(&self.config.develop).range_to(&Revision::local_branch(branch));
        let count = self.git_output(["rev-list", "--count", &range, "--"])?;
        count.trim().parse().map_err(|err| {
            GitError::Command(format!(
                "git rev-list --count {range} printed {count:?}, not a count: {err}"
            ))
        })
    }

    /// Create an annotated-free lightweight tag at the current `HEAD`.
    ///
    /// Passes `-c tag.gpgSign=false` scoped to this invocation only — a
    /// global `tag.gpgsign=true` (common for developers who sign their own
    /// tags) otherwise forces this lightweight tag into an annotated+signed
    /// one requiring a message, which blocks on `$EDITOR` in what must be a
    /// headless, unattended flow (Phase 13 dogfood finding: VersionBump hung
    /// on a live `devflow start --mode auto` run).
    pub fn tag(&self, tag: &str) -> Result<(), GitError> {
        info!("tagging {tag}");
        self.git(["-c", "tag.gpgSign=false", "tag", tag])
    }

    /// Delete a single local branch.
    ///
    /// With `force`, uses `git branch -D` (deletes even if unmerged); otherwise
    /// `git branch -d` (refuses to delete unmerged work). Protected branches
    /// (`main`, `develop`) are never deleted.
    pub fn delete_branch(&self, branch: &str, force: bool) -> Result<(), GitError> {
        if branch == self.config.main || branch == self.config.develop {
            return Err(GitError::Command(format!(
                "refusing to delete protected branch `{branch}`"
            )));
        }
        let flag = if force { "-D" } else { "-d" };
        if force {
            warn!("force-deleting branch: {branch}");
        } else {
            info!("deleting branch: {branch}");
        }
        self.git(["branch", flag, branch])
    }

    /// Whether a local branch exists.
    pub fn branch_exists(&self, branch: &str) -> bool {
        git_command(&self.root)
            .args([
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// Check out an existing branch in the main worktree.
    ///
    /// An error, and nothing changes, when the branch tracks a file that is
    /// here but ignored: `--no-overwrite-ignore` keeps that file, which git
    /// replaces without a word by default (#658).
    pub fn checkout(&self, branch: &str) -> Result<(), GitError> {
        debug!("checking out branch: {branch}");
        self.git(["checkout", "--no-overwrite-ignore", branch])
    }

    /// Whether the repository has at least one configured remote.
    pub fn has_remote(&self) -> bool {
        self.git_output(["remote"])
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    }

    /// Push `branch` to `origin`, setting upstream.
    pub fn push(&self, branch: &str) -> Result<(), GitError> {
        info!("pushing branch: {branch}");
        self.git(["push", "-u", "origin", branch])
    }

    /// Delete local branches already merged into `develop`.
    ///
    /// WR-04 (13-REVIEW.md): passes `develop` explicitly rather than relying
    /// on `git branch --merged`'s default of "whatever HEAD currently is" —
    /// if the main checkout is ever left on a branch other than `develop`
    /// when this runs, an implicit baseline would silently prune branches
    /// merged into that other branch instead.
    ///
    /// Deletion uses `-D`, not `-d`: `-d` verifies merged-into-HEAD, which
    /// contradicts the `--merged develop` listing above in exactly the
    /// checkout-not-on-develop scenario WR-04 targets (every genuinely
    /// merged branch would be refused as "not fully merged"). The listing IS
    /// the merge safety check. A branch git still refuses to delete (e.g.
    /// checked out in a worktree) is logged and skipped so one failure
    /// doesn't abort the rest of the sweep.
    pub fn cleanup_merged(&self) -> Result<Vec<String>, GitError> {
        self.cleanup_merged_to(&[], &mut std::io::stderr())
    }

    /// [`Self::cleanup_merged`], never touching a branch named in `keep`: a
    /// caller that keeps a worktree passes the branch it has checked out, so
    /// the sweep skips it instead of leaving the refusal to git.
    pub fn cleanup_merged_keeping(&self, keep: &[String]) -> Result<Vec<String>, GitError> {
        self.cleanup_merged_to(keep, &mut std::io::stderr())
    }

    /// [`Self::cleanup_merged_keeping`], writing the line for each branch git
    /// refused to delete to `err`: the returned list names only the deleted ones.
    fn cleanup_merged_to(
        &self,
        keep: &[String],
        err: &mut dyn std::io::Write,
    ) -> Result<Vec<String>, GitError> {
        let trunk = Revision::local_branch(&self.config.develop);
        let output = self.git_output(["branch", "--merged", trunk.as_str()])?;
        // CR-01 (45-REVIEW.md): the configured trunk cannot be the SOLE
        // source of the protected set. Once `config.develop` became the
        // project's configured base (45-01), a base such as
        // `workspace/denniyahh` dropped the literal `develop` out of
        // protection while the `--merged` baseline above still listed it —
        // a planning branch kept ahead of `develop` has `develop` as an
        // ancestor — and the `-D` below then force-deleted it. The built-in
        // trunk constants stay protected no matter what the trunk resolves
        // to; a sweep must never be able to remove them.
        let protected = [
            self.config.main.as_str(),
            self.config.develop.as_str(),
            crate::config::MAIN,
            crate::config::DEVELOP,
        ];
        let mut deleted = Vec::new();
        for line in output.lines() {
            // git's porcelain marker is an exact two-char prefix ("* " for
            // the current branch, "+ " for a worktree checkout, "  "
            // otherwise) — strip it positionally rather than trimming
            // marker CHARACTERS, which would mangle a branch legitimately
            // named e.g. "+foo" (WR-03, revised).
            let branch = line
                .strip_prefix("* ")
                .or_else(|| line.strip_prefix("+ "))
                .unwrap_or(line)
                .trim();
            // Skip blanks, protected trunks, and the detached-HEAD line
            // ("(HEAD detached at ...)"), which is not a branch name.
            if branch.is_empty()
                || branch.starts_with('(')
                || protected.contains(&branch)
                || keep.iter().any(|kept| kept == branch)
            {
                continue;
            }
            info!("cleaning up merged branch: {branch}");
            match self.git(["branch", "-D", branch]) {
                Ok(()) => deleted.push(branch.to_string()),
                Err(error) => {
                    warn!("could not delete merged branch {branch}: {error}");
                    let _ = writeln!(
                        err,
                        "warning: could not delete the merged branch {branch} ({error}); it was kept"
                    );
                }
            }
        }
        Ok(deleted)
    }

    /// Stage a single relative path and commit with the given message.
    /// Scoped to one path, for callers that must not sweep in unrelated dirty
    /// state left by other hooks or the workflow.
    /// Returns Ok(()) whether or not the path had changes to commit. A path
    /// with no changes produces **no commit** — it is a
    /// genuine no-op, not a forced empty commit, so a caller that tags the
    /// commit it last produced can never tag one containing nothing
    /// (19b/D-16).
    pub fn commit_path(&self, relative_path: &str, message: &str) -> Result<(), GitError> {
        debug!("committing {relative_path}: {message}");
        // `add` first so a brand-new file is known to git — a pathspec-only
        // commit errors on a path git has never seen. The trailing pathspec is
        // what actually scopes the commit: without it, `commit` writes whatever
        // else is already in the index, which is exactly the sweep-in this
        // function exists to prevent.
        self.git(["add", relative_path])?;
        match self.git_raw_combined(&["commit", "-m", message, "--", relative_path]) {
            Ok(()) => Ok(()),
            // No forcing flag above, so this arm is now the live no-op path:
            // a path with nothing staged makes git exit non-zero with
            // "nothing to commit", and we convert that back to Ok(()) rather
            // than let it propagate as an error (19b/D-16, T-19-11).
            Err(GitError::Command(ref msg)) if msg.contains("nothing to commit") => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// List all feature branches with divergence from develop.
    ///
    /// Returns branches matching `feature/phase-*` with ahead/behind counts
    /// and last commit dates. Protected branches (main, develop) are excluded.
    pub fn list_feature_branches(&self) -> Result<Vec<BranchInfo>, GitError> {
        let prefix = &self.config.feature_prefix;
        let trunk = Revision::local_branch(&self.config.develop);
        // Not `:short`: git prints a branch that shares its name with a tag as
        // `heads/<name>`, which fails the prefix test below.
        let branches = self.git_output(["branch", "--format=%(refname:lstrip=2)"])?;
        let mut result = Vec::new();
        for name in branches.lines().map(|l| l.trim()) {
            if name.is_empty()
                || name == self.config.main
                || name == self.config.develop
                || !name.starts_with(prefix)
            {
                continue;
            }
            let tip = Revision::local_branch(name);
            let ahead = self.rev_count(&trunk.range_to(&tip)).unwrap_or(0);
            let behind = self.rev_count(&tip.range_to(&trunk)).unwrap_or(0);
            let last_commit = self
                .git_output(["log", "-1", "--format=%aI", tip.as_str()])
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            result.push(BranchInfo {
                name: name.to_string(),
                ahead,
                behind,
                last_commit,
            });
        }
        // Sort by phase number so phase-01 comes before phase-10.
        result.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(result)
    }

    /// Count revisions in the given range. Returns None if the command fails.
    fn rev_count(&self, range: &str) -> Option<usize> {
        self.git_output(["rev-list", "--count", range])
            .ok()
            .and_then(|s| s.trim().parse().ok())
    }

    /// Run git, with an error text that combines stdout with stderr instead
    /// of inspecting stderr alone.
    ///
    /// Discovered empirically while implementing 19b: `git commit`'s
    /// "nothing to commit, working tree clean" message is written to
    /// **stdout**, not stderr. `stderr_or_status` only ever inspects
    /// `output.stderr`, so a stderr-only error can never contain that text —
    /// `commit_path`'s `nothing to commit` match arm would never fire, no
    /// matter how the arm itself is written.
    ///
    /// The subprocess locale is pinned to C (Antigravity review, 19b): that
    /// match arm compares against git's own English-locale output, which a
    /// non-English LC_ALL/LANG would localize, silently defeating the match
    /// and reopening 19b under a localized environment (T-19-14).
    fn git_raw_combined(&self, args: &[&str]) -> Result<(), GitError> {
        debug!("git {}", args.join(" "));
        let output = git_command(&self.root)
            .args(args)
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .output()?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let combined = match (stderr.is_empty(), stdout.is_empty()) {
                (false, false) => format!("{stderr}\n{stdout}"),
                (false, true) => stderr,
                (true, false) => stdout,
                (true, true) => format!("exited with {}", output.status),
            };
            Err(GitError::Command(combined))
        }
    }

    fn git<const N: usize>(&self, args: [&str; N]) -> Result<(), GitError> {
        debug!("git {}", args.iter().copied().collect::<Vec<_>>().join(" "));
        let output = git_command(&self.root).args(args).output()?;
        if output.status.success() {
            Ok(())
        } else {
            Err(GitError::Command(stderr_or_status(&output)))
        }
    }

    fn git_output<const N: usize>(&self, args: [&str; N]) -> Result<String, GitError> {
        let output = git_command(&self.root).args(args).output()?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).to_string())
        } else {
            Err(GitError::Command(stderr_or_status(&output)))
        }
    }
}

/// Result of checking whether `origin/main` is already an ancestor of
/// `HEAD` — i.e. whether `scripts/sync-main-to-develop.sh` would be a no-op
/// — WITHOUT issuing any `git fetch` (20d, review: Codex HIGH — a
/// "read-only" preflight must not depend on the network).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AncestorStatus {
    /// `origin/main` is an ancestor of `HEAD` — sync would be a no-op.
    Ancestor,
    /// `origin/main` resolves locally but is NOT an ancestor of `HEAD` —
    /// develop has diverged and `scripts/sync-main-to-develop.sh` should be
    /// run before cutting the next release.
    Diverged,
    /// `origin/main` does not resolve locally at all (never fetched, or no
    /// remote configured). Distinct from [`Diverged`](Self::Diverged) so
    /// the caller can degrade to an actionable "run `git fetch` first"
    /// message instead of reporting a false divergence.
    RefAbsent,
}

/// Check whether `origin/main` is an ancestor of `HEAD`, against
/// ALREADY-FETCHED local refs — issues NO `git fetch`. The ref is spelled in full, so a
/// tag or a local branch named `origin/main` is not read for it. Otherwise it mirrors
/// `scripts/sync-main-to-develop.sh`'s own `git merge-base --is-ancestor
/// origin/main HEAD` invocation (`:41`), minus the preceding `git fetch`
/// (`:38`), which mutates `.git/FETCH_HEAD`/tracking refs and would make a
/// "read-only" preflight false (20d, review: Codex HIGH).
pub fn origin_main_ancestor_status(project_root: &Path) -> AncestorStatus {
    let ref_exists = git_command(project_root)
        .args([
            "rev-parse",
            "--verify",
            "--quiet",
            "refs/remotes/origin/main",
        ])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false);
    if !ref_exists {
        return AncestorStatus::RefAbsent;
    }
    let is_ancestor = git_command(project_root)
        .args([
            "merge-base",
            "--is-ancestor",
            "refs/remotes/origin/main",
            "HEAD",
        ])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false);
    if is_ancestor {
        AncestorStatus::Ancestor
    } else {
        AncestorStatus::Diverged
    }
}

/// Whether the `ancestor` ref is an ancestor of the `descendant` ref, against
/// ALREADY-FETCHED local refs — issues NO `git fetch`. Generalises
/// [`origin_main_ancestor_status`] to an arbitrary ref pair (used by
/// `release-preflight verify`'s post-cut checks: is the release tag on `main`, and
/// has the `main`→`develop` sync run). Distinguishes "not an ancestor"
/// (exit 1) from "a ref is absent" (exit 128) so the caller can degrade to
/// an actionable `git fetch` message instead of reporting a false
/// divergence.
pub fn ref_is_ancestor(project_root: &Path, ancestor: &str, descendant: &str) -> AncestorStatus {
    let both_exist = [ancestor, descendant].iter().all(|r| {
        git_command(project_root)
            .args(["rev-parse", "--verify", "--quiet", r])
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    });
    if !both_exist {
        return AncestorStatus::RefAbsent;
    }
    let is_ancestor = git_command(project_root)
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false);
    if is_ancestor {
        AncestorStatus::Ancestor
    } else {
        AncestorStatus::Diverged
    }
}

/// What a run's own commits are measured from, as [`measure_start`] found it
/// (D-13.4). A consumer has to answer all three.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeasureStart {
    /// Measure from `revision`. Print `notice` when there is one: it says the
    /// base branch is gone and the run's fork commit stands in for it.
    At {
        /// The commit the count starts from; the base's full ref only where
        /// git could not say whether the branch exists.
        revision: Revision,
        /// What the operator should be told, if anything.
        notice: Option<String>,
    },
    /// Git could not answer, or there is nothing to compare. Treat it as a
    /// count that could not be taken (`None`), never as zero and never as the
    /// stop.
    Unmeasured {
        /// Why, naming the base.
        reason: String,
    },
    /// D-13.4's stop: the base is deleted, and git says the recorded fork
    /// commit is no ancestor of the phase branch.
    Refused {
        /// What the operator should be told, naming the base and the commit.
        message: String,
    },
}

/// Choose the revision a run's own commits are measured from (D-13.4).
///
/// While the branch `base` exists, that is the commit it points to now. Once it
/// is deleted, it is `fork_commit`, the value of
/// [`State::base_fork_commit`](crate::state::State::base_fork_commit), as long
/// as that commit is still an ancestor of `phase_branch`. Both names are plain
/// branch names.
///
/// What a consumer does with the answer: [`MeasureStart::At`] is measured from,
/// [`MeasureStart::Unmeasured`] is a count that could not be taken (`None`),
/// and [`MeasureStart::Refused`] stops with its message. As in
/// `phase_commit_count` (A-06), a git command that could not run answers
/// nothing, and one that ran and said no does.
///
/// This answers only "which commits are the phase's own". It must not decide
/// whether a branch is merged (D-13.5): a fork commit never moves, so a merge
/// could not bring that count to zero.
///
/// Call it at the point where a count is needed, not earlier: a verdict that
/// never reads the count must not be stopped by a deleted base.
///
/// The revision is a commit id, so a branch deleted after the choice cannot
/// turn the run's commits into zero. A caller whose text should name the base
/// names the branch itself.
pub fn measure_start(
    project_root: &Path,
    base: &str,
    fork_commit: Option<&str>,
    phase_branch: &str,
) -> MeasureStart {
    let base_ref = Revision::local_branch(base);
    let shown = git_command(project_root)
        .args(["show-ref", "--verify", "--quiet", base_ref.as_str()])
        .output();
    match shown.map(|output| output.status.code()) {
        Err(err) => {
            return MeasureStart::Unmeasured {
                reason: format!("git could not be run to look for the base branch `{base}`: {err}"),
            };
        }
        Ok(Some(0)) => {
            return match GitFlow::new(project_root).resolve_local_branch(base) {
                Ok(revision) => MeasureStart::At {
                    revision,
                    notice: None,
                },
                Err(err) => MeasureStart::Unmeasured {
                    reason: format!("the base branch `{base}` could not be read: {err}"),
                },
            };
        }
        Ok(Some(1)) => {}
        // Git ran and did not say the branch is gone (128 outside a
        // repository): the caller's own read reports what it finds.
        Ok(_) => {
            return MeasureStart::At {
                revision: base_ref,
                notice: None,
            };
        }
    }

    let Some(fork) = fork_commit else {
        return MeasureStart::Unmeasured {
            reason: format!(
                "the base branch `{base}` no longer exists and no fork commit was recorded for \
                 this run"
            ),
        };
    };
    let unread = |why: String| MeasureStart::Unmeasured {
        reason: format!(
            "the base branch `{base}` no longer exists, and whether the recorded fork commit \
             {fork} is an ancestor of `{phase_branch}` could not be read: {why}"
        ),
    };
    let tip = Revision::local_branch(phase_branch);
    match git_command(project_root)
        .args(["merge-base", "--is-ancestor", fork, tip.as_str()])
        .output()
    {
        Err(err) => unread(err.to_string()),
        Ok(output) => match output.status.code() {
            Some(0) => MeasureStart::At {
                revision: Revision::commit(fork),
                notice: Some(format!(
                    "the base branch `{base}` no longer exists; measuring this run's work from \
                     the commit it forked from, {}",
                    fork.get(..7).unwrap_or(fork)
                )),
            },
            Some(1) => MeasureStart::Refused {
                message: format!(
                    "the base branch `{base}` no longer exists, and the commit this run forked \
                     from, {fork}, is not an ancestor of `{phase_branch}`, so the phase's own \
                     commits cannot be told apart; restore the branch `{base}` to go on"
                ),
            },
            _ => unread(stderr_or_status(&output)),
        },
    }
}

/// Derive the crates.io publish order for a workspace's local-path members
/// (e.g. `devflow-core` before `devflow`) — sourced from the workspace's own
/// `[workspace] members` list and each member's own `[dependencies]`
/// section (which member depends on which), never a hardcoded prose string
/// (20d). A member whose `[package]` sets `publish = false` (or `publish =
/// []`, no registry) is never uploaded, so it is left out of the order. A
/// member manifest that cannot be read is skipped; the result is empty (never
/// a panic) when the workspace Cargo.toml cannot be read or no member can.
pub fn publish_order(project_root: &Path) -> Vec<String> {
    let Ok(root_contents) = std::fs::read_to_string(project_root.join("Cargo.toml")) else {
        return Vec::new();
    };
    let member_paths = workspace_member_paths(&root_contents);

    let mut members: Vec<(String, String)> = Vec::new();
    for path in &member_paths {
        let manifest = project_root.join(path).join("Cargo.toml");
        let Ok(contents) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        if package_publish_disabled(&contents) {
            continue;
        }
        let name = package_name(&contents).unwrap_or_else(|| path.clone());
        members.push((name, contents));
    }

    let names: Vec<String> = members.iter().map(|(name, _)| name.clone()).collect();
    let mut edges: Vec<(String, String)> = Vec::new();
    for (name, contents) in &members {
        for other in &names {
            if other != name && member_depends_on(contents, other) {
                edges.push((name.clone(), other.clone()));
            }
        }
    }
    topo_sort(names, edges)
}

/// Extract the `[workspace] members = [...]` array's quoted path entries.
/// Hand-rolled, single-array-only scan.
fn workspace_member_paths(contents: &str) -> Vec<String> {
    let Some(start) = contents.find("members") else {
        return Vec::new();
    };
    let rest = &contents[start..];
    let Some(open) = rest.find('[') else {
        return Vec::new();
    };
    let Some(close) = rest[open..].find(']') else {
        return Vec::new();
    };
    let inner = &rest[open + 1..open + close];
    inner
        .split(',')
        .filter_map(|fragment| {
            let fragment = fragment.trim();
            let fragment = fragment.strip_prefix('"')?.strip_suffix('"')?;
            (!fragment.is_empty()).then(|| fragment.to_string())
        })
        .collect()
}

/// Extract a member manifest's `[package] name`.
fn package_name(contents: &str) -> Option<String> {
    let mut current = String::new();
    for line in contents.lines() {
        let trimmed = line.trim();
        if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current = inner.trim().to_string();
            continue;
        }
        if current == "package"
            && let Some((key, value)) = trimmed.split_once('=')
            && key.trim() == "name"
        {
            return Some(value.trim().trim_matches('"').to_string());
        }
    }
    None
}

/// Whether a member manifest's `[package]` sets `publish = false` or
/// `publish = []`, the two spellings Cargo reads as "never publish".
fn package_publish_disabled(contents: &str) -> bool {
    let mut current = String::new();
    for line in contents.lines() {
        let trimmed = line.trim();
        if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current = inner.trim().to_string();
            continue;
        }
        if current == "package"
            && let Some((key, value)) = trimmed.split_once('=')
            && key.trim() == "publish"
        {
            let value = value.split('#').next().unwrap_or("").trim();
            return value == "false" || value.replace(char::is_whitespace, "") == "[]";
        }
    }
    false
}

/// Whether a member manifest's `[dependencies]` section references
/// `dep_name` — either `dep_name.workspace = true` or `dep_name = { ... }`
/// under an inline `[dependencies]` table, OR the equally-valid expanded
/// long-form section `[dependencies.dep_name]` (WR-03, phase 20 review): a
/// manifest may spell a dependency out as its own section (e.g.
/// `[dependencies.devflow-core]\nworkspace = true`), which parses to a
/// section header of `"dependencies.devflow-core"` — never equal to the
/// plain `"dependencies"` the inline-table branch below checks against, so
/// that edge was previously dropped from `publish_order`'s topo-sort
/// entirely.
fn member_depends_on(contents: &str, dep_name: &str) -> bool {
    let mut current = String::new();
    for line in contents.lines() {
        let trimmed = line.trim();
        if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current = inner.trim().to_string();
            if let Some(name) = current.strip_prefix("dependencies.")
                && name == dep_name
            {
                return true;
            }
            continue;
        }
        if current != "dependencies" {
            continue;
        }
        let key = trimmed.split(['.', '=']).next().unwrap_or("").trim();
        if key == dep_name {
            return true;
        }
    }
    false
}

/// Kahn's-algorithm topological sort: `edges` are `(dependent, dependency)`
/// pairs, meaning `dependent` must be published AFTER `dependency`. Falls
/// back to appending whatever remains (rather than looping forever) if a
/// cycle is present — a genuine cyclic Cargo dependency would already fail
/// `cargo build` long before this check runs.
fn topo_sort(names: Vec<String>, edges: Vec<(String, String)>) -> Vec<String> {
    let mut result = Vec::new();
    let mut published: Vec<String> = Vec::new();
    let mut remaining = names;
    while !remaining.is_empty() {
        let ready: Vec<String> = remaining
            .iter()
            .filter(|name| {
                edges
                    .iter()
                    .filter(|(dependent, _)| dependent == *name)
                    .all(|(_, dep)| published.contains(dep))
            })
            .cloned()
            .collect();
        if ready.is_empty() {
            result.extend(remaining);
            break;
        }
        for name in &ready {
            published.push(name.clone());
            result.push(name.clone());
        }
        remaining.retain(|name| !ready.contains(name));
    }
    result
}

// ---------------------------------------------------------------------------
// tag-signing viability (20d, Pattern 4)
// ---------------------------------------------------------------------------

// The tag-signing viability probe (`check_signing_viability` and its SSH/GPG
// helpers, plus the `SigningViability`/`SignProbeOutcome` enums) was REMOVED in
// 999.104: it was capability-only — "can this key sign" — never identity, which
// is what a wrong-key release tag actually needs. `scripts/cut-release.sh` now
// fails loudly when `devflow.releaseSigningKey` is unset, and the identity check
// that matters lives in `scripts/hooks/pre-push`. Do not reintroduce a
// signing-viability probe here; it is dead weight by construction.

fn stderr_or_status(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if stderr.is_empty() {
        format!("exited with {}", output.status)
    } else {
        stderr
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// Run a git command in `root`, asserting success.
    fn git(root: &Path, args: &[&str]) {
        let output = crate::test_support::git_command(root)
            .args(args)
            .output()
            .expect("spawn git");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn current_branch(root: &Path) -> String {
        let output = crate::test_support::git_command(root)
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .expect("rev-parse");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn commit_file(root: &Path, name: &str) {
        std::fs::write(root.join(name), name).unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", &format!("add {name}")]);
    }

    /// Initialize a repo with `main` and `develop` branches and one commit.
    fn init_repo() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q"]);
        git(root, &["config", "user.email", "test@example.com"]);
        git(root, &["config", "user.name", "Test"]);
        git(root, &["config", "commit.gpgsign", "false"]);
        git(root, &["config", "tag.gpgsign", "false"]);
        // Disable any globally-configured hooks (e.g. gitleaks) for isolation.
        git(root, &["config", "core.hooksPath", "/dev/null"]);
        commit_file(root, "README.md");
        git(root, &["branch", "-M", "main"]);
        git(root, &["checkout", "-q", "-b", "develop"]);
        dir
    }

    fn flow(root: &Path) -> GitFlow {
        GitFlow::new(root)
    }

    #[test]
    fn a_merged_branch_git_refuses_to_delete_is_reported_without_tracing() {
        let repo = init_repo();
        let root = repo.path();
        git(root, &["branch", "held-merged"]);
        // A merged branch checked out in a linked worktree: `git branch -D`
        // refuses it.
        let linked = tempfile::tempdir().unwrap();
        let worktree = linked.path().join("wt");
        git(
            root,
            &[
                "worktree",
                "add",
                "-q",
                worktree.to_str().unwrap(),
                "held-merged",
            ],
        );
        let mut sink = Vec::new();
        let deleted = flow(root)
            .cleanup_merged_to(&[], &mut sink)
            .expect("cleanup");
        assert!(!deleted.contains(&"held-merged".to_string()));
        let text = String::from_utf8(sink).unwrap();
        assert!(
            text.starts_with("warning: could not delete the merged branch held-merged"),
            "the operator must be told the branch was kept: {text:?}"
        );
    }

    /// A merged branch named in `keep` is skipped, not deleted and not
    /// reported; control: an unnamed merged branch in the same sweep is deleted.
    #[test]
    fn cleanup_merged_keeping_skips_a_kept_branch() {
        let repo = init_repo();
        let root = repo.path();
        git(root, &["branch", "kept-merged"]);
        git(root, &["branch", "swept-merged"]);
        let mut sink = Vec::new();
        let deleted = flow(root)
            .cleanup_merged_to(&["kept-merged".to_string()], &mut sink)
            .expect("cleanup");
        assert_eq!(deleted, vec!["swept-merged".to_string()]);
        assert!(sink.is_empty(), "{}", String::from_utf8_lossy(&sink));
        let listed = crate::test_support::git_command(root)
            .args(["branch", "--list", "kept-merged"])
            .output()
            .expect("list branches");
        let listed = String::from_utf8_lossy(&listed.stdout);
        assert!(listed.contains("kept-merged"), "{listed:?}");
    }

    /// 45-01 / D-01: `with_config` is what makes the trunk configurable.
    /// `new` keeps the hardcoded constants for library callers with no
    /// project context, so the two constructors must give DIFFERENT answers
    /// on the same repository — that difference is the whole test.
    #[test]
    fn with_config_uses_the_supplied_develop_not_the_default() {
        let repo = init_repo();
        let root = repo.path();

        // A third branch off `develop` carrying a file `develop` never sees.
        git(root, &["checkout", "-q", "-b", "workspace/example"]);
        commit_file(root, "planning-only.txt");
        git(root, &["checkout", "-q", "develop"]);

        let configured = GitFlow::with_config(
            root,
            GitFlowConfig {
                develop: "workspace/example".to_string(),
                ..GitFlowConfig::default()
            },
        );
        configured
            .feature_start(PhaseId::new(7))
            .expect("feature_start off the configured base");
        assert!(
            root.join("planning-only.txt").exists(),
            "a branch forked via with_config must descend from the supplied develop"
        );

        // NEGATIVE CONTROL: the same operation through `GitFlow::new` on the
        // same repository resolves against `develop`, where the file is
        // absent. Without this half the test passes against a constructor
        // that ignored its argument and happened to be pointed at a repo
        // where both branches carry the file.
        git(root, &["checkout", "-q", "develop"]);
        flow(root)
            .feature_start(PhaseId::new(8))
            .expect("feature_start off the default develop");
        assert!(
            !root.join("planning-only.txt").exists(),
            "GitFlow::new must still fork from the hardcoded develop"
        );
    }

    #[test]
    fn feature_start_branches_from_develop() {
        let repo = init_repo();
        let root = repo.path();
        let branch = flow(root)
            .feature_start(PhaseId::new(3))
            .expect("feature_start");
        assert_eq!(branch, "feature/phase-03");
        assert_eq!(current_branch(root), "feature/phase-03");
    }

    /// The commit `rev` names in `root`, exactly as git reads it.
    fn rev_parse(root: &Path, rev: &str) -> String {
        let output = crate::test_support::git_command(root)
            .args(["rev-parse", "--verify", rev])
            .output()
            .expect("rev-parse");
        assert!(
            output.status.success(),
            "git rev-parse {rev} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// A helper whose trunk is `base`.
    fn flow_on(root: &Path, base: &str) -> GitFlow {
        GitFlow::with_config(
            root,
            GitFlowConfig {
                develop: base.to_string(),
                ..GitFlowConfig::default()
            },
        )
    }

    /// Put the branch `name`, the tag `name` and `HEAD` (on `develop`) on three
    /// different commits. The branch is written as a ref, because `git branch`
    /// refuses the name `@`.
    fn split_branch_tag_and_head(root: &Path, name: &str) {
        let branch = format!("refs/heads/{name}");
        commit_file(root, "on-the-branch.txt");
        git(root, &["update-ref", &branch, "HEAD"]);
        commit_file(root, "on-the-tag.txt");
        git(root, &["update-ref", &format!("refs/tags/{name}"), "HEAD"]);
        commit_file(root, "on-head.txt");
    }

    /// D-14 / #207: the fork is cut from the branch the operator named, not from
    /// a tag with its name, and a base named `@` is not `HEAD`. Control: git
    /// itself reads the bare name as another commit in each fixture.
    #[test]
    fn feature_start_at_uses_the_branch_not_a_same_named_tag() {
        for name in ["trunk", "@"] {
            let repo = init_repo();
            let root = repo.path();
            split_branch_tag_and_head(root, name);
            let on_branch = rev_parse(root, &format!("refs/heads/{name}"));
            let on_tag = rev_parse(root, &format!("refs/tags/{name}"));
            let on_head = rev_parse(root, "HEAD");
            assert!(on_branch != on_tag && on_tag != on_head && on_branch != on_head);
            let bare = rev_parse(root, name);
            let expected_bare = if name == "@" { &on_head } else { &on_tag };
            assert_eq!(&bare, expected_bare, "control: the bare name misses");

            let gf = flow_on(root, name);
            let start = gf.resolve_local_branch(name).expect("resolve the base");
            assert_eq!(start.as_str(), on_branch, "resolved commit of `{name}`");
            let branch = gf
                .feature_start_at(PhaseId::new(7), &start)
                .expect("feature_start_at");
            assert_eq!(branch, "feature/phase-07");
            assert_eq!(
                rev_parse(root, "refs/heads/feature/phase-07"),
                on_branch,
                "`{name}`: the phase branch must fork from the branch's commit"
            );
            assert_eq!(current_branch(root), "feature/phase-07");
        }
    }

    /// D-13.2: the fork does not check the base out, so a worktree that holds
    /// the base does not stop it. Control: `feature_start` on the same fixture
    /// is refused, and git's text names the worktree.
    #[test]
    fn feature_start_at_works_while_a_worktree_holds_the_base() {
        let repo = init_repo();
        let root = repo.path();
        git(root, &["branch", "trunk"]);
        let linked = tempfile::tempdir().unwrap();
        let worktree = linked.path().join("holds-the-base");
        git(
            root,
            &["worktree", "add", "-q", worktree.to_str().unwrap(), "trunk"],
        );
        let gf = flow_on(root, "trunk");

        let refused = gf
            .feature_start(PhaseId::new(7))
            .expect_err("control: the base cannot be checked out twice")
            .to_string();
        assert!(
            refused.contains("worktree") && refused.contains("holds-the-base"),
            "control: {refused}"
        );

        let start = gf.resolve_local_branch("trunk").expect("resolve");
        let forked = gf.feature_start_at(PhaseId::new(7), &start);
        assert!(forked.is_ok(), "{forked:?}");
        assert_eq!(
            rev_parse(root, "refs/heads/feature/phase-07"),
            start.as_str()
        );
    }

    /// D-14: the checkout-then-create forms take the base's full ref as the
    /// start point, so a base named `@` is not `HEAD`. Control: the fixture's
    /// `HEAD` is another commit.
    #[test]
    fn feature_start_forks_from_a_base_named_like_head() {
        for force in [false, true] {
            let repo = init_repo();
            let root = repo.path();
            split_branch_tag_and_head(root, "@");
            let on_branch = rev_parse(root, "refs/heads/@");
            assert_ne!(on_branch, rev_parse(root, "HEAD"), "control");
            let gf = flow_on(root, "@");
            let branch = if force {
                gf.feature_start_force(PhaseId::new(7))
            } else {
                gf.feature_start(PhaseId::new(7))
            }
            .expect("start");
            assert_eq!(
                rev_parse(root, &format!("refs/heads/{branch}")),
                on_branch,
                "force: {force}"
            );
        }
    }

    /// D-13.1: a base that is no local branch is an error naming it, also when a
    /// tag has the name. Control: once the branch exists it resolves.
    #[test]
    fn resolve_local_branch_names_a_missing_branch() {
        let repo = init_repo();
        let root = repo.path();
        git(root, &["tag", "trunk"]);
        let gf = flow(root);
        let resolved = gf.resolve_local_branch("trunk");
        assert!(resolved.is_err(), "a tag is not a branch: {resolved:?}");
        let text = resolved.unwrap_err().to_string();
        assert!(text.contains("`trunk`"), "{text}");
        git(root, &["branch", "trunk"]);
        assert_eq!(
            gf.resolve_local_branch("trunk").unwrap().as_str(),
            rev_parse(root, "refs/heads/trunk")
        );
    }

    #[test]
    fn list_feature_branches_reports_ahead_and_behind_semantics() {
        let repo = init_repo();
        let root = repo.path();
        let gf = flow(root);

        gf.feature_start(PhaseId::new(12)).expect("feature_start");
        commit_file(root, "feature-one.txt");
        commit_file(root, "feature-two.txt");
        git(root, &["checkout", "-q", "develop"]);
        commit_file(root, "develop-only.txt");

        let branches = gf.list_feature_branches().unwrap();
        let branch = branches
            .iter()
            .find(|branch| branch.name == "feature/phase-12")
            .unwrap();

        assert_eq!(branch.ahead, 2);
        assert_eq!(branch.behind, 1);
    }

    #[test]
    fn tag_stays_lightweight_when_gpgsign_is_forced_on() {
        let repo = init_repo();
        let root = repo.path();
        // Simulate an operator whose global config signs tags by default —
        // override the test harness's own `tag.gpgsign false` to prove
        // `tag()`'s per-invocation `-c` override wins regardless.
        git(root, &["config", "tag.gpgsign", "true"]);

        flow(root)
            .tag("v9.9.9")
            .expect("tag must not block on $EDITOR");

        let tags = crate::test_support::git_command(root)
            .args(["tag", "-l"])
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&tags.stdout).contains("v9.9.9"));

        // Confirm it's a lightweight tag (points directly at the commit),
        // not an annotated tag object (which `cat-file -t` would report as
        // "tag" rather than "commit").
        let obj_type = crate::test_support::git_command(root)
            .args(["cat-file", "-t", "v9.9.9"])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&obj_type.stdout).trim(),
            "commit",
            "tag() must stay lightweight even when tag.gpgsign=true"
        );
    }

    #[test]
    fn commit_path_stages_only_the_given_path_leaving_other_dirt_uncommitted() {
        // 17-12, Task 2b: a caller using commit_path must never sweep in
        // unrelated dirty state.
        let repo = init_repo();
        let root = repo.path();
        std::fs::write(root.join("CHANGELOG.md"), "# Changelog\n").unwrap();
        std::fs::write(root.join("unrelated.txt"), "not part of this commit\n").unwrap();

        // Stage the unrelated file BEFORE calling commit_path. An untracked
        // file is excluded by any implementation and so proves nothing; an
        // already-staged one is the real failure mode — a bare `git commit`
        // writes the whole index and would sweep it in.
        crate::test_support::git_command(root)
            .args(["add", "unrelated.txt"])
            .status()
            .unwrap();

        flow(root)
            .commit_path("CHANGELOG.md", "docs: add changelog entry")
            .expect("commit_path");

        let committed = crate::test_support::git_command(root)
            .args(["log", "-1", "--name-only", "--pretty=format:"])
            .output()
            .unwrap();
        let committed_files = String::from_utf8_lossy(&committed.stdout);
        assert!(committed_files.contains("CHANGELOG.md"));
        assert!(!committed_files.contains("unrelated.txt"));

        let status = crate::test_support::git_command(root)
            .args(["status", "--porcelain"])
            .output()
            .unwrap();
        let status = String::from_utf8_lossy(&status.stdout);
        assert!(
            status.contains("A  unrelated.txt"),
            "unrelated.txt must remain staged-but-uncommitted, got: {status}"
        );
    }

    /// `git rev-list --count HEAD`, parsed. Shared by the three tests below
    /// so a failure reports both counts instead of a bare assertion.
    fn rev_list_count(root: &Path) -> u32 {
        let output = crate::test_support::git_command(root)
            .args(["rev-list", "--count", "HEAD"])
            .output()
            .unwrap();
        assert!(output.status.success(), "git rev-list --count HEAD failed");
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<u32>()
            .expect("rev-list --count HEAD must print an integer")
    }

    /// 19b/D-16: the removed version-bump hook called `commit_path` and then
    /// tagged whatever commit it last produced. If a retry calls
    /// `commit_path` again with byte-identical
    /// content (the file untouched since the first call), a forced commit
    /// here means the release tag can end up naming a commit that contains
    /// nothing new. This pins the exact retry scenario: two calls, unchanged
    /// content, `git rev-list --count HEAD` must not move between them.
    #[test]
    fn commit_path_twice_with_identical_content_creates_only_one_commit() {
        let repo = init_repo();
        let root = repo.path();
        std::fs::write(root.join("CHANGELOG.md"), "# Changelog\n").unwrap();

        flow(root)
            .commit_path("CHANGELOG.md", "docs: add changelog entry")
            .expect("first commit_path call");
        let n1 = rev_list_count(root);

        // The file is not touched again -- this is the retry scenario, not
        // a second genuine change.
        flow(root)
            .commit_path("CHANGELOG.md", "docs: add changelog entry")
            .expect("second commit_path call");
        let n2 = rev_list_count(root);

        assert_eq!(
            n2, n1,
            "a repeat commit_path call on unchanged content must not add a \
             commit: n1={n1}, n2={n2}"
        );
    }

    /// 19b/D-16, T-19-11: separates the "no commit" claim from the "no
    /// error" claim so a future change can't satisfy one by breaking the
    /// other: a caller that propagates `commit_path`'s `Result` with `?`
    /// would stall on a genuine no-op turned into `Err` (T-19-11), so both
    /// properties must hold simultaneously.
    #[test]
    fn commit_path_with_no_changes_returns_ok_without_committing() {
        let repo = init_repo();
        let root = repo.path();
        std::fs::write(root.join("CHANGELOG.md"), "# Changelog\n").unwrap();
        flow(root)
            .commit_path("CHANGELOG.md", "docs: add changelog entry")
            .expect("initial commit_path");
        let n1 = rev_list_count(root);

        // CHANGELOG.md is already committed and unmodified -- a single call
        // here has nothing to commit.
        let result = flow(root).commit_path("CHANGELOG.md", "docs: add changelog entry");
        let n2 = rev_list_count(root);

        assert!(
            result.is_ok(),
            "no-op call must return Ok(()), got: {result:?}"
        );
        assert_eq!(
            n2, n1,
            "no-op call must not create a commit: n1={n1}, n2={n2}"
        );
    }

    /// Edge case the fix must NOT change: `commit_path` on a path that does
    /// not exist on disk still errors at the staging step (`git add` fails
    /// on an unknown pathspec). Asserted explicitly so the fix for the
    /// no-change case above cannot be over-applied into "commit_path never
    /// fails".
    #[test]
    fn commit_path_on_nonexistent_path_still_errors() {
        let repo = init_repo();
        let root = repo.path();

        let result = flow(root).commit_path("does-not-exist.md", "docs: add changelog entry");

        assert!(
            result.is_err(),
            "commit_path on an unknown pathspec must still error, got: {result:?}"
        );
    }

    #[test]
    fn cleanup_merged_removes_merged_but_keeps_protected() {
        let repo = init_repo();
        let root = repo.path();
        let gf = flow(root);

        // Create and merge a feature branch into develop.
        gf.feature_start(PhaseId::new(2)).expect("start");
        commit_file(root, "f.txt");
        let merged = gf
            .merge_feature_into_develop(PhaseId::new(2))
            .expect("merge");
        git(root, &["branch", "-d", &merged]);

        // Create an already-merged stray branch off develop.
        git(root, &["branch", "stale-merged"]);

        let deleted = gf.cleanup_merged().expect("cleanup");
        assert!(deleted.contains(&"stale-merged".to_string()));
        // Protected branches survive.
        assert!(!deleted.contains(&"develop".to_string()));
        assert!(!deleted.contains(&"main".to_string()));
    }

    /// CR-01 (45-REVIEW.md): 45-01 moved `commands::cleanup` onto
    /// `GitFlow::for_project`, which makes `config.develop` the CONFIGURED
    /// base. `cleanup_merged` used that one value for two different jobs —
    /// the `--merged` baseline AND the protected set — so a configured base
    /// simultaneously dropped `develop` out of protection and listed it as
    /// merged (a planning branch kept ahead of `develop` has `develop` as an
    /// ancestor). Deletion is `-D`, so being unmerged was no barrier either.
    ///
    /// The built-in trunk constants must stay protected regardless of what
    /// the trunk is configured to.
    #[test]
    fn cleanup_merged_never_sweeps_the_builtin_trunks_under_a_configured_base() {
        let repo = init_repo();
        let root = repo.path();

        // The motivating shape: a personal planning branch one commit ahead
        // of `develop`, so `develop` is an ancestor and `--merged` lists it.
        git(root, &["checkout", "-q", "-b", "workspace/example"]);
        commit_file(root, "planning-only.txt");
        // An ordinary merged branch off the configured base.
        git(root, &["branch", "stale-merged"]);

        let configured = GitFlow::with_config(
            root,
            GitFlowConfig {
                develop: "workspace/example".to_string(),
                ..GitFlowConfig::default()
            },
        );
        let deleted = configured.cleanup_merged().expect("cleanup");

        assert!(
            !deleted.contains(&crate::config::DEVELOP.to_string()),
            "the built-in develop must never be swept, whatever the trunk is configured to"
        );
        assert!(
            configured.branch_exists(crate::config::DEVELOP),
            "develop must still exist on disk after a sweep under a configured base"
        );
        assert!(
            configured.branch_exists(crate::config::MAIN),
            "main must still exist on disk after a sweep under a configured base"
        );

        // NEGATIVE CONTROL: without this half the test passes against a
        // `cleanup_merged` that deletes nothing at all — which is the other
        // way to make the assertions above true.
        assert!(
            deleted.contains(&"stale-merged".to_string()),
            "an ordinary merged branch must still be swept"
        );
    }

    /// WR-04 (13-REVIEW.md): `cleanup_merged` must compute "merged" relative
    /// to `develop` explicitly, not whatever the main checkout's current
    /// HEAD happens to be. If the main checkout is left on a divergent
    /// branch, an implicit-HEAD baseline would wrongly identify (and
    /// delete) a branch that's merged into that other branch but was never
    /// actually merged into `develop`.
    #[test]
    fn cleanup_merged_is_relative_to_develop_not_current_head() {
        let repo = init_repo();
        let root = repo.path();
        let gf = flow(root);

        // `topic` diverges from develop with a unique commit develop never
        // sees, then `premature` branches off `topic`'s tip — so
        // `premature` is merged into `topic` but NOT into `develop`.
        git(root, &["checkout", "-q", "-b", "topic", "develop"]);
        commit_file(root, "topic-only.txt");
        git(root, &["checkout", "-q", "-b", "premature", "topic"]);

        // Leave the main checkout on `topic` — NOT `develop` — before
        // calling cleanup_merged, mirroring an operator who forgot to
        // check out develop first. (`topic` itself is also technically
        // "merged into HEAD" under an implicit baseline since it IS HEAD,
        // which git's own `-d` correctly refuses as the checked-out branch
        // — so the call's overall Ok/Err is not itself decisive here; check
        // the actual side effect on `premature` instead.)
        git(root, &["checkout", "-q", "topic"]);

        let _ = gf.cleanup_merged();
        assert!(
            gf.branch_exists("premature"),
            "premature is merged into topic (current HEAD) but not into \
             develop — it must survive cleanup_merged when the baseline is develop"
        );
    }

    /// WR-03 (13-REVIEW.md), revised: `git branch --merged` prefixes a
    /// branch checked out in a linked worktree with `+ `. The prefix must be
    /// stripped positionally (not by trimming marker characters, which would
    /// mangle a branch legitimately named "+foo"), and a branch git refuses
    /// to delete — a worktree checkout can never be deleted, by design —
    /// must be skipped with a warning rather than aborting the sweep before
    /// the remaining merged branches.
    #[test]
    fn cleanup_merged_skips_worktree_branch_and_continues_sweep() {
        let repo = init_repo();
        let root = repo.path();
        let gf = flow(root);

        // Merge a branch into develop WITHOUT deleting it, so it is left
        // to check out.
        git(
            root,
            &["checkout", "-q", "-b", "worktree-merged", "develop"],
        );
        commit_file(root, "g.txt");
        git(root, &["checkout", "-q", "develop"]);
        git(root, &["merge", "-q", "--no-ff", "worktree-merged"]);

        // Check the merged branch out in a linked worktree so
        // `git branch --merged` reports it with a `+ ` prefix.
        let wt_dir = tempfile::tempdir().unwrap();
        git(
            root,
            &[
                "worktree",
                "add",
                wt_dir.path().to_str().unwrap(),
                "worktree-merged",
            ],
        );

        // A second merged branch that sorts after "worktree-merged" would be
        // reached only if the sweep survives the worktree refusal; "zz-" also
        // guards against luck in iteration order via the branch before it.
        git(root, &["branch", "aa-stale"]);
        git(root, &["branch", "zz-stale"]);

        let deleted = gf
            .cleanup_merged()
            .expect("a skipped worktree branch must not abort the sweep");
        assert!(deleted.contains(&"aa-stale".to_string()));
        assert!(deleted.contains(&"zz-stale".to_string()));
        assert!(
            !deleted.contains(&"worktree-merged".to_string()),
            "worktree checkout cannot be deleted"
        );
        assert!(gf.branch_exists("worktree-merged"));
    }

    /// The delete side must agree with the `--merged develop` listing: `-d`
    /// verifies merged-into-HEAD, so with the main checkout parked on a
    /// stale branch every genuinely-merged branch was refused as "not fully
    /// merged" — in exactly the scenario WR-04 exists for.
    #[test]
    fn cleanup_merged_deletes_when_head_is_not_on_develop() {
        let repo = init_repo();
        let root = repo.path();
        let gf = flow(root);

        // `old` is parked before the merge below, so nothing merged later is
        // reachable from HEAD while it's checked out.
        git(root, &["checkout", "-q", "-b", "old", "develop"]);
        git(root, &["checkout", "-q", "develop"]);
        git(root, &["checkout", "-q", "-b", "merged-feature", "develop"]);
        commit_file(root, "h.txt");
        git(root, &["checkout", "-q", "develop"]);
        git(root, &["merge", "-q", "--no-ff", "merged-feature"]);
        git(root, &["checkout", "-q", "old"]);

        let deleted = gf.cleanup_merged().expect("cleanup");
        assert!(
            deleted.contains(&"merged-feature".to_string()),
            "merged-into-develop branch must be deleted even when HEAD is elsewhere: {deleted:?}"
        );
        assert!(!gf.branch_exists("merged-feature"));
    }

    #[test]
    fn delete_branch_removes_unmerged_with_force_and_protects_trunk() {
        let repo = init_repo();
        let root = repo.path();
        let gf = flow(root);

        // Create a feature branch with an unmerged commit.
        gf.feature_start(PhaseId::new(8)).expect("start");
        commit_file(root, "unmerged.txt");
        // Switch back to develop so the branch isn't checked out.
        git(root, &["checkout", "-q", "develop"]);

        // -d would refuse (unmerged); force deletes it.
        assert!(gf.delete_branch("feature/phase-08", false).is_err());
        gf.delete_branch("feature/phase-08", true)
            .expect("force delete");
        let branches = crate::test_support::git_command(root)
            .args(["branch"])
            .output()
            .unwrap();
        assert!(!String::from_utf8_lossy(&branches.stdout).contains("feature/phase-08"));

        // Protected branches are never deleted.
        assert!(gf.delete_branch("develop", true).is_err());
        assert!(gf.delete_branch("main", true).is_err());
    }

    /// `commits_not_in_develop` counts a branch's unmerged commits, reads `0` once they
    /// are merged into the trunk, and is an error, never `0`, for an absent branch.
    #[test]
    fn commits_not_in_develop_counts_unmerged_work_and_fails_on_an_absent_branch() {
        let repo = init_repo();
        let root = repo.path();
        let gf = flow(root);
        gf.feature_start(PhaseId::new(8)).expect("start");
        commit_file(root, "one.txt");
        commit_file(root, "two.txt");
        git(root, &["checkout", "-q", "develop"]);

        assert_eq!(gf.commits_not_in_develop("feature/phase-08").unwrap(), 2);
        git(root, &["merge", "-q", "--ff-only", "feature/phase-08"]);
        assert_eq!(gf.commits_not_in_develop("feature/phase-08").unwrap(), 0);
        assert!(gf.commits_not_in_develop("feature/phase-99").is_err());
    }

    /// The refs git reads before `refs/heads/<name>` when it is given `name`:
    /// a tag, and a ref directly under `refs/`.
    fn shadowing_refs(name: &str) -> [String; 2] {
        [format!("refs/tags/{name}"), format!("refs/{name}")]
    }

    /// The output of a git command that must succeed, trimmed.
    fn git_text(root: &Path, args: &[&str]) -> String {
        let output = crate::test_support::git_command(root)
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

    /// D-14 / #207: a ref that shares the phase branch's name and sits on the
    /// base's tip must not make unmerged work read as merged. Control: the bare
    /// name in the same fixture does read as merged.
    #[test]
    fn a_tag_named_like_the_phase_branch_does_not_read_as_merged() {
        let branch = "feature/phase-08";
        for shadow in shadowing_refs(branch) {
            let repo = init_repo();
            let root = repo.path();
            let gf = flow(root);
            gf.feature_start(PhaseId::new(8)).expect("start");
            commit_file(root, "one.txt");
            commit_file(root, "two.txt");
            git(root, &["checkout", "-q", "develop"]);
            git(root, &["update-ref", &shadow, "refs/heads/develop"]);
            // `git` asserts exit 0: the bare name is an ancestor of develop.
            git(root, &["merge-base", "--is-ancestor", branch, "develop"]);

            assert!(
                !gf.is_merged_into_develop(PhaseId::new(8)),
                "{shadow}: the branch has two unmerged commits"
            );
            assert_eq!(gf.commits_not_in_develop(branch).unwrap(), 2, "{shadow}");

            git(
                root,
                &["merge", "-q", "--ff-only", "refs/heads/feature/phase-08"],
            );
            assert!(gf.is_merged_into_develop(PhaseId::new(8)), "{shadow}");
            assert_eq!(gf.commits_not_in_develop(branch).unwrap(), 0, "{shadow}");
        }
    }

    /// D-14 / #207: a ref that shares the base's name and sits on the phase
    /// branch's tip must not hide the phase's commits. Control: the bare range
    /// in the same fixture counts none.
    #[test]
    fn a_tag_named_like_the_base_does_not_change_the_count() {
        for shadow in shadowing_refs("trunk") {
            let repo = init_repo();
            let root = repo.path();
            git(root, &["branch", "trunk"]);
            let gf = flow_on(root, "trunk");
            gf.feature_start(PhaseId::new(8)).expect("start");
            commit_file(root, "one.txt");
            commit_file(root, "two.txt");
            git(
                root,
                &["update-ref", &shadow, "refs/heads/feature/phase-08"],
            );
            assert_eq!(
                git_text(root, &["rev-list", "--count", "trunk..feature/phase-08"]),
                "0",
                "control: {shadow}"
            );

            assert_eq!(
                gf.commits_not_in_develop("feature/phase-08").unwrap(),
                2,
                "{shadow}"
            );
            assert!(!gf.is_merged_into_develop(PhaseId::new(8)), "{shadow}");
        }
    }

    /// D-14 / Pitfall 6: git prints a branch that shares its name with a tag as
    /// `heads/<name>`, which hid it from the list. The entry carries the plain
    /// name and the branch's own counts and date. Control: the same listing
    /// format prints the longer name, and the tag sits on the base's tip.
    #[test]
    fn feature_branches_are_listed_when_a_tag_shares_their_name() {
        let repo = init_repo();
        let root = repo.path();
        let gf = flow(root);
        gf.feature_start(PhaseId::new(12)).expect("start");
        commit_file(root, "one.txt");
        std::fs::write(root.join("two.txt"), "two").unwrap();
        git(root, &["add", "two.txt"]);
        git(
            root,
            &[
                "commit",
                "-q",
                "-m",
                "two",
                "--date",
                "2001-02-03T04:05:06Z",
            ],
        );
        git(root, &["checkout", "-q", "develop"]);
        commit_file(root, "develop-only.txt");
        git(root, &["tag", "feature/phase-12", "develop"]);
        git(root, &["tag", "develop", "refs/heads/feature/phase-12"]);
        let short = git_text(root, &["branch", "--format=%(refname:short)"]);
        assert!(
            short.lines().any(|line| line == "heads/feature/phase-12"),
            "control: {short}"
        );

        let branches = gf.list_feature_branches().unwrap();
        let names: Vec<&str> = branches.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["feature/phase-12"]);
        assert_eq!((branches[0].ahead, branches[0].behind), (2, 1));
        assert!(
            branches[0].last_commit.starts_with("2001-02-03T04:05:06"),
            "{}",
            branches[0].last_commit
        );
    }

    /// D-14: a tag with the base's name on an unmerged branch's tip must not
    /// make the sweep delete that branch. Controls: the bare name lists it as
    /// merged, and a branch that is merged is still swept.
    #[test]
    fn cleanup_merged_keeps_an_unmerged_branch_when_a_tag_shares_the_base_name() {
        let repo = init_repo();
        let root = repo.path();
        git(root, &["branch", "trunk"]);
        git(root, &["branch", "swept-merged"]);
        git(root, &["checkout", "-q", "-b", "unmerged", "trunk"]);
        commit_file(root, "unmerged.txt");
        git(root, &["checkout", "-q", "develop"]);
        git(root, &["tag", "trunk", "unmerged"]);
        let bare = git_text(root, &["branch", "--merged", "trunk"]);
        assert!(bare.contains("unmerged"), "control: {bare}");

        let gf = flow_on(root, "trunk");
        let deleted = gf.cleanup_merged().expect("cleanup");
        assert_eq!(deleted, vec!["swept-merged".to_string()]);
        assert!(gf.branch_exists("unmerged") && gf.branch_exists("trunk"));
    }

    /// D-14: the merge takes the phase branch, not a tag with its name. Control:
    /// the tag sits on another commit, whose file must not arrive.
    #[test]
    fn merge_takes_the_phase_branch_not_a_same_named_tag() {
        let repo = init_repo();
        let root = repo.path();
        let gf = flow(root);
        git(root, &["checkout", "-q", "-b", "elsewhere"]);
        commit_file(root, "from-the-tag.txt");
        git(root, &["tag", "feature/phase-08"]);
        git(root, &["checkout", "-q", "develop"]);
        gf.feature_start(PhaseId::new(8)).expect("start");
        commit_file(root, "from-the-branch.txt");

        gf.merge_feature_into_develop(PhaseId::new(8))
            .expect("merge");
        assert_eq!(current_branch(root), "develop");
        assert!(root.join("from-the-branch.txt").exists());
        assert_eq!(
            git_text(root, &["log", "-1", "--format=%s"]),
            "Merge branch 'feature/phase-08' into develop",
            "the full ref must not leak into the merge subject"
        );
        assert!(!root.join("from-the-tag.txt").exists());
    }

    const PHASE_BRANCH: &str = "feature/phase-08";

    /// A phase branch two commits ahead of the base `trunk`, with `HEAD` on
    /// `develop`. Returns the repository and the commit the phase forked from.
    fn forked_phase() -> (TempDir, String) {
        let repo = init_repo();
        let root = repo.path();
        git(root, &["checkout", "-q", "-b", "trunk"]);
        commit_file(root, "on-trunk.txt");
        let fork = rev_parse(root, "refs/heads/trunk");
        git(root, &["checkout", "-q", "-b", PHASE_BRANCH]);
        commit_file(root, "one.txt");
        commit_file(root, "two.txt");
        git(root, &["checkout", "-q", "develop"]);
        (repo, fork)
    }

    /// Rebuild the phase branch on `develop`, so `trunk`'s commit is no longer
    /// an ancestor of it.
    fn rebase_phase_off_trunk(root: &Path) {
        git(
            root,
            &["rebase", "-q", "--onto", "develop", "trunk", PHASE_BRANCH],
        );
        git(root, &["checkout", "-q", "develop"]);
    }

    /// The revision and notice of an `At` answer.
    fn measured_at(start: MeasureStart) -> (Revision, Option<String>) {
        match start {
            MeasureStart::At { revision, notice } => (revision, notice),
            other => panic!("expected At, got {other:?}"),
        }
    }

    /// The reason of an `Unmeasured` answer.
    fn unmeasured(start: MeasureStart) -> String {
        match start {
            MeasureStart::Unmeasured { reason } => reason,
            other => panic!("expected Unmeasured, got {other:?}"),
        }
    }

    /// The message of a `Refused` answer.
    fn refused(start: MeasureStart) -> String {
        match start {
            MeasureStart::Refused { message } => message,
            other => panic!("expected Refused, got {other:?}"),
        }
    }

    /// D-13.4: while the base branch exists it is the start, as the commit it
    /// points to now, with no notice; the recorded fork commit and a tag with
    /// the base's name do not matter. Control: the tag, the fork commit and the
    /// base sit on three commits.
    #[test]
    fn measure_start_prefers_the_base_branch_while_it_exists() {
        let (repo, fork) = forked_phase();
        let root = repo.path();
        git(root, &["checkout", "-q", "trunk"]);
        commit_file(root, "trunk-moved.txt");
        git(root, &["checkout", "-q", "develop"]);
        git(root, &["tag", "trunk", PHASE_BRANCH]);
        let base = rev_parse(root, "refs/heads/trunk");
        let tag = rev_parse(root, "trunk");
        assert!(base != fork && base != tag && tag != fork, "control");

        for recorded in [None, Some(fork.as_str())] {
            assert_eq!(
                measure_start(root, "trunk", recorded, PHASE_BRANCH),
                MeasureStart::At {
                    revision: Revision::commit(&base),
                    notice: None,
                },
                "recorded: {recorded:?}"
            );
        }
    }

    /// D-13.4 (review R8): the choice is a commit, so a base deleted after it
    /// still gives the count it gave before. Control: the range that starts at
    /// the base's ref fails once the branch is gone.
    #[test]
    fn measure_start_still_counts_after_the_base_is_deleted() {
        let (repo, fork) = forked_phase();
        let root = repo.path();
        let tip = Revision::local_branch(PHASE_BRANCH);
        let count = |start: &Revision| {
            let output = crate::test_support::git_command(root)
                .args(["rev-list", "--count", &start.range_to(&tip)])
                .output()
                .expect("rev-list");
            output
                .status
                .success()
                .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
        };
        let (chosen, _) = measured_at(measure_start(root, "trunk", Some(&fork), PHASE_BRANCH));
        assert_eq!(count(&chosen).as_deref(), Some("2"));

        git(root, &["branch", "-D", "trunk"]);
        assert_eq!(
            count(&Revision::local_branch("trunk")),
            None,
            "control: the ref's name no longer starts a range"
        );
        assert_eq!(count(&chosen).as_deref(), Some("2"));
    }

    /// D-13.4: with the base gone, the recorded fork commit is the start and the
    /// notice names the deleted base and the commit. A tag with the base's name
    /// does not stand in for the branch.
    #[test]
    fn measure_start_falls_back_to_the_fork_commit_with_a_notice() {
        let (repo, fork) = forked_phase();
        let root = repo.path();
        git(root, &["branch", "-D", "trunk"]);
        git(root, &["tag", "trunk", PHASE_BRANCH]);

        let (revision, notice) =
            measured_at(measure_start(root, "trunk", Some(&fork), PHASE_BRANCH));
        assert_eq!(revision, Revision::commit(&fork));
        let notice = notice.expect("a notice");
        assert!(
            notice.contains("`trunk`") && notice.contains(&fork[..7]) && !notice.contains(&fork),
            "{notice}"
        );
    }

    /// D-13.4: with the base gone and the phase branch rebuilt elsewhere, the
    /// fork commit says nothing about the phase's commits, so this stops.
    /// Control: before the rebuild the same call measures.
    #[test]
    fn measure_start_refuses_after_a_rebase() {
        let (repo, fork) = forked_phase();
        let root = repo.path();
        rebase_phase_off_trunk(root);
        // The base still exists: no stop.
        measured_at(measure_start(root, "trunk", Some(&fork), PHASE_BRANCH));

        git(root, &["branch", "-D", "trunk"]);
        let message = refused(measure_start(root, "trunk", Some(&fork), PHASE_BRANCH));
        assert!(
            message.contains("`trunk`") && message.contains(&fork),
            "{message}"
        );
    }

    /// D-13.4: a state an older binary wrote has no fork commit, so a deleted
    /// base leaves nothing to compare: not measured, and not the stop.
    #[test]
    fn measure_start_is_unmeasured_without_a_fork_commit() {
        let (repo, _) = forked_phase();
        let root = repo.path();
        git(root, &["branch", "-D", "trunk"]);
        let reason = unmeasured(measure_start(root, "trunk", None, PHASE_BRANCH));
        assert!(
            reason.contains("`trunk`") && reason.contains("no fork commit was recorded"),
            "{reason}"
        );
    }

    /// A-06: a git child that could not start answers nothing. Same fixture as
    /// `phase_commit_count_reports_none_when_git_cannot_run`.
    #[test]
    fn measure_start_is_unmeasured_when_git_cannot_run() {
        let dir = tempfile::tempdir().unwrap();
        let unspawnable_root = dir.path().join("this-directory-does-not-exist");
        assert!(!unspawnable_root.exists(), "the fixture depends on this");
        let id = "0123456789abcdef0123456789abcdef01234567";
        for recorded in [None, Some(id)] {
            let reason = unmeasured(measure_start(
                &unspawnable_root,
                "trunk",
                recorded,
                PHASE_BRANCH,
            ));
            assert!(reason.contains("`trunk`"), "{reason}");
        }
    }

    /// A-06: `merge-base` exits 128 for an id that names no object. Git did not
    /// say "no ancestor", so this is not the stop. Control: the rebuilt branch,
    /// where it exits 1, is Refused.
    #[test]
    fn measure_start_is_unmeasured_when_the_fork_commit_cannot_be_read() {
        let (repo, fork) = forked_phase();
        let root = repo.path();
        rebase_phase_off_trunk(root);
        git(root, &["branch", "-D", "trunk"]);
        let absent = "0123456789abcdef0123456789abcdef01234567";
        let reason = unmeasured(measure_start(root, "trunk", Some(absent), PHASE_BRANCH));
        assert!(
            reason.contains("`trunk`") && reason.contains(absent),
            "{reason}"
        );

        refused(measure_start(root, "trunk", Some(&fork), PHASE_BRANCH));
    }

    /// Outside a repository `show-ref` runs and exits 128. That is no word that
    /// the branch is gone, so the base's ref stays the start and the read that
    /// follows reports what it finds. Control: inside a repository the same
    /// call returns a commit id.
    #[test]
    fn measure_start_outside_a_repository_keeps_the_base_ref() {
        let dir = tempfile::tempdir().unwrap();
        let id = "0123456789abcdef0123456789abcdef01234567";
        for recorded in [None, Some(id)] {
            assert_eq!(
                measure_start(dir.path(), "trunk", recorded, PHASE_BRANCH),
                MeasureStart::At {
                    revision: Revision::local_branch("trunk"),
                    notice: None,
                },
                "recorded: {recorded:?}"
            );
        }
        let (repo, fork) = forked_phase();
        let (inside, _) = measured_at(measure_start(repo.path(), "trunk", None, PHASE_BRANCH));
        assert_eq!(inside, Revision::commit(&fork));
    }

    /// T-az5-01 (#658): the fork of a `--no-worktree` run and the checkout that undoes one are
    /// refused when they would replace a file that is ignored here and tracked there. The file
    /// keeps its bytes, HEAD stays and no branch is made. Control: without such a file both work.
    #[test]
    fn a_checkout_keeps_an_ignored_file_the_target_tracks() {
        let phase = PhaseId::new(12);
        let alternate = Revision::local_branch("alternate");
        for (rules, kept) in [
            (".gitignore", "settings"),
            (".git/info/exclude", "settings"),
            // A directory where the target has a file.
            (".gitignore", "settings/notes"),
        ] {
            let repo = init_repo();
            let root = repo.path();
            git(root, &["checkout", "-q", "-b", "alternate"]);
            commit_file(root, "settings");
            git(root, &["checkout", "-q", "develop"]);
            std::fs::write(root.join(rules), "settings\n").unwrap();
            git(root, &["add", "."]);
            git(root, &["commit", "-q", "--allow-empty", "-m", "rules"]);
            let kept = root.join(kept);
            std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
            std::fs::write(&kept, "mine\n").unwrap();

            let fork = |flow: GitFlow| flow.feature_start_at(phase, &alternate).map(|_| ());
            let restore = |flow: GitFlow| flow.checkout("alternate");
            for name in ["fork", "restore"] {
                let result = match name {
                    "fork" => fork(flow(root)),
                    _ => restore(flow(root)),
                };
                assert_eq!(
                    std::fs::read_to_string(&kept).ok().as_deref(),
                    Some("mine\n"),
                    "the {name} replaced the ignored file, with the rule in {rules}"
                );
                let refusal = result.expect_err(name).to_string();
                assert!(refusal.contains("settings"), "{name}: {refusal}");
                assert_eq!(current_branch(root), "develop", "{name}");
                assert!(!flow(root).branch_exists("feature/phase-12"), "{name}");
            }

            let in_the_way = root.join("settings");
            if in_the_way.is_dir() {
                std::fs::remove_dir_all(in_the_way).unwrap();
            } else {
                std::fs::remove_file(in_the_way).unwrap();
            }
            restore(flow(root)).unwrap();
            fork(flow(root)).unwrap();
            assert_eq!(current_branch(root), "feature/phase-12");
        }
    }

    #[test]
    fn merge_of_missing_branch_is_an_error() {
        let repo = init_repo();
        let root = repo.path();
        // A merge for a phase that was never started: checkout develop
        // succeeds, but merging the nonexistent feature branch fails.
        let err = flow(root)
            .merge_feature_into_develop(PhaseId::new(99))
            .unwrap_err();
        assert!(matches!(err, GitError::Command(_)));
    }

    // -----------------------------------------------------------------
    // 20d: publish-order helpers (pure, no I/O)
    // -----------------------------------------------------------------

    #[test]
    fn workspace_member_paths_parses_multiline_array() {
        let contents = "[workspace]\nresolver = \"2\"\nmembers = [\n    \"crates/devflow-core\",\n    \"crates/devflow-cli\",\n]\n";
        assert_eq!(
            workspace_member_paths(contents),
            vec![
                "crates/devflow-core".to_string(),
                "crates/devflow-cli".to_string()
            ]
        );
    }

    #[test]
    fn package_name_reads_the_package_section() {
        let contents = "[package]\nname = \"devflow-core\"\nversion.workspace = true\n";
        assert_eq!(package_name(contents), Some("devflow-core".to_string()));
    }

    #[test]
    fn member_depends_on_matches_dotted_workspace_shorthand() {
        let contents = "[package]\nname = \"devflow\"\n\n[dependencies]\ndevflow-core.workspace = true\nclap.workspace = true\n";
        assert!(member_depends_on(contents, "devflow-core"));
        assert!(!member_depends_on(contents, "serde"));
    }

    /// WR-03 (phase 20 review): the equally-valid expanded long-form TOML
    /// section syntax (`[dependencies.NAME]`) parses to a section header of
    /// `"dependencies.NAME"`, never equal to the plain `"dependencies"` the
    /// inline-table branch checks against — this must still be recognized
    /// as a dependency edge.
    #[test]
    fn member_depends_on_matches_long_form_dependency_section() {
        let contents = "[package]\nname = \"devflow\"\n\n[dependencies.devflow-core]\nworkspace = true\n\n[dependencies.clap]\nversion = \"4\"\n";
        assert!(member_depends_on(contents, "devflow-core"));
        assert!(member_depends_on(contents, "clap"));
        assert!(!member_depends_on(contents, "serde"));
    }

    #[test]
    fn topo_sort_orders_dependency_before_dependent() {
        let names = vec!["devflow".to_string(), "devflow-core".to_string()];
        let edges = vec![("devflow".to_string(), "devflow-core".to_string())];
        assert_eq!(
            topo_sort(names, edges),
            vec!["devflow-core".to_string(), "devflow".to_string()]
        );
    }

    #[test]
    fn topo_sort_falls_back_to_input_order_on_a_cycle() {
        // A genuine cyclic dependency would already fail `cargo build`
        // long before this check runs — this just proves no infinite loop.
        let names = vec!["a".to_string(), "b".to_string()];
        let edges = vec![
            ("a".to_string(), "b".to_string()),
            ("b".to_string(), "a".to_string()),
        ];
        let result = topo_sort(names, edges);
        assert_eq!(result.len(), 2);
    }

    #[test]
    fn publish_order_derives_core_before_cli_from_a_fixture_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\n    \"crates/devflow-core\",\n    \"crates/devflow-cli\",\n]\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("crates/devflow-core")).unwrap();
        std::fs::write(
            root.join("crates/devflow-core/Cargo.toml"),
            "[package]\nname = \"devflow-core\"\n\n[dependencies]\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("crates/devflow-cli")).unwrap();
        std::fs::write(
            root.join("crates/devflow-cli/Cargo.toml"),
            "[package]\nname = \"devflow\"\n\n[dependencies]\ndevflow-core.workspace = true\n",
        )
        .unwrap();

        assert_eq!(
            publish_order(root),
            vec!["devflow-core".to_string(), "devflow".to_string()]
        );
    }

    /// WR-03 (phase 20 review): a workspace member manifest written with
    /// the long-form `[dependencies.devflow-core]` section (rather than the
    /// inline `[dependencies]\ndevflow-core.workspace = true` form) must
    /// still contribute its dependency edge to `publish_order`'s topo-sort
    /// — the release-safety-critical crates.io publish order this
    /// self-pin regression would otherwise silently get wrong.
    #[test]
    fn publish_order_recognizes_long_form_dependency_section_self_dependency() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\n    \"crates/devflow-core\",\n    \"crates/devflow-cli\",\n]\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("crates/devflow-core")).unwrap();
        std::fs::write(
            root.join("crates/devflow-core/Cargo.toml"),
            "[package]\nname = \"devflow-core\"\n\n[dependencies]\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("crates/devflow-cli")).unwrap();
        std::fs::write(
            root.join("crates/devflow-cli/Cargo.toml"),
            "[package]\nname = \"devflow\"\n\n[dependencies.devflow-core]\nworkspace = true\n",
        )
        .unwrap();

        assert_eq!(
            publish_order(root),
            vec!["devflow-core".to_string(), "devflow".to_string()],
            "the long-form dependency section must still order devflow-core before devflow"
        );
    }

    /// A workspace member whose manifest sets `publish = false` (repo tooling
    /// such as `tools/release-preflight`) is never uploaded to crates.io, so
    /// it has no place in the publish order, even though it depends on the
    /// core crate and would otherwise sort after it.
    #[test]
    fn publish_order_skips_an_unpublished_member() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\n    \"crates/devflow-core\",\n    \"crates/devflow-cli\",\n    \
             \"tools/release-preflight\",\n]\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("crates/devflow-core")).unwrap();
        std::fs::write(
            root.join("crates/devflow-core/Cargo.toml"),
            "[package]\nname = \"devflow-core\"\n\n[dependencies]\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("crates/devflow-cli")).unwrap();
        std::fs::write(
            root.join("crates/devflow-cli/Cargo.toml"),
            "[package]\nname = \"devflow\"\n\n[dependencies]\ndevflow-core.workspace = true\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("tools/release-preflight")).unwrap();
        std::fs::write(
            root.join("tools/release-preflight/Cargo.toml"),
            "[package]\nname = \"release-preflight\"\npublish = false\n\n\
             [dependencies]\ndevflow-core.workspace = true\n",
        )
        .unwrap();

        assert_eq!(
            publish_order(root),
            vec!["devflow-core".to_string(), "devflow".to_string()],
            "a `publish = false` member must not appear in the crates.io publish order"
        );
    }

    // -----------------------------------------------------------------
    // 20d: origin/main ancestor check (no fetch)
    // -----------------------------------------------------------------

    #[test]
    fn origin_main_ancestor_status_is_ref_absent_without_a_remote() {
        let repo = init_repo();
        let root = repo.path();
        assert_eq!(origin_main_ancestor_status(root), AncestorStatus::RefAbsent);
    }

    #[test]
    fn origin_main_ancestor_status_is_ancestor_when_head_is_up_to_date() {
        let repo = init_repo();
        let root = repo.path();
        let head = crate::test_support::git_command(root)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let head_sha = String::from_utf8_lossy(&head.stdout).trim().to_string();
        git(root, &["update-ref", "refs/remotes/origin/main", &head_sha]);
        assert_eq!(origin_main_ancestor_status(root), AncestorStatus::Ancestor);
    }

    /// IN-03 (#655): a tag or a local branch named `origin/main` is not the remote-tracking
    /// branch, neither in place of a missing one nor before a diverged one.
    #[test]
    fn origin_main_ancestor_status_reads_only_the_remote_tracking_branch() {
        for shadow in ["refs/tags/origin/main", "refs/heads/origin/main"] {
            let repo = init_repo();
            let root = repo.path();
            git(root, &["update-ref", shadow, "HEAD"]);
            assert_eq!(
                origin_main_ancestor_status(root),
                AncestorStatus::RefAbsent,
                "{shadow}"
            );

            git(root, &["checkout", "-q", "-b", "aside"]);
            commit_file(root, "aside.txt");
            git(root, &["update-ref", "refs/remotes/origin/main", "aside"]);
            git(root, &["checkout", "-q", "develop"]);
            assert_eq!(
                origin_main_ancestor_status(root),
                AncestorStatus::Diverged,
                "{shadow}"
            );
        }
    }

    // -----------------------------------------------------------------
    // release-preflight verify: ref_is_ancestor (arbitrary ref pair)
    // -----------------------------------------------------------------

    #[test]
    fn ref_is_ancestor_is_ref_absent_without_remote_refs() {
        let repo = init_repo();
        let root = repo.path();
        assert_eq!(
            ref_is_ancestor(root, "origin/main", "origin/develop"),
            AncestorStatus::RefAbsent
        );
    }

    #[test]
    fn ref_is_ancestor_is_ancestor_when_the_refs_are_in_order() {
        let repo = init_repo();
        let root = repo.path();
        let head = crate::test_support::git_command(root)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let head_sha = String::from_utf8_lossy(&head.stdout).trim().to_string();
        git(root, &["update-ref", "refs/remotes/origin/main", &head_sha]);
        git(
            root,
            &["update-ref", "refs/remotes/origin/develop", &head_sha],
        );
        assert_eq!(
            ref_is_ancestor(root, "origin/main", "origin/develop"),
            AncestorStatus::Ancestor
        );
    }

    /// The case `release-preflight verify` exists for: `main` and `develop` point at
    /// unrelated commits (main is a squash-merge lineage), so neither is an
    /// ancestor of the other — the "sync skipped" state that makes the next
    /// release PR conflict against a stale merge-base.
    #[test]
    fn ref_is_ancestor_is_diverged_for_unrelated_commits() {
        let repo = init_repo();
        let root = repo.path();

        // develop is checked out at commit A. Build an unrelated orphan commit
        // for "main" (a squash-merge-shaped lineage that never descends from A).
        git(root, &["checkout", "--orphan", "orphan-main"]);
        commit_file(root, "orphan.txt");
        let orphan = crate::test_support::git_command(root)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let orphan_sha = String::from_utf8_lossy(&orphan.stdout).trim().to_string();

        git(root, &["checkout", "-q", "develop"]);
        let develop = crate::test_support::git_command(root)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let develop_sha = String::from_utf8_lossy(&develop.stdout).trim().to_string();

        git(
            root,
            &["update-ref", "refs/remotes/origin/main", &orphan_sha],
        );
        git(
            root,
            &["update-ref", "refs/remotes/origin/develop", &develop_sha],
        );
        assert_eq!(
            ref_is_ancestor(root, "origin/main", "origin/develop"),
            AncestorStatus::Diverged
        );
    }

    // -----------------------------------------------------------------
    // 27-01 (D-03): the scrubbing constructor holds under a hostile GIT_DIR
    // -----------------------------------------------------------------

    /// D-03: a real spawned `git` process built through the constructor
    /// resolves the caller-supplied root even when `GIT_DIR` points at an
    /// unrelated repository — proven by a subprocess test, not by
    /// inspecting the `Command` object alone.
    #[test]
    fn hermetic_command_resolves_caller_root_even_under_a_hostile_git_dir() {
        let real_repo = init_repo();
        let real_root = real_repo.path();

        let foreign_repo = TempDir::new().unwrap();
        git(foreign_repo.path(), &["init", "-q"]);

        let output = git_command(real_root)
            .args(["rev-parse", "--show-toplevel"])
            // Hostile injection chained AFTER the constructor — the
            // strongest form of the claim: `--show-toplevel` must still
            // resolve `real_root`, not `foreign_repo`.
            .env("GIT_DIR", foreign_repo.path().join(".git"))
            .output()
            .expect("spawn git");
        assert!(
            output.status.success(),
            "rev-parse --show-toplevel failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let resolved = std::fs::canonicalize(String::from_utf8_lossy(&output.stdout).trim())
            .expect("canonicalize resolved toplevel");
        let expected = std::fs::canonicalize(real_root).expect("canonicalize real_root");
        assert_eq!(
            resolved, expected,
            "hermetic_command must resolve real_root even with a foreign GIT_DIR set"
        );
    }

    /// D-03: `origin_main_ancestor_status` produces the correct answer
    /// under a hostile `GIT_DIR` where it previously did not. Setting a
    /// process-global env var is forbidden (Rust 2024 `unsafe`, unsound
    /// under threaded tests — Phase 25 D-14), so this proves the property
    /// the way the constructor guarantees it, in two parts: (a) the
    /// `Command` this code path builds via `git_command` is
    /// unconditionally scrubbed — no bypass parameter, no env-var check,
    /// no config lookup (D-01), asserted directly on the built `Command`;
    /// (b) the actual mechanism `origin_main_ancestor_status` now depends
    /// on — scrubbed, with nothing in production code re-adding `GIT_DIR`
    /// afterward — reaches the correct answer for a real spawn. (A literal
    /// unscrubbed `Command::new("git")` reproduction chaining a hostile
    /// `.env("GIT_DIR", foreign)` on top was deliberately NOT added here:
    /// verified empirically against this machine's git 2.55.0 that doing
    /// so genuinely redirects `merge-base --is-ancestor`'s ref resolution
    /// to the foreign repo — unlike `--show-toplevel` above, which falls
    /// back to cwd when `GIT_WORK_TREE` is unset — so re-adding it here
    /// would both prove nothing new beyond (a) and inflate git.rs's
    /// unscrubbed-call-site count past the 7 sites this task deliberately
    /// leaves for 27-02.)
    #[test]
    fn origin_main_ancestor_status_holds_under_a_hostile_git_dir() {
        let repo = init_repo();
        let root = repo.path();
        let head = crate::test_support::git_command(root)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let head_sha = String::from_utf8_lossy(&head.stdout).trim().to_string();
        git(root, &["update-ref", "refs/remotes/origin/main", &head_sha]);

        // (a) unconditionally scrubbed.
        let cmd = git_command(root);
        assert!(
            cmd.get_envs()
                .any(|(key, value)| key == "GIT_DIR" && value.is_none()),
            "origin_main_ancestor_status's own Command must mark GIT_DIR for removal"
        );

        // (b) the actual, scrubbed mechanism reaches the correct answer.
        assert_eq!(origin_main_ancestor_status(root), AncestorStatus::Ancestor);
    }

    // -----------------------------------------------------------------
    // 27-01: hermetic git command construction (moved from test_support,
    // now the canonical, always-compiled home — 999.37/999.39/27-01)
    // -----------------------------------------------------------------

    /// The contract callers depend on, asserted on the built command rather
    /// than inferred: every redirecting variable is marked for removal.
    #[test]
    fn git_command_marks_every_redirecting_var_for_removal() {
        let cmd = git_command(Path::new("/tmp"));
        let removed: Vec<&str> = cmd
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .filter_map(|(key, _)| key.to_str())
            .collect();

        for var in REPO_LOCAL_GIT_VARS.iter().chain(ALSO_REDIRECTING_GIT_VARS) {
            assert!(
                removed.contains(var),
                "{var} is not cleared by git_command — a fixture inheriting it \
                 would operate on that repository instead of its tempdir"
            );
        }
    }

    /// GIT_EXEC_PATH must survive: clearing it can break git's own helper
    /// lookup on installations that rely on it, and it cannot redirect
    /// repository resolution.
    #[test]
    fn git_command_preserves_git_exec_path() {
        let cmd = git_command(Path::new("/tmp"));
        assert!(
            !cmd.get_envs()
                .any(|(key, value)| key == "GIT_EXEC_PATH" && value.is_none()),
            "GIT_EXEC_PATH must not be cleared"
        );
    }

    /// Guards the hard-coded list against a git upgrade that adds a
    /// repository-local variable. If this fails, add the new name to
    /// `REPO_LOCAL_GIT_VARS` — do not delete the assertion.
    #[test]
    fn local_env_vars_match_git() {
        let output = git_command(Path::new("/tmp"))
            .args(["rev-parse", "--local-env-vars"])
            .output()
            .expect("run `git rev-parse --local-env-vars`");
        assert!(
            output.status.success(),
            "`git rev-parse --local-env-vars` failed"
        );

        let mut from_git: Vec<String> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect();
        let mut ours: Vec<String> = REPO_LOCAL_GIT_VARS
            .iter()
            .map(|v| (*v).to_string())
            .collect();
        from_git.sort();
        ours.sort();

        assert_eq!(
            ours, from_git,
            "REPO_LOCAL_GIT_VARS has drifted from `git rev-parse --local-env-vars`"
        );
    }
}
