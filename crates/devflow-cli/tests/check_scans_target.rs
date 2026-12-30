//! `scripts/check.sh` runs the source scans before the full suite (#667).
//!
//! A fake `cargo` records what the script would run, so no test here starts the suite.

use std::path::PathBuf;
use std::process::Command;

use devflow_core::test_support::write_executable;

/// Records its arguments, and fails the filtered run when `FAIL_SCANS` is set.
const FAKE_CARGO: &str = "#!/bin/sh
echo \"$*\" >> \"$CARGO_LOG\"
case \"$*\" in *' -E '*) [ -z \"$FAIL_SCANS\" ] || exit 100 ;; esac
";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Runs `check.sh <target>` with the fake cargo: whether it passed, and the cargo calls.
fn check_sh(target: &str, fail_scans: bool) -> (bool, Vec<String>) {
    let scratch = tempfile::tempdir().unwrap();
    let log = scratch.path().join("calls");
    for name in ["cargo", "cargo-nextest"] {
        write_executable(&scratch.path().join(name), FAKE_CARGO);
    }
    let parent = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::iter::once(scratch.path().to_path_buf()).chain(std::env::split_paths(&parent));
    let status = Command::new(repo_root().join("scripts/check.sh"))
        .arg(target)
        .current_dir(repo_root())
        .env("PATH", std::env::join_paths(dirs).unwrap())
        .env("CARGO_LOG", &log)
        .env("FAIL_SCANS", if fail_scans { "1" } else { "" })
        .status()
        .unwrap();
    let calls = std::fs::read_to_string(&log).unwrap();
    (status.success(), calls.lines().map(String::from).collect())
}

fn is_scans(call: &str) -> bool {
    call.starts_with("nextest run --workspace") && call.contains(" -E ")
}

fn is_suite(call: &str) -> bool {
    call.starts_with("nextest run --workspace") && !call.contains(" -E ")
}

/// A failed scan ends the run before the full suite. Control: after passing scans the suite
/// runs, so its absence is not the fake's doing.
#[test]
fn a_failed_scan_stops_the_run_before_the_full_suite() {
    for target in ["test", "all"] {
        let (passed, calls) = check_sh(target, true);
        assert!(!passed, "{target}: {calls:?}");
        assert!(is_scans(calls.last().unwrap()), "{target}: {calls:?}");
        assert!(
            !calls.iter().any(|call| is_suite(call)),
            "{target}: {calls:?}"
        );

        let (passed, calls) = check_sh(target, false);
        assert!(passed, "{target}: {calls:?}");
        let scans = calls.iter().position(|call| is_scans(call));
        let suite = calls.iter().position(|call| is_suite(call));
        assert!(scans.is_some() && scans < suite, "{target}: {calls:?}");
    }
}

#[test]
fn the_scans_target_runs_only_the_scans() {
    let (passed, calls) = check_sh("scans", false);
    assert!(
        passed && calls.len() == 1 && is_scans(&calls[0]),
        "{calls:?}"
    );
}

/// The filter's names exist, and every `*_scan.rs` test file over the sources is in it.
/// nextest refuses an unknown `binary()`, but lets a `test()` that matches nothing pass.
#[test]
fn the_scan_filter_names_what_exists() {
    let (_, calls) = check_sh("scans", false);
    let filter = &calls[0];
    let named = |open: &str| -> Vec<String> {
        let ends = |rest: &str| rest.split(')').next().unwrap().to_string();
        filter.split(open).skip(1).map(ends).collect()
    };

    let tests = repo_root().join("crates/devflow-cli/tests");
    let mut files: Vec<String> = std::fs::read_dir(&tests)
        .unwrap()
        .filter_map(|entry| entry.unwrap().file_name().into_string().ok())
        .filter_map(|name| name.strip_suffix(".rs").map(String::from))
        // The secret scan runs the pre-commit hook; it reads no source list.
        .filter(|name| name.ends_with("_scan") && name != "pre_commit_secret_scan")
        .collect();
    files.sort();
    assert_eq!(named("binary("), files);

    let core = repo_root().join("crates/devflow-core/src");
    let support = std::fs::read_to_string(core.join("test_support.rs")).unwrap();
    let tests = named("test(");
    assert!(!tests.is_empty(), "{filter}");
    for name in tests {
        let found = match name.strip_prefix("/^").and_then(|m| m.strip_suffix("::/")) {
            Some(module) => {
                let source = std::fs::read_to_string(core.join(format!("{module}.rs")));
                source.is_ok_and(|text| text.contains("#[test]"))
            }
            None => support.contains(&format!("fn {name}()")),
        };
        assert!(found, "{name} is in the filter, but no such test exists");
    }
}
