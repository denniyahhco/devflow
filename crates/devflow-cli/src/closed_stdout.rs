//! The binary's own `println!` and `print!` (#495, D-14, REVIEWS finding 3).
//!
//! `devflow status | rg -m1 …` used to panic with `failed printing to stdout: Broken
//! pipe` once the reader closed: Rust ignores SIGPIPE, so std's `println!` panics on
//! EPIPE, and the binary has well over a hundred of them. Restoring SIGPIPE's default
//! disposition would kill the process at its first write instead, which cuts a
//! mutating verb off part-way: `discard` prints its listing before it removes
//! anything, and `cleanup` prints while it removes (REVIEWS finding 3).
//!
//! So every print of the binary goes through this one module. `main.rs` declares it
//! first, under `#[macro_use]`, so its macros shadow std's in every module declared
//! after it (macro_rules scope is textual). Once `run()` has called [`enable`], a
//! broken pipe is swallowed: the verb finishes its work and exits with the status it
//! gives with stdout open. Any other print error still panics with std's text, and
//! before [`enable`] (the runner and the ask server never call it) a broken pipe
//! panics too, exactly as std's macros do.
//!
//! The SIGPIPE disposition is left alone, so spawned agents, the runner and the ask
//! server keep today's. The macros and [`print`] are compiled out of test builds, so
//! libtest keeps capturing unit-test output through std's macros; the e2e tests run
//! their production path through the built binary.

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether a broken pipe on stdout is swallowed; set once by [`enable`].
static TOLERANT: AtomicBool = AtomicBool::new(false);

/// Swallow a broken pipe on stdout from here on (#495, D-14). `run()` calls it once,
/// right after parsing, for every command that tolerates a closed stdout.
pub(crate) fn enable() {
    TOLERANT.store(true, Ordering::Relaxed);
}

/// Whether a print that failed with `error` is swallowed: only a broken pipe, and
/// only when `tolerant`.
pub(crate) fn swallows(error: &std::io::Error, tolerant: bool) -> bool {
    tolerant && error.kind() == std::io::ErrorKind::BrokenPipe
}

/// Write `args`, then a newline when `newline`, to stdout under one lock. A failure
/// [`swallows`] refuses panics with std's text.
#[cfg(not(test))]
pub(crate) fn print(args: std::fmt::Arguments<'_>, newline: bool) {
    use std::io::Write as _;
    let mut stdout = std::io::stdout().lock();
    let written = stdout.write_fmt(args).and_then(|()| {
        if newline {
            stdout.write_all(b"\n")
        } else {
            Ok(())
        }
    });
    if let Err(error) = written
        && !swallows(&error, TOLERANT.load(Ordering::Relaxed))
    {
        panic!("failed printing to stdout: {error}");
    }
}

/// std's `println!`, printing through [`print`].
#[cfg(not(test))]
macro_rules! println {
    () => {
        $crate::closed_stdout::print(format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::closed_stdout::print(format_args!($($arg)*), true)
    };
}

/// std's `print!`, printing through [`print`].
#[cfg(not(test))]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::closed_stdout::print(format_args!($($arg)*), false)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #495 (D-14): only a broken pipe is swallowed, and only once tolerance is on.
    #[test]
    fn only_a_broken_pipe_is_swallowed_and_only_when_tolerant() {
        let broken = std::io::Error::from(std::io::ErrorKind::BrokenPipe);
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(
            swallows(&broken, true),
            "a tolerant broken pipe is swallowed"
        );
        assert!(
            !swallows(&broken, false),
            "a broken pipe before tolerance panics"
        );
        assert!(
            !swallows(&denied, true),
            "another print error still panics when tolerant"
        );
    }
}
