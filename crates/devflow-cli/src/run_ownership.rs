//! What a refused `start` undoes (#370, #349; D-09, D-33): a `start` that fails after
//! forking its run (the stale-build refusal is the case that strands one) removes the
//! phase worktree and `feature/phase-NN` branch it recorded creating, and puts the
//! primary checkout back where a `--no-worktree` start found it, so the next start is not
//! refused as a leftover. That holds too when git creates them and then reports a failure
//! ([`record_failed_fork`], #655). It removes only what this call recorded in [`StartCreated`],
//! never anything chosen by name or ancestry, and deletes a branch only while it has no
//! commit beyond the one it was forked from, measured just before. Whatever it does not remove it keeps and
//! names with `devflow discard --phase N`.
//!
//! It also holds [`LivenessKeep`], how `cleanup` tells a run confirmed live (a keep)
//! from a liveness it could not settle (a failure) (#497, D-14).
//!
//! And it holds what `cleanup` may remove (#177, D-05): only what a run record names. A
//! run record is a `.devflow/state-NN.json` file, or a registry entry whose project root
//! is this project ([`recorded_phases`]). The merged-branch sweep deletes only a recorded
//! phase's derived `feature/phase-NN` ([`sweep_recorded_merged_branches`]), never a branch
//! chosen by its name prefix or by its ancestry, so a recovery ref or a hand-made branch
//! survives whatever its merge state. A worktree is removed only at the exact path a
//! loaded run state recorded ([`recorded_worktree_phase`]): no directory-name parse and
//! no branch match joins a worktree to a record. Every other worktree is kept and named
//! ([`unrecorded_worktree_keep_line`]). Cleanup's state-only lines name the phase's
//! derived worktree only when Git lists it and its directory exists
//! ([`dead_reservation_removed_line`], [`kept_state_keep_reason`], WR-01).

use devflow_core::git::{GitFlow, Revision};
use devflow_core::phase_id::PhaseId;
use devflow_core::state::State;
use devflow_core::{registry, workflow, worktree};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::CliError;
use crate::commands::{local_branch_exists, merge_not_checked, recreate_base};
use crate::staleness::run_git_stdout;

/// What one `start` call created before it could fail, filled by `start_reserved` as
/// each step succeeds, and by [`record_failed_fork`] when git created something and then
/// reported a failure. Empty fields mean there is nothing of it to undo.
#[derive(Debug, Default)]
pub(crate) struct StartCreated {
    /// The commit the phase branch was cut from: a created branch is deleted only while
    /// it has no commit beyond it.
    pub(crate) fork_point: Option<Revision>,
    /// The phase worktree `ensure_phase_worktree` added.
    pub(crate) worktree: Option<PathBuf>,
    /// The phase branch this call created (in the worktree, or by `feature_start_at`).
    pub(crate) branch: Option<String>,
    /// A phase branch that appeared while this call's fork failed, with nothing to show
    /// that this call made it: named, never removed.
    pub(crate) unproven_branch: Option<String>,
    /// What the primary checkout had checked out before a `--no-worktree` start's
    /// `feature_start_at` switched it: a branch name, or a commit when HEAD was detached.
    pub(crate) prior_checkout: Option<String>,
}

/// Why `cleanup` keeps a phase whose liveness it read (#497, 54.8 D-14). A held runner
/// lock is a run confirmed live: keeping it is the correct outcome, so it is a keep and
/// does not make `cleanup` exit non-zero. Anything that leaves liveness unknown (an
/// answer that cannot be read, a unit that does not read inactive within the wait, a
/// unit that reads stopping again) is unsettled and does. Each carries the reason text
/// `cleanup` prints on stderr.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LivenessKeep {
    /// The phase's runner holds its runner lock.
    Live(String),
    /// A live run cannot be ruled out.
    Unsettled(String),
}

/// The phases a run record names for `project_root` (#177, D-05): every phase with a
/// `.devflow/state-NN.json` file, and every phase of a registry entry whose project root
/// is this one. The roots are compared after `std::fs::canonicalize` of both, each side
/// falling back to the path as given; another project's entries are ignored.
pub(crate) fn recorded_phases(project_root: &Path) -> BTreeSet<PhaseId> {
    let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let this = canonical(project_root);
    let mut phases: BTreeSet<PhaseId> = workflow::state_file_phases(project_root)
        .into_iter()
        .collect();
    phases.extend(
        registry::load_roots()
            .into_iter()
            .filter(|entry| canonical(&entry.project_root) == this)
            .map(|entry| entry.phase),
    );
    phases
}

/// The branch a run record of `phase` names: its derived `feature/phase-NN`.
pub(crate) fn recorded_branch(phase: PhaseId) -> String {
    format!(
        "{}phase-{padded}",
        devflow_core::config::FEATURE_PREFIX,
        padded = phase.padded()
    )
}

/// What [`sweep_recorded_merged_branches`] did, for cleanup's summary line and exit
/// code (#561). A branch it passed over without taking the phase's guard (absent,
/// checked out, unmerged, or of a phase the per-phase pass kept) is in none of them,
/// except one it could not compare ([`Self::kept_base_gone`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SweepReport {
    /// Merged branches deleted.
    pub(crate) deleted: usize,
    /// Merged branches kept because their phase's run is live: a keep, not a failure.
    pub(crate) kept_live: usize,
    /// Merged branches kept because liveness did not settle, the holder was not
    /// claimed, the checkouts did not read, or the delete failed: cleanup exits
    /// non-zero for each.
    pub(crate) failed: usize,
    /// Branches kept because the project's base is gone, so their merge cannot be checked
    /// (D-13.5): a keep, not a failure, since asking again would not change the answer.
    pub(crate) kept_base_gone: usize,
}

