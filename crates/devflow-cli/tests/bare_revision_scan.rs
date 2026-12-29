//! Scans that keep a bare branch name out of git's revision arguments (56 D-14, #207).
//!
//! Git reads a bare name as a tag, or as a ref directly under `refs/`, before it reads it
//! as a branch. So production code hands git a branch as a `Revision`, which spells the
//! full ref, and the first scan reports every revision argument it cannot trace to one. The
//! second pins the functions that read a base name or the phase branch prefix, so a new
//! one is looked at before it lands.
//!
//! The scan reads text, not types. It sees argument lists that start with a git verb, what
//! is chained or pushed onto them, and the arguments of the [`SINKS`]. It does not see a
//! range joined without `format!`.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The workspace root: two levels above this crate's manifest.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the crate sits two levels below the workspace root")
        .to_path_buf()
}

/// Files that are compiled for tests only, whole.
const TEST_ONLY: &[&str] = &[
    "devflow-cli/src/test_support.rs",
    "devflow-core/src/doc_check.rs",
    "devflow-core/src/fixture_scan.rs",
    "devflow-core/src/test_support.rs",
];

/// The sources of both crates as (path below `crates/`, text), without [`TEST_ONLY`].
fn production_sources() -> Vec<(String, String)> {
    let crates = workspace_root().join("crates");
    let mut pending = vec![
        crates.join("devflow-core/src"),
        crates.join("devflow-cli/src"),
    ];
    let mut sources = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("a source directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let name = path.strip_prefix(&crates).expect("below crates/");
                let name = name.display().to_string();
                if !TEST_ONLY.contains(&name.as_str()) {
                    sources.push((name, std::fs::read_to_string(&path).expect("a source")));
                }
            }
        }
    }
    sources.sort();
    sources
}

/// One revision argument that the scan cannot trace to a `Revision`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Finding {
    line: usize,
    function: String,
    argument: String,
}

/// The bare revision arguments in the production part of `source`.
fn bare_revisions(_source: &str) -> Vec<Finding> {
    Vec::new()
}

/// The production functions of `source` that read a base name or the phase branch
/// prefix, each with how it uses it.
fn base_name_readers(_source: &str) -> BTreeSet<(String, &'static str)> {
    BTreeSet::new()
}

