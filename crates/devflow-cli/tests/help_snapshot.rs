//! `--help` snapshot guard (15a): the committed snapshot is the contract
//! between the CLI surface and the docs (OPERATIONS.md, README). If this
//! test fails, the CLI changed — update the docs, then regenerate:
//!
//! ```bash
//! cargo run -q -p devflow -- --help > crates/devflow-cli/tests/snapshots/devflow-help.txt
//! ```
//!
//! The child is built by `common::hermetic_devflow`, so it never reads the
//! operator's real config or cache (999.141); the help text does not depend
//! on either.

mod common;

/// Normalize trailing whitespace per line so editor/clap cosmetic drift
/// doesn't produce false diffs.
fn normalized(text: &str) -> String {
    text.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_string()
}

#[test]
fn help_output_matches_committed_snapshot() {
    let home = common::HermeticHome::new();
    let output = common::hermetic_devflow(&home)
        .arg("--help")
        .output()
        .expect("run devflow --help");
    assert!(output.status.success());
    let actual = normalized(&String::from_utf8_lossy(&output.stdout));
    let expected = normalized(include_str!("snapshots/devflow-help.txt"));

    assert_eq!(
        actual, expected,
        "\n`devflow --help` drifted from tests/snapshots/devflow-help.txt.\n\
         If the CLI change is intentional: update OPERATIONS.md (and README \
         once rewritten), then regenerate the snapshot:\n\
         cargo run -q -p devflow -- --help > crates/devflow-cli/tests/snapshots/devflow-help.txt\n"
    );
}

/// The `stop` line of a `devflow --help` output.
fn stop_line(help: &str) -> &str {
    help.lines()
        .find(|line| line.trim_start().starts_with("stop "))
        .expect("the help lists stop")
}

/// Whether a `stop` help line names the user service `stop` stops (D-05), and neither
/// the supervisor socket nor `--launch`, both gone with the detached supervisor.
fn names_the_user_service_stop(line: &str) -> bool {
    line.contains("user service")
        && !line.contains("supervisor socket")
        && !line.contains("--launch")
}

#[test]
fn stop_help_names_the_user_service_not_the_supervisor_socket() {
    /// The line as it stood before the holder arm replaced the lock.
    const LINE_AS_IT_STOOD: &str = "  stop       End a running phase cleanly: answers its open gate with a rejection when a live waiter holds it; otherwise addresses the run's supervisor socket — `shutdown` when ALIVE, the guarded backstop when STALE, the per-phase lock holder when GONE. `--launch <id>` tears down only the socket with that launch id (the form `devflow doctor` prints for an orphan). Never signals a pid recorded in state. Idempotent: safe to run against an already-stopped, never-started, or already-dead phase";
    /// The line before the user-service stop (52.2-05's snapshot).
    const LINE_BEFORE_THE_USER_SERVICE: &str = "  stop     End a running phase cleanly: answers its open gate with a rejection when a live waiter holds it; otherwise addresses the run's supervisor socket — `shutdown` when ALIVE, the guarded backstop when STALE. When no socket answers, it signals the phase's foreground holder (a `start` or `resume` before its spawn, a hand-run `advance`) once its identity is confirmed. `--launch <id>` tears down only the socket with that launch id (the form `devflow doctor` prints for an orphan). Never signals a pid recorded in state. Idempotent: safe to run against an already-stopped, never-started, or already-dead phase";
    for control in [LINE_AS_IT_STOOD, LINE_BEFORE_THE_USER_SERVICE] {
        assert!(
            !names_the_user_service_stop(control),
            "control: the check fails on an old line: {control}"
        );
    }
    let line = stop_line(include_str!("snapshots/devflow-help.txt"));
    assert!(names_the_user_service_stop(line), "{line}");
}

fn cleanup_line(help: &str) -> &str {
    command_line(help, "cleanup")
}

fn states_the_run_record_rule(line: &str) -> bool {
    line.contains("run record names") && !line.contains("a worktree with no run state")
}