impl SweepReport {
    /// Every branch the sweep kept and named on stderr.
    pub(crate) fn kept(&self) -> usize {
        self.kept_live + self.failed + self.kept_base_gone
    }
}

/// Delete the merged derived branch of each phase in `recorded` whose state file is gone
/// after `cleanup`'s per-phase pass (#177, D-05). A branch is skipped when it does not
/// exist, when any checkout has it checked out, or when it has a commit not in `git`'s
/// trunk (or that count does not read); otherwise it is deleted, having just measured
/// zero commits beyond the trunk, and the line names that trunk: `base`, the project's
/// base, since no state is left to name the run's own. Once `base` no longer exists there
/// is nothing to compare with, so a branch no checkout holds is kept and named, with the
/// base's recreation as the way on, and no guard is taken for it (D-13.5). No other
/// branch is considered, whatever its name or merge state. A phase in `kept` (one
/// cleanup's per-phase pass kept) is passed over, and every other phase is deleted only
/// under `guard` (its foreground holder, after a liveness check, #553): a live run is
/// passed over, and a guard that cannot settle liveness or claim the holder keeps the
/// branch as a failure. Returns what it did ([`SweepReport`]): each kept branch is named
/// on stderr, and cleanup exits non-zero for the failed ones (#552).
pub(crate) fn sweep_recorded_merged_branches<H>(
    project_root: &Path,
    git: &GitFlow,
    base: &str,
    recorded: &BTreeSet<PhaseId>,
    kept: &BTreeSet<PhaseId>,
    guard: impl Fn(PhaseId) -> Result<H, LivenessKeep>,
) -> Result<SweepReport, CliError> {
    let mut report = SweepReport::default();
    let checkouts = worktree::list(project_root)?;
    // An answer git could not give is left to the count below, which then keeps the branch.
    let base_gone = matches!(local_branch_exists(project_root, base), Ok(false));
    for &phase in recorded {
        if kept.contains(&phase) || workflow::state_path(project_root, phase).exists() {
            continue;
        }
        let branch = recorded_branch(phase);
        let unheld = |checkouts: &[worktree::WorktreeInfo]| {
            !workflow::state_path(project_root, phase).exists()
                && git.branch_exists(&branch)
                && !checkouts
                    .iter()
                    .any(|wt| wt.branch.as_deref() == Some(branch.as_str()))
        };
        if base_gone {
            if unheld(&checkouts) {
                eprintln!(
                    "keeping branch {branch} of phase {phase}: it {}; {}, then run `devflow \
                     cleanup` again",
                    merge_not_checked(&workflow::Existing::Missing, base),
                    recreate_base(base)
                );
                report.kept_base_gone += 1;
            }
            continue;
        }
        let eligible = |checkouts: &[worktree::WorktreeInfo]| {
            unheld(checkouts) && matches!(git.commits_not_in_develop(&branch), Ok(0))
        };
        // Judged once before the guard, so a phase with nothing to sweep takes no holder,
        // and again under it, so nothing that changed in between is deleted.
        if !eligible(&checkouts) {
            continue;
        }
        let _hold = match guard(phase) {
            Ok(hold) => hold,
            Err(LivenessKeep::Live(why)) => {
                eprintln!("keeping merged branch {branch} of phase {phase}: {why}");
                report.kept_live += 1;
                continue;
            }
            Err(LivenessKeep::Unsettled(why)) => {
                eprintln!("keeping merged branch {branch} of phase {phase}: {why}");
                report.failed += 1;
                continue;
            }
        };
        // The checkouts are read again under the holder: one may have changed during the
        // liveness read's wait.
        let now = match worktree::list(project_root) {
            Ok(now) => now,
            Err(err) => {
                eprintln!(
                    "keeping merged branch {branch} of phase {phase}: the checkouts did not read: {err}"
                );
                report.failed += 1;
                continue;
            }
        };
        if !eligible(&now) {
            continue;
        }
        match git.delete_branch(&branch, true) {
            Ok(()) => {
                println!(
                    "deleted merged branch {branch} (merged into `{base}`, the project's base)"
                );
                report.deleted += 1;
            }
            Err(err) => {
                eprintln!("warning: could not delete merged branch {branch}: {err}");
                report.failed += 1;
            }
        }
    }
    Ok(report)
}

/// Whether two paths name the same place: their canonical forms are compared, and a
/// path that does not resolve is compared as written.
pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    canonical(left) == canonical(right)
}

/// The phase whose loaded run state recorded the worktree at `path` (#177, D-05, review
/// finding 1): the state in `states` whose `worktree_path` is that exact path, compared
/// with [`same_path`]. Nothing else joins a worktree to a record, so a registry entry or
/// a state that does not load names no worktree.
pub(crate) fn recorded_worktree_phase(states: &[State], path: &Path) -> Option<PhaseId> {
    states
        .iter()
        .find(|state| {
            state
                .worktree_path
                .as_deref()
                .is_some_and(|recorded| same_path(recorded, path))
        })
        .map(|state| state.phase)
}

