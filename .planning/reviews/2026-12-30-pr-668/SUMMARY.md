# External review of PR 668 (Codex, gpt-6.3-astra, medium)

Round 1 at 1974a6c, round 2 at 7850f6e. No finding against the gate itself. Fixed: missing scans, loose filter guard, noexec TMPDIR, standalone failure case, wording (7850f6e); BASH_ENV and a CONTRIBUTING line (after round 2, not reviewed again). Left: a scan test that loses #[test] or gains #[ignore] is not noticed; the full suite would lose it too.

## Round 1

1. **High — `crates/devflow-cli/tests/check_scans_target.rs:28`** — `chain(std::env::split_paths(&parent))`. If `TMPDIR` is mounted `noexec`, the shell can skip the fake executables and find real Cargo on the inherited `PATH`. The successful `test` control can then launch the full suite recursively. **Ran a controlled reproduction** with non-executable stubs and a harmless fallback executable. All three Cargo calls reached the fallback. Restoring execute permission sent them back to the stubs. I did not run real Cargo recursively.

2. **Medium — `scripts/check.sh:50`** — `SCANS='binary(auto_answer_surface_scan) + binary(bare_revision_scan) + binary(removed_surface_scan) ...'`. The filter misses `hermetic_spawn_sites.rs:18–22`, which checks source against `HERMETIC_SUITES` and `BINARY_NAMERS`, and `test_home_isolation.rs:1007–1034`, which checks `service_e2e.rs` against `PURE_SERVICE_TESTS`. Adding an unauthorized binary namer or an unclassified service test can leave `scans` green until the full suite runs. **Read only.**

3. **Medium — `crates/devflow-cli/tests/check_scans_target.rs:104`** — `assert!(!tests.is_empty(), "{filter}");`. Remove either module selector or the executable-stub selector while retaining another `test()` selector. The guard validates only the remaining names. All three new tests can still pass with an entire category of scans missing. **Read only.**

4. **Medium — `crates/devflow-cli/tests/check_scans_target.rs:109–111`** — `text.contains("#[test]")` and `support.contains(&format!("fn {name}()"))`. Remove the executable-stub scan’s `#[test]` attribute while retaining its function, or disable a scan module with `cfg`. The source checks still succeed, and `--no-tests=fail` applies to the combined selection. Both runs can therefore pass without executing the named scan. **Read only.**

5. **Low — `crates/devflow-cli/tests/check_scans_target.rs:72`** — `check_sh("scans", false)`. Change the standalone dispatch to `scans) run_scans || true ;;`. All three tests still pass because only `test` and `all` exercise the failing fake. Developers using the documented pre-commit command would receive success after a scan failure. **Read only.**

6. **Low — `CONTRIBUTING.md:18`** — “runs only the tests that compare the source tree with hand-kept lists.” The module-wide selectors also select synthetic matcher tests, including `fixture_scan.rs:397` and `doc_check.rs:525`. These tests do not compare the source tree against a list. The separate gate description at `CONTRIBUTING.md:166` also omits the new preliminary run. **Read only.**


## Round 2

1. **High — `crates/devflow-cli/tests/check_scans_target.rs:34–37`**  
   > `Command::new(repo_root().join("scripts/check.sh"))`  
   > `.env("PATH", std::env::join_paths(dirs).unwrap())`

   An inherited `BASH_ENV` that prepends the real Cargo directory to `PATH` defeats both successful fake-executable preflights. Bash sources it before executing `check.sh`. The `test` and `all` cases can consequently launch the real suite recursively. The noexec fix closes the original path but leaves this one open. **Ran** with a sentinel outer Cargo. Both preflights passed, then the actual script invoked the outer Cargo.

2. **Medium — `crates/devflow-cli/tests/check_scans_target.rs:127–130`**  
   > `.contains("#[test]\n")`

   Remove `#[test]` from `no_shell_fixture_backgrounds_a_child_outside_its_own_process_group` or `no_scanned_surface_names_triage`. Other tests in the same file satisfy this assertion. The filtered run can pass while omitting the actual source scan and retaining its controls. **Ran** both source mutations in memory against the guard predicate. Both passed.

3. **Medium — `crates/devflow-cli/tests/check_scans_target.rs:138`**  
   > `pair[0].trim() == "#[test]" && pair[1].trim() == format!("fn {name}() {{")`

   Put `#[ignore]` immediately above `#[test]` on `no_source_in_either_crate_mutates_the_process_environment`. The guard still matches, nextest skips the named scan by default, and the other matches satisfy `--no-tests=fail`. **Ran** the mutated source predicate and a removed-attribute control. The ignored test passed the predicate, while removing `#[test]` failed it. Nextest execution was not run.

4. **Low — `CONTRIBUTING.md:311`**  
   > `scripts/check.sh test` (`cargo nextest run --workspace` with `--retries 0`, then `cargo test --workspace --doc`)

   The required-checks section still describes the previous execution sequence. A scan failure now prevents both commands listed there from running. **Read** the documentation and **ran** the script with failing fake Cargo. It exited 100 after the filtered invocation alone.

