//! `devflow init` (#261): set a GSD project up for DevFlow.

use crate::CliError;
use std::path::Path;

/// `devflow init [--base <branch>] [PROJECT]`.
pub(crate) fn init(_project: &Path, _base: Option<&str>) -> Result<(), CliError> {
    let _ = gitignore_target(b"", &[]);
    Err(CliError::Message("init is not built yet".to_string()))
}

/// What the base's root `.gitignore` becomes.
fn gitignore_target(_committed: &[u8], _missing: &[&str]) -> Vec<u8> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D-05, D-08: the new file is the committed bytes, a newline when they lack one, and
    /// one line for each missing rule. Nothing else goes in, so a second run over the same
    /// commit gives the same file.
    #[test]
    fn the_target_is_the_committed_bytes_plus_the_missing_lines() {
        let two = [".devflow/", "devflow.toml"];
        let rows: [(&[u8], &[&str], &[u8]); 5] = [
            (b"", &two, b".devflow/\ndevflow.toml\n"),
            (b"target/\n", &two, b"target/\n.devflow/\ndevflow.toml\n"),
            (b"target/", &two, b"target/\n.devflow/\ndevflow.toml\n"),
            (
                b".devflow/\n# mine\n.worktrees/\n",
                &[".planning/state.json", "devflow.toml"],
                b".devflow/\n# mine\n.worktrees/\n.planning/state.json\ndevflow.toml\n",
            ),
            (b"\xff\r\n", &[".devflow/"], b"\xff\r\n.devflow/\n"),
        ];
        for (committed, missing, target) in rows {
            assert_eq!(
                gitignore_target(committed, missing),
                target,
                "{:?}",
                String::from_utf8_lossy(committed)
            );
        }
    }
}