/// The phase whose derived worktree `wt` is: its last path component is `phase-`
/// followed by a whole [`PhaseId`], it is that phase's `.worktrees/phase-NN`, and it has
/// the phase's derived `feature/phase-NN` checked out. That is exactly what `devflow
/// discard --phase N` removes, so it is the only worktree a keep line names discard for.
/// It never joins a worktree to a run record.
pub(crate) fn derived_worktree_phase(
    project_root: &Path,
    wt: &worktree::WorktreeInfo,
) -> Option<PhaseId> {
    let phase: PhaseId = wt
        .path
        .file_name()?
        .to_str()?
        .strip_prefix("phase-")?
        .parse()
        .ok()?;
    (same_path(&wt.path, &worktree::phase_path(project_root, phase))
        && wt.branch.as_deref() == Some(recorded_branch(phase).as_str()))
    .then_some(phase)
}

/// The line `cleanup` prints for a worktree at `path` that no run record names: kept,
/// with the verb that removes it. `phase` is [`derived_worktree_phase`]'s answer: with
/// one, `devflow discard --phase N`; without, `git worktree remove`.
pub(crate) fn unrecorded_worktree_keep_line(path: &Path, phase: Option<PhaseId>) -> String {
    let path = path.display();
    let verb = match phase {
        Some(phase) => {
            format!("run devflow discard --phase {phase} to remove the worktree and its branch")
        }
        None => format!("remove it with git worktree remove {path} when it is no longer needed"),
    };
    format!("keeping worktree {path}: no DevFlow run record names it, so cleanup leaves it; {verb}")
}

/// Describe the phase's unrecorded derived worktree when cleanup's Git listing
/// includes it and its directory is on disk (#177, WR-01). These checks exclude
/// plain directories and prunable entries whose directories are gone.
fn kept_worktree_note(
    project_root: &Path,
    phase: PhaseId,
    worktrees: &[worktree::WorktreeInfo],
) -> Option<String> {
    let path = worktree::phase_path(project_root, phase);
    (path.is_dir() && worktrees.iter().any(|entry| same_path(&entry.path, &path))).then(|| {
        format!(
            "its worktree {} is kept (no run record names it)",
            path.display()
        )
    })
}

/// The line cleanup prints after clearing a dead start's reservation (#177, WR-01).
pub(crate) fn dead_reservation_removed_line(
    project_root: &Path,
    phase: PhaseId,
    worktrees: &[worktree::WorktreeInfo],
) -> String {
    let path = workflow::state_path(project_root, phase);
    let suffix = match kept_worktree_note(project_root, phase, worktrees) {
        Some(note) => format!("; {note}"),
        None => ", and it has no worktree".to_string(),
    };
    format!(
        "removed run state {} for phase {phase}: the start that reserved it never prepared its run{suffix}",
        path.display()
    )
}

/// The keep reason for a state with no recorded worktree, naming the derived
/// worktree when it is on disk (#177, WR-01).
pub(crate) fn kept_state_keep_reason(
    project_root: &Path,
    phase: PhaseId,
    worktrees: &[worktree::WorktreeInfo],
    run_description: &str,
) -> String {
    let reason = match kept_worktree_note(project_root, phase, worktrees) {
        Some(note) => format!("{run_description}; {note}"),
        None => format!("{run_description}, with no worktree"),
    };
    format!(
        "{reason}; run `devflow discard --phase {phase}` to remove the run's state and the branch \
         (discard refuses a branch with commits not merged into the base unless you name it)"
    )
}

/// The primary checkout's current branch name, or its HEAD commit when HEAD is
/// detached; `None` when neither reads. The name is cut from the full ref, not taken from
/// `--short`: beside a tag of that name git shortens it to `heads/<name>`, and checking
/// that out detaches HEAD (56 D-14). Only git's newline is cut off, because a name can end
/// in white space beyond ASCII (#658).
pub(crate) fn current_checkout(project_root: &Path) -> Option<String> {
    run_git_stdout(project_root, &["symbolic-ref", "--quiet", "HEAD"])
        .and_then(|full| full.strip_prefix("refs/heads/").map(str::to_string))
        .or_else(|| run_git_stdout(project_root, &["rev-parse", "HEAD"]))
        .map(|out| out.trim_end_matches('\n').to_string())
        .filter(|out| !out.is_empty())
}

/// Whether `phase`'s branch is known not to exist, asked just before `start` forks. False
/// when git cannot say, so an old branch is never taken for a new one.
pub(crate) fn phase_branch_is_absent(project_root: &Path, phase: PhaseId) -> bool {
    local_branch_exists(project_root, &recorded_branch(phase)) == Ok(false)
}

