//! R-3 (Phase 51), D-01 (Phase 55): CLI-boundary coverage of `devflow start`'s
//! combined resolution of the repeatable `--fallback-agent` flag and the
//! `fallback_agents` list key in `devflow.toml`. A non-empty flag list wins; the
//! key applies when no flag is given, and a key-only rotation names
//! `devflow.toml` as its source. The old single-value `fallback_agent` key is
//! refused with a rename message.
//!
//! Most cases run through `--dry-run`, which makes start's checks read-only and
//! persists nothing, so `config_key_alone_is_persisted_in_the_run_state` is the one
//! real launch: it reads what `start` saved.
//!
//! Every `devflow` child is built by `common::hermetic_devflow`, with its
//! `PATH` set on the child command. A child that must not launch an agent gets
//! a `PATH` holding only the stubs it needs plus `git` and `sh`, so a lost
//! refusal ends at a missing binary instead of reaching a real agent.

mod common;

use common::HermeticPath;
use devflow_core::phase_id::PhaseId;
use devflow_core::test_support::write_executable;
use std::fs;
use std::path::Path;
use std::process::Output;

/// A fallback agent stub: `validate_fallback_agent` needs its binary on `PATH`
/// and its driver's health check to pass, which answers without running it.
const AGENT_STUB: &str = "exit 0";

/// Copied from `supervisor_e2e.rs`: a fake `claude` that answers `--version`,
/// the delivery canary's planted token, and otherwise waits until it is ended.
const WAITING_CLAUDE: &str = r#"if [ "$1" = "--version" ]; then echo "2.1.220 (Claude Code)"; exit 0; fi
read -r turn
case "$turn" in
  *DEVFLOW_DELIVERY_CANARY_*)
    token=$(printf '%s' "$turn" | grep -o 'DEVFLOW_DELIVERY_CANARY_[0-9a-f]*' | head -1)
    printf '{"type":"result","subtype":"success","is_error":false,"session_id":"s-fake","result":"%s"}\n' "$token"
    exit 0
    ;;
esac
sleep 120"#;

/// The line `start` prints when it arms a rotation of one (FAIL-01's notice).
fn fallback_line(fallback: &str) -> String {
    format!("fallback rotation after claude: {fallback} (in order, on a rate limit at any stage)")
}

fn git(root: &Path, args: &[&str]) {
    let output = devflow_core::test_support::git_command(root)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Copied from `supervisor_e2e.rs`: a repository on `develop` with a roadmap
/// entry for `phase`.
fn init_repo(root: &Path, phase: PhaseId) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["checkout", "-q", "-b", "develop"]);
    fs::create_dir_all(root.join(".planning")).unwrap();
    fs::write(root.join("README.md"), "base\n").unwrap();
    fs::write(
        root.join(".planning/ROADMAP.md"),
        format!("# Roadmap\n\n### Phase {phase}: fallback config fixture\n"),
    )
    .unwrap();
    git(root, &["add", "README.md", ".planning/ROADMAP.md"]);
    git(root, &["commit", "-q", "-m", "base"]);
}

/// A stub directory holding `stubs` (program, body) plus `git` and `sh`.
fn stub_dir(stubs: &[(&str, &str)]) -> common::FakeBin {
    let (first, rest) = stubs.split_first().expect("at least one stub");
    let fake = common::fake_bin_dir_for(first.0, first.1);
    for (program, body) in rest {
        let path = fake.path.join(program);
        write_executable(&path, &format!("#!/bin/sh\n{body}\n"));
    }
    fake
}

/// `devflow start --phase <phase> --agent claude --mode supervise
/// --no-worktree <extra>` with `path` as the child's whole `PATH`.
fn run_start(
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    path: &str,
    extra: &[&str],
) -> Output {
    common::hermetic_devflow(home)
        .args([
            "start",
            "--phase",
            &phase.to_string(),
            "--agent",
            "claude",
            "--mode",
            "supervise",
            "--no-worktree",
        ])
        .args(extra)
        .arg(root)
        .current_dir(root)
        .hermetic_path(path)
        .output()
        .expect("run devflow start")
}

