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
        let fake = scratch.path().join(name);
        write_executable(&fake, FAKE_CARGO);
        // Where the scratch directory allows no execution, the shell would go on to the real
        // cargo and start the suite from inside itself.
        let ran = Command::new(&fake).env("CARGO_LOG", "/dev/null").status();
        assert!(ran.unwrap().success(), "the fake {name} does not run");
    }
    let parent = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::iter::once(scratch.path().to_path_buf()).chain(std::env::split_paths(&parent));
    let status = Command::new(repo_root().join("scripts/check.sh"))
        .arg(target)
        .current_dir(repo_root())
        .env("PATH", std::env::join_paths(dirs).unwrap())
        .env("CARGO_LOG", &log)
        // Bash sources this file first, and it could put the real cargo in front.
        .env_remove("BASH_ENV")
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

/// The target runs the scans alone, and reports their failure.
#[test]
fn the_scans_target_runs_only_the_scans() {
    for fail in [false, true] {
        let (passed, calls) = check_sh("scans", fail);
        assert_eq!(passed, !fail, "{calls:?}");
        assert!(calls.len() == 1 && is_scans(&calls[0]), "{calls:?}");
    }
}

/// The filter holds these names and no other, and each names tests that exist. nextest refuses
/// an unknown `binary()`, but lets a `test()` that matches nothing pass beside others.
#[test]
fn the_scan_filter_names_what_exists() {
    const BINARIES: [&str; 4] = [
        "auto_answer_surface_scan",
        "bare_revision_scan",
        "hermetic_spawn_sites",
        "removed_surface_scan",
    ];
    const MODULES: [&str; 2] = ["doc_check", "fixture_scan"];
    const TESTS: [(&str, &str); 4] = [
        (
            "devflow-core/src/test_support.rs",
            "no_test_writes_an_executable_stub_outside_write_executable",
        ),
        (
            "devflow-cli/tests/test_home_isolation.rs",
            "suites_using_common_never_spawn_devflow_raw_or_mutate_the_environment",
        ),
        (
            "devflow-cli/tests/test_home_isolation.rs",
            "no_source_in_either_crate_mutates_the_process_environment",
        ),
        (
            "devflow-cli/tests/test_home_isolation.rs",
            "suites_using_common_set_path_only_through_hermetic_path",
        ),
    ];
    let terms: Vec<String> = (BINARIES.iter().map(|name| format!("binary({name})")))
        .chain(MODULES.iter().map(|name| format!("test(/^{name}::/)")))
        .chain(TESTS.iter().map(|(_, name)| format!("test({name})")))
        .collect();
    let (_, calls) = check_sh("scans", false);
    let (_, filter) = calls[0].split_once(" -E ").unwrap();
    assert_eq!(filter.split(" + ").collect::<Vec<_>>(), terms);

    let read = |path: &str| {
        let path = repo_root().join("crates").join(path);
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
    };
    for name in BINARIES {
        assert!(read(&format!("devflow-cli/tests/{name}.rs")).contains("#[test]\n"));
    }
    for name in MODULES {
        assert!(read(&format!("devflow-core/src/{name}.rs")).contains("#[test]\n"));
        assert!(read("devflow-core/src/lib.rs").contains(&format!("\nmod {name};")));
    }
    for (path, name) in TESTS {
        let found = read(path)
            .lines()
            .collect::<Vec<_>>()
            .windows(2)
            .any(|pair| pair[0].trim() == "#[test]" && pair[1].trim() == format!("fn {name}() {{"));
        assert!(found, "{path} has no test {name}");
    }
}
