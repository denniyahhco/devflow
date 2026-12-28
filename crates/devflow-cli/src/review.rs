//! The external review round before a run finishes (Phase 55.1, issue #289).
//!
//! After an Auto Validate reads GSD's `passed` with the agent PASS on HEAD, a
//! run whose `devflow.toml` names a `[review] command` runs that one command in
//! the phase worktree before it can finish (D-01, D-07, D-08). DevFlow launches
//! no agent for it and never uses `/gsd-code-review`. The command is exec'd as
//! an argv vector, bounded by `timeout_secs` and run in its own process group
//! (D-05); DevFlow passes the round contract as `DEVFLOW_REVIEW_*` variables
//! (D-03, D-10) and reads the D-04 result back from `DEVFLOW_REVIEW_RESULT`.
//! The round's files live under `.devflow/reviews/phase-<padded>/round-<n>/`,
//! outside the tracked tree (D-21). The review's outcome joins the D-45
//! evidence as a [`ReviewFact`] (D-22); a valid round is recorded in one state
//! commit, and only there does the round count rise (D-11, D-14).
//!
//! Decisions D-01..D-25 of the phase's CONTEXT shape this module; D-29 and D-30
//! add [`State::review_required`]. The D-04 result type is CLI-local on purpose:
//! it is read by hand from a [`serde_json::Value`] (this crate has no `serde`
//! derive dependency), and keeping it out of `devflow-core` costs no semver
//! surface (D-04).

use crate::CliError;
use crate::pipeline_launch::commit;
use crate::pipeline_outcomes::{evidence_root, truncate_reason};
use crate::run_ownership::recorded_branch;
use devflow_core::events;
use devflow_core::gates::{GATE_CONTEXT_DISPLAY_CHARS, render_gate_context};
use devflow_core::git::{MeasureStart, measure_start};
use devflow_core::phase_id::PhaseId;
use devflow_core::state::State;
use serde_json::Value;
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::process::ExitStatus;
use std::time::{Duration, Instant};

/// Where the review command writes its D-04 result (a file path).
pub(crate) const REVIEW_RESULT_ENV: &str = "DEVFLOW_REVIEW_RESULT";
/// The round's directory, for the report and anything else the command keeps.
pub(crate) const REVIEW_DIR_ENV: &str = "DEVFLOW_REVIEW_DIR";
/// The base the review is measured from: the merge-base recorded at round 1.
pub(crate) const REVIEW_BASE_ENV: &str = "DEVFLOW_REVIEW_BASE";
/// The commit this round reviews from: the last reviewed HEAD, else the base.
pub(crate) const REVIEW_FROM_ENV: &str = "DEVFLOW_REVIEW_FROM";
/// The HEAD this round reviews.
pub(crate) const REVIEW_HEAD_ENV: &str = "DEVFLOW_REVIEW_HEAD";
/// This round's number, from 1.
pub(crate) const REVIEW_ROUND_ENV: &str = "DEVFLOW_REVIEW_ROUND";
/// The round cap.
pub(crate) const REVIEW_CAP_ENV: &str = "DEVFLOW_REVIEW_CAP";
/// How many lanes must return a review for the result to count.
pub(crate) const REVIEW_MIN_LANES_ENV: &str = "DEVFLOW_REVIEW_MIN_LANES";
/// The phase, as DevFlow displays it.
pub(crate) const REVIEW_PHASE_ENV: &str = "DEVFLOW_REVIEW_PHASE";
/// The absolute path of the previous round's report, from round 2 on.
pub(crate) const REVIEW_PREVIOUS_REPORT_ENV: &str = "DEVFLOW_REVIEW_PREVIOUS_REPORT";
/// The reviewer lanes to run, comma-separated.
pub(crate) const REVIEWERS_ENV: &str = "DEVFLOW_REVIEWERS";

/// Lanes that must return a review (`findings` or `clean`) for a result to
/// count (D-20).
pub(crate) const DEFAULT_MIN_LANES: u32 = 2;
/// The bound on one review command run, in seconds: 45 minutes (D-05).
pub(crate) const DEFAULT_TIMEOUT_SECS: u64 = 2700;
/// The round cap (D-14).
pub(crate) const DEFAULT_ROUNDS: u32 = 3;
/// At most this many `blocking_findings` titles are kept (operator Q1).
pub(crate) const MAX_FINDING_TITLES: usize = 10;
/// Each kept title is one sanitized line of at most this many characters.
pub(crate) const FINDING_TITLE_CHARS: usize = 200;
/// A lane or reviewer name is 1 to this many characters of `[A-Za-z0-9_-]`.
pub(crate) const MAX_NAME_CHARS: usize = 64;

/// How often a running review command is polled for its exit and a stop.
const REVIEW_POLL: Duration = Duration::from_millis(100);

/// What a required review with no command says (D-29, review item 2).
const REQUIRED_REVIEW_HAS_NO_COMMAND: &str = "devflow.toml has no [review] command, and this run \
     requires a review (D-29); restore it, or abort the run";

/// The `[review]` table of `devflow.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReviewConfig {
    /// The command, as an argv vector: run with no shell.
    pub(crate) command: Vec<String>,
    /// The default reviewer lanes, passed in [`REVIEWERS_ENV`].
    pub(crate) reviewers: Vec<String>,
    /// [`DEFAULT_MIN_LANES`] unless set.
    pub(crate) min_lanes: u32,
    /// [`DEFAULT_TIMEOUT_SECS`] unless set.
    pub(crate) timeout_secs: u64,
    /// [`DEFAULT_ROUNDS`] unless set.
    pub(crate) rounds: u32,
}

/// The keys a `[review]` table may hold.
const REVIEW_KEYS: [&str; 5] = [
    "command",
    "reviewers",
    "min_lanes",
    "timeout_secs",
    "rounds",
];

/// The rule a lane or reviewer name follows, as refusals spell it.
const NAME_RULE: &str = "1 to 64 characters of A-Z, a-z, 0-9, _ and -";

/// The `[review]` table of `project_root/devflow.toml`. A missing file, no
/// `[review]` table, or a table without `command` is `Ok(None)`: no review
/// (D-02); a table without `command` still has its other keys checked. A file
/// that does not parse is `Err("devflow.toml: <error>")`, and any other read
/// error is an `Err` naming the file. [auto] Unlike `rotate_at_utilization`
/// this never warns and defaults: a configured review is never silently
/// skipped. Missing keys take the defaults. Every refusal names
/// `review.<key>` (D-05, D-14, D-20):
/// - an unknown key is refused, so a misspelled key never falls back to a
///   default ([auto] restrictive verbs);
/// - `command` is a non-empty array of non-empty strings;
/// - `reviewers` is an array of unique plain names ([`is_plain_name`]);
/// - `min_lanes` and `rounds` are whole numbers from 1 that fit `u32`, and
///   `timeout_secs` a whole number from 1;
/// - with a `command`, a non-empty `reviewers` list shorter than `min_lanes` is
///   refused, so no config asks for a review that can never be clean (D-20).
pub(crate) fn review_config(project_root: &Path) -> Result<Option<ReviewConfig>, String> {
    let path = project_root.join("devflow.toml");
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "devflow.toml: {} could not be read ({error})",
                path.display()
            ));
        }
    };
    let table = toml::from_str::<toml::Table>(&contents)
        .map_err(|error| format!("devflow.toml: {error}"))?;
    let Some(review) = table.get("review") else {
        return Ok(None);
    };
    let toml::Value::Table(review) = review else {
        return Err("devflow.toml: `review` must be a table ([review])".to_string());
    };
    if let Some(key) = review
        .keys()
        .find(|key| !REVIEW_KEYS.contains(&key.as_str()))
    {
        return Err(format!(
            "devflow.toml: review.{key} is not a review setting (known: {})",
            REVIEW_KEYS.join(", ")
        ));
    }
    let command = review.get("command").map(command_argv).transpose()?;
    let reviewers = review
        .get("reviewers")
        .map(reviewer_names)
        .transpose()?
        .unwrap_or_default();
    let min_lanes = small_whole_number(review, "min_lanes", DEFAULT_MIN_LANES)?;
    let timeout_secs = whole_number(review, "timeout_secs", DEFAULT_TIMEOUT_SECS)?;
    let rounds = small_whole_number(review, "rounds", DEFAULT_ROUNDS)?;
    let Some(command) = command else {
        return Ok(None);
    };
    if !reviewers.is_empty() && reviewers.len() < usize::try_from(min_lanes).unwrap_or(usize::MAX) {
        return Err(format!(
            "devflow.toml: review.reviewers names {} reviewer(s), fewer than review.min_lanes \
             ({min_lanes}), so no round could ever be clean",
            reviewers.len()
        ));
    }
    Ok(Some(ReviewConfig {
        command,
        reviewers,
        min_lanes,
        timeout_secs,
        rounds,
    }))
}

/// `review.command`: a non-empty array of non-empty strings.
fn command_argv(value: &toml::Value) -> Result<Vec<String>, String> {
    let refused = || {
        format!(
            "devflow.toml: review.command must be a non-empty array of non-empty strings \
             (got {value})"
        )
    };
    let items = value.as_array().ok_or_else(refused)?;
    if items.is_empty() {
        return Err(refused());
    }
    items
        .iter()
        .map(|item| {
            item.as_str()
                .filter(|argument| !argument.is_empty())
                .map(str::to_string)
                .ok_or_else(refused)
        })
        .collect()
}

/// `review.reviewers`: an array of unique plain names.
fn reviewer_names(value: &toml::Value) -> Result<Vec<String>, String> {
    let refused = || {
        format!(
            "devflow.toml: review.reviewers must be an array of unique names of {NAME_RULE} \
             (got {value})"
        )
    };
    let names = value
        .as_array()
        .ok_or_else(refused)?
        .iter()
        .map(|item| {
            item.as_str()
                .filter(|name| is_plain_name(name))
                .map(str::to_string)
                .ok_or_else(refused)
        })
        .collect::<Result<Vec<String>, String>>()?;
    if first_repeat(&names).is_some() {
        return Err(refused());
    }
    Ok(names)
}

/// `review.<key>`, a TOML integer of at least 1, else `default`.
fn whole_number(review: &toml::Table, key: &str, default: u64) -> Result<u64, String> {
    match review.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_integer()
            .and_then(|number| u64::try_from(number).ok())
            .filter(|number| *number >= 1)
            .ok_or_else(|| {
                format!(
                    "devflow.toml: review.{key} must be a whole number of at least 1 (got {value})"
                )
            }),
    }
}

/// [`whole_number`] that must also fit `u32`.
fn small_whole_number(review: &toml::Table, key: &str, default: u32) -> Result<u32, String> {
    let refused = |got: &dyn std::fmt::Display| {
        format!(
            "devflow.toml: review.{key} must be a whole number from 1 to {} (got {got})",
            u32::MAX
        )
    };
    let number = whole_number(review, key, u64::from(default)).map_err(|_| {
        review
            .get(key)
            .map_or_else(|| refused(&"nothing"), |value| refused(value))
    })?;
    u32::try_from(number).map_err(|_| refused(&number))
}

/// The first name `names` holds more than once.
fn first_repeat(names: &[String]) -> Option<&str> {
    let mut seen = BTreeSet::new();
    names
        .iter()
        .map(String::as_str)
        .find(|name| !seen.insert(*name))
}

/// The `--reviewers` and `--review-rounds` overrides of `devflow start` and
/// `devflow resume` (D-03, D-14).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ReviewFlags {
    /// The reviewer lanes for this run, replacing `review.reviewers`.
    pub(crate) reviewers: Vec<String>,
    /// The round cap for this run, replacing `review.rounds`.
    pub(crate) rounds: Option<u32>,
}

/// Judge `flags` against the `[review]` config (D-03, D-14, D-20). Empty flags
/// are always fine. [auto] Restrictive verbs: a flag with no `[review]
/// command` to act on is refused, not ignored. Reviewer names follow the lane
/// name rule with no repeats, a list shorter than `min_lanes` is refused, and
/// `--review-rounds 0` is refused. Messages carry no verb prefix: the caller
/// adds `start:` or `resume:`.
pub(crate) fn check_flags(
    config: Option<&ReviewConfig>,
    flags: &ReviewFlags,
) -> Result<(), String> {
    if flags.reviewers.is_empty() && flags.rounds.is_none() {
        return Ok(());
    }
    let Some(config) = config else {
        return Err(
            "--reviewers and --review-rounds need a `[review] command` in devflow.toml; \
             none is configured"
                .to_string(),
        );
    };
    if let Some(name) = flags.reviewers.iter().find(|name| !is_plain_name(name)) {
        return Err(format!(
            "--reviewers names {name:?}, which is not {NAME_RULE}"
        ));
    }
    if let Some(name) = first_repeat(&flags.reviewers) {
        return Err(format!("--reviewers names {name:?} more than once"));
    }
    if !flags.reviewers.is_empty()
        && flags.reviewers.len() < usize::try_from(config.min_lanes).unwrap_or(usize::MAX)
    {
        return Err(format!(
            "--reviewers names {} reviewer(s), fewer than the review's min_lanes ({}), so no \
             round could ever be clean",
            flags.reviewers.len(),
            config.min_lanes
        ));
    }
    if flags.rounds == Some(0) {
        return Err("--review-rounds must be at least 1 (got 0)".to_string());
    }
    Ok(())
}

/// What one reviewer lane did (D-04).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LaneOutcome {
    /// The lane reviewed and found something.
    Findings,
    /// The lane reviewed and found nothing.
    Clean,
    /// The lane ran and returned no review.
    Dropped,
    /// The lane did not run.
    Skipped,
}

impl LaneOutcome {
    /// The outcome named `name` in the D-04 result, lowercase.
    pub(crate) fn from_name(name: &str) -> Option<LaneOutcome> {
        match name {
            "findings" => Some(LaneOutcome::Findings),
            "clean" => Some(LaneOutcome::Clean),
            "dropped" => Some(LaneOutcome::Dropped),
            "skipped" => Some(LaneOutcome::Skipped),
            _ => None,
        }
    }

    /// The outcome's name, as the result and the events spell it.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            LaneOutcome::Findings => "findings",
            LaneOutcome::Clean => "clean",
            LaneOutcome::Dropped => "dropped",
            LaneOutcome::Skipped => "skipped",
        }
    }

    /// Whether the lane returned a review, the only lanes that count toward
    /// the minimum (D-04a, D-20).
    pub(crate) fn returned(self) -> bool {
        matches!(self, LaneOutcome::Findings | LaneOutcome::Clean)
    }
}

/// One lane of a D-04 result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Lane {
    /// The lane's name.
    pub(crate) name: String,
    /// What it did.
    pub(crate) outcome: LaneOutcome,
    /// Why it dropped or skipped, when the command says.
    pub(crate) reason: Option<String>,
    /// How many citations it made, recorded and never judged.
    pub(crate) citations: Option<u64>,
}