#[test]
fn cleanup_help_states_the_run_record_rule() {
    const LINE_BEFORE_177_WORDING: &str = "  cleanup      Remove what is safe to remove: a finished run, a dead start's reservation, or a worktree with no run state, once its branch is merged into the base, its worktree is clean and no run is live. Says why it keeps the rest, and names `devflow discard` (or `devflow resume` for an incomplete run)";
    assert!(!states_the_run_record_rule(LINE_BEFORE_177_WORDING));

    let line = cleanup_line(include_str!("snapshots/devflow-help.txt"));
    assert!(states_the_run_record_rule(line), "{line}");
    assert!(line.is_ascii(), "{line}");
}

fn readme_cleanup_row(readme: &str) -> &str {
    readme
        .lines()
        .find(|line| line.starts_with("| `devflow cleanup` |"))
        .expect("README lists the `devflow cleanup` row")
}

#[test]
fn readme_cleanup_row_states_the_run_record_rule() {
    const ROW_BEFORE_177_WORDING: &str =
        "| `devflow cleanup` | Remove phase worktrees and their feature branches |";
    let states_rule = |row: &str| {
        states_the_run_record_rule(row)
            && !row.contains("Remove phase worktrees and their feature branches")
    };
    assert!(!states_rule(ROW_BEFORE_177_WORDING));

    let row = readme_cleanup_row(include_str!("../../../README.md"));
    assert!(states_rule(row), "{row}");
}

fn attempt_help_line(help: &str) -> &str {
    let mut lines = help
        .lines()
        .filter(|line| line.trim_start().starts_with("--attempt <K>"));
    let line = lines.next().expect("logs --help lists --attempt <K>");
    assert!(
        lines.next().is_none(),
        "logs --help lists --attempt <K> only once"
    );
    line
}

fn says_k_survives_pruning(text: &str) -> bool {
    text.contains("pruning old output never changes it") && !text.contains("1 is the oldest")
}

fn readme_logs_row(readme: &str) -> &str {
    readme
        .lines()
        .find(|line| line.starts_with("| `devflow logs "))
        .expect("README lists the `devflow logs` row")
}

#[test]
fn logs_attempt_help_says_k_survives_pruning() {
    const ATTEMPT_LINE_BEFORE_500_FIX: &str = "      --attempt <K>    Print a finished attempt's retained output instead: 1 is the oldest attempt `devflow history` lists";
    assert!(!says_k_survives_pruning(ATTEMPT_LINE_BEFORE_500_FIX));

    let home = common::HermeticHome::new();
    let output = common::hermetic_devflow(&home)
        .args(["logs", "--help"])
        .output()
        .expect("run devflow logs --help");
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).expect("help is UTF-8");
    let line = attempt_help_line(&help);
    assert!(says_k_survives_pruning(line), "{line}");
    assert!(line.is_ascii(), "{line}");
}

#[test]
fn readme_logs_row_says_k_survives_pruning() {
    const ROW_BEFORE_500_FIX: &str = "| `devflow logs [--phase N] [--follow] [--stderr] [--attempt K]` | Print or follow (`-f`) an agent's captured output for a phase; a `devflow_ask` call waiting for an answer prints one waiting line and one closing line on stderr instead of a heartbeat every 30 s. `--attempt K` prints a finished launch's kept output instead (1 is the oldest; `devflow history` names the attempt on each launch line); an attempt keeps stdout only |";
    assert!(!says_k_survives_pruning(ROW_BEFORE_500_FIX));

    let row = readme_logs_row(include_str!("../../../README.md"));
    assert!(says_k_survives_pruning(row), "{row}");
}

/// Help terms for surface v4.0 removed (D-01, D-03): the Ship and Define stages, the
/// rate-limit cron arm cut in 52-09/52-10, the `recover` verb (D-06), and the threshold
/// proposals with their `calibration` command (55.2 D-02). Matched case-insensitively as
/// whole words or phrases, so `shipped`, `relationship`, `undefined`, `recovery` or
/// `recalibration` is not a hit. Later cut plans append to this list.
const REMOVED_HELP_TERMS: &[&str] = &[
    "Ship",
    "Define",
    "cron arm",
    "recover",
    "calibration",
    "threshold proposal",
];