/// Record in `created` what a fork from `fork_point` left although it failed with `err`,
/// and return the error `start` reports (#655). Git creates the branch, and the worktree,
/// before the step that fails: it exits with a failing `post-checkout` hook's status once
/// everything is in place. Only for a branch [`phase_branch_is_absent`] answered for just
/// before the fork.
///
/// The branch is this call's when its reflog says it was created from `fork_point` by its
/// full commit id, which is how `start` names it; anyone else's `git branch` names a
/// branch, a tag or `HEAD` there. The worktree is this call's when git lists it at the
/// phase's path on that branch.
pub(crate) fn record_failed_fork(
    project_root: &Path,
    phase: PhaseId,
    fork_point: &Revision,
    created: &mut StartCreated,
    err: CliError,
) -> CliError {
    let branch = recorded_branch(phase);
    if local_branch_exists(project_root, &branch) == Ok(false) {
        return err;
    }
    if !was_created_from(project_root, &branch, fork_point) {
        created.unproven_branch = Some(branch);
        return err;
    }
    let path = worktree::phase_path(project_root, phase);
    created.worktree = worktree_is_on(project_root, &path, &branch).then_some(path);
    let checked_out = created.worktree.is_some()
        || current_checkout(project_root).as_deref() == Some(branch.as_str());
    created.branch = Some(branch);
    if !checked_out {
        return err;
    }
    CliError::Message(format!(
        "{err}\ngit had already created the phase branch and checked it out when it reported \
         this, which is what a failing `post-checkout` hook does. Repair the hook, then run \
         this start again"
    ))
}

/// Whether git lists a worktree at `path` that is on `branch`.
fn worktree_is_on(project_root: &Path, path: &Path, branch: &str) -> bool {
    let listed = worktree::list(project_root).unwrap_or_default();
    listed
        .iter()
        .any(|entry| entry.branch.as_deref() == Some(branch) && same_path(&entry.path, path))
}

/// Whether the oldest reflog entry of the local `branch` is its creation from `commit`,
/// named by its id. False when git keeps no reflog.
fn was_created_from(project_root: &Path, branch: &str, commit: &Revision) -> bool {
    let branch = Revision::local_branch(branch);
    run_git_stdout(
        project_root,
        &["log", "-g", "--format=%gs", branch.as_str(), "--"],
    )
    .is_some_and(|log| log.lines().last() == Some(&*format!("branch: Created from {commit}")))
}

/// Undo what `created` records, for a `start` of `phase` that returned an error. Returns
/// the lines `start` prints on stderr: one per removal or restore, and one naming
/// `devflow discard --phase N` for anything kept.
pub(crate) fn undo_refused_start(
    project_root: &Path,
    phase: PhaseId,
    created: &StartCreated,
) -> Vec<String> {
    let git = GitFlow::new(project_root);
    let mut lines = Vec::new();
    if let Some(branch) = created.unproven_branch.as_deref() {
        let path = worktree::phase_path(project_root, phase);
        let (kept, them) = if worktree_is_on(project_root, &path, branch) {
            let path = path.display();
            (format!("the worktree {path} and branch `{branch}`"), "them")
        } else {
            (format!("the branch `{branch}`"), "it")
        };
        lines.push(format!(
            "start: kept {kept}, which appeared while this start failed and may not be its own; \
             run `devflow discard --phase {phase}` to remove {them}"
        ));
    }
    if let Some(prior) = created.prior_checkout.as_deref() {
        lines.extend(undo_checkout_start(
            project_root,
            phase,
            created,
            &git,
            prior,
        ));
        return lines;
    }
    let Some(branch) = created.branch.as_deref() else {
        return lines;
    };
    let Some(wt) = created.worktree.as_deref() else {
        lines.push(undo_created_branch(
            project_root,
            &git,
            phase,
            branch,
            created,
        ));
        return lines;
    };
    let keep = |why: String| {
        format!(
            "start: kept the worktree {} and branch `{branch}` that this refused start \
             created ({why}); run `devflow discard --phase {phase}` to remove them",
            wt.display()
        )
    };
    if let Err(why) = no_commits_of_its_own(project_root, branch, created) {
        lines.push(keep(why));
        return lines;
    }
    if let Err(err) = worktree::remove(project_root, wt, false) {
        lines.push(keep(format!("the worktree could not be removed: {err}")));
        return lines;
    }
    lines.push(format!(
        "start: removed the worktree {} that this refused start created",
        wt.display()
    ));
    lines.push(delete_created_branch(&git, phase, branch));
    lines
}

/// The `--no-worktree` half of [`undo_refused_start`]: check `prior` out again, then
/// delete the branch `feature_start_at` created under the no-commits rule. A fork that git
/// refused before it moved HEAD leaves nothing to restore. Otherwise where HEAD is
/// afterwards decides, not git's exit status: a failing `post-checkout` hook reports a
/// checkout that was done as failed (#655), and `git checkout @` succeeds and moves nothing
/// (#658). A checkout that left HEAD elsewhere keeps the branch, since it may still be the
/// one checked out.
fn undo_checkout_start(
    project_root: &Path,
    phase: PhaseId,
    created: &StartCreated,
    git: &GitFlow,
    prior: &str,
) -> Vec<String> {
    let mut lines = Vec::new();
    if current_checkout(project_root).as_deref() != Some(prior) {
        let answer = git.checkout(prior);
        let on = current_checkout(project_root);
        if on.as_deref() != Some(prior) {
            let on = on.unwrap_or_else(|| "an unreadable HEAD".into());
            let why = match answer {
                Err(err) => err.to_string(),
                Ok(()) => "git reported success without switching".to_string(),
            };
            lines.push(match created.branch.as_deref() {
                Some(branch) => format!(
                    "start: kept the branch `{branch}` that this refused start created (the \
                     checkout could not be restored to `{prior}`: {why}; it is on `{on}`); run \
                     `devflow discard --phase {phase}` to remove it"
                ),
                None => format!(
                    "start: could not restore the checkout to `{prior}` ({why}); it is on `{on}`"
                ),
            });
            return lines;
        }
        lines.push(format!(
            "start: restored the checkout to `{prior}`, where this refused start found it"
        ));
    }
    if let Some(branch) = created.branch.as_deref() {
        lines.push(undo_created_branch(
            project_root,
            git,
            phase,
            branch,
            created,
        ));
    }
    lines
}

