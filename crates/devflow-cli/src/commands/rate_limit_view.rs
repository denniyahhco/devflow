//! A rate-limit gate's reset and relaunch, rendered when printed (#505, D-14).
//!
//! A rate-limit gate's file records its kind and its not-before time (the
//! reset plus [`RATE_LIMIT_RELAUNCH_MARGIN_SECS`]), so the reset's distance and
//! whether DevFlow relaunches the stage by itself are computed at read time,
//! never baked in when the gate fired. The read-time reset replaces the stored
//! reset clause inside the printed context, so a gate file written before
//! #505, whose context carries a distance computed at fire time, prints its
//! reset once. Nothing here adds data to a gate or rewrites a gate file
//! (D-00e): every function takes text or a read gate and returns text.

use crate::pipeline_gate::rate_limit_timer_deadline;
use devflow_core::gates::{GateFile, GateKind};
use devflow_core::phase_id::PhaseId;
use devflow_core::reset_time::{RATE_LIMIT_RELAUNCH_MARGIN_SECS, format_utc};
use devflow_core::stage::Stage;
use devflow_core::state::State;
use devflow_core::workflow;
use std::path::Path;

/// The start of the reset clause a rate-limit gate's context carries, before
/// its UTC time.
const RESET_CLAUSE: &str = "the limit resets at ";

/// The tail a gate fired with an unreadable clock wrote after its reset time.
const CLOCK_UNREADABLE: &str =
    "; the system clock could not be read, so how far off that is is unknown";

/// `context` with its stored reset clause replaced by the read-time one
/// ([`reset_phrase`]), every other character kept. The reset is `not_before`
/// less the relaunch margin, and the clause is found by its exact UTC text, so
/// only a rate-limit gate's own clause is touched. The clause extends over the
/// distance a gate fired before #505 baked in after it (`, already passed`, or
/// `, in ` up to the next `;` or `.`) or the unreadable-clock tail. With no
/// `not_before`, or no such clause (a hand-written context), `context` is
/// returned unchanged.
pub(crate) fn live_context(context: &str, not_before: Option<i64>, now: i64) -> String {
    let Some(not_before) = not_before else {
        return context.to_string();
    };
    let reset = not_before.saturating_sub(RATE_LIMIT_RELAUNCH_MARGIN_SECS);
    let clause = format!("{RESET_CLAUSE}{}", format_utc(reset));
    let Some(start) = context.find(&clause) else {
        return context.to_string();
    };
    let after = start + clause.len();
    let rest = &context[after..];
    let stored_tail = match rest.strip_prefix(", ") {
        Some(distance) if distance.starts_with("already passed") => ", already passed".len(),
        Some(distance) if distance.starts_with("in ") => {
            ", ".len() + distance.find([';', '.']).unwrap_or(distance.len())
        }
        _ if rest.starts_with(CLOCK_UNREADABLE) => CLOCK_UNREADABLE.len(),
        _ => 0,
    };
    format!(
        "{}the limit {}{}",
        &context[..start],
        reset_phrase(reset, now),
        &context[after + stored_tail..]
    )
}

/// The reset as a UTC time and its distance from `now`: `resets <time> (in X)`
/// before it, `reset <time>, X ago` from it on.
pub(crate) fn reset_phrase(reset: i64, now: i64) -> String {
    let at = format_utc(reset);
    if now < reset {
        format!("resets {at} ({})", until(reset, now))
    } else {
        format!("reset {at}, {}", since(reset, now))
    }
}

/// The relaunch line of a rate-limit gate with a not-before time: DevFlow
/// relaunches the stage by itself at the not-before time while the run's one
/// automatic relaunch is unused ([`rate_limit_timer_deadline`]); once it is
/// spent, no automatic relaunch will come and the approve verb, which the
/// gate's way-on sentence names as relaunching the stage now, is named. Empty
/// for any other gate. The reset is never repeated here: it is in the context.
pub(crate) fn rate_limit_lines(state: &State, gate: &GateFile, _now: i64) -> Vec<String> {
    if gate.gate_kind != Some(GateKind::RateLimit) || gate.not_before.is_none() {
        return Vec::new();
    }
    let line = match rate_limit_timer_deadline(state, gate) {
        Some(at) => format!(
            "DevFlow relaunches the stage by itself at {}, with this run's one automatic \
             relaunch",
            format_utc(at)
        ),
        None => format!(
            "no automatic relaunch will come: this run's one automatic relaunch is spent; \
             `devflow gate approve {} --stage {}` relaunches the stage",
            gate.phase, gate.stage
        ),
    };
    vec![line]
}

