//! Whether a project is set up for DevFlow (#261): the checks `start` refuses on, and
//! that `doctor` and `init` report on, so the three never judge one project differently.
//!
//! Each check reads a revision and not the checkout, because a run forks from the base
//! branch's commit whatever the primary checkout holds. A check git could not answer is
//! an `Err`, never a "no", and no text here holds an absolute path.

use crate::commands::{GSD_IGNORE_LINES, Severity};
use devflow_core::git::{Revision, git_command};
use std::path::Path;

/// Where GSD keeps a project's planning config, from the repository's root.
const CONFIG_PATH: &str = ".planning/config.json";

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
    lines[at] = (".worktrees/x", ".worktrees/");
    lines[at + 1] = (".devflow/x", ".devflow/");
    lines[at + 2] = ("devflow.toml", "devflow.toml");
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
    let read = |args: &[&str]| {
        let out = git_command(project_root)
            .args(args)
            .output()
            .map_err(|err| format!("git {}: {err}", args[0]))?;
        if out.status.success() {
            return Ok(out.stdout);
        }
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(format!("git {}: {stderr} ({})", args[0], out.status))
    };
    if read(&["ls-tree", "--full-tree", at.as_str(), "--", CONFIG_PATH])?.is_empty() {
        return Ok(BaseConfig::Missing);
    }
    read(&["show", &format!("{at}:{CONFIG_PATH}")]).map(|bytes| classify_config(&bytes))
}

/// [`base_config`] over the file's bytes.
fn classify_config(bytes: &[u8]) -> BaseConfig {
    match serde_json::from_slice::<serde_json::Value>(bytes) {
        Ok(value) if value.is_object() => BaseConfig::Object,
        Ok(_) => BaseConfig::NotAnObject,
        Err(err) => BaseConfig::Unparsable(err.to_string()),
    }
}

/// What to tell the operator about `config` on `base`, whose name came from `source`.
/// `None` when it is usable.
pub(crate) fn base_config_problem(base: &str, source: &str, config: &BaseConfig) -> Option<String> {
    let what = match config {
        BaseConfig::Object => return None,
        BaseConfig::Missing => format!("has no `{CONFIG_PATH}`"),
        BaseConfig::Unparsable(why) => {
            format!("has a `{CONFIG_PATH}` that does not parse as JSON ({why})")
        }
        BaseConfig::NotAnObject => format!("has a `{CONFIG_PATH}` that is not a JSON object"),
    };
    Some(format!(
        "base branch `{base}` (from {source}) {what}, and an unattended run needs GSD's config \
         there. Commit it on `{base}`, or run `devflow init` to set DevFlow up on the branch that \
         has it."
    ))
}

/// Stub, replaced when the tests below are made to pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommittedIgnoreFile {
    pub(crate) path: String,
    pub(crate) mode: String,
    pub(crate) blob: String,
    pub(crate) bytes: Option<Vec<u8>>,
}
pub(crate) fn committed_ignore_files(
    _: &Path,
    _: &Revision,
) -> Result<Vec<CommittedIgnoreFile>, String> {
    Ok(Vec::new())
}
pub(crate) fn missing_ignore_lines(
    _: &Path,
    _: &Revision,
    _: Option<&[u8]>,
) -> Result<Vec<&'static str>, String> {
    Ok(Vec::new())
}
fn missing_in_scratch(
    parent: &Path,
    _: &[(String, Vec<u8>)],
    _: &[(&'static str, &'static str)],
) -> Result<Vec<&'static str>, String> {
    std::fs::create_dir(parent.join("left")).unwrap();
    Ok(Vec::new())
}
pub(crate) fn tracked_derived_files(_: &Path, _: &Revision) -> Result<Vec<String>, String> {
    Ok(Vec::new())
}
fn without_absolute_paths(text: &str) -> String {
    text.to_string()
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
}