/// A D-04 result that DevFlow accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReviewResult {
    /// Whether the review blocks the finish. The only field that routes.
    pub(crate) blocking: bool,
    /// Every lane, counted or not.
    pub(crate) lanes: Vec<Lane>,
    /// The report, an existing file inside the round directory: the round
    /// directory as given joined with [`ReviewResult::report_in_round`].
    pub(crate) report: PathBuf,
    /// The report's canonical path relative to the canonical round directory
    /// (review item 12): what [`project_relative_report`] joins.
    pub(crate) report_in_round: PathBuf,
    /// The bounded titles of the blocking findings, display only.
    pub(crate) blocking_findings: Vec<String>,
}

/// Whether `name` is a plain lane or reviewer name: 1 to [`MAX_NAME_CHARS`]
/// bytes of `[A-Za-z0-9_-]`. [auto] Names reach events and the close-out
/// note's `--lanes`, so they stay plain (research A7); a byte loop, so no
/// regex crate is needed.
pub(crate) fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_CHARS
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// The report's path relative to the project root, as State and the events
/// record it: the fixed `.devflow/reviews/phase-<padded>/round-<round>/`
/// prefix joined with [`ReviewResult::report_in_round`]. It never strips the
/// project root, which may be a symlinked, non-canonical path while the report
/// is canonical (review item 12).
pub(crate) fn project_relative_report(phase: PhaseId, round: u32, result: &ReviewResult) -> String {
    Path::new(".devflow/reviews")
        .join(format!("phase-{}", phase.padded()))
        .join(format!("round-{round}"))
        .join(&result.report_in_round)
        .to_string_lossy()
        .into_owned()
}

/// Read the D-04 result at `result_path`, by hand from a [`Value`] (review
/// item 1). Unknown top-level and lane fields are ignored: commands may add
/// fields. Every lane name must be plain ([`is_plain_name`]). A relative
/// `report` resolves against `round_dir`; canonicalized, it must be a regular
/// file under the canonical `round_dir`, so a `..` or a symlink out is
/// [`ReviewFailure::NoReport`] ([auto] research A4). Fewer than `min_lanes`
/// distinct lane names that returned a review is a failure even when the
/// result blocks (D-04a, D-20): a repeated name counts once. `citations` is
/// recorded and never compared (D-04). `blocking_findings` is optional and
/// display-only: anything but an array of strings is an empty list, and the
/// kept titles are bounded here, the one place they are (operator Q1).
pub(crate) fn parse_result(
    result_path: &Path,
    round_dir: &Path,
    min_lanes: u32,
) -> Result<ReviewResult, ReviewFailure> {
    let text = std::fs::read_to_string(result_path).map_err(|_| ReviewFailure::NoResult)?;
    let value = serde_json::from_str::<Value>(&text)
        .map_err(|error| ReviewFailure::BadResult(format!("the result is not JSON: {error}")))?;
    let Some(object) = value.as_object() else {
        return Err(ReviewFailure::BadResult(
            "the result is not a JSON object".to_string(),
        ));
    };
    let blocking = object
        .get("blocking")
        .and_then(Value::as_bool)
        .ok_or_else(|| ReviewFailure::BadResult("`blocking` must be true or false".to_string()))?;
    let lanes = object
        .get("lanes")
        .and_then(Value::as_array)
        .ok_or_else(|| ReviewFailure::BadResult("`lanes` must be an array".to_string()))?
        .iter()
        .enumerate()
        .map(|(index, lane)| parse_lane(index, lane))
        .collect::<Result<Vec<Lane>, ReviewFailure>>()?;
    let report = object
        .get("report")
        .and_then(Value::as_str)
        .ok_or_else(|| ReviewFailure::BadResult("`report` must be a string".to_string()))?;
    let report_in_round = report_in_round(round_dir, Path::new(report))?;
    let returned_names: BTreeSet<&str> = lanes
        .iter()
        .filter(|lane| lane.outcome.returned())
        .map(|lane| lane.name.as_str())
        .collect();
    let returned = u32::try_from(returned_names.len()).unwrap_or(u32::MAX);
    if returned < min_lanes {
        return Err(ReviewFailure::TooFewLanes {
            returned,
            min: min_lanes,
        });
    }
    let blocking_findings = object
        .get("blocking_findings")
        .and_then(Value::as_array)
        .and_then(|titles| {
            titles
                .iter()
                .map(Value::as_str)
                .collect::<Option<Vec<&str>>>()
        })
        .map(|titles| {
            titles
                .into_iter()
                .take(MAX_FINDING_TITLES)
                .map(|title| render_gate_context(title, FINDING_TITLE_CHARS))
                .collect()
        })
        .unwrap_or_default();
    Ok(ReviewResult {
        blocking,
        lanes,
        report: round_dir.join(&report_in_round),
        report_in_round,
        blocking_findings,
    })
}

/// `report`, resolved against `round_dir` when relative and canonicalized,
/// relative to the canonical `round_dir`. A report that does not exist, is no
/// regular file, cannot be opened for reading (#605, D-04), or resolves outside
/// the round directory is [`ReviewFailure::NoReport`].
fn report_in_round(round_dir: &Path, report: &Path) -> Result<PathBuf, ReviewFailure> {
    let canonical_round = std::fs::canonicalize(round_dir).map_err(|_| ReviewFailure::NoReport)?;
    let canonical_report =
        std::fs::canonicalize(round_dir.join(report)).map_err(|_| ReviewFailure::NoReport)?;
    let inside = canonical_report
        .strip_prefix(&canonical_round)
        .map_err(|_| ReviewFailure::NoReport)?;
    if inside.as_os_str().is_empty() || !canonical_report.is_file() {
        return Err(ReviewFailure::NoReport);
    }
    // Opened and dropped: close-out and a later delta review read this file.
    std::fs::File::open(&canonical_report).map_err(|_| ReviewFailure::NoReport)?;
    Ok(inside.to_path_buf())
}

/// The lane at `index` of a D-04 result.
fn parse_lane(index: usize, lane: &Value) -> Result<Lane, ReviewFailure> {
    let field = |name: &str| format!("`lanes[{index}].{name}`");
    let name = lane
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| ReviewFailure::BadResult(format!("{} must be a string", field("name"))))?;
    if !is_plain_name(name) {
        return Err(ReviewFailure::BadResult(format!(
            "{} must be {NAME_RULE}",
            field("name")
        )));
    }
    let outcome = lane
        .get("outcome")
        .and_then(Value::as_str)
        .and_then(LaneOutcome::from_name)
        .ok_or_else(|| {
            ReviewFailure::BadResult(format!(
                "{} must be findings, clean, dropped or skipped",
                field("outcome")
            ))
        })?;
    let reason = match lane.get("reason") {
        None | Some(Value::Null) => None,
        Some(Value::String(reason)) => Some(reason.clone()),
        Some(_) => {
            return Err(ReviewFailure::BadResult(format!(
                "{} must be a string",
                field("reason")
            )));
        }
    };
    let citations = match lane.get("citations") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_u64().ok_or_else(|| {
            ReviewFailure::BadResult(format!("{} must be a whole number", field("citations")))
        })?),
    };
    Ok(Lane {
        name: name.to_string(),
        outcome,
        reason,
        citations,
    })
}

/// The one joiner every display of the blocking titles uses (the quick note,
/// a gate context, the finish line): the titles joined with "; ", cut to the
/// display bound.
pub(crate) fn findings_line(titles: &[String]) -> String {
    render_gate_context(&titles.join("; "), GATE_CONTEXT_DISPLAY_CHARS)
}

/// Why a review round produced no valid result. Never persisted: a failed
/// round counts no round (D-13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReviewFailure {
    /// The command ran past `timeout_secs`; its group was killed (D-05).
    Timeout,
    /// The command exited non-zero, or by a signal (`None`).
    Exit(Option<i32>),
    /// The command could not be started.
    Spawn(String),
    /// Waiting for the command failed; its group was killed.
    Wait(String),
    /// The command exited 0 and wrote no result.
    NoResult,
    /// The result is not the D-04 shape; names the field.
    BadResult(String),
    /// The result's `report` names no readable file inside the round directory.
    NoReport,
    /// Fewer lanes returned a review than the minimum (D-04a).
    TooFewLanes {
        /// Lanes that returned `findings` or `clean`.
        returned: u32,
        /// The minimum.
        min: u32,
    },
    /// The `[review]` config is missing where a review is required, or invalid.
    Config(String),
    /// A git read the round needs failed.
    Git(String),
}

impl ReviewFailure {
    /// The failure's name in events: no path, no tool text (Pitfall 11).
    pub(crate) fn label(&self) -> &'static str {
        match self {
            ReviewFailure::Timeout => "timeout",
            ReviewFailure::Exit(_) => "exit",
            ReviewFailure::Spawn(_) => "spawn",
            ReviewFailure::Wait(_) => "wait",
            ReviewFailure::NoResult => "no_result",
            ReviewFailure::BadResult(_) => "bad_result",
            ReviewFailure::NoReport => "no_report",
            ReviewFailure::TooFewLanes { .. } => "too_few_lanes",
            ReviewFailure::Config(_) => "config",
            ReviewFailure::Git(_) => "git",
        }
    }

    /// The failure in full, for the operator.
    pub(crate) fn detail(&self) -> String {
        match self {
            ReviewFailure::Timeout => {
                "the review command ran past its timeout_secs; its process group was killed"
                    .to_string()
            }
            ReviewFailure::Exit(Some(code)) => format!("the review command exited {code}"),
            ReviewFailure::Exit(None) => "the review command was ended by a signal".to_string(),
            ReviewFailure::Spawn(error) => format!("the review command could not start: {error}"),
            ReviewFailure::Wait(error) => {
                format!("the review command could not be waited for: {error}")
            }
            ReviewFailure::NoResult => {
                format!("the review command exited 0 and wrote no result to {REVIEW_RESULT_ENV}")
            }
            ReviewFailure::BadResult(error) => format!("the review result is invalid: {error}"),
            ReviewFailure::NoReport => {
                "the review result's report names no readable file inside the round directory"
                    .to_string()
            }
            ReviewFailure::TooFewLanes { returned, min } => {
                format!("only {returned} review lane(s) returned a review; at least {min} must")
            }
            ReviewFailure::Config(error) | ReviewFailure::Git(error) => error.clone(),
        }
    }
}

/// The last valid round, as the routes and the displays read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReviewSummary {
    /// The round's number, from 1.
    pub(crate) round: u32,
    /// The round cap.
    pub(crate) cap: u32,
    /// The report, relative to the project root.
    pub(crate) report: String,
    /// The report's absolute path.
    pub(crate) report_path: PathBuf,
    /// The round's bounded blocking titles.
    pub(crate) findings: Vec<String>,
}

/// The review's part of the D-45 evidence (D-22): what the finish check and
/// the table read. Nothing here reads a gate kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReviewFact {
    /// No `[review] command`, and the run requires no review (D-02).
    NotConfigured,
    /// A round is owed: none has run on this HEAD, or a fix pass ran since.
    Due,
    /// A reviewer file changed and is not acknowledged (D-25). `changes` holds
    /// every changed file as a sorted `<worktree-relative path> <blob or
    /// "deleted">` entry, the shape of [`State::review_command_ack`]
    /// ([`reviewer_change`]).
    ReviewerChanged {
        /// The changed reviewer files.
        changes: Vec<String>,
    },
    /// The last valid round on this HEAD does not block.
    Clean(ReviewSummary),
    /// The last valid round on this HEAD blocks, below the cap.
    BlockingUnderCap(ReviewSummary),
    /// The last valid round on this HEAD blocks, at the cap.
    BlockingAtCap(ReviewSummary),
    /// The round just run, or the review's config or HEAD, failed.
    Failed {
        /// The round that failed.
        round: u32,
        /// The round cap.
        cap: u32,
        /// Why.
        failure: ReviewFailure,
    },
}

/// The number of the next review round: the valid rounds recorded, plus one.
pub(crate) fn next_round(state: &State) -> u32 {
    u32::try_from(state.review_reports.len())
        .unwrap_or(u32::MAX)
        .saturating_add(1)
}

/// The run's round cap: its `--review-rounds` override, else the config's
/// `rounds`, else [`DEFAULT_ROUNDS`].
pub(crate) fn round_cap(state: &State, config: Option<&ReviewConfig>) -> u32 {
    state
        .review_round_cap
        .unwrap_or_else(|| config.map_or(DEFAULT_ROUNDS, |config| config.rounds))
}

/// The review fact, from the config read, the run's state, the evidence root's
/// HEAD read and the changed reviewer files (D-22, D-29). Pure. The rows, in
/// order: no command and no requirement is `NotConfigured`; no command with
/// the requirement, or an invalid config, is `Failed{Config}`; an
/// unacknowledged reviewer change gates; a failed HEAD read is `Failed{Git}`;
/// a round is `Due` until a valid one ran on this HEAD with no fix pass since;
/// then the last round's result, against the cap. `changed` is the
/// [`reviewer_change`] read: a failed read is `Failed{Git}`, and any entry
/// [`State::review_command_ack`] does not hold is `ReviewerChanged` (D-25).
pub(crate) fn fact_from(
    config: Result<Option<&ReviewConfig>, &str>,
    state: &State,
    project_root: &Path,
    head: Result<&str, &str>,
    changed: Result<&[String], &str>,
) -> ReviewFact {
    let round = next_round(state);
    let config = match config {
        Ok(Some(config)) => config,
        Ok(None) if !state.review_required => return ReviewFact::NotConfigured,
        Ok(None) => {
            return ReviewFact::Failed {
                round,
                cap: round_cap(state, None),
                failure: ReviewFailure::Config(REQUIRED_REVIEW_HAS_NO_COMMAND.to_string()),
            };
        }
        Err(error) => {
            return ReviewFact::Failed {
                round,
                cap: round_cap(state, None),
                failure: ReviewFailure::Config(error.to_string()),
            };
        }
    };
    let cap = round_cap(state, Some(config));
    let changed = match changed {
        Ok(changed) => changed,
        Err(error) => {
            return ReviewFact::Failed {
                round,
                cap,
                failure: ReviewFailure::Git(error.to_string()),
            };
        }
    };
    if changed
        .iter()
        .any(|change| !state.review_command_ack.contains(change))
    {
        return ReviewFact::ReviewerChanged {
            changes: changed.to_vec(),
        };
    }
    let head = match head {
        Ok(head) => head,
        Err(error) => {
            return ReviewFact::Failed {
                round,
                cap,
                failure: ReviewFailure::Git(error.to_string()),
            };
        }
    };
    let blocking = match state.review_blocking {
        Some(blocking)
            if state.review_head.as_deref() == Some(head) && !state.review_fix_pending =>
        {
            blocking
        }
        _ => return ReviewFact::Due,
    };
    let report = state.review_reports.last().cloned().unwrap_or_default();
    let summary = ReviewSummary {
        round: round.saturating_sub(1),
        cap,
        report_path: project_root.join(&report),
        report,
        findings: state.review_findings.clone(),
    };
    if !blocking {
        ReviewFact::Clean(summary)
    } else if summary.round >= cap {
        ReviewFact::BlockingAtCap(summary)
    } else {
        ReviewFact::BlockingUnderCap(summary)
    }
}

