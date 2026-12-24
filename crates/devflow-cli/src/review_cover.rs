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
fn git(root: &Path, args: &[&str], allowed: &[i32]) -> Result<(i32, String), String> {
    let output = git_command(root)
        .args(args)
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
/// compared with HEAD over every path but the top-level `.planning/`.
fn read_cover(root: &Path) -> Result<ReviewCover, String> {
    let (_, notes_ref) = git(
        root,
        &["for-each-ref", "--format=%(objectname)", NOTES_REF],
        &[0],
    )?;
    if notes_ref.trim().is_empty() {
        return Ok(ReviewCover::NotUsed);
    }
    let notes_arg = format!("--ref={NOTES_REF}");
    let (_, notes) = git(root, &["notes", &notes_arg, "list"], &[0])?;
    let reviewed: HashSet<&str> = notes
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();
    let (_, commits) = git(root, &["rev-list", "HEAD"], &[0])?;
    let Some(newest) = commits.lines().find(|commit| reviewed.contains(commit)) else {
        return Ok(ReviewCover::NoneOnBranch);
    };
    let (code, _) = git(
        root,
        &[
            "diff",
            "--quiet",
            "--no-ext-diff",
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
            " The newest external review note, on {}, covers the current code.",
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
        let output = test_git(root)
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

    /// A read git refuses is unknown, never covered and never silent.
    #[test]
    fn a_failed_read_is_never_covered() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_cover(dir.path()).is_err(), "no repository here");
        let text = sentence(dir.path());
        assert!(text.contains("could not be read"), "{text}");
        assert!(!text.contains("covers the current code."), "{text}");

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
