//! `devflow ledger`'s readable view (#501, D-16).
//!
//! The view opens with a summary line of who decided the phase's questions
//! (`5 questions: 2 by Jev, 1 by standing rule, 2 by you (1 against the
//! recommendation)`), and each question leads with its outcome by option label and
//! who chose it (`→ Stay additive (new types only) · Jev 96%, needs 92%`).
//!
//! It renders only: every fact comes from the [`Ledger`] fold and the event log, and
//! `ledger --json` is untouched. Agent-written text (a question, a label, a text
//! answer) passes [`render_gate_context`] before it is printed.

use crate::history_view::{duration, local_clock, local_date, local_day};
use crate::pipeline_outcomes::render_gate_context;
use crate::render::{RunLook, paint};
use devflow_core::events;
use devflow_core::history::{AttemptTimeline, Ledger, LedgerEntry};
use devflow_core::question::{AnswererKind, answerer_kind};
use serde_json::Value;
use std::collections::HashMap;

/// How far above its threshold, at most, a Jev decision is flagged as near it: 2
/// percentage points, inclusive (0.92 against 0.92 is flagged; 0.95 against 0.92 is
/// not).
pub(crate) const NEAR_THRESHOLD: f64 = 0.02;

/// How many characters of a question's text its line keeps.
const QUESTION_CHARS: usize = 100;

/// How many characters of a text answer the outcome line keeps.
const TEXT_ANSWER_CHARS: usize = 100;

/// Who settled a question; the summary counts by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Settled {
    /// Auto-answer (Jev) decided it.
    Jev,
    /// An operator-written standing answer decided it.
    StandingRule,
    /// The operator answered it.
    You,
    /// An agent answered it for the operator.
    Agent,
    /// It was answered by a name DevFlow does not class as any of the above.
    Other,
    /// Nobody has answered it yet.
    Waiting,
    /// It ended without an answer.
    Closed,
}

/// A ledger entry with who settled it.
struct Item<'a> {
    entry: &'a LedgerEntry,
    settled: Settled,
}

/// Every entry of `ledger` in its order (decided, standing, audited, escalated), with
/// who settled it.
fn items(ledger: &Ledger) -> Vec<Item<'_>> {
    let mut items = Vec::new();
    items.extend(ledger.decided.iter().map(|entry| Item {
        entry,
        settled: Settled::Jev,
    }));
    items.extend(ledger.standing.iter().map(|entry| Item {
        entry,
        settled: Settled::StandingRule,
    }));
    for entry in ledger.audited.iter().chain(&ledger.escalated) {
        items.push(Item {
            entry,
            settled: sent_to_you(entry),
        });
    }
    items
}

/// Who settled a question auto-answer sent to the operator.
fn sent_to_you(entry: &LedgerEntry) -> Settled {
    match (&entry.answer, &entry.closed) {
        (Some(_), _) => match answerer_kind(entry.answered_by.as_deref().unwrap_or_default()) {
            AnswererKind::Operator => Settled::You,
            AnswererKind::Agent => Settled::Agent,
            _ => Settled::Other,
        },
        (None, Some(_)) => Settled::Closed,
        (None, None) => Settled::Waiting,
    }
}

/// `text` terminal-safe on one line, cut to `max` characters with `…`.
pub(crate) fn safe(text: &str, max: usize) -> String {
    let clean = render_gate_context(text.trim(), usize::MAX);
    if clean.chars().count() <= max {
        return clean;
    }
    let head: String = clean.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", head.trim_end())
}

/// The label of option `id` among the entry's recorded options; the id itself when
/// the question does not list it.
fn label(entry: &LedgerEntry, id: &str) -> String {
    entry
        .options
        .as_ref()
        .and_then(Value::as_array)
        .and_then(|options| {
            options
                .iter()
                .find(|option| option.get("id").and_then(Value::as_str) == Some(id))
        })
        .and_then(|option| option.get("label").and_then(Value::as_str))
        .map_or_else(|| safe(id, usize::MAX), |text| safe(text, usize::MAX))
}

/// An answer value as shown: an option by its label, a text answer quoted.
fn answer_shown(entry: &LedgerEntry, answer: &Value) -> String {
    if let Some(id) = answer.get("option_id").and_then(Value::as_str) {
        return label(entry, id);
    }
    if let Some(text) = answer.get("text").and_then(Value::as_str) {
        return format!("\"{}\"", safe(text, TEXT_ANSWER_CHARS));
    }
    "an answer DevFlow cannot read".to_string()
}

/// A share as a whole percent: `0.96` → `96%`.
pub(crate) fn percent(share: f64) -> String {
    format!("{:.0}%", share * 100.0)
}

/// A number field of the entry's `auto_answer` object.
fn scored(entry: &LedgerEntry, key: &str) -> Option<f64> {
    entry.auto_answer.as_ref()?.get(key)?.as_f64()
}

/// The label of Jev's pick, or `None` while the question has no answer: no text may name
/// the pick before the operator answers (55.2 D-18), whatever the fold passed on. That
/// holds for a closed question too, since a rerun asks it again.
fn shown_pick(entry: &LedgerEntry) -> Option<String> {
    entry.answer.as_ref()?;
    let top = entry.auto_answer.as_ref()?.get("top_option")?.as_str()?;
    Some(label(entry, top))
}