/// A `--dry-run` start whose `PATH` is only `fake` plus a `claude` stub; returns the
/// output. The dry run checks the primary agent's binary as `start` does (52.1 D-27),
/// so `fake` gets one when it has none.
fn dry_run(root: &Path, phase: PhaseId, fake: &common::FakeBin, extra: &[&str]) -> Output {
    let primary = fake.path.join("claude");
    if !primary.exists() {
        write_executable(&primary, &format!("#!/bin/sh\n{AGENT_STUB}\n"));
    }
    // `--dry-run` launches nothing, so the home only has to outlive `output()`.
    let home = common::HermeticHome::new();
    let mut args = extra.to_vec();
    args.push("--dry-run");
    run_start(&home, root, phase, &fake.path.display().to_string(), &args)
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_success(output: &Output, what: &str) {
    assert!(
        output.status.success(),
        "{what} must succeed\nstdout: {}\nstderr: {}",
        stdout(output),
        stderr(output)
    );
}

/// The key note `start` prints when `devflow.toml` alone supplied `members`.
fn config_note(members: &str) -> String {
    format!(
        "note: fallback rotation {members} set by devflow.toml (fallback_agents) — pass \
         --fallback-agent to choose another"
    )
}

/// A `pi` stub whose driver health check reports ready.
const READY_PI: &str = "printf '{\"status\":\"ready\"}\\n'";

/// The key alone arms the fallback, and stdout names `devflow.toml` as its
/// source: a standing default is never a silent one.
#[test]
fn config_key_alone_arms_the_fallback_and_names_its_source() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5151);
    init_repo(root, phase);
    fs::write(root.join("devflow.toml"), "fallback_agents = [\"codex\"]\n").unwrap();
    let fake = stub_dir(&[("codex", AGENT_STUB)]);

    let output = dry_run(root, phase, &fake, &[]);

    assert_success(&output, "a key-only dry run");
    let printed = stdout(&output);
    assert!(
        printed.contains(&fallback_line("codex")),
        "the key arms codex as the fallback\nstdout: {printed}"
    );
    assert!(
        printed.contains(&config_note("codex")),
        "a key-only fallback names devflow.toml as its source\nstdout: {printed}"
    );
}

/// D-01: a key listing two agents arms them as the rotation, in the order
/// written, and the note names the key and every member. A real launch, so the
/// persisted rotation is read back, not only the printout.
#[test]
fn config_key_alone_arms_the_rotation_in_order_and_names_its_source() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(5171);
    init_repo(&root, phase);
    fs::write(
        root.join("devflow.toml"),
        "fallback_agents = [\"codex\", \"pi\"]\n",
    )
    .unwrap();
    let fake = stub_dir(&[
        ("claude", WAITING_CLAUDE),
        ("codex", AGENT_STUB),
        ("pi", READY_PI),
    ]);
    let _reaper = common::LaunchedRunReaper::for_home(&home, &root, phase);
    let state_path = devflow_core::workflow::state_path(&root, phase);
    assert!(!state_path.exists(), "no state may exist before start");

    let host_path = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", fake.path.display(), host_path.to_string_lossy());
    let output = run_start(&home, &root, phase, &path, &["--until", "plan"]);

    assert_eq!(
        output.status.code(),
        Some(common::STILL_RUNNING),
        "a key-only start must launch and follow its run\nstdout: {}\nstderr: {}",
        stdout(&output),
        stderr(&output)
    );
    let printed = stderr(&output);
    assert!(
        printed.contains(
            "fallback rotation after claude: codex, pi (in order, on a rate limit at any stage)"
        ),
        "the notice names the rotation in the key's order\nstderr: {printed}"
    );
    assert!(
        printed.contains(&config_note("codex, pi")),
        "the note names the key and every member\nstderr: {printed}"
    );
    let saved: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&fs::read_to_string(&state_path).expect("start saved the state"))
            .expect("the state is a JSON object");
    assert_eq!(
        saved["fallback_agents"],
        serde_json::json!(["codex", "pi"]),
        "the saved run carries the key's rotation in order: {saved:?}"
    );
}

/// A typed `--fallback-agent` wins over the key: the key's member is not
/// armed, no line names it, and no note claims the key as the source.
#[test]
fn fallback_flag_wins_over_the_config_key() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5152);
    init_repo(root, phase);
    fs::write(root.join("devflow.toml"), "fallback_agents = [\"pi\"]\n").unwrap();
    let fake = stub_dir(&[("codex", AGENT_STUB)]);

    let output = dry_run(root, phase, &fake, &["--fallback-agent", "codex"]);

    assert_success(&output, "a flag-and-key dry run");
    let printed = stdout(&output);
    assert!(
        printed.contains(
            "fallback rotation after claude: codex (in order, on a rate limit at any stage)"
        ),
        "the flag's agent is the rotation\nstdout: {printed}"
    );
    assert!(
        !printed.lines().any(|line| line
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == "pi")),
        "no line names the key's member when the flag is given\nstdout: {printed}"
    );
    assert!(
        !printed.contains("fallback_agents"),
        "a flag-supplied rotation prints no key note\nstdout: {printed}"
    );
    assert!(
        !printed.contains("devflow.toml"),
        "a flag-supplied fallback does not claim devflow.toml as its source\nstdout: {printed}"
    );
}

