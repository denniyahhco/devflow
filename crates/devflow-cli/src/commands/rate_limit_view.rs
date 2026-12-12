//! A rate-limit gate's reset and relaunch, rendered when printed (#505, D-14).

use devflow_core::gates::GateFile;
use devflow_core::state::State;

/// The stored context with its reset clause replaced by the read-time one.
pub(crate) fn live_context(context: &str, _not_before: Option<i64>, _now: i64) -> String {
    context.to_string()
}

/// The reset as a UTC time and its distance from `now`.
pub(crate) fn reset_phrase(_reset: i64, _now: i64) -> String {
    String::new()
}

/// Whether DevFlow relaunches the stage by itself.
pub(crate) fn rate_limit_lines(_state: &State, _gate: &GateFile, _now: i64) -> Vec<String> {
    Vec::new()
}

/// How far `reset` lies past `now`.
pub(crate) fn until(_reset: i64, _now: i64) -> String {
    String::new()
}

/// How long ago `reset` was, at `now`.
pub(crate) fn since(_reset: i64, _now: i64) -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::gates::GateKind;
    use devflow_core::mode::Mode;
    use devflow_core::phase_id::PhaseId;
    use devflow_core::reset_time::format_utc;
    use devflow_core::stage::Stage;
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
