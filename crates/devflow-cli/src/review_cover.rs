//! Whether the newest external review note covers the code at HEAD (#644), said at a
//! gate that takes a sign-off: a live proof collected over code that is still to be
//! reviewed may have to be collected again. It informs only: no route reads it.
//!
//! The notes live under [`NOTES_REF`], one per reviewed commit, written by the
//! operator's own tooling. A repository without that ref does not use them and gets no
//! sentence.

use devflow_core::git::git_command;
use std::collections::HashSet;
use std::path::Path;

/// The notes ref a completed external review is recorded under.
const NOTES_REF: &str = "refs/notes/external-review";

/// What the notes say about the code at HEAD.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ReviewCover {
    /// The repository has no review notes ref.
    NotUsed,
    /// The newest reviewed commit has HEAD's code; holds its id.
    Covered(String),
    /// Code outside `.planning/` differs from the newest reviewed commit's.
    Changed(String),
    /// The ref exists and no commit HEAD contains has a note.
    NoneOnBranch,
}

/// Run git in `root` and return its exit code and stdout. An exit code outside
/// `allowed` is an error, so a failed read never passes for an answer.
fn git(
    root: &Path,
    env: &[(&str, &str)],
    args: &[&str],
    allowed: &[i32],
) -> Result<(i32, String), String> {
    // An inherited `GIT_LITERAL_PATHSPECS` would turn the pathspec magic below into
    // file names, and every comparison into "no difference".
    let output = git_command(root)
        .arg("--no-literal-pathspecs")
        .args(args)
        .envs(env.iter().copied())
        .output()
        .map_err(|error| format!("git {} could not run: {error}", args[0]))?;
    match output.status.code() {
        Some(code) if allowed.contains(&code) => {
            Ok((code, String::from_utf8_lossy(&output.stdout).into_owned()))
        }
        _ => Err(format!(
            "git {} exited {}: {}",
            args[0],
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

/// Read the cover of `root`'s HEAD: the newest commit HEAD contains that has a note,
/// compared with HEAD over every path but the top-level `.planning/`. Commits only:
/// uncommitted changes in the worktree are not compared, and the sentence says so.
fn read_cover(root: &Path) -> Result<ReviewCover, String> {
    read_cover_in(root, &[])
}

/// [`read_cover`] with `env` added to each git it runs, so a test can stand in for a
/// setting inherited from the caller's environment.
fn read_cover_in(root: &Path, env: &[(&str, &str)]) -> Result<ReviewCover, String> {
    // `for-each-ref` also lists refs under the name, so the ref itself is looked for.
    let (_, refs) = git(
        root,
        env,
        &["for-each-ref", "--format=%(refname)", NOTES_REF],
        &[0],
    )?;
    if !refs.lines().any(|name| name == NOTES_REF) {
        return Ok(ReviewCover::NotUsed);
    }
    // A shallow clone's history stops short: the newest reviewed commit it shows may not
    // be the newest there is, and "none" is not known. Unknown, whatever it shows.
    let (_, shallow) = git(root, env, &["rev-parse", "--is-shallow-repository"], &[0])?;
    if shallow.trim() != "false" {
        return Err("the clone is shallow, so its history is not all here".to_string());
    }
    let notes_arg = format!("--ref={NOTES_REF}");
    let (_, notes) = git(root, env, &["notes", &notes_arg, "list"], &[0])?;
    let reviewed: HashSet<&str> = notes
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();
    // Topological, so a reviewed commit is never listed after one of its ancestors
    // whatever the commit dates say.
    let (_, commits) = git(root, env, &["rev-list", "--topo-order", "HEAD"], &[0])?;
    let Some(newest) = commits.lines().find(|commit| reviewed.contains(commit)) else {
        return Ok(ReviewCover::NoneOnBranch);
    };
    let (code, _) = git(
        root,
        env,
        &[
            "diff",
            "--quiet",
            "--no-ext-diff",
            "--ignore-submodules=none",
            newest,
            "HEAD",
            "--",
            ":(top)",
            ":(top,exclude).planning",
        ],
        &[0, 1],
    )?;
    Ok(if code == 0 {
        ReviewCover::Covered(newest.to_string())
    } else {
        ReviewCover::Changed(newest.to_string())
    })
}

/// The sentence a sign-off gate's context carries, with a leading space; empty when the
/// repository records no external reviews. It names no answer. A failed read says so,
/// and its detail goes to the log only, as the context is also written to the event log.
pub(crate) fn sentence(root: &Path) -> String {
    let short = |commit: &str| commit.chars().take(12).collect::<String>();
    match read_cover(root) {
        Ok(ReviewCover::NotUsed) => String::new(),
        Ok(ReviewCover::Covered(commit)) => format!(
            " The newest external review note, on {}, covers the code committed at HEAD \
             (uncommitted changes are not compared).",
            short(&commit)
        ),
        Ok(ReviewCover::Changed(commit)) => format!(
            " Warning: code changed after the newest external review note, on {}. A live proof \
             collected now may have to be repeated if a review of the new code leads to a change.",
            short(&commit)
        ),
        Ok(ReviewCover::NoneOnBranch) => " Warning: no commit on this branch has an external \
             review note. A live proof collected now may have to be repeated if a review leads \
             to a change."
            .to_string(),
        Err(error) => {
            tracing::warn!("the external review notes could not be read: {error}");
            " Whether an external review covers the current code could not be read from git."
                .to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::test_support::git_command as test_git;

    fn run(root: &Path, args: &[&str]) -> String {
        run_env(root, &[], args)
    }

    fn run_env(root: &Path, env: &[(&str, &str)], args: &[&str]) -> String {
        let output = test_git(root)
            .envs(env.iter().copied())
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// Commit `text` at `path` and return the commit's id.
    fn commit(root: &Path, path: &str, text: &str) -> String {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
        run(root, &["add", "-A"]);
        run(root, &["commit", "-q", "-m", path]);
        run(root, &["rev-parse", "HEAD"])
    }

    fn review(root: &Path, commit: &str) {
        let notes_arg = format!("--ref={NOTES_REF}");
        run(
            root,
            &["notes", &notes_arg, "add", "-m", "reviewed", commit],
        );
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        run(dir.path(), &["init", "-q"]);
        dir
    }

    /// #644: only `.planning/` moving keeps the cover; any other path ends it, a nested
    /// `.planning/` included, and reviewing the new commit restores it.
    #[test]
    fn only_planning_changes_keep_the_cover() {
        let dir = repo();
        let root = dir.path();
        let first = commit(root, "src/a.rs", "one");
        assert_eq!(read_cover(root), Ok(ReviewCover::NotUsed));
        assert_eq!(sentence(root), "", "a repository without the notes");

        review(root, &first);
        assert_eq!(read_cover(root), Ok(ReviewCover::Covered(first.clone())));
        commit(root, ".planning/STATE.md", "state");
        assert_eq!(read_cover(root), Ok(ReviewCover::Covered(first.clone())));
        assert!(!sentence(root).contains("Warning"), "{}", sentence(root));

        commit(root, "crates/x/.planning/kept.md", "code side");
        assert_eq!(read_cover(root), Ok(ReviewCover::Changed(first.clone())));
        let second = commit(root, "src/a.rs", "two");
        assert_eq!(read_cover(root), Ok(ReviewCover::Changed(first.clone())));
        let warned = sentence(root);
        assert!(
            warned.contains("Warning: code changed") && warned.contains(&first[..12]),
            "{warned}"
        );

        review(root, &second);
        assert_eq!(read_cover(root), Ok(ReviewCover::Covered(second)));
    }

    /// The paths are the repository's, whatever directory the read starts in.
    #[test]
    fn a_read_from_a_subdirectory_sees_the_whole_tree() {
        let dir = repo();
        let root = dir.path();
        let first = commit(root, "sub/a.rs", "one");
        review(root, &first);
        commit(root, "other/b.rs", "two");
        assert_eq!(
            read_cover(&root.join("sub")),
            Ok(ReviewCover::Changed(first))
        );
    }

    /// A note on a commit HEAD does not contain is not this branch's review.
    #[test]
    fn a_note_on_another_branch_is_no_cover() {
        let dir = repo();
        let root = dir.path();
        commit(root, "a", "one");
        run(root, &["checkout", "-q", "-b", "other"]);
        let elsewhere = commit(root, "b", "two");
        review(root, &elsewhere);
        run(root, &["checkout", "-q", "-"]);
        assert_eq!(read_cover(root), Ok(ReviewCover::NoneOnBranch));
        assert!(sentence(root).contains("no commit on this branch"));
    }

    /// A ref under the notes ref's name is not the notes ref: nothing is said.
    #[test]
    fn a_ref_under_the_name_is_not_the_notes_ref() {
        let dir = repo();
        let root = dir.path();
        let first = commit(root, "a", "one");
        run(
            root,
            &[
                "notes",
                "--ref=refs/notes/external-review/codex",
                "add",
                "-m",
                "r",
                &first,
            ],
        );
        assert_eq!(read_cover(root), Ok(ReviewCover::NotUsed));
        assert_eq!(sentence(root), "");
    }

    /// A textconv filter that renders two blobs alike does not hide the change: with
    /// `--no-ext-diff` the comparison is by object id, never by filtered content.
    #[test]
    fn a_textconv_filter_does_not_hide_a_change() {
        let dir = repo();
        let root = dir.path();
        let first = commit(root, "src/a.rs", "one");
        review(root, &first);
        std::fs::create_dir_all(root.join(".git/info")).unwrap();
        std::fs::write(root.join(".git/info/attributes"), "src/a.rs diff=same\n").unwrap();
        run(root, &["config", "diff.same.textconv", "echo same #"]);
        commit(root, "src/a.rs", "two");
        assert_eq!(read_cover(root), Ok(ReviewCover::Changed(first)));
    }

    /// A depth-1 clone of `root` under `clones`, with the review notes fetched.
    fn shallow_clone(root: &Path, clones: &Path, name: &str) -> std::path::PathBuf {
        let source = format!("file://{}", root.display());
        run(clones, &["clone", "-q", "--depth", "1", &source, name]);
        let clone = clones.join(name);
        run(
            &clone,
            &["fetch", "-q", "origin", &format!("{NOTES_REF}:{NOTES_REF}")],
        );
        clone
    }

    /// A shallow clone is unknown, never "no review" and never "covered": with the
    /// reviewed commit missing, and with HEAD itself reviewed. Control: the full
    /// repository reads the same notes as covering HEAD.
    #[test]
    fn a_shallow_clone_is_unknown() {
        let dir = repo();
        let root = dir.path();
        let first = commit(root, "a", "one");
        review(root, &first);
        let head = commit(root, "b", "two");
        let clones = tempfile::tempdir().unwrap();
        let lacking = shallow_clone(root, clones.path(), "lacking");
        assert!(read_cover(&lacking).is_err(), "{:?}", read_cover(&lacking));
        assert!(sentence(&lacking).contains("could not be read"));

        review(root, &head);
        let holding = shallow_clone(root, clones.path(), "holding");
        assert!(read_cover(&holding).is_err(), "{:?}", read_cover(&holding));
        assert_eq!(read_cover(root), Ok(ReviewCover::Covered(head)));
    }

    /// `GIT_LITERAL_PATHSPECS` inherited from the caller would read the pathspec magic
    /// as file names and every comparison as "no difference".
    #[test]
    fn an_inherited_literal_pathspecs_setting_does_not_hide_a_change() {
        let dir = repo();
        let root = dir.path();
        let first = commit(root, "src/a.rs", "one");
        review(root, &first);
        commit(root, "src/a.rs", "two");
        assert_eq!(
            read_cover_in(root, &[("GIT_LITERAL_PATHSPECS", "1")]),
            Ok(ReviewCover::Changed(first))
        );
    }

    /// A submodule the project tells `git diff` to ignore still ends the cover when the
    /// commit it points at moves.
    #[test]
    fn an_ignored_submodule_moving_ends_the_cover() {
        let sub = repo();
        let one = commit(sub.path(), "s", "one");
        let two = commit(sub.path(), "s", "two");
        let dir = repo();
        let root = dir.path();
        std::fs::write(
            root.join(".gitmodules"),
            "[submodule \"sub\"]\n\tpath = sub\n\turl = ./sub\n\tignore = all\n",
        )
        .unwrap();
        run(root, &["add", ".gitmodules"]);
        let link = |commit: &str| format!("160000,{commit},sub");
        run(root, &["update-index", "--add", "--cacheinfo", &link(&one)]);
        run(root, &["commit", "-q", "-m", "sub"]);
        let first = run(root, &["rev-parse", "HEAD"]);
        review(root, &first);
        run(root, &["update-index", "--cacheinfo", &link(&two)]);
        run(root, &["commit", "-q", "-m", "sub moves"]);
        assert_eq!(read_cover(root), Ok(ReviewCover::Changed(first)));
    }

    /// Commit dates do not decide which reviewed commit is the newest: a reviewed commit
    /// dated after its reviewed descendant is still the older one.
    #[test]
    fn commit_dates_do_not_reorder_reviewed_commits() {
        fn commit_at(root: &Path, path: &str, text: &str, date: &str) -> String {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
            run(root, &["add", "-A"]);
            let dates = [("GIT_AUTHOR_DATE", date), ("GIT_COMMITTER_DATE", date)];
            run_env(root, &dates, &["commit", "-q", "-m", path]);
            run(root, &["rev-parse", "HEAD"])
        }
        let dir = repo();
        let root = dir.path();
        let base = commit_at(root, "src/a.rs", "one", "2030-01-01T00:00:00Z");
        let trunk = run(root, &["symbolic-ref", "--short", "HEAD"]);
        run(root, &["checkout", "-q", "-b", "code"]);
        let code = commit_at(root, "src/a.rs", "two", "2020-01-01T00:00:00Z");
        run(root, &["checkout", "-q", &trunk]);
        commit_at(root, ".planning/p.md", "p", "2031-01-01T00:00:00Z");
        let dates = [
            ("GIT_AUTHOR_DATE", "2032-01-01T00:00:00Z"),
            ("GIT_COMMITTER_DATE", "2032-01-01T00:00:00Z"),
        ];
        run_env(
            root,
            &dates,
            &["merge", "-q", "--no-ff", "-m", "merge", "code"],
        );
        review(root, &base);
        review(root, &code);
        assert_eq!(read_cover(root), Ok(ReviewCover::Covered(code)));
    }

    /// A read git refuses is unknown, never covered and never silent.
    #[test]
    fn a_failed_read_is_never_covered() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_cover(dir.path()).is_err(), "no repository here");
        let text = sentence(dir.path());
        assert!(text.contains("could not be read"), "{text}");
        assert!(!text.contains("covers the code"), "{text}");

        // The ref names an object that is not there.
        let dir = repo();
        let root = dir.path();
        commit(root, "a", "one");
        let notes = root.join(".git/refs/notes");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(notes.join("external-review"), "1".repeat(40)).unwrap();
        assert!(read_cover(root).is_err(), "{:?}", read_cover(root));
    }
}