/// The relaunch line of the gate at `phase`'s `stage` when its file is a
/// rate-limit gate's, read from the gate file and the run's state; `None` for
/// any other gate or a gate file that does not read. A state that cannot be
/// read is said, not taken as either answer.
pub(crate) fn gate_rate_limit_lines(
    project_root: &Path,
    phase: PhaseId,
    stage: Stage,
    now: i64,
) -> Option<Vec<String>> {
    let gate = crate::pipeline_gate::read_gate_file(project_root, phase, stage)?;
    if gate.gate_kind != Some(GateKind::RateLimit) {
        return None;
    }
    Some(match workflow::load_state(project_root, phase) {
        Ok(state) => rate_limit_lines(&state, &gate, now),
        Err(error) => vec![format!(
            "whether DevFlow relaunches the stage by itself is unknown: the run's state could \
             not be read ({error})"
        )],
    })
}

/// How far `reset` lies past `now`, in the two largest whole units that fit
/// (D-04): `in 2 d 5 h`, `in 1 h 5 m`, `in 4 m`, `in under a minute`, or
/// `already passed` once `reset` is not after `now`.
pub(crate) fn until(reset: i64, now: i64) -> String {
    let left = reset.saturating_sub(now);
    if left <= 0 {
        "already passed".to_string()
    } else {
        match two_units(left) {
            Some(units) => format!("in {units}"),
            None => "in under a minute".to_string(),
        }
    }
}

/// How long before `now` `reset` was, in the same units as [`until`]:
/// `2 d 5 h ago` down to `under a minute ago`.
pub(crate) fn since(reset: i64, now: i64) -> String {
    match two_units(now.saturating_sub(reset)) {
        Some(units) => format!("{units} ago"),
        None => "under a minute ago".to_string(),
    }
}