/// No flag and no key: no fallback is armed and no fallback line is printed.
#[test]
fn no_flag_and_no_key_arms_no_fallback() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5153);
    init_repo(root, phase);
    let fake = stub_dir(&[("codex", AGENT_STUB)]);

    let output = dry_run(root, phase, &fake, &[]);

    assert_success(&output, "a dry run with no fallback");
    let printed = stdout(&output);
    assert!(
        !printed.contains("fallback agent") && !printed.contains("fallback rotation"),
        "nothing arms a fallback\nstdout: {printed}"
    );
}

/// D-01: a `devflow.toml` that still carries the single-value `fallback_agent`
/// key refuses `start` with the one-line rename message instead of dropping
/// the configured fallback silently, and writes no state.
#[test]
fn the_old_fallback_agent_key_refuses_start_with_the_rename_message() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5172);
    init_repo(root, phase);
    fs::write(root.join("devflow.toml"), "fallback_agent = \"codex\"\n").unwrap();
    let fake = stub_dir(&[("codex", AGENT_STUB)]);

    let output = dry_run(root, phase, &fake, &[]);

    assert!(
        !output.status.success(),
        "the old key refuses start\nstdout: {}\nstderr: {}",
        stdout(&output),
        stderr(&output)
    );
    let refused = stderr(&output);
    assert!(
        refused.contains("rename `fallback_agent` to `fallback_agents`"),
        "the refusal tells the operator to rename the key\nstderr: {refused}"
    );
    assert!(
        !devflow_core::workflow::state_path(root, phase).exists(),
        "a refused start writes no state"
    );
}

/// D-02 applied to the key: a key listing an agent twice refuses `start`
/// before any state is written, naming the key and the member.
#[test]
fn a_config_key_listing_an_agent_twice_is_refused_naming_the_key() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5173);
    init_repo(root, phase);
    fs::write(
        root.join("devflow.toml"),
        "fallback_agents = [\"codex\", \"codex\"]\n",
    )
    .unwrap();

    let refused = stderr(&refused_start(root, phase));

    assert!(
        refused.contains("fallback_agents") && refused.contains("codex"),
        "the refusal names the key and the member\nstderr: {refused}"
    );
    assert!(
        refused.contains("twice"),
        "the refusal says the member is listed twice\nstderr: {refused}"
    );
}

/// R2-5: the key reaches the persisted run, not only the dry-run printout. A
/// real key-only `start` saves `fallback_agent: "codex"`, unused.
#[test]
fn config_key_alone_is_persisted_in_the_run_state() {
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let phase = PhaseId::new(5157);
    init_repo(&root, phase);
    fs::write(root.join("devflow.toml"), "fallback_agents = [\"codex\"]\n").unwrap();
    let fake = stub_dir(&[("claude", WAITING_CLAUDE), ("codex", AGENT_STUB)]);
    let _reaper = common::LaunchedRunReaper::for_home(&home, &root, phase);
    let state_path = devflow_core::workflow::state_path(&root, phase);
    assert!(!state_path.exists(), "no state may exist before start");

    // The waiting stub needs `grep`, `head` and `sleep`, so the host PATH
    // follows the stubs, as in `supervisor_e2e.rs`.
    let host_path = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", fake.path.display(), host_path.to_string_lossy());
    let output = run_start(&home, &root, phase, &path, &["--until", "plan"]);

    // Rule case 2 (#376): the agent waits, so start follows its run to 75 with the
    // still-running line as its only stdout line.
    assert_eq!(
        output.status.code(),
        Some(common::STILL_RUNNING),
        "a key-only start must launch and follow its run\nstdout: {}\nstderr: {}",
        stdout(&output),
        stderr(&output)
    );
    common::the_still_running_line(&output, &phase.to_string());
    // Plan 13: a real start writes the fallback note on stderr.
    assert!(
        stderr(&output).contains(&config_note("codex")),
        "the real start names the key as the source\nstderr: {}",
        stderr(&output)
    );
    let saved: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&fs::read_to_string(&state_path).expect("start saved the state"))
            .expect("the state is a JSON object");
    // Indexed on the map, which panics on an absent key, so a missing field
    // fails here instead of reading as null.
    assert_eq!(
        saved["fallback_agents"],
        serde_json::json!(["codex"]),
        "the saved run carries the key's fallback as its rotation: {saved:?}"
    );
    assert_eq!(
        saved["fallback_spent"],
        serde_json::json!([]),
        "a new rotation has no hop: {saved:?}"
    );
}

