//! `devflow history`'s readable view (#500, D-16, D-33).
//!
//! The default view prints a title line for the run, then the phase's events grouped
//! under one header per stage (`Plan — 2 launches, 3 h 33 m, 5 questions (…)`), each
//! line at its local clock time, with a gate's line naming why it fired and how long it
//! waited. `--verbose` prints the timeline as before: every event, with its evidence.
//!
//! It renders only (D-33): every fact comes from an event already in the log. A gate's
//! cause is read from its `gate_fired` event's `gate_kind` and `context`; no `GateFile`
//! field, `GateError` variant or event field is added for it. Agent-written text (a
//! context, a question, a reason) passes [`render_gate_context`] before it is printed
//! (T-54.8-49), and only [`paint`] adds a colour escape.

use crate::CliError;
use crate::commands::civil_from_days;
use crate::commands::rate_limit_view::two_units;
use crate::log_collapse::{HeartbeatCollapse, WaitEnd};
use crate::pipeline_outcomes::render_gate_context;
use crate::render::{RunLook, paint};
use devflow_core::events;
use devflow_core::history::{self, AttemptTimeline};
use devflow_core::phase_id::PhaseId;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

mod attempt_index;

fn read_input(project_root: &Path, phase: PhaseId) -> (AttemptTimeline, Vec<usize>, Vec<PathBuf>) {
    // Take the selectable path inventory before the event snapshot. The timeline
    // can list newer files as evidence, but only inventory paths can be selected.
    let attempts = attempt_index::retained_attempts(project_root, phase);
    let (timeline, event_order) = history::attempt_timeline_with_event_order(project_root, phase);
    (timeline, event_order, attempts)
}

pub(crate) fn read_history(
    project_root: &Path,
    phase: PhaseId,
    verbose: bool,
    tz_offset_secs: i32,
    colour: bool,
) -> Vec<String> {
    let (timeline, event_order, attempts) = read_input(project_root, phase);
    render_history(
        &timeline,
        &event_order,
        &attempts,
        verbose,
        tz_offset_secs,
        colour,
    )
}

/// The group an event with no stage is printed under.
const RUN_GROUP: &str = "run";

/// The clause a rate-limit gate's context names its reset with.
const RESET_CLAUSE: &str = "the limit resets at ";

/// How many characters of a gate context's detail a gate line keeps.
const DETAIL_CHARS: usize = 80;

/// How many characters of a question's text its line keeps.
const QUESTION_CHARS: usize = 72;

/// How many characters of a chosen option's label (or a text answer) a line keeps.
const LABEL_CHARS: usize = 48;

/// DevFlow's internal events, which the default view leaves out and `--verbose` prints:
/// the GSD runtime record, a confirmed delivery canary, the advance evaluation, the
/// notify hook, a written gate response, a claimed answer's removal and an archived
/// capture.
pub(crate) const PLUMBING_EVENTS: &[&str] = &[
    "gsd_runtime",
    "claude_delivery_canary_confirmed",
    "antigravity_delivery_canary_confirmed",
    "advance_evaluated",
    "notify_fired",
    "gate_response_written",
    "gate_claimed_answer_removed",
    "capture_archived",
];

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The history of `timeline` as printed lines. `attempts` are the phase's retained
/// captures in archive order; `tz_offset_secs` is the local UTC offset the clock times
/// are shown at; `colour` paints the title line. With `verbose`, or with no event to
/// group, the lines are the timeline's own rendering, every event and its evidence.
fn render_history(
    timeline: &AttemptTimeline,
    event_order: &[usize],
    attempts: &[PathBuf],
    verbose: bool,
    tz_offset_secs: i32,
    colour: bool,
) -> Vec<String> {
    let events = timeline_events(timeline);
    if verbose || events.is_empty() {
        return history::render_timeline(timeline)
            .lines()
            .map(String::from)
            .collect();
    }
    let outputs = attempt_index::launch_captures(&events, event_order, attempts)
        .into_keys()
        .map(|launch| (launch.display_index, launch.number))
        .collect();
    let view = View {
        phase: timeline.phase.to_string(),
        events,
        tz: i64::from(tz_offset_secs),
        outputs,
    };
    view.render(colour)
}

fn timeline_events(timeline: &AttemptTimeline) -> Vec<&Value> {
    timeline
        .entries
        .iter()
        .filter_map(|entry| entry.event.as_ref())
        .collect()
}

/// The retained stdout captures by the attempt numbers shown in `history` (#500).
pub(crate) fn read_kept_attempts(project_root: &Path, phase: PhaseId) -> BTreeMap<usize, PathBuf> {
    let (timeline, event_order, attempts) = read_input(project_root, phase);
    let events = timeline_events(&timeline);
    attempt_index::launch_captures(&events, &event_order, &attempts)
        .into_iter()
        .map(|(launch, path)| (launch.number, path.clone()))
        .collect()
}

/// Print the kept capture for the launch number shown in `history` (Q2).
/// A number with no kept capture is refused, naming the attempts still kept.
/// The same refusal applies when pruning removes the capture after lookup.
/// Other read errors identify the phase, attempt, capture and underlying error.
pub(crate) fn write_kept_attempt(
    phase: PhaseId,
    attempt: u32,
    kept: &BTreeMap<usize, PathBuf>,
    out: &mut impl std::io::Write,
    notes: &mut impl std::io::Write,
) -> Result<(), CliError> {
    let Some((number, path)) = usize::try_from(attempt)
        .ok()
        .and_then(|number| kept.get_key_value(&number))
    else {
        return Err(no_retained_attempt(
            phase,
            attempt,
            &kept.keys().copied().collect::<Vec<_>>(),
        ));
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let remaining = kept
                .keys()
                .copied()
                .filter(|key| key != number)
                .collect::<Vec<_>>();
            return Err(no_retained_attempt(phase, attempt, &remaining));
        }
        Err(err) => {
            return Err(CliError::Message(format!(
                "could not read phase {phase} attempt {attempt}'s capture {}: {err}",
                path.display()
            )));
        }
    };
    let _ = writeln!(
        notes,
        "== phase {phase}, attempt {attempt}: {} ==",
        path.display()
    );
    let mut collapse = HeartbeatCollapse::default();
    let _ = collapse.feed(&bytes, &mut *out, &mut *notes);
    let _ = collapse.finish(WaitEnd::OutputEnded, out, notes);
    Ok(())
}

fn no_retained_attempt(phase: PhaseId, attempt: u32, kept: &[usize]) -> CliError {
    let phrase = kept_attempts_phrase(kept);
    CliError::Message(format!(
        "phase {phase} has no retained attempt {attempt}; {phrase}. `devflow history {phase}` \
         shows which launch each attempt is"
    ))
}

fn kept_attempts_phrase(kept: &[usize]) -> String {
    match kept {
        [] => {
            return "it keeps none yet (a launch's output is kept when the next launch starts)"
                .into();
        }
        [number] => return format!("it keeps attempt {number}"),
        _ => {}
    }
    let mut items = Vec::new();
    for run in kept.chunk_by(|previous, next| previous.checked_add(1) == Some(*next)) {
        match run {
            [first, _, .., last] => items.push(format!("{first} to {last}")),
            _ => items.extend(run.iter().map(usize::to_string)),
        }
    }
    if let [first] = items.as_slice() {
        return format!("it keeps attempts {first}");
    }
    let (last, leading) = items
        .split_last()
        .expect("kept attempts form at least one run");
    format!("it keeps attempts {} and {last}", leading.join(", "))
}

/// One phase's events, in log order, how to show their times, and which launches'
/// output was kept.
struct View<'a> {
    phase: String,
    events: Vec<&'a Value>,
    tz: i64,
    /// The 1-based launch number for each kept capture, keyed by the launch's event
    /// index. Pruning changes which launches appear here, and their numbers stay put.
    outputs: HashMap<usize, usize>,
}