/// `secs` floored to the two largest whole units that fit (`2 d 5 h`,
/// `1 h 5 m`, `4 m`), or `None` below a minute.
pub(crate) fn two_units(secs: i64) -> Option<String> {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    if secs >= DAY {
        Some(format!("{} d {} h", secs / DAY, secs % DAY / HOUR))
    } else if secs >= HOUR {
        Some(format!("{} h {} m", secs / HOUR, secs % HOUR / MINUTE))
    } else if secs >= MINUTE {
        Some(format!("{} m", secs / MINUTE))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::mode::Mode;
    use devflow_core::state::AgentKind;
    use std::path::PathBuf;

    /// The reset every test uses: 2026-11-19 16:34 UTC.
    const R: i64 = 1_795_106_040;
    const HOUR: i64 = 3600;
    const MINUTE: i64 = 60;

    fn state(spent: bool) -> State {
        let mut state = State::new(
            PhaseId::new(5791),
            AgentKind::Claude,
            Mode::Supervise,
            PathBuf::from("/nonexistent"),
        );
        state.rate_limit_auto_relaunch_used = spent;
        state
    }

    fn gate(context: &str) -> GateFile {
        GateFile {
            phase: PhaseId::new(5791),
            stage: Stage::Code,
            context: context.to_string(),
            timestamp: "0".to_string(),
            gate_id: "g505".to_string(),
            gate_kind: Some(GateKind::RateLimit),
            gsd_status: None,
            not_before: Some(R + 60),
        }
    }

    /// The prefix every stored context below carries before its reset clause.
    const BEFORE: &str = "rate limited with no usable fallback; once this waiting runner has \
                          ended, `devflow resume --phase 5791` relaunches the stage; ";

    /// The near-reset text `rate_limit_gate_context` wrote before #505: the
    /// reset with a distance baked in when the gate fired.
    fn baked() -> String {
        format!(
            "{BEFORE}the limit resets at {}, in 2 h 8 m. Cause: x",
            format_utc(R)
        )
    }

    /// The fire-time text after #505: the reset with no distance.
    fn plain() -> String {
        format!("{BEFORE}the limit resets at {}. Cause: x", format_utc(R))
    }

    /// The text written when the clock could not be read at fire time.
    fn clockless() -> String {
        format!(
            "{BEFORE}the limit resets at {}; the system clock could not be read, so how far \
             off that is is unknown. Cause: x",
            format_utc(R)
        )
    }

    /// #505 boundary: at 2 h 8 m 59 s before the reset the clause reads
    /// `in 2 h 8 m`, and an unspent allowance relaunches at `not_before`.
    #[test]
    fn the_line_counts_down_before_the_reset() {
        let now = R - (2 * HOUR + 8 * MINUTE + 59);
        let shown = live_context(&plain(), Some(R + 60), now);
        let wanted = format!("the limit resets {} (in 2 h 8 m)", format_utc(R));
        assert!(shown.contains(&wanted), "{shown}");
        let lines = rate_limit_lines(&state(false), &gate(&plain()), now);
        let relaunch = format!(
            "DevFlow relaunches the stage by itself at {}",
            format_utc(R + 60)
        );
        assert!(
            lines.iter().any(|line| line.contains(&relaunch)),
            "{lines:?}"
        );
    }

    /// #505: hours after the reset the clause counts up, and a spent
    /// allowance says no automatic relaunch will come and names the verb.
    #[test]
    fn the_line_counts_up_after_the_reset() {
        let now = R + 8 * HOUR + 29 * MINUTE;
        let shown = live_context(&plain(), Some(R + 60), now);
        let wanted = format!("the limit reset {}, 8 h 29 m ago", format_utc(R));
        assert!(shown.contains(&wanted), "{shown}");
        let lines = rate_limit_lines(&state(true), &gate(&plain()), now);
        let said = lines.iter().any(|line| {
            line.contains("no automatic relaunch will come")
                && line.contains("one automatic relaunch is spent")
                && line.contains("`devflow gate approve 5791 --stage code`")
        });
        assert!(said, "{lines:?}");
    }

    /// #505 boundary: in the minute between the reset and `not_before` the
    /// clause counts up while the automatic relaunch is still pending.
    #[test]
    fn the_minute_between_reset_and_not_before_keeps_the_relaunch_pending() {
        let now = R + 30;
        let shown = live_context(&plain(), Some(R + 60), now);
        let wanted = format!("the limit reset {}, under a minute ago", format_utc(R));
        assert!(shown.contains(&wanted), "{shown}");
        let lines = rate_limit_lines(&state(false), &gate(&plain()), now);
        let relaunch = format!(
            "DevFlow relaunches the stage by itself at {}",
            format_utc(R + 60)
        );
        assert!(
            lines.iter().any(|line| line.contains(&relaunch)),
            "{lines:?}"
        );
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("no automatic relaunch")),
            "{lines:?}"
        );
    }

    /// #505 boundary: one second past `not_before` with the allowance spent,
    /// no automatic relaunch is promised. Control: the same moment unspent
    /// still names the automatic relaunch.
    #[test]
    fn a_spent_allowance_says_no_automatic_relaunch_will_come() {
        let now = R + 60 + 1;
        let lines = rate_limit_lines(&state(true), &gate(&plain()), now);
        assert!(
            lines
                .iter()
                .any(|line| line.contains("no automatic relaunch will come")),
            "{lines:?}"
        );
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("relaunches the stage by itself")),
            "{lines:?}"
        );
        let unspent = rate_limit_lines(&state(false), &gate(&plain()), now);
        assert!(
            unspent
                .iter()
                .any(|line| line.contains("relaunches the stage by itself")),
            "control: {unspent:?}"
        );
    }

    /// Review finding 9: a stored reset clause, in each form a gate file on
    /// disk can carry, is replaced by the read-time clause, never repeated.
    /// Control: a gate with no `not_before` keeps its context unchanged.
    #[test]
    fn a_stored_reset_clause_is_replaced_not_repeated() {
        let now = R + 8 * HOUR + 29 * MINUTE;
        let utc = format_utc(R);
        let live = format!("reset {utc}, 8 h 29 m ago");
        for stored in [baked(), plain(), clockless()] {
            let shown = live_context(&stored, Some(R + 60), now);
            assert!(!shown.contains("in 2 h 8 m"), "a stale distance: {shown}");
            assert_eq!(shown.matches(&utc).count(), 1, "{shown}");
            assert_eq!(shown.matches(&live).count(), 1, "{shown}");
            assert!(!shown.contains("could not be read"), "{shown}");
            assert!(shown.starts_with(&format!("{BEFORE}the limit ")), "{shown}");
            assert!(shown.ends_with(". Cause: x"), "{shown}");
            assert_eq!(live_context(&stored, None, now), stored, "control");
        }
    }

    /// #505 precision: both distances floor to the two largest whole units,
    /// with `under a minute` below 60 s.
    #[test]
    fn distances_floor_to_the_two_largest_units() {
        let now = 1_000_000;
        for (left, until_text, since_text) in [
            (
                2 * 86_400 + 5 * HOUR + 59 * MINUTE,
                "in 2 d 5 h",
                "2 d 5 h ago",
            ),
            (HOUR + 5 * MINUTE + 59, "in 1 h 5 m", "1 h 5 m ago"),
            (4 * MINUTE + 59, "in 4 m", "4 m ago"),
            (59, "in under a minute", "under a minute ago"),
        ] {
            assert_eq!(until(now + left, now), until_text);
            assert_eq!(since(now - left, now), since_text);
        }
        assert_eq!(until(now, now), "already passed");
    }
}