/// [`fact_from`] over this checkout's `devflow.toml`, with the D-25
/// [`reviewer_change`] read when a review is configured and HEAD was read.
pub(crate) fn review_fact(
    project_root: &Path,
    state: &State,
    head: Result<&str, &str>,
) -> ReviewFact {
    let config = review_config(project_root);
    let changed = match (&config, head) {
        (Ok(Some(config)), Ok(head)) => reviewer_change(project_root, state, config, head),
        _ => Ok(Vec::new()),
    };
    fact_from(
        config.as_ref().map(Option::as_ref).map_err(String::as_str),
        state,
        project_root,
        head,
        changed.as_deref().map_err(String::as_str),
    )
}

/// The base the review is measured from: [`State::review_base`] once round 1
/// recorded it, else `git merge-base <start> HEAD` in `worktree` ([auto]
/// research A6: the review covers the phase's own commits), where the start is
/// what [`measure_start`] chooses for the run's base branch, else the project's
/// configured one.
///
/// [`measure_start`] is asked first in every round. Its refusal, a deleted base
/// and a rebased phase branch, is the error even over a recorded base, which the
/// same rebase made stale (D-13.4). In every other case the recorded one is the
/// answer. A fork commit used in the base's place is said on stderr, once per
/// call.
pub(crate) fn review_base_for(
    project_root: &Path,
    state: &State,
    worktree: &Path,
) -> Result<String, String> {
    let branch = match &state.base_branch {
        Some(branch) => branch.clone(),
        None => match devflow_core::config::base_branch(project_root) {
            Ok(base) => base.value,
            Err(error) => return state.review_base.clone().ok_or(error),
        },
    };
    let start = measure_start(
        worktree,
        &branch,
        state.base_fork_commit.as_deref(),
        &recorded_branch(state.phase),
    );
    match (start, &state.review_base) {
        (MeasureStart::Refused { message }, _) => Err(message),
        (_, Some(recorded)) => Ok(recorded.clone()),
        (MeasureStart::Unmeasured { reason }, None) => Err(reason),
        (MeasureStart::At { revision, notice }, None) => {
            if let Some(notice) = notice {
                eprintln!("note: {notice}");
            }
            // The revision is a commit id, which does not tell the operator
            // which branch the review was to be measured from.
            git_line(worktree, &["merge-base", revision.as_str(), "HEAD"]).map_err(|error| {
                format!("no merge base with the base branch `{branch}` was read: {error}")
            })
        }
    }
}

/// The reviewer files the phase diff changed (D-25, review item 3): for every
/// argv entry of `config.command` that names a file inside the worktree
/// ([`worktree_relative`], decided lexically before any filesystem call),
/// `git diff --quiet <review base> <head> -- <path>`; a changed path is
/// `<path> <blob at head>`, or `<path> deleted` when `head` has none. Git
/// records a symlink as its own blob, so a reviewer replaced by a symlink is
/// a change. Sorted and deduplicated, so the ack in State is a set; empty when
/// no reviewer file changed. `devflow.toml` is per-checkout and untracked, and
/// never in the argv, so it is never checked. A git read that fails is an
/// `Err` naming the command.
pub(crate) fn reviewer_change(
    project_root: &Path,
    state: &State,
    config: &ReviewConfig,
    head: &str,
) -> Result<Vec<String>, String> {
    let worktree = evidence_root(project_root, state);
    let paths: BTreeSet<String> = config
        .command
        .iter()
        .filter_map(|entry| worktree_relative(&worktree, entry))
        .collect();
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let base = review_base_for(project_root, state, &worktree)?;
    let mut changes = BTreeSet::new();
    for path in &paths {
        if path_changed(&worktree, &base, head, path)? {
            let blob = blob_at(&worktree, head, path)?;
            changes.insert(format!("{path} {}", blob.as_deref().unwrap_or("deleted")));
        }
    }
    Ok(changes.into_iter().collect())
}

/// `entry`'s path relative to `worktree`, decided lexically: a relative entry
/// containing `/` is taken relative to the worktree; an absolute one only when
/// it starts with the worktree as given or canonicalized, which is stripped; a
/// bare name resolves through `PATH` and is `None`. `.` is dropped and `..`
/// pops; a path that would leave the worktree, or names the worktree itself,
/// is `None`. The entry is never canonicalized: that would skip a reviewer
/// replaced by a symlink pointing out and fail on a deleted one.
fn worktree_relative(worktree: &Path, entry: &str) -> Option<String> {
    let path = Path::new(entry);
    let relative = if path.is_absolute() {
        match path.strip_prefix(worktree) {
            Ok(rest) => rest.to_path_buf(),
            Err(_) => {
                let canonical = std::fs::canonicalize(worktree).ok()?;
                path.strip_prefix(&canonical).ok()?.to_path_buf()
            }
        }
    } else if entry.contains('/') {
        path.to_path_buf()
    } else {
        return None;
    };
    let mut parts: Vec<&OsStr> = Vec::new();
    for component in relative.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::Normal(part) => parts.push(part),
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    let parts: Option<Vec<&str>> = parts.into_iter().map(OsStr::to_str).collect();
    Some(parts?.join("/"))
}

/// One git command in `dir` for the reviewer read, pathspecs literal.
fn reviewer_git(dir: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    devflow_core::git::hermetic_command("git", dir)
        .arg("--literal-pathspecs")
        .args(args)
        .output()
        .map_err(|error| format!("git {} could not run: {error}", args.join(" ")))
}