/// Delete the created `branch`, checked out nowhere, unless it has commits of its own.
fn undo_created_branch(
    project_root: &Path,
    git: &GitFlow,
    phase: PhaseId,
    branch: &str,
    created: &StartCreated,
) -> String {
    match no_commits_of_its_own(project_root, branch, created) {
        Ok(()) => delete_created_branch(git, phase, branch),
        Err(why) => format!(
            "start: kept the branch `{branch}` that this refused start created ({why}); run \
             `devflow discard --phase {phase}` to remove it"
        ),
    }
}

/// `Ok` when `branch` has no commit beyond the one `created` was forked from, else why it
/// is kept. Counted from that commit and not from the base's name, so a base that moves or
/// goes while `start` runs changes nothing (56 D-13.1, #655).
fn no_commits_of_its_own(
    project_root: &Path,
    branch: &str,
    created: &StartCreated,
) -> Result<(), String> {
    let count = created.fork_point.as_ref().and_then(|fork_point| {
        let range = fork_point.range_to(&Revision::local_branch(branch));
        run_git_stdout(project_root, &["rev-list", "--count", &range, "--"])?
            .trim()
            .parse::<usize>()
            .ok()
    });
    match count {
        Some(0) => Ok(()),
        Some(1) => Err("it has 1 commit of its own".to_string()),
        Some(count) => Err(format!("it has {count} commits of its own")),
        None => Err("its own commits could not be counted".to_string()),
    }
}