/// A refused `start` whose `PATH` holds no agent but `codex`, so a lost
/// refusal stops at the missing `claude` binary instead of launching.
fn refused_start(root: &Path, phase: PhaseId) -> Output {
    let home = common::HermeticHome::new();
    let fake = stub_dir(&[("codex", AGENT_STUB)]);
    let output = run_start(&home, root, phase, &fake.path.display().to_string(), &[]);
    assert!(
        !output.status.success(),
        "start must refuse\nstdout: {}\nstderr: {}",
        stdout(&output),
        stderr(&output)
    );
    assert!(
        !devflow_core::workflow::state_path(root, phase).exists(),
        "a refused start writes no state"
    );
    output
}

/// D-02 applied to the key: a key equal to `--agent` refuses `start` before
/// any state is written, naming the agent in both roles, the key, the file,
/// and how to override it.
#[test]
fn config_key_equal_to_the_agent_refuses_start_and_names_the_key() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5154);
    init_repo(root, phase);
    fs::write(
        root.join("devflow.toml"),
        "fallback_agents = [\"claude\"]\n",
    )
    .unwrap();

    let refused = stderr(&refused_start(root, phase));

    assert!(
        refused.contains("devflow.toml's fallback_agents (claude)"),
        "the refusal names the key, its file and its value\nstderr: {refused}"
    );
    assert!(
        refused.contains("own agent (claude)"),
        "the refusal names claude as the run's agent\nstderr: {refused}"
    );
    assert!(
        refused.contains("--fallback-agent <other>")
            && refused.contains("remove claude from fallback_agents in devflow.toml"),
        "the refusal says how to override the key\nstderr: {refused}"
    );
    assert!(
        !refused.contains("--fallback-agent claude"),
        "config-key refusal must not cite --fallback-agent claude as the source\nstderr: {refused}"
    );
}

/// A key naming no agent refuses `start` before any state is written, naming
/// the key and the file.
#[test]
fn config_key_with_an_invalid_value_refuses_start() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5155);
    init_repo(root, phase);
    fs::write(
        root.join("devflow.toml"),
        "fallback_agents = [\"nosuch\"]\n",
    )
    .unwrap();

    let refused = stderr(&refused_start(root, phase));

    assert!(
        refused.contains("fallback_agents") && refused.contains("devflow.toml"),
        "the refusal names the key and the file\nstderr: {refused}"
    );
}

/// The flag wins the value; it does not excuse a broken config file. The same
/// valid `--fallback-agent codex` dry run passes with no `devflow.toml` and is
/// refused when the file names no agent or does not parse.
#[test]
fn a_valid_flag_does_not_mask_an_invalid_config_key() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5156);
    init_repo(root, phase);
    let fake = stub_dir(&[("codex", AGENT_STUB)]);
    let flag = ["--fallback-agent", "codex"];

    // Control: the flag alone is valid.
    let control = dry_run(root, phase, &fake, &flag);
    assert_success(&control, "the flag alone");
    assert!(
        stdout(&control).contains(&fallback_line("codex")),
        "the flag arms codex\nstdout: {}",
        stdout(&control)
    );

    for (contents, what, names) in [
        (
            "fallback_agents = [\"nosuch\"]\n",
            "a key naming no agent",
            &["fallback_agents", "devflow.toml"][..],
        ),
        (
            "fallback_agents = \n",
            "a file that does not parse",
            &["devflow.toml"][..],
        ),
    ] {
        fs::write(root.join("devflow.toml"), contents).unwrap();
        let output = dry_run(root, phase, &fake, &flag);
        assert!(
            !output.status.success(),
            "{what} refuses start even with a valid flag\nstdout: {}\nstderr: {}",
            stdout(&output),
            stderr(&output)
        );
        let refused = stderr(&output);
        for name in names {
            assert!(
                refused.contains(name),
                "{what}: the refusal names {name}\nstderr: {refused}"
            );
        }
    }
}

