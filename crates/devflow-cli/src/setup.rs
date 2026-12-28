//! Whether a project is set up for DevFlow (#261): the checks `start` refuses on, and
//! that `doctor` and `init` report on, so the three never judge one project differently.
//!
//! Each check reads a revision and not the checkout, because a run forks from the base
//! branch's commit whatever the primary checkout holds. A check git could not answer is
//! an `Err`, never a "no", and no text here holds an absolute path.

use devflow_core::git::{Revision, git_command};
use std::path::Path;

/// Where GSD keeps a project's planning config, from the repository's root.
const CONFIG_PATH: &str = ".planning/config.json";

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
}
