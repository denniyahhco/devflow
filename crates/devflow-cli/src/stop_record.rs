//! The runner's stop record (#527, D-08, D-34): the runner records its stop in the
//! state before it claims a clean stop. It exits
//! [`STOPPED_EXIT_CODE`](devflow_core::stop::STOPPED_EXIT_CODE) (143, the unit's
//! `SuccessExitStatus`) only for a stop that is on disk, and never for a stop that is
//! not: that one exits [`STOP_UNRECORDED_EXIT_CODE`], which the unit's manager counts
//! as a failure.

/// The exit code of a runner whose stop could not be recorded (#527, D-08): not
/// `SuccessExitStatus`, so the unit's manager counts the run as failed.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "RED stand-in: the runner does not use it yet")
)]
pub(crate) const STOP_UNRECORDED_EXIT_CODE: i32 = 1;

/// D-34's fault seam for the stop write: under `#[cfg(test)]`, a set
/// `DEVFLOW_TEST_FAIL_STOP_WRITE` fails the runner's stop-record write before
/// anything is written. The parent test sets it on the runner child it spawns.
#[cfg(test)]
pub(crate) fn stop_write_fault() -> Option<String> {
    std::env::var_os("DEVFLOW_TEST_FAIL_STOP_WRITE")
        .map(|_| "the stop write failed: DEVFLOW_TEST_FAIL_STOP_WRITE is set".to_string())
}

/// The release twin of the fault seam: no fault, ever.
#[cfg(not(test))]
pub(crate) fn stop_write_fault() -> Option<String> {
    None
}