/// Arguments in production code that the scan cannot trace to a `Revision` and that are
/// no bare branch name: (file, function, argument, why).
const ALLOWED: &[(&str, &str, &str, &str)] = &[
    (
        "devflow-cli/src/commands.rs",
        "tag_exists_and_reachable",
        "tag",
        "a release tag, looked up under refs/tags/ first; outside D-14",
    ),
    (
        "devflow-cli/src/commands.rs",
        "tag_exists_and_reachable",
        "base_branch",
        "always the production branch `main`, compared with a release tag; outside D-14",
    ),
    (
        "devflow-cli/src/init.rs",
        "ensure_top_of_main_work_tree",
        "what",
        "a `--` option written in the calls below the closure",
    ),
    (
        "devflow-cli/src/init.rs",
        "is_committed_or_target",
        "blob",
        "a blob id that `git ls-files --stage` printed",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "fast_forward_base_ref",
        "new",
        "a commit id; a sink, so its callers are scanned",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "fast_forward_base_ref",
        "expected_old",
        "a commit id; a sink, so its callers are scanned",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "ensure_base_ref_current_to",
        "rref",
        "the parameter of the closure `resolve`; a sink, so its calls are scanned",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "ensure_base_ref_current_to",
        "&local_sha",
        "a commit id that `git rev-parse` printed for the full ref",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "ensure_base_ref_current_to",
        "&remote_sha",
        "a commit id that `git rev-parse` printed for the full ref",
    ),
    (
        "devflow-cli/src/review.rs",
        "reviewer_change",
        "&base",
        "a commit id: `review_base_for`'s answer",
    ),
    (
        "devflow-cli/src/review.rs",
        "reviewer_change",
        "head",
        "a commit id that `git rev-parse HEAD` printed",
    ),
    (
        "devflow-cli/src/review.rs",
        "path_changed",
        "base",
        "a commit id; a sink, so its callers are scanned",
    ),
    (
        "devflow-cli/src/review.rs",
        "path_changed",
        "head",
        "a commit id; a sink, so its callers are scanned",
    ),
    (
        "devflow-cli/src/review.rs",
        "blob_at",
        "object.as_str()",
        "a path at a commit id; a sink, so its callers are scanned",
    ),
    (
        "devflow-cli/src/review_cover.rs",
        "read_cover_in",
        "newest",
        "a commit id that `git rev-list` printed",
    ),
    (
        "devflow-cli/src/setup.rs",
        "committed_ignore_files",
        "blob",
        "a blob id that `git ls-tree` printed",
    ),
    (
        "devflow-cli/src/staleness.rs",
        "embedded_commit_is_stale",
        "embedded_commit",
        "the commit id build.rs put into the binary",
    ),
    (
        "devflow-cli/src/staleness.rs",
        "ancestry_range_affects_build",
        "embedded_commit",
        "the commit id build.rs put into the binary",
    ),
    (
        "devflow-core/src/agent_result.rs",
        "phase_commit_count_in",
        "pathspec",
        "paths that start with their own `--`",
    ),
    (
        "devflow-core/src/git.rs",
        "range_to",
        "format!(\"{self}..{tip}\")",
        "the helper itself: both sides are a `Revision`",
    ),
    (
        "devflow-core/src/git.rs",
        "resolve_local_branch",
        "&id",
        "the commit id that `git rev-parse` printed for the full ref",
    ),
    (
        "devflow-core/src/git.rs",
        "delete_branch",
        "branch",
        "`branch -d` and `-D` take the plain name of a branch",
    ),
    (
        "devflow-core/src/git.rs",
        "rev_count",
        "range",
        "a sink, so its callers are scanned",
    ),
    (
        "devflow-core/src/git.rs",
        "ref_is_ancestor",
        "r",
        "one of the two parameters below",
    ),
    (
        "devflow-core/src/git.rs",
        "ref_is_ancestor",
        "ancestor",
        "a sink, so its callers are scanned",
    ),
    (
        "devflow-core/src/git.rs",
        "ref_is_ancestor",
        "descendant",
        "a sink, so its callers are scanned",
    ),
    (
        "devflow-core/src/git.rs",
        "measure_start",
        "fork",
        "the commit id `start` recorded in the run's state",
    ),
    (
        "devflow-core/src/plan_snapshot.rs",
        "read_commit_refs",
        "\"--abbrev-ref\"",
        "the checkout's label in the orphan report; git never gets it back",
    ),
    (
        "devflow-core/src/plan_snapshot.rs",
        "read_commit_refs",
        "format!(\"{base}..HEAD\")",
        "`base` is a parameter; a sink, so its callers are scanned",
    ),
    (
        "devflow-core/src/plan_snapshot.rs",
        "read_commit_refs",
        "format!(\"{base}..{full}\")",
        "as above; `full` is a full ref that `git for-each-ref` printed",
    ),
    (
        "devflow-core/src/plan_snapshot.rs",
        "read_commit_refs",
        "&range",
        "one of the two ranges above",
    ),
    (
        "devflow-core/src/worktree.rs",
        "add",
        "start_point",
        "a sink, so its callers are scanned",
    ),
];