/// A fresh git repository nested below a directory holding `.devflow/` and a
/// `devflow.toml` resolves to itself rather than crossing its git boundary
/// into the outer project. Control: a plain subdirectory (no `.git`) under the
/// same outer directory still resolves to the outer project and reads its
/// `devflow.toml`.
#[test]
fn a_nested_fresh_repo_does_not_read_an_outer_devflow_toml() {
    let dir = tempfile::tempdir().unwrap();
    let outer = dir.path().join("outer");
    fs::create_dir_all(outer.join(".devflow")).unwrap();
    let phase = PhaseId::new(5157);
    init_repo(&outer, phase);
    fs::write(
        outer.join("devflow.toml"),
        "fallback_agents = [\"nosuch\"]\n",
    )
    .unwrap();

    let inner = outer.join("scratch/nested-fresh");
    fs::create_dir_all(&inner).unwrap();
    init_repo(&inner, phase);
    let fake = stub_dir(&[("claude", AGENT_STUB)]);

    let inner_out = dry_run(&inner, phase, &fake, &[]);
    assert_success(&inner_out, "nested fresh repo dry run");

    let plain_sub = outer.join("plain-sub");
    fs::create_dir_all(&plain_sub).unwrap();
    let control = dry_run(&plain_sub, phase, &fake, &[]);
    assert!(
        !control.status.success(),
        "control: plain subdir should resolve to outer project and hit its broken devflow.toml\nstdout: {}\nstderr: {}",
        stdout(&control),
        stderr(&control)
    );
    let control_err = stderr(&control);
    assert!(
        control_err.contains("fallback_agents") && control_err.contains("devflow.toml"),
        "control: expected outer devflow.toml refusal\nstderr: {control_err}"
    );
}

/// A missing fallback binary supplied via `--fallback-agent` names the flag
/// prefix so the operator does not mistake it for the primary `--agent`.
#[test]
fn a_missing_fallback_binary_from_flag_names_the_fallback_flag() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5158);
    init_repo(root, phase);
    let fake = stub_dir(&[("claude", AGENT_STUB)]);

    let output = dry_run(root, phase, &fake, &["--fallback-agent", "codex"]);
    assert!(
        !output.status.success(),
        "missing fallback binary must refuse start\nstdout: {}\nstderr: {}",
        stdout(&output),
        stderr(&output)
    );
    let refused = stderr(&output);
    assert!(
        refused.contains("--fallback-agent codex is not ready: agent binary `codex` not found"),
        "missing fallback binary refusal must prefix the error with --fallback-agent codex\nstderr: {refused}"
    );
}

/// A missing fallback binary supplied via `devflow.toml`'s `fallback_agent`
/// names the config key and does not cite `--fallback-agent <name>` as the
/// source of the refusal.
#[test]
fn a_missing_fallback_binary_from_config_names_the_config_key_not_the_flag() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5159);
    init_repo(root, phase);
    fs::write(root.join("devflow.toml"), "fallback_agents = [\"codex\"]\n").unwrap();
    let fake = stub_dir(&[("claude", AGENT_STUB)]);

    let output = dry_run(root, phase, &fake, &[]);
    assert!(
        !output.status.success(),
        "missing config fallback binary must refuse start\nstdout: {}\nstderr: {}",
        stdout(&output),
        stderr(&output)
    );
    let refused = stderr(&output);
    assert!(
        refused.contains(
            "devflow.toml's fallback_agents (codex) is refused: codex is not ready: agent binary `codex` not found"
        ),
        "refusal must name the config key and prefix the missing-binary error\nstderr: {refused}"
    );
    assert!(
        !refused.contains("--fallback-agent codex"),
        "config-key refusal must not cite --fallback-agent codex as the source\nstderr: {refused}"
    );
}

/// A driver-health (`health()`) refusal for a fallback supplied via
/// `devflow.toml` names the config key rather than `--fallback-agent <name>`.
/// Control: the same fixture with a ready `pi` stub passes `--dry-run`.
#[test]
fn a_not_ready_fallback_from_config_names_the_config_key_not_the_flag() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let phase = PhaseId::new(5160);
    init_repo(root, phase);
    fs::write(root.join("devflow.toml"), "fallback_agents = [\"pi\"]\n").unwrap();

    let not_ready = stub_dir(&[
        ("claude", AGENT_STUB),
        ("pi", "printf '{\"status\":\"not_ready\"}\\n'"),
    ]);
    let output = dry_run(root, phase, &not_ready, &[]);
    assert!(
        !output.status.success(),
        "not-ready config fallback must refuse start\nstdout: {}\nstderr: {}",
        stdout(&output),
        stderr(&output)
    );
    let refused = stderr(&output);
    assert!(
        refused.contains("devflow.toml's fallback_agents (pi) is refused: pi is not ready:"),
        "refusal must name the config key and readiness reason\nstderr: {refused}"
    );
    assert!(
        !refused.contains("--fallback-agent pi"),
        "config-key readiness refusal must not cite --fallback-agent pi\nstderr: {refused}"
    );

    let ready = stub_dir(&[
        ("claude", AGENT_STUB),
        ("pi", "printf '{\"status\":\"ready\"}\\n'"),
    ]);
    let control = dry_run(root, phase, &ready, &[]);
    assert_success(&control, "control: ready pi config fallback passes dry run");
}