/// Who settled the item, in plain words: `Jev 96%, needs 92%`, `standing rule
/// research-first`, `you`, `agent claude`.
fn who(item: &Item<'_>) -> String {
    let entry = item.entry;
    let by = entry.answered_by.as_deref().unwrap_or_default();
    match item.settled {
        Settled::Jev => match (scored(entry, "top_probability"), scored(entry, "threshold")) {
            (Some(top), Some(needs)) => format!("Jev {}, needs {}", percent(top), percent(needs)),
            (Some(top), None) => format!("Jev {}", percent(top)),
            _ => "Jev".to_string(),
        },
        Settled::StandingRule => {
            let rule = by.strip_prefix("rule:").map(str::to_string).or_else(|| {
                entry
                    .standing_answer
                    .as_ref()
                    .and_then(|rule| rule.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
            rule.map_or_else(
                || "standing rule".to_string(),
                |rule| format!("standing rule {}", safe(&rule, 40)),
            )
        }
        Settled::You => "you".to_string(),
        Settled::Agent => format!("agent {}", safe(by.trim_start_matches("agent:"), 40)),
        Settled::Other if answerer_kind(by) == AnswererKind::Unknown => {
            "answerer not recorded".to_string()
        }
        Settled::Other => safe(by, 40),
        Settled::Waiting | Settled::Closed => String::new(),
    }
}

/// The item's outcome line, without indent or flags: `→ <label> · <who>`.
fn outcome(item: &Item<'_>) -> String {
    let entry = item.entry;
    match (&entry.answer, &entry.closed) {
        (Some(answer), _) => format!("→ {} · {}", answer_shown(entry, answer), who(item)),
        (None, Some(reason)) => format!("→ no answer: closed ({})", safe(reason, 60)),
        (None, None) => "→ not answered yet".to_string(),
    }
}

/// Whether the operator's answer is an option other than the recommended one. A
/// question with no recommendation, or a text answer, is never against it.
fn against_recommendation(item: &Item<'_>) -> bool {
    let entry = item.entry;
    let chosen = entry
        .answer
        .as_ref()
        .and_then(|answer| answer.get("option_id"))
        .and_then(Value::as_str);
    item.settled == Settled::You
        && matches!((chosen, entry.recommended.as_deref()), (Some(chosen), Some(recommended)) if chosen != recommended)
}

/// `5 questions: 2 by Jev, 1 by standing rule, 2 by you (1 against the
/// recommendation)`; a count of none is left out.
fn summary(items: &[Item<'_>]) -> String {
    let count = |settled: Settled| items.iter().filter(|item| item.settled == settled).count();
    let against = items
        .iter()
        .filter(|item| against_recommendation(item))
        .count();
    let mut parts = Vec::new();
    for (settled, words) in [
        (Settled::Jev, "by Jev"),
        (Settled::StandingRule, "by standing rule"),
        (Settled::You, "by you"),
        (Settled::Agent, "by an agent"),
        (Settled::Other, "by another answerer"),
        (Settled::Waiting, "waiting for you"),
        (Settled::Closed, "closed without an answer"),
    ] {
        let n = count(settled);
        if n == 0 {
            continue;
        }
        let mut part = format!("{n} {words}");
        if settled == Settled::You && against > 0 {
            part.push_str(&format!(" ({against} against the recommendation)"));
        }
        parts.push(part);
    }
    let plural = if items.len() == 1 { "" } else { "s" };
    format!("{} question{plural}: {}", items.len(), parts.join(", "))
}

/// The time each question was first answered or closed, by question id: the `ts` of
/// its first `question_answered` or `question_closed` event, the one the ledger keeps.
pub(crate) fn answer_times(timeline: &AttemptTimeline) -> HashMap<String, u64> {
    let mut times = HashMap::new();
    for entry in &timeline.entries {
        let Some(event) = entry.event.as_ref() else {
            continue;
        };
        let kind = event.get("event").and_then(Value::as_str);
        if !matches!(
            kind,
            Some(events::QUESTION_ANSWERED | events::QUESTION_CLOSED)
        ) {
            continue;
        }
        if let Some(id) = event.get("question_id").and_then(Value::as_str) {
            times.entry(id.to_string()).or_insert(entry.timestamp);
        }
    }
    times
}

/// The sections in print order, each with its heading; an empty one is left out.
const SECTIONS: [(Settled, &str); 7] = [
    (Settled::Jev, "Decided by Jev"),
    (Settled::StandingRule, "Standing rule"),
    (Settled::You, "Answered by you"),
    (Settled::Agent, "Answered by an agent"),
    (Settled::Other, "Answered by another answerer"),
    (Settled::Waiting, "Waiting for you"),
    (Settled::Closed, "Closed without an answer"),
];

/// The ledger as printed lines: the title, the summary line, then one section per
/// way the questions were settled, each question with its outcome first, then the
/// ids with a ready override command. `answered_at` is [`answer_times`];
/// `tz_offset_secs` is the local UTC offset the times are shown at; `colour` paints
/// the flags.
pub(crate) fn render_ledger(
    ledger: &Ledger,
    answered_at: &HashMap<String, u64>,
    tz_offset_secs: i32,
    colour: bool,
) -> Vec<String> {
    let phase = ledger.phase.to_string();
    let mut lines = vec![format!("decision ledger for phase {phase}")];
    let items = items(ledger);
    if items.is_empty() {
        lines.push("no questions".to_string());
        return lines;
    }
    lines.push(summary(&items));
    let view = View {
        phase: &phase,
        answered_at,
        tz: i64::from(tz_offset_secs),
        colour,
        tag: Tag::of(&items),
    };
    for (settled, heading) in SECTIONS {
        let group: Vec<&Item<'_>> = items
            .iter()
            .filter(|item| item.settled == settled)
            .collect();
        if group.is_empty() {
            continue;
        }
        lines.push(String::new());
        lines.push(format!("{heading} ({})", group.len()));
        for item in group {
            view.entry(&mut lines, item);
        }
    }
    lines.push(String::new());
    lines.extend(ids(&items, &phase));
    lines
}

/// Which of stage and kind differ across the ledger's questions: only those are
/// printed before a question.
struct Tag {
    stage: bool,
    kind: bool,
}

impl Tag {
    fn of(items: &[Item<'_>]) -> Tag {
        let varies = |field: fn(&LedgerEntry) -> Option<&str>| {
            let first = items.first().and_then(|item| field(item.entry));
            items.iter().any(|item| field(item.entry) != first)
        };
        Tag {
            stage: varies(|entry| entry.stage.as_deref()),
            kind: varies(|entry| entry.kind.as_deref()),
        }
    }

    /// `(code) `, `(code, decision) ` or nothing.
    fn text(&self, entry: &LedgerEntry) -> String {
        let shown = |value: Option<&str>| safe(value.unwrap_or("unknown"), 20);
        let mut parts = Vec::new();
        if self.stage {
            parts.push(shown(entry.stage.as_deref()));
        }
        if self.kind {
            parts.push(shown(entry.kind.as_deref()));
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("({}) ", parts.join(", "))
        }
    }
}

/// What every entry's lines need.
struct View<'a> {
    phase: &'a str,
    answered_at: &'a HashMap<String, u64>,
    tz: i64,
    colour: bool,
    tag: Tag,
}

impl View<'_> {
    /// One question: its text, its outcome with any flag, why it came to the
    /// operator, a test's result, any override, an answer hint, and when it was asked and
    /// answered.
    fn entry(&self, lines: &mut Vec<String>, item: &Item<'_>) {
        let entry = item.entry;
        let question = entry.question.as_deref().map_or_else(
            || "(question text not recorded)".to_string(),
            |text| safe(text, QUESTION_CHARS),
        );
        lines.push(format!("  {}{question}", self.tag.text(entry)));
        let mut first = outcome(item);
        if let Some(flag) = flag(item) {
            first.push_str("   ");
            first.push_str(&paint(RunLook::WaitingForYou, &flag, self.colour));
        }
        lines.push(format!("    {first}"));
        if let Some(reason) = plain_reason(entry) {
            lines.push(format!("    {reason}"));
        }
        if let Some(audit) = audit(item) {
            lines.push(format!("    {audit}"));
        }
        for change in &entry.overrides {
            let by = change.overridden_by.as_deref().unwrap_or_default();
            let by = if answerer_kind(by) == AnswererKind::Operator {
                "you".to_string()
            } else {
                safe(by, 40)
            };
            let was = change.was.as_ref().map_or_else(
                || "an answer not recorded".to_string(),
                |was| answer_shown(entry, was),
            );
            lines.push(format!(
                "    overridden {} by {by} → {} (was {was})",
                self.when(change.at),
                answer_shown(entry, &change.answer)
            ));
        }
        if item.settled == Settled::Waiting {
            lines.push(format!(
                "    answer: devflow gate answer {} --option <option>",
                self.phase
            ));
        }
        if item.settled != Settled::StandingRule {
            lines.push(format!("    {}", self.times(item)));
        }
    }

    /// `Dec 8 16:00` at the local clock.
    fn when(&self, ts: u64) -> String {
        let ts = i64::try_from(ts).unwrap_or(i64::MAX);
        format!("{} {}", local_date(ts, self.tz), local_clock(ts, self.tz))
    }

    /// `asked Dec 8 14:25 · answered at once`, `… · answered 16:09 (31 m)`, or with the
    /// date when the answer came on a later day.
    fn times(&self, item: &Item<'_>) -> String {
        let entry = item.entry;
        let asked = format!("asked {}", self.when(entry.asked_at));
        let Some(&done) = self.answered_at.get(&entry.question_id) else {
            return asked;
        };
        let verb = if item.settled == Settled::Closed {
            "closed"
        } else {
            "answered"
        };
        let waited = i64::try_from(done.saturating_sub(entry.asked_at)).unwrap_or(i64::MAX);
        if waited < 60 {
            return format!("{asked} · {verb} at once");
        }
        let (asked_ts, done_ts) = (
            i64::try_from(entry.asked_at).unwrap_or(i64::MAX),
            i64::try_from(done).unwrap_or(i64::MAX),
        );
        let at = if local_day(asked_ts, self.tz) == local_day(done_ts, self.tz) {
            local_clock(done_ts, self.tz)
        } else {
            self.when(done)
        };
        format!("{asked} · {verb} {at} ({})", duration(waited))
    }
}

/// The flag an item deserves a look for, if any: a Jev decision at or just above its
/// threshold, or an operator answer against the recommendation.
fn flag(item: &Item<'_>) -> Option<String> {
    let entry = item.entry;
    if item.settled == Settled::Jev {
        let (top, needs) = (
            scored(entry, "top_probability")?,
            scored(entry, "threshold")?,
        );
        let margin = top - needs;
        if (-f64::EPSILON * 8.0..=NEAR_THRESHOLD + f64::EPSILON * 8.0).contains(&margin) {
            return Some(if percent(top) == percent(needs) {
                "⚑ at the threshold".to_string()
            } else {
                "⚑ near the threshold".to_string()
            });
        }
        return None;
    }
    if against_recommendation(item) {
        let recommended = entry.recommended.as_deref()?;
        return Some(format!(
            "⚑ against the recommendation ({})",
            label(entry, recommended)
        ));
    }
    None
}

/// Why auto-answer sent a question to the operator, in plain words, printed once:
/// `Jev was unsure: 91% for Add OpenCode and Hermes, needs 92%`. `None` for a
/// question auto-answer or a standing rule decided, or one the audit draw sent.
fn plain_reason(entry: &LedgerEntry) -> Option<String> {
    let code = entry.reason.as_deref()?;
    let share = |key: &str| scored(entry, key).map(percent);
    let fallback = |words: &str| {
        let detail = entry
            .fallback
            .as_ref()
            .and_then(|fallback| fallback.detail.as_deref())
            .map(|detail| format!(" ({})", safe(detail, 80)))
            .unwrap_or_default();
        format!("Jev could not answer: {words}{detail}")
    };
    Some(match code {
        "top_probability_below_threshold" => {
            match (
                share("top_probability"),
                shown_pick(entry),
                share("threshold"),
            ) {
                (Some(top), Some(top_label), Some(needs)) => {
                    format!("Jev was unsure: {top} for {top_label}, needs {needs}")
                }
                // An unanswered question's pick is hidden (D-18), its scores are not.
                (Some(top), None, Some(needs)) => {
                    format!("Jev was unsure: {top}, needs {needs}")
                }
                _ => "Jev was unsure of every option".to_string(),
            }
        }
        "pre_check_below_threshold" => match (share("pre_check"), share("pre_check_threshold")) {
            (Some(pre), Some(needs)) => format!("Jev's pre-check failed: {pre}, needs {needs}"),
            _ => "Jev's pre-check failed".to_string(),
        },
        "material_impact" => format!("sent to you: material impact{}", scores(entry)),
        "impact_check_failed" => {
            let words = entry.auto_answer.as_ref().map(impact_failure_words);
            let words = words.unwrap_or_else(|| "impact check failed".to_string());
            format!("sent to you: {words}{}", scores(entry))
        }
        "recalibrating" => format!("sent to you: recalibration running{}", scores(entry)),
        "recalibration_unavailable" => {
            format!("sent to you: recalibration unavailable{}", scores(entry))
        }
        "calibrated_escalate_all" => {
            "every question came to you (calibration: escalate all)".to_string()
        }
        "blocking_human" => "only you may answer it (blocking-human)".to_string(),
        "no_threshold" => {
            "no auto-answer threshold is set, so every question comes to you".to_string()
        }
        "single_option" => "it had a single option, which Jev does not decide".to_string(),
        "unmeasured_model" => {
            "the model has no measured thresholds yet, so every question comes to you".to_string()
        }
        "not_sendable" => "it could not be sent to Jev (an empty question or option label \
                           once the recommendation is removed)"
            .to_string(),
        "not_auto_answered" => "auto-answer did not score it".to_string(),
        "escalated" | "fallback" => "auto-answer sent it to you".to_string(),
        "ledger_unwritable" => ANSWER_NOT_RECORDED.to_string(),
        other => match failure_words(other) {
            Some(words) => fallback(words),
            None => format!("sent to you: {}", safe(other, 60)),
        },
    })
}

/// Why a question Jev answered came to the operator all the same: the event log could
/// not take the answer (`FallbackReason::LedgerUnwritable`). The gate shows the same words.
pub(crate) const ANSWER_NOT_RECORDED: &str =
    "Jev's answer could not be recorded, so it was not used";

/// That the impact check of an `auto_answer` object failed, and why. The gate shows the
/// same words.
pub(crate) fn impact_failure_words(auto_answer: &Value) -> String {
    let why = match auto_answer.get("impact_failure").and_then(Value::as_str) {
        Some(code) => failure_words(code),
        None => Some("no impact threshold is in force"),
    };
    why.map_or_else(
        || "impact check failed".to_string(),
        |why| format!("impact check failed: {why}"),
    )
}

/// Why Jev gave no answer, in plain words, for a recorded `FallbackReason` name; `None`
/// for a name this version does not know, and for `ledger_unwritable`, where it gave one
/// ([`ANSWER_NOT_RECORDED`]). The gate shows the same words.
pub(crate) fn failure_words(code: &str) -> Option<&'static str> {
    Some(match code {
        "no_api_key" => "no API key is set",
        "endpoint_refused" => "the endpoint is not an allowed host",
        "unreachable" => "the endpoint could not be reached",
        "timeout" => "it timed out",
        "http_status" => "the endpoint answered with an error status",
        "unparsable" => "its reply could not be read",
        "model_mismatch" => "the reply named another model",
        "ask_budget_spent" => "the ask's time budget ran out",
        _ => return None,
    })
}

/// The entry's scores as [`scores_shown`] prints them, naming Jev's pick only once the
/// question is answered.
fn scores(entry: &LedgerEntry) -> String {
    let pick = shown_pick(entry)
        .map(|pick| format!(" for {pick}"))
        .unwrap_or_default();
    entry
        .auto_answer
        .as_ref()
        .map(|auto_answer| scores_shown(auto_answer, &pick))
        .unwrap_or_default()
}

/// The scores an `auto_answer` object records against their limits, in parentheses with
/// a leading space: ` (impact 90%, limit 50%; Jev 97% for Use the table, needs 92%;
/// pre-check 78%, needs 37%)`, where `of` is the ` for Use the table`. Empty when none
/// was recorded. It never reads the pick, so the caller decides whether to name it.
pub(crate) fn scores_shown(auto_answer: &Value, of: &str) -> String {
    let number = |key: &str| auto_answer.get(key).and_then(Value::as_f64);
    let score = |name: &str, key: &str, of: &str, limit_word: &str, limit_key: &str| {
        let shown = format!("{name} {}{of}", percent(number(key)?));
        Some(match number(limit_key) {
            Some(limit) => format!("{shown}, {limit_word} {}", percent(limit)),
            None => shown,
        })
    };
    let shown: Vec<String> = [
        score("impact", "impact", "", "limit", "impact_threshold"),
        score("Jev", "top_probability", of, "needs", "threshold"),
        score("pre-check", "pre_check", "", "needs", "pre_check_threshold"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if shown.is_empty() {
        return String::new();
    }
    format!(" ({})", shown.join("; "))
}

/// The line of a test question, one Jev would have decided that the random draw sent
/// to the operator (wire outcome `audit`): whether Jev agreed with the operator (and
/// what it would have chosen when it did not), its scores without its pick while the
/// question is open, that an answer in the operator's own words has no result (55.2
/// D-07), or that an answer not the operator's is not scored.
fn audit(item: &Item<'_>) -> Option<String> {
    let entry = item.entry;
    let scored_object = entry.auto_answer.as_ref()?;
    if scored_object.get("outcome").and_then(Value::as_str) != Some("audit") {
        return None;
    }
    let pick = shown_pick(entry);
    let share = scored(entry, "top_probability")
        .map(|top| format!(" ({})", percent(top)))
        .unwrap_or_default();
    let by = safe(entry.answered_by.as_deref().unwrap_or("unknown"), 40);
    let own_words = entry
        .effective_answer
        .as_ref()
        .is_some_and(|answer| answer.get("text").is_some());
    Some(match (entry.jev_agreed, pick, item.settled) {
        (Some(true), _, _) => format!("test: Jev agreed{share}"),
        (Some(false), Some(pick), _) => {
            format!("test: Jev disagreed: it would have chosen {pick}{share}")
        }
        (Some(false), None, _) => "test: Jev disagreed".to_string(),
        (None, _, Settled::Waiting) => format!(
            "test: open, Jev's pick is hidden until you answer{}",
            scores(entry)
        ),
        (None, _, Settled::Closed) => "test: closed".to_string(),
        (None, _, Settled::You) if own_words => {
            "test: answered in the operator's own words; no result".to_string()
        }
        (None, _, _) => format!("test: answered by {by}, not scored"),
    })
}

/// Who the ids section names a group by.
fn group_word(settled: Settled) -> &'static str {
    match settled {
        Settled::Jev => "Jev",
        Settled::StandingRule => "standing rule",
        Settled::You => "you",
        Settled::Agent => "an agent",
        Settled::Other => "another answerer",
        Settled::Waiting => "waiting",
        Settled::Closed => "closed",
    }
}

/// The closing lines: every question id by group, with the command that overrides
/// an answer, and the id of every past override.
fn ids(items: &[Item<'_>], phase: &str) -> Vec<String> {
    let groups: Vec<String> = SECTIONS
        .iter()
        .filter_map(|(settled, _)| {
            let ids: Vec<String> = items
                .iter()
                .filter(|item| item.settled == *settled)
                .map(|item| safe(&item.entry.question_id, 40))
                .collect();
            (!ids.is_empty()).then(|| format!("{} ({})", ids.join(", "), group_word(*settled)))
        })
        .collect();
    let mut lines = vec![
        format!("ids and overrides: {} — override with", groups.join("; ")),
        format!("  devflow ledger override {phase} --question-id <id> --option <option>"),
    ];
    let past: Vec<String> = items
        .iter()
        .flat_map(|item| {
            item.entry.overrides.iter().filter_map(|change| {
                change
                    .override_id
                    .as_deref()
                    .map(|id| format!("{} ({})", safe(id, 40), safe(&item.entry.question_id, 40)))
            })
        })
        .collect();
    if !past.is_empty() {
        lines.push(format!("  past overrides: {}", past.join(", ")));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::history;
    use devflow_core::phase_id::PhaseId;
    use serde_json::{Value, json};

    /// 2026-12-08 14:00 UTC; every fixture time is an offset from it.
    const T: u64 = 1_796_738_400;

    /// A `question_asked` event of phase 54 in `stage`, with `extra` merged in.
    fn asked(
        ts: u64,
        stage: &str,
        id: &str,
        question: &str,
        options: Value,
        extra: Value,
    ) -> Value {
        let mut event = json!({
            "v": 1, "ts": ts, "phase": 54, "event": "question_asked", "stage": stage,
            "question_id": id, "kind": "decision", "question": question,
            "options": options, "run_started_at": "100",
        });
        if let (Some(fields), Some(more)) = (event.as_object_mut(), extra.as_object()) {
            for (key, value) in more {
                fields.insert(key.clone(), value.clone());
            }
        }
        event
    }

    /// A `question_answered` event choosing `option` by `by` under `policy`.
    fn answered(ts: u64, id: &str, option: &str, by: &str, policy: &str) -> Value {
        json!({
            "v": 1, "ts": ts, "phase": 54, "event": "question_answered", "stage": "plan",
            "question_id": id, "answer": {"option_id": option},
            "answered_by": by, "policy": policy,
        })
    }

    /// Two options `(id, label)`.
    fn options(first: (&str, &str), second: (&str, &str)) -> Value {
        json!([
            {"id": first.0, "label": first.1},
            {"id": second.0, "label": second.1},
        ])
    }

    /// An `auto_answer` object: `outcome` with `reason`, Jev's `top` at `probability`
    /// against `threshold`, a passing pre-check.
    fn scored(
        outcome: &str,
        reason: Option<&str>,
        top: &str,
        probability: f64,
        threshold: Option<f64>,
    ) -> Value {
        let mut scored = json!({
            "outcome": outcome, "pre_check": 0.78, "top_option": top,
            "top_probability": probability, "threshold": threshold,
            "pre_check_threshold": 0.37, "model": "jev-test",
        });
        if let Some(reason) = reason {
            scored["reason"] = json!(reason);
        }
        scored
    }

    /// A question Jev decided for `top` at `probability` against `threshold`, asked at
    /// `ts` and answered at once.
    fn jev_decided(
        ts: u64,
        id: &str,
        question: &str,
        opts: Value,
        top: &str,
        probability: f64,
        threshold: f64,
    ) -> [Value; 2] {
        [
            asked(
                ts,
                "plan",
                id,
                question,
                opts,
                json!({
                    "recommended": top,
                    "auto_answer": scored("decided", None, top, probability, Some(threshold)),
                }),
            ),
            answered(ts, id, top, "auto:jev", "auto_answer"),
        ]
    }

    /// Five questions: two Jev decided (96% and 92%, each needing 92%), one a standing
    /// rule answered, and two the operator answered at a gate, one of them against
    /// the recommendation after Jev was unsure (91% for the recommended option,
    /// needing 92%).
    fn five_questions() -> Vec<Value> {
        let mut events = Vec::new();
        events.extend(jev_decided(
            T,
            "q-additive",
            "D-20 conflicts with D-03, D-05 and D-15. How should 54.7 resolve it?",
            options(
                ("stay_additive", "Stay additive (new types only)"),
                ("go_breaking", "Accept a breaking devflow-core change"),
            ),
            "stay_additive",
            0.96,
            0.92,
        ));
        events.extend(jev_decided(
            T + 100,
            "q-leave-open",
            "If an agent writes nothing and a hung tool call never ends, what then?",
            options(
                ("b1_wallclock", "Wall-clock stage deadline"),
                ("b3_leave_open", "Leave #378 open for that agent"),
            ),
            "b3_leave_open",
            0.92,
            0.92,
        ));
        events.push(asked(
            T + 200,
            "plan",
            "q-research",
            "Research before planning?",
            options(("research", "Research first"), ("skip", "Skip research")),
            json!({
                "recommended": "research",
                "standing_answer": {"name": "research-first", "option_id": "research"},
            }),
        ));
        events.push(answered(
            T + 200,
            "q-research",
            "research",
            "rule:research-first",
            "standing_answer",
        ));
        events.push(asked(T + 300, "plan", "q-trials", "How should OpenCode and Hermes be handled?",
            options(("a1_add_trials", "Add OpenCode and Hermes"), ("a2_narrow_goal", "Narrow the goal to Codex and pi")),
            json!({
                "recommended": "a1_add_trials", "gate_id": "g-trials",
                "auto_answer": scored("escalated", Some("top_probability_below_threshold"), "a1_add_trials", 0.91, Some(0.92)),
            })));
        events.push(answered(
            T + 300 + 31 * 60,
            "q-trials",
            "a2_narrow_goal",
            "op",
            "operator_via_gate",
        ));
        events.push(asked(T + 400, "plan", "q-review", "Fix the review warnings now?",
            options(("as_is", "Verify as is"), ("fix_two", "Fix #507 and #508 now")),
            json!({
                "recommended": "fix_two", "gate_id": "g-review",
                "auto_answer": scored("escalated", Some("calibrated_escalate_all"), "fix_two", 0.84, None),
            })));
        events.push(answered(
            T + 400 + 7 * 60,
            "q-review",
            "fix_two",
            "op",
            "operator_via_gate",
        ));
        events
    }

    /// The ledger view of phase 54 over `events`, at UTC, without colour.
    fn view(events: &[Value]) -> Vec<String> {
        view_with(events, |_| {})
    }

    /// [`view`], with `change` made to the folded ledger before it is rendered.
    fn view_with(events: &[Value], change: impl Fn(&mut Ledger)) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let path = devflow_core::events::events_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text: String = events.iter().map(|event| format!("{event}\n")).collect();
        std::fs::write(&path, text).unwrap();
        let phase = PhaseId::new(54);
        let mut ledger = history::ledger(dir.path(), phase);
        change(&mut ledger);
        let times = answer_times(&history::attempt_timeline(dir.path(), phase));
        render_ledger(&ledger, &times, 0, false)
    }

    /// The line after the line that holds `question`.
    fn outcome_of<'a>(lines: &'a [String], question: &str) -> &'a str {
        let at = lines
            .iter()
            .position(|line| line.contains(question))
            .unwrap_or_else(|| panic!("no line holds {question:?}:\n{}", lines.join("\n")));
        lines.get(at + 1).map_or("", |line| line.trim())
    }

    /// The lines of the entry that asks `question`, joined.
    fn block(lines: &[String], question: &str) -> String {
        let at = lines
            .iter()
            .position(|line| line.contains(question))
            .unwrap_or_else(|| panic!("no line holds {question:?}:\n{}", lines.join("\n")));
        let more = lines[at + 1..]
            .iter()
            .take_while(|line| line.starts_with("    "));
        std::iter::once(&lines[at])
            .chain(more)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// #501 item 1: the ledger opens with who decided what.
    #[test]
    fn the_summary_line_counts_who_decided() {
        let lines = view(&five_questions());
        assert_eq!(
            lines.first().map(String::as_str),
            Some("decision ledger for phase 54"),
            "{}",
            lines.join("\n")
        );
        assert_eq!(
            lines.get(1).map(String::as_str),
            Some(
                "5 questions: 2 by Jev, 1 by standing rule, 2 by you (1 against the recommendation)"
            ),
            "{}",
            lines.join("\n")
        );
    }

    /// #501 item 2: each entry's outcome comes first, by label, with who decided it.
    #[test]
    fn outcomes_lead_with_labels_not_ids() {
        let lines = view(&five_questions());
        let outcome = outcome_of(&lines, "D-20 conflicts with D-03");
        assert_eq!(
            outcome,
            "→ Stay additive (new types only) · Jev 96%, needs 92%",
            "{}",
            lines.join("\n")
        );
        assert!(!outcome.contains("stay_additive"), "{outcome}");
    }

    /// #501 item 3: a Jev decision within 2 points at or above its threshold is
    /// flagged on its own outcome line; one 3 points above is not.
    #[test]
    fn a_near_threshold_jev_call_is_flagged() {
        let mut events = five_questions();
        events.extend(jev_decided(
            T + 500,
            "q-warm",
            "Keep the cache warm?",
            options(("warm", "Keep it warm"), ("cold", "Let it go cold")),
            "warm",
            0.95,
            0.92,
        ));
        let lines = view(&events);
        assert_eq!(
            outcome_of(&lines, "If an agent writes nothing"),
            "→ Leave #378 open for that agent · Jev 92%, needs 92%   ⚑ at the threshold",
            "{}",
            lines.join("\n")
        );
        assert_eq!(
            outcome_of(&lines, "Keep the cache warm?"),
            "→ Keep it warm · Jev 95%, needs 92%",
            "{}",
            lines.join("\n")
        );
    }

    /// #501 item 3: an operator answer against the recommendation is flagged on the
    /// entry itself, naming the recommended option; one that follows it is not.
    #[test]
    fn an_answer_against_the_recommendation_is_flagged() {
        let lines = view(&five_questions());
        assert_eq!(
            outcome_of(&lines, "How should OpenCode and Hermes be handled?"),
            "→ Narrow the goal to Codex and pi · you   ⚑ against the recommendation (Add OpenCode and Hermes)",
            "{}",
            lines.join("\n")
        );
        assert_eq!(
            outcome_of(&lines, "Fix the review warnings now?"),
            "→ Fix #507 and #508 now · you",
            "{}",
            lines.join("\n")
        );
    }

    /// #501 item 4: an escalation reason prints once, in plain words, never as its code.
    #[test]
    fn an_escalation_reason_prints_once_in_plain_words() {
        let lines = view(&five_questions());
        let text = lines.join("\n");
        let plain = "Jev was unsure: 91% for Add OpenCode and Hermes, needs 92%";
        assert_eq!(
            lines.iter().filter(|line| line.trim() == plain).count(),
            1,
            "{text}"
        );
        assert_eq!(text.matches("Jev was unsure").count(), 1, "{text}");
        assert!(!text.contains("top_probability_below_threshold"), "{text}");
        assert!(!text.contains("calibrated_escalate_all"), "{text}");
    }

    /// #501 item 5 and 6: no empty section, no passing pre-check, no uniform
    /// `(plan, decision)`, every id at the end with a ready override command, and the
    /// times each question was asked and answered.
    #[test]
    fn empty_sections_are_omitted_and_ids_move_to_the_end() {
        let lines = view(&five_questions());
        let text = lines.join("\n");
        assert!(
            !lines
                .iter()
                .any(|line| line.starts_with("Audited") || line.trim() == "none"),
            "{text}"
        );
        assert!(!text.contains("pre-check"), "{text}");
        assert!(
            !text.contains("(plan") && !text.contains("decision)"),
            "{text}"
        );
        let ids_at = lines
            .iter()
            .position(|line| line.starts_with("ids and overrides:"))
            .unwrap_or_else(|| panic!("no ids at the end:\n{text}"));
        for id in [
            "q-additive",
            "q-leave-open",
            "q-research",
            "q-trials",
            "q-review",
        ] {
            assert!(
                !lines[..ids_at].iter().any(|line| line.contains(id)),
                "{id} before the ids:\n{text}"
            );
            assert!(
                lines[ids_at..].iter().any(|line| line.contains(id)),
                "{id} missing at the end:\n{text}"
            );
        }
        assert!(
            lines[ids_at..].iter().any(|line| line.trim()
                == "devflow ledger override 54 --question-id <id> --option <option>"),
            "{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line == "    asked Dec 8 14:00 · answered at once"),
            "{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line == "    asked Dec 8 14:05 · answered 14:36 (31 m)"),
            "{text}"
        );

        // Control: a failed pre-check shows, and with two stages each question names
        // its own.
        let mut events = five_questions();
        events.push(asked(
            T + 600,
            "code",
            "q-precheck",
            "Ship the fix now?",
            options(("release", "Release it"), ("hold", "Hold it")),
            json!({
                "recommended": "release", "gate_id": "g-precheck",
                "auto_answer": {
                    "outcome": "escalated", "reason": "pre_check_below_threshold",
                    "pre_check": 0.30, "pre_check_threshold": 0.37, "model": "jev-test",
                },
            }),
        ));
        let lines = view(&events);
        let text = lines.join("\n");
        assert!(
            lines
                .iter()
                .any(|line| line.trim() == "Jev's pre-check failed: 30%, needs 37%"),
            "{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.trim() == "(code) Ship the fix now?"),
            "{text}"
        );
        assert!(
            lines.iter().any(|line| line.trim()
                == "(plan) D-20 conflicts with D-03, D-05 and D-15. How should 54.7 resolve it?"),
            "{text}"
        );
    }

    /// A test question (wire outcome `audit`) reads whether Jev agreed and stays in the
    /// section of who answered it; an open one shows Jev's scores and hides its pick;
    /// an override shows beside the original answer, and its id joins the ids at the
    /// end.
    #[test]
    fn audit_and_override_lines() {
        let opts = options(("research", "Research first"), ("skip", "Skip research"));
        let audit = |top: &str| scored("audit", None, top, 0.97, Some(0.92));
        let mut events = vec![
            asked(
                T,
                "plan",
                "q-audit",
                "Skip research?",
                opts.clone(),
                json!({
                    "recommended": "skip", "gate_id": "g-a", "auto_answer": audit("skip"),
                }),
            ),
            answered(T + 120, "q-audit", "research", "op", "operator_via_gate"),
            asked(
                T + 200,
                "plan",
                "q-open",
                "Research again?",
                opts.clone(),
                json!({
                    "recommended": "skip", "gate_id": "g-o", "auto_answer": audit("skip"),
                }),
            ),
        ];
        events.extend(jev_decided(
            T + 300,
            "q-cache",
            "Keep the cache?",
            options(("keep", "Keep the cache"), ("drop", "Drop the cache")),
            "keep",
            0.99,
            0.92,
        ));
        events.push(json!({
            "v": 1, "ts": T + 400, "phase": 54, "event": "question_overridden",
            "stage": "plan", "question_id": "q-cache", "override_id": "o-1",
            "answer": {"option_id": "drop"}, "was": {"option_id": "keep"},
            "overridden_by": "op", "run_started_at": "100",
        }));
        let lines = view(&events);
        let text = lines.join("\n");
        for expected in [
            "test: Jev disagreed: it would have chosen Skip research (97%)",
            "test: open, Jev's pick is hidden until you answer (Jev 97%, needs 92%; \
             pre-check 78%, needs 37%)",
            "overridden Dec 8 14:06 by you → Drop the cache (was Keep the cache)",
            "past overrides: o-1 (q-cache)",
        ] {
            assert!(
                lines.iter().any(|line| line.trim() == expected),
                "{expected}:\n{text}"
            );
        }
        assert!(
            text.contains("→ Research first · you   ⚑ against the recommendation (Skip research)"),
            "{text}"
        );
        assert_eq!(text.matches("97%").count(), 2, "{text}");
        let open = block(&lines, "Research again?");
        assert!(
            !open.contains("Skip research"),
            "an open test shows Jev's pick:\n{open}"
        );
    }

    /// D-05, D-07: a question sent out as a test says so. An open one shows Jev's
    /// scores and names no option, a matching option reads as agreement, and an answer
    /// in the operator's own words has no result, given at once or by override.
    #[test]
    fn a_test_and_own_words_read_without_a_disagreement() {
        let opts = || options(("research", "Research first"), ("skip", "Skip research"));
        let test = |ts: u64, id: &str, question: &str| {
            asked(
                ts,
                "plan",
                id,
                question,
                opts(),
                json!({"gate_id": id, "auto_answer": scored("audit", None, "skip", 0.97, Some(0.92))}),
            )
        };
        let own_words = json!({"text": "Only the API part"});
        let mut in_own_words = answered(T + 210, "q-words", "", "op", "operator_via_gate");
        in_own_words["answer"] = own_words.clone();
        let lines = view(&[
            test(T, "q-open", "Still open?"),
            test(T + 100, "q-agreed", "Same option?"),
            answered(T + 110, "q-agreed", "skip", "op", "operator_via_gate"),
            test(T + 200, "q-words", "In own words?"),
            in_own_words,
            test(T + 300, "q-changed", "Changed to own words?"),
            answered(T + 310, "q-changed", "research", "op", "operator_via_gate"),
            json!({
                "v": 1, "ts": T + 320, "phase": 54, "event": "question_overridden",
                "stage": "plan", "question_id": "q-changed", "override_id": "o-1",
                "answer": own_words, "was": {"option_id": "research"},
                "overridden_by": "op", "run_started_at": "100",
            }),
            test(T + 400, "q-agent", "Answered by an agent?"),
            answered(
                T + 410,
                "q-agent",
                "research",
                "agent:helper",
                "operator_via_gate",
            ),
        ]);
        let text = lines.join("\n");

        let open = block(&lines, "Still open?");
        assert!(
            open.contains(
                "test: open, Jev's pick is hidden until you answer (Jev 97%, needs 92%; \
                 pre-check 78%, needs 37%)"
            ),
            "{open}"
        );
        for option in ["Research first", "Skip research", "research", "skip"] {
            assert!(!open.contains(option), "{option}:\n{open}");
        }

        let no_result = "test: answered in the operator's own words; no result";
        for (question, expected) in [
            ("Same option?", "test: Jev agreed (97%)"),
            ("In own words?", no_result),
            ("Changed to own words?", no_result),
            // Control: an agent's answer still names who gave it.
            (
                "Answered by an agent?",
                "test: answered by agent:helper, not scored",
            ),
        ] {
            let entry = block(&lines, question);
            assert!(
                entry.lines().any(|line| line.trim() == expected),
                "{expected}:\n{entry}"
            );
        }
        assert!(!text.contains("Jev disagreed"), "{text}");
        assert!(!text.contains("audit"), "{text}");
    }

    /// D-18: with everything but the recorded pick held fixed, an open question's text
    /// is the same for either pick, and its scores and reason still show; so is the text
    /// of one that closed without an answer. Once it is answered, the pick shows.
    #[test]
    fn the_recorded_pick_cannot_change_open_ledger_text() {
        const QUESTION: &str = "Which store?";
        let labels = ["Use the queue", "Use the table"];
        let below = "top_probability_below_threshold";
        let answer = || Some(answered(T + 60, "q-1", "queue", "op", "operator_via_gate"));
        let close = || {
            Some(json!({
                "v": 1, "ts": T + 60, "phase": 54, "event": "question_closed",
                "stage": "plan", "question_id": "q-1", "reason": "run_stopped",
            }))
        };
        let text =
            |outcome: &str, reason: Option<&str>, pick: &str, ended: Option<Value>, keep: bool| {
                let mut object = scored(outcome, reason, pick, 0.91, Some(0.92));
                if reason == Some("material_impact") {
                    object["impact"] = json!(0.9);
                }
                object["impact_threshold"] = json!(0.5);
                if reason == Some("impact_check_failed") {
                    object["impact_failure"] = json!("timeout");
                }
                let mut events = vec![asked(
                    T,
                    "plan",
                    "q-1",
                    QUESTION,
                    options(("queue", labels[0]), ("table", labels[1])),
                    json!({"gate_id": "g-1", "auto_answer": object}),
                )];
                events.extend(ended);
                // `keep` undoes the fold's own hiding, so the view's rule is tested too.
                let lines = view_with(&events, |ledger| {
                    for entry in ledger.escalated.iter_mut().chain(&mut ledger.audited) {
                        if let (true, Some(object)) = (keep, entry.auto_answer.as_mut()) {
                            object["top_option"] = json!(pick);
                        }
                    }
                });
                block(&lines, QUESTION)
            };
        let open_scores = "(Jev 91%, needs 92%; pre-check 78%, needs 37%)";
        let cases = [
            (
                "escalated",
                Some(below),
                "Jev was unsure: 91%, needs 92%".to_string(),
            ),
            (
                "escalated",
                Some("material_impact"),
                "sent to you: material impact (impact 90%, limit 50%; Jev 91%, needs 92%; \
                 pre-check 78%, needs 37%)"
                    .to_string(),
            ),
            (
                "escalated",
                Some("impact_check_failed"),
                format!("sent to you: impact check failed: it timed out {open_scores}"),
            ),
            (
                "escalated",
                Some("recalibrating"),
                format!("sent to you: recalibration running {open_scores}"),
            ),
            (
                "escalated",
                Some("recalibration_unavailable"),
                format!("sent to you: recalibration unavailable {open_scores}"),
            ),
            (
                "audit",
                None,
                format!("test: open, Jev's pick is hidden until you answer {open_scores}"),
            ),
        ];
        for (outcome, reason, expected) in &cases {
            for keep in [false, true] {
                let open = text(outcome, *reason, "queue", None, keep);
                assert_eq!(
                    open,
                    text(outcome, *reason, "table", None, keep),
                    "{outcome} {reason:?}, pick kept: {keep}"
                );
                for label in labels {
                    assert!(!open.contains(label), "{label}:\n{open}");
                }
                assert!(
                    open.lines().any(|line| line.trim() == expected.as_str()),
                    "{expected}:\n{open}"
                );
                let closed = text(outcome, *reason, "queue", close(), keep);
                assert!(closed.contains("closed (run_stopped)"), "{closed}");
                assert_eq!(
                    closed,
                    text(outcome, *reason, "table", close(), keep),
                    "closed, {outcome} {reason:?}, pick kept: {keep}"
                );
            }
            // Control: the same two questions differ once they are answered.
            let settled = |pick: &str| text(outcome, *reason, pick, answer(), false);
            assert_ne!(settled("queue"), settled("table"), "{outcome} {reason:?}");
        }
        assert!(
            text("escalated", Some(below), "table", answer(), false)
                .contains("Jev was unsure: 91% for Use the table, needs 92%")
        );
        assert!(
            text(
                "escalated",
                Some("material_impact"),
                "table",
                answer(),
                false
            )
            .contains(
                "sent to you: material impact (impact 90%, limit 50%; Jev 91% for Use the table, \
                 needs 92%; pre-check 78%, needs 37%)"
            )
        );

        // Reasons without scores, and codes from older logs, still read as before.
        for (reason, expected) in [
            ("blocking_human", "only you may answer it (blocking-human)"),
            (
                "calibrated_escalate_all",
                "every question came to you (calibration: escalate all)",
            ),
            ("a_later_reason", "sent to you: a_later_reason"),
            (
                "ledger_unwritable",
                "Jev's answer could not be recorded, so it was not used",
            ),
        ] {
            let open = text("escalated", Some(reason), "queue", None, false);
            assert!(open.lines().any(|line| line.trim() == expected), "{open}");
        }
    }
}
