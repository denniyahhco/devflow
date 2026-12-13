//! The phase's machine-global roots registry entry as `devflow discard` sees it
//! (#421, D-10): a discard item it lists, reads and removes through a fallible path.
//!
//! `registry::deregister` swallows every error, which is right for its best-effort
//! callers and wrong for discard: a discard that left the entry behind read as clean,
//! and a rerun refused with nothing to discard before it reached the registry. Here
//! only a missing cache directory or a `NotFound` reads as no entry; any other error
//! is returned naming the entry's path, so discard refuses or fails instead of
//! reporting a clean discard.

use devflow_core::phase_id::PhaseId;
use devflow_core::registry;
use std::path::{Path, PathBuf};

/// The roots registry entry for `(project_root, phase)` under `cache`, when one is
/// there. `Ok(None)` when there is no cache directory or nothing is at the entry's
/// path (`NotFound`); for anything else that keeps the entry from being read, an
/// error that reads `the roots registry entry <path> could not be read (<error>)`.
pub(crate) fn entry(
    cache: Option<&Path>,
    project_root: &Path,
    phase: PhaseId,
) -> Result<Option<PathBuf>, String> {
    let Some(cache) = cache else {
        return Ok(None);
    };
    let path = registry::entry_path_in(cache, project_root, phase);
    match path.symlink_metadata() {
        Ok(_) => Ok(Some(path)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!(
            "the roots registry entry {} could not be read ({err})",
            path.display()
        )),
    }
}

/// Remove the roots registry entry for `(project_root, phase)` under `cache`. A
/// missing cache directory or entry is success; a failure reads `could not remove the
/// roots registry entry <path>: <error>`.
pub(crate) fn remove(
    cache: Option<&Path>,
    project_root: &Path,
    phase: PhaseId,
) -> Result<(), String> {
    let Some(cache) = cache else {
        return Ok(());
    };
    registry::deregister_in(cache, project_root, phase).map_err(|err| {
        format!(
            "could not remove the roots registry entry {}: {err}",
            registry::entry_path_in(cache, project_root, phase).display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHASE: PhaseId = PhaseId::new(7);

    /// An entry that is a directory cannot be unlinked (EISDIR, even as root): the
    /// removal fails and the error names the entry's path.
    #[test]
    fn removing_an_entry_that_cannot_be_unlinked_names_it() {
        let cache = tempfile::tempdir().unwrap();
        let root = Path::new("/a/project");
        let path = registry::entry_path_in(cache.path(), root, PHASE);
        std::fs::create_dir_all(&path).unwrap();

        let error = remove(Some(cache.path()), root, PHASE)
            .expect_err("removing a directory entry succeeded");
        assert!(
            error.contains(&path.display().to_string()),
            "the error does not name the entry: {error}"
        );
        assert!(path.exists(), "the directory entry was removed");
    }

    /// No entry is `Ok(None)`, and removing it is success. Control: a registered entry
    /// is `Ok(Some(path))` and removes, after which it is `Ok(None)` again.
    #[test]
    fn an_absent_entry_is_none_and_removes_cleanly() {
        let cache = tempfile::tempdir().unwrap();
        let root = Path::new("/a/project");
        assert_eq!(entry(Some(cache.path()), root, PHASE), Ok(None));
        assert_eq!(entry(None, root, PHASE), Ok(None));
        assert_eq!(remove(Some(cache.path()), root, PHASE), Ok(()));

        registry::register_in(cache.path(), root, PHASE).unwrap();
        let path = registry::entry_path_in(cache.path(), root, PHASE);
        assert_eq!(
            entry(Some(cache.path()), root, PHASE),
            Ok(Some(path.clone()))
        );
        assert_eq!(remove(Some(cache.path()), root, PHASE), Ok(()));
        assert!(!path.exists(), "control: the entry was not removed");
        assert_eq!(entry(Some(cache.path()), root, PHASE), Ok(None));
    }

    /// Review finding 10: a regular file where `roots/` belongs makes the entry's
    /// metadata read fail with ENOTDIR, not NotFound. That is an error naming the
    /// entry's path, never "no entry".
    #[test]
    fn an_entry_that_cannot_be_read_is_an_error_naming_it() {
        let cache = tempfile::tempdir().unwrap();
        let root = Path::new("/a/project");
        std::fs::write(registry::roots_dir_in(cache.path()), "not a directory").unwrap();
        let path = registry::entry_path_in(cache.path(), root, PHASE);

        let error = entry(Some(cache.path()), root, PHASE)
            .expect_err("an unreadable entry read as no entry");
        assert!(
            error.contains(&path.display().to_string()),
            "the error does not name the entry: {error}"
        );
    }
}