/// Whether `path` differs between `base` and `head`: `git diff --quiet` exits
/// 1 when it does and 0 when it does not; anything else is an `Err`.
fn path_changed(worktree: &Path, base: &str, head: &str, path: &str) -> Result<bool, String> {
    let args = [
        "diff",
        "--quiet",
        "--no-ext-diff",
        "--no-textconv",
        base,
        head,
        "--",
        path,
    ];
    let output = reviewer_git(worktree, &args)?;
    match output.status.code() {
        Some(0) => Ok(false),
        Some(1) => Ok(true),
        _ => Err(format!(
            "git {} exited {}: {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

/// The blob `head` holds at `path`, or `None` when it holds none (deleted).
fn blob_at(worktree: &Path, head: &str, path: &str) -> Result<Option<String>, String> {
    let object = format!("{head}:{path}");
    let args = ["rev-parse", "--verify", "--quiet", object.as_str()];
    let output = reviewer_git(worktree, &args)?;
    let blob = String::from_utf8_lossy(&output.stdout).trim().to_string();
    match output.status.code() {
        Some(0) if !blob.is_empty() => Ok(Some(blob)),
        Some(1) if blob.is_empty() => Ok(None),
        _ => Err(format!(
            "git {} exited {}: {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

/// One review command run.
#[derive(Debug, Clone)]
pub(crate) struct CommandSpec {
    /// The program, argv[0].
    pub(crate) program: String,
    /// The rest of argv.
    pub(crate) args: Vec<String>,
    /// The working directory: the evidence root.
    pub(crate) cwd: PathBuf,
    /// The round contract's variables.
    pub(crate) env: Vec<(&'static str, OsString)>,
    /// Where stdout and stderr go.
    pub(crate) log: PathBuf,
    /// The bound.
    pub(crate) timeout: Duration,
}

/// How a review command run ended.
#[derive(Debug)]
pub(crate) enum RunEnd {
    /// The command exited.
    Exited(ExitStatus),
    /// The bound ran out; the group was killed.
    TimedOut,
    /// The cancel answered `true`; the group was killed.
    Cancelled,
    /// The command could not be started.
    SpawnFailed(String),
    /// Waiting for it failed; the group was killed.
    WaitFailed(String),
}

/// Run `spec` bounded and cancellable (D-05, D-11): exec'd through
/// [`devflow_core::git::hermetic_command`] with no shell, in its own process
/// group, stdin `/dev/null`, stdout and stderr in `spec.log`. Polled every
/// 100 ms; a cancel or the bound kills the whole group and reaps the leader.
/// When the leader exits on its own, whatever it left running in its group is
/// killed before the leader is reaped, so no review process outlives its
/// round; a cancel that reads true after that reap still ends `Cancelled`.
/// The shape copies the gate notify hook's runner (`gates.rs` `await_hook`,
/// `kill_hook_group`) and the leader probe of `agents/probe.rs`.
pub(crate) fn run_command(spec: &CommandSpec, cancel: &dyn Fn() -> bool) -> RunEnd {
    use std::os::unix::process::CommandExt;
    let log = match std::fs::File::create(&spec.log) {
        Ok(log) => log,
        Err(error) => {
            return RunEnd::SpawnFailed(format!(
                "the round's command.log could not be created: {error}"
            ));
        }
    };
    let log_err = match log.try_clone() {
        Ok(log_err) => log_err,
        Err(error) => {
            return RunEnd::SpawnFailed(format!(
                "the round's command.log could not be shared: {error}"
            ));
        }
    };
    let mut command = devflow_core::git::hermetic_command(&spec.program, &spec.cwd);
    command
        .args(&spec.args)
        .envs(spec.env.iter().map(|(name, value)| (name, value)))
        .stdin(std::process::Stdio::null())
        .stdout(log)
        .stderr(log_err)
        .process_group(0);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return RunEnd::SpawnFailed(error.to_string()),
    };
    let started = Instant::now();
    loop {
        // The probe never reaps: a `try_wait` here would free the leader's pid,
        // and with it the group id, before the sweep below could use it.
        match leader_exited_unreaped(child.id()) {
            Ok(true) => {
                // The leader exited and is a zombie. A zombie still holds its pid
                // and its process-group id, so the group cannot have been reused
                // and this kill reaches only what the command left running (the
                // same rule as `gates.rs` and `agents/probe.rs`). Then reap it.
                signal_group(&child);
                let status = match child.wait() {
                    Ok(status) => status,
                    Err(error) => return RunEnd::WaitFailed(error.to_string()),
                };
                // Review item 9: `devflow stop` signals the runner and the
                // command's group at the same moment (systemd's control-group
                // kill), and the command can die first. Read the stop once
                // more after the reap, so a stopped run ends Cancelled, never
                // as an exit that would open a failure gate.
                if cancel() {
                    return RunEnd::Cancelled;
                }
                return RunEnd::Exited(status);
            }
            Ok(false) => {}
            Err(error) => {
                kill_group(&mut child);
                return RunEnd::WaitFailed(error.to_string());
            }
        }
        if cancel() {
            kill_group(&mut child);
            return RunEnd::Cancelled;
        }
        let waited = started.elapsed();
        if waited >= spec.timeout {
            kill_group(&mut child);
            return RunEnd::TimedOut;
        }
        std::thread::sleep(REVIEW_POLL.min(spec.timeout - waited));
    }
}

/// Whether the leader `pid` has exited and is not reaped yet. `waitid` with
/// `WNOWAIT` reads the exit without reaping, so the zombie keeps its pid and
/// its process-group id (the probe `agents/probe.rs` uses).
fn leader_exited_unreaped(pid: u32) -> std::io::Result<bool> {
    // SAFETY: `siginfo_t` is plain data, so all-zero is a valid value, and
    // `waitid` only writes into it. With `WNOHANG` and no exited child it
    // leaves `si_pid` at the zero set here.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a valid, writable `siginfo_t` for the whole call.
    let rc = unsafe {
        libc::waitid(
            libc::P_PID,
            pid,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if rc == -1 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `waitid` returned 0, so `info` is either still zeroed or filled
    // for a `SIGCHLD` child-state change, whose union member `si_pid` reads.
    Ok(unsafe { info.si_pid() } != 0)
}

/// Send SIGKILL to a review command's whole process group, leaving the leader
/// unreaped. A group with no member left (`ESRCH`) is fine.
fn signal_group(child: &std::process::Child) {
    if let Ok(pgid) = libc::pid_t::try_from(child.id()) {
        // SAFETY: killpg has no memory preconditions. The group is the review
        // command's own (`process_group(0)` made it the leader), and the leader
        // is not reaped yet, so the id cannot name another group.
        unsafe { libc::killpg(pgid, libc::SIGKILL) };
    }
}

/// Kill a review command's whole process group and reap its leader.
fn kill_group(child: &mut std::process::Child) {
    signal_group(child);
    let _ = child.wait();
}

/// The program to spawn for the review command's `argv0` (D-01): a relative
/// path containing `/` is joined onto `worktree`; an absolute path, or a bare
/// name resolved through `PATH`, is kept as it is. [auto] Where a relative
/// program resolves when the child's working directory differs from DevFlow's
/// is platform-specific in `std::process::Command`, so DevFlow joins it
/// itself and it always names a file in the worktree. Nothing is interpreted:
/// no shell, no expansion.
fn resolve_program(argv0: &str, worktree: &Path) -> PathBuf {
    let path = Path::new(argv0);
    if path.is_relative() && argv0.contains('/') {
        worktree.join(path)
    } else {
        path.to_path_buf()
    }
}

/// How a review round ended.
#[derive(Debug)]
pub(crate) enum RoundEnd {
    /// A valid result, recorded in one state commit.
    Valid(
        #[allow(
            dead_code,
            reason = "the caller routes on the recorded state; the result is kept for later readers"
        )]
        ReviewResult,
    ),
    /// No valid result; nothing recorded, no round counted (D-13).
    Failed(ReviewFailure),
    /// A stop ended the round; no result read, no round counted (D-11).
    Stopped,
}

/// One git read in `dir`, its trimmed first line, or git's error.
fn git_line(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = devflow_core::git::hermetic_command("git", dir)
        .args(args)
        .output()
        .map_err(|error| format!("git {} could not run: {error}", args.join(" ")))?;
    if !output.status.success() {
        return Err(format!(
            "git {} exited {}: {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let line = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if line.is_empty() {
        return Err(format!("git {} printed nothing", args.join(" ")));
    }
    Ok(line)
}

/// Run one review round of `state`'s run (D-01, D-05, D-10, D-11, D-21).
///
/// 1. Reads the config (a required review with none, or an invalid one, fails
///    the round with nothing spawned), the HEAD of the evidence root and the
///    base, and prepares a fresh round directory, so an unfinished attempt is
///    rerun from the start and no earlier `result.json` survives the spawn.
/// 2. Commits `review_running`, `review_required` (D-30) and, at round 1,
///    `review_base`, before the spawn, and emits `review_started`.
/// 3. Runs the command with the round contract in its environment; a
///    relative command path is joined onto the worktree ([`resolve_program`]).
/// 4. A stop returns [`RoundEnd::Stopped`] with no commit, so `review_running`
///    stays set and the round count is unchanged.
/// 5. A valid result is recorded in one commit, the only place the round
///    count rises.
/// 6. A failure records nothing, so `review_running` stays set and a resume
///    reruns the round.
///
/// Events carry no absolute path and no failure detail (Pitfall 11).
pub(crate) fn run_round(
    project_root: &Path,
    state: &mut State,
    cancel: &dyn Fn() -> bool,
) -> Result<RoundEnd, CliError> {
    let round = next_round(state);
    let config = match review_config(project_root) {
        Ok(Some(config)) => config,
        Ok(None) => {
            let cap = round_cap(state, None);
            let failure = ReviewFailure::Config(REQUIRED_REVIEW_HAS_NO_COMMAND.to_string());
            return Ok(round_failed(project_root, state, (round, cap), failure));
        }
        Err(error) => {
            let cap = round_cap(state, None);
            return Ok(round_failed(
                project_root,
                state,
                (round, cap),
                ReviewFailure::Config(error),
            ));
        }
    };
    let cap = round_cap(state, Some(&config));
    let Some((program, args)) = config.command.split_first() else {
        let failure = ReviewFailure::Config("devflow.toml: review.command is empty".to_string());
        return Ok(round_failed(project_root, state, (round, cap), failure));
    };
    let worktree = evidence_root(project_root, state);
    let resolved = resolve_program(program, &worktree);
    let Some(program) = resolved.to_str().map(str::to_string) else {
        let failure = ReviewFailure::Spawn(format!(
            "the review command {} is not a UTF-8 path",
            resolved.display()
        ));
        return Ok(round_failed(project_root, state, (round, cap), failure));
    };
    let head = match git_line(&worktree, &["rev-parse", "HEAD"]) {
        Ok(head) => head,
        Err(error) => {
            return Ok(round_failed(
                project_root,
                state,
                (round, cap),
                ReviewFailure::Git(error),
            ));
        }
    };
    let base = match review_base_for(project_root, state, &worktree) {
        Ok(base) => base,
        Err(error) => {
            let failure = ReviewFailure::Git(error);
            return Ok(round_failed(project_root, state, (round, cap), failure));
        }
    };
    let from = state.review_head.clone().unwrap_or_else(|| base.clone());
    let phase_dir = project_root
        .join(".devflow/reviews")
        .join(format!("phase-{}", state.phase.padded()));
    let round_dir = phase_dir.join(format!("round-{round}"));
    // D-11: an unfinished attempt reruns from the start. At round 1 no valid
    // round exists yet, so the whole phase directory is an aborted earlier
    // run's and goes too ([auto] hygiene only: close-out copies just the rounds
    // the state lists).
    let stale = if round == 1 { &phase_dir } else { &round_dir };
    let prepared = match std::fs::remove_dir_all(stale) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
    .and_then(|()| devflow_core::workflow::ensure_devflow_dir(&round_dir));
    if let Err(error) = prepared {
        let failure = ReviewFailure::Spawn(format!(
            "the round directory {} could not be prepared: {error}",
            round_dir.display()
        ));
        return Ok(round_failed(project_root, state, (round, cap), failure));
    }
    let reviewers = if state.review_reviewers.is_empty() {
        config.reviewers.clone()
    } else {
        state.review_reviewers.clone()
    };

    // Review item 7: committed before the spawn, so a stop, a crash or a reboot
    // from here on leaves the continuation a resume reads.
    commit(state, |s| {
        s.review_running = true;
        s.review_required = true;
        if s.review_base.is_none() {
            s.review_base = Some(base.clone());
        }
    })?;
    events::emit(
        project_root,
        state.phase,
        "review_started",
        serde_json::json!({
            "round": round,
            "cap": cap,
            "base": base,
            "from": from,
            "head": head,
            "reviewers": reviewers,
        }),
    );

    let result_path = round_dir.join("result.json");
    let mut env: Vec<(&'static str, OsString)> = vec![
        (REVIEW_RESULT_ENV, result_path.clone().into_os_string()),
        (REVIEW_DIR_ENV, round_dir.clone().into_os_string()),
        (REVIEW_BASE_ENV, base.clone().into()),
        (REVIEW_FROM_ENV, from.into()),
        (REVIEW_HEAD_ENV, head.clone().into()),
        (REVIEW_ROUND_ENV, round.to_string().into()),
        (REVIEW_CAP_ENV, cap.to_string().into()),
        (REVIEW_MIN_LANES_ENV, config.min_lanes.to_string().into()),
        (REVIEW_PHASE_ENV, state.phase.to_string().into()),
        (REVIEWERS_ENV, reviewers.join(",").into()),
    ];
    if round > 1
        && let Some(previous) = state.review_reports.last()
    {
        env.push((
            REVIEW_PREVIOUS_REPORT_ENV,
            project_root.join(previous).into_os_string(),
        ));
    }
    let spec = CommandSpec {
        program,
        args: args.to_vec(),
        cwd: worktree,
        env,
        log: round_dir.join("command.log"),
        timeout: Duration::from_secs(config.timeout_secs),
    };
    let failure = match run_command(&spec, cancel) {
        RunEnd::Cancelled => {
            events::emit(
                project_root,
                state.phase,
                "review_finished",
                serde_json::json!({ "round": round, "cap": cap, "outcome": "stopped" }),
            );
            return Ok(RoundEnd::Stopped);
        }
        RunEnd::TimedOut => ReviewFailure::Timeout,
        RunEnd::SpawnFailed(error) => ReviewFailure::Spawn(error),
        RunEnd::WaitFailed(error) => ReviewFailure::Wait(error),
        RunEnd::Exited(status) if !status.success() => ReviewFailure::Exit(status.code()),
        RunEnd::Exited(_) => match parse_result(&result_path, &round_dir, config.min_lanes) {
            Ok(result) => {
                return record_valid(project_root, state, (round, cap), &head, result);
            }
            Err(failure) => failure,
        },
    };
    Ok(round_failed(project_root, state, (round, cap), failure))
}

/// Record a valid round in one state commit and emit `review_finished`.
fn record_valid(
    project_root: &Path,
    state: &mut State,
    (round, cap): (u32, u32),
    head: &str,
    result: ReviewResult,
) -> Result<RoundEnd, CliError> {
    let report = project_relative_report(state.phase, round, &result);
    commit(state, |s| {
        s.review_reports.push(report.clone());
        s.review_head = Some(head.to_string());
        s.review_blocking = Some(result.blocking);
        s.review_findings = result.blocking_findings.clone();
        s.review_fix_pending = false;
        s.review_running = false;
    })?;
    let lanes: Vec<Value> = result
        .lanes
        .iter()
        .map(|lane| {
            let mut entry = serde_json::json!({
                "name": truncate_reason(&lane.name),
                "outcome": lane.outcome.as_str(),
            });
            if let Some(citations) = lane.citations {
                entry["citations"] = citations.into();
            }
            if let Some(reason) = &lane.reason {
                entry["reason"] = truncate_reason(reason).into();
            }
            entry
        })
        .collect();
    events::emit(
        project_root,
        state.phase,
        "review_finished",
        serde_json::json!({
            "round": round,
            "cap": cap,
            "outcome": if result.blocking { "blocking" } else { "clean" },
            "lanes": lanes,
            "report": report,
            "blocking_findings": result.blocking_findings,
        }),
    );
    Ok(RoundEnd::Valid(result))
}

/// A failed round: `review_finished` with the failure's label, the detail on
/// stderr for the operator, and no state change, so no round is counted and
/// `review_running` stays set (D-11, D-13).
fn round_failed(
    project_root: &Path,
    state: &State,
    (round, cap): (u32, u32),
    failure: ReviewFailure,
) -> RoundEnd {
    events::emit(
        project_root,
        state.phase,
        "review_finished",
        serde_json::json!({
            "round": round,
            "cap": cap,
            "outcome": "failed",
            "failure": failure.label(),
        }),
    );
    eprintln!(
        "phase {}: external review round {round} of {cap} failed: {}",
        state.phase,
        failure.detail()
    );
    RoundEnd::Failed(failure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::mode::Mode;
    use devflow_core::phase_id::PhaseId;
    use devflow_core::state::{AgentKind, State};
    use std::collections::BTreeMap;
    use std::path::Path;

    fn state_at(root: &Path) -> State {
        State::new(
            PhaseId::new(7),
            AgentKind::Claude,
            Mode::Auto,
            root.to_path_buf(),
        )
    }

    fn configured() -> ReviewConfig {
        ReviewConfig {
            command: vec!["x".to_string()],
            reviewers: Vec::new(),
            min_lanes: DEFAULT_MIN_LANES,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            rounds: DEFAULT_ROUNDS,
        }
    }

    /// A state whose last valid round reviewed `head` with `blocking`, after
    /// `reports` recorded rounds.
    fn reviewed(root: &Path, head: &str, blocking: bool, reports: usize) -> State {
        let mut state = state_at(root);
        state.review_head = Some(head.to_string());
        state.review_blocking = Some(blocking);
        state.review_reports = (1..=reports)
            .map(|round| format!(".devflow/reviews/phase-07/round-{round}/report.md"))
            .collect();
        state
    }

    fn fact(state: &State, root: &Path, head: &str) -> ReviewFact {
        let config = configured();
        fact_from(Ok(Some(&config)), state, root, Ok(head), Ok(&[]))
    }

    #[test]
    fn parse_result_accepts_the_d04_shape() {
        let dir = tempfile::tempdir().unwrap();
        let round_dir = dir.path().join("round-1");
        std::fs::create_dir_all(&round_dir).unwrap();
        std::fs::write(round_dir.join("report.md"), "# review\n").unwrap();
        let result_path = round_dir.join("result.json");
        let lanes = r#"[
            {"name": "codex", "outcome": "findings", "citations": 4},
            {"name": "antigravity", "outcome": "clean"},
            {"name": "pi", "outcome": "dropped", "reason": "timed out"}
        ]"#;
        std::fs::write(
            &result_path,
            format!(r#"{{"blocking": true, "lanes": {lanes}, "report": "report.md"}}"#),
        )
        .unwrap();
        let result = parse_result(&result_path, &round_dir, 2).expect("the D-04 shape parses");
        assert!(result.blocking);
        assert_eq!(result.report, round_dir.join("report.md"));
        assert_eq!(result.lanes.len(), 3);
        assert_eq!(result.lanes[0].name, "codex");
        assert_eq!(result.lanes[0].outcome, LaneOutcome::Findings);
        assert_eq!(result.lanes[0].citations, Some(4));
        assert_eq!(result.lanes[0].reason, None);
        assert_eq!(result.lanes[1].outcome, LaneOutcome::Clean);
        assert_eq!(result.lanes[2].outcome, LaneOutcome::Dropped);
        assert_eq!(result.lanes[2].reason.as_deref(), Some("timed out"));
        assert!(
            result.blocking_findings.is_empty(),
            "no array, no titles: {result:?}"
        );

        std::fs::write(
            &result_path,
            format!(
                r#"{{"blocking": true, "lanes": {lanes}, "report": "report.md",
                    "blocking_findings": ["the cap is off by one", "a stop leaks the group"]}}"#
            ),
        )
        .unwrap();
        let result = parse_result(&result_path, &round_dir, 2).expect("the titles parse");
        assert_eq!(
            result.blocking_findings,
            vec![
                "the cap is off by one".to_string(),
                "a stop leaks the group".to_string()
            ]
        );
    }

    #[test]
    fn no_command_key_means_not_configured() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let state = state_at(root);
        let not_configured = |shape: &str| {
            let config = review_config(root);
            assert!(matches!(config, Ok(None)), "{shape}: {config:?}");
            assert_eq!(
                fact_from(Ok(None), &state, root, Ok("head"), Ok(&[])),
                ReviewFact::NotConfigured,
                "{shape}"
            );
        };
        not_configured("no devflow.toml");
        std::fs::write(root.join("devflow.toml"), "rotate_at_utilization = 0.5\n").unwrap();
        not_configured("no [review] table");
        std::fs::write(
            root.join("devflow.toml"),
            "[review]\nreviewers = [\"codex\"]\n",
        )
        .unwrap();
        not_configured("a [review] table without command");

        std::fs::write(root.join("devflow.toml"), "[review]\ncommand = [\"x\"]\n").unwrap();
        let config = review_config(root)
            .expect("the table parses")
            .expect("a command key configures the review");
        assert_eq!(config.command, vec!["x".to_string()]);
        assert_eq!(config.min_lanes, 2);
        assert_eq!(config.timeout_secs, 2700);
        assert_eq!(config.rounds, 3);
        assert!(config.reviewers.is_empty());
    }

    #[test]
    fn a_required_review_with_no_command_is_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut required = state_at(root);
        required.review_required = true;
        let optional = state_at(root);
        let shapes: [(&str, Option<&str>); 3] = [
            ("no devflow.toml", None),
            ("no [review] table", Some("rotate_at_utilization = 0.5\n")),
            (
                "a [review] table without command",
                Some("[review]\nreviewers = [\"codex\"]\n"),
            ),
        ];
        for (shape, contents) in shapes {
            match contents {
                Some(contents) => std::fs::write(root.join("devflow.toml"), contents).unwrap(),
                None => {
                    let _ = std::fs::remove_file(root.join("devflow.toml"));
                }
            }
            let config = review_config(root);
            assert!(matches!(config, Ok(None)), "{shape}: {config:?}");
            match fact_from(Ok(None), &required, root, Ok("head"), Ok(&[])) {
                ReviewFact::Failed {
                    failure: ReviewFailure::Config(detail),
                    ..
                } => assert!(
                    detail.contains("[review] command") && detail.contains("requires a review"),
                    "{shape}: the detail names the key and the requirement: {detail}"
                ),
                other => panic!("{shape}: a required review with no command fails: {other:?}"),
            }
            // Control: the same shape without the flag is no review at all.
            assert_eq!(
                fact_from(Ok(None), &optional, root, Ok("head"), Ok(&[])),
                ReviewFact::NotConfigured,
                "control, {shape}"
            );
        }

        std::fs::write(root.join("devflow.toml"), "[review\ncommand = 1\n").unwrap();
        let error = review_config(root).expect_err("an unparsable file is refused");
        assert!(error.starts_with("devflow.toml:"), "{error}");
        for state in [&required, &optional] {
            assert!(
                matches!(
                    fact_from(Err(&error), state, root, Ok("head"), Ok(&[])),
                    ReviewFact::Failed {
                        failure: ReviewFailure::Config(_),
                        ..
                    }
                ),
                "an invalid config fails whether or not a review is required"
            );
        }
    }

    #[test]
    fn a_fix_pass_makes_the_review_due_on_the_same_head() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = reviewed(root, "head-a", true, 1);
        assert!(
            matches!(
                fact(&state, root, "head-a"),
                ReviewFact::BlockingUnderCap(_)
            ),
            "{:?}",
            fact(&state, root, "head-a")
        );
        state.review_fix_pending = true;
        assert_eq!(fact(&state, root, "head-a"), ReviewFact::Due);
        state.review_fix_pending = false;
        assert_eq!(fact(&state, root, "head-b"), ReviewFact::Due);
    }

    #[test]
    fn blocking_one_round_below_and_at_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let below = reviewed(root, "h", true, 2);
        match fact(&below, root, "h") {
            ReviewFact::BlockingUnderCap(summary) => {
                assert_eq!((summary.round, summary.cap), (2, 3));
                assert_eq!(
                    summary.report_path,
                    root.join(".devflow/reviews/phase-07/round-2/report.md")
                );
            }
            other => panic!("2 rounds of 3 is under the cap: {other:?}"),
        }
        let at = reviewed(root, "h", true, 3);
        assert!(
            matches!(fact(&at, root, "h"), ReviewFact::BlockingAtCap(_)),
            "3 rounds of 3 is at the cap"
        );
        let mut one = reviewed(root, "h", true, 1);
        one.review_round_cap = Some(1);
        assert!(
            matches!(fact(&one, root, "h"), ReviewFact::BlockingAtCap(_)),
            "a cap of 1 makes the first blocking round the last"
        );
        for reports in [1, 3, 5] {
            assert!(
                matches!(
                    fact(&reviewed(root, "h", false, reports), root, "h"),
                    ReviewFact::Clean(_)
                ),
                "a clean result is clean after {reports} rounds"
            );
        }
    }

    /// A round directory under `dir` holding `report.md`.
    fn round_with_report(dir: &Path) -> PathBuf {
        let round_dir = dir.join("round-1");
        std::fs::create_dir_all(&round_dir).unwrap();
        std::fs::write(round_dir.join("report.md"), "# review\n").unwrap();
        round_dir
    }

    /// Parse `json`, written as the round's `result.json`.
    fn parse_json(
        round_dir: &Path,
        json: &str,
        min_lanes: u32,
    ) -> Result<ReviewResult, ReviewFailure> {
        let path = round_dir.join("result.json");
        std::fs::write(&path, json).unwrap();
        parse_result(&path, round_dir, min_lanes)
    }

    /// Two lanes that both returned a clean review.
    const TWO_CLEAN: &str =
        r#"[{"name": "codex", "outcome": "clean"}, {"name": "agy", "outcome": "clean"}]"#;

    /// A non-blocking result over `lanes` whose report is `report.md`.
    fn with_lanes(lanes: &str) -> String {
        format!(r#"{{"blocking": false, "lanes": {lanes}, "report": "report.md"}}"#)
    }

    /// A JSON lane array of `(name, outcome)` pairs.
    fn lanes_of(lanes: &[(&str, &str)]) -> String {
        let entries: Vec<String> = lanes
            .iter()
            .map(|(name, outcome)| format!(r#"{{"name": "{name}", "outcome": "{outcome}"}}"#))
            .collect();
        format!("[{}]", entries.join(", "))
    }

    #[test]
    fn parse_result_refuses_missing_or_mistyped_fields() {
        let dir = tempfile::tempdir().unwrap();
        let round_dir = round_with_report(dir.path());
        assert_eq!(
            parse_result(&round_dir.join("absent.json"), &round_dir, 2),
            Err(ReviewFailure::NoResult),
            "no result file"
        );
        // Control: the well-formed result parses.
        assert!(
            parse_json(&round_dir, &with_lanes(TWO_CLEAN), 2).is_ok(),
            "control: a well-formed result"
        );
        let bad = |label: &str, json: &str| match parse_json(&round_dir, json, 2) {
            Err(ReviewFailure::BadResult(_)) => {}
            other => panic!("{label} is a BadResult: {other:?}"),
        };
        bad("text that is not JSON", "{");
        bad(
            "no blocking",
            &format!(r#"{{"lanes": {TWO_CLEAN}, "report": "report.md"}}"#),
        );
        bad("no lanes", r#"{"blocking": false, "report": "report.md"}"#);
        bad(
            "no report",
            &format!(r#"{{"blocking": false, "lanes": {TWO_CLEAN}}}"#),
        );
        bad(
            "blocking as a string",
            &format!(r#"{{"blocking": "yes", "lanes": {TWO_CLEAN}, "report": "report.md"}}"#),
        );
        bad(
            "lanes as an object",
            r#"{"blocking": false, "lanes": {}, "report": "report.md"}"#,
        );
        bad(
            "an unknown outcome",
            &with_lanes(&lanes_of(&[("codex", "maybe"), ("agy", "clean")])),
        );
        let too_long = "a".repeat(65);
        for name in ["", "co dex", "co/dex", "co\"dex", too_long.as_str()] {
            let json = serde_json::json!({
                "blocking": false,
                "lanes": [
                    {"name": name, "outcome": "clean"},
                    {"name": "agy", "outcome": "clean"},
                ],
                "report": "report.md",
            });
            bad(&format!("the lane name {name:?}"), &json.to_string());
        }
        // Control: the longest plain name passes.
        let longest = "a".repeat(64);
        assert!(
            parse_json(
                &round_dir,
                &with_lanes(&lanes_of(&[
                    (longest.as_str(), "clean"),
                    ("a_b-9", "clean")
                ])),
                2
            )
            .is_ok(),
            "control: a 64-character name and the full alphabet pass"
        );
        assert_eq!(
            parse_json(
                &round_dir,
                &format!(r#"{{"blocking": false, "lanes": {TWO_CLEAN}, "report": "absent.md"}}"#),
                2
            ),
            Err(ReviewFailure::NoReport),
            "a report naming no file"
        );
    }

    #[test]
    fn clean_needs_the_minimum_lanes_returned() {
        let dir = tempfile::tempdir().unwrap();
        let round_dir = round_with_report(dir.path());
        let parse = |lanes: &[(&str, &str)], min: u32| {
            parse_json(&round_dir, &with_lanes(&lanes_of(lanes)), min)
        };
        assert_eq!(
            parse(
                &[("codex", "clean"), ("agy", "dropped"), ("pi", "skipped")],
                2
            ),
            Err(ReviewFailure::TooFewLanes {
                returned: 1,
                min: 2
            }),
            "dropped and skipped lanes never count"
        );
        // 289-R2 boundary: one returned lane plus any number of lanes that
        // returned nothing stays one.
        for extra in 0..5 {
            let mut lanes = vec![("codex", "findings")];
            let names = ["a", "b", "c", "d", "e"];
            for name in names.iter().take(extra) {
                lanes.push((name, if extra % 2 == 0 { "dropped" } else { "skipped" }));
            }
            assert_eq!(
                parse(&lanes, 2),
                Err(ReviewFailure::TooFewLanes {
                    returned: 1,
                    min: 2
                }),
                "one returned lane with {extra} more that returned nothing"
            );
        }
        assert!(
            parse(&[("codex", "clean"), ("agy", "findings")], 2).is_ok(),
            "two returned lanes meet a minimum of two"
        );
        assert_eq!(
            parse(&[("codex", "clean"), ("codex", "clean")], 2),
            Err(ReviewFailure::TooFewLanes {
                returned: 1,
                min: 2
            }),
            "a repeated name counts once"
        );
        assert_eq!(
            parse(&[("codex", "clean"), ("agy", "findings")], 3),
            Err(ReviewFailure::TooFewLanes {
                returned: 2,
                min: 3
            }),
            "two returned lanes miss a minimum of three"
        );
        assert!(
            parse(
                &[("codex", "clean"), ("agy", "findings"), ("pi", "clean")],
                3
            )
            .is_ok(),
            "three returned lanes meet a minimum of three"
        );
    }

    #[test]
    fn too_few_lanes_is_a_failure_even_when_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let round_dir = round_with_report(dir.path());
        let blocking = |lanes: &[(&str, &str)]| {
            format!(
                r#"{{"blocking": true, "lanes": {}, "report": "report.md"}}"#,
                lanes_of(lanes)
            )
        };
        assert_eq!(
            parse_json(
                &round_dir,
                &blocking(&[("codex", "findings"), ("agy", "dropped")]),
                2
            ),
            Err(ReviewFailure::TooFewLanes {
                returned: 1,
                min: 2
            }),
            "a blocking result from one lane is no valid blocking result"
        );
        // Control: two returned lanes make the same blocking result valid.
        let valid = parse_json(
            &round_dir,
            &blocking(&[("codex", "findings"), ("agy", "clean")]),
            2,
        )
        .expect("control: two lanes returned");
        assert!(valid.blocking);
    }

    #[test]
    fn citations_are_recorded_verbatim_and_must_be_whole_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let round_dir = round_with_report(dir.path());
        let with_citations = |first: &str, second: &str| {
            format!(
                r#"{{"blocking": false, "lanes": [
                    {{"name": "codex", "outcome": "clean"{first}}},
                    {{"name": "agy", "outcome": "findings"{second}}}
                ], "report": "report.md"}}"#
            )
        };
        let result = parse_json(
            &round_dir,
            &with_citations(r#", "citations": 0"#, r#", "citations": 4"#),
            2,
        )
        .expect("whole numbers parse");
        assert_eq!(result.lanes[0].citations, Some(0), "0 stays 0");
        assert_eq!(result.lanes[1].citations, Some(4), "4 stays 4");
        let result = parse_json(&round_dir, &with_citations("", ""), 2).expect("absent parses");
        assert_eq!(result.lanes[0].citations, None);
        for bad in [
            r#", "citations": -1"#,
            r#", "citations": 2.5"#,
            r#", "citations": "4""#,
        ] {
            match parse_json(&round_dir, &with_citations(bad, ""), 2) {
                Err(ReviewFailure::BadResult(detail)) => {
                    assert!(detail.contains("citations"), "{bad}: {detail}");
                }
                other => panic!("{bad} is a BadResult: {other:?}"),
            }
        }
    }

    /// Root reads through mode bits: as root on Linux, hand `owned` to nobody
    /// and read as nobody on this thread until the guard drops, which hands
    /// `owned` back. `None`, and nothing changed, for anyone else and for a root
    /// that cannot switch its filesystem uid, cannot chown to nobody, or whose
    /// nobody cannot reach the last of `owned` (a private `TMPDIR` above it).
    /// Modelled on `agent_result`'s `FsuidNobody`; `setfsuid` is Linux-only.
    #[cfg(target_os = "linux")]
    struct ReadAsNobody {
        owned: Vec<PathBuf>,
    }

    #[cfg(target_os = "linux")]
    impl ReadAsNobody {
        fn engage(owned: &[&Path]) -> Option<Self> {
            const NOBODY: u32 = 65534;
            // SAFETY: geteuid has no preconditions and cannot fail.
            if unsafe { libc::geteuid() } != 0 {
                return None;
            }
            // setfsuid reports the previous fsuid, not failure: set it, read it
            // back with an invalid id (which changes nothing), and restore it.
            // SAFETY: setfsuid changes only this test thread's filesystem uid,
            // and it is restored to 0 before this block ends.
            let took = unsafe {
                libc::setfsuid(NOBODY);
                let now = libc::setfsuid(u32::MAX);
                libc::setfsuid(0);
                now == NOBODY as libc::c_int
            };
            if !took {
                return None;
            }
            // From here `Drop` undoes whatever was done, on an early return too.
            let mut guard = Self { owned: Vec::new() };
            for path in owned {
                std::os::unix::fs::chown(path, Some(NOBODY), Some(NOBODY)).ok()?;
                guard.owned.push(path.to_path_buf());
            }
            // SAFETY: as above; `Drop` restores it.
            unsafe { libc::setfsuid(NOBODY) };
            // Nobody must be able to reach the file, so that a refusal is the
            // mode bits' doing and not a directory above it.
            std::fs::metadata(owned.last()?).ok()?;
            Some(guard)
        }
    }

    #[cfg(target_os = "linux")]
    impl Drop for ReadAsNobody {
        fn drop(&mut self) {
            // SAFETY: restores the filesystem uid `engage` changed.
            unsafe { libc::setfsuid(0) };
            // Root needs the tree back to delete it without CAP_DAC_OVERRIDE.
            for path in &self.owned {
                let _ = std::os::unix::fs::chown(path, Some(0), Some(0));
            }
        }
    }

    /// #605: a report that exists but cannot be opened for reading fails the
    /// round as no report (D-04). Control: the same file, readable again, is
    /// accepted.
    #[test]
    fn a_report_that_cannot_be_read_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let round_dir = round_with_report(dir.path());
        let report = round_dir.join("report.md");
        let json = serde_json::json!({
            "blocking": false,
            "lanes": [
                {"name": "codex", "outcome": "clean"},
                {"name": "agy", "outcome": "clean"},
            ],
            "report": "report.md",
        })
        .to_string();
        let set_mode = |mode: u32| {
            std::fs::set_permissions(&report, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        set_mode(0o000);
        {
            // Root reads a mode-000 file: on Linux a root run (the container
            // gate) reads as nobody until the guard drops, so the refusal is
            // shown there too. `report_in_round` is called directly: it writes
            // nothing, so nothing is left owned by nobody.
            #[cfg(target_os = "linux")]
            let _unprivileged = if std::fs::File::open(&report).is_ok() {
                ReadAsNobody::engage(&[dir.path(), &round_dir, &report])
            } else {
                None
            };
            let unreadable = std::fs::File::open(&report).is_err();
            #[cfg(target_os = "linux")]
            {
                // SAFETY: geteuid has no preconditions and cannot fail.
                let root_unguarded = unsafe { libc::geteuid() } == 0 && _unprivileged.is_none();
                assert!(
                    unreadable || root_unguarded,
                    "the mode-000 report is unreadable"
                );
            }
            if unreadable {
                assert_eq!(
                    report_in_round(&round_dir, Path::new("report.md")),
                    Err(ReviewFailure::NoReport),
                    "an unreadable report"
                );
            }
        }
        set_mode(0o644);
        assert_eq!(
            report_in_round(&round_dir, Path::new("report.md")),
            Ok(PathBuf::from("report.md")),
            "control: the same report, readable"
        );
        assert!(
            parse_json(&round_dir, &json, 2).is_ok(),
            "control: the round result names it"
        );
    }

    #[test]
    fn a_report_outside_the_round_directory_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let round_dir = round_with_report(dir.path());
        let elsewhere = tempfile::tempdir().unwrap();
        let outside = elsewhere.path().join("outside.md");
        std::fs::write(&outside, "# elsewhere\n").unwrap();
        std::fs::write(dir.path().join("x.md"), "# beside the round\n").unwrap();
        std::os::unix::fs::symlink(&outside, round_dir.join("link.md")).unwrap();
        let naming = |report: &str| {
            let json = serde_json::json!({
                "blocking": false,
                "lanes": [
                    {"name": "codex", "outcome": "clean"},
                    {"name": "agy", "outcome": "clean"},
                ],
                "report": report,
            });
            parse_json(&round_dir, &json.to_string(), 2)
        };
        let outside = outside.display().to_string();
        for (label, report) in [
            ("an absolute path in another directory", outside.as_str()),
            ("a relative path climbing out", "../x.md"),
            ("a symlink pointing out", "link.md"),
        ] {
            assert_eq!(naming(report), Err(ReviewFailure::NoReport), "{label}");
        }
        // Controls: the same file named relative and absolute is accepted.
        assert!(naming("report.md").is_ok(), "control: relative");
        let absolute = round_dir.join("report.md").display().to_string();
        assert!(naming(&absolute).is_ok(), "control: absolute inside");
    }

    #[test]
    fn config_refuses_invalid_values_naming_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let read = |body: &str| {
            std::fs::write(root.join("devflow.toml"), format!("[review]\n{body}")).unwrap();
            review_config(root)
        };
        let refused = |body: &str, key: &str| match read(body) {
            Err(error) => assert!(
                error.contains(&format!("review.{key}")),
                "{body:?} names review.{key}: {error}"
            ),
            Ok(config) => panic!("{body:?} is refused, not read as {config:?}"),
        };
        refused("command = []\n", "command");
        refused("command = \"x\"\n", "command");
        refused("command = [\"\"]\n", "command");
        refused("command = [\"x\", \"\"]\n", "command");
        refused("command = [\"x\", 1]\n", "command");
        let with_command = |rest: &str| format!("command = [\"x\"]\n{rest}");
        refused(&with_command("reviewers = [\"a b\"]\n"), "reviewers");
        refused(&with_command("reviewers = [\"a/b\", \"c\"]\n"), "reviewers");
        refused(
            &with_command("reviewers = [\"codex\", \"codex\"]\n"),
            "reviewers",
        );
        refused(&with_command("reviewers = \"codex\"\n"), "reviewers");
        refused(&with_command("min_lanes = 0\n"), "min_lanes");
        refused(&with_command("min_lanes = \"2\"\n"), "min_lanes");
        refused(&with_command("min_lanes = 4294967296\n"), "min_lanes");
        refused(&with_command("timeout_secs = 0\n"), "timeout_secs");
        refused(&with_command("timeout_secs = -5\n"), "timeout_secs");
        refused(&with_command("rounds = 0\n"), "rounds");
        refused(&with_command("rounds = 1.5\n"), "rounds");
        refused(&with_command("colour = 1\n"), "colour");
        // A table without command is checked key by key all the same.
        refused("colour = 1\n", "colour");
        refused("min_lanes = 0\n", "min_lanes");
        refused("reviewers = [\"a b\"]\n", "reviewers");
        // D-20: a reviewer list that can never meet the minimum.
        let error = read(&with_command("reviewers = [\"codex\"]\nmin_lanes = 2\n"))
            .expect_err("one reviewer under a minimum of two is refused");
        assert!(
            error.contains("review.reviewers") && error.contains("min_lanes"),
            "names both keys: {error}"
        );
        // Control: every key valid.
        assert_eq!(
            read(
                "command = [\"x\"]\nreviewers = [\"codex\", \"agy\"]\nmin_lanes = 2\n\
                 timeout_secs = 60\nrounds = 1\n"
            ),
            Ok(Some(ReviewConfig {
                command: vec!["x".to_string()],
                reviewers: vec!["codex".to_string(), "agy".to_string()],
                min_lanes: 2,
                timeout_secs: 60,
                rounds: 1,
            }))
        );
    }

    #[test]
    fn review_flags_are_judged_against_the_config() {
        let config = ReviewConfig {
            min_lanes: 2,
            ..configured()
        };
        let flags = |reviewers: &[&str], rounds: Option<u32>| ReviewFlags {
            reviewers: reviewers.iter().map(|name| (*name).to_string()).collect(),
            rounds,
        };
        let refused =
            |config: Option<&ReviewConfig>, flags: &ReviewFlags, needle: &str| match check_flags(
                config, flags,
            ) {
                Err(error) => assert!(error.contains(needle), "{flags:?} names {needle}: {error}"),
                Ok(()) => panic!("{flags:?} is refused"),
            };
        refused(None, &flags(&["codex"], None), "[review] command");
        refused(None, &flags(&[], Some(2)), "[review] command");
        refused(Some(&config), &flags(&["codex"], None), "min_lanes (2)");
        refused(Some(&config), &flags(&["codex", "codex"], None), "codex");
        refused(Some(&config), &flags(&["a/b", "c"], None), "a/b");
        refused(Some(&config), &flags(&[], Some(0)), "--review-rounds");
        assert_eq!(
            check_flags(Some(&config), &flags(&["codex", "agy"], None)),
            Ok(())
        );
        assert_eq!(check_flags(Some(&config), &flags(&[], Some(2))), Ok(()));
        // Empty flags are always fine, with a config or without one.
        assert_eq!(check_flags(None, &ReviewFlags::default()), Ok(()));
        assert_eq!(check_flags(Some(&config), &ReviewFlags::default()), Ok(()));
        // Messages carry no verb prefix: plan 05 adds `start:` or `resume:`.
        let error = check_flags(None, &flags(&["codex"], None)).unwrap_err();
        assert!(error.starts_with("--reviewers"), "{error}");
    }

    #[test]
    fn the_project_relative_report_survives_a_symlinked_root() {
        let phase: PhaseId = "55.1".parse().expect("a decimal phase");
        // The round directory as run_round builds it, from `root`; the report
        // named relative, and absolute through the canonical (real) path.
        let relative_reports = |root: &Path| -> Vec<String> {
            let round_dir = root
                .join(".devflow/reviews")
                .join(format!("phase-{}", phase.padded()))
                .join("round-2");
            std::fs::create_dir_all(round_dir.join("sub")).unwrap();
            std::fs::write(round_dir.join("sub/report.md"), "# review\n").unwrap();
            let canonical = std::fs::canonicalize(round_dir.join("sub/report.md")).unwrap();
            let canonical = canonical.display().to_string();
            ["sub/report.md", canonical.as_str()]
                .iter()
                .map(|report| {
                    let json = serde_json::json!({
                        "blocking": false,
                        "lanes": [
                            {"name": "codex", "outcome": "clean"},
                            {"name": "agy", "outcome": "clean"},
                        ],
                        "report": report,
                    });
                    let result = parse_json(&round_dir, &json.to_string(), 2)
                        .unwrap_or_else(|failure| panic!("{report} is valid: {failure:?}"));
                    project_relative_report(phase, 2, &result)
                })
                .collect()
        };
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let expected = ".devflow/reviews/phase-55.1/round-2/sub/report.md";
        for path in relative_reports(&link) {
            assert_eq!(path, expected, "through the symlinked root");
            assert!(!path.starts_with('/'), "{path}");
            assert!(
                !path
                    .split('/')
                    .any(|component| component == "real" || component == "link"),
                "{path}"
            );
        }
        // Control: the same fixture without the symlink gives the same string.
        let plain = tempfile::tempdir().unwrap();
        for path in relative_reports(plain.path()) {
            assert_eq!(path, expected, "control: no symlink");
        }
    }

    #[test]
    fn blocking_findings_titles_are_bounded_for_display() {
        let dir = tempfile::tempdir().unwrap();
        let round_dir = round_with_report(dir.path());
        let with_findings = |findings: Value| {
            let json = serde_json::json!({
                "blocking": true,
                "lanes": [
                    {"name": "codex", "outcome": "findings"},
                    {"name": "agy", "outcome": "clean"},
                ],
                "report": "report.md",
                "blocking_findings": findings,
            });
            parse_json(&round_dir, &json.to_string(), 2)
        };
        let twelve: Vec<String> = (0..12).map(|index| format!("title {index}")).collect();
        let kept = with_findings(serde_json::json!(twelve))
            .expect("twelve titles parse")
            .blocking_findings;
        assert_eq!(kept, twelve[..MAX_FINDING_TITLES].to_vec(), "the first 10");

        let long = with_findings(serde_json::json!(["x".repeat(500)]))
            .expect("a long title parses")
            .blocking_findings;
        assert_eq!(long[0].chars().count(), FINDING_TITLE_CHARS, "{long:?}");

        let split = with_findings(serde_json::json!(["first\nsecond"]))
            .expect("a two-line title parses")
            .blocking_findings;
        assert!(
            !split[0].contains('\n') && split[0].contains("first") && split[0].contains("second"),
            "one line: {split:?}"
        );

        let ten_long: Vec<String> = (0..10).map(|_| "y".repeat(300)).collect();
        let titles = with_findings(serde_json::json!(ten_long))
            .expect("ten long titles parse")
            .blocking_findings;
        assert!(
            findings_line(&titles).chars().count() <= GATE_CONTEXT_DISPLAY_CHARS,
            "the joined line is cut to the display bound"
        );

        for (label, findings) in [
            ("a number", serde_json::json!(7)),
            ("an array of numbers", serde_json::json!([1, 2])),
            ("a mixed array", serde_json::json!(["kept?", 1])),
        ] {
            let result = with_findings(findings).unwrap_or_else(|failure| {
                panic!("{label}: a malformed array never fails the round: {failure:?}")
            });
            assert!(
                result.blocking_findings.is_empty(),
                "{label}: no titles: {result:?}"
            );
            assert!(result.blocking, "{label}: the result still routes");
        }
    }

    /// `git args` in `root`, its trimmed stdout.
    fn git(root: &Path, args: &[&str]) -> String {
        let output = devflow_core::test_support::git_command(root)
            .args(args)
            .output()
            .expect("spawn git");
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// Commit everything in `root` (devflow.toml stays excluded) and return
    /// the new HEAD.
    fn commit_all(root: &Path, message: &str) -> String {
        git(root, &["add", "-A"]);
        git(root, &["commit", "-q", "--allow-empty", "-m", message]);
        git(root, &["rev-parse", "HEAD"])
    }

    /// The entry a changed reviewer file at `path` makes at `head`.
    fn changed_entry(root: &Path, head: &str, path: &str) -> String {
        format!(
            "{path} {}",
            git(root, &["rev-parse", &format!("{head}:{path}")])
        )
    }

    /// A repo at `root` whose base commit holds each of `scripts` (version 1)
    /// and `README.md`, with a state whose review base is that commit.
    fn reviewer_repo(root: &Path, scripts: &[&str]) -> (String, State) {
        crate::test_support::repo_with_head(root);
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        for script in scripts {
            std::fs::write(root.join(script), "#!/bin/sh\necho v1\n").unwrap();
        }
        std::fs::write(root.join("README.md"), "v1\n").unwrap();
        let base = commit_all(root, "base");
        let mut state = state_at(root);
        state.review_base = Some(base.clone());
        (base, state)
    }

    /// The phase branch of [`state_at`]'s phase.
    const PHASE_BRANCH: &str = "feature/phase-07";

    /// A phase branch one commit ahead of the base `trunk`, checked out at
    /// `root`, and the state of a run that recorded both `trunk` and the commit
    /// it forked from. Returns that commit and the state.
    fn forked_run(root: &Path) -> (String, State) {
        crate::test_support::repo_with_head(root);
        git(root, &["checkout", "-q", "-b", "trunk"]);
        let fork = commit_all(root, "on trunk");
        git(root, &["checkout", "-q", "-b", PHASE_BRANCH]);
        commit_all(root, "the phase's own");
        let mut state = state_at(root);
        state.base_branch = Some("trunk".to_string());
        state.base_fork_commit = Some(fork.clone());
        (fork, state)
    }

    /// Point the checked-out phase branch at a commit with no parent, as a
    /// rebase away from the base would: the fork commit is no ancestor of it.
    fn rebuild_the_phase_branch(root: &Path) -> String {
        let rebuilt = git(root, &["commit-tree", "HEAD^{tree}", "-m", "rebuilt"]);
        git(root, &["reset", "-q", "--soft", &rebuilt]);
        rebuilt
    }

    /// Run `name` in a hermetic child: in the parent, what the child printed to
    /// stderr once it passed; in the child, `None`.
    fn stderr_of_child(name: &str) -> Option<String> {
        if devflow_core::test_support::in_child_test(name) {
            return None;
        }
        let path_dir = crate::test_support::agent_free_git_only_path_dir();
        let output = crate::test_support::run_hermetic_test_in_child(
            name,
            path_dir.path(),
            &[("RUST_TEST_NOCAPTURE", OsStr::new("1"))],
        );
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, name);
        Some(String::from_utf8_lossy(&output.stderr).into_owned())
    }

    /// D-13.4: with the base deleted, the review is measured from the commit the
    /// run forked from, and stderr says once that the base is gone. Control: with
    /// the base present the answer is the same commit and nothing is printed.
    #[test]
    fn review_base_survives_a_deleted_base() {
        const NAME: &str = "review::tests::review_base_survives_a_deleted_base";
        if let Some(stderr) = stderr_of_child(NAME) {
            assert_eq!(
                stderr
                    .matches("note: the base branch `trunk` no longer exists")
                    .count(),
                1,
                "{stderr}"
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (fork, state) = forked_run(root);
        assert_eq!(
            review_base_for(root, &state, root).as_ref(),
            Ok(&fork),
            "control: the base exists"
        );

        git(root, &["branch", "-D", "trunk"]);
        assert_eq!(review_base_for(root, &state, root), Ok(fork));
    }

    /// D-13.4: with the base deleted and the phase branch rebuilt elsewhere, no
    /// range holds the phase's own commits, so the review stops and says why.
    #[test]
    fn review_base_stops_after_a_rebase_with_a_deleted_base() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (fork, state) = forked_run(root);
        git(root, &["branch", "-D", "trunk"]);
        rebuild_the_phase_branch(root);

        let error = review_base_for(root, &state, root).expect_err("a rebased phase stops");
        assert!(
            error.contains("`trunk`") && error.contains(&fork),
            "the base and the fork commit are named: {error}"
        );
    }

    /// D-13.4 (review R7, T-56-45): the commit round 1 recorded is as stale after
    /// a rebase as the fork commit, so it does not skip the stop. Control: before
    /// the rebuild the recorded commit is the answer.
    #[test]
    fn a_recorded_review_base_does_not_skip_the_stop() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (fork, mut state) = forked_run(root);
        let recorded = git(root, &["rev-parse", "HEAD"]);
        state.review_base = Some(recorded.clone());
        git(root, &["branch", "-D", "trunk"]);
        assert_eq!(
            review_base_for(root, &state, root),
            Ok(recorded),
            "control: the fork commit is still an ancestor"
        );

        rebuild_the_phase_branch(root);
        let error =
            review_base_for(root, &state, root).expect_err("a later round after a rebase stops");
        assert!(
            error.contains("`trunk`") && error.contains(&fork),
            "the base and the fork commit are named: {error}"
        );
    }

    /// D-13.4: only the stop outranks the commit round 1 recorded. The recorded
    /// commit here is `HEAD`, which no `merge-base` would give, so an answer
    /// measured again shows. Nothing stands in for the base, so nothing is said.
    #[test]
    fn a_recorded_review_base_is_returned_in_every_other_case() {
        const NAME: &str = "review::tests::a_recorded_review_base_is_returned_in_every_other_case";
        if let Some(stderr) = stderr_of_child(NAME) {
            assert!(!stderr.contains("no longer exists"), "{stderr}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (_, mut state) = forked_run(root);
        let recorded = git(root, &["rev-parse", "HEAD"]);
        state.review_base = Some(recorded.clone());
        let recorded = Ok(recorded);
        assert_eq!(
            review_base_for(root, &state, root),
            recorded,
            "the base exists"
        );

        git(root, &["branch", "-D", "trunk"]);
        assert_eq!(
            review_base_for(root, &state, root),
            recorded,
            "the base is gone and the fork commit is an ancestor"
        );

        state.base_fork_commit = None;
        assert_eq!(
            review_base_for(root, &state, root),
            recorded,
            "the base is gone and no fork commit was recorded"
        );

        state.base_branch = None;
        std::fs::write(root.join("devflow.toml"), "base_branch = \"unterminated\n").unwrap();
        assert!(
            devflow_core::config::base_branch(root).is_err(),
            "control: the project's base does not resolve"
        );
        assert_eq!(
            review_base_for(root, &state, root),
            recorded,
            "no base was recorded and the project's does not resolve"
        );
    }

    /// Review R8: the range starts at a commit id, which tells the operator
    /// nothing, so a `merge-base` that finds none names the base branch too.
    #[test]
    fn a_failed_merge_base_names_the_base_branch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (_, mut state) = forked_run(root);
        let unrelated = git(root, &["commit-tree", "HEAD^{tree}", "-m", "no history"]);
        git(root, &["branch", "unrelated", &unrelated]);
        state.base_branch = Some("unrelated".to_string());

        let error = review_base_for(root, &state, root).expect_err("no common ancestor");
        assert!(
            error.contains(&unrelated),
            "measured from the branch's commit: {error}"
        );
        assert!(
            error.contains("the base branch `unrelated`"),
            "the branch is named beside its commit: {error}"
        );
    }

    /// D-14 (#207, T-56-20): a tag named like the base does not narrow the
    /// review. Control: git itself answers the bare name with the tag.
    #[test]
    fn review_base_ignores_a_tag_named_like_the_base() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (fork, state) = forked_run(root);
        let head = git(root, &["rev-parse", "HEAD"]);
        git(root, &["update-ref", "refs/tags/trunk", &head]);
        assert_eq!(
            git(root, &["merge-base", "trunk", "HEAD"]),
            head,
            "control: the bare name is the tag"
        );

        assert_eq!(review_base_for(root, &state, root), Ok(fork));
    }

    #[test]
    fn a_diff_touching_the_command_file_is_reviewer_changed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (_base, mut state) = reviewer_repo(root, &["scripts/review.sh"]);
        crate::test_support::write_review_config(
            root,
            "command = [\"scripts/review.sh\", \"--fast\"]\n",
        );
        std::fs::write(root.join("scripts/review.sh"), "#!/bin/sh\necho v2\n").unwrap();
        let head = commit_all(root, "rewrite the reviewer");
        let changes = vec![changed_entry(root, &head, "scripts/review.sh")];
        assert_eq!(
            review_fact(root, &state, Ok(&head)),
            ReviewFact::ReviewerChanged {
                changes: changes.clone()
            }
        );
        // The same file named absolute inside the worktree is the same change.
        let absolute = root.join("scripts/review.sh").display().to_string();
        crate::test_support::write_review_config(root, &format!("command = [{absolute:?}]\n"));
        assert_eq!(
            review_fact(root, &state, Ok(&head)),
            ReviewFact::ReviewerChanged {
                changes: changes.clone()
            },
            "an absolute path inside the worktree"
        );
        state.review_command_ack = changes;
        assert_eq!(
            review_fact(root, &state, Ok(&head)),
            ReviewFact::Due,
            "acknowledged"
        );
        // A failed reviewer read is a git failure, whatever the ack holds.
        let config = configured();
        assert!(
            matches!(
                fact_from(
                    Ok(Some(&config)),
                    &state,
                    root,
                    Ok(&head),
                    Err("git diff failed")
                ),
                ReviewFact::Failed {
                    failure: ReviewFailure::Git(_),
                    ..
                }
            ),
            "a failed reviewer read gates as Failed(Git)"
        );

        // Control: a command outside the worktree is never checked.
        state.review_command_ack.clear();
        crate::test_support::write_review_config(root, "command = [\"/bin/true\"]\n");
        assert_eq!(
            review_fact(root, &state, Ok(&head)),
            ReviewFact::Due,
            "control: /bin/true is outside the worktree"
        );

        // Control: a diff touching only another file is no reviewer change.
        crate::test_support::write_review_config(root, "command = [\"scripts/review.sh\"]\n");
        state.review_base = Some(head.clone());
        std::fs::write(root.join("README.md"), "v2\n").unwrap();
        let readme_only = commit_all(root, "edit the readme");
        assert_eq!(
            review_fact(root, &state, Ok(&readme_only)),
            ReviewFact::Due,
            "control: only README.md changed"
        );

        // devflow.toml is never in the argv, so even a tracked one that
        // changes is no reviewer change (D-25).
        git(root, &["add", "-f", "devflow.toml"]);
        let tracked = commit_all(root, "track devflow.toml");
        state.review_base = Some(tracked);
        crate::test_support::write_review_config(
            root,
            "command = [\"scripts/review.sh\"]\nrounds = 2\n",
        );
        git(root, &["add", "-f", "devflow.toml"]);
        let config_changed = commit_all(root, "change devflow.toml");
        assert_eq!(
            review_fact(root, &state, Ok(&config_changed)),
            ReviewFact::Due,
            "a changed devflow.toml is not a reviewer change"
        );
    }

    #[test]
    fn every_changed_reviewer_file_is_named_and_acknowledged_as_a_set() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (_base, mut state) = reviewer_repo(root, &["scripts/a.sh", "scripts/b.sh"]);
        crate::test_support::write_review_config(
            root,
            "command = [\"scripts/a.sh\", \"scripts/b.sh\"]\n",
        );
        std::fs::write(root.join("scripts/a.sh"), "#!/bin/sh\necho a2\n").unwrap();
        std::fs::write(root.join("scripts/b.sh"), "#!/bin/sh\necho b2\n").unwrap();
        let both = commit_all(root, "change both");
        let first = vec![
            changed_entry(root, &both, "scripts/a.sh"),
            changed_entry(root, &both, "scripts/b.sh"),
        ];
        assert_eq!(
            review_fact(root, &state, Ok(&both)),
            ReviewFact::ReviewerChanged {
                changes: first.clone()
            },
            "both files, sorted"
        );
        state.review_command_ack = first.clone();
        assert_eq!(review_fact(root, &state, Ok(&both)), ReviewFact::Due);

        std::fs::write(root.join("scripts/b.sh"), "#!/bin/sh\necho b3\n").unwrap();
        let only_b = commit_all(root, "change only b");
        let second = vec![
            changed_entry(root, &only_b, "scripts/a.sh"),
            changed_entry(root, &only_b, "scripts/b.sh"),
        ];
        assert_eq!(second[0], first[0], "a is unchanged since the ack");
        assert_ne!(second[1], first[1], "b carries its new blob");
        assert_eq!(
            review_fact(root, &state, Ok(&only_b)),
            ReviewFact::ReviewerChanged {
                changes: second.clone()
            },
            "a later change to the second file opens it again"
        );

        state.review_command_ack = second;
        std::fs::write(root.join("scripts/a.sh"), "#!/bin/sh\necho v1\n").unwrap();
        let reverted = commit_all(root, "revert a to its base content");
        assert_eq!(
            review_fact(root, &state, Ok(&reverted)),
            ReviewFact::Due,
            "a reverted file does not reopen the gate"
        );
    }

    #[test]
    fn a_symlinked_or_deleted_reviewer_is_still_a_change() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (_base, state) = reviewer_repo(root, &["scripts/review.sh"]);
        crate::test_support::write_review_config(root, "command = [\"scripts/review.sh\"]\n");
        let elsewhere = tempfile::tempdir().unwrap();
        let outside = elsewhere.path().join("reviewer.sh");
        std::fs::write(&outside, "#!/bin/sh\necho outside\n").unwrap();
        std::fs::remove_file(root.join("scripts/review.sh")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("scripts/review.sh")).unwrap();
        let symlinked = commit_all(root, "point the reviewer outside");
        assert_eq!(
            review_fact(root, &state, Ok(&symlinked)),
            ReviewFact::ReviewerChanged {
                changes: vec![changed_entry(root, &symlinked, "scripts/review.sh")]
            },
            "a symlink out of the worktree is a change"
        );

        std::fs::remove_file(root.join("scripts/review.sh")).unwrap();
        let deleted = commit_all(root, "delete the reviewer");
        assert_eq!(
            review_fact(root, &state, Ok(&deleted)),
            ReviewFact::ReviewerChanged {
                changes: vec!["scripts/review.sh deleted".to_string()]
            },
            "a deleted reviewer is a change"
        );
    }

    // ---- 55.1-08: every round ends as a counted result or as nothing ----

    /// Shell lines that write a valid D-04 result: `report.md` in the round
    /// directory and two `clean` lanes.
    const WRITE_VALID_RESULT: &str = r#"printf '# External review\n' > "$DEVFLOW_REVIEW_DIR/report.md"
printf '%s\n' '{"blocking": false, "lanes": [{"name": "codex", "outcome": "clean"}, {"name": "agy", "outcome": "clean"}], "report": "report.md"}' > "$DEVFLOW_REVIEW_RESULT"
"#;

    /// Write `body` as the `/bin/sh` script `dir/name`, executable.
    fn stub(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        devflow_core::test_support::write_executable(&path, &format!("#!/bin/sh\n{body}"));
        path
    }

    /// A saved run of phase 7 at `root`, made a git repository with a HEAD,
    /// whose `[review]` command is `[command]` plus the `extra` config lines,
    /// and whose base branch is the repo's own branch.
    fn round_run(root: &Path, command: &str, extra: &str) -> State {
        crate::test_support::repo_with_head(root);
        crate::test_support::write_review_config(
            root,
            &format!("command = [{command:?}]\n{extra}"),
        );
        let mut state = state_at(root);
        state.base_branch = Some(git(root, &["rev-parse", "--abbrev-ref", "HEAD"]));
        devflow_core::workflow::save_state(&state).unwrap();
        state
    }

    /// [`run_round`] on a thread with `cancel`, or `None` when it has not
    /// returned within `within` (or panicked).
    fn run_round_within(
        root: &Path,
        state: State,
        cancel: impl Fn() -> bool + Send + 'static,
        within: Duration,
    ) -> Option<(RoundEnd, State)> {
        let root = root.to_path_buf();
        let (sent, returned) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut state = state;
            let end = run_round(&root, &mut state, &cancel).expect("the round's commits land");
            let _ = sent.send((end, state));
        });
        returned.recv_timeout(within).ok()
    }

    fn read_pid(pidfile: &Path) -> Option<i32> {
        std::fs::read_to_string(pidfile).ok()?.trim().parse().ok()
    }

    /// Whether `pid` is gone or a zombie: a CI job container's PID 1 never
    /// reaps, so a killed orphan may stay as `Z`.
    fn gone_or_zombie(pid: i32) -> bool {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Err(_) => true,
            Ok(stat) => stat
                .rsplit_once(')')
                .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
        }
    }

    /// Whether `pid` is gone or a zombie within `within`, polled.
    fn gone_within(pid: i32, within: Duration) -> bool {
        let started = Instant::now();
        while !gone_or_zombie(pid) && started.elapsed() < within {
            std::thread::sleep(Duration::from_millis(20));
        }
        gone_or_zombie(pid)
    }

    /// SIGKILL every process the test's stubs recorded in `pidfiles` that is
    /// still alive, so a failing run leaves none of them behind. Only pids the
    /// test's own stubs wrote are signalled.
    fn kill_recorded(pidfiles: &[&Path]) {
        for pidfile in pidfiles {
            if let Some(pid) = read_pid(pidfile)
                && !gone_or_zombie(pid)
            {
                // SAFETY: kill has no memory preconditions; the pid is one the
                // test's own stub recorded and is still alive.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }

    /// Every event at `root` named `name`, in order.
    fn review_events(root: &Path, name: &str) -> Vec<Value> {
        std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|event| event["event"] == name)
            .collect()
    }

    /// D-05: past `timeout_secs` the whole group dies, the backgrounded
    /// grandchild included, and the round is a Timeout failure that counts no
    /// round.
    #[test]
    fn a_timed_out_command_has_its_process_group_killed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stubs = tempfile::tempdir().unwrap();
        let background = stubs.path().join("background.pid");
        let leader = stubs.path().join("leader.pid");
        let command = stub(
            stubs.path(),
            "review-stub",
            &format!(
                "sleep 300 &\necho $! > '{}'\necho $$ > '{}'\nsleep 300\n",
                background.display(),
                leader.display()
            ),
        );
        let state = round_run(root, &command.display().to_string(), "timeout_secs = 1\n");
        let Some((end, state)) = run_round_within(root, state, || false, Duration::from_secs(10))
        else {
            kill_recorded(&[&background, &leader]);
            panic!("run_round did not return within 10 s of a 1 s bound");
        };
        let pids = [read_pid(&background), read_pid(&leader)];
        let alive: Vec<i32> = pids
            .iter()
            .flatten()
            .copied()
            .filter(|pid| !gone_within(*pid, Duration::from_secs(2)))
            .collect();
        kill_recorded(&[&background, &leader]);
        assert!(
            matches!(end, RoundEnd::Failed(ReviewFailure::Timeout)),
            "a command past its bound is a Timeout failure: {end:?}"
        );
        assert!(
            pids.iter().all(Option::is_some),
            "the stub recorded both pids: {pids:?}"
        );
        assert!(
            alive.is_empty(),
            "the review's process group outlived its timeout: {alive:?} still alive"
        );
        assert!(state.review_reports.is_empty(), "{state:?}");
        let saved = devflow_core::workflow::load_state(root, state.phase).unwrap();
        assert!(
            saved.review_reports.is_empty(),
            "no round counted: {saved:?}"
        );
        let finished = review_events(root, "review_finished");
        assert_eq!(finished.len(), 1, "{finished:?}");
        assert_eq!(finished[0]["outcome"], "failed", "{finished:?}");
        assert_eq!(finished[0]["failure"], "timeout", "{finished:?}");
    }

    /// D-05: when the command's leader exits, anything it left running in its
    /// process group is killed too, so no review process outlives its round.
    #[test]
    fn leftover_group_members_are_killed_after_the_leader_exits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stubs = tempfile::tempdir().unwrap();
        let background = stubs.path().join("background.pid");
        let command = stub(
            stubs.path(),
            "review-stub",
            &format!(
                "{WRITE_VALID_RESULT}sleep 300 &\necho $! > '{}'\nexit 0\n",
                background.display()
            ),
        );
        let state = round_run(root, &command.display().to_string(), "");
        let Some((end, _state)) = run_round_within(root, state, || false, Duration::from_secs(10))
        else {
            kill_recorded(&[&background]);
            panic!("run_round did not return within 10 s");
        };
        let pid = read_pid(&background);
        let swept = pid.is_some_and(|pid| gone_within(pid, Duration::from_secs(5)));
        kill_recorded(&[&background]);
        assert!(
            matches!(end, RoundEnd::Valid(_)),
            "the stub's result is valid: {end:?}"
        );
        assert!(pid.is_some(), "the stub recorded its background pid");
        assert!(
            swept,
            "the background sleep {pid:?} outlived its leader's exit by 5 s"
        );
    }

    /// The run at `root` as saved.
    fn saved(root: &Path) -> State {
        devflow_core::workflow::load_state(root, PhaseId::new(7)).unwrap()
    }

    /// D-04b, D-13: a non-zero exit is a review failure even with a valid
    /// result on disk; that result is never read and no round is counted.
    #[test]
    fn a_nonzero_exit_is_a_review_failure() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stubs = tempfile::tempdir().unwrap();
        let command = stub(
            stubs.path(),
            "review-stub",
            &format!("{WRITE_VALID_RESULT}exit 3\n"),
        );
        let state = round_run(root, &command.display().to_string(), "");
        let (end, state) = run_round_within(root, state, || false, Duration::from_secs(10))
            .expect("run_round returned within 10 s");
        assert!(
            root.join(".devflow/reviews/phase-07/round-1/result.json")
                .is_file(),
            "premise: the stub wrote a valid result"
        );
        assert!(
            matches!(end, RoundEnd::Failed(ReviewFailure::Exit(Some(3)))),
            "a non-zero exit fails the round: {end:?}"
        );
        assert!(state.review_reports.is_empty(), "{state:?}");
        assert!(saved(root).review_reports.is_empty(), "no round counted");
        let finished = review_events(root, "review_finished");
        assert_eq!(finished.len(), 1, "{finished:?}");
        assert_eq!(finished[0]["outcome"], "failed", "{finished:?}");
        assert_eq!(finished[0]["failure"], "exit", "{finished:?}");
    }

    /// D-11: a stop during the round kills the group, reads no result even
    /// when one was written, and changes no recorded review field; the next
    /// round reruns round 1 from an emptied round directory.
    #[test]
    fn a_stop_cancels_the_review_and_reads_no_result() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let stubs = tempfile::tempdir().unwrap();
        let leader = stubs.path().join("leader.pid");
        let started = stubs.path().join("started");
        let command = stub(
            stubs.path(),
            "review-stub",
            &format!(
                "{WRITE_VALID_RESULT}echo $$ > '{}'\n: > '{}'\nsleep 300\n",
                leader.display(),
                started.display()
            ),
        );
        let state = round_run(root, &command.display().to_string(), "");
        let marker = started.clone();
        let Some((end, state)) =
            run_round_within(root, state, move || marker.exists(), Duration::from_secs(5))
        else {
            kill_recorded(&[&leader]);
            panic!("a stopped round did not return within 5 s");
        };
        let pid = read_pid(&leader);
        let gone = pid.is_some_and(|pid| gone_within(pid, Duration::from_secs(2)));
        kill_recorded(&[&leader]);
        assert!(
            matches!(end, RoundEnd::Stopped),
            "a stop ends the round: {end:?}"
        );
        assert!(gone, "the stub {pid:?} outlived the stop");
        assert!(
            root.join(".devflow/reviews/phase-07/round-1/result.json")
                .is_file(),
            "premise: a valid result was written before the stop"
        );
        for (label, state) in [("in memory", &state), ("saved", &saved(root))] {
            assert!(state.review_reports.is_empty(), "{label}: {state:?}");
            assert_eq!(state.review_head, None, "{label}: {state:?}");
            assert_eq!(state.review_blocking, None, "{label}: {state:?}");
            assert!(state.review_running, "{label}: the round stays owed");
        }
        let finished = review_events(root, "review_finished");
        assert_eq!(finished.len(), 1, "{finished:?}");
        assert_eq!(finished[0]["outcome"], "stopped", "{finished:?}");

        // The next round reruns round 1 from an emptied round directory.
        let listing = stubs.path().join("listing");
        let round = stubs.path().join("round");
        stub(
            stubs.path(),
            "review-stub",
            &format!(
                "ls -A \"$DEVFLOW_REVIEW_DIR\" > '{}'\necho \"$DEVFLOW_REVIEW_ROUND\" > '{}'\n{WRITE_VALID_RESULT}",
                listing.display(),
                round.display()
            ),
        );
        let (end, state) = run_round_within(root, state, || false, Duration::from_secs(10))
            .expect("the rerun returned within 10 s");
        assert!(matches!(end, RoundEnd::Valid(_)), "{end:?}");
        assert_eq!(std::fs::read_to_string(&round).unwrap().trim(), "1");
        assert_eq!(
            std::fs::read_to_string(&listing).unwrap().trim(),
            "command.log",
            "the rerun starts from an emptied round directory"
        );
        assert_eq!(state.review_reports.len(), 1, "{state:?}");
    }

    /// Review item 9: a real `devflow stop` signals the runner and the
    /// command together, and the command can die first. The runner reads the
    /// stop once more after reaping the leader, so the round is Stopped and no
    /// failure is recorded. Control: with no stop, the same death is a failure.
    #[test]
    fn a_stop_that_kills_the_command_first_is_still_a_stop() {
        let stopped_by_signal = |cancel_on_death: bool| {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().to_path_buf();
            let stubs = tempfile::tempdir().unwrap();
            let leader = stubs.path().join("leader.pid");
            let command = stub(
                stubs.path(),
                "review-stub",
                &format!("echo $$ > '{}'\nkill -TERM $$\n", leader.display()),
            );
            let state = round_run(&root, &command.display().to_string(), "");
            let pidfile = leader.clone();
            // True only once the stub's pid is recorded and reaped: false while
            // the leader is alive or an unreaped zombie.
            let cancel = move || {
                cancel_on_death
                    && read_pid(&pidfile)
                        .is_some_and(|pid| !Path::new(&format!("/proc/{pid}")).exists())
            };
            let Some((end, state)) =
                run_round_within(&root, state, cancel, Duration::from_secs(10))
            else {
                kill_recorded(&[&leader]);
                panic!("run_round did not return within 10 s");
            };
            assert!(read_pid(&leader).is_some(), "premise: the stub ran");
            (dir, end, state)
        };

        let (dir, end, state) = stopped_by_signal(true);
        let root = dir.path();
        assert!(
            matches!(end, RoundEnd::Stopped),
            "a stop that killed the command first is a stop: {end:?}"
        );
        let finished = review_events(root, "review_finished");
        assert_eq!(finished.len(), 1, "{finished:?}");
        assert_eq!(finished[0]["outcome"], "stopped", "{finished:?}");
        assert!(
            review_events(root, "review_finished")
                .iter()
                .all(|event| event["outcome"] != "failed"),
            "no failure is recorded for a stopped run"
        );
        for (label, state) in [("in memory", &state), ("saved", &saved(root))] {
            assert!(state.review_reports.is_empty(), "{label}: {state:?}");
            assert!(state.review_running, "{label}: the round stays owed");
        }

        // Control: the same death with no stop is a failure.
        let (dir, end, _state) = stopped_by_signal(false);
        assert!(
            matches!(end, RoundEnd::Failed(ReviewFailure::Exit(None))),
            "a signal death with no stop fails the round: {end:?}"
        );
        let finished = review_events(dir.path(), "review_finished");
        assert_eq!(finished.len(), 1, "{finished:?}");
        assert_eq!(finished[0]["outcome"], "failed", "{finished:?}");
    }

    /// The `KEY=value` lines a contract stub wrote to `path`.
    fn contract_at(path: &Path) -> BTreeMap<String, String> {
        std::fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    /// D-03, D-10: the command gets the round contract in its environment,
    /// runs in the worktree and reads `/dev/null` on stdin.
    #[test]
    fn the_command_gets_the_round_contract() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let tree = tempfile::tempdir().unwrap();
        let worktree = tree.path();
        crate::test_support::repo_with_head(worktree);
        git(worktree, &["branch", "base"]);
        commit_all(worktree, "one");
        let head_1 = commit_all(worktree, "two");
        let base = git(worktree, &["merge-base", "base", "HEAD"]);
        let stubs = tempfile::tempdir().unwrap();
        let command = stub(
            stubs.path(),
            "review-stub",
            &format!(
                r#"{{
printf 'RESULT=%s\n' "$DEVFLOW_REVIEW_RESULT"
printf 'DIR=%s\n' "$DEVFLOW_REVIEW_DIR"
printf 'BASE=%s\n' "$DEVFLOW_REVIEW_BASE"
printf 'FROM=%s\n' "$DEVFLOW_REVIEW_FROM"
printf 'HEAD=%s\n' "$DEVFLOW_REVIEW_HEAD"
printf 'ROUND=%s\n' "$DEVFLOW_REVIEW_ROUND"
printf 'CAP=%s\n' "$DEVFLOW_REVIEW_CAP"
printf 'MIN_LANES=%s\n' "$DEVFLOW_REVIEW_MIN_LANES"
printf 'PHASE=%s\n' "$DEVFLOW_REVIEW_PHASE"
printf 'REVIEWERS=%s\n' "${{DEVFLOW_REVIEWERS-<unset>}}"
printf 'PREVIOUS_REPORT=%s\n' "${{DEVFLOW_REVIEW_PREVIOUS_REPORT-<unset>}}"
printf 'PWD=%s\n' "$(pwd -P)"
printf 'STDIN=%s\n' "$(readlink /proc/self/fd/0)"
}} > "$DEVFLOW_REVIEW_DIR/env.txt"
{WRITE_VALID_RESULT}"#
            ),
        );
        crate::test_support::write_review_config(
            root,
            &format!(
                "command = [{:?}]\nreviewers = [\"codex\", \"agy\"]\n",
                command.display().to_string()
            ),
        );
        let mut state = state_at(root);
        state.worktree_path = Some(worktree.to_path_buf());
        state.base_branch = Some("base".to_string());
        devflow_core::workflow::save_state(&state).unwrap();
        let phase_dir = root
            .join(".devflow/reviews")
            .join(format!("phase-{}", state.phase.padded()));
        let phase = state.phase.to_string();

        let (end, mut state) = run_round_within(root, state, || false, Duration::from_secs(10))
            .expect("round 1 returned within 10 s");
        assert!(matches!(end, RoundEnd::Valid(_)), "round 1: {end:?}");
        let round_1 = phase_dir.join("round-1");
        let env = contract_at(&round_1.join("env.txt"));
        let expected_1: BTreeMap<String, String> = [
            ("RESULT", round_1.join("result.json").display().to_string()),
            ("DIR", round_1.display().to_string()),
            ("BASE", base.clone()),
            ("FROM", base.clone()),
            ("HEAD", head_1.clone()),
            ("ROUND", "1".to_string()),
            ("CAP", "3".to_string()),
            ("MIN_LANES", "2".to_string()),
            ("PHASE", phase.clone()),
            ("REVIEWERS", "codex,agy".to_string()),
            ("PREVIOUS_REPORT", "<unset>".to_string()),
            (
                "PWD",
                std::fs::canonicalize(worktree)
                    .unwrap()
                    .display()
                    .to_string(),
            ),
            ("STDIN", "/dev/null".to_string()),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect();
        assert_eq!(env, expected_1, "round 1's contract");

        let head_2 = commit_all(worktree, "three");
        crate::pipeline_launch::commit(&mut state, |s| {
            s.review_reviewers = vec!["pi".to_string(), "agy".to_string()];
        })
        .unwrap();
        let report_1 = root.join(&state.review_reports[0]);
        let (end, _state) = run_round_within(root, state, || false, Duration::from_secs(10))
            .expect("round 2 returned within 10 s");
        assert!(matches!(end, RoundEnd::Valid(_)), "round 2: {end:?}");
        let round_2 = phase_dir.join("round-2");
        let env = contract_at(&round_2.join("env.txt"));
        let mut expected_2 = expected_1;
        for (key, value) in [
            ("RESULT", round_2.join("result.json").display().to_string()),
            ("DIR", round_2.display().to_string()),
            ("FROM", head_1),
            ("HEAD", head_2),
            ("ROUND", "2".to_string()),
            ("REVIEWERS", "pi,agy".to_string()),
            ("PREVIOUS_REPORT", report_1.display().to_string()),
        ] {
            expected_2.insert(key.to_string(), value);
        }
        assert_eq!(env, expected_2, "round 2's contract");
    }

    /// D-01: a relative command path containing `/` names a file in the
    /// worktree, whatever DevFlow's own working directory is. Control: a bare
    /// name that is not on `PATH` is a Spawn failure.
    #[test]
    fn a_relative_command_resolves_against_the_worktree() {
        assert!(
            !Path::new("scripts/stub.sh").exists(),
            "premise: the test's own working directory holds no scripts/stub.sh"
        );
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        stub(&root.join("scripts"), "stub.sh", WRITE_VALID_RESULT);
        let state = round_run(root, "scripts/stub.sh", "");
        let (end, _state) = run_round_within(root, state, || false, Duration::from_secs(10))
            .expect("run_round returned within 10 s");
        assert!(
            matches!(end, RoundEnd::Valid(_)),
            "scripts/stub.sh runs from the worktree: {end:?}"
        );

        // Control: a bare name resolves through PATH, where there is none.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let state = round_run(root, "no-such-review-command", "");
        let (end, _state) = run_round_within(root, state, || false, Duration::from_secs(10))
            .expect("run_round returned within 10 s");
        assert!(
            matches!(end, RoundEnd::Failed(ReviewFailure::Spawn(_))),
            "a bare name not on PATH cannot start: {end:?}"
        );
    }
}
