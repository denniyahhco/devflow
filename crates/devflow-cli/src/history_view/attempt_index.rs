//! Associate retained stdout captures with phase launches in log append order.

use super::{field, name, ts};
use devflow_core::{agent_result, phase_id::PhaseId};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) struct Launch {
    pub(super) display_index: usize,
    pub(super) number: usize,
}

/// The phase's retained stdout paths in archive-stamp order.
pub(super) fn retained_attempts(project_root: &Path, phase: PhaseId) -> Vec<PathBuf> {
    let Ok(files) = std::fs::read_dir(agent_result::history_dir(project_root, phase)) else {
        return Vec::new();
    };
    let mut attempts: Vec<_> = files
        .flatten()
        .map(|file| file.path())
        .filter_map(|path| {
            let order = stamp_order(capture_stamp(&path)?)?;
            Some((order, path))
        })
        .collect();
    attempts.sort();
    attempts.into_iter().map(|(_, path)| path).collect()
}

/// An archive stamp `<nanos>-<sequence>` as its sort key.
fn stamp_order(stamp: &str) -> Option<(u128, u64)> {
    let mut parts = stamp.split('-');
    let nanos = parts.next()?.parse::<u128>().ok()?;
    let sequence = parts
        .next()
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0);
    Some((nanos, sequence))
}

fn capture_stamp(path: &Path) -> Option<&str> {
    path.file_name()?.to_str()?.strip_suffix("-stdout")
}

/// An exact marker names the preceding launch in append order. Keep the first
/// capture in archive order when several paths name the same launch. Unmatched
/// captures retain the timestamp fallback used for older archives.
pub(super) fn launch_captures<'a>(
    events: &[&Value],
    event_order: &[usize],
    attempts: &'a [PathBuf],
) -> HashMap<Launch, &'a PathBuf> {
    let mut positions: Vec<_> = event_order.iter().copied().enumerate().collect();
    positions.sort_unstable_by_key(|&(_, line)| line);

    let mut launches = HashMap::new();
    let mut archived = HashMap::new();
    let mut previous_launch = None;
    for (display_index, _) in positions {
        let event = events[display_index];
        match name(event) {
            "stage_launched" => {
                let launch = Launch {
                    display_index,
                    number: launches.len() + 1,
                };
                launches.insert(display_index, launch);
                previous_launch = Some(launch);
            }
            "capture_archived" => {
                if let Some(stamp) = field(event, "stamp") {
                    archived.entry(stamp).or_insert(previous_launch);
                }
            }
            _ => {}
        }
    }

    let mut captures = HashMap::new();
    for path in attempts {
        let Some(stamp) = capture_stamp(path) else {
            continue;
        };
        let launch = match archived.get(stamp) {
            Some(launch) => *launch,
            None => stamp_order(stamp).and_then(|(nanos, _)| {
                let at = i64::try_from(nanos / 1_000_000_000).ok()?;
                let index = events
                    .iter()
                    .rposition(|event| name(event) == "stage_launched" && ts(event) < at)?;
                launches.get(&index).copied()
            }),
        };
        if let Some(launch) = launch {
            captures.entry(launch).or_insert(path);
        }
    }
    captures
}
