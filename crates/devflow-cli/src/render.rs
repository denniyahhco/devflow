//! The shared colour rule and state painting for the CLI's text output (#513, #503,
//! D-16, D-33).

use std::ffi::OsStr;

/// Whether output to stdout may carry colour.
pub(crate) fn colour_enabled(_stdout_is_terminal: bool, _no_color: Option<&OsStr>) -> bool {
    true
}

/// How a run's state is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunLook {
    /// The run waits on the operator.
    WaitingForYou,
    /// The run is working.
    Running,
    /// The run was stopped and can be continued.
    Stopped,
    /// The run finished.
    Finished,
    /// The run crashed, or what it is could not be read.
    Failed,
}

/// `text` painted for `look` when `colour` is on.
pub(crate) fn paint(_look: RunLook, text: &str, _colour: bool) -> String {
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_is_off_without_a_terminal() {
        assert!(!colour_enabled(false, None));
        assert!(!colour_enabled(false, Some(OsStr::new(""))));
        for look in [
            RunLook::WaitingForYou,
            RunLook::Running,
            RunLook::Stopped,
            RunLook::Finished,
            RunLook::Failed,
        ] {
            assert_eq!(paint(look, "phase 7 · Code", false), "phase 7 · Code");
        }
        // Control: with colour on, the text is wrapped in an escape.
        assert_ne!(
            paint(RunLook::WaitingForYou, "phase 7 · Code", true),
            "phase 7 · Code"
        );
    }

    #[test]
    fn a_non_empty_no_color_turns_colour_off() {
        assert!(!colour_enabled(true, Some(OsStr::new("1"))));
        assert!(!colour_enabled(true, Some(OsStr::new("false"))));
    }

    #[test]
    fn an_empty_no_color_leaves_the_terminal_rule() {
        assert!(colour_enabled(true, Some(OsStr::new(""))));
        assert!(colour_enabled(true, None));
    }
}