/// 56 D-14 (#207), T-56-38: no production code hands git a base or phase branch as a
/// revision, except through `Revision`. Controls, before the real scan: each planted bare
/// name is reported once; the same through the helper, in a comment, in test code, or
/// where git wants a branch's plain name is not. A stale [`ALLOWED`] entry fails too.
#[test]
fn no_production_code_passes_a_bare_branch_as_a_revision() {
    let arguments = |source: &str| -> Vec<String> {
        let found = bare_revisions(source).into_iter();
        found.map(|finding| finding.argument).collect()
    };
    let planted = [
        (
            r#"let range = format!("{}..{branch}", git_flow.develop); git(["log", &range]);"#,
            r#"format!("{}..{branch}", git_flow.develop)"#,
        ),
        (
            r#"let range = format!("{}..{branch}", Revision::local_branch(base));"#,
            r#"format!("{}..{branch}", Revision::local_branch(base))"#,
        ),
        (r#"git(["rev-parse", "--verify", base]);"#, "base"),
        (
            r#"git(["branch", "--format=%(refname:short)"]);"#,
            r#""--format=%(refname:short)""#,
        ),
        (
            r#"git(["branch", "--merged", &self.config.develop]);"#,
            "&self.config.develop",
        ),
        (r#"git(["checkout", "-b", &branch, base]);"#, "base"),
        (
            r#"command.args(["merge-base", "--is-ancestor"]).arg(branch).arg("HEAD");"#,
            "branch",
        ),
        (r#"command.arg("show").arg(branch);"#, "branch"),
        (
            r#"let mut args = vec!["ls-tree", "-r"]; args.push(base); git(&args);"#,
            "base",
        ),
        (
            r#"let tip = format!("{FEATURE_PREFIX}phase-07"); git(["log", &tip]);"#,
            "&tip",
        ),
        (
            r#"let base = Revision::local_branch(base); let base = base.name(); git(["log", &base]);"#,
            "&base",
        ),
        (
            r#"git(["show", &format!("{base}:.planning/ROADMAP.md")]);"#,
            r#"&format!("{base}:.planning/ROADMAP.md")"#,
        ),
        (r#"git(["log", "develop..HEAD"]);"#, r#""develop..HEAD""#),
        (r#"git(["log", DEVELOP]);"#, "DEVELOP"),
        (
            r#"worktree::add(root, &path, &branch, base, true);"#,
            "base",
        ),
        (
            r#"let start = Revision::commit(&git_flow.develop);"#,
            "&git_flow.develop",
        ),
    ];
    for (line, argument) in planted {
        let source = format!("fn planted(base: &str, branch: &str) {{\n    {line}\n}}\n");
        assert_eq!(arguments(&source), [argument], "planted: {line}");
        let commented = format!("fn planted(base: &str) {{\n    // {line}\n}}\n");
        assert_eq!(arguments(&commented), [""; 0], "commented: {line}");
        let in_tests = format!("mod tests {{\n{source}}}\n");
        assert_eq!(arguments(&in_tests), [""; 0], "in tests: {line}");
    }
    for decoy in [
        r#"let base = Revision::local_branch(&git_flow.develop);
           let range = base.range_to(&Revision::local_branch(branch));
           git(["log", &range]); git(["log", &base.range_to(tip)]);"#,
        r#"let range = format!("{}..{tip}", Revision::local_branch(base)); git(["log", &range]);"#,
        r#"git(["rev-parse", "--verify", Revision::local_branch(base).as_str()]);"#,
        r#"git(["show", &format!("{tip}:.planning/ROADMAP.md")]);"#,
        r#"git(["show-ref", "--verify", &format!("refs/heads/{base}")]);"#,
        r#"git(["branch", "--format=%(refname:lstrip=2)"]);"#,
        r#"git(["checkout", base]); git(["branch", "-D", branch]); git(["push", "origin", branch]);"#,
        r#"git(["checkout", "-b", &branch, tip.as_str()]);"#,
        r#"git(["worktree", "add", "-b", branch, &path, tip.as_str()]);"#,
        r#"git(["diff", "--quiet", "HEAD", "--", path]);"#,
        r#"eprintln!("could not fetch `origin {base}`; `origin/{base}` may be old...");"#,
    ] {
        let source = format!("fn decoy(base: &str, tip: &Revision) {{\n    {decoy}\n}}\n");
        assert_eq!(arguments(&source), [""; 0], "decoy: {decoy}");
    }

    let sources = production_sources();
    assert!(sources.len() > 10, "the sources were not found");
    let mut unused: BTreeSet<_> = ALLOWED.iter().collect();
    let mut bare = Vec::new();
    for (file, source) in &sources {
        for found in bare_revisions(source) {
            let allowed = ALLOWED.iter().find(|(path, function, argument, _)| {
                (*path, *function, *argument) == (file, &found.function, &found.argument)
            });
            match allowed {
                Some(entry) => {
                    unused.remove(entry);
                }
                None => bare.push(format!(
                    "crates/{file}:{} in `{}`: {}",
                    found.line, found.function, found.argument
                )),
            }
        }
    }
    assert_eq!(
        bare,
        Vec::<String>::new(),
        "git gets a revision that is not traced to `Revision`; build it with \
         `Revision::local_branch` or `Revision::origin_branch`"
    );
    assert_eq!(unused, BTreeSet::new(), "stale entries in ALLOWED");
    for (file, function, _, reason) in ALLOWED {
        assert!(!reason.is_empty(), "{file} `{function}` needs a reason");
    }
}

/// Every production function that reads the base name or the phase branch prefix, as
/// (file, function, how). `helper` makes a `Revision` of it or has `measure_start` do so;
/// `name` compares it, prints it or passes it on as a plain name.
const READERS: &[(&str, &str, &str)] = &[
    ("devflow-cli/src/commands.rs", "cleanup", "name"),
    ("devflow-cli/src/commands.rs", "discard_base", "name"),
    ("devflow-cli/src/commands.rs", "gather_guard_facts", "name"),
    ("devflow-cli/src/commands.rs", "open_branch_entries", "name"),
    (
        "devflow-cli/src/commands.rs",
        "tag_exists_and_reachable",
        "name",
    ),
    (
        "devflow-cli/src/commands.rs",
        "uses_the_project_base",
        "name",
    ),
    ("devflow-cli/src/init.rs", "decide", "helper"),
    ("devflow-cli/src/init.rs", "settings_with_base", "name"),
    ("devflow-cli/src/pipeline_launch.rs", "advance_with", "name"),
    (
        "devflow-cli/src/pipeline_launch.rs",
        "hand_off_agent",
        "helper",
    ),
    (
        "devflow-cli/src/pipeline_launch/orphan_check.rs",
        "after_code_success",
        "helper",
    ),
    (
        "devflow-cli/src/pipeline_outcomes.rs",
        "record_validate_failure",
        "helper",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "preflight_interactivity_check_with",
        "helper",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "resolve_start_base",
        "helper",
    ),
    (
        "devflow-cli/src/preflight.rs",
        "unattended_launch_check_reporting_to",
        "name",
    ),
    ("devflow-cli/src/review.rs", "review_base_for", "helper"),
    ("devflow-cli/src/setup.rs", "check_base", "helper"),
    (
        "devflow-core/src/agent_result.rs",
        "evaluate_agent_result_inner",
        "helper",
    ),
    (
        "devflow-core/src/agent_result.rs",
        "phase_branch_name",
        "name",
    ),
    (
        "devflow-core/src/agent_result.rs",
        "phase_commit_count",
        "helper",
    ),
    (
        "devflow-core/src/agent_result.rs",
        "phase_source_commit_count",
        "helper",
    ),
    ("devflow-core/src/config.rs", "base_branch_with", "name"),
    ("devflow-core/src/config.rs", "git_flow_for_project", "name"),
    ("devflow-core/src/git.rs", "cleanup_merged_to", "helper"),
    (
        "devflow-core/src/git.rs",
        "commits_not_in_develop",
        "helper",
    ),
    ("devflow-core/src/git.rs", "delete_branch", "name"),
    ("devflow-core/src/git.rs", "feature_start", "helper"),
    ("devflow-core/src/git.rs", "feature_start_at", "name"),
    ("devflow-core/src/git.rs", "feature_start_force", "helper"),
    (
        "devflow-core/src/git.rs",
        "is_merged_into_develop",
        "helper",
    ),
    ("devflow-core/src/git.rs", "list_feature_branches", "helper"),
    (
        "devflow-core/src/git.rs",
        "merge_feature_into_develop",
        "helper",
    ),
    (
        "devflow-core/src/monitor.rs",
        "enumerate_phase_commits",
        "helper",
    ),
];

/// 56 D-14: a new function that reads the base name fails here until it is in
/// [`READERS`]. Controls: a planted reader of each of the three names is reported with its
/// class; a field that is only set, a comment and test code are not.
#[test]
fn every_reader_of_the_base_name_is_classified() {
    let readers = |source: &str| base_name_readers(source).into_iter().collect::<Vec<_>>();
    for (body, class) in [
        ("flow.develop == name", "name"),
        ("state.base_branch.clone()", "name"),
        ("format!(\"{}phase-07\", flow.feature_prefix)", "name"),
        ("format!(\"from `{base_branch}`\")", "name"),
        ("Revision::local_branch(&flow.develop)", "helper"),
        ("measure_start(root, &flow.develop, None, tip)", "helper"),
    ] {
        let source = format!("fn planted() {{\n    {body}\n}}\n");
        assert_eq!(
            readers(&source),
            [("planted".to_string(), class)],
            "planted: {body}"
        );
        let in_tests = format!("mod tests {{\n{source}}}\n");
        assert_eq!(readers(&in_tests), [], "in tests: {body}");
    }
    for decoy in [
        "state.base_branch = Some(base);",
        "GitFlowConfig { develop: base }",
        "// flow.develop",
        "validate_base_branch(name)",
        "println!(\"set `base_branch` in devflow.toml\")",
    ] {
        let source = format!("fn decoy() {{\n    {decoy}\n}}\n");
        assert_eq!(readers(&source), [], "decoy: {decoy}");
    }

    let sources = production_sources();
    let found: BTreeSet<(&str, String, &str)> = sources
        .iter()
        .flat_map(|(file, source)| {
            let readers = base_name_readers(source).into_iter();
            readers.map(|(function, class)| (file.as_str(), function, class))
        })
        .collect();
    let listed: BTreeSet<(&str, String, &str)> = READERS
        .iter()
        .map(|(file, function, class)| (*file, function.to_string(), *class))
        .collect();
    let new: Vec<_> = found.difference(&listed).collect();
    let gone: Vec<_> = listed.difference(&found).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "the readers of the base name changed. Check that each new one gives git the name \
         only through `Revision`, then correct READERS.\nnew: {new:?}\ngone: {gone:?}"
    );
}
