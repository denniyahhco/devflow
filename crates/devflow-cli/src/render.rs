//! The shared colour rule and state painting for the CLI's text output (#513, #503,
//! D-16, D-33).
//!
//! One colour rule serves every view: colour is on only when stdout is a terminal and
//! `NO_COLOR` is unset or empty (no-color.org: a set, non-empty `NO_COLOR` turns colour
//! off, whatever its value). Colour is raw SGR codes; no terminal crate is used. Only
//! [`paint`] adds an escape, so agent text, which is sanitised before it reaches a
//! view, never carries one. The option renderer stays `question_letters::option_lines`.

use std::ffi::OsStr;
use std::io::IsTerminal;

/// Whether output to stdout may carry colour: a terminal, with `NO_COLOR` unset or
/// empty.
pub(crate) fn colour_enabled(stdout_is_terminal: bool, no_color: Option<&OsStr>) -> bool {
    stdout_is_terminal && no_color.is_none_or(OsStr::is_empty)
}

/// [`colour_enabled`] for this process's stdout and its `NO_COLOR`.
pub(crate) fn colour_for_stdout() -> bool {
    colour_enabled(
        std::io::stdout().is_terminal(),
        std::env::var_os("NO_COLOR").as_deref(),
    )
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

impl RunLook {
    /// The SGR parameters for this look: bold yellow, green, cyan, blue and bold red.
    fn sgr(self) -> &'static str {
        match self {
            RunLook::WaitingForYou => "1;33",
            RunLook::Running => "32",
            RunLook::Stopped => "36",
            RunLook::Finished => "34",
            RunLook::Failed => "1;31",
        }
    }
}

/// `text` painted for `look` when `colour` is on, else `text` unchanged.
pub(crate) fn paint(look: RunLook, text: &str, colour: bool) -> String {
    if colour {
        format!("\u{1b}[{}m{text}\u{1b}[0m", look.sgr())
    } else {
        text.to_string()
    }
}

/// The status mark that leads a `doctor` line (#503): a passed check, a failed one, a
/// warning, or a note that carries no mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    /// A check that passed: a green `✓`.
    Ok,
    /// A check that failed: a red `✗`.
    Fail,
    /// A warning: a yellow `!`.
    Warn,
    /// Information, not a check: no mark.
    Note,
}

impl Mark {
    /// The mark's character; empty for a note.
    fn glyph(self) -> &'static str {
        match self {
            Mark::Ok => "✓",
            Mark::Fail => "✗",
            Mark::Warn => "!",
            Mark::Note => "",
        }
    }

    /// The SGR parameters for the mark: green, red and yellow; `None` for a note.
    fn sgr(self) -> Option<&'static str> {
        match self {
            Mark::Ok => Some("32"),
            Mark::Fail => Some("31"),
            Mark::Warn => Some("33"),
            Mark::Note => None,
        }
    }
}

/// One `doctor` line (#503): the mark, then `label` padded to `label_width`
/// characters, then `detail`. Width is counted in characters, not bytes, so a
/// three-byte `✓` still takes one column and every detail starts at the same column.
/// A label longer than `label_width` pushes its detail right; an empty detail adds no
/// padding. A note has no mark. With `colour` on, only the mark is painted.
pub(crate) fn mark_line(
    mark: Mark,
    label: &str,
    detail: &str,
    label_width: usize,
    colour: bool,
) -> String {
    let mut line = match mark.sgr() {
        Some(sgr) if colour => format!("\u{1b}[{sgr}m{}\u{1b}[0m ", mark.glyph()),
        Some(_) => format!("{} ", mark.glyph()),
        None => String::new(),
    };
    line.push_str(label);
    if !detail.is_empty() {
        let pad = label_width.saturating_sub(label.chars().count());
        line.extend(std::iter::repeat_n(' ', pad));
        line.push(' ');
        line.push_str(detail);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_line_aligns_by_characters_not_bytes() {
        let ok = mark_line(Mark::Ok, "cargo", "1.97.1", 10, false);
        let fail = mark_line(Mark::Fail, "gh", "missing", 10, false);
        assert!(ok.starts_with("✓ "), "the mark leads: {ok:?}");
        assert!(fail.starts_with("✗ "), "the mark leads: {fail:?}");
        // `✓` and `✗` are three bytes each in UTF-8 but one column on screen.
        let column = |line: &str, detail: &str| {
            let at = line.find(detail).expect("the detail is on the line");
            line[..at].chars().count()
        };
        assert_eq!(
            column(&ok, "1.97.1"),
            column(&fail, "missing"),
            "details start at one column:\n{ok}\n{fail}"
        );
        assert_eq!(column(&ok, "1.97.1"), 2 + 10 + 1, "{ok:?}");
        // Control: with colour on, only the mark is wrapped in an escape.
        let painted = mark_line(Mark::Ok, "cargo", "1.97.1", 10, true);
        assert!(painted.starts_with('\u{1b}'), "{painted:?}");
        assert!(painted.ends_with("cargo      1.97.1"), "{painted:?}");
        assert_eq!(
            mark_line(Mark::Note, "a note", "", 10, true),
            "a note",
            "a note carries no mark and no escape"
        );
    }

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