/// The lines one stage's group prints, with what its header counts.
struct Group {
    key: String,
    launches: usize,
    launch_secs: i64,
    questions: Vec<Asker>,
    /// Each printed event's time and its lines.
    entries: Vec<(i64, Vec<String>)>,
}

/// Who decided a question, as a stage header counts it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asker {
    StandingRule,
    Jev,
    You,
    Agent,
}

/// How a gate ended: when, and the `gate_resolved` details when there is one.
struct Resolution {
    ts: i64,
    by_timer: bool,
    responded_by: Option<String>,
    action: Option<String>,
}

fn name(event: &Value) -> &str {
    event
        .get("event")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
}

fn ts(event: &Value) -> i64 {
    event.get("ts").and_then(Value::as_i64).unwrap_or_default()
}

fn field<'a>(event: &'a Value, key: &str) -> Option<&'a str> {
    event.get(key).and_then(Value::as_str)
}

/// `text` terminal-safe, on one line, cut to `max` characters with `…`.
fn safe(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    let clean = render_gate_context(line, usize::MAX);
    if clean.chars().count() <= max {
        return clean;
    }
    let head: String = clean.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", head.trim_end())
}

/// A stage name as a title: `plan` → `Plan`.
fn title(stage: &str) -> String {
    let clean = safe(stage, 40);
    let mut chars = clean.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Seconds in whole units: `2 h 6 m`, `31 m`, `under a minute`.
pub(crate) fn duration(secs: i64) -> String {
    two_units(secs.max(0)).unwrap_or_else(|| "under a minute".to_string())
}

/// The local day number of unix `ts` at `tz` seconds east of UTC.
pub(crate) fn local_day(ts: i64, tz: i64) -> i64 {
    (ts + tz).div_euclid(86_400)
}

/// The local clock time `HH:MM` of unix `ts` at `tz_offset_secs` east of UTC.
pub(crate) fn local_clock(ts: i64, tz_offset_secs: i64) -> String {
    let secs = (ts + tz_offset_secs).rem_euclid(86_400);
    format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

/// The local date `Dec 8` of unix `ts`.
pub(crate) fn local_date(ts: i64, tz: i64) -> String {
    let (_, month, day) = civil_from_days(local_day(ts, tz));
    let month = usize::try_from(month - 1).unwrap_or_default().min(11);
    format!("{} {day}", MONTHS[month])
}

/// The unix time of a `YYYY-MM-DD HH:MM UTC` text, `None` when it does not parse.
fn parse_utc(text: &str) -> Option<i64> {
    let (date, rest) = text.split_once(' ')?;
    let clock = rest.strip_suffix(" UTC")?;
    let mut parts = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    let (hour, minute) = clock.split_once(':')?;
    let (hour, minute) = (hour.parse::<i64>().ok()?, minute.parse::<i64>().ok()?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    // Howard Hinnant's days_from_civil, the inverse of civil_from_days.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60)
}

/// The text after a gate context's `Answers — … abort: ends the run.` preamble, up to
/// its first clause end: the part that says why the gate fired.
fn context_detail(context: &str) -> String {
    const PREAMBLE_END: &str = "abort: ends the run.";
    let body = context
        .find(PREAMBLE_END)
        .map_or(context, |at| &context[at + PREAMBLE_END.len()..]);
    let body = body.trim_start();
    let end = body.find([';', '\n']).unwrap_or(body.len());
    let end = body[..end].find(". ").map_or(end, |at| at + 1);
    safe(body[..end].trim_end_matches('.'), DETAIL_CHARS)
}

/// Why a `gate_fired` event's gate fired: a fixed phrase for its `gate_kind`, with the
/// reset for a rate limit and the context's detail where the kind alone says too
/// little. An unknown or missing kind shows the context's detail.
fn gate_cause(event: &Value, tz: i64) -> String {
    let context = field(event, "context").unwrap_or_default();
    let fixed = match field(event, "gate_kind") {
        Some("question") => "question for you",
        Some("rate_limit") => return rate_limit_cause(context, ts(event), tz),
        Some("clean_pass") => "validation passed; your sign-off",
        Some("gaps_found") => "verification found gaps",
        Some("reverify_needed") => "verification needs a re-run",
        Some("human_needed") => "verification needs a human check",
        Some("disagreement_over_passed") => "agent failed but GSD says passed",
        Some("disagreement_over_human_needed") => "agent failed but GSD needs a human check",
        Some("reader_failure") => "GSD status could not be read",
        Some("ambiguous_verdict") => "agent verdict unclear",
        Some("failure_cap") => "validation failure limit hit",
        Some("no_gap_closure_plan") => "no gap-closure plan",
        Some("stage_failure") => "stage failed",
        Some("preflight") => "preflight check failed",
        other => {
            let detail = context_detail(context);
            return if detail.is_empty() {
                safe(other.unwrap_or("gate"), 40)
            } else {
                detail
            };
        }
    };
    let detail = context_detail(context);
    match field(event, "gate_kind") {
        Some("stage_failure" | "preflight") if !detail.is_empty() => format!("{fixed}: {detail}"),
        _ => fixed.to_string(),
    }
}

/// `rate limited`, with the reset its context names at the local clock (and date,
/// when it falls on another day than the gate). With no reset named it is `usage
/// limit` (#584 item 2): a utilization stop opens the same gate kind with no limit hit.
fn rate_limit_cause(context: &str, fired: i64, tz: i64) -> String {
    match named_reset(context) {
        Some(reset) if local_day(reset, tz) == local_day(fired, tz) => {
            format!("rate limited, resets {}", local_clock(reset, tz))
        }
        Some(reset) => format!(
            "rate limited, resets {} {}",
            local_date(reset, tz),
            local_clock(reset, tz)
        ),
        None => "usage limit".to_string(),
    }
}

/// A `rate_limit_timer_fired` that answered its gate, or an older one with no outcome;
/// one that failed, or found the operator first, relaunched nothing (re-review 7).
fn timer_answered(event: &Value) -> bool {
    name(event) == "rate_limit_timer_fired"
        && field(event, "outcome").is_none_or(|outcome| outcome == "answered")
}

/// The reset a rate-limit gate's context names after [`RESET_CLAUSE`], as a UTC time.
/// Read only from the text DevFlow wrote before ` Cause: `, so a cause that quotes
/// the clause names no reset (re-review 4).
fn named_reset(context: &str) -> Option<i64> {
    let generated = context.split(" Cause: ").next().unwrap_or(context);
    let at = generated.find(RESET_CLAUSE)?;
    let rest = &generated[at + RESET_CLAUSE.len()..];
    let end = rest.find(" UTC")? + " UTC".len();
    parse_utc(&rest[..end])
}

/// How the plumbing footer names a hidden event: `canary` for a confirmed delivery
/// canary of any agent, else its event name.
fn plumbing_name(event: &str) -> &str {
    if event.ends_with("_delivery_canary_confirmed") {
        "canary"
    } else {
        event
    }
}

impl View<'_> {
    fn gate_id(&self, index: usize) -> Option<&str> {
        field(self.events[index], "gate_id")
    }

    /// Whether some `gate_fired` event fired the gate `gate`.
    fn gate_fired(&self, gate: &str) -> bool {
        self.events
            .iter()
            .any(|event| name(event) == "gate_fired" && field(event, "gate_id") == Some(gate))
    }

    /// Whether the event at `index` prints as part of another event's line: a gate's
    /// question (under its gate line), a question's answer or close (on its question's
    /// line), and a gate's resolution or timer (on its gate line).
    fn folded(&self, index: usize) -> bool {
        let event = self.events[index];
        match name(event) {
            events::QUESTION_ASKED => {
                field(event, "gate_id").is_some_and(|gate| self.gate_fired(gate))
            }
            events::QUESTION_ANSWERED | events::QUESTION_CLOSED => field(event, "question_id")
                .is_some_and(|id| {
                    self.events.iter().any(|asked| {
                        name(asked) == events::QUESTION_ASKED
                            && field(asked, "question_id") == Some(id)
                    })
                }),
            "gate_resolved" | "rate_limit_timer_fired" => {
                field(event, "gate_id").is_some_and(|gate| self.gate_fired(gate))
            }
            _ => false,
        }
    }

    /// The index of the question asked through the gate fired at `index`.
    fn gate_question(&self, index: usize) -> Option<usize> {
        let gate = self.gate_id(index)?;
        self.events.iter().position(|event| {
            name(event) == events::QUESTION_ASKED && field(event, "gate_id") == Some(gate)
        })
    }

    /// `question: <text> → <choice> (<who>)` for the question asked at `index`.
    fn question_line(&self, index: usize) -> String {
        let asked = self.events[index];
        let text = safe(
            field(asked, "question").unwrap_or("(no question text)"),
            QUESTION_CHARS,
        );
        let Some(answer) = self.answer_of(index) else {
            return format!("question: {text} → not answered yet");
        };
        if name(answer) == events::QUESTION_CLOSED {
            let reason = safe(field(answer, "reason").unwrap_or("no reason recorded"), 40);
            return format!("question: {text} → closed ({})", reason.replace('_', " "));
        }
        let choice = match answer.get("answer") {
            Some(chosen) if chosen.get("option_id").is_some() => {
                let id = field(chosen, "option_id").unwrap_or_default();
                let label = asked
                    .get("options")
                    .and_then(Value::as_array)
                    .and_then(|options| {
                        options
                            .iter()
                            .find(|option| field(option, "id") == Some(id))
                            .and_then(|option| field(option, "label"))
                    })
                    .unwrap_or(id);
                safe(label, LABEL_CHARS)
            }
            Some(chosen) if chosen.get("text").is_some() => {
                format!(
                    "\"{}\"",
                    safe(field(chosen, "text").unwrap_or_default(), LABEL_CHARS)
                )
            }
            _ => "an answer DevFlow cannot read".to_string(),
        };
        format!("question: {text} → {choice} ({})", self.who(index, answer))
    }

    /// Who decided the question asked at `index`, in plain words: `you`, `Jev 96%, needs
    /// 92%`, `standing rule <name>` or `agent <name>`.
    fn who(&self, index: usize, answer: &Value) -> String {
        let asked = self.events[index];
        let by = field(answer, "answered_by").unwrap_or_default();
        match self.asker(index) {
            Asker::StandingRule => {
                let rule = by.strip_prefix("rule:").map(str::to_string).or_else(|| {
                    asked
                        .get(events::STANDING_ANSWER_KEY)
                        .and_then(|rule| field(rule, "name"))
                        .map(str::to_string)
                });
                match rule {
                    Some(rule) => format!("standing rule {}", safe(&rule, 40)),
                    None => "standing rule".to_string(),
                }
            }
            Asker::Jev => {
                let scored = events::auto_answer_object(asked);
                let percent = |key: &str| {
                    scored
                        .and_then(|scored| scored.get(key))
                        .and_then(Value::as_f64)
                        .map(|share| format!("{:.0}%", share * 100.0))
                };
                match (percent("top_probability"), percent("threshold")) {
                    (Some(top), Some(needs)) => format!("Jev {top}, needs {needs}"),
                    (Some(top), None) => format!("Jev {top}"),
                    _ => "Jev".to_string(),
                }
            }
            Asker::Agent => format!("agent {}", safe(by.trim_start_matches("agent:"), 40)),
            Asker::You => "you".to_string(),
        }
    }

    /// The label of the launch at `index`, read from the events since the launch
    /// before it: a relaunch after a rate limit, a reviews replan (a Plan launch after
    /// the run's `--until plan` halt, which only `resume --reviews` relaunches as Plan),
    /// a send-back from Validate, a relaunch after a gate answer, or a relaunch of the
    /// same stage; otherwise the stage alone.
    fn launch_label(&self, index: usize) -> String {
        let stage_key = field(self.events[index], "stage").unwrap_or(RUN_GROUP);
        let stage = title(stage_key);
        let previous = self.events[..index]
            .iter()
            .rposition(|event| name(event) == "stage_launched");
        let between = &self.events[previous.map_or(0, |at| at + 1)..index];
        let any = |test: &dyn Fn(&Value) -> bool| between.iter().any(|event| test(event));
        let resolved_with = |event: &Value, action: &str| {
            name(event) == "gate_resolved" && field(event, "action") == Some(action)
        };
        // #584 item 2, re-reviews 2 and 3: a rate-limit-kind gate is a rate limit only
        // when it named a reset (its timer, or the reset clause [`rate_limit_cause`]
        // reads); otherwise, as for the utilization stop, a usage limit.
        // The last resolution in the window is the one this launch follows (re-review 5).
        if let Some(resolved) = between.iter().rfind(|event| {
            resolved_with(event, "relaunch") && field(event, "gate_kind") == Some("rate_limit")
        }) {
            // The gate this answer resolved, by its id: a rate limit when its timer fired or
            // its own context named a reset, read as [`rate_limit_cause`] reads it.
            let gate_id = field(resolved, "gate_id");
            let same_gate = |event: &Value| gate_id.is_some() && field(event, "gate_id") == gate_id;
            let timer_fired =
                any(&|event| name(event) == "rate_limit_timer_fired" && same_gate(event));
            let reset_named = self.events[..index].iter().any(|event| {
                name(event) == "gate_fired"
                    && same_gate(event)
                    && field(event, "context").and_then(named_reset).is_some()
            });
            let cause = if timer_fired || reset_named {
                "rate limit"
            } else {
                "usage limit"
            };
            return format!("{stage}, relaunch after {cause}");
        }
        // A timer that answered its gate (or an older event with no outcome); one that
        // failed, or found the operator first, relaunched nothing (re-review 6).
        if any(&|event| timer_answered(event) && !self.answer_set_aside(event)) {
            return format!("{stage}, relaunch after rate limit");
        }
        let moved = any(&|event| name(event) == "transition");
        if stage_key == "plan"
            && !moved
            && any(&|event| {
                name(event) == "workflow_finished"
                    && field(event, "reason") == Some("stopped_at")
                    && field(event, "stage") == Some("plan")
            })
        {
            return format!("{stage}, reviews replan");
        }
        if let Some(back) = between.iter().find(|event| name(event) == "loop_back") {
            let from = field(back, "from").map_or_else(|| "Validate".to_string(), title);
            return format!("{stage}, sent back from {from}");
        }
        if any(&|event| resolved_with(event, "relaunch")) {
            return format!("{stage}, relaunch after gate answer");
        }
        let same_stage =
            previous.is_some_and(|at| field(self.events[at], "stage") == Some(stage_key));
        if !moved && same_stage {
            return format!("{stage}, relaunch");
        }
        stage
    }

    /// Whether a stop set the answer `timer` wrote aside before the waiter claimed it:
    /// a `gate_answer_quarantined` for the same gate, after `timer`, for a closed gate
    /// (re-reviews 8 and 9). A quarantine for another reason, or before the timer's
    /// answer, is another publication's.
    fn answer_set_aside(&self, timer: &Value) -> bool {
        let Some(gate) = field(timer, "gate_id") else {
            return false;
        };
        let Some(at) = self
            .events
            .iter()
            .position(|event| std::ptr::eq(*event, timer))
        else {
            return false;
        };
        self.events[at + 1..].iter().any(|event| {
            name(event) == "gate_answer_quarantined"
                && field(event, "gate_id") == Some(gate)
                && field(event, "reason") == Some("gate_closed")
        })
    }

    /// How the gate fired at `index` ended: the first later event that resolves it.
    fn resolution(&self, index: usize) -> Option<Resolution> {
        let gate = self.gate_id(index)?;
        // Re-review 8: an answer a stop set aside before the waiter claimed it relaunched
        // nothing, so the timer that wrote it neither ended the wait nor answered.
        let timer = |event: &Value| timer_answered(event) && !self.answer_set_aside(event);
        let resolving = |event: &&Value| {
            field(event, "gate_id") == Some(gate)
                && (matches!(
                    name(event),
                    "gate_resolved"
                        | "gate_claimed_answer_removed"
                        | events::QUESTION_ANSWERED
                        | events::QUESTION_CLOSED
                        | "gate_reaped"
                        | "gate_timeout"
                ) || timer(event))
        };
        let later = &self.events[index + 1..];
        let first = later.iter().copied().find(resolving)?;
        let resolved = later
            .iter()
            .find(|event| name(event) == "gate_resolved" && field(event, "gate_id") == Some(gate));
        // Re-review 7: a timer that failed, or found the operator first, neither ended
        // the wait nor answered the gate.
        let by_timer = later.iter().any(|event| {
            field(event, "gate_id") == Some(gate)
                && (timer(event)
                    || field(event, "responded_by") == Some("devflow-rate-limit-timer"))
        });
        Some(Resolution {
            ts: ts(first),
            by_timer,
            responded_by: resolved
                .and_then(|e| field(e, "responded_by"))
                .map(String::from),
            action: resolved.and_then(|e| field(e, "action")).map(String::from),
        })
    }

    /// `(waited 31 m)`, with who answered a gate that is not a question and what they
    /// chose.
    fn wait_text(&self, index: usize) -> String {
        let fired = ts(self.events[index]);
        let Some(end) = self.resolution(index) else {
            return "(not answered)".to_string();
        };
        let waited = format!("waited {}", duration(end.ts - fired));
        if field(self.events[index], "gate_kind") == Some("question") {
            return format!("({waited})");
        }
        if end.by_timer {
            return format!(
                "({waited}; relaunched by the rate-limit timer at {})",
                local_clock(end.ts, self.tz)
            );
        }
        match end.action.as_deref() {
            Some(action) => {
                let who = match end.responded_by.as_deref() {
                    Some(by) if by.starts_with("agent:") => safe(by, 40),
                    _ => "you".to_string(),
                };
                format!(
                    "({waited}; {who} chose {})",
                    safe(&action.replace('_', " "), 40)
                )
            }
            None => format!("({waited})"),
        }
    }

    /// The index of the event that ends the launch at `launch`: the next launch,
    /// transition, finish, abort or loop back, or a gate that is not a question (the
    /// agent has exited when one fires); `None` while it runs.
    fn launch_end(&self, launch: usize) -> Option<usize> {
        self.events
            .iter()
            .enumerate()
            .skip(launch + 1)
            .find(|(_, event)| {
                matches!(
                    name(event),
                    "stage_launched"
                        | "transition"
                        | "workflow_finished"
                        | "workflow_aborted"
                        | "loop_back"
                ) || (name(event) == "gate_fired" && field(event, "gate_kind") != Some("question"))
            })
            .map(|(index, _)| index)
    }

    fn last_ts(&self) -> i64 {
        self.events.last().map_or(0, |event| ts(event))
    }

    /// Who decided the question asked at `index`.
    fn asker(&self, index: usize) -> Asker {
        let asked = self.events[index];
        let answered = self.answer_of(index);
        let policy = answered.and_then(|event| field(event, "policy"));
        let by = answered
            .and_then(|event| field(event, "answered_by"))
            .unwrap_or_default();
        match policy {
            Some(events::ANSWERING_POLICY_STANDING_ANSWER) => Asker::StandingRule,
            Some(events::ANSWERING_POLICY_AUTO_ANSWER | events::LEGACY_ANSWERING_POLICY) => {
                Asker::Jev
            }
            _ if by.starts_with("agent:") => Asker::Agent,
            _ if answered.is_none() && asked.get(events::STANDING_ANSWER_KEY).is_some() => {
                Asker::StandingRule
            }
            _ => Asker::You,
        }
    }

    /// The first `question_answered` or `question_closed` of the question asked at
    /// `index`.
    fn answer_of(&self, index: usize) -> Option<&Value> {
        let id = field(self.events[index], "question_id")?;
        self.events.iter().skip(index).copied().find(|event| {
            matches!(
                name(event),
                events::QUESTION_ANSWERED | events::QUESTION_CLOSED
            ) && field(event, "question_id") == Some(id)
        })
    }

    /// The title line: when the run started, how it ended (or its last event) and how
    /// long it took, painted by that end.
    fn title_line(&self, colour: bool) -> (String, i64) {
        let start = self
            .events
            .iter()
            .find(|event| name(event) == "workflow_started")
            .map_or_else(|| ts(self.events[0]), |event| ts(event));
        let last_launch = self
            .events
            .iter()
            .rposition(|event| name(event) == "stage_launched");
        let end = self
            .events
            .iter()
            .enumerate()
            .rev()
            .find(|(_, event)| matches!(name(event), "workflow_finished" | "workflow_aborted"))
            .filter(|(index, _)| last_launch.is_none_or(|launch| *index > launch));
        let (word, look, at) = match end {
            Some((_, event)) if name(event) == "workflow_aborted" => {
                ("aborted".to_string(), RunLook::Failed, ts(event))
            }
            Some((_, event)) => {
                let stage = field(event, "stage").map(title).unwrap_or_default();
                match field(event, "reason") {
                    Some("stopped_at") => {
                        (format!("halted after {stage}"), RunLook::Stopped, ts(event))
                    }
                    Some("paused") => {
                        (format!("paused after {stage}"), RunLook::Stopped, ts(event))
                    }
                    _ => ("finished".to_string(), RunLook::Finished, ts(event)),
                }
            }
            None => ("last event".to_string(), RunLook::Running, self.last_ts()),
        };
        let line = format!(
            "phase {} — started {} {} · {word} {} {} ({})",
            self.phase,
            local_date(start, self.tz),
            local_clock(start, self.tz),
            local_date(at, self.tz),
            local_clock(at, self.tz),
            duration(at - start)
        );
        (paint(look, &line, colour), local_day(start, self.tz))
    }

    fn render(&self, colour: bool) -> Vec<String> {
        let (title_line, start_day) = self.title_line(colour);
        let mut groups: Vec<Group> = Vec::new();
        let mut open_launch: Option<(usize, Option<usize>)> = None;
        let mut launch_stage: Option<&str> = None;
        let mut hidden: Vec<&str> = Vec::new();
        let mut pending_questions: Vec<(String, Asker)> = Vec::new();
        for (index, event) in self.events.iter().enumerate() {
            if open_launch.is_some_and(|(_, end)| end.is_some_and(|end| end < index)) {
                open_launch = None;
            }
            if PLUMBING_EVENTS.contains(&name(event)) {
                hidden.push(plumbing_name(name(event)));
                continue;
            }
            if self.folded(index) {
                if name(event) == events::QUESTION_ASKED {
                    // A gate's question prints under its gate line; it counts here.
                    let key = field(event, "stage").unwrap_or(RUN_GROUP);
                    pending_questions.push((key.to_string(), self.asker(index)));
                }
                continue;
            }
            let key = match name(event) {
                "workflow_started" => continue,
                "transition" | "loop_back" => field(event, "from").unwrap_or(RUN_GROUP),
                _ => field(event, "stage")
                    .or(match name(event) {
                        "workflow_finished" | "workflow_aborted" => launch_stage,
                        _ => None,
                    })
                    .unwrap_or(RUN_GROUP),
            }
            .to_string();
            let closes =
                open_launch.and_then(|(launch, end)| (end == Some(index)).then_some(launch));
            let group = match groups.iter().position(|group| group.key == key) {
                Some(at) => &mut groups[at],
                None => {
                    groups.push(Group {
                        key: key.clone(),
                        launches: 0,
                        launch_secs: 0,
                        questions: Vec::new(),
                        entries: Vec::new(),
                    });
                    groups.last_mut().expect("just pushed")
                }
            };
            let mut text: Vec<String> = Vec::new();
            match name(event) {
                "stage_launched" => {
                    let end = self.launch_end(index);
                    let end_ts = end.map_or_else(|| self.last_ts(), |end| ts(self.events[end]));
                    group.launches += 1;
                    group.launch_secs += end_ts - ts(event);
                    open_launch = Some((index, end));
                    launch_stage = field(event, "stage");
                    let output = self
                        .outputs
                        .get(&index)
                        .map_or_else(String::new, |attempt| {
                            format!(
                                " · output: devflow logs --phase {} --attempt {attempt}",
                                self.phase
                            )
                        });
                    text.push(format!("launched: {}{output}", self.launch_label(index)));
                }
                "gate_fired" => {
                    text.push(format!(
                        "gate: {} {}",
                        gate_cause(event, self.tz),
                        self.wait_text(index)
                    ));
                    if let Some(asked) = self.gate_question(index) {
                        text.push(self.question_line(asked));
                    }
                }
                events::QUESTION_ASKED => {
                    group.questions.push(self.asker(index));
                    text.push(self.question_line(index));
                }
                "workflow_finished" => {
                    let suffix = match field(event, "reason") {
                        Some("finished") => " · run finished",
                        Some("paused") => " · run paused",
                        _ => "",
                    };
                    text.push(match closes {
                        Some(launch) => format!(
                            "{} finished ({}){suffix}",
                            title(&key),
                            duration(ts(event) - ts(self.events[launch]))
                        ),
                        None => format!("{} finished{suffix}", title(&key)),
                    });
                }
                "transition" => {
                    if let Some(launch) = closes {
                        text.push(format!(
                            "{} finished ({})",
                            title(&key),
                            duration(ts(event) - ts(self.events[launch]))
                        ));
                    }
                }
                "workflow_aborted" => text.push(format!(
                    "run aborted: {}",
                    safe(
                        field(event, "reason").unwrap_or("no reason recorded"),
                        DETAIL_CHARS
                    )
                )),
                "loop_back" => text.push(format!(
                    "sent back from {} ({})",
                    title(&key),
                    safe(field(event, "fix").unwrap_or("no fix recorded"), 40)
                )),
                _ => text.push(safe(&events::describe(event), DETAIL_CHARS)),
            }
            if !text.is_empty() {
                group.entries.push((ts(event), text));
            }
        }
        for (key, asker) in pending_questions {
            if let Some(group) = groups.iter_mut().find(|group| group.key == key) {
                group.questions.push(asker);
            }
        }
        // The `run` group, of events with no stage, prints after the stages.
        groups.sort_by_key(|group| group.key == RUN_GROUP);
        let mut lines = vec![title_line];
        for group in groups.iter().filter(|group| !group.entries.is_empty()) {
            lines.push(String::new());
            lines.push(header(group));
            lines.extend(self.group_lines(group, start_day));
            if !group.questions.is_empty() {
                lines.push(format!("  question details: devflow ledger {}", self.phase));
            }
        }
        if !hidden.is_empty() {
            let mut names: Vec<&str> = Vec::new();
            for plumbing in PLUMBING_EVENTS.iter().map(|name| plumbing_name(name)) {
                if hidden.contains(&plumbing) && !names.contains(&plumbing) {
                    names.push(plumbing);
                }
            }
            lines.push(format!(
                "(plumbing hidden: {} — show with --verbose)",
                names.join(", ")
            ));
        }
        lines
    }

    /// A group's event lines at the local clock: a line gets its date when its day is
    /// not the one before it in the group (the run's start day for the first), and a
    /// second line of the same event is indented under the first's text.
    fn group_lines(&self, group: &Group, start_day: i64) -> Vec<String> {
        let mut lines = Vec::new();
        let mut last_day = start_day;
        for (at, text) in &group.entries {
            let day = local_day(*at, self.tz);
            let clock = if day == last_day {
                local_clock(*at, self.tz)
            } else {
                format!("{} {}", local_date(*at, self.tz), local_clock(*at, self.tz))
            };
            last_day = day;
            let pad = " ".repeat(clock.chars().count());
            for (number, line) in text.iter().enumerate() {
                let shown = if number == 0 { &clock } else { &pad };
                lines.push(format!("  {shown}  {line}"));
            }
        }
        lines
    }
}

/// A stage group's header: `Plan — 2 launches, 3 h 33 m, 5 questions (1 standing rule,
/// 2 Jev, 2 to you)`; the `run` group, with no launch, is its name alone.
fn header(group: &Group) -> String {
    let mut parts = Vec::new();
    if group.launches > 0 {
        let plural = if group.launches == 1 { "" } else { "es" };
        parts.push(format!("{} launch{plural}", group.launches));
        parts.push(duration(group.launch_secs));
    }
    if !group.questions.is_empty() {
        let count = |asker: Asker| group.questions.iter().filter(|q| **q == asker).count();
        let by: Vec<String> = [
            (Asker::StandingRule, "standing rule"),
            (Asker::Jev, "Jev"),
            (Asker::You, "to you"),
            (Asker::Agent, "by an agent"),
        ]
        .iter()
        .filter(|(asker, _)| count(*asker) > 0)
        .map(|(asker, words)| format!("{} {words}", count(*asker)))
        .collect();
        let plural = if group.questions.len() == 1 { "" } else { "s" };
        parts.push(format!(
            "{} question{plural} ({})",
            group.questions.len(),
            by.join(", ")
        ));
    }
    let name = if group.key == RUN_GROUP {
        RUN_GROUP.to_string()
    } else {
        title(&group.key)
    };
    if parts.is_empty() {
        name
    } else {
        format!("{name} — {}", parts.join(", "))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::history::AttemptEntry;
    use devflow_core::phase_id::PhaseId;

    /// 2026-12-09 00:00 UTC.
    const DAY: i64 = 1_796_774_400;

    /// A timeline of phase 7 holding `events`, each given the envelope.
    fn timeline(events: &[serde_json::Value]) -> AttemptTimeline {
        let entries = events
            .iter()
            .map(|event| {
                let mut event = event.clone();
                event["v"] = 1.into();
                event["phase"] = 7.into();
                AttemptEntry {
                    timestamp: event["ts"].as_u64().unwrap(),
                    event: Some(event),
                    capture_files: Vec::new(),
                    review_files: Vec::new(),
                }
            })
            .collect();
        AttemptTimeline {
            phase: PhaseId::new(7),
            entries,
        }
    }

    fn render(events: &[serde_json::Value], offset: i32) -> Vec<String> {
        let event_order: Vec<_> = (0..events.len()).collect();
        render_history(&timeline(events), &event_order, &[], false, offset, false)
    }

    fn launched(ts: i64, stage: &str) -> serde_json::Value {
        serde_json::json!({"ts": ts, "event": "stage_launched", "stage": stage,
            "agent": "claude", "launch": "stream", "runner_pid": 1})
    }

    fn started(ts: i64) -> serde_json::Value {
        serde_json::json!({"ts": ts, "event": "workflow_started", "agent": "claude",
            "mode": "supervise"})
    }

    /// A question gate `gate` fired at `ts` with its question `question`, answered
    /// by the operator `waited` seconds later.
    fn question_gate(
        ts: i64,
        stage: &str,
        gate: &str,
        question: &str,
        waited: i64,
    ) -> Vec<serde_json::Value> {
        vec![
            serde_json::json!({"ts": ts, "event": "gate_fired", "stage": stage,
                "unexpected": false, "context": "How should X be handled?",
                "gate_kind": "question", "gate_id": gate}),
            serde_json::json!({"ts": ts, "event": "question_asked", "stage": stage,
                "question_id": question, "gate_id": gate, "kind": "decision",
                "question": "How should X be handled?",
                "options": [{"id": "n", "label": "Narrow"}, {"id": "w", "label": "Widen"}],
                "recommended": "w"}),
            serde_json::json!({"ts": ts + waited, "event": "question_answered",
                "stage": stage, "question_id": question, "gate_id": gate,
                "answer": {"option_id": "n"}, "policy": "operator_via_gate",
                "answered_by": "denniyahh"}),
            serde_json::json!({"ts": ts + waited, "event": "gate_claimed_answer_removed",
                "stage": stage, "gate_id": gate, "approved": true, "note": null,
                "responded_by": "denniyahh"}),
        ]
    }

    /// An auto-answered question at `ts`: Jev chose `a` at 96%, needing 92%.
    fn jev_question(ts: i64, stage: &str, question: &str) -> Vec<serde_json::Value> {
        vec![
            serde_json::json!({"ts": ts, "event": "question_asked", "stage": stage,
                "question_id": question, "kind": "decision", "question": "Stay additive?",
                "options": [{"id": "a", "label": "Stay additive"}, {"id": "b", "label": "Break"}],
                "recommended": "a",
                "auto_answer": {"outcome": "decided", "top_option": "a",
                    "top_probability": 0.96, "threshold": 0.92}}),
            serde_json::json!({"ts": ts, "event": "question_answered", "stage": stage,
                "question_id": question, "answer": {"option_id": "a"},
                "policy": "auto_answer", "answered_by": "auto:jev"}),
        ]
    }

    fn finished(ts: i64, stage: &str) -> serde_json::Value {
        serde_json::json!({"ts": ts, "event": "workflow_finished", "reason": "stopped_at",
            "stage": stage})
    }

    #[test]
    fn events_group_under_a_stage_header() {
        let mut events = vec![started(DAY), launched(DAY + 10, "plan")];
        events.extend(jev_question(DAY + 70, "plan", "q1"));
        events.extend(question_gate(DAY + 600, "plan", "g1", "q2", 1860));
        events.push(finished(DAY + 3610, "plan"));
        events.push(launched(DAY + 7210, "plan"));
        events.push(finished(DAY + 9010, "plan"));
        let lines = render(&events, 0);
        let header = "Plan — 2 launches, 1 h 30 m, 2 questions (1 Jev, 1 to you)";
        let at = lines
            .iter()
            .position(|line| line == header)
            .unwrap_or_else(|| panic!("no stage header {header:?}:\n{}", lines.join("\n")));
        let first_launch = lines
            .iter()
            .position(|line| line.contains("launched:"))
            .unwrap_or_else(|| panic!("no launch line:\n{}", lines.join("\n")));
        assert!(
            at < first_launch,
            "the header comes first:\n{}",
            lines.join("\n")
        );
    }

    /// #584 item 2 re-reviews 1 and 2: a rate_limit-kind gate whose context names no
    /// reset (the utilization stop, where no limit was hit) reads as a usage limit, not
    /// as a rate limit, on its gate line and on the launch its approval relaunches. The
    /// gates of `a_rate_limit_gate_fired_line_names_its_cause` and the launch-label
    /// test, with a reset, still name the rate limit.
    #[test]
    fn a_rate_limit_kind_gate_without_a_reset_reads_as_a_usage_limit() {
        let gate_at = DAY + 3600;
        let events = vec![
            started(DAY),
            launched(DAY + 10, "plan"),
            // Re-reviews 3 and 4: an earlier gate in the same window that named a reset
            // does not label a later gate's relaunch; the label reads the resolved gate
            // by its id.
            serde_json::json!({"ts": DAY + 20, "event": "gate_fired", "stage": "plan",
                "unexpected": true, "gate_kind": "rate_limit", "gate_id": "g7",
                "context": "rate limited; the limit resets at 2026-12-09 03:20 UTC"}),
            // Re-review 5: g7 was answered too, earlier; the launch follows the last
            // resolution (g8's), and g7's timer is not g8's.
            serde_json::json!({"ts": DAY + 30, "event": "rate_limit_timer_fired",
                "stage": "plan", "gate_id": "g7", "outcome": "failed"}),
            serde_json::json!({"ts": DAY + 40, "event": "gate_resolved",
                "stage": "plan", "gate_id": "g7", "gate_kind": "rate_limit",
                "approved": true, "action": "relaunch", "responded_by": "denniyahh",
                "route": "relaunch_now"}),
            serde_json::json!({"ts": gate_at, "event": "gate_fired", "stage": "code",
                "unexpected": true, "gate_kind": "rate_limit", "gate_id": "g8",
                "context": "[never-silent] Utilization reached rotate_at_utilization (0.95 >= \
                    0.90) and every fallback member was refused. Cause: the agent said \
                    the limit resets at 2026-12-09 03:20 UTC"}),
            serde_json::json!({"ts": gate_at + 600, "event": "gate_resolved",
                "stage": "code", "gate_id": "g8", "gate_kind": "rate_limit",
                "approved": true, "action": "relaunch", "responded_by": "denniyahh",
                "route": "relaunch_now"}),
            launched(gate_at + 600, "code"),
        ];
        let lines = render(&events, 0);
        let text = lines.join("\n");
        assert!(
            lines.iter().any(|line| line.contains("gate: usage limit")),
            "{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.ends_with("  launched: Code, relaunch after usage limit")),
            "{text}"
        );
        assert!(!text.contains("relaunch after rate limit"), "{text}");
        assert!(
            lines.iter().any(|line| line.contains("gate: rate limited")),
            "control: the earlier gate with a reset is a rate limit:\n{text}"
        );
    }

    /// Re-reviews 6 and 7: a rate-limit timer relaunches the stage only when it
    /// answered its gate (or, in an older log, named no outcome). One that failed, or
    /// found the operator first, labels no relaunch and does not end the gate's wait,
    /// and an operator's abort after it reads as the operator's. The answered and
    /// outcome-less cases are the positive controls, with no `gate_resolved` in the
    /// window, so the timer fallback alone labels them.
    #[test]
    fn a_failed_rate_limit_timer_labels_no_relaunch() {
        let fired = serde_json::json!({"ts": DAY + 20, "event": "gate_fired",
            "stage": "plan", "unexpected": true, "gate_kind": "rate_limit", "gate_id": "g5",
            "context": "rate limited; the limit resets at 2026-12-09 03:20 UTC"});
        let timer = |outcome: Option<&str>| {
            let mut event = serde_json::json!({"ts": DAY + 60,
                "event": "rate_limit_timer_fired", "stage": "plan", "gate_id": "g5"});
            if let Some(outcome) = outcome {
                event["outcome"] = serde_json::json!(outcome);
            }
            event
        };
        for (outcome, relaunched) in [
            (Some("answered"), true),
            (None, true),
            (Some("failed"), false),
            (Some("operator_answered_first"), false),
        ] {
            let events = vec![
                started(DAY),
                launched(DAY + 10, "plan"),
                fired.clone(),
                timer(outcome),
                launched(DAY + 80, "plan"),
            ];
            let text = render(&events, 0).join("\n");
            assert_eq!(
                text.contains("launched: Plan, relaunch after rate limit"),
                relaunched,
                "{outcome:?}: {text}"
            );
            assert_eq!(
                text.contains("relaunched by the rate-limit timer"),
                relaunched,
                "{outcome:?}: {text}"
            );
            if !relaunched {
                assert!(text.contains("(not answered)"), "{outcome:?}: {text}");
            }
        }
        // The operator aborted after the timer found them first: their answer, not the
        // timer's.
        let events = vec![
            started(DAY),
            launched(DAY + 10, "plan"),
            fired,
            timer(Some("operator_answered_first")),
            serde_json::json!({"ts": DAY + 260, "event": "gate_resolved", "stage": "plan",
                "gate_id": "g5", "gate_kind": "rate_limit", "approved": false,
                "action": "abort", "responded_by": "denniyahh"}),
        ];
        let text = render(&events, 0).join("\n");
        assert!(
            !text.contains("relaunched by the rate-limit timer"),
            "{text}"
        );
        // The wait runs to the operator's answer (4 m), not to the timer's attempt.
        assert!(text.contains("(waited 4 m; you chose abort)"), "{text}");

        // The timer answered, but a stop set the answer aside before the waiter
        // claimed it: no relaunch, and the gate was not answered.
        let events = vec![
            started(DAY),
            launched(DAY + 10, "plan"),
            serde_json::json!({"ts": DAY + 20, "event": "gate_fired",
                "stage": "plan", "unexpected": true, "gate_kind": "rate_limit", "gate_id": "g5",
                "context": "rate limited; the limit resets at 2026-12-09 03:20 UTC"}),
            timer(Some("answered")),
            serde_json::json!({"ts": DAY + 70, "event": "gate_answer_quarantined",
                "stage": "plan", "gate_id": "g5", "reason": "gate_closed"}),
            launched(DAY + 400, "plan"),
        ];
        let text = render(&events, 0).join("\n");
        assert!(!text.contains("relaunch after rate limit"), "{text}");
        assert!(
            !text.contains("relaunched by the rate-limit timer"),
            "{text}"
        );
        assert!(text.contains("(not answered)"), "{text}");

        // Controls, each excluded by one guard alone: a closed-gate set-aside before the
        // timer answered (another publication's), an unparsable file quarantined after
        // it (not the timer's answer), and another gate's set-aside. The timer's
        // relaunch stands in all three.
        for (quarantine_ts, gate, reason) in [
            (DAY + 30, "g5", "gate_closed"),
            (DAY + 70, "g5", "unparsable"),
            (DAY + 70, "g6", "gate_closed"),
        ] {
            let quarantine = serde_json::json!({"ts": quarantine_ts,
                "event": "gate_answer_quarantined", "stage": "plan", "gate_id": gate,
                "reason": reason});
            let mut events = vec![
                started(DAY),
                launched(DAY + 10, "plan"),
                serde_json::json!({"ts": DAY + 20, "event": "gate_fired",
                    "stage": "plan", "unexpected": true, "gate_kind": "rate_limit",
                    "gate_id": "g5",
                    "context": "rate limited; the limit resets at 2026-12-09 03:20 UTC"}),
                timer(Some("answered")),
                launched(DAY + 80, "plan"),
            ];
            let at = if quarantine_ts < DAY + 60 { 3 } else { 4 };
            events.insert(at, quarantine);
            let text = render(&events, 0).join("\n");
            assert!(
                text.contains("launched: Plan, relaunch after rate limit"),
                "{gate} {reason}: {text}"
            );
            assert!(
                text.contains("relaunched by the rate-limit timer"),
                "{gate} {reason}: {text}"
            );
        }
    }

    #[test]
    fn a_rate_limit_gate_fired_line_names_its_cause() {
        let gate_at = DAY + 3600;
        let events = vec![
            started(DAY),
            launched(DAY + 10, "code"),
            serde_json::json!({"ts": gate_at, "event": "gate_fired", "stage": "code",
                "unexpected": true, "gate_kind": "rate_limit", "gate_id": "g9",
                "context": "[never-silent] Answers — approve: relaunches the code stage now; \
                    abort: ends the run. stage code failed: rate limited with no usable \
                    fallback; the limit resets at 2026-12-09 03:20 UTC, in 2 h 20 m."}),
            serde_json::json!({"ts": gate_at + 8460, "event": "rate_limit_timer_fired",
                "stage": "code", "gate_id": "g9", "outcome": "answered"}),
            serde_json::json!({"ts": gate_at + 8460, "event": "gate_resolved",
                "stage": "code", "gate_id": "g9", "gate_kind": "rate_limit",
                "approved": true, "action": "relaunch",
                "responded_by": "devflow-rate-limit-timer", "route": "relaunch_now"}),
            launched(gate_at + 8460, "code"),
        ];
        let lines = render(&events, 0);
        let text = lines.join("\n");
        assert!(
            lines
                .iter()
                .any(|line| line.contains("gate: rate limited, resets 03:20")),
            "the gate line names the rate limit and its reset:\n{text}"
        );
        assert!(
            !text.contains("gate_fired"),
            "no bare gate_fired line:\n{text}"
        );
    }

    #[test]
    fn times_are_local_clock_with_durations() {
        let launch_at = DAY + 72 * 60; // 01:12 UTC
        let mut events = vec![started(launch_at - 5), launched(launch_at, "plan")];
        events.extend(question_gate(launch_at + 600, "plan", "g1", "q1", 31 * 60));
        let lines = render(&events, 3600);
        let text = lines.join("\n");
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("  02:12  launched: Plan")),
            "01:12 UTC shows as 02:12 at +01:00:\n{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("gate: question for you (waited 31 m)")),
            "the gate line says how long it waited:\n{text}"
        );
        assert!(!text.contains("17967"), "no epoch seconds:\n{text}");
    }

    /// A question a standing rule answered at `ts`.
    fn rule_question(ts: i64, stage: &str, question: &str) -> Vec<serde_json::Value> {
        vec![
            serde_json::json!({"ts": ts, "event": "question_asked", "stage": stage,
                "question_id": question, "kind": "decision", "question": "Research first?",
                "options": [{"id": "r", "label": "Research first"}, {"id": "s", "label": "Skip"}],
                "recommended": "r",
                "standing_answer": {"name": "research-first", "option_id": "r"}}),
            serde_json::json!({"ts": ts, "event": "question_answered", "stage": stage,
                "question_id": question, "answer": {"option_id": "r"},
                "policy": "standing_answer", "answered_by": "rule:research-first"}),
        ]
    }

    #[test]
    fn a_question_is_one_line_pointing_to_the_ledger() {
        let mut events = vec![started(DAY), launched(DAY + 10, "plan")];
        events.extend(rule_question(DAY + 60, "plan", "q0"));
        events.extend(jev_question(DAY + 120, "plan", "q1"));
        events.extend(question_gate(DAY + 600, "plan", "g1", "q2", 1860));
        events.push(finished(DAY + 3610, "plan"));
        let lines = render(&events, 0);
        let text = lines.join("\n");
        for expected in [
            "  00:01  question: Research first? → Research first (standing rule research-first)",
            "  00:02  question: Stay additive? → Stay additive (Jev 96%, needs 92%)",
            "  00:10  gate: question for you (waited 31 m)",
            "         question: How should X be handled? → Narrow (you)",
            "  question details: devflow ledger 7",
        ] {
            assert!(
                lines.iter().any(|line| line == expected),
                "missing {expected:?}:\n{text}"
            );
        }
        assert!(
            !text.contains("question_asked") && !text.contains("question_answered"),
            "a question's events are its one line:\n{text}"
        );
    }

    #[test]
    fn a_relaunch_after_a_rate_limit_is_labelled() {
        let gate_at = DAY + 3600;
        let events = vec![
            started(DAY),
            launched(DAY + 10, "plan"),
            finished(DAY + 600, "plan"),
            launched(DAY + 1200, "plan"),
            serde_json::json!({"ts": DAY + 1800, "event": "transition", "from": "plan",
                "to": "code"}),
            launched(DAY + 1800, "code"),
            serde_json::json!({"ts": gate_at, "event": "gate_fired", "stage": "code",
                "unexpected": true, "gate_kind": "rate_limit", "gate_id": "g9",
                "context": "[never-silent] Answers — approve: relaunches the code stage now on \
                    the same agent, into the same limit until it resets; abort: ends the run. \
                    stage code failed: rate limited with no usable fallback; once this waiting \
                    runner has ended, `devflow resume --phase 51` relaunches the stage; the \
                    limit resets at 2026-12-09 03:20 UTC. Cause: rate limited until \
                    1797481200"}),
            serde_json::json!({"ts": gate_at + 600, "event": "gate_resolved",
                "stage": "code", "gate_id": "g9", "gate_kind": "rate_limit",
                "approved": true, "action": "relaunch", "responded_by": "denniyahh",
                "route": "relaunch_now"}),
            launched(gate_at + 600, "code"),
        ];
        let lines = render(&events, 0);
        let text = lines.join("\n");
        for expected in [
            "launched: Plan",
            "launched: Plan, reviews replan",
            "launched: Code",
            "launched: Code, relaunch after rate limit",
        ] {
            assert!(
                lines
                    .iter()
                    .any(|line| line.ends_with(&format!("  {expected}"))),
                "missing {expected:?}:\n{text}"
            );
        }
    }

    #[test]
    fn plumbing_is_hidden_unless_verbose() {
        let mut events = vec![started(DAY), launched(DAY + 10, "plan")];
        for (offset, plumbing) in (20..).zip(PLUMBING_EVENTS) {
            events.push(serde_json::json!({"ts": DAY + offset, "event": plumbing,
                "stage": "plan"}));
        }
        events.push(finished(DAY + 600, "plan"));
        let quiet = render(&events, 0);
        let footer = "(plumbing hidden:";
        for plumbing in PLUMBING_EVENTS {
            assert!(
                !quiet
                    .iter()
                    .filter(|line| !line.starts_with(footer))
                    .any(|line| line.contains(plumbing)),
                "{plumbing} shows by default:\n{}",
                quiet.join("\n")
            );
        }
        assert!(
            quiet
                .iter()
                .any(|line| line.starts_with(footer) && line.ends_with("show with --verbose)")),
            "the default view says what it hid:\n{}",
            quiet.join("\n")
        );
        let event_order: Vec<_> = (0..events.len()).collect();
        let verbose = render_history(&timeline(&events), &event_order, &[], true, 0, false);
        let text = verbose.join("\n");
        for plumbing in PLUMBING_EVENTS {
            assert!(
                text.contains(plumbing),
                "--verbose lost {plumbing}:\n{text}"
            );
        }
        let event_lines = verbose.iter().filter(|line| line.starts_with('[')).count();
        assert_eq!(event_lines, events.len(), "one line per event:\n{text}");
    }

    #[test]
    fn a_retained_capture_is_a_logs_hint() {
        let stamp = "1796774465000000000-0";
        let mut events = vec![started(DAY), launched(DAY + 10, "plan")];
        events.push(finished(DAY + 60, "plan"));
        events.push(
            serde_json::json!({"ts": DAY + 65, "event": "capture_archived",
            "stage": "plan", "to_stage": "plan", "stamp": stamp}),
        );
        events.push(launched(DAY + 65, "plan"));
        let capture = PathBuf::from(format!("/root/.devflow/history/phase-07/{stamp}-stdout"));
        let mut timeline = timeline(&events);
        timeline.entries[3].capture_files.push(capture.clone());
        let event_order: Vec<_> = (0..events.len()).collect();
        let lines = render_history(&timeline, &event_order, &[capture], false, 0, false);
        let text = lines.join("\n");
        assert!(
            lines.iter().any(|line| line
                == "  00:00  launched: Plan · output: devflow logs --phase 7 --attempt 1"),
            "the launch whose output was kept points to it:\n{text}"
        );
        assert!(
            !text.contains(".devflow/history"),
            "no capture path:\n{text}"
        );
    }

    #[test]
    fn an_attempt_number_is_its_launchs_place_among_the_launches() {
        let (s1, s2, s4) = (
            "1796774465000000000-0",
            "1796774525000000000-1",
            "1796774645000000000-2",
        );
        let archived = |ts, stamp| {
            serde_json::json!({"ts": ts, "event": "capture_archived",
                "stage": "code", "to_stage": "code", "stamp": stamp})
        };
        let events = [
            started(DAY),
            launched(DAY + 10, "code"),
            archived(DAY + 70, s1),
            launched(DAY + 70, "code"),
            archived(DAY + 130, s2),
            launched(DAY + 130, "code"),
            launched(DAY + 190, "code"),
            archived(DAY + 250, s4),
            launched(DAY + 250, "code"),
        ];
        let attempts = [s2, s4]
            .map(|stamp| PathBuf::from(format!("/root/.devflow/history/phase-07/{stamp}-stdout")));
        let event_order: Vec<_> = (0..events.len()).collect();
        let hints: Vec<_> =
            render_history(&timeline(&events), &event_order, &attempts, false, 0, false)
                .iter()
                .filter(|line| line.contains("launched: "))
                .map(|line| {
                    line.split_once(" --attempt ")
                        .map(|(_, k)| k.parse::<u32>().unwrap())
                })
                .collect();
        assert_eq!(hints, [None, Some(2), None, Some(4), None]);
    }

    #[test]
    fn logs_attempt_refuses_a_capture_pruned_after_its_lookup() {
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5883);
        let pruned = dir.path().join("1796774465000000000-1-stdout");
        let remaining = dir.path().join("1796774525000000000-2-stdout");
        std::fs::write(&remaining, b"output of launch 3\n").unwrap();
        let kept = BTreeMap::from([(2, pruned), (3, remaining)]);
        let (mut out, mut notes) = (Vec::new(), Vec::new());

        let refused = write_kept_attempt(phase, 2, &kept, &mut out, &mut notes)
            .expect_err("the capture disappeared after it was listed");
        let CliError::Message(why) = refused else {
            panic!("a message refusal expected: {refused:?}");
        };
        assert!(
            why.contains("phase 5883 has no retained attempt 2; it keeps attempt 3"),
            "{why}"
        );
        assert!(out.is_empty());
        assert!(notes.is_empty());
    }

    #[test]
    fn logs_attempt_refuses_a_capture_it_cannot_read() {
        let dir = tempfile::tempdir().unwrap();
        let phase = PhaseId::new(5885);
        let path = dir.path().join("1796774465000000000-1-stdout");
        std::fs::create_dir(&path).unwrap();
        let kept = BTreeMap::from([(2, path.clone())]);
        let (mut out, mut notes) = (Vec::new(), Vec::new());

        let refused = write_kept_attempt(phase, 2, &kept, &mut out, &mut notes)
            .expect_err("a directory has no readable capture bytes");
        let CliError::Message(why) = refused else {
            panic!("a message refusal expected: {refused:?}");
        };
        let prefix = format!(
            "could not read phase 5885 attempt 2's capture {}: ",
            path.display()
        );
        assert!(why.starts_with(&prefix), "{why}");
        assert!(out.is_empty());
        assert!(notes.is_empty());
    }

    #[test]
    fn kept_attempts_phrase_names_runs_of_kept_attempts() {
        let cases: &[(&[usize], &str)] = &[
            (
                &[],
                "it keeps none yet (a launch's output is kept when the next launch starts)",
            ),
            (&[4], "it keeps attempt 4"),
            (&[1, 2], "it keeps attempts 1 and 2"),
            (&[1, 2, 3, 4, 5, 6, 7, 8, 9], "it keeps attempts 1 to 9"),
            (&[2, 5, 6, 7], "it keeps attempts 2 and 5 to 7"),
            (&[2, 5, 6], "it keeps attempts 2, 5 and 6"),
            (
                &[5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
                "it keeps attempts 5 to 16",
            ),
        ];
        for (kept, phrase) in cases {
            assert_eq!(
                kept_attempts_phrase(kept),
                *phrase,
                "kept attempts {kept:?}"
            );
        }
    }
}
