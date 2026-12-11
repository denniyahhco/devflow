//! What a refused `start` undoes (#370, #349; D-09, D-33): a `start` that fails after
//! forking its run (the stale-build refusal is the case that strands one) removes the
//! phase worktree and `feature/phase-NN` branch it recorded creating, so the next start
//! is not refused as a leftover. It removes only what this call recorded in
//! [`StartCreated`], never anything chosen by name or ancestry, and deletes a branch only
//! while it has no commit beyond the base, measured just before. Whatever it does not
//! remove it keeps and names with `devflow discard --phase N`.

use devflow_core::config::GitFlowConfig;
use devflow_core::git::GitFlow;
use devflow_core::phase_id::PhaseId;
use devflow_core::worktree;
use std::path::{Path, PathBuf};

use crate::phase_worktree::unmerged_commits;

/// What one `start` call created before it could fail, filled by `start_reserved` as
/// each step succeeds. Empty fields mean the step did not run or did not succeed, so
/// there is nothing of it to undo.
#[derive(Debug, Default)]
pub(crate) struct StartCreated {
    /// The resolved base the phase branch was cut from: a created branch is deleted
    /// only while it has no commit beyond it.
    pub(crate) base: String,
    /// The phase worktree `ensure_phase_worktree` added.
    pub(crate) worktree: Option<PathBuf>,
    /// The phase branch this call created (in the worktree, or by `feature_start`).
    pub(crate) branch: Option<String>,
}

/// Undo what `created` records, for a `start` of `phase` that returned an error. Returns
/// the lines `start` prints on stderr: one per removal, and one naming
/// `devflow discard --phase N` for anything kept.
pub(crate) fn undo_refused_start(
    project_root: &Path,
    phase: PhaseId,
    created: &StartCreated,
) -> Vec<String> {
    let mut lines = Vec::new();
    let (Some(wt), Some(branch)) = (created.worktree.as_deref(), created.branch.as_deref()) else {
        return lines;
    };
    let git = GitFlow::with_config(
        project_root,
        GitFlowConfig {
            develop: created.base.clone(),
            ..GitFlowConfig::default()
        },
    );
    let keep = |why: String| {
        format!(
            "start: kept the worktree {} and branch `{branch}` that this refused start \
             created ({why}); run `devflow discard --phase {phase}` to remove them",
            wt.display()
        )
    };
    match git.commits_not_in_develop(branch) {
        Ok(0) => {}
        Ok(count) => {
            lines.push(keep(unmerged_commits(count, &created.base)));
            return lines;
        }
        Err(err) => {
            lines.push(keep(format!(
                "its commits beyond `{}` could not be counted: {err}",
                created.base
            )));
            return lines;
        }
    }
    if let Err(err) = worktree::remove(project_root, wt, false) {
        lines.push(keep(format!("the worktree could not be removed: {err}")));
        return lines;
    }
    lines.push(format!(
        "start: removed the worktree {} that this refused start created",
        wt.display()
    ));
    // Just measured: the branch has no commit beyond the base, so `-D` loses nothing.
    match git.delete_branch(branch, true) {
        Ok(()) => lines.push(format!(
            "start: removed the branch `{branch}` that this refused start created"
        )),
        Err(err) => lines.push(format!(
            "start: kept the branch `{branch}` that this refused start created (it could \
             not be deleted: {err}); run `devflow discard --phase {phase}` to remove it"
        )),
    }
    lines
}