/// The terms of [`REMOVED_HELP_TERMS`] that `text` names as a whole word or phrase.
fn removed_terms_in(text: &str) -> Vec<&'static str> {
    let haystack = text.to_lowercase();
    REMOVED_HELP_TERMS
        .iter()
        .copied()
        .filter(|term| {
            let needle = term.to_lowercase();
            haystack.match_indices(&needle).any(|(at, _)| {
                let before = haystack[..at].chars().next_back();
                let after = haystack[at + needle.len()..].chars().next();
                !before.is_some_and(char::is_alphanumeric)
                    && !after.is_some_and(char::is_alphanumeric)
            })
        })
        .collect()
}

#[test]
fn help_names_no_removed_surface() {
    assert_eq!(
        removed_terms_in("Begin the workflow for a phase: Define → Plan → Code → Validate → Ship"),
        ["Ship", "Define"],
        "control: the matcher must report both removed stages in the 3.0.0 start line"
    );
    for planted in [
        "Pipeline mode: `auto` runs to Ship unattended; `supervise` gates at Validate",
        "a rate limit with no fallback takes the cron arm",
        "does not reset the workflow to define",
        "  recover  Recover or inspect stale/abandoned workflow state",
        "  calibration  Approve a threshold proposal that auto-answer calibration wrote",
        "worktree, branches and calibration ids",
    ] {
        assert!(
            !removed_terms_in(planted).is_empty(),
            "control: the matcher must report the 3.0.0 line {planted:?}"
        );
    }
    for clean in [
        "shipped",
        "relationship",
        "finished",
        "undefined",
        "recovery",
        "recalibration",
    ] {
        assert!(
            removed_terms_in(clean).is_empty(),
            "control: {clean:?} is not a removed term"
        );
    }

    let home = common::HermeticHome::new();
    for args in [
        &["--help"][..],
        &["start", "--help"],
        &["resume", "--help"],
        &["status", "--help"],
    ] {
        let output = common::hermetic_devflow(&home)
            .args(args)
            .output()
            .expect("run devflow help");
        assert!(output.status.success(), "devflow {args:?} failed");
        let help = String::from_utf8_lossy(&output.stdout);
        let found = removed_terms_in(&help);
        assert!(
            found.is_empty(),
            "`devflow {}` still names {found:?}:\n{help}",
            args.join(" ")
        );
    }
}

/// The line of a `devflow --help` output that lists subcommand `name`.
fn command_line<'a>(help: &'a str, name: &str) -> &'a str {
    let prefix = format!("{name} ");
    help.lines()
        .find(|line| line.trim_start().starts_with(&prefix))
        .unwrap_or_else(|| panic!("the help lists {name}"))
}

/// #499 and #504 (D-15): `wait` says why to call it, `stop` says it ends the coding agent
/// too and which outcomes it reports, and `gate` no longer calls gates "pause points",
/// which collided with `devflow pause`. `wait --help` names the systemd user unit the run
/// lives in, the reason a caller has to wait at all.
#[test]
fn help_says_why_to_wait_and_what_stop_and_gate_do() {
    let home = common::HermeticHome::new();
    let output = common::hermetic_devflow(&home)
        .arg("--help")
        .output()
        .expect("run devflow --help");
    assert!(output.status.success(), "devflow --help failed");
    let help = String::from_utf8_lossy(&output.stdout);

    let wait = command_line(&help, "wait");
    assert!(wait.contains("so you know when to act"), "{wait}");
    let stop = command_line(&help, "stop");
    assert!(
        stop.contains("ending the runner and the coding agent"),
        "{stop}"
    );
    assert!(names_the_user_service_stop(stop), "{stop}");
    let gate = command_line(&help, "gate");
    assert!(
        gate.contains("the points where a run stops for your answer"),
        "{gate}"
    );
    assert!(
        !gate
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == "pause"),
        "the gate line still says pause: {gate}"
    );

    let output = common::hermetic_devflow(&home)
        .args(["wait", "--help"])
        .output()
        .expect("run devflow wait --help");
    assert!(output.status.success(), "devflow wait --help failed");
    let wait_help = String::from_utf8_lossy(&output.stdout);
    assert!(wait_help.contains("systemd user unit"), "{wait_help}");
}