/// Delete `branch`, which [`no_commits_of_its_own`] just measured at zero commits, so `-D` loses nothing; the line says what happened.
fn delete_created_branch(git: &GitFlow, phase: PhaseId, branch: &str) -> String {
    match git.delete_branch(branch, true) {
        Ok(()) => format!("start: removed the branch `{branch}` that this refused start created"),
        Err(err) => format!(
            "start: kept the branch `{branch}` that this refused start created (it could \
             not be deleted: {err}); run `devflow discard --phase {phase}` to remove it"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phase_worktree::ensure_phase_worktree;
    use devflow_core::config::GitFlowConfig;

    /// `git` in `root`, asserting success, returning its trimmed stdout.
    fn git_out(root: &Path, args: &[&str]) -> String {
        let output = devflow_core::test_support::git_command(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn phase_branch(phase: PhaseId) -> String {
        format!("feature/phase-{}", phase.padded())
    }

    /// #349 control (D-33): a phase worktree and branch that existed before the start are
    /// not in its record, so the undo removes neither and says nothing.
    #[test]
    fn undo_removes_nothing_this_start_did_not_create() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(5804));
        crate::test_support::init_repo(root);
        let wt = ensure_phase_worktree(root, phase, "develop", &Revision::local_branch("develop"))
            .unwrap();
        let branch = phase_branch(phase);
        let tip = git_out(root, &["rev-parse", &branch]);

        let created = StartCreated {
            fork_point: Some(Revision::commit(&tip)),
            ..StartCreated::default()
        };
        let lines = undo_refused_start(root, phase, &created);

        assert!(lines.is_empty(), "{lines:?}");
        assert!(wt.exists(), "the leftover worktree was removed");
        assert_eq!(git_out(root, &["rev-parse", &branch]), tip);
    }

    /// #349: a branch this start created but that has a commit beyond the base is kept
    /// with its worktree, and the line names `devflow discard --phase N`.
    #[test]
    fn undo_keeps_a_created_branch_with_commits_beyond_the_base() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(5805));
        crate::test_support::init_repo(root);
        let wt = ensure_phase_worktree(root, phase, "develop", &Revision::local_branch("develop"))
            .unwrap();
        std::fs::write(wt.join("work.txt"), "work\n").unwrap();
        git_out(&wt, &["add", "work.txt"]);
        git_out(&wt, &["commit", "-q", "-m", "work on the phase"]);
        let branch = phase_branch(phase);
        let tip = git_out(root, &["rev-parse", &branch]);

        let created = StartCreated {
            fork_point: Some(GitFlow::new(root).resolve_local_branch("develop").unwrap()),
            worktree: Some(wt.clone()),
            branch: Some(branch.clone()),
            ..StartCreated::default()
        };
        let lines = undo_refused_start(root, phase, &created);

        assert_eq!(
            devflow_core::test_support::git_command(root)
                .args(["rev-parse", "--verify", "--quiet", &branch])
                .output()
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
                .unwrap(),
            tip,
            "the branch with work on it is not at its tip"
        );
        assert!(wt.exists(), "the worktree with work on it was removed");
        assert!(
            lines
                .iter()
                .any(|line| line.contains("devflow discard --phase 5805")),
            "{lines:?}"
        );
    }

    /// WR-01 (#655): a branch that appeared during a failed fork is this start's only when
    /// its reflog names the fork commit by its id. Another's branch at that same commit, and
    /// any branch where git keeps no reflog, is named and kept. Control: git's own
    /// `worktree add -b` from the commit id is recorded and removed.
    #[test]
    fn a_failed_fork_removes_only_a_branch_it_can_prove_it_made() {
        let phase = PhaseId::new(5807);
        let branch = phase_branch(phase);
        for (case, reflogs, by_id, ours) in [
            ("control", "true", true, true),
            ("another's branch", "true", false, false),
            ("no reflog", "false", true, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            crate::test_support::init_repo(root);
            git_out(root, &["config", "core.logAllRefUpdates", reflogs]);
            let fork_point = GitFlow::new(root).resolve_local_branch("develop").unwrap();
            assert!(phase_branch_is_absent(root, phase), "{case}");
            let start = if by_id {
                fork_point.as_str()
            } else {
                "develop"
            };
            git_out(root, &["branch", &branch, start]);
            assert!(!phase_branch_is_absent(root, phase), "{case}");

            let mut created = StartCreated {
                fork_point: Some(fork_point.clone()),
                ..StartCreated::default()
            };
            let failure = CliError::Message("the fork failed".into());
            let err = record_failed_fork(root, phase, &fork_point, &mut created, failure);
            assert_eq!(err.to_string(), "the fork failed", "{case}");
            let lines = undo_refused_start(root, phase, &created);
            assert_eq!(
                phase_branch_is_absent(root, phase),
                ours,
                "{case}: {lines:?}"
            );
            assert_eq!(lines.len(), 1, "{case}: {lines:?}");
            assert_eq!(
                lines[0].contains("devflow discard --phase 5807"),
                !ours,
                "{case}: {lines:?}"
            );
        }
    }

    /// D-14 (T-56-19): with a tag of the checked-out branch's name, the checkout is read as
    /// that branch, and the undo of a refused `--no-worktree` start puts HEAD back on it.
    /// Control: `--short` prints `heads/topic`, and checking that out detaches HEAD.
    #[test]
    fn current_checkout_names_the_branch_when_a_tag_shares_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(5601));
        crate::test_support::init_repo(root);
        git_out(root, &["tag", "topic", "develop"]);
        git_out(root, &["checkout", "-q", "-b", "topic"]);
        git_out(root, &["commit", "-q", "--allow-empty", "-m", "on topic"]);
        assert_eq!(
            git_out(root, &["symbolic-ref", "--short", "HEAD"]),
            "heads/topic",
            "control: git shortens the branch's name another way"
        );

        let prior = current_checkout(root);
        assert_eq!(prior.as_deref(), Some("topic"));

        let git = GitFlow::new(root);
        let start = git.resolve_local_branch("develop").unwrap();
        let created = StartCreated {
            branch: Some(git.feature_start_at(phase, &start).unwrap()),
            fork_point: Some(start),
            prior_checkout: prior,
            ..StartCreated::default()
        };
        let lines = undo_refused_start(root, phase, &created);
        assert_eq!(
            git_out(root, &["rev-parse", "--symbolic-full-name", "HEAD"]),
            "refs/heads/topic",
            "the checkout is not back on its branch: {lines:?}"
        );
        assert!(!git.branch_exists(&phase_branch(phase)), "{lines:?}");

        git_out(root, &["checkout", "-q", "heads/topic"]);
        assert_eq!(
            git_out(root, &["rev-parse", "--symbolic-full-name", "HEAD"]),
            "HEAD",
            "control: checking the shortened name out detaches HEAD"
        );
    }

    /// Finding 6 of #658: `git checkout @` reports success and moves nothing, so the undo of
    /// a start from a branch named `@` looks where HEAD is. It says that the checkout is not
    /// restored and keeps the branch HEAD is on. Control: `topic` is restored.
    #[test]
    fn a_refused_start_from_a_branch_named_at_is_not_called_restored() {
        for (prior, restored) in [("@", false), ("topic", true)] {
            for recorded in [true, false] {
                let case = format!("from `{prior}`, the branch is recorded: {recorded}");
                let dir = tempfile::tempdir().unwrap();
                let (root, phase) = (dir.path(), PhaseId::new(5603));
                crate::test_support::init_repo(root);
                let full = format!("refs/heads/{prior}");
                git_out(root, &["update-ref", &full, "refs/heads/develop"]);
                git_out(root, &["symbolic-ref", "HEAD", &full]);
                assert_eq!(current_checkout(root).as_deref(), Some(prior), "{case}");

                let git = GitFlow::new(root);
                let start = git.resolve_local_branch("develop").unwrap();
                let branch = git.feature_start_at(phase, &start).unwrap();
                let created = StartCreated {
                    branch: recorded.then(|| branch.clone()),
                    fork_point: Some(start),
                    prior_checkout: Some(prior.to_string()),
                    ..StartCreated::default()
                };
                let lines = undo_refused_start(root, phase, &created).join("\n");
                let on = if restored {
                    &full
                } else {
                    &format!("refs/heads/{branch}")
                };
                assert_eq!(&git_out(root, &["symbolic-ref", "HEAD"]), on, "{case}");
                assert_eq!(
                    lines.contains("restored the checkout"),
                    restored,
                    "{case}: {lines}"
                );
                if !restored {
                    let says = [
                        if recorded {
                            "kept the branch"
                        } else {
                            "could not restore"
                        },
                        "git reported success without switching",
                        &format!("it is on `{branch}`"),
                    ];
                    for part in says {
                        assert!(lines.contains(part), "{case}, no {part:?}: {lines}");
                    }
                }
                let kept = !(restored && recorded);
                assert_eq!(git.branch_exists(&branch), kept, "{case}: {lines}");
            }
        }
    }

    /// Finding 16 of #658: a fork that git refused before HEAD moved leaves nothing to
    /// restore, so the undo runs no checkout and claims none. A branch the start did create
    /// goes all the same.
    #[test]
    fn a_fork_that_never_moved_head_restores_nothing() {
        for made_branch in [false, true] {
            for detached in [false, true] {
                let case = format!("made a branch: {made_branch}, detached: {detached}");
                let dir = tempfile::tempdir().unwrap();
                let (root, phase) = (dir.path(), PhaseId::new(5604));
                crate::test_support::init_repo(root);
                git_out(root, &["checkout", "-q", "-b", "tracks"]);
                std::fs::write(root.join("settings"), "theirs").unwrap();
                git_out(root, &["add", "settings"]);
                git_out(root, &["commit", "-q", "-m", "settings"]);
                git_out(root, &["checkout", "-q", "develop"]);
                if detached {
                    git_out(root, &["checkout", "-q", "--detach"]);
                }
                std::fs::write(root.join("settings"), "mine").unwrap();

                let git = GitFlow::new(root);
                let start = git.resolve_local_branch("tracks").unwrap();
                let prior_checkout = current_checkout(root);
                git.feature_start_at(phase, &start)
                    .expect_err("the fork replaced an untracked file");
                let branch = phase_branch(phase);
                if made_branch {
                    git_out(root, &["branch", &branch, start.as_str()]);
                }
                let created = StartCreated {
                    branch: made_branch.then(|| branch.clone()),
                    fork_point: Some(start),
                    prior_checkout: prior_checkout.clone(),
                    ..StartCreated::default()
                };
                let moves = || git_out(root, &["log", "-g", "--format=%gs", "HEAD", "--"]);
                let before = moves();

                let lines = undo_refused_start(root, phase, &created);
                assert_eq!(moves(), before, "a checkout ran, {case}");
                assert_eq!(current_checkout(root), prior_checkout, "{case}");
                assert_eq!(lines.len(), usize::from(made_branch), "{case}: {lines:?}");
                assert!(!lines.concat().contains("restored"), "{case}: {lines:?}");
                assert!(!git.branch_exists(&branch), "{case}: {lines:?}");
            }
        }
    }

    /// A detached HEAD is read as its commit, so the undo can put it back there.
    #[test]
    fn current_checkout_keeps_the_commit_on_a_detached_head() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        crate::test_support::init_repo(root);
        let commit = git_out(root, &["rev-parse", "develop"]);
        git_out(root, &["checkout", "-q", "--detach", "develop"]);
        assert_eq!(current_checkout(root), Some(commit));
    }

    /// D-14: a created branch with a commit of its own is kept when a tag of the branch's
    /// name sits on the commit it was forked from. Control: counted to the bare name, git
    /// finds no commit, and the branch would be deleted as holding none.
    #[test]
    fn a_branch_with_commits_is_kept_when_a_tag_shares_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let (root, phase) = (dir.path(), PhaseId::new(5602));
        crate::test_support::init_repo(root);
        let branch = phase_branch(phase);
        let git = GitFlow::new(root);
        let fork_point = git.resolve_local_branch("develop").unwrap();
        git_out(root, &["checkout", "-q", "-b", &branch, "develop"]);
        git_out(root, &["commit", "-q", "--allow-empty", "-m", "work"]);
        git_out(root, &["tag", &branch, fork_point.as_str()]);
        let bare = format!("{fork_point}..{branch}");
        assert_eq!(
            git_out(root, &["rev-list", "--count", &bare]),
            "0",
            "control: git reads the bare branch name as the tag"
        );

        let created = StartCreated {
            fork_point: Some(fork_point),
            branch: Some(branch.clone()),
            prior_checkout: Some("develop".to_string()),
            ..StartCreated::default()
        };
        assert_eq!(
            no_commits_of_its_own(root, &branch, &created),
            Err("it has 1 commit of its own".to_string())
        );
        let lines = undo_refused_start(root, phase, &created);
        assert!(git.branch_exists(&branch), "the work is gone: {lines:?}");
    }

    /// IN-01 (#655, D-13.1): the undo of a refused start removes its worktree and branch
    /// also when the base was rewound or deleted meanwhile. Control: counted from the
    /// base's name, the rewound base gives the branch a commit and the deleted one no count.
    #[test]
    fn undo_measures_from_the_fork_commit_when_the_base_moved_or_went() {
        for deleted in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (root, phase) = (dir.path(), PhaseId::new(5808));
            crate::test_support::init_repo(root);
            git_out(root, &["checkout", "-q", "-b", "trunk"]);
            git_out(root, &["commit", "-q", "--allow-empty", "-m", "on trunk"]);
            git_out(root, &["checkout", "-q", "develop"]);
            let fork_point = GitFlow::new(root).resolve_local_branch("trunk").unwrap();
            let wt = ensure_phase_worktree(root, phase, "develop", &fork_point).unwrap();
            let branch = phase_branch(phase);
            if deleted {
                git_out(root, &["branch", "-q", "-D", "trunk"]);
            } else {
                git_out(root, &["branch", "-q", "-f", "trunk", "develop"]);
            }
            let by_name = GitFlow::with_config(
                root,
                GitFlowConfig {
                    develop: "trunk".to_string(),
                    ..GitFlowConfig::default()
                },
            )
            .commits_not_in_develop(&branch)
            .ok();
            assert_eq!(by_name, (!deleted).then_some(1), "control");

            let created = StartCreated {
                fork_point: Some(fork_point),
                worktree: Some(wt.clone()),
                branch: Some(branch.clone()),
                ..StartCreated::default()
            };
            let lines = undo_refused_start(root, phase, &created);
            assert!(!wt.exists(), "deleted: {deleted}: {lines:?}");
            assert!(
                phase_branch_is_absent(root, phase),
                "deleted: {deleted}: {lines:?}"
            );
        }
    }

    /// #560: the sweep reads the checkouts once before a phase's guard and again under
    /// it. A branch another checkout takes in between (here, while the guard runs) is
    /// passed over: not deleted, and not a failure, since nothing was attempted.
    /// Control: with nothing changed in between, the same branch is deleted.
    #[test]
    fn the_sweep_passes_over_a_branch_checked_out_between_its_two_reads() {
        for checked_out_under_the_guard in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let elsewhere = tempfile::tempdir().unwrap();
            let (root, phase) = (dir.path(), PhaseId::new(5806));
            crate::test_support::init_repo(root);
            let branch = phase_branch(phase);
            git_out(root, &["branch", &branch, "develop"]);
            let late_checkout = elsewhere.path().join("late");
            let guards = std::cell::Cell::new(0);

            let report = sweep_recorded_merged_branches(
                root,
                &GitFlow::new(root),
                "develop",
                &BTreeSet::from([phase]),
                &BTreeSet::new(),
                |_| {
                    guards.set(guards.get() + 1);
                    if checked_out_under_the_guard {
                        let late = late_checkout.to_str().unwrap();
                        git_out(root, &["worktree", "add", "-q", late, &branch]);
                    }
                    Ok::<(), LivenessKeep>(())
                },
            )
            .unwrap();

            let exists = GitFlow::new(root).branch_exists(&branch);
            let deleted = usize::from(!checked_out_under_the_guard);
            assert_eq!(
                (guards.get(), report, exists),
                (
                    1,
                    SweepReport {
                        deleted,
                        ..SweepReport::default()
                    },
                    checked_out_under_the_guard
                ),
                "checked out under the guard: {checked_out_under_the_guard}: (guards taken, \
                 report, branch exists); the first read must find the branch eligible, and \
                 the re-read alone decides"
            );
        }
    }

    /// D-13.5: with the project's base gone nothing can be compared, so the sweep keeps and
    /// counts the branch without its phase's guard, and as no failure. The base is `trunk`,
    /// and the branch has no commit `develop` lacks, so a count against another branch
    /// would delete it. A branch the sweep would not have looked at (checked out, absent,
    /// of a kept phase, or of one with a state) is not counted. Control: with the base
    /// back, the guard is taken once and that one branch is deleted.
    #[test]
    fn the_sweep_takes_no_guard_for_a_branch_it_cannot_compare() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        crate::test_support::init_repo(root);
        let [compared, checked_out, absent, kept, with_a_state] =
            [5611, 5612, 5613, 5614, 5615].map(PhaseId::new);
        for phase in [compared, checked_out, kept, with_a_state] {
            git_out(root, &["branch", &phase_branch(phase), "develop"]);
        }
        git_out(root, &["checkout", "-q", &phase_branch(checked_out)]);
        let state = workflow::state_path(root, with_a_state);
        std::fs::create_dir_all(state.parent().unwrap()).unwrap();
        std::fs::write(&state, "{}").unwrap();
        let git = GitFlow::with_config(
            root,
            GitFlowConfig {
                develop: "trunk".to_string(),
                ..GitFlowConfig::default()
            },
        );
        let guards = std::cell::Cell::new(0);
        let sweep = || {
            guards.set(0);
            let report = sweep_recorded_merged_branches(
                root,
                &git,
                "trunk",
                &BTreeSet::from([compared, checked_out, absent, kept, with_a_state]),
                &BTreeSet::from([kept]),
                |_| {
                    guards.set(guards.get() + 1);
                    Ok::<(), LivenessKeep>(())
                },
            )
            .unwrap();
            (
                guards.get(),
                report,
                git.branch_exists(&phase_branch(compared)),
            )
        };

        let kept_one = SweepReport {
            kept_base_gone: 1,
            ..SweepReport::default()
        };
        assert_eq!(
            sweep(),
            (0, kept_one, true),
            "the base is gone: (guards taken, report, branch exists)"
        );

        // A base git cannot answer for is not called gone; the count, which then fails too,
        // keeps the branch as it always has.
        let broken = root.join(".git/refs/heads/trunk");
        std::fs::write(&broken, format!("{}\n", "1".repeat(40))).unwrap();
        assert_eq!(
            sweep(),
            (0, SweepReport::default(), true),
            "the base does not read: (guards taken, report, branch exists)"
        );
        std::fs::remove_file(&broken).unwrap();

        git_out(root, &["branch", "trunk", "develop"]);
        let deleted_one = SweepReport {
            deleted: 1,
            ..SweepReport::default()
        };
        assert_eq!(
            sweep(),
            (1, deleted_one, false),
            "control, the base is back: (guards taken, report, branch exists)"
        );
    }
}
