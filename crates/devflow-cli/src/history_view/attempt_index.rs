//! Associate retained stdout captures with phase launches in log append order.

use super::{field, name};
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

/// Match retained paths to exact markers with one stamp per launch and one launch per stamp.
pub(super) fn launch_captures<'a>(
    events: &[&Value],
    event_order: &[usize],
    attempts: &'a [PathBuf],
) -> HashMap<Launch, &'a PathBuf> {
    let mut positions: Vec<_> = event_order.iter().copied().enumerate().collect();
    positions.sort_unstable_by_key(|&(_, line)| line);

    // Check claims from the entire event snapshot. A pruned path can still
    // have a recorded claim that makes a surviving path ambiguous.
    let mut stamp_owners = HashMap::new();
    let mut launch_stamps = HashMap::new();
    let mut previous_launch = None;
    let mut launch_number = 0;
    for (display_index, _) in positions {
        let event = events[display_index];
        match name(event) {
            "stage_launched" => {
                launch_number += 1;
                previous_launch = Some(Launch {
                    display_index,
                    number: launch_number,
                });
            }
            "capture_archived" => {
                let Some(stamp) = field(event, "stamp") else {
                    continue;
                };
                let owner = stamp_owners.entry(stamp).or_insert(previous_launch);
                if *owner != previous_launch {
                    *owner = None;
                }
                if let Some(launch) = previous_launch {
                    let claim = launch_stamps.entry(launch).or_insert(Some(stamp));
                    if *claim != Some(stamp) {
                        *claim = None;
                    }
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
        if let Some(Some(launch)) = stamp_owners.get(stamp)
            && launch_stamps.get(launch).copied().flatten() == Some(stamp)
        {
            captures.insert(*launch, path);
        }
    }
    captures
}
