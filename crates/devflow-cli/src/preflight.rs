//! Agent preflight readiness gate (17c, D-13-D-16, shaped by 18-06/18f):
//! generic universal checks (unattended launch, interactivity) plus an adapter-
//! specific hook, run from [`crate::pipeline_launch::launch_stage`] before the
//! launch is resolved, so a readiness failure is caught before any agent time
//! is spent. Extracted mechanically (19-07, D-09 pure move) out of `main.rs`.
//!
//! [`run_preflight`] launches nothing (D-02): it returns a [`PreflightOutcome`],
//! and [`crate::pipeline_launch::launch_stage`] turns an approval of the
//! preflight gate into the one launch the runner's loop runs, resolved through
//! `launch_stage_inner` so the just-adjudicated check is skipped on that launch
//! only (D-18f). This module still imports `pipeline_launch`'s gate and commit
//! helpers, and `pipeline_launch` calls [`run_preflight`] on the way in; Rust
//! permits cyclic module references (only the crate dependency graph must be
//! acyclic), so a reviewer should expect to see this file's diff alongside
//! `pipeline_launch.rs` for any future change to either side of the pair.

use crate::CliError;
use crate::commands::phase_artifact_on_base;
use crate::pipeline_gate::{abort, abort_recorded, run_gate};
use crate::pipeline_launch::close_gate;
use crate::pipeline_launch::commit;
use crate::pipeline_outcomes::read_plan_progress;
use crate::pipeline_outcomes::truncate_reason;
use crate::pipeline_outcomes::{Answer, ApproveRoute, StatusLessStep};
use devflow_core::gates::GateKind;
use devflow_core::git::{Revision, git_command};
use devflow_core::gsd_config::{self, GsdConfigError};
use devflow_core::mode::{self, Mode};
use devflow_core::phase_id::PhaseId;
use devflow_core::plan_snapshot::PhasePlans;
use devflow_core::stage::Stage;
use devflow_core::state::{AgentKind, State};
use devflow_core::{agents, events, worktree};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The sandbox writable roots a worktree-hosted agent needs to commit: the
/// main repo's common `.git/` (objects, refs) and the linked worktree's
/// admin dir (`index.lock`, `HEAD`) — resolved from the worktree's `.git`
/// gitdir pointer when readable, with the creation-convention path as
/// fallback (13-06 dogfood finding).
pub(crate) fn worktree_writable_roots(project_root: &Path, worktree: &Path) -> Vec<PathBuf> {
    let git_dir = project_root.join(".git");
    let admin = std::fs::read_to_string(worktree.join(".git"))
        .ok()
        .and_then(|s| {
            s.trim()
                .strip_prefix("gitdir:")
                .map(|p| PathBuf::from(p.trim()))
        })
        .unwrap_or_else(|| {
            git_dir
                .join("worktrees")
                .join(worktree.file_name().unwrap_or_default())
        });
    vec![git_dir, admin]
}

/// Whether `program` resolves to an executable — a direct check for paths
/// containing a separator, a PATH scan otherwise. Restores the fail-fast
/// "is it installed?" diagnosis (14-CR-05) that the deleted synchronous
/// launch path used to get from `ErrorKind::NotFound`: the monitor's `sh`
/// exec of a missing binary only surfaces as a cryptic exit 127 after
/// worktrees and monitors were already set up.
fn agent_binary_available(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let executable = |path: &Path| {
        path.is_file()
            && std::fs::metadata(path)
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
    };
    if program.contains('/') {
        return executable(Path::new(program));
    }
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| executable(&dir.join(program))))
        .unwrap_or(false)
}

/// The executable an agent kind launches, for preflighting before any
/// scaffolding. The prompt/roots passed here are throwaways — adapters
/// return a static program name regardless.
pub(crate) fn agent_program(agent: AgentKind) -> &'static str {
    agents::driver_for(agent)
        .build_command(PhaseId::new(0), "", &[])
        .0
}

pub(crate) fn ensure_agent_binary(program: &str) -> Result<(), CliError> {
    if agent_binary_available(program) {
        return Ok(());
    }
    Err(CliError::Message(format!(
        "agent binary `{program}` not found — is it installed? (run `devflow doctor`)"
    )))
}

/// D-02, operator answer (2): refuse an agent that cannot see `devflow_ask`
/// before any agent process starts. Asks the driver's support query, which
/// builds no registration; the one `ask_wiring` call is the stage launch's.
pub(crate) fn ensure_ask_registration(agent: AgentKind) -> Result<(), CliError> {
    agents::driver_for(agent)
        .ask_support()
        .map_err(|why| CliError::Message(format!("refusing to launch `{agent}`: {why}")))
}

/// Where the base of a `start` came from (D-12). Core's `BaseBranchSource` is public and
/// exhaustive and knows no flag, so `--base` is a source here only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartBaseSource {
    /// `--base`, which applies to one run.
    Flag,
    /// `DEVFLOW_BASE_BRANCH`.
    Environment,
    /// `devflow.toml`'s `base_branch`.
    File,
    /// No source names a base: `develop`.
    Default,
}

impl StartBaseSource {
    /// The source as the operator knows it.
    pub(crate) fn label(self) -> &'static str {
        match self {
            StartBaseSource::Flag => "--base",
            StartBaseSource::Environment => "DEVFLOW_BASE_BRANCH",
            StartBaseSource::File => "devflow.toml (base_branch)",
            StartBaseSource::Default => "built-in default",
        }
    }
}

impl From<devflow_core::config::BaseBranchSource> for StartBaseSource {
    fn from(source: devflow_core::config::BaseBranchSource) -> Self {
        use devflow_core::config::BaseBranchSource;
        match source {
            BaseBranchSource::Env => StartBaseSource::Environment,
            BaseBranchSource::ConfigFile => StartBaseSource::File,
            BaseBranchSource::Default => StartBaseSource::Default,
        }
    }
}

/// The branch a `start` forks from and is measured against, and where its name came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StartBase {
    /// The branch name.
    pub(crate) value: String,
    /// Where the name came from.
    pub(crate) source: StartBaseSource,
}

/// The base `start` forks from (45-01 / D-01), resolved once, in the order of D-12:
/// `flag` (`--base`), `DEVFLOW_BASE_BRANCH`, `devflow.toml`, `develop`. An explicitly
/// supplied value is refused rather than replaced, and the base must also be a local branch
/// ([`ensure_base_is_a_local_branch`]), whatever named it: a clone with no local `develop`
/// is refused here, before the currency check, with a text of its own that names the way on
/// (56 D-11). Shared by `start` and its dry run (52.1 D-27), so both refuse a base the same
/// way.
///
/// With `flag` the configured base is never read: the resolver returns an error for a bad
/// value, which the flag outranks.
///
/// [`ensure_base_is_a_local_branch`]: crate::commands::ensure_base_is_a_local_branch
pub(crate) fn resolve_start_base(
    project_root: &Path,
    flag: Option<&str>,
) -> Result<StartBase, CliError> {
    use devflow_core::config;
    let base = match flag {
        Some(value) => {
            config::validate_base_branch(value).map_err(|reason| {
                CliError::Message(format!("{}: {reason}", StartBaseSource::Flag.label()))
            })?;
            StartBase {
                value: value.to_string(),
                source: StartBaseSource::Flag,
            }
        }
        None => {
            let resolved = config::base_branch(project_root).map_err(CliError::Message)?;
            StartBase {
                value: resolved.value,
                source: resolved.source.into(),
            }
        }
    };
    crate::commands::ensure_base_is_a_local_branch(project_root, &base.value, base.source.label())
        .map_err(|refusal| match base.source {
            // Nobody named this base, so the advice for a wrong name does not fit it.
            StartBaseSource::Default => CliError::Message(missing_default_base_message(
                &base.value,
                crate::setup::ref_exists(project_root, &Revision::origin_branch(&base.value)),
            )),
            _ => refusal,
        })?;
    Ok(base)
}

/// The refusal of a default base with no local branch (56 D-11): `at_origin` says whether
/// this clone has `origin/<base>` to make it from.
fn missing_default_base_message(base: &str, at_origin: bool) -> String {
    let (elsewhere, way_on) = if at_origin {
        (
            format!(", only `{ORIGIN}/{base}`"),
            format!(
                "Create it with `git branch {} {}`",
                shell_word(base),
                shell_word(Revision::origin_branch(base).as_str())
            ),
        )
    } else {
        (
            String::new(),
            "Run `devflow init` to set up the branch this project's phases start from, or name \
             it with `--base`"
                .to_string(),
        )
    };
    format!(
        "this repository has no local branch `{base}`{elsewhere}, and no other base is \
         configured. {way_on}, then run `devflow start` again."
    )
}

// ---------------------------------------------------------------------------
// 23f (gap closure, 23-12): phase-reachability guard. `devflow start` forks
// a worktree (or, in `--no-worktree` mode, a feature branch) from `develop`
// — if the target phase's ROADMAP.md heading or `.planning/phases/NN-*/`
// directory is not actually present on `develop`, the run is invisible to
// itself and floundered silently through Define before finally aborting
// (the 2026-07-26 acceptance-run failure, `23-FINDINGS.md` §B1). This
// probe catches that class of precondition failure BEFORE any git mutation.
// ---------------------------------------------------------------------------

/// The result of probing whether a phase is reachable from a base branch:
/// both the ROADMAP heading and the phase directory must be present for
/// `Reachable`; either being present-and-checkable but absent yields
/// `Unreachable`, whose two fields record whether each half was **found**
/// (at least one is always `false` in that variant). `Undeterminable` means
/// the probe could not see the base branch at all (no such branch, no
/// repository, or no `.planning/ROADMAP.md` on it) — the guard fails open
/// in that case rather than block a repository that never gave DevFlow a
/// basis to judge reachability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PhaseReachability {
    /// Both the ROADMAP heading and the phase directory are present on the
    /// base branch.
    Reachable,
    /// The probe could not determine reachability (missing base branch, not
    /// a repository, or the base branch carries no `.planning/ROADMAP.md`
    /// at all) — the guard must never refuse in this case.
    Undeterminable,
    /// At least one half is confirmed absent from the base branch.
    Unreachable {
        /// Whether the `### Phase {N}:` ROADMAP heading was found.
        roadmap_entry_found: bool,
        /// Whether a `.planning/phases/{NN}-*/` directory was found.
        phase_dir_found: bool,
    },
}

/// The ROADMAP headings that name `phase` (D-28, #478, #556): `### Phase 7:`, and
/// `### Phase 07:` where the padded id differs. The trailing colon is load-bearing: it
/// stops a probe for phase 7 from matching `### Phase 70:` or `### Phase 07.1:`.
fn phase_headings(phase: PhaseId) -> Vec<String> {
    let mut headings = vec![
        format!("### Phase {phase}:"),
        format!("### Phase {}:", phase.padded()),
    ];
    headings.dedup();
    headings
}

/// Whether a line of `roadmap` starts with one of `phase`'s [`phase_headings`].
fn roadmap_names_phase(roadmap: &str, phase: PhaseId) -> bool {
    let headings = phase_headings(phase);
    roadmap.lines().any(|line| {
        headings
            .iter()
            .any(|heading| line.trim_start().starts_with(heading))
    })
}

/// Probe whether `phase` is reachable from `base` in the repository at
/// `project_root`: four ordered git invocations, each a spawn error or
/// non-success status short-circuiting to `Undeterminable` per the
/// fail-open-where-blind contract this project's `phase_artifact_on_base`
/// (`commands.rs`) already establishes.
///
/// `base` is the commit the run forks from, resolved once from the branch
/// [`resolve_start_base`] names (45-01 / D-01, 56 D-13.1), so what is checked
/// is what is forked. The REMOTE name remains non-configurable — see the
/// [`ORIGIN`] constant's own note for why.
pub(crate) fn phase_reachability_on_base(
    project_root: &Path,
    phase: PhaseId,
    base: &Revision,
) -> PhaseReachability {
    // Step 1: does the base branch even exist here?
    let verify = git_command(project_root)
        .args(["rev-parse", "--verify", "--quiet", base.as_str()])
        .output();
    match verify {
        Ok(out) if out.status.success() => {}
        _ => return PhaseReachability::Undeterminable,
    }

    // Step 2: does the base branch carry a `.planning/ROADMAP.md` at all?
    // A repository with no roadmap has given DevFlow no basis to judge
    // reachability — fail open rather than treat "no roadmap" as "phase
    // missing" (this is what keeps `phase7_cli.rs`'s no-ROADMAP fixtures,
    // and any repository that simply doesn't keep a roadmap, unaffected).
    let roadmap = git_command(project_root)
        .args(["show", &format!("{base}:.planning/ROADMAP.md")])
        .output();
    let roadmap_text = match roadmap {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        _ => return PhaseReachability::Undeterminable,
    };

    // Step 3: scan for the phase heading, in either of its two forms.
    let roadmap_entry_found = roadmap_names_phase(&roadmap_text, phase);

    // Step 4: does the phase directory exist on the base branch? Same
    // `strip_prefix` + `rest.contains('/')` idiom as
    // `commands::phase_artifact_on_base` — a directory holding only a
    // `.gitkeep` still counts as present, and phase numbers are
    // zero-padded (phase 7 is `07-`, phase 24 is `24-`).
    let ls_tree = git_command(project_root)
        .args([
            "ls-tree",
            "-r",
            "--name-only",
            base.as_str(),
            "--",
            ".planning/phases/",
        ])
        .output();
    let phase_dir_found = match ls_tree {
        Ok(out) if out.status.success() => {
            let prefix = format!(".planning/phases/{padded}-", padded = phase.padded());
            String::from_utf8_lossy(&out.stdout).lines().any(|path| {
                path.strip_prefix(&prefix)
                    .is_some_and(|rest| rest.contains('/'))
            })
        }
        _ => return PhaseReachability::Undeterminable,
    };

    if roadmap_entry_found && phase_dir_found {
        PhaseReachability::Reachable
    } else {
        PhaseReachability::Unreachable {
            roadmap_entry_found,
            phase_dir_found,
        }
    }
}

/// Builds the operator-facing refusal message for an `Unreachable` result —
/// a pure function so the message is unit-testable without git. Names the
/// base branch and each missing half; contains no absolute filesystem path,
/// no `project_root`, and no username — every path named is
/// repository-relative. This repository has leaked absolute paths into
/// operator-facing strings three times (999.10, and again in 18-07's
/// `self_dogfood_stale_blocked` reason); this must not be a fourth.
pub(crate) fn unreachable_message(
    phase: PhaseId,
    base: &str,
    roadmap_entry_found: bool,
    phase_dir_found: bool,
) -> String {
    let mut msg = format!(
        "phase {phase} is not reachable from `{base}` — the branch `devflow start` \
         forks its worktree from:\n"
    );
    if !roadmap_entry_found {
        msg.push_str(&format!(
            "  missing: the `{}` heading in `ROADMAP.md` on `{base}`\n",
            phase_headings(phase).join("` or `")
        ));
    }
    if !phase_dir_found {
        msg.push_str(&format!(
            "  missing: a `.planning/phases/{padded}-*/` directory on `{base}`\n",
            padded = phase.padded()
        ));
    }
    msg.push_str(&format!(
        "a phase promoted only on another branch is invisible to this run — merge that \
         branch into `{base}` first, then re-run."
    ));
    msg
}

/// Refuse before `devflow start` forks anything when `phase` is not
/// reachable from `base`. `Reachable` and `Undeterminable` both return
/// `Ok(())` — the guard fails open where it cannot see.
///
/// **Only the ROADMAP heading is load-bearing for the refusal (999.63).**
/// A missing `.planning/phases/{NN}-*/` directory is reported when the
/// heading is *also* missing — it is useful diagnostic detail there — but it
/// never refuses on its own.
///
/// The reason is a bootstrap inversion. That directory is **Define's own
/// output**: `/gsd-discuss-phase N` is what creates it. Requiring it as a
/// precondition for `devflow start` therefore demanded the product of the
/// first stage in order to run the first stage, which structurally prevented
/// DevFlow from ever driving GSD discussion mode for a newly-promoted phase.
///
/// 23-12 added the conjunction to catch a real failure — a phase promoted
/// only on another branch is invisible to its own run and floundered silently
/// through Define (the 2026-07-26 acceptance-run failure, `23-FINDINGS.md`
/// §B1). **The heading check alone still catches that class**: a phase
/// promoted only on another branch has no heading on `base` either. The
/// directory conjunct added no detection power for it, while creating a
/// false-positive class — heading present, directory absent — whose only
/// members are legitimate bootstrap states, never failures.
///
/// Corroborating intent: the Codex leg immediately below this guard's call
/// site refuses a missing `CONTEXT.md` with *"codex cannot run an interactive
/// discussion headless … or use `--agent claude`"* — a message that only
/// makes sense if Claude driving Define to *produce* the discussion was meant
/// to work. This guard ran first and silently revoked that for every agent.
///
/// `phase_reachability_on_base` is deliberately left alone: it stays a pure
/// two-field probe, so 27-05's hostile-`GIT_DIR` test keeps discriminating on
/// the directory half.
///
/// `tree` is the base as git reads it, `base` its name for the refusal.
pub(crate) fn ensure_phase_reachable_on_base(
    project_root: &Path,
    phase: PhaseId,
    base: &str,
    tree: &Revision,
) -> Result<(), CliError> {
    match phase_reachability_on_base(project_root, phase, tree) {
        PhaseReachability::Reachable | PhaseReachability::Undeterminable => Ok(()),
        // The directory half alone must never refuse — see the doc comment.
        PhaseReachability::Unreachable {
            roadmap_entry_found: true,
            ..
        } => Ok(()),
        PhaseReachability::Unreachable {
            roadmap_entry_found,
            phase_dir_found,
        } => Err(CliError::Message(unreachable_message(
            phase,
            base,
            roadmap_entry_found,
            phase_dir_found,
        ))),
    }
}

// ---------------------------------------------------------------------------
// 25e (999.51/D-18a): base-ref currency probe, siblings of the phase-
// reachability probe above. `devflow start` forks its worktree from `base`
// (DEVELOP) — if the local ref is behind its remote-tracking counterpart,
// the fork happens against stale code while the reachability probe above
// still passes, because the phase heading and directory exist on the STALE
// local ref just as they do on the fresh remote one. This is 999.51's
// explicitly-named "dangerous variant": a green run against the wrong
// source, arriving through the base ref instead of the binary — the same
// false-evidence shape D-18 exists to prevent.
// ---------------------------------------------------------------------------

/// Remote name this probe fetches and compares against — hardcoded, matching
/// `devflow_core::git::origin_main_ancestor_status`'s existing convention
/// (this project has no remote-name configuration knob).
const ORIGIN: &str = "origin";

/// The result of comparing a local base branch to its remote-tracking ref.
/// Mirrors [`PhaseReachability`]'s shape: `Undeterminable` carries the same
/// fail-open-where-blind meaning this module already documents for that
/// sibling probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BaseRefCurrency {
    /// The local base ref equals its remote-tracking ref.
    Current,
    /// The local base ref is strictly AHEAD of its remote-tracking ref
    /// (unpushed local work) — never treated as staleness.
    Ahead,
    /// The local base ref is strictly BEHIND its remote-tracking ref by
    /// `count` commits, with no local divergence — the remote is a
    /// lossless fast-forward target.
    Behind { count: u32 },
    /// Local and remote have both moved past their common ancestor — mutual
    /// non-ancestors. A divergent base is never silently forked from.
    Diverged,
    /// The remote-tracking ref could not be resolved at all (no remote
    /// configured, offline clone, or the fetch failed and the ref never
    /// existed locally either) — the guard fails open in this case, per the
    /// module's existing fail-open-where-blind contract. Also when the
    /// remote-tracking ref is a symbolic ref: it then holds another ref's
    /// commit and not origin's, so nothing is fetched or compared (#659).
    Undeterminable,
}

/// Probe whether `base` is current with its remote-tracking ref in the
/// repository at `project_root`. Follows `origin_main_ancestor_status`'s
/// shape verbatim (`git rev-parse --verify --quiet` for ref existence, then
/// `git merge-base --is-ancestor` — here in both directions, to distinguish
/// behind/ahead/equal/diverged), but is preceded by a soft-failing
/// `git fetch` so the comparison is made against a freshly-updated
/// remote-tracking ref rather than merely "nobody has fetched recently."
///
/// Both sides are named by their full refs, `refs/heads/<base>` and
/// `refs/remotes/origin/<base>`, in the fetch and in every comparison: git reads
/// a bare name as a tag first, so a tag with the base's name could hide a moved
/// branch (D-14, #207).
///
/// The fetch updates ONLY the remote-tracking ref, which it names itself ([`fetch_within`])
/// — it never touches the local branch or the working tree, so it cannot fail with a
/// "branch is checked out" error the way a refspec fetch into the local branch would. On
/// spawn error or non-zero exit the fetch fails SOFT: a warning is printed and the
/// comparison proceeds against
/// whatever the remote-tracking ref currently holds (Phase 24's inherited
/// D-06 precedent — a new code path must not introduce a false hard-block
/// on correct work, and an offline machine is correct work).
#[cfg(test)]
pub(crate) fn base_ref_currency(project_root: &Path, base: &str) -> BaseRefCurrency {
    base_ref_currency_to(&mut std::io::stdout(), project_root, base).0
}

/// The commits that [`base_ref_currency_to`] compared. Its answer is about these, and either ref
/// can be at another one by the time a caller acts on it (#653).
#[derive(Debug, Clone, PartialEq, Eq)]
struct ComparedTips {
    local: Revision,
    remote: Revision,
}

/// The commit that the ref `at` is at, or `None` when git names none.
fn tip_of(project_root: &Path, at: &Revision) -> Option<Revision> {
    let out = git_command(project_root)
        .args(["rev-parse", "--verify", "--quiet", at.as_str()])
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    Some(Revision::commit(
        String::from_utf8_lossy(&out.stdout).trim(),
    ))
}

/// How long the base-ref `git fetch` may run before it is killed and treated as a
/// failed fetch (CONTEXT D-09 as amended, operator decision 3 of 54.3-REVIEWS.md
/// round 2): the follow's bound does not cover the launch work before it, but that
/// work must still end. The bound is generous so a healthy fetch over a slow link
/// still lands; on expiry the existing fail-soft path runs (the warning, then the
/// comparison against whatever the remote-tracking ref holds).
pub(crate) const BASE_REF_FETCH_BOUND: Duration = Duration::from_secs(10);

/// [`base_ref_currency`] with its operator output sent to `out`, and the commits it compared,
/// `None` when there were not two.
fn base_ref_currency_to(
    out: &mut dyn std::io::Write,
    project_root: &Path,
    base: &str,
) -> (BaseRefCurrency, Option<ComparedTips>) {
    base_ref_currency_within(out, project_root, base, BASE_REF_FETCH_BOUND)
}

/// How often a bounded fetch is polled for its exit.
const FETCH_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Run `git fetch --quiet --no-tags --refmap= origin
/// +refs/heads/<base>:refs/remotes/origin/<base>` and report whether it succeeded within
/// `bound`. Without `--no-tags` git also creates the tags on what it fetched, because the
/// refspec has a destination. Without the empty `--refmap` it also writes wherever the clone's
/// `remote.origin.fetch` sends the base (#661, #662). The destination is named because a clone's
/// `remote.origin.fetch` may leave the base out, and git then moves no remote-tracking ref;
/// the `+` lets that ref follow a branch that was rewritten at origin (#658). Git writes
/// through a symbolic ref, so with a destination that is one this would move the branch it
/// points to. The caller asks [`tracking_ref_kind`] first (#659).
///
/// Only the exit status is read, so every stream is null and no pipe can
/// hold the call. The fetch runs in its own process group, so on expiry the group
/// (git and the ssh or helper it spawned) is killed and reaped, and the fetch counts
/// as failed. A spawn error is a failed fetch.
fn fetch_within(project_root: &Path, base: &str, bound: Duration) -> bool {
    use std::os::unix::process::CommandExt as _;
    let at_origin = Revision::local_branch(base);
    let tracking = Revision::origin_branch(base);
    let spawned = git_command(project_root)
        .args(["fetch", "--quiet", "--no-tags", "--refmap=", ORIGIN])
        .arg(format!("+{at_origin}:{tracking}"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn();
    let Ok(mut child) = spawned else {
        return false;
    };
    let deadline = std::time::Instant::now() + bound;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(FETCH_POLL_INTERVAL);
            }
            _ => break,
        }
    }
    if let Ok(pgid) = libc::pid_t::try_from(child.id()) {
        // SAFETY: killpg has no memory preconditions. The group is the fetch's own
        // (`process_group(0)` made git its leader), and git is not reaped yet, so
        // the id cannot name another group.
        unsafe { libc::killpg(pgid, libc::SIGKILL) };
    }
    let _ = child.wait();
    false
}

/// What a remote-tracking ref is, for the fetch that writes it.
#[derive(Debug, PartialEq, Eq)]
enum TrackingRef {
    /// A ref with a commit of its own, or none yet.
    Plain,
    /// A symbolic ref to this ref, which need not exist.
    PointsTo(String),
    /// Git gave no answer.
    Unknown,
}

/// The kind of the ref `at`, by `git symbolic-ref`, which exits 1 for one that is not symbolic
/// and for one that is not there.
fn tracking_ref_kind(project_root: &Path, at: &Revision) -> TrackingRef {
    let out = git_command(project_root)
        .args(["symbolic-ref", "-q", at.as_str()])
        .output();
    match out {
        Ok(out) if out.status.success() => {
            let target = String::from_utf8_lossy(&out.stdout);
            TrackingRef::PointsTo(target.trim_end_matches('\n').to_string())
        }
        Ok(out) if out.status.code() == Some(1) => TrackingRef::Plain,
        _ => TrackingRef::Unknown,
    }
}

/// [`base_ref_currency_to`] with the fetch bounded by `bound`.
fn base_ref_currency_within(
    out: &mut dyn std::io::Write,
    project_root: &Path,
    base: &str,
    bound: Duration,
) -> (BaseRefCurrency, Option<ComparedTips>) {
    // The name an operator reads, and the two refs git compares.
    let remote_name = format!("{ORIGIN}/{base}");
    let local = Revision::local_branch(base);
    let remote = Revision::origin_branch(base);

    let fetch_ok = match tracking_ref_kind(project_root, &remote) {
        TrackingRef::Plain => fetch_within(project_root, base, bound),
        TrackingRef::PointsTo(target) => {
            let _ = writeln!(
                out,
                "warning: `{remote}` only points to `{target}`, so a fetch into it would change \
                 `{target}`, and it does not say what `{ORIGIN}` has. Nothing was fetched or \
                 compared. Run `git symbolic-ref -d {}`, which removes the pointer and not the \
                 branch it points to; the next `devflow start` then compares `{base}` with \
                 `{ORIGIN}` again",
                shell_word(remote.as_str())
            );
            return (BaseRefCurrency::Undeterminable, None);
        }
        TrackingRef::Unknown => false,
    };
    if !fetch_ok {
        let _ = writeln!(
            out,
            "warning: could not fetch `{ORIGIN} {base}` — comparing `{base}` against \
             whatever `{remote_name}` currently resolves to locally, which may be stale"
        );
    }

    // Each ref is read once, before the first comparison. Every comparison is of these commits,
    // and so is the write that follows a `Behind`: the answer then holds for what is written.
    let Some(remote) = tip_of(project_root, &remote) else {
        return (BaseRefCurrency::Undeterminable, None);
    };
    let Some(local) = tip_of(project_root, &local) else {
        return (BaseRefCurrency::Diverged, None);
    };

    let is_ancestor = |ancestor: &Revision, descendant: &Revision| {
        git_command(project_root)
            .args(["merge-base", "--is-ancestor"])
            .args([ancestor.as_str(), descendant.as_str()])
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    };
    let local_is_ancestor_of_remote = is_ancestor(&local, &remote);
    let remote_is_ancestor_of_local = is_ancestor(&remote, &local);

    let currency = match (local_is_ancestor_of_remote, remote_is_ancestor_of_local) {
        (true, true) => BaseRefCurrency::Current,
        (false, true) => BaseRefCurrency::Ahead,
        (false, false) => BaseRefCurrency::Diverged,
        (true, false) => {
            let count = git_command(project_root)
                .args(["rev-list", "--count", &local.range_to(&remote)])
                .output()
                .ok()
                .filter(|out| out.status.success())
                .and_then(|out| {
                    String::from_utf8_lossy(&out.stdout)
                        .trim()
                        .parse::<u32>()
                        .ok()
                })
                .unwrap_or(0);
            BaseRefCurrency::Behind { count }
        }
    };
    (currency, Some(ComparedTips { local, remote }))
}

/// Where a base branch is checked out, for the texts that tell an
/// operator how to move it (D-13.3): git does not check a branch out a second
/// time, so the command has to run where the branch already is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BaseHolder {
    /// No worktree has it checked out, or git could not list the worktrees.
    Nowhere,
    /// The worktree at this path relative to the project root, `.` for the root.
    UnderRoot(PathBuf),
    /// A worktree outside the project root. A message only describes it, since
    /// its path would be an absolute one (WR-02).
    Elsewhere,
    /// A worktree whose directory is not there any more. Git still keeps the branch
    /// from being checked out until the worktree is pruned.
    Gone,
}

impl BaseHolder {
    /// What a text calls the checkout that a printed command for `base` changes, as
    /// [`base_checkout`] picks it.
    pub(crate) fn place(&self, base: &str) -> String {
        match self {
            Self::UnderRoot(path) if path != Path::new(".") => format!("`{}`", path.display()),
            Self::Elsewhere => format!("the worktree that has `{base}` checked out"),
            _ => "the project's directory".to_string(),
        }
    }

    /// The instruction to run `git <args>` where `base` is checked out, after a prune and a
    /// switch when that worktree is gone. `None` when no worktree has it, or when git does not
    /// switch to it ([`switches_by_name`]).
    pub(crate) fn run_there(&self, base: &str, args: &str) -> Option<String> {
        match self {
            Self::Nowhere => None,
            Self::UnderRoot(path) => Some(format!(
                "run `git -C {} {args}` from the project root",
                shell_word(&path.to_string_lossy())
            )),
            Self::Elsewhere => Some(format!(
                "run `git {args}` in the worktree that has `{base}` checked out"
            )),
            Self::Gone if !switches_by_name(base) => None,
            Self::Gone => {
                let step = format!("`git switch {}` and `git {args}`", shell_word(base));
                Some(self.after_prune(base, &step))
            }
        }
    }

    /// `step`, an instruction that git refuses while a worktree that is gone still counts as
    /// having `base`, after the prune that ends that.
    pub(crate) fn after_prune(&self, base: &str, step: &str) -> String {
        match self {
            Self::Gone => format!(
                "run `git worktree prune`, since the worktree that has `{base}` checked out is \
                 gone, then {step}"
            ),
            _ => step.to_string(),
        }
    }
}

/// The worktree of the repository at `project_root` that has `base` checked out.
/// Git lists real paths, so the root is resolved before the two are compared.
pub(crate) fn base_holder(project_root: &Path, base: &str) -> BaseHolder {
    base_checkout(project_root, base).0
}

/// [`base_holder`], and the directory whose files a printed command for `base` changes: the
/// worktree that has it, else the project root, where the command switches to it. That
/// directory is for a look into it and never for a text, since it can be an absolute path
/// outside the project (WR-02).
pub(crate) fn base_checkout(project_root: &Path, base: &str) -> (BaseHolder, PathBuf) {
    let holder = worktree::list(project_root)
        .unwrap_or_default()
        .into_iter()
        .find(|worktree| worktree.branch.as_deref() == Some(base));
    let Some(holder) = holder else {
        return (BaseHolder::Nowhere, project_root.to_path_buf());
    };
    if matches!(holder.path.try_exists(), Ok(false)) {
        return (BaseHolder::Gone, project_root.to_path_buf());
    }
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let place = match real(&holder.path).strip_prefix(real(project_root)) {
        Ok(path) if path.as_os_str().is_empty() => BaseHolder::UnderRoot(PathBuf::from(".")),
        Ok(path) => BaseHolder::UnderRoot(path.to_path_buf()),
        Err(_) => BaseHolder::Elsewhere,
    };
    (place, holder.path)
}

/// `text` as one word for `sh`: as it is when no character is special there,
/// else in single quotes.
pub(crate) fn shell_word(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._/-".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        return text.to_string();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Whether git switches to the branch `name` when it is given that name. It takes a branch named
/// `@` and reads the name as `HEAD`: `git switch @` fails, and `git checkout @` exits 0 and
/// switches nothing, so a merge or a rebase after it changes the branch that is checked out
/// (#659). No other name that `validate_base_branch` accepts is read so.
pub(crate) fn switches_by_name(name: &str) -> bool {
    name != "@"
}

/// Why no command here switches to a branch that [`switches_by_name`] is not true for.
pub(crate) fn no_switch_to(name: &str) -> String {
    format!("git reads `{name}` as `HEAD` and switches to no branch of that name")
}

/// Builds the operator-facing refusal message for a `Behind` result that
/// could not be safely fast-forwarded — modelled on `unreachable_message`:
/// self-contained, actionable, naming the exact repair command for where the
/// base is checked out (`holder`), and containing **no absolute filesystem
/// path** (WR-02 — on Linux a path embeds the operator's username, and this
/// string reaches operator output). Names refs, commands and a path relative
/// to the project root only. The commands name origin's branch by its full ref, and
/// the fetch says where it goes, so a tag of the same name is not taken for it (#658), and
/// writes nowhere else, like [`fetch_within`] (#661).
/// `aside` goes before the command; [`crate::setup::place_to_join`] gives it and `holder`.
pub(crate) fn stale_base_message(
    base: &str,
    remote_ref: &str,
    count: u32,
    holder: &BaseHolder,
    aside: Option<&str>,
) -> String {
    use crate::setup::after;
    let (local, remote) = (Revision::local_branch(base), Revision::origin_branch(base));
    let (base_word, remote_word) = (shell_word(base), shell_word(remote.as_str()));
    let (why, way_on) = match holder.run_there(base, &format!("merge --ff-only {remote_word}")) {
        Some(there) => (
            "it is checked out",
            format!("To update it, {}", after(aside, &there)),
        ),
        None => {
            let refspec = shell_word(&format!("+{local}:{remote}"));
            let fetch = format!("git fetch --no-tags --refmap= {ORIGIN} {refspec}");
            let way_on = if switches_by_name(base) {
                let update = format!(
                    "run `{fetch} && git checkout {base_word} && git merge --ff-only {remote_word}`"
                );
                format!(
                    "Switch off `{base}` if it is currently checked out, then {}",
                    after(aside, &update)
                )
            } else {
                // It is only behind, so to move it loses nothing.
                let update = format!("run `{fetch} && git branch -f {base_word} {remote_word}`");
                format!("To update it, {}", holder.after_prune(base, &update))
            };
            (
                "it is currently checked out, or the fast-forward itself failed",
                way_on,
            )
        }
    };
    format!(
        "`{base}` is {count} commit(s) behind `{remote_ref}` and could not be safely \
         fast-forwarded ({why}) — `devflow start` refuses to fork a phase worktree from a \
         stale base. {way_on}, {}.",
        start_again(base)
    )
}

/// The end of a refusal about `base`: to run `start` again, always with the base. What named it
/// may be a `--base`, or the `devflow.toml` that the steps before had moved away, and a plain
/// `start` then forks from another base, from `develop` without a word (#662).
fn start_again(base: &str) -> String {
    format!(
        "then re-run `devflow start` with `--base {}`",
        shell_word(base)
    )
}

/// The refusal when `base` moved after it was compared with origin's. It names no repair: what
/// was compared is not what `base` is now, and a command for a base that is only behind could
/// drop the new commit (#653).
fn moved_base_message(base: &str, remote_ref: &str) -> String {
    format!(
        "`{base}` changed while `devflow start` compared it with `{remote_ref}`, so `start` left \
         it as it is and created nothing. Wait until nothing else changes `{base}`, {}.",
        start_again(base)
    )
}

/// The refusal for a `base` that lacks commits of origin's and is a symbolic ref to `target`. An
/// update of it, by `start` or by a command named here, would move `target`, which a worktree can
/// have checked out without git listing `base` for it (#661).
fn pointing_base_message(base: &str, remote_ref: &str, target: &str) -> String {
    format!(
        "`{base}` lacks commits that `{remote_ref}` has, and it is no branch of its own: it only \
         points to `{target}`. An update would change that one, so `devflow start` changed nothing. \
         Start from a local branch, with its name after `--base`, or make `{base}` a \
         branch of its own, {}.",
        start_again(base)
    )
}

/// How to join origin's commits to a `base` that git does not switch to and no worktree has: a
/// worktree can have such a branch, and in words, because no one command does it.
pub(crate) fn join_in_a_worktree(base: &str) -> String {
    format!(
        "check `{base}` out in a worktree of its own and merge `{ORIGIN}/{base}` there, because {}",
        no_switch_to(base)
    )
}

/// The refusal for a `Diverged` result, under the rules of
/// [`stale_base_message`]. Where a worktree holds the base it names the merge
/// that keeps both sides, and the pull request a protected base needs instead.
/// Where none does, no command may move another branch: `git branch -f` moves the
/// base alone, and git refuses it once a worktree has the base (#658). It touches no file, so
/// `aside` goes before the other command only.
pub(crate) fn diverged_base_message(
    base: &str,
    remote_ref: &str,
    holder: &BaseHolder,
    aside: Option<&str>,
) -> String {
    use crate::setup::after;
    let remote = Revision::origin_branch(base);
    let (base_word, remote_word) = (shell_word(base), shell_word(remote.as_str()));
    let way_on = match holder.run_there(base, &format!("merge {remote_word}")) {
        Some(there) => format!(
            "It is checked out, so to join the two {}, or, where `{base}` is protected, push its \
             local commits through a pull request instead",
            after(aside, &there)
        ),
        None => {
            let keep = if switches_by_name(base) {
                after(
                    aside,
                    &format!("run `git checkout {base_word} && git rebase {remote_word}`"),
                )
            } else {
                join_in_a_worktree(base)
            };
            let drop = format!("run `git branch -f {base_word} {remote_word}`");
            format!(
                "To keep `{base}`'s local commits, {keep}. If they are disposable, {} instead",
                holder.after_prune(base, &drop)
            )
        }
    };
    format!(
        "`{base}` and `{remote_ref}` have diverged — neither is an ancestor of the other, so \
         `devflow start` refuses to fork a phase worktree from either. {way_on}, {}.",
        start_again(base)
    )
}

/// Whether `base` is checked out in ANY worktree of the repository at
/// `project_root` — not just `project_root`'s own `HEAD`. `git update-ref`
/// has no checked-out-branch protection of its own (unlike `git branch -f`,
/// which refuses on its own for the checked-out branch of any worktree), so
/// this predicate is the only thing standing between a fast-forward write
/// and a live worktree whose HEAD, index and working tree are pinned to
/// `base`.
///
/// Parses `git worktree list --porcelain`, whose output is one stanza per
/// worktree; an attached worktree's stanza carries a line reading exactly
/// `branch refs/heads/<name>` (a detached worktree emits `detached`, a bare
/// main repository emits `bare`). The line is compared as it is, since a name can
/// end in white space beyond ASCII (#658). A worktree that is registered but
/// `prunable` (its directory has been deleted but not yet pruned) still
/// counts as checked out here, matching `git branch -f`'s own behaviour —
/// deliberately conservative.
///
/// Returns `true` (refuse-safe) on a spawn error or a non-zero exit — the
/// OPPOSITE polarity to this module's fail-open-where-blind contract for
/// `Undeterminable` elsewhere, because the consequence of a wrong answer
/// here is a destructive ref write, not a refusal to start.
pub(crate) fn base_is_checked_out_anywhere(project_root: &Path, base: &str) -> bool {
    let out = git_command(project_root)
        .args(["worktree", "list", "--porcelain"])
        .output();
    match out {
        Ok(out) if out.status.success() => {
            let needle = format!("branch refs/heads/{base}");
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|line| line == needle)
        }
        _ => true,
    }
}

/// Compare-and-swap fast-forward of `refs/heads/<base>` to `new`, conditional
/// on the ref currently equalling `expected_old` — git's `<oldvalue>`
/// parameter to `update-ref`. Supplying it is what makes this write refuse
/// when the ref has moved since the caller last observed it; WITHOUT it,
/// `git update-ref` is an unconditional write that will move a ref
/// backwards onto a non-descendant if the ref changed between the caller's
/// read and this write.
///
/// It writes the ref itself and through no symbolic ref (`--no-deref`), so no
/// other branch moves.
///
/// Returns `false` on a spawn error or a non-zero exit (including a
/// mismatched `expected_old`), never panics.
pub(crate) fn fast_forward_base_ref(
    project_root: &Path,
    base: &str,
    expected_old: &str,
    new: &str,
) -> bool {
    git_command(project_root)
        .args([
            "update-ref",
            "--no-deref",
            &format!("refs/heads/{base}"),
            new,
            expected_old,
        ])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

/// The warning [`ensure_base_ref_current`] prints when a base branch's
/// currency cannot be determined.
///
/// A pure function rather than an inline `format!` for one reason: the arm
/// that emits it has no injectable writer anywhere in its call path, so a
/// test asserting only that `ensure_base_ref_current` returns `Ok(())` stays
/// green after this message is deleted or reworded. Extracting it is what
/// makes the message contract assertable at all.
pub(crate) fn undeterminable_currency_warning(base: &str) -> String {
    format!(
        "warning: could not determine whether `{base}` is current with `{ORIGIN}/{base}` \
         — proceeding without a currency check (fail-open, per this module's \
         fail-open-where-blind contract)"
    )
}

/// The one line [`ensure_base_ref_current`] prints when the project has no
/// `origin` remote at all (OPS-03). It replaces the fetch-failure line and
/// the undeterminable-currency warning, which would both follow from that
/// single cause.
fn missing_remote_line(base: &str) -> String {
    format!(
        "warning: no `{ORIGIN}` remote is configured — skipping the check that `{base}` \
         is current with `{ORIGIN}/{base}` (fail-open)"
    )
}

/// Whether the repository at `project_root` has a remote named `origin`:
/// `Some(false)` only when `git remote` ran and did not list it. `None` when
/// git could not answer, so the caller keeps its existing fetch-and-compare
/// path rather than guessing that the remote is missing.
fn origin_is_configured(project_root: &Path) -> Option<bool> {
    let output = git_command(project_root).args(["remote"]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|name| name.trim() == ORIGIN),
    )
}

/// Refuse before `devflow start` forks anything when `base` is stale
/// relative to its remote. A project with no `origin` remote at all gets
/// one line saying so and proceeds (OPS-03); a remote that exists but cannot
/// be fetched is a different cause and keeps its own lines. `Current`, `Ahead` and `Undeterminable` all
/// return `Ok(())` (the last with a warning — the guard fails open where it
/// cannot see, mirroring [`ensure_phase_reachable_on_base`]).
///
/// The `Behind` arm implements the operator's 2026-07-27 adjudication
/// (999.51/D-18a): fast-forward when it is safe to do so, else refuse
/// loudly. `Behind` establishes losslessness for the two commits that were
/// compared — it says nothing about the instant of the write, since another
/// writer, a hook, or a concurrent `devflow` may move `base` in between. The
/// fast-forward is therefore a compare-and-swap:
/// [`fast_forward_base_ref`] is called with the compared commits
/// ([`ComparedTips`]) and not with a second read of the refs, so a base that
/// moved after it was compared causes the write to refuse rather than silently
/// discard the intervening commit(s) (#653). The refusal is then about the
/// move, since `Behind` and its repair may not be true of the new commit.
///
/// The checked-out precondition is evaluated across EVERY worktree of the
/// repository via [`base_is_checked_out_anywhere`], not just
/// `project_root`'s own `HEAD` — necessary because `git update-ref` carries
/// no checked-out-branch protection of its own, unlike `git branch -f`.
///
/// RESIDUAL, documented rather than eliminated: a worktree that checks out
/// `base` in the window between the repository-wide scan and the
/// compare-and-swap is not protected by the scan; the compare-and-swap still
/// prevents a lost update in that window, but it cannot prevent that
/// worktree from observing a moved HEAD.
///
/// On ANY failure (checked out anywhere, the compare-and-swap refusing, spawn
/// error, non-zero exit) this refuses — never proceed silently after a failed
/// fast-forward. The refusal is the one for a stale base, or, when the base is
/// not at the compared commit any more, the one that says it moved.
///
/// `Diverged` always refuses — a divergent base is never silently forked
/// from.
pub(crate) fn ensure_base_ref_current(project_root: &Path, base: &str) -> Result<(), CliError> {
    ensure_base_ref_current_to(&mut std::io::stderr(), project_root, base)
}

/// [`ensure_base_ref_current`] with its operator output sent to `out`, so a
/// test can assert the lines an operator sees.
fn ensure_base_ref_current_to(
    out: &mut dyn std::io::Write,
    project_root: &Path,
    base: &str,
) -> Result<(), CliError> {
    if origin_is_configured(project_root) == Some(false) {
        let _ = writeln!(out, "{}", missing_remote_line(base));
        return Ok(());
    }
    let compared = base_ref_currency_to(out, project_root, base);
    settle_base_ref(out, project_root, base, compared)
}

/// What [`ensure_base_ref_current_to`] does about the answer of [`base_ref_currency_to`]. On its
/// own, so that a test can move the base between the two.
fn settle_base_ref(
    out: &mut dyn std::io::Write,
    project_root: &Path,
    base: &str,
    (currency, tips): (BaseRefCurrency, Option<ComparedTips>),
) -> Result<(), CliError> {
    if matches!(
        currency,
        BaseRefCurrency::Behind { .. } | BaseRefCurrency::Diverged
    ) && let TrackingRef::PointsTo(target) =
        tracking_ref_kind(project_root, &Revision::local_branch(base))
    {
        let remote_ref = format!("{ORIGIN}/{base}");
        let message = pointing_base_message(base, &remote_ref, &target);
        return Err(CliError::Message(message));
    }
    match currency {
        BaseRefCurrency::Current | BaseRefCurrency::Ahead => Ok(()),
        // FAIL DIRECTION: OPEN. This arm is what allows a local-only
        // planning branch — one with no `origin/<base>` tracking ref, the
        // shape 45-01/AUTO-01 exists to support — to launch at all. Refusing
        // here would convert "we cannot see the remote" into "your base is
        // stale", which is the AUTO-01 defect wearing a different hat.
        // Guarded by
        // `base_ref_currency_is_undeterminable_when_the_remote_ref_is_absent`
        // (the classification) and
        // `ensure_base_ref_current_fails_open_for_a_local_only_planning_branch`
        // (the disposition); the WARNING's own text is guarded separately by
        // `undeterminable_currency_warning_names_the_branch_and_its_disposition`.
        BaseRefCurrency::Undeterminable => {
            let _ = writeln!(out, "{}", undeterminable_currency_warning(base));
            Ok(())
        }
        BaseRefCurrency::Diverged => {
            let remote_ref = format!("{ORIGIN}/{base}");
            let origin = Revision::origin_branch(base);
            let (holder, aside) = crate::setup::place_to_rebase(project_root, base, &origin);
            Err(CliError::Message(diverged_base_message(
                base,
                &remote_ref,
                &holder,
                aside.as_deref(),
            )))
        }
        BaseRefCurrency::Behind { count } => {
            let remote_ref = format!("{ORIGIN}/{base}");

            if let Some(ComparedTips { local, remote }) = tips {
                if !base_is_checked_out_anywhere(project_root, base)
                    && fast_forward_base_ref(project_root, base, local.as_str(), remote.as_str())
                {
                    let _ = writeln!(
                        out,
                        "advanced `{base}` to `{remote_ref}` ({count} commit(s) fast-forwarded)"
                    );
                    return Ok(());
                }
                if tip_of(project_root, &Revision::local_branch(base)) != Some(local) {
                    return Err(CliError::Message(moved_base_message(base, &remote_ref)));
                }
            }
            let origin = Revision::origin_branch(base);
            let (holder, aside) = crate::setup::place_to_join(project_root, base, &origin);
            Err(CliError::Message(stale_base_message(
                base,
                &remote_ref,
                count,
                &holder,
                aside.as_deref(),
            )))
        }
    }
}

// ---------------------------------------------------------------------------
// 17c: preflight readiness gate (D-13-D-16) — generic universal checks +
// adapter hook, run from `launch_stage` before the agent is spawned so a
// readiness failure is caught before any agent time is spent.
// ---------------------------------------------------------------------------

/// The driver-driven interactivity gate (999.106): whether `stage` can run
/// headless is declared by the driver's `interactivity_mode`, not a hardcoded
/// `agent == Codex` check. `RequiresExistingArtifact` gates **the first stage
/// only**, Plan (CONTEXT.md must already be on develop in auto mode — a
/// pre-existing input, since no stage runs the discussion); no PLAN.md is
/// required, because PLAN.md is an *output* the phase itself produces. `HeadlessSafe` is never refused; `RequiresTypedSubagents`
/// / `InteractiveOnly` have no headless path at all. Routes the failure
/// through the preflight gate (D-15) rather than a hard error. The driver is a
/// parameter so the `RequiresExistingArtifact` gate stays tested now that no
/// production driver declares it (#330 lifted codex's Plan refusal).
pub(crate) fn preflight_interactivity_check_with(
    project_root: &Path,
    state: &State,
    driver: &dyn agents::AgentDriver,
) -> Result<(), String> {
    use devflow_core::agents::InteractivityMode;
    match driver.interactivity_mode(state.stage) {
        InteractivityMode::HeadlessSafe => Ok(()),
        InteractivityMode::RequiresExistingArtifact => {
            // The base is resolved per project (45-01 / D-01), but the run's
            // OWN base is the one that matters: `DEVFLOW_BASE_BRANCH` lives
            // in the environment of whichever shell ran `devflow start`, and
            // a `devflow resume` from a fresh shell re-enters here without
            // it. Re-resolving from ambient configuration would then probe
            // `develop` for a `-CONTEXT.md` that only ever existed on the
            // configured base, and refuse a valid run as unrunnable
            // (CR-45-01). `State::base_branch` is what `start` recorded, so
            // prefer it and fall back to the resolver only when absent.
            //
            // Still a fail-open advisory on the resolver's `Err`: it falls
            // back to the default trunk rather than propagating, because
            // `commands::start` already refuses on that same `Err` before any
            // run reaches here.
            let base = state.base_branch.clone().unwrap_or_else(|| {
                devflow_core::config::base_branch(project_root)
                    .map(|resolved| resolved.value)
                    .unwrap_or_else(|_| devflow_core::config::DEVELOP.to_string())
            });
            if state.mode == Mode::Auto
                && state.stage == Stage::Plan
                && !phase_artifact_on_base(
                    project_root,
                    state.phase,
                    "-CONTEXT.md",
                    &Revision::local_branch(&base),
                )
            {
                return Err(format!(
                    "phase {} has no -CONTEXT.md on `{base}` — {} cannot run the {} \
                     stage headlessly in auto mode",
                    state.phase,
                    driver.name(),
                    state.stage,
                ));
            }
            Ok(())
        }
        other => Err(format!(
            "{} declares {} as {:?} — that stage cannot run headless",
            driver.name(),
            state.stage,
            other,
        )),
    }
}

// ---------------------------------------------------------------------------
// D-07 (35.1-03): refuse an unattended launch, before any agent time is spent,
// when the conditions that let it FINISH do not hold.
//
// Phase 35.1 makes checkpoint auto-approval possible; it does not make it
// universal. Two things each independently defeat it, silently, and each one
// turns an overnight run into a stall discovered the next morning. (A third,
// a Code launch with no chain-flag guard, went in 54.3: the runner engages the
// guard for every launch shape, #393.)
// ---------------------------------------------------------------------------

/// The four states one unattended-launch prerequisite can be in.
///
/// The fourth variant is not a nicety (F-12, C3): at Plan a phase genuinely
/// has no plans yet, and folding that into [`Self::Undetermined`] would refuse
/// every unattended launch ever started.
///
/// Reasons are kept SHORT on purpose. [`run_preflight`] stores the joined
/// refusal string whole (up to [`truncate_reason`]'s bound), but the banner,
/// `gate list` and the notify hook show only the start of the gate context,
/// cut with a 39-character truncation marker, and several verbose reasons would
/// not survive that cut. The unbounded detail lives in the printed report
/// instead.
#[derive(Debug)]
enum ConditionState {
    /// Observed to hold.
    Holds,
    /// Observed NOT to hold.
    DoesNotHold(String),
    /// Could not be observed either way. Refuses, per D-07's fail-closed rule:
    /// "unreadable" is a different fact from "absent", and neither is a pass.
    Undetermined(String),
    /// Not yet determinable at this stage, and legitimately so.
    NotYetApplicable(String),
}

impl ConditionState {
    /// The report label. Refusing states are shouted so a skim of a monitor log
    /// finds them.
    fn label(&self) -> &'static str {
        match self {
            Self::Holds => "holds",
            Self::DoesNotHold(_) => "DOES NOT HOLD",
            Self::Undetermined(_) => "COULD NOT BE DETERMINED",
            Self::NotYetApplicable(_) => "not yet applicable",
        }
    }

    /// Whether this state refuses an unattended launch — exactly
    /// [`Self::DoesNotHold`] and [`Self::Undetermined`].
    fn refuses(&self) -> bool {
        matches!(self, Self::DoesNotHold(_) | Self::Undetermined(_))
    }

    /// The explanation carried by every state but [`Self::Holds`].
    fn detail(&self) -> Option<&str> {
        match self {
            Self::Holds => None,
            Self::DoesNotHold(reason)
            | Self::Undetermined(reason)
            | Self::NotYetApplicable(reason) => Some(reason),
        }
    }
}

/// D-07: whether the unattended-launch check applies to `stage` — `Plan` and
/// `Code`, split out as its own pure predicate so "does not run for a
/// non-applicable stage" is unit-testable with no fixture at all.
///
/// `Plan` is the earliest stage `devflow start` launches, so a refusal there
/// costs zero agent time. `Code` is where C3 first becomes determinable and
/// where the mechanism is actually used.
fn unattended_launch_check_applies(stage: Stage) -> bool {
    matches!(stage, Stage::Plan | Stage::Code)
}

/// C1: the GSD config at the launch root exists, parses, and can hold the flag.
///
/// DevFlow cannot set the chain flag in a file it cannot read or write, and
/// GSD's `check auto-mode` reads nothing else.
///
/// Absent and unreadable are reported as DIFFERENT states on purpose. A file
/// that is not there is a different fact from a file that cannot be read, and
/// collapsing them is the "unreachable is not absent" error this project
/// already has a rule about.
///
/// T-35.1-16: no reason below embeds the absolute config path.
/// [`gsd_config::GsdConfigError::Missing`] carries a `PathBuf` and renders it,
/// so its `Display` is deliberately NOT used; the `Io` arm reports
/// [`std::io::ErrorKind`] rather than the error's own message for the same
/// reason.
///
/// `base` is the branch the run recorded at its start, named with `devflow init` in every
/// reason so a `resume` says what to do (56 D-10). What is accepted is less strict than
/// `start`'s own check, [`crate::setup::base_config`]: any JSON value passes here.
fn unattended_config_condition(launch_root: &Path, base: Option<&str>) -> ConditionState {
    let forked = base.map_or(String::new(), |base| {
        format!("the run forked from `{base}`; ")
    });
    let way_on = format!(" ({forked}`devflow init` sets the project up)");
    match gsd_config::auto_chain_active(launch_root) {
        Ok(_) => ConditionState::Holds,
        Err(GsdConfigError::Missing(_)) => ConditionState::DoesNotHold(format!(
            "no `.planning/config.json` under the launch root — nowhere for the chain flag \
             to live{way_on}"
        )),
        Err(GsdConfigError::Json(err)) => ConditionState::Undetermined(format!(
            "`.planning/config.json` does not parse ({err}) — unreadable is not absent{way_on}"
        )),
        Err(GsdConfigError::Io(err)) => ConditionState::Undetermined(format!(
            "`.planning/config.json` could not be read ({}) — unreadable is not absent{way_on}",
            err.kind()
        )),
    }
}

/// The launch-time checks on a fallback agent (D-02, D-03), shared by `start` and
/// `resume`. `state` is the run as it would launch: its `agent` is the primary the
/// fallback stands behind.
///
/// In order: the fallback must differ from the agent (D-02); its binary must be
/// installed; it must have a `devflow_ask` registration ([`ensure_ask_registration`],
/// the one agent check, in every mode); its driver must report healthy. No launch shape
/// is asked: the runner engages the chain-flag guard for every launch shape (54.3,
/// #393). Best effort by decision (D-03):
/// stage-dependent preflight conditions cannot be evaluated at launch, and the full
/// bundle runs again at the handoff.
///
/// Reads nothing from disk and writes nothing, so a caller can run it before any
/// commit and a refusal leaves the run as it was.
/// Validate `fallback` against `state`, returning the plain refusal reason
/// without a CLI-flag or config-key prefix.
fn validate_fallback_reason(state: &State, fallback: AgentKind) -> Result<(), String> {
    if fallback == state.agent {
        return Err(format!(
            "is the run's own agent ({agent}); a fallback must be a different agent",
            agent = state.agent
        ));
    }
    ensure_agent_binary(agent_program(fallback)).map_err(|err| format!("is not ready: {err}"))?;
    ensure_ask_registration(fallback).map_err(|err| format!("is not ready: {err}"))?;
    let mut candidate = state.clone();
    candidate.agent = fallback;
    // D-17 (#287): a health check that timed out keeps its own text, which starts
    // with `HEALTH_CHECK_TIMED_OUT` and names the command and the bound, so the
    // refusal reads as a timeout and stays recognisable; any other error is `not ready`.
    agents::driver_for(fallback)
        .health(&candidate)
        .map_err(|err| {
            if agents::health_check_timed_out(&err) {
                err
            } else {
                format!("is not ready: {err}")
            }
        })
}

pub(crate) fn validate_fallback_agent(
    state: &State,
    fallback: AgentKind,
) -> Result<(), RotationRefusal> {
    validate_fallback_reason(state, fallback).map_err(|reason| {
        RotationRefusal::of_member(
            fallback,
            &reason,
            format!("--fallback-agent {fallback} {reason}"),
        )
    })
}

/// Validate a member supplied by `devflow.toml`'s `fallback_agents` key:
/// applies the same checks as [`validate_fallback_agent`] while naming the
/// config key rather than the `--fallback-agent` flag in the refusal reason.
pub(crate) fn validate_fallback_agent_from_config(
    state: &State,
    fallback: AgentKind,
) -> Result<(), RotationRefusal> {
    validate_fallback_reason(state, fallback).map_err(|reason| {
        RotationRefusal::of_member(
            fallback,
            &reason,
            format!(
                "devflow.toml's fallback_agents ({fallback}) is refused: {fallback} {reason}\npass \
                 --fallback-agent <other> to choose another fallback, or remove \
                 {fallback} from fallback_agents in devflow.toml"
            ),
        )
    })
}

/// A fallback rotation refused by [`validate_fallback_rotation`] (FAIL-01, D-17):
/// the refusal `start` and `resume` report, and the member whose health check timed
/// out when that was the refusal (#287). `resume`, which has the run's event log,
/// records a timeout as `agent_health_check_timed_out`; `start` refuses before the
/// run exists, so its refusal text alone names the timeout.
#[derive(Debug)]
pub(crate) struct RotationRefusal {
    /// The refusal as the command reports it.
    pub(crate) error: CliError,
    /// The member whose health check timed out, when that refused the rotation.
    pub(crate) timed_out: Option<AgentKind>,
}

impl RotationRefusal {
    /// The refusal of `member` for `reason` ([`validate_fallback_reason`]'s text),
    /// reported as `message`: a timed-out health check names `member` in `timed_out`.
    fn of_member(member: AgentKind, reason: &str, message: String) -> Self {
        RotationRefusal {
            error: CliError::Message(message),
            timed_out: agents::health_check_timed_out(reason).then_some(member),
        }
    }
}

impl From<CliError> for RotationRefusal {
    fn from(error: CliError) -> Self {
        RotationRefusal {
            error,
            timed_out: None,
        }
    }
}

impl From<RotationRefusal> for CliError {
    fn from(refusal: RotationRefusal) -> Self {
        refusal.error
    }
}

impl std::fmt::Display for RotationRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

/// Where a fallback rotation came from, so a refusal names the flag or the config key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RotationSource {
    /// The repeated `--fallback-agent` flag of `start` or `resume`.
    Flag,
    /// `devflow.toml`'s fallback key (`start` only).
    Config,
}

/// The refusal of a rotation that names a member twice, for its `source`. Checked
/// by [`validate_fallback_rotation`], and by `start` on `devflow.toml`'s list
/// before it skips the run's own agent, so that skip cannot hide a duplicate
/// (#584 item 5, re-review).
pub(crate) fn refuse_listed_twice(
    members: &[AgentKind],
    source: RotationSource,
) -> Result<(), RotationRefusal> {
    for (index, &member) in members.iter().enumerate() {
        if members[..index].contains(&member) {
            return Err(RotationRefusal::from(CliError::Message(match source {
                RotationSource::Flag => format!(
                    "--fallback-agent {member} is listed twice; the fallback rotation is walked \
                     once, so name each agent at most once"
                ),
                RotationSource::Config => format!(
                    "devflow.toml's fallback_agents lists {member} twice; the rotation is \
                     walked once, so name each agent at most once"
                ),
            })));
        }
    }
    Ok(())
}

/// The launch-time checks on a fallback rotation (FAIL-01, D-02), shared by `start`
/// and `resume`. `state` is the run as it would launch: its `agent` is the agent the
/// rotation follows.
///
/// Before any per-member check, it refuses a member listed twice (naming it) and a
/// member equal to the run's own agent: a rotation is walked once in order, so a
/// repeat could never be used and the run's agent is never in its own rotation. Then
/// each member, in order, gets [`validate_fallback_agent`] (`source` the flag) or
/// [`validate_fallback_agent_from_config`] (`source` the config key). Reads nothing
/// from disk and writes nothing, so a refusal leaves the run as it was.
pub(crate) fn validate_fallback_rotation(
    state: &State,
    members: &[AgentKind],
    source: RotationSource,
) -> Result<(), RotationRefusal> {
    let check = |member: AgentKind| match source {
        RotationSource::Flag => validate_fallback_agent(state, member),
        RotationSource::Config => validate_fallback_agent_from_config(state, member),
    };
    refuse_listed_twice(members, source)?;
    // The run's own agent: the per-member check reports it before any other check.
    if let Some(&own) = members.iter().find(|member| **member == state.agent) {
        return check(own);
    }
    members.iter().try_for_each(|&member| check(member))
}

/// Print the one line `start` and `resume` show for a fallback rotation (T-51-11,
/// FAIL-01 D-04): the agent the rotation follows and its unused members in order, or
/// `none left` for an empty rotation.
///
/// Written to `out`, a stream the caller picks (D-04 as confirmed by operator decision
/// 4): stderr for a `start` that launches and follows and for `resume`, stdout for
/// `start --dry-run`. Written to the stream directly, not through `println!` or
/// `eprintln!`: libtest captures those from a test thread, and the tests that pin this
/// line read it from a child test process's output. A failed write is ignored: the
/// rotation is already in the run state, which is the record that counts.
pub(crate) fn print_rotation_notice_to(
    out: &mut dyn std::io::Write,
    members: &[AgentKind],
    agent: AgentKind,
) {
    let _ = if members.is_empty() {
        writeln!(out, "fallback rotation after {agent}: none left")
    } else {
        let members = members
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(
            out,
            "fallback rotation after {agent}: {members} (in order, on a rate limit at any stage)"
        )
    };
}

/// C3: no plan for this phase declares a checkpoint GSD never auto-approves.
///
/// Those two markers block in EVERY mode (`checkpoints.md` rule 6), so their
/// presence makes an unattended stall certain regardless of everything this
/// phase builds.
///
/// "No plans yet" is deliberately read differently at the two applicable
/// stages: pending at Plan (the phase is not planned yet — normal), and
/// undetermined at Code (plans should exist by then, and their absence is an
/// anomaly, not a pass).
fn unattended_planned_checkpoint_condition(launch_root: &Path, state: &State) -> ConditionState {
    let plans = PhasePlans::read(launch_root, state.phase);
    if plans.is_empty() {
        let reason = "the phase has no plan files yet".to_string();
        return if state.stage == Stage::Plan {
            ConditionState::NotYetApplicable(format!("{reason} — re-evaluated at Code"))
        } else {
            ConditionState::Undetermined(format!("{reason}, but Code expects them"))
        };
    }
    if plans.human_only().next().is_none() {
        return ConditionState::Holds;
    }
    // #432: only a human-only plan that is not executed blocks; one already
    // executed (its checkpoint handled) does not. `executed`, not GSD's
    // `incomplete_plans` alone: execute-phase reruns a plan whose SUMMARY is
    // `status: blocked`, which `init.execute-phase` does not list (#506).
    let progress = match read_plan_progress(launch_root, state.phase) {
        Ok(progress) => progress,
        Err(failure) => {
            return ConditionState::Undetermined(format!(
                "rule 6: a plan declares a human-only checkpoint and `gsd query \
                 init.execute-phase {}` failed ({}), so whether it still runs is unknown",
                state.phase,
                failure.label()
            ));
        }
    };
    // Rule 6 does not read phase-plan-index's `blocked_by`, so a human-only
    // plan behind a halted dependency is refused although execute-phase would
    // skip it: the refusal is the safe direction (#519 IN-c).
    let still_to_run = plans
        .human_only()
        .any(|plan| !progress.is_executed(&plan.plan_file));
    if still_to_run {
        return ConditionState::DoesNotHold(
            "a plan declares a `blocking-human` gate or a `human-action` checkpoint, which \
             no mode auto-approves (checkpoints.md rule 6)"
                .to_string(),
        );
    }
    ConditionState::Holds
}

/// D-07: refuse an unattended launch whose prerequisites do not definitely
/// hold, and report them either way.
///
/// **D-07 is fail-CLOSED, and warn-and-proceed was rejected rather than
/// overlooked.** Anything that is not a definite pass — including "could not be
/// determined" — refuses. A warning is read by nobody in an unattended run,
/// which is the only kind of run this check exists for.
///
/// **D-08, one path with two consequences.** The identical evaluation runs in
/// both modes and prints the identical per-condition report; only the
/// disposition differs. `Mode::Supervise` always returns `Ok(())`, so an
/// operator can rehearse an unattended run's viability without being blocked
/// out of a supervised one. Printing in both modes is the whole point of the
/// supervise arm — do not "optimize" the report behind the auto branch.
///
/// **D-09: there is no override, and its absence is a decision, not an
/// oversight.** No flag, no environment variable, no config key, and no
/// parameter beyond `(&Path, &State)` turns this refusal into a warning.
/// **Both external review lanes objected to this on record** — a false-positive
/// refusal has no in-product recovery — and the operator heard the objection
/// and let the decision stand (registered as T-35.1-15, disposition `accept`).
/// If it bites in practice, reopen D-09 as a decision; do not quietly add the
/// escape hatch a later reader might assume was simply forgotten.
///
/// **What "refuses" actually does (F-15), stated rather than implied.** This
/// plugs into [`generic_preflight_checks`], so a refusal takes that framework's
/// existing disposition: the agent is never spawned ([`run_preflight`] returns
/// `Ok(false)` and `launch_stage` returns without reaching
/// `launch_stage_inner`), and the run PARKS at a named preflight gate + notify,
/// bounded by `state.preflight_retries` / [`mode::MAX_PREFLIGHT_RETRIES`],
/// after which it aborts with a logged `preflight_retry_ceiling_reached`. It is
/// NOT a process exit — Phase 17's decision 15 forbids a hard exit from this
/// framework and this check gets no exception. So the unattended run stops and
/// waits for a human rather than pushing on.
///
/// **Where the report is actually seen (F-16).** [`run_preflight`] runs from
/// `launch_stage`, which runs in the operator's own `devflow start` process for
/// the FIRST stage and in the detached `__monitor` process for every later one.
/// The Plan-stage report therefore prints to the operator's TERMINAL — which
/// is what makes D-08's rehearsal useful — and the Code-stage report prints to
/// the MONITOR LOG. Nobody should later "fix" a report they could not find.
/// A `resume --agent` handoff captures the report instead, through
/// [`generic_preflight_checks_reporting_to`], and prints it on stdout when the
/// handoff is refused and on stderr when the resume launches and follows (#376).
///
/// The signature is exactly `(&Path, &State) -> Result<(), String>` and must
/// stay that way (D-09, T-35.1-14): a parameter surface is where a future
/// bypass gets wired in.
fn preflight_unattended_launch_check(project_root: &Path, state: &State) -> Result<(), String> {
    unattended_launch_check_reporting_to(project_root, state, &mut std::io::stdout())
}

/// [`preflight_unattended_launch_check`]'s body, with the report's destination
/// made injectable so a test can assert on the bytes actually emitted rather
/// than on a re-derivation of what they ought to be.
///
/// **This does not weaken D-09.** The one extra parameter is a byte sink; it
/// cannot reach the disposition, which is decided entirely by
/// [`ConditionState::refuses`] and `state.mode` below. The function callers
/// actually reach, and the only one wired into
/// [`generic_preflight_checks`], keeps the fixed `(&Path, &State)` signature.
///
/// A write failure on the sink is deliberately IGNORED rather than propagated:
/// a closed stdout must not convert a viable launch into a refusal, nor a
/// refusal into a pass. The disposition is computed from the conditions, never
/// from whether the report reached anyone.
fn unattended_launch_check_reporting_to(
    project_root: &Path,
    state: &State,
    report: &mut dyn std::io::Write,
) -> Result<(), String> {
    if !unattended_launch_check_applies(state.stage) {
        return Ok(());
    }
    // The same spelling the chain-flag guard and the force-clear use: in
    // worktree mode the tracked `.planning/` the agent actually reads is the
    // WORKTREE's copy, not the main checkout's (999.76).
    let launch_root = state.worktree_path.as_deref().unwrap_or(project_root);

    let conditions = [
        (
            "GSD config can hold the chain flag",
            unattended_config_condition(launch_root, state.base_branch.as_deref()),
        ),
        (
            "no plan declares a human-only checkpoint",
            unattended_planned_checkpoint_condition(launch_root, state),
        ),
    ];

    // UNCONDITIONAL, and above the mode branch below on purpose (D-08).
    let _ = writeln!(
        report,
        "unattended-launch prerequisites — phase {phase}, stage {stage}, mode {mode}:",
        phase = state.phase,
        stage = state.stage,
        mode = state.mode
    );
    for (name, condition) in &conditions {
        let _ = match condition.detail() {
            Some(detail) => writeln!(report, "  [{}] {name} — {detail}", condition.label()),
            None => writeln!(report, "  [{}] {name}", condition.label()),
        };
    }

    // D-08: supervise reports and proceeds. The evaluation above already ran,
    // so the rehearsal is of the real check and not of a cheaper stand-in.
    if state.mode != Mode::Auto {
        return Ok(());
    }

    // The LABEL is carried into the refusal string, not left in the report
    // alone. "does not hold" and "could not be determined" call for different
    // operator actions — fix the condition versus go and look at why it could
    // not be observed — and the gate context is the only place some operators
    // will ever read. Keeping the distinction internal would make the
    // three-state design unobservable from outside, which is indistinguishable
    // from not having it.
    let refusals: Vec<String> = conditions
        .iter()
        .filter(|(_, condition)| condition.refuses())
        .filter_map(|(name, condition)| {
            condition
                .detail()
                .map(|detail| format!("{} [{}] — {detail}", name, condition.label()))
        })
        .collect();
    if refusals.is_empty() {
        return Ok(());
    }
    Err(format!(
        "unattended launch refused (D-07) — {}",
        refusals.join("; ")
    ))
}

/// The generic (universal) preflight checks (D-14) — the adapter-specific
/// hook is composed separately in [`run_preflight`].
///
/// CR-01 (`25-REVIEW.md`, 25-08): runs every check unconditionally and
/// aggregates every `Err` into one reason, rather than `?`-short-circuiting
/// on the first failure. `run_preflight`'s `GateAction::Advance` arm
/// relaunches via `launch_stage_inner` directly and never re-runs this
/// function — so under the old `?`-chain, a check that never ran once
/// (because an earlier check in the chain failed first) would never run at
/// all for that stage launch, and a human approving that earlier gate would
/// never have been shown the unrun check's reason. Aggregation closes that
/// hole for every check in this chain, not just the (since removed) Ship
/// check that surfaced it (`25-VERIFICATION.md`'s named fix, `25-REVIEW.md`'s option
/// (a); option (b), special-casing the `Advance` arm instead, was
/// deliberately not taken — it would not close the same hole for a future
/// check added to this chain).
///
/// Reasons are ordered by consequence, **unattended launch FIRST**, then
/// interactivity — load-bearing, not cosmetic: the joined string reaches the
/// gate context, whose start is all the banner, `gate list` and the notify
/// hook show, so a later reason is the one their cut elides.
///
/// The adapter-specific hook (composed by [`run_preflight`] via
/// `.and_then`) is deliberately NOT folded into this aggregation —
/// `25-VERIFICATION.md`'s gap-closure scope names only the generic checks;
/// this is a scope boundary, not an oversight.
pub(crate) fn generic_preflight_checks(project_root: &Path, state: &State) -> Result<(), String> {
    generic_preflight_checks_with(
        project_root,
        state,
        agents::driver_for(state.agent).as_ref(),
    )
}

/// [`generic_preflight_checks`] for an explicit `driver`, so the aggregation
/// with a `RequiresExistingArtifact` refusal stays tested (#330).
pub(crate) fn generic_preflight_checks_with(
    project_root: &Path,
    state: &State,
    driver: &dyn agents::AgentDriver,
) -> Result<(), String> {
    // D-07 (35.1-03) sits FIRST, and the position was chosen rather than
    // defaulted to, so the display cut of the gate context cannot elide it.
    //
    // The one check it CAN co-occur with is interactivity (a
    // `RequiresExistingArtifact` driver, Auto, Plan), and it outranks that deliberately: interactivity reports a
    // symptom this check also reports, with more actionable detail and a
    // per-condition breakdown. Losing the shorter, more-redundant reason to
    // truncation costs less than losing this one.
    //
    // Aggregated with `if let Err`, never `?` — see this function's CR-01 doc
    // comment above.
    aggregated(
        preflight_unattended_launch_check(project_root, state),
        preflight_interactivity_check_with(project_root, state, driver),
    )
}

/// [`generic_preflight_checks`] with the unattended report written to `report`
/// instead of stdout, so a `resume --agent` handoff can choose its stream (#376,
/// D-04). The checks and their order are [`generic_preflight_checks_with`]'s.
pub(crate) fn generic_preflight_checks_reporting_to(
    project_root: &Path,
    state: &State,
    report: &mut dyn std::io::Write,
) -> Result<(), String> {
    aggregated(
        unattended_launch_check_reporting_to(project_root, state, report),
        preflight_interactivity_check_with(
            project_root,
            state,
            agents::driver_for(state.agent).as_ref(),
        ),
    )
}

/// The generic checks' results joined in consequence order, unattended first (CR-01).
fn aggregated(
    unattended: Result<(), String>,
    interactivity: Result<(), String>,
) -> Result<(), String> {
    let reasons: Vec<String> = [unattended, interactivity]
        .into_iter()
        .filter_map(Result::err)
        .collect();
    if reasons.is_empty() {
        Ok(())
    } else {
        Err(reasons.join("; "))
    }
}

/// The context of the preflight gate for a refusal at `stage` of `phase`: the
/// way-on sentence the routers render for a preflight gate (GATE-04, D-39),
/// then the refusal's `reason`, bounded by [`truncate_reason`].
pub(crate) fn preflight_gate_context(phase: PhaseId, stage: Stage, reason: &str) -> String {
    crate::pipeline_outcomes::lead_with_way_on(
        GateKind::Preflight,
        (phase, stage),
        None,
        &format!(
            "[never-silent] preflight failed for stage {stage}: {}",
            truncate_reason(reason)
        ),
    )
}

/// How [`run_preflight`] ended, for [`crate::pipeline_launch::launch_stage`] to turn
/// into the launch. The preflight itself launches nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreflightOutcome {
    /// Every check passed: launch with the caller's prompt and archived stage.
    Proceed,
    /// A check failed and a human approved its preflight gate: launch once with no
    /// prompt override and no archived stage, skipping the re-check (D-18f, T-18-28).
    Approved,
    /// The gate was aborted or the retry ceiling was reached: launch nothing.
    Stop,
}

/// Gate a stage launch on readiness (17c, D-13-D-16): the generic universal
/// checks (D-14) plus the adapter-specific hook, called from `launch_stage`
/// before the launch is resolved, so a readiness failure is caught before
/// any agent time is spent. A failing check is NEVER a hard exit — it
/// surfaces as a named preflight gate + notify (WR-11 idiom, D-15), mirroring
/// `handle_stage_failure`'s dispatch shape exactly.
///
/// Launches nothing (D-02): it returns [`PreflightOutcome::Proceed`] when the
/// checks pass, [`PreflightOutcome::Approved`] when a human approved the gate a
/// failing check opened, and [`PreflightOutcome::Stop`] for an abort or the retry
/// ceiling. `launch_stage` turns the first two into the one launch the runner's
/// loop runs, in the runner's own process, and returns no launch for the third
/// (CR-01, 17-08 gap closure: the agent is resolved once per invocation).
///
/// 18f (D-18f): `GateAction::Advance` on a preflight gate is an explicit
/// override — the check has already been adjudicated by a human, and every
/// generic check (`preflight_unattended_launch_check`,
/// `preflight_interactivity_check`) is a
/// deterministic idempotent predicate a gate approval cannot change, so
/// re-running them is guaranteed to fail identically. **This justification
/// is sound only because [`generic_preflight_checks`] aggregates rather than
/// `?`-short-circuits (CR-01, 25-08): every applicable check has actually
/// been evaluated and its reason shown to the human before the gate opens,
/// so skipping the re-check on `Advance` cannot silently skip a check that
/// never ran once.** An approval therefore returns
/// [`PreflightOutcome::Approved`], which `launch_stage` resolves through
/// `launch_stage_inner` directly, SKIPPING this function entirely on the
/// retry. A reject is not an answer to this gate (D-39, 52-29): the answer
/// screen refuses it before its claim and reopens the gate, so the only
/// answers that reach here are approve and abort. A failed check is checked
/// again only by a later `run_preflight` call, which `state.preflight_retries` /
/// [`mode::MAX_PREFLIGHT_RETRIES`] bounds: the ceiling is checked BEFORE
/// writing another gate, so reaching it aborts with a logged
/// `preflight_retry_ceiling_reached` event instead of polling a second
/// 7-day gate timeout nobody will ever answer (T-18-27, T-18-30).
#[cfg(test)]
pub(crate) fn run_preflight(
    project_root: &Path,
    state: &mut State,
    driver: &dyn agents::AgentDriver,
) -> Result<PreflightOutcome, CliError> {
    run_preflight_with(project_root, state, driver, &|_| {})
}

/// Set in a test process to make every preflight's checks refuse, so a test can
/// drive the real refusal path (its event, its gate) from any thread.
#[cfg(test)]
pub(crate) static PREFLIGHT_REFUSES: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// [`run_preflight`], calling `on_refused` with the failing check's reason once the
/// checks refuse the launch, before the ceiling abort or the gate (#584 item 11:
/// a relaunch after a handoff records its failure while the gate waits).
pub(crate) fn run_preflight_with(
    project_root: &Path,
    state: &mut State,
    driver: &dyn agents::AgentDriver,
    on_refused: &dyn Fn(&str),
) -> Result<PreflightOutcome, CliError> {
    let stage = state.stage;
    let checked = generic_preflight_checks(project_root, state).and_then(|()| driver.health(state));
    #[cfg(test)]
    let checked = if PREFLIGHT_REFUSES.load(std::sync::atomic::Ordering::SeqCst) {
        Err("test fault: the preflight refused".to_string())
    } else {
        checked
    };
    if let Err(reason) = checked {
        // D-17 (#287): a health check that timed out is named by its own event before
        // the refusal path below, which it then takes like any failed check.
        if agents::health_check_timed_out(&reason) {
            events::emit(
                project_root,
                state.phase,
                "agent_health_check_timed_out",
                serde_json::json!({
                    "stage": stage.to_string(),
                    "agent": state.agent.to_string(),
                    "during": "preflight",
                }),
            );
        }
        on_refused(&reason);
        // Check the ceiling BEFORE writing another gate — writing the gate
        // first would let the ceiling case open yet another gate nobody
        // will answer (T-18-27).
        if state.preflight_retries >= mode::MAX_PREFLIGHT_RETRIES {
            let ceiling_reason = format!(
                "preflight retry ceiling ({}) reached for stage {stage}: {}",
                mode::MAX_PREFLIGHT_RETRIES,
                truncate_reason(&reason)
            );
            events::emit(
                project_root,
                state.phase,
                "preflight_retry_ceiling_reached",
                serde_json::json!({
                    "stage": stage.to_string(),
                    "reason": truncate_reason(&reason),
                    "ceiling": mode::MAX_PREFLIGHT_RETRIES,
                }),
            );
            abort(project_root, state, &ceiling_reason)?;
            return Ok(PreflightOutcome::Stop);
        }
        commit(state, |s| {
            s.preflight_retries = s.preflight_retries.saturating_add(1)
        })?;

        let context = preflight_gate_context(state.phase, stage, &reason);
        return match run_gate(project_root, state, stage, GateKind::Preflight, &context)? {
            Answer::Approve(ApproveRoute::StatusLess(StatusLessStep::PreflightOverride)) => {
                // D-18f: approval is an explicit override — skip the
                // just-adjudicated check on the retry (see the function
                // doc comment above).
                let _ = close_gate(project_root, state.phase, stage);
                commit(state, |s| {
                    s.gate_pending = false;
                    s.preflight_retries = 0;
                })?;
                Ok(PreflightOutcome::Approved)
            }
            // The gate wait recorded `abort_started` before it claimed this answer.
            Answer::Abort(reason) => {
                abort_recorded(project_root, state, &reason)?;
                Ok(PreflightOutcome::Stop)
            }
            // D-39 (52-29): a reject is not an answer to this gate. The answer
            // screen refuses it before its claim and reopens the gate, so no
            // other route reaches here.
            other => Err(CliError::Message(format!(
                "phase {}: the preflight gate's answer has no route here: {}",
                state.phase,
                other.resolved_fields()
            ))),
        };
    }

    // Preflight passed: reset the retry counter, persisted (the wedge this
    // counter bounds spans separate `devflow` invocations, so an in-memory
    // reset alone would not survive a monitor restart). Guarded so a
    // passing preflight on an already-zero counter does not rewrite state
    // on every single launch.
    if state.preflight_retries != 0 {
        commit(state, |s| s.preflight_retries = 0)?;
    }
    Ok(PreflightOutcome::Proceed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline_launch::launch_after_preflight;
    use crate::test_support::*;
    use devflow_core::gates::Gates;
    use devflow_core::test_support::preanswer_gate;
    use devflow_core::workflow;

    /// Operator answer (2): antigravity is refused by
    /// name, the message naming the agent and `devflow_ask`; claude, codex and
    /// pi pass.
    #[test]
    fn an_agent_without_an_ask_registration_is_refused_by_name() {
        let refused = ensure_ask_registration(AgentKind::Antigravity)
            .expect_err("antigravity has no registration and is refused")
            .to_string();
        assert!(
            refused.contains("antigravity"),
            "the refusal does not name antigravity: {refused}"
        );
        assert!(
            refused.contains("devflow_ask"),
            "the refusal does not name devflow_ask: {refused}"
        );
        for agent in [AgentKind::Claude, AgentKind::Codex, AgentKind::Pi] {
            let admitted = ensure_ask_registration(agent);
            assert!(admitted.is_ok(), "{agent} is admitted: {admitted:?}");
        }
    }

    macro_rules! enter_path_isolated_child {
        ($name:expr, $path_dir:expr) => {
            enter_path_isolated_child!($name, $path_dir, &[])
        };
        ($name:expr, $path_dir:expr, $extra_env:expr) => {
            if !devflow_core::test_support::in_child_test($name) {
                let path_dir = $path_dir;
                let output = crate::test_support::run_hermetic_test_in_child(
                    $name,
                    path_dir.path(),
                    $extra_env,
                );
                devflow_core::test_support::assert_child_ran_exactly_one_passing_test(
                    &output, $name,
                );
                return;
            }
        };
    }

    /// Local branches `named-by-flag`, `named-by-env` and `named-by-file` beside
    /// `develop` and `main`.
    fn init_repo_with_bases(root: &Path) {
        init_repo(root);
        for branch in ["named-by-flag", "named-by-env", "named-by-file"] {
            let made = devflow_core::test_support::git_command(root)
                .args(["branch", branch])
                .output()
                .unwrap();
            assert!(made.status.success(), "git branch {branch} failed");
        }
    }

    /// D-12: the order is `--base`, `DEVFLOW_BASE_BRANCH`, `devflow.toml`, `develop`; each
    /// source wins over every lower one, set here to another existing branch. The variable
    /// is set on a child process: one child has it, the other has it empty, which reads as
    /// unset.
    #[test]
    fn start_base_outranks_the_environment_and_the_file() {
        const NAME: &str = "preflight::tests::start_base_outranks_the_environment_and_the_file";
        if !devflow_core::test_support::in_child_test(NAME) {
            for value in ["named-by-env", ""] {
                let output = run_hermetic_test_in_child(
                    NAME,
                    agent_free_git_only_path_dir().path(),
                    &[("DEVFLOW_BASE_BRANCH", std::ffi::OsStr::new(value))],
                );
                devflow_core::test_support::assert_child_ran_exactly_one_passing_test(
                    &output, NAME,
                );
            }
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo_with_bases(root);
        let toml = root.join("devflow.toml");
        std::fs::write(&toml, "base_branch = \"named-by-file\"\n").unwrap();
        let base = |flag: Option<&str>| {
            let base = resolve_start_base(root, flag).expect("every named branch exists");
            (base.value, base.source, base.source.label())
        };
        let expected = |value: &str, source, label| (value.to_string(), source, label);

        let flag = expected("named-by-flag", StartBaseSource::Flag, "--base");
        if std::env::var_os("DEVFLOW_BASE_BRANCH").is_some_and(|value| !value.is_empty()) {
            assert_eq!(base(Some("named-by-flag")), flag);
            assert_eq!(
                base(None),
                expected(
                    "named-by-env",
                    StartBaseSource::Environment,
                    "DEVFLOW_BASE_BRANCH"
                )
            );
            return;
        }
        assert_eq!(base(Some("named-by-flag")), flag);
        assert_eq!(
            base(None),
            expected(
                "named-by-file",
                StartBaseSource::File,
                "devflow.toml (base_branch)"
            )
        );
        std::fs::remove_file(&toml).unwrap();
        assert_eq!(
            base(None),
            expected("develop", StartBaseSource::Default, "built-in default")
        );
        assert_eq!(base(Some("named-by-flag")), flag);
    }

    /// 56 D-11: a missing local `develop` is refused with one way on, the remote branch when
    /// it exists and `devflow init` otherwise, and with no claim that phase work is merged
    /// back into it.
    #[test]
    fn the_missing_develop_message_makes_no_merge_claim() {
        const FROM_ORIGIN: &str = "`git branch develop refs/remotes/origin/develop`";
        const INIT: &str = "`devflow init`";
        for (at_origin, way_on, other) in [(true, FROM_ORIGIN, INIT), (false, INIT, FROM_ORIGIN)] {
            let text = missing_default_base_message("develop", at_origin);
            assert!(
                text.contains("`develop`") && text.contains(way_on) && !text.contains(other),
                "at origin {at_origin}: {text}"
            );
            assert!(
                !text.contains("merge"),
                "the refusal claims a merge: {text}"
            );
        }
    }

    /// D-12, T-56-14, T-56-15: over any text, `--base` is accepted only when it is exactly
    /// the name of a local branch other than `main`, and then it is the base as given,
    /// whatever `devflow.toml` names.
    #[test]
    fn start_base_accepts_only_the_exact_name_of_a_local_branch() {
        use proptest::prelude::*;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo_with_bases(root);
        std::fs::write(root.join("devflow.toml"), "base_branch = \"main\"\n").unwrap();
        let name = proptest::sample::select(vec!["develop", "named-by-flag", "main", "HEAD"]);
        let before = proptest::sample::select(vec!["", "", "refs/heads/", "heads/", "-", " ", "^"]);
        let after = proptest::sample::select(vec!["", "", "~0", "^{}", "@{0}", " ", "/", "\n"]);
        let spelled = (before, name, after)
            .prop_map(|(before, name, after)| format!("{before}{name}{after}"));
        let config = proptest::test_runner::Config {
            failure_persistence: None,
            ..proptest::test_runner::Config::with_cases(128)
        };
        proptest!(config, |(flag in prop_oneof![3 => spelled, 1 => any::<String>()])| {
            let accepted = resolve_start_base(root, Some(&flag)).ok();
            let expected = ["develop", "named-by-flag"].contains(&flag.as_str()).then(|| StartBase {
                value: flag.clone(),
                source: StartBaseSource::Flag,
            });
            prop_assert_eq!(accepted, expected, "--base {:?}", flag);
        });
    }

    /// 14-CR-05: a missing agent binary must fail fast with the actionable
    /// "is it installed?" message, not a post-worktree exit-127 mystery.
    #[test]
    fn ensure_agent_binary_diagnoses_missing_program() {
        // `sh` is guaranteed present on any host that can run devflow.
        assert!(ensure_agent_binary("sh").is_ok());
        assert!(ensure_agent_binary("/bin/sh").is_ok());

        let err = ensure_agent_binary("definitely-not-a-real-agent-xyz").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("not found — is it installed?"), "{msg}");
        assert!(msg.contains("devflow doctor"), "{msg}");
        assert!(ensure_agent_binary("/nonexistent/path/agent").is_err());
    }

    // -----------------------------------------------------------------
    // 17c: preflight readiness gate (D-13-D-16, Task 1)
    // -----------------------------------------------------------------

    /// A driver that declares Plan `RequiresExistingArtifact` and every other
    /// stage `HeadlessSafe`: no production driver does since #330.
    struct PlanNeedsContext;

    impl agents::AgentDriver for PlanNeedsContext {
        fn name(&self) -> &'static str {
            "test-plan-needs-context"
        }
        fn build_command(
            &self,
            _phase: PhaseId,
            _prompt: &str,
            _roots: &[PathBuf],
        ) -> (&'static str, Vec<String>) {
            ("true", Vec::new())
        }
        fn render_prompt(&self, intent: &devflow_core::prompt::StageIntent) -> String {
            devflow_core::prompt::render_claude_style(intent)
        }
        fn interactivity_mode(&self, stage: Stage) -> agents::InteractivityMode {
            if stage == Stage::Plan {
                agents::InteractivityMode::RequiresExistingArtifact
            } else {
                agents::InteractivityMode::HeadlessSafe
            }
        }
    }

    /// D-14/999.106 interactivity check: the gate is driver-driven — a driver
    /// declaring Plan `RequiresExistingArtifact` has a headless Auto-mode Plan
    /// run (the first stage) without CONTEXT.md on develop flagged. Supervise
    /// mode, a stage that is not the first one (Code), a driver declaring
    /// HeadlessSafe (Claude), and a CONTEXT.md that does exist are all
    /// unaffected.
    #[test]
    fn preflight_interactivity_check_flags_auto_plan_without_context_md() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let mut state = State::new(
            PhaseId::new(60),
            AgentKind::Codex,
            Mode::Auto,
            root.to_path_buf(),
        );
        state.stage = Stage::Plan;
        assert!(preflight_interactivity_check_with(root, &state, &PlanNeedsContext).is_err());

        state.mode = Mode::Supervise;
        assert!(preflight_interactivity_check_with(root, &state, &PlanNeedsContext).is_ok());

        state.mode = Mode::Auto;
        state.stage = Stage::Code;
        assert!(
            preflight_interactivity_check_with(root, &state, &PlanNeedsContext).is_ok(),
            "only the first stage, Plan, needs CONTEXT.md on the base"
        );

        state.stage = Stage::Plan;
        state.agent = AgentKind::Claude;
        assert!(
            preflight_interactivity_check_with(
                root,
                &state,
                agents::driver_for(state.agent).as_ref()
            )
            .is_ok(),
            "Claude declares Plan HeadlessSafe — not flagged"
        );
        state.agent = AgentKind::Codex;

        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        std::fs::create_dir_all(root.join(".planning/phases/60-widget")).unwrap();
        std::fs::write(root.join(".planning/phases/60-widget/60-CONTEXT.md"), "ctx").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "context"]);

        state.stage = Stage::Plan;
        assert!(preflight_interactivity_check_with(root, &state, &PlanNeedsContext).is_ok());
    }

    /// D-14 (#207): the runner's own CONTEXT.md check reads the recorded base branch, not a
    /// tag that shares its name. The tag has the file and the branch does not: refused. The
    /// two swapped: accepted. Control: git reads the bare name as the tag's commit.
    #[test]
    fn preflight_interactivity_check_reads_the_branch_and_not_the_tag() {
        for on_the_branch in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            init_repo(root);
            run_git(root, &["branch", "bare"]);
            let context = root.join(".planning/phases/60-widget/60-CONTEXT.md");
            std::fs::create_dir_all(context.parent().unwrap()).unwrap();
            std::fs::write(&context, "ctx").unwrap();
            run_git(root, &["add", "-A"]);
            run_git(root, &["commit", "-q", "-m", "context"]);
            run_git(root, &["branch", "carrier"]);
            let (branch, tag) = if on_the_branch {
                ("carrier", "bare")
            } else {
                ("bare", "carrier")
            };
            run_git(root, &["branch", "trunk", branch]);
            run_git(root, &["tag", "trunk", tag]);
            let id = |name: &str| {
                let out = devflow_core::test_support::git_command(root)
                    .args(["rev-parse", name])
                    .output()
                    .unwrap();
                String::from_utf8_lossy(&out.stdout).trim().to_string()
            };
            assert_eq!(id("trunk"), id(tag), "control: the bare name is the tag");
            assert_ne!(id(branch), id(tag), "premise: two commits");

            let mut state = State::new(
                PhaseId::new(60),
                AgentKind::Codex,
                Mode::Auto,
                root.to_path_buf(),
            );
            state.stage = Stage::Plan;
            state.base_branch = Some("trunk".into());
            let checked = preflight_interactivity_check_with(root, &state, &PlanNeedsContext);
            assert_eq!(
                checked.is_ok(),
                on_the_branch,
                "CONTEXT.md on the branch: {on_the_branch}: {checked:?}"
            );
        }
    }

    /// codex (external review, 2026-09-02, CR-45-01): this check re-resolved
    /// the base from AMBIENT configuration while holding the `State` that
    /// records the run's OWN base. `DEVFLOW_BASE_BRANCH` lives in the
    /// environment of whichever shell ran `devflow start`, so the documented
    /// `devflow resume` recovery — from a fresh shell, without the export —
    /// probed `develop` for a `-CONTEXT.md` that only ever existed on the
    /// configured base, and refused a perfectly valid run as unrunnable with
    /// no way forward.
    #[test]
    fn preflight_interactivity_check_probes_the_runs_persisted_base() {
        const NAME: &str =
            "preflight::tests::preflight_interactivity_check_probes_the_runs_persisted_base";
        // The defect only reproduces when the environment does NOT carry the
        // variable, which is the whole point: that is the resumed-shell case.
        // The child gets it empty, which `config::env_value` reads as unset,
        // so an exported ambient value cannot reach the check (54.5 D-13).
        enter_path_isolated_child!(
            NAME,
            agent_free_git_only_path_dir(),
            &[("DEVFLOW_BASE_BRANCH", std::ffi::OsStr::new(""))]
        );

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let git = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };

        // CONTEXT.md exists ONLY on the planning branch — the shape 999.110
        // describes, and the reason a configurable base exists at all.
        git(&["checkout", "-q", "-b", "workspace/example"]);
        std::fs::create_dir_all(root.join(".planning/phases/60-widget")).unwrap();
        std::fs::write(root.join(".planning/phases/60-widget/60-CONTEXT.md"), "ctx").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "context on the planning branch"]);
        git(&["checkout", "-q", "develop"]);

        let mut state = State::new(
            PhaseId::new(60),
            AgentKind::Codex,
            Mode::Auto,
            root.to_path_buf(),
        );
        state.stage = Stage::Plan;

        // NEGATIVE CONTROL, asserted FIRST so the positive case cannot be
        // satisfied by a check that passes unconditionally: with nothing
        // persisted the resolver falls to `develop`, which genuinely has no
        // CONTEXT.md, and the run is refused.
        assert!(
            state.base_branch.is_none(),
            "fixture precondition: no base persisted yet"
        );
        let refused = preflight_interactivity_check_with(root, &state, &PlanNeedsContext)
            .expect_err("develop has no CONTEXT.md — this must still be refused");
        assert!(
            refused.contains("develop"),
            "the refusal must name the branch it probed: {refused}"
        );

        // The run recorded its base at `start`. Nothing else changes.
        state.base_branch = Some("workspace/example".to_string());
        assert!(
            preflight_interactivity_check_with(root, &state, &PlanNeedsContext).is_ok(),
            "the run's own base carries CONTEXT.md; the check must probe THAT branch"
        );

        // A persisted base that genuinely lacks the artifact is still
        // refused — the fix must not have turned the probe into a no-op.
        state.base_branch = Some("main".to_string());
        assert!(
            preflight_interactivity_check_with(root, &state, &PlanNeedsContext).is_err(),
            "a persisted base without CONTEXT.md must still be refused"
        );
    }

    /// #330 (D-20): codex declares Plan HeadlessSafe, so a codex auto run at
    /// Plan without CONTEXT.md passes. Control: the same state against a
    /// driver that needs the artifact is flagged, so the fixture lacks it.
    #[test]
    fn codex_auto_plan_without_context_md_is_not_flagged() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let mut state = State::new(
            PhaseId::new(60),
            AgentKind::Codex,
            Mode::Auto,
            root.to_path_buf(),
        );
        state.stage = Stage::Plan;
        assert!(
            preflight_interactivity_check_with(root, &state, &PlanNeedsContext).is_err(),
            "control: the fixture has no CONTEXT.md on the base"
        );
        assert_eq!(
            preflight_interactivity_check_with(
                root,
                &state,
                agents::driver_for(state.agent).as_ref()
            ),
            Ok(())
        );
    }

    /// A failing preflight check routes through the never-silent gate and,
    /// on Abort, never reaches the agent's spawn — no `stage_launched`
    /// event is ever recorded. The Abort response is pre-seeded so
    /// `run_gate`'s poll resolves immediately.
    #[test]
    fn run_preflight_failing_check_gates_and_never_spawns_the_agent() {
        const NAME: &str =
            "preflight::tests::run_preflight_failing_check_gates_and_never_spawns_the_agent";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        assert!(
            std::env::var_os(devflow_core::test_support::CHILD_TEST_ENV).is_some(),
            "abort-fixture test must run in a child with an agent-free PATH (999.80)"
        );
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(61);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Plan;
        workflow::save_state(&state).unwrap();

        preanswer_gate(
            root,
            phase,
            Stage::Plan,
            &serde_json::from_str(
                r#"{"approved":false,"abort":true,"note":"abort: test cleanup","responded_by":"test"}"#,
            )
            .unwrap(),
        );

        let adapter = agents::driver_for(AgentKind::Codex);
        let outcome = run_preflight(root, &mut state, adapter.as_ref()).unwrap();

        assert_eq!(
            outcome,
            PreflightOutcome::Stop,
            "an aborted preflight must tell its caller not to continue launch_stage"
        );
        assert!(
            workflow::load_state(root, phase).is_err(),
            "abort() must clear state — the agent's spawn was never reached"
        );
        let last = devflow_core::events::last_event_for_phase(root, phase)
            .expect("gate_fired/gate_resolved must have been recorded");
        assert_ne!(last["event"], "stage_launched");
    }

    /// 54.3 R3-C4: a preflight gate answered with abort, through the real gate wait,
    /// writes one `abort_started` and one `workflow_aborted`: the gate records the abort
    /// before its claim, and the arm that consumes it does not record it again.
    #[test]
    fn a_preflight_gate_abort_writes_one_abort_started() {
        const NAME: &str = "preflight::tests::a_preflight_gate_abort_writes_one_abort_started";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5451);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Validate;
        state.launch_id = Some("00000000000000fa".to_string());
        workflow::save_state(&state).unwrap();
        preanswer_gate(
            root,
            phase,
            Stage::Validate,
            &serde_json::from_str(
                r#"{"approved":false,"abort":true,"note":"abort: test cleanup","responded_by":"test"}"#,
            )
            .unwrap(),
        );

        let outcome = run_preflight(root, &mut state, &AlwaysFailAdapter).unwrap();

        assert_eq!(outcome, PreflightOutcome::Stop);
        let count = |name: &str| {
            std::fs::read_to_string(devflow_core::events::events_path(root))
                .unwrap()
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .filter(|event| event["event"] == name)
                .count()
        };
        assert_eq!(count("abort_started"), 1, "one abort, one abort_started");
        assert_eq!(count("workflow_aborted"), 1);
    }

    /// The adapter-specific hook (D-14 adapter) is actually consulted by
    /// `run_preflight` — a TEST-ONLY adapter that always rejects still routes
    /// through the same gate+abort path as a generic-check failure.
    #[test]
    fn run_preflight_adapter_hook_override_fires() {
        const NAME: &str = "preflight::tests::run_preflight_adapter_hook_override_fires";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        assert!(
            std::env::var_os(devflow_core::test_support::CHILD_TEST_ENV).is_some(),
            "abort-fixture test must run in a child with an agent-free PATH (999.80)"
        );
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        let phase = PhaseId::new(62);
        // Validate is unaffected by the interactivity/unattended generic checks, so
        // only the adapter hook can be the source of this failure.
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Validate;
        workflow::save_state(&state).unwrap();

        preanswer_gate(
            root,
            phase,
            Stage::Validate,
            &serde_json::from_str(
                r#"{"approved":false,"abort":true,"note":"abort: test cleanup","responded_by":"test"}"#,
            )
            .unwrap(),
        );

        let outcome = run_preflight(root, &mut state, &AlwaysFailAdapter).unwrap();

        assert_eq!(
            outcome,
            PreflightOutcome::Stop,
            "an aborted preflight must tell its caller not to continue launch_stage"
        );
        assert!(workflow::load_state(root, phase).is_err());
        // D-10: the abort's notification is the last event, after `workflow_aborted`.
        let last = devflow_core::events::last_event_for_phase(root, phase).unwrap();
        assert_eq!(last["stop"], "aborted", "{last}");
        assert!(
            devflow_core::events::last_event_of_kind_for_phase(root, phase, "workflow_aborted")
                .is_some()
        );
    }

    // -----------------------------------------------------------------
    // 17-08 gap closure (CR-01): run_preflight's Advance/LoopBack arms must
    // not spawn the agent twice.
    // -----------------------------------------------------------------

    /// CR-01 regression (Advance arm, 17-08 gap closure): a preflight
    /// failure resolved by `GateAction::Advance` must launch the agent
    /// exactly once. `run_preflight` launches nothing itself and returns
    /// [`PreflightOutcome::Approved`]; `launch_stage` turns that outcome into
    /// one launch through [`launch_after_preflight`], which this test calls the
    /// same way, so the approved stage is resolved exactly once and nothing is
    /// spawned outside the runner (D-02).
    #[test]
    fn run_preflight_advance_gate_launches_agent_exactly_once() {
        const NAME: &str =
            "preflight::tests::run_preflight_advance_gate_launches_agent_exactly_once";
        enter_path_isolated_child!(NAME, agent_free_dir_with_agent_stub("codex"));

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(63);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Auto, root.to_path_buf());
        // Validate is unaffected by the interactivity/unattended generic checks
        // (D-14) — only the injected adapter's `preflight` fails; the real
        // Codex adapter's default (Ok) preflight passes every other check.
        state.stage = Stage::Validate;
        // Codex, a capture-shape agent: the subject is the launch COUNT
        // through the Advance arm (CR-01's double-launch defect), not which
        // launch path is taken, and a Claude launch at Validate would take the
        // stream path, where `canary_gate` invokes the real
        // `ClaudeCanaryLauncher`.
        workflow::save_state(&state).unwrap();

        preanswer_gate(
            root,
            phase,
            Stage::Validate,
            &serde_json::from_str(r#"{"approved":true,"responded_by":"test"}"#).unwrap(),
        );

        let adapter = FailOnceAdapter::new();
        let outcome = run_preflight(root, &mut state, &adapter).unwrap();
        assert_eq!(
            outcome,
            PreflightOutcome::Approved,
            "an Advance-resolved preflight failure must report the approval, and \
             launch nothing itself"
        );
        let launches: Vec<_> = launch_after_preflight(&mut state, outcome, None, None)
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(
            launches.len(),
            1,
            "a preflight failure resolved by Advance must launch the agent \
             exactly once, not {}",
            launches.len()
        );
        assert_eq!(
            launches[0].state.stage,
            Stage::Validate,
            "the approved launch is the gated stage's"
        );
        assert_eq!(
            stage_launched_count(root, phase),
            0,
            "the preflight spawned a stage of its own"
        );
    }

    // -----------------------------------------------------------------
    // 18f (D-18f): approving a preflight gate must not re-run the just-
    // adjudicated check, the retry ceiling must be checked before a gate,
    // and the bound's reset must persist.
    //
    // These three tests deliberately fail via the generic checks (Codex +
    // Auto + Plan in a repo with no GSD config, refused by
    // `preflight_unattended_launch_check`'s config condition), NOT via
    // `AlwaysFailAdapter`'s adapter hook. `AlwaysFailAdapter` is still
    // passed as the `adapter` argument (defense in depth — it would also
    // fail were it ever reached), but it structurally CANNOT be what
    // reproduces the wedge across a relaunch: `launch_stage`'s internal
    // recursion always re-resolves the REAL production adapter via
    // `agents::driver_for(state.agent)`, discarding whatever adapter
    // reference was passed into the OUTER `run_preflight` call (confirmed
    // by `run_preflight_advance_gate_launches_agent_exactly_once`'s own
    // comment above: "the real Claude adapter's default (Ok) preflight
    // passes every other check"). The generic checks, by contrast, are a
    // pure function of `state` alone and so fail IDENTICALLY on every
    // invocation — exactly the property CONTEXT.md attributes to
    // `preflight_interactivity_check` in its description of the wedge.
    // -----------------------------------------------------------------

    /// D-18f: `GateAction::Advance` must skip the just-adjudicated check
    /// entirely — with the pre-18f code (full `launch_stage` recursion),
    /// the SAME deterministic generic-check failure would
    /// fire again on the retry, write a SECOND gate nobody answers (only
    /// one response is ever seeded here), and `run_preflight` would return
    /// `Err` (a bounded gate-timeout error) instead of `Ok(Approved)` — that
    /// bounded `Err` is the RED signal this test would observe pre-fix,
    /// confirmed manually before restoring the fix. The child runs with
    /// `DEVFLOW_GATE_TIMEOUT_SECS=2` so a regression here fails fast instead
    /// of hanging the suite for 7 days.
    #[test]
    fn run_preflight_advance_skips_recheck_on_idempotently_failing_check() {
        const NAME: &str =
            "preflight::tests::run_preflight_advance_skips_recheck_on_idempotently_failing_check";
        enter_path_isolated_child!(
            NAME,
            agent_free_dir_with_agent_stub("codex"),
            &[("DEVFLOW_GATE_TIMEOUT_SECS", std::ffi::OsStr::new("2"))]
        );

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(620);
        // Codex + Auto + Plan with no GSD config deterministically fails
        // `preflight_unattended_launch_check`
        // — see the section doc comment above for why this (not the adapter
        // hook) is what actually reproduces the wedge across a relaunch.
        let mut state = State::new(phase, AgentKind::Codex, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Plan;
        workflow::save_state(&state).unwrap();

        preanswer_gate(
            root,
            phase,
            Stage::Plan,
            &serde_json::from_str(r#"{"approved":true,"responded_by":"test"}"#).unwrap(),
        );

        let result = run_preflight(root, &mut state, &AlwaysFailAdapter);
        // The approval resolves its launch with no re-check, as `launch_stage` does.
        let launch = match &result {
            Ok(outcome) => launch_after_preflight(&mut state, *outcome, None, None),
            Err(_) => Ok(None),
        };

        assert!(
            matches!(result, Ok(PreflightOutcome::Approved)),
            "Advance on a preflight gate must skip the just-adjudicated \
             check and return Approved, not {result:?}"
        );
        assert!(
            !Gates::gate_path(root, phase, Stage::Plan).exists(),
            "no second gate should ever be written once Advance skips the recheck"
        );
        assert_eq!(
            state.preflight_retries, 0,
            "a human Advance must reset the retry counter"
        );
        let launch = launch.expect("the approved launch resolves");
        assert_eq!(
            launch.map(|launch| launch.state.stage),
            Some(Stage::Plan),
            "the approval must resolve the gated Plan launch, with no second gate"
        );
    }

    /// D-18f backstop, after D-39 (52-29): a reject on a preflight gate is
    /// refused, so a failed check is checked again only by a later
    /// `run_preflight` call, and the ceiling is checked before any gate opens.
    /// With `preflight_retries` at `MAX_PREFLIGHT_RETRIES`, no answer and an
    /// always-failing adapter, the call returns `Ok(Stop)`, writes no gate,
    /// and the event log holds `preflight_retry_ceiling_reached` followed by
    /// `workflow_aborted`, each asserted on its own.
    #[test]
    fn run_preflight_at_the_retry_ceiling_aborts_before_opening_a_gate() {
        const NAME: &str =
            "preflight::tests::run_preflight_at_the_retry_ceiling_aborts_before_opening_a_gate";
        enter_path_isolated_child!(NAME, agent_free_dir_with_agent_stub("codex"));

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        let phase = PhaseId::new(621);
        let mut state = State::new(phase, AgentKind::Codex, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Plan;
        state.preflight_retries = mode::MAX_PREFLIGHT_RETRIES;
        workflow::save_state(&state).unwrap();

        let result = run_preflight(root, &mut state, &AlwaysFailAdapter);

        assert!(
            matches!(result, Ok(PreflightOutcome::Stop)),
            "the ceiling must abort cleanly, not error out, got {result:?}"
        );
        assert!(
            !Gates::gate_path(root, phase, Stage::Plan).exists(),
            "the ceiling is checked before any gate opens"
        );
        let events: Vec<String> = std::fs::read_to_string(devflow_core::events::events_path(root))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|event| phase.matches_json(event.get("phase")))
            .filter_map(|event| event["event"].as_str().map(str::to_string))
            .collect();
        let ceiling = events
            .iter()
            .position(|event| event == "preflight_retry_ceiling_reached")
            .unwrap_or_else(|| panic!("the ceiling event is recorded: {events:?}"));
        let aborted = events
            .iter()
            .position(|event| event == "workflow_aborted")
            .unwrap_or_else(|| panic!("the abort is recorded: {events:?}"));
        assert!(ceiling < aborted, "the ceiling, then the abort: {events:?}");
        assert!(
            !events.iter().any(|event| event == "gate_fired"),
            "no gate fired: {events:?}"
        );
    }

    /// D-18f (assumption_delta, Open Question 2): the reset on a passing
    /// preflight must be PERSISTED, not merely in-memory — the wedge this
    /// counter bounds spans separate `devflow` invocations (a monitor
    /// restart reloads state from disk), so an in-memory-only reset would
    /// not survive one.
    #[test]
    fn preflight_retries_reset_on_pass() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        let phase = PhaseId::new(622);
        // Validate + Claude bypasses the generic checks and the real Claude
        // adapter's default preflight passes — the same "unaffected" shape
        // used by `run_preflight_adapter_hook_override_fires` above.
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Validate;
        state.preflight_retries = 2;
        workflow::save_state(&state).unwrap();

        let adapter = agents::driver_for(AgentKind::Claude);
        let result = run_preflight(root, &mut state, adapter.as_ref());

        assert!(
            matches!(result, Ok(PreflightOutcome::Proceed)),
            "a passing preflight must return Proceed, got {result:?}"
        );
        assert_eq!(
            state.preflight_retries, 0,
            "the in-memory counter must reset immediately on a pass"
        );

        let reloaded = workflow::load_state(root, phase).unwrap();
        assert_eq!(
            reloaded.preflight_retries, 0,
            "the reset must be persisted to disk, not just held in memory"
        );
    }

    // -----------------------------------------------------------------
    // 23f (gap closure, 23-12, Task 2): phase-reachability discrimination —
    // the guard must refuse for the right reason, and fail open where it
    // cannot see.
    // -----------------------------------------------------------------

    /// Builds a git repo with a `develop` branch whose `.planning/ROADMAP.md`
    /// content is controlled per-test, optionally committing a
    /// `.planning/phases/{phase:02}-{slug}/.gitkeep` alongside it.
    fn reachability_fixture(
        roadmap: &str,
        phase_dir: Option<(PhaseId, &str)>,
    ) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        run(&["init", "-q"]);
        run(&["config", "user.email", "t@e.st"]);
        run(&["config", "user.name", "t"]);
        run(&["config", "commit.gpgsign", "false"]);
        run(&["config", "core.hooksPath", "/dev/null"]);
        run(&["checkout", "-q", "-b", "develop"]);

        std::fs::create_dir_all(root.join(".planning")).unwrap();
        std::fs::write(root.join(".planning/ROADMAP.md"), roadmap).unwrap();
        if let Some((phase, slug)) = phase_dir {
            let d = root.join(format!(
                ".planning/phases/{padded}-{slug}",
                padded = phase.padded()
            ));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(".gitkeep"), "").unwrap();
        }
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", "fixture"]);
        dir
    }

    /// The fixtures' base branch as `start` hands it to git.
    fn develop() -> Revision {
        Revision::local_branch("develop")
    }

    #[test]
    fn reachability_is_reachable_when_roadmap_entry_and_phase_dir_are_both_on_base() {
        let dir = reachability_fixture(
            "### Phase 24: Something\n",
            Some((PhaseId::new(24), "something")),
        );
        let root = dir.path();
        assert_eq!(
            phase_reachability_on_base(root, PhaseId::new(24), &develop()),
            PhaseReachability::Reachable
        );
        assert!(
            ensure_phase_reachable_on_base(root, PhaseId::new(24), "develop", &develop()).is_ok()
        );
    }

    #[test]
    fn reachability_is_unreachable_when_the_phase_dir_is_absent_from_base() {
        let dir = reachability_fixture("### Phase 24: Something\n", None);
        let root = dir.path();
        assert_eq!(
            phase_reachability_on_base(root, PhaseId::new(24), &develop()),
            PhaseReachability::Unreachable {
                roadmap_entry_found: true,
                phase_dir_found: false,
            }
        );
    }

    /// 999.63 — the named regression. The phase directory is Define's own
    /// output (`/gsd-discuss-phase N` creates it), so requiring it to run
    /// Define was a bootstrap inversion: no newly-promoted phase could ever
    /// be driven through GSD discussion mode by DevFlow.
    ///
    /// The probe still *reports* the absent directory (asserted by
    /// `reachability_is_unreachable_when_the_phase_dir_is_absent_from_base`
    /// directly above, and relied on by 27-05's hostile-`GIT_DIR` test) —
    /// this pins that the *enforcement* no longer refuses on it.
    #[test]
    fn enforcement_does_not_refuse_when_only_the_phase_dir_is_absent() {
        let dir = reachability_fixture("### Phase 24: Something\n", None);
        let root = dir.path();

        // Precondition: this is genuinely the dir-only-missing shape, not a
        // fixture that accidentally satisfies the guard some other way.
        assert_eq!(
            phase_reachability_on_base(root, PhaseId::new(24), &develop()),
            PhaseReachability::Unreachable {
                roadmap_entry_found: true,
                phase_dir_found: false,
            }
        );

        assert!(
            ensure_phase_reachable_on_base(root, PhaseId::new(24), "develop", &develop()).is_ok(),
            "a present ROADMAP heading with no phase directory is the legitimate \
             bootstrap state — `/gsd-discuss-phase` has not run yet, and running it \
             is what creates that directory. The guard must not refuse it (999.63)."
        );
    }

    /// The control for the test above: the heading half must still refuse, or
    /// 23-12's actual failure class (a phase promoted only on another branch,
    /// invisible to its own run) would regress open.
    #[test]
    fn enforcement_still_refuses_when_the_roadmap_heading_is_absent() {
        let dir = reachability_fixture(
            "### Phase 1: Something else\n",
            Some((PhaseId::new(24), "something")),
        );
        let root = dir.path();
        let err = ensure_phase_reachable_on_base(root, PhaseId::new(24), "develop", &develop())
            .expect_err("a missing ROADMAP heading must still refuse (23-12's failure class)");
        assert!(
            err.to_string().contains("### Phase 24:"),
            "the refusal must still name the missing heading, got:\n{err}"
        );
    }

    #[test]
    fn reachability_is_unreachable_when_the_roadmap_entry_is_absent_from_base() {
        let dir = reachability_fixture(
            "### Phase 1: Something else\n",
            Some((PhaseId::new(24), "something")),
        );
        let root = dir.path();
        assert_eq!(
            phase_reachability_on_base(root, PhaseId::new(24), &develop()),
            PhaseReachability::Unreachable {
                roadmap_entry_found: false,
                phase_dir_found: true,
            }
        );
    }

    /// D-fail-open: a probe which cannot see must never refuse.
    #[test]
    fn reachability_is_undeterminable_outside_a_git_repo() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(
            phase_reachability_on_base(root, PhaseId::new(24), &develop()),
            PhaseReachability::Undeterminable
        );
        assert!(
            ensure_phase_reachable_on_base(root, PhaseId::new(24), "develop", &develop()).is_ok(),
            "a probe that cannot see must never refuse (fail-open contract)"
        );
    }

    /// This is precisely the shape of every existing `phase7_cli.rs` fixture
    /// (a real `develop` branch with a committed file but no
    /// `.planning/ROADMAP.md`) — why the guard is not a breaking change.
    #[test]
    fn reachability_is_undeterminable_when_base_has_no_roadmap_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = |args: &[&str]| {
            assert!(
                devflow_core::test_support::git_command(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "git {args:?} failed"
            );
        };
        run(&["init", "-q"]);
        run(&["config", "user.email", "t@e.st"]);
        run(&["config", "user.name", "t"]);
        run(&["config", "commit.gpgsign", "false"]);
        run(&["config", "core.hooksPath", "/dev/null"]);
        run(&["checkout", "-q", "-b", "develop"]);
        std::fs::write(root.join("README.md"), "no roadmap here\n").unwrap();
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", "no roadmap"]);

        assert_eq!(
            phase_reachability_on_base(root, PhaseId::new(24), &develop()),
            PhaseReachability::Undeterminable
        );
        assert!(
            ensure_phase_reachable_on_base(root, PhaseId::new(24), "develop", &develop()).is_ok()
        );
    }

    /// Pins the trailing colon's job: it stops a probe for phase 24 from
    /// matching a heading for a different phase number that merely starts
    /// with the same digits.
    #[test]
    fn phase_heading_probe_does_not_confuse_a_phase_number_prefix() {
        let dir = reachability_fixture(
            "### Phase 240: Later\n",
            Some((PhaseId::new(24), "something")),
        );
        let root = dir.path();
        assert_eq!(
            phase_reachability_on_base(root, PhaseId::new(24), &develop()),
            PhaseReachability::Unreachable {
                roadmap_entry_found: false,
                phase_dir_found: true,
            }
        );
    }

    /// D-28 (#478, #556): GSD pads the phase number in some roadmaps and not in others, so
    /// a phase is found under either form. The phase directory is committed in every
    /// fixture, so only the heading decides.
    #[test]
    fn reachability_finds_both_heading_forms() {
        for (phase, heading) in [
            (PhaseId::new(7), "### Phase 7:"),
            (PhaseId::new(7), "### Phase 07:"),
            (PhaseId::with_minor(7, 1), "### Phase 7.1:"),
            (PhaseId::with_minor(7, 1), "### Phase 07.1:"),
        ] {
            let dir = reachability_fixture(
                &format!("# Roadmap\n\n{heading} Something\n"),
                Some((phase, "something")),
            );
            assert_eq!(
                phase_reachability_on_base(dir.path(), phase, &develop()),
                PhaseReachability::Reachable,
                "phase {phase} was not found under `{heading}`"
            );
        }
    }

    /// D-28 (T-56-07): the padded form is matched up to its colon too, so a neighbouring
    /// phase's heading never stands in for the phase asked for.
    #[test]
    fn reachability_rejects_near_miss_headings() {
        for (phase, heading) in [
            (PhaseId::new(7), "### Phase 07.1:"),
            (PhaseId::new(7), "### Phase 70:"),
            (PhaseId::with_minor(7, 1), "### Phase 07.10:"),
        ] {
            let dir = reachability_fixture(
                &format!("# Roadmap\n\n{heading} Something\n"),
                Some((phase, "something")),
            );
            assert_eq!(
                phase_reachability_on_base(dir.path(), phase, &develop()),
                PhaseReachability::Unreachable {
                    roadmap_entry_found: false,
                    phase_dir_found: true,
                },
                "phase {phase} against `{heading}`"
            );
        }
    }

    /// D-28 as a rule: a heading in either form names exactly the phase it was written for.
    #[test]
    fn a_heading_in_either_form_names_only_its_own_phase() {
        use proptest::prelude::*;
        // Small numbers, so the two phases are often equal or share leading digits.
        let id = || (0u32..=120, proptest::option::of(0u32..=12));
        let phase_id = |(major, minor): (u32, Option<u32>)| match minor {
            Some(minor) => PhaseId::with_minor(major, minor),
            None => PhaseId::new(major),
        };
        let config = proptest::test_runner::Config {
            failure_persistence: None,
            ..proptest::test_runner::Config::default()
        };
        proptest!(config, |(
            written in id(),
            other in id(),
            padded in any::<bool>(),
            title in "[ -~]{0,20}",
        )| {
            let (major, minor) = written;
            let major = if padded { format!("{major:02}") } else { major.to_string() };
            let minor = minor.map(|minor| format!(".{minor}")).unwrap_or_default();
            let roadmap = format!("# Roadmap\n\n### Phase {major}{minor}:{title}\n");
            prop_assert!(
                roadmap_names_phase(&roadmap, phase_id(written)),
                "{written:?} was not found in {roadmap:?}"
            );
            prop_assert_eq!(
                roadmap_names_phase(&roadmap, phase_id(other)),
                other == written,
                "{:?} against {:?}", other, roadmap
            );
        });
    }

    /// D-28: the refusal names both forms start looks for, and one when they are equal.
    #[test]
    fn unreachable_message_names_both_heading_forms() {
        for (phase, line) in [
            (
                PhaseId::new(7),
                "  missing: the `### Phase 7:` or `### Phase 07:` heading in `ROADMAP.md` on \
                 `develop`\n",
            ),
            (
                PhaseId::with_minor(7, 1),
                "  missing: the `### Phase 7.1:` or `### Phase 07.1:` heading in `ROADMAP.md` \
                 on `develop`\n",
            ),
            (
                PhaseId::new(12),
                "  missing: the `### Phase 12:` heading in `ROADMAP.md` on `develop`\n",
            ),
        ] {
            let message = unreachable_message(phase, "develop", false, true);
            assert!(message.contains(line), "phase {phase}: {message}");
        }
    }

    #[test]
    fn unreachable_message_names_the_base_branch_and_each_missing_half() {
        let roadmap_missing = unreachable_message(PhaseId::new(24), "develop", false, true);
        assert!(roadmap_missing.contains("is not reachable from"));
        assert!(roadmap_missing.contains("develop"));
        assert!(roadmap_missing.contains("### Phase 24:"));
        assert!(!roadmap_missing.contains(".planning/phases/24-"));

        let dir_missing = unreachable_message(PhaseId::new(24), "develop", true, false);
        assert!(dir_missing.contains("is not reachable from"));
        assert!(dir_missing.contains("develop"));
        assert!(!dir_missing.contains("### Phase 24:"));
        assert!(dir_missing.contains(".planning/phases/24-"));

        let both_missing = unreachable_message(PhaseId::new(24), "develop", false, false);
        assert!(both_missing.contains("is not reachable from"));
        assert!(both_missing.contains("develop"));
        assert!(both_missing.contains("### Phase 24:"));
        assert!(both_missing.contains(".planning/phases/24-"));
    }

    /// 999.10: the message must contain no absolute filesystem path or
    /// username — every path it names is repository-relative.
    #[test]
    fn unreachable_message_contains_no_absolute_path() {
        let dir = tempfile::tempdir().unwrap();
        let fixture_root = dir.path().to_string_lossy().into_owned();
        let msg = unreachable_message(PhaseId::new(24), "develop", false, false);
        assert!(!msg.contains(&fixture_root));
        assert!(!msg.contains("/home/"));
        assert!(!msg.contains("/Users/"));
    }

    // -----------------------------------------------------------------
    // 27-05 (D-01, T-27-01): phase_reachability_on_base under a hostile
    // GIT_DIR.
    // -----------------------------------------------------------------

    /// D-01/T-27-01: `phase_reachability_on_base` must resolve `project_root`
    /// even when a `GIT_DIR` inherited from the caller's environment points
    /// at an unrelated repository. The dangerous direction is a foreign
    /// repository VOUCHING for a phase that does not exist locally, letting
    /// `devflow start` fork a run with nothing to work on — a preflight that
    /// answers from a foreign repository reports success, which is worse
    /// than no preflight at all.
    ///
    /// Two proofs, mirroring `origin_main_ancestor_status_holds_under_a_
    /// hostile_git_dir` (`devflow-core/src/git.rs`, 27-01) rather than
    /// literally chaining `.env("GIT_DIR", foreign)` onto this function's
    /// OWN call (impossible from outside its module boundary — the `Command`
    /// it builds internally is not exposed to callers). Per 27-01's own
    /// empirically-verified finding, that technique would also prove nothing
    /// useful here even if it were possible: a hostile `GIT_DIR` chained
    /// AFTER a scrub genuinely redirects ref/tree resolution for commands
    /// like `ls-tree`/`rev-parse --verify` (verified directly against this
    /// machine's git — `GIT_DIR=<foreign> git ls-tree -r --name-only develop
    /// -- .planning/phases/` run with `cwd` pinned to an unrelated repo
    /// returns the FOREIGN repo's tree), unlike `--show-toplevel`, which
    /// falls back to cwd when `GIT_WORK_TREE` is unset.
    ///
    /// (a) A direct, unscrubbed reproduction of this function's own
    /// pre-migration `ls-tree` step — `std::process::Command::new("git")`
    /// (not `git_command`), cwd pinned to `real_root`, with a hostile
    /// `GIT_DIR` chained on top pointing at `foreign_root` — is shown to
    /// report `foreign_root`'s phase directory instead of `real_root`'s
    /// absence of one. This is the concrete shape of "a foreign repository
    /// vouching for a phase that does not exist locally," proven without
    /// ever touching this test process's own environment (child-scoped
    /// injection, same technique as 27-01's `hermetic_command_resolves_
    /// caller_root_even_under_a_hostile_git_dir`).
    ///
    /// (b) `phase_reachability_on_base(real_root, ...)`, called normally
    /// with nothing re-adding `GIT_DIR` afterward, is asserted to report
    /// `real_root`'s own correct answer. Run in a plain environment this
    /// passes regardless of migration status — there is no ambient hostile
    /// `GIT_DIR` for an unmigrated call to inherit. The RED-before/
    /// GREEN-after proof this plan's own `<verify>` block relies on comes
    /// from running this exact test under `GIT_DIR="$HOSTILE/.git" cargo
    /// test ... -- preflight::tests::
    /// phase_reachability_resolves_caller_root_under_a_hostile_git_dir`:
    /// before migration, the ambient hostile `GIT_DIR` set by that wrapping
    /// shell is inherited by every unscrubbed `Command::new("git")` this
    /// function spawns, so step 1 (`rev-parse --verify --quiet develop`
    /// against the shell's empty, commit-less hostile repo) fails and the
    /// function falls open to `Undeterminable` instead of the correct
    /// `Unreachable`; after migration, `git_command`'s `env_remove` strips
    /// that ambient `GIT_DIR` from every child it spawns, and the assertion
    /// below passes.
    #[test]
    fn phase_reachability_resolves_caller_root_under_a_hostile_git_dir() {
        let real_dir = reachability_fixture("### Phase 500: Something\n", None);
        let real_root = real_dir.path();

        let foreign_dir = reachability_fixture(
            "### Phase 500: Something\n",
            Some((PhaseId::new(500), "something")),
        );
        let foreign_root = foreign_dir.path();

        // (a) the vulnerability class, reproduced directly: an unscrubbed
        // Command, cwd pinned to real_root, with GIT_DIR chained onto the
        // foreign repository — the exact "vouching" danger T-27-01 closes.
        // The program name is passed via a variable, not the literal
        // `Command::new("git")` spelling, so this deliberately-unscrubbed
        // TEST reproduction is never counted by this plan's own
        // comment-filtered acceptance grep for unmigrated PRODUCTION call
        // sites (`rg -o 'Command::new\("git"\)'`).
        let git_program = "git";
        let vulnerable = std::process::Command::new(git_program)
            .args([
                "ls-tree",
                "-r",
                "--name-only",
                "develop",
                "--",
                ".planning/phases/",
            ])
            .current_dir(real_root)
            .env("GIT_DIR", foreign_root.join(".git"))
            .output()
            .expect("spawn git");
        assert!(
            vulnerable.status.success(),
            "the reproduction itself must spawn successfully: {}",
            String::from_utf8_lossy(&vulnerable.stderr)
        );
        assert!(
            String::from_utf8_lossy(&vulnerable.stdout).contains(".planning/phases/500-something/"),
            "an unscrubbed Command must be redirected onto the foreign repository's phase \
             directory by an inherited GIT_DIR — this is the vulnerability class T-27-01 closes"
        );

        // (b) the real, migrated function: called normally, resolves
        // real_root's own (correct) absence of the phase directory. See the
        // doc comment above for how this becomes RED-before/GREEN-after when
        // run under this plan's hostile-GIT_DIR-wrapped `<verify>` command.
        assert_eq!(
            phase_reachability_on_base(real_root, PhaseId::new(500), &develop()),
            PhaseReachability::Unreachable {
                roadmap_entry_found: true,
                phase_dir_found: false,
            }
        );
    }

    // -----------------------------------------------------------------
    // 25e (999.51/D-18a): base-ref currency probe.
    // -----------------------------------------------------------------

    /// Runs `args` in `root` via the hermetic `test_support::git_command`
    /// (never a bare git command) and asserts success.
    fn run_git(root: &Path, args: &[&str]) {
        assert!(
            devflow_core::test_support::git_command(root)
                .args(args)
                .output()
                .unwrap()
                .status
                .success(),
            "git {args:?} failed in {root:?}"
        );
    }

    /// Builds a real "remote" repository (checked out on `develop`, one
    /// commit) and a real local clone of it, so `origin/develop` genuinely
    /// exists in the local clone via git's own clone machinery and can be
    /// moved independently of the local branch by committing directly in
    /// the remote's own working tree. Returns `(remote_dir, local_dir)` —
    /// both `TempDir`s must be kept alive by the caller.
    fn currency_fixture() -> (tempfile::TempDir, tempfile::TempDir) {
        let remote_dir = tempfile::tempdir().unwrap();
        let remote_root = remote_dir.path();
        run_git(remote_root, &["init", "-q"]);
        run_git(remote_root, &["config", "user.email", "t@e.st"]);
        run_git(remote_root, &["config", "user.name", "t"]);
        run_git(remote_root, &["config", "commit.gpgsign", "false"]);
        run_git(remote_root, &["config", "core.hooksPath", "/dev/null"]);
        run_git(remote_root, &["checkout", "-q", "-b", "develop"]);
        std::fs::write(remote_root.join("f.txt"), "1").unwrap();
        run_git(remote_root, &["add", "-A"]);
        run_git(remote_root, &["commit", "-q", "-m", "c1"]);

        let local_dir = tempfile::tempdir().unwrap();
        let local_root = local_dir.path();
        run_git(
            local_root,
            &["clone", "-q", remote_root.to_str().unwrap(), "."],
        );
        run_git(local_root, &["config", "user.email", "t@e.st"]);
        run_git(local_root, &["config", "user.name", "t"]);
        run_git(local_root, &["config", "commit.gpgsign", "false"]);
        run_git(local_root, &["config", "core.hooksPath", "/dev/null"]);

        (remote_dir, local_dir)
    }

    /// Advances the remote fixture's `develop` branch by one commit, in its
    /// own working tree — independent of whatever the local clone has done.
    fn advance_remote(remote_root: &Path, filename: &str) {
        std::fs::write(remote_root.join(filename), "2").unwrap();
        run_git(remote_root, &["add", "-A"]);
        run_git(remote_root, &["commit", "-q", "-m", "c2"]);
    }

    #[test]
    fn currency_is_current_when_local_equals_remote() {
        let (_remote, local) = currency_fixture();
        let root = local.path();
        assert_eq!(base_ref_currency(root, "develop"), BaseRefCurrency::Current);
        assert!(ensure_base_ref_current(root, "develop").is_ok());
    }

    /// The commit `rev` names in the repository at `root`.
    fn commit_of(root: &Path, rev: &str) -> String {
        let out = devflow_core::test_support::git_command(root)
            .args(["rev-parse", "--verify", rev])
            .output()
            .unwrap();
        assert!(out.status.success(), "rev-parse {rev} failed");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// D-14, T-56-22: the remote has a tag with the base's name, and its branch moved. The
    /// check fetches the branch, so the base reads as behind. Control: in a second clone,
    /// `git fetch origin develop` succeeds and leaves the remote-tracking ref where it was.
    #[test]
    fn currency_sees_a_moved_remote_branch_behind_a_remote_tag() {
        let (remote, local) = currency_fixture();
        let second = tempfile::tempdir().unwrap();
        run_git(
            second.path(),
            &["clone", "-q", remote.path().to_str().unwrap(), "."],
        );
        run_git(
            remote.path(),
            &["update-ref", "refs/tags/develop", "refs/heads/develop"],
        );
        advance_remote(remote.path(), "f2.txt");
        advance_remote(remote.path(), "f3.txt");

        const TRACKING: &str = "refs/remotes/origin/develop";
        let before = commit_of(second.path(), TRACKING);
        run_git(second.path(), &["fetch", "-q", "origin", "develop"]);
        assert_eq!(
            commit_of(second.path(), TRACKING),
            before,
            "control: fetching the bare name moved the remote-tracking ref"
        );
        assert_ne!(
            commit_of(remote.path(), "refs/heads/develop"),
            before,
            "premise: the remote branch moved"
        );

        assert_eq!(
            base_ref_currency(local.path(), "develop"),
            BaseRefCurrency::Behind { count: 2 }
        );
    }

    /// D-14: a local tag with the base's name on an old commit does not make a current base
    /// read as behind. Control: git reads the bare name as the tag's commit.
    #[test]
    fn currency_ignores_a_local_tag_named_like_the_base() {
        let (remote, local) = currency_fixture();
        let root = local.path();
        let old = commit_of(root, "refs/heads/develop");
        advance_remote(remote.path(), "f2.txt");
        run_git(root, &["pull", "-q", "--ff-only"]);
        run_git(root, &["update-ref", "refs/tags/develop", &old]);
        assert_eq!(
            commit_of(root, "develop"),
            old,
            "control: git reads the bare name as the tag"
        );
        assert_ne!(
            commit_of(root, "refs/heads/develop"),
            old,
            "premise: the branch is ahead of the tag"
        );

        assert_eq!(base_ref_currency(root, "develop"), BaseRefCurrency::Current);
    }

    /// The rule behind the two tests above, over its whole domain: for each of the four
    /// answers, a colliding ref on any of the commits involved leaves the answer as it is
    /// without one. The collisions are a tag at the remote, and in the clone a tag or a ref
    /// directly under `refs/`, named like the base or like `origin/<base>`.
    #[test]
    fn no_colliding_ref_changes_the_currency_answer() {
        const TRACKING: &str = "refs/remotes/origin/develop";
        let mut wrong = Vec::new();
        for (remote_moves, local_moves, expected) in [
            (false, false, BaseRefCurrency::Current),
            (false, true, BaseRefCurrency::Ahead),
            (true, false, BaseRefCurrency::Behind { count: 1 }),
            (true, true, BaseRefCurrency::Diverged),
        ] {
            let (remote, local) = currency_fixture();
            let (remote, local) = (remote.path(), local.path());
            let old = commit_of(local, "refs/heads/develop");
            advance_remote(remote, "shared.txt");
            run_git(local, &["pull", "-q", "--ff-only"]);
            let fetched = commit_of(local, TRACKING);
            if remote_moves {
                advance_remote(remote, "remote.txt");
            }
            if local_moves {
                advance_remote(local, "local.txt");
            }
            let local_tip = commit_of(local, "refs/heads/develop");
            let remote_tip = commit_of(remote, "refs/heads/develop");
            assert_eq!(base_ref_currency(local, "develop"), expected, "no tag");

            for (repo, name, commits) in [
                (remote, "refs/tags/develop", vec![&old, &remote_tip]),
                (
                    local,
                    "refs/tags/develop",
                    vec![&old, &local_tip, &remote_tip],
                ),
                (local, "refs/develop", vec![&old, &local_tip, &remote_tip]),
                (local, "refs/tags/origin/develop", vec![&old, &local_tip]),
            ] {
                for commit in commits {
                    // As before the remote moved, so the fetch has something to do.
                    run_git(local, &["update-ref", TRACKING, &fetched]);
                    run_git(repo, &["update-ref", name, commit]);
                    let got = base_ref_currency(local, "develop");
                    if got != expected {
                        wrong.push(format!(
                            "{name} in the {}: {got:?}, not {expected:?}",
                            if repo == remote { "remote" } else { "clone" }
                        ));
                    }
                    for repo in [remote, local] {
                        run_git(repo, &["update-ref", "-d", name]);
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// #658: the check moves `origin/<base>` itself, so the base reads as what it is while the
    /// clone's `remote.origin.fetch` leaves it out: in a clone of another branch only, with the
    /// refspec removed, and after the remote's branch was rewritten, which needs the `+`.
    /// Control: the fetch without a destination succeeds and moves no remote-tracking ref.
    /// No other ref is created or moved, with a tag at origin on the fetched commit and, but for
    /// "no refspec", a second fetch rule for the base (#661, #662). Control: the same fetch
    /// without `--no-tags` and `--refmap=` writes them.
    #[test]
    fn a_moved_base_is_seen_when_the_fetch_refspec_leaves_it_out() {
        const TRACKING: &str = "refs/remotes/origin/develop";
        for (case, expected) in [
            ("one branch", BaseRefCurrency::Behind { count: 1 }),
            ("no refspec", BaseRefCurrency::Behind { count: 1 }),
            ("rewritten", BaseRefCurrency::Diverged),
        ] {
            let (remote, local) = currency_fixture();
            let single = tempfile::tempdir().unwrap();
            let root = if case == "one branch" {
                run_git(remote.path(), &["branch", "other"]);
                let url = format!("file://{}", remote.path().display());
                let clone = ["clone", "-q", "--single-branch", "-b", "other", &url, "."];
                run_git(single.path(), &clone);
                run_git(single.path(), &["branch", "develop"]);
                single.path()
            } else {
                let refspecs = ["config", "--unset-all", "remote.origin.fetch"];
                run_git(local.path(), &refspecs);
                local.path()
            };
            if case == "rewritten" {
                let amend = ["commit", "-q", "--amend", "--allow-empty", "-m", "again"];
                run_git(remote.path(), &amend);
            } else {
                advance_remote(remote.path(), "f2.txt");
            }
            run_git(remote.path(), &["update-ref", "refs/tags/v9", "HEAD"]);

            let tracking = || {
                let shown = devflow_core::test_support::git_command(root)
                    .args(["for-each-ref", "--format=%(objectname)", TRACKING])
                    .output();
                String::from_utf8(shown.unwrap().stdout).unwrap()
            };
            let before = tracking();
            run_git(root, &["fetch", "-q", "origin", "refs/heads/develop"]);
            assert_eq!(tracking(), before, "control, {case}");
            let second = "+refs/heads/develop:refs/remotes/mirror/develop";
            let mut written_by_control = vec!["refs/tags/v9"];
            if case != "no refspec" {
                run_git(root, &["config", "--add", "remote.origin.fetch", second]);
                written_by_control.push("refs/remotes/mirror/develop");
            }
            let others = || {
                // By its target, because `origin/HEAD` is a symbolic ref to the base's.
                let target = "%(if)%(symref)%(then)%(symref)%(else)%(objectname)%(end)";
                let shown = devflow_core::test_support::git_command(root)
                    .args(["for-each-ref", &format!("--format=%(refname) {target}")])
                    .output();
                let shown = String::from_utf8(shown.unwrap().stdout).unwrap();
                let other = |line: &&str| !line.starts_with(TRACKING);
                shown.lines().filter(other).map(str::to_string).collect()
            };
            let others_before: Vec<String> = others();

            assert_eq!(base_ref_currency(root, "develop"), expected, "{case}");
            assert_eq!(
                commit_of(root, TRACKING),
                commit_of(remote.path(), "refs/heads/develop"),
                "{case}"
            );

            assert_eq!(others(), others_before, "{case}");
            run_git(root, &["update-ref", "-d", TRACKING]);
            let follows = format!("+refs/heads/develop:{TRACKING}");
            run_git(root, &["fetch", "-q", "origin", &follows]);
            let written = others().join("\n");
            for name in written_by_control {
                assert!(written.contains(name), "control, {case}: {written}");
            }
        }
    }

    /// The base is gone at origin and this clone never had it from there: the answer stays
    /// "cannot be determined", also beside a local tag named `origin/develop`, which is not
    /// the remote's branch.
    #[test]
    fn currency_is_undeterminable_when_origin_does_not_have_the_base() {
        let (remote, _local) = currency_fixture();
        run_git(remote.path(), &["checkout", "-q", "-b", "other"]);
        run_git(remote.path(), &["branch", "-q", "-D", "develop"]);
        let clone = tempfile::tempdir().unwrap();
        let root = clone.path();
        run_git(root, &["clone", "-q", remote.path().to_str().unwrap(), "."]);
        run_git(root, &["branch", "develop"]);
        assert_eq!(
            base_ref_currency(root, "develop"),
            BaseRefCurrency::Undeterminable
        );
        run_git(root, &["update-ref", "refs/tags/origin/develop", "HEAD"]);
        assert_eq!(
            base_ref_currency(root, "develop"),
            BaseRefCurrency::Undeterminable
        );
    }

    #[test]
    fn currency_behind_and_not_checked_out_fast_forwards_and_proceeds() {
        let (remote, local) = currency_fixture();
        let remote_root = remote.path();
        let local_root = local.path();
        advance_remote(remote_root, "f2.txt");

        // Switch the local clone off `develop` so the fast-forward is safe
        // to attempt (it does not touch the working tree, but the guard
        // only attempts it when `develop` is not the checked-out branch).
        run_git(local_root, &["checkout", "-q", "-b", "other"]);

        assert_eq!(
            base_ref_currency(local_root, "develop"),
            BaseRefCurrency::Behind { count: 1 }
        );

        assert!(
            ensure_base_ref_current(local_root, "develop").is_ok(),
            "a safely-behind base must fast-forward and proceed unattended"
        );

        let rev_parse = |rref: &str| {
            let out = devflow_core::test_support::git_command(local_root)
                .args(["rev-parse", rref])
                .output()
                .unwrap();
            assert!(out.status.success(), "rev-parse {rref} failed");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        assert_eq!(
            rev_parse("develop"),
            rev_parse("origin/develop"),
            "the local ref must now equal the remote-tracking ref after the fast-forward"
        );
    }

    #[test]
    fn currency_behind_and_checked_out_refuses_with_actionable_message() {
        let (remote, local) = currency_fixture();
        let remote_root = remote.path();
        let local_root = local.path();
        advance_remote(remote_root, "f2.txt");
        // `develop` stays checked out (the clone's default checkout).

        assert_eq!(
            base_ref_currency(local_root, "develop"),
            BaseRefCurrency::Behind { count: 1 }
        );

        let err = ensure_base_ref_current(local_root, "develop").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("develop"), "{msg}");
        assert!(msg.contains("origin/develop"), "{msg}");
        assert!(msg.contains('1'), "{msg}");
        assert!(msg.contains("git "), "{msg}");
        let fixture_root = local_root.to_string_lossy().into_owned();
        assert!(!msg.contains(&fixture_root), "{msg}");
    }

    #[test]
    fn currency_behind_fast_forward_failure_falls_through_to_refusal() {
        let (remote, local) = currency_fixture();
        let remote_root = remote.path();
        let local_root = local.path();
        advance_remote(remote_root, "f2.txt");
        run_git(local_root, &["checkout", "-q", "-b", "other"]);

        // Force `git update-ref refs/heads/develop ...` to fail by
        // pre-seeding its lock file (a stale lock is exactly the shape git
        // itself reports: "Unable to create '...develop.lock': File exists").
        std::fs::create_dir_all(local_root.join(".git/refs/heads")).unwrap();
        std::fs::write(local_root.join(".git/refs/heads/develop.lock"), "").unwrap();

        let result = ensure_base_ref_current(local_root, "develop");
        assert!(
            result.is_err(),
            "a failed fast-forward must fall through to refusal, never a silent proceed"
        );
    }

    #[test]
    fn base_is_checked_out_anywhere_sees_a_linked_worktree() {
        let (_remote, local) = currency_fixture();
        let local_root = local.path();
        // Move the local clone off `develop` first — `git worktree add`
        // requires the branch not already be checked out anywhere.
        run_git(local_root, &["checkout", "-q", "-b", "other"]);

        let linked = tempfile::tempdir().unwrap();
        run_git(
            local_root,
            &[
                "worktree",
                "add",
                linked.path().to_str().unwrap(),
                "develop",
            ],
        );

        assert!(
            base_is_checked_out_anywhere(local_root, "develop"),
            "a linked worktree with `develop` checked out must be seen, even though \
             `project_root`'s own HEAD is on `other`"
        );
        assert!(
            !base_is_checked_out_anywhere(local_root, "no-such-branch"),
            "a branch no worktree holds must not be reported as checked out"
        );
        // Keep both TempDir guards alive to the end of the test.
        drop(linked);
    }

    #[test]
    fn currency_behind_refuses_when_base_is_checked_out_in_another_worktree() {
        let (remote, local) = currency_fixture();
        let remote_root = remote.path();
        let local_root = local.path();
        advance_remote(remote_root, "f2.txt");

        // Move the local clone off `develop` FIRST, then add the linked
        // worktree on `develop` — the reverse order fails `worktree add`.
        run_git(local_root, &["checkout", "-q", "-b", "other"]);
        let linked = tempfile::tempdir().unwrap();
        run_git(
            local_root,
            &[
                "worktree",
                "add",
                linked.path().to_str().unwrap(),
                "develop",
            ],
        );

        let rev_parse = |rref: &str| {
            let out = devflow_core::test_support::git_command(local_root)
                .args(["rev-parse", rref])
                .output()
                .unwrap();
            assert!(out.status.success(), "rev-parse {rref} failed");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let before = rev_parse("develop");

        assert_eq!(
            base_ref_currency(local_root, "develop"),
            BaseRefCurrency::Behind { count: 1 }
        );

        let err = ensure_base_ref_current(local_root, "develop").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("develop"), "{msg}");
        assert!(msg.contains("origin/develop"), "{msg}");
        let fixture_root = local_root.to_string_lossy().into_owned();
        assert!(!msg.contains(&fixture_root), "{msg}");

        assert_eq!(
            rev_parse("develop"),
            before,
            "`develop` must be unmoved when it is checked out in a linked worktree, even \
             though `project_root`'s own HEAD is on `other`"
        );
        drop(linked);
    }

    #[test]
    fn fast_forward_base_ref_refuses_a_stale_expected_old_value() {
        let (remote, local) = currency_fixture();
        let remote_root = remote.path();
        let local_root = local.path();
        advance_remote(remote_root, "f2.txt");
        run_git(local_root, &["checkout", "-q", "-b", "other"]);
        // The clone's `origin/develop` remote-tracking ref is stale until
        // fetched — without this it still equals `develop`, which would
        // make the "wrong" expected-old value below accidentally correct.
        run_git(local_root, &["fetch", "-q", "origin", "develop"]);

        let rev_parse = |rref: &str| {
            let out = devflow_core::test_support::git_command(local_root)
                .args(["rev-parse", rref])
                .output()
                .unwrap();
            assert!(out.status.success(), "rev-parse {rref} failed");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let before = rev_parse("develop");
        let remote_sha = rev_parse("origin/develop");

        // `remote_sha` is a real, valid object in this fixture — it simply
        // is not where `develop` currently points. A syntactically valid
        // but wrong expectation, the exact shape of the race being defended
        // against.
        assert!(
            !fast_forward_base_ref(local_root, "develop", &remote_sha, &remote_sha),
            "a stale expected-old value must refuse the write"
        );
        assert_eq!(
            rev_parse("develop"),
            before,
            "a refused compare-and-swap must leave the ref byte-identical"
        );

        // Positive control: without a stale expectation, the same call
        // succeeds and moves the ref — otherwise an always-`false`
        // implementation would also pass the assertion above.
        assert!(
            fast_forward_base_ref(local_root, "develop", &before, &remote_sha),
            "the correct expected-old value must succeed"
        );
        assert_eq!(rev_parse("develop"), remote_sha);
    }

    /// A minimal repo on `branch`, config'd the same way every other small
    /// fixture in this module does — shared by the hostile-`GIT_DIR`
    /// write-containment test below, which needs several small,
    /// independent repositories rather than the remote/local clone pair
    /// [`currency_fixture`] builds.
    fn init_small_repo(root: &Path, branch: &str) {
        run_git(root, &["init", "-q", "-b", branch]);
        run_git(root, &["config", "user.email", "t@e.st"]);
        run_git(root, &["config", "user.name", "t"]);
        run_git(root, &["config", "commit.gpgsign", "false"]);
        run_git(root, &["config", "core.hooksPath", "/dev/null"]);
    }

    /// D-01/T-27-12 (critical — the only WRITE on this surface): a
    /// compare-and-swap `git update-ref` must never land in a repository the
    /// operator never named. Two proofs, mirroring the phase-reachability
    /// test above and 27-01's `origin_main_ancestor_status_holds_under_a_
    /// hostile_git_dir` (chaining hostile injection directly onto
    /// `fast_forward_base_ref`'s own internal call is not possible from
    /// outside its module boundary):
    ///
    /// (a) A direct, unscrubbed reproduction of `fast_forward_base_ref`'s
    /// own pre-migration `update-ref` argv — cwd pinned to a throwaway
    /// "real" repo, with a hostile `GIT_DIR` chained on top pointing at a
    /// throwaway "foreign" repo that happens to carry a branch of the SAME
    /// name — is shown to advance the FOREIGN repository's ref while the
    /// real repository's own ref is left untouched. This is T-27-12's exact
    /// concern: the compare-and-swap's `expected_old` guard offers no
    /// protection here, because under a hostile `GIT_DIR` it is compared
    /// against the FOREIGN repository's current value, not the real one —
    /// the environment scrub, not the compare-and-swap, is what makes the
    /// target repository correct in the first place.
    ///
    /// (b) `fast_forward_base_ref(real_root, ...)`, called normally with
    /// nothing re-adding `GIT_DIR` afterward, is asserted to advance the
    /// real repository's own ref, and a SEPARATE, unrelated foreign
    /// repository (never touched by this clean call) is asserted
    /// byte-identical before and after. Run in a plain environment this
    /// passes regardless of migration status. The RED-before/GREEN-after
    /// proof this plan's own `<verify>` block relies on comes from running
    /// this exact test under `GIT_DIR="$HOSTILE/.git" cargo test ... --
    /// preflight::tests::fast_forward_base_ref_never_writes_into_a_hostile_git_dir`:
    /// before migration, the ambient hostile `GIT_DIR` set by that wrapping
    /// shell redirects the compare-and-swap away from `real_root` entirely
    /// (the shell's throwaway hostile repo carries no matching branch, so
    /// the write fails outright against it), and `real_root`'s ref never
    /// advances to `new` — after migration, `git_command`'s `env_remove`
    /// strips that ambient `GIT_DIR` from the child, and the write
    /// correctly targets `real_root`.
    #[test]
    fn fast_forward_base_ref_never_writes_into_a_hostile_git_dir() {
        let rev_parse_in = |root: &Path, rref: &str| {
            let out = devflow_core::test_support::git_command(root)
                .args(["rev-parse", rref])
                .output()
                .unwrap();
            assert!(out.status.success(), "rev-parse {rref} in {root:?} failed");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        // (a) the vulnerability class, reproduced directly. `git update-ref`
        // validates its target object against whatever repository `GIT_DIR`
        // resolves to, so `demo_foreign` — not `demo_real` — needs the two
        // commits the compare-and-swap actually references. This mirrors
        // production: `tip_of` without the scrub would, under a real hostile
        // `GIT_DIR`, resolve both compared commits from that same
        // foreign repository too — the object always exists where the
        // write ultimately lands.
        let demo_real = tempfile::tempdir().unwrap();
        init_small_repo(demo_real.path(), "develop");
        std::fs::write(demo_real.path().join("a.txt"), "1").unwrap();
        run_git(demo_real.path(), &["add", "-A"]);
        run_git(demo_real.path(), &["commit", "-q", "-m", "c1"]);
        let demo_real_before = rev_parse_in(demo_real.path(), "develop");

        let demo_foreign = tempfile::tempdir().unwrap();
        init_small_repo(demo_foreign.path(), "develop");
        std::fs::write(demo_foreign.path().join("f.txt"), "1").unwrap();
        run_git(demo_foreign.path(), &["add", "-A"]);
        run_git(demo_foreign.path(), &["commit", "-q", "-m", "foreign-c1"]);
        let demo_foreign_old = rev_parse_in(demo_foreign.path(), "develop");
        std::fs::write(demo_foreign.path().join("f2.txt"), "2").unwrap();
        run_git(demo_foreign.path(), &["add", "-A"]);
        run_git(demo_foreign.path(), &["commit", "-q", "-m", "foreign-c2"]);
        let demo_foreign_new = rev_parse_in(demo_foreign.path(), "develop");
        run_git(
            demo_foreign.path(),
            &["update-ref", "refs/heads/develop", &demo_foreign_old],
        );

        let git_program = "git";
        let vulnerable = std::process::Command::new(git_program)
            .args([
                "update-ref",
                "refs/heads/develop",
                &demo_foreign_new,
                &demo_foreign_old,
            ])
            .current_dir(demo_real.path())
            .env("GIT_DIR", demo_foreign.path().join(".git"))
            .output()
            .expect("spawn git");
        assert!(
            vulnerable.status.success(),
            "the reproduction itself must succeed: {}",
            String::from_utf8_lossy(&vulnerable.stderr)
        );
        assert_eq!(
            rev_parse_in(demo_foreign.path(), "develop"),
            demo_foreign_new,
            "an unscrubbed update-ref, cwd pinned to the real repository, must still land the \
             write in the foreign repository named by GIT_DIR — the exact hazard T-27-12 closes"
        );
        assert_eq!(
            rev_parse_in(demo_real.path(), "develop"),
            demo_real_before,
            "the real repository's own ref must be untouched by the misdirected write"
        );

        // (b) the real, migrated function: called normally, advances the
        // real repository's own ref; a SEPARATE, unrelated foreign
        // repository (never touched by this clean call) is unchanged. See
        // the doc comment above for how this becomes RED-before/GREEN-after
        // when run under this plan's hostile-GIT_DIR-wrapped `<verify>`
        // command.
        let (remote, local) = currency_fixture();
        let remote_root = remote.path();
        let local_root = local.path();
        advance_remote(remote_root, "f2.txt");
        run_git(local_root, &["checkout", "-q", "-b", "other"]);
        run_git(local_root, &["fetch", "-q", "origin", "develop"]);

        let local_before = rev_parse_in(local_root, "develop");
        let remote_sha = rev_parse_in(local_root, "origin/develop");

        let foreign = tempfile::tempdir().unwrap();
        init_small_repo(foreign.path(), "develop");
        std::fs::write(foreign.path().join("x.txt"), "1").unwrap();
        run_git(foreign.path(), &["add", "-A"]);
        run_git(foreign.path(), &["commit", "-q", "-m", "unrelated"]);
        let foreign_before = rev_parse_in(foreign.path(), "develop");

        assert!(
            fast_forward_base_ref(local_root, "develop", &local_before, &remote_sha),
            "the correct expected-old value must succeed against the real repository"
        );
        assert_eq!(
            rev_parse_in(local_root, "develop"),
            remote_sha,
            "the real repository's ref must advance to `new`"
        );
        assert_eq!(
            rev_parse_in(foreign.path(), "develop"),
            foreign_before,
            "an unrelated foreign repository must be byte-identical before and after — \
             fast_forward_base_ref must never touch it"
        );
    }

    #[test]
    fn currency_is_ahead_for_unpushed_local_work() {
        let (_remote, local) = currency_fixture();
        let local_root = local.path();
        std::fs::write(local_root.join("local-only.txt"), "x").unwrap();
        run_git(local_root, &["add", "-A"]);
        run_git(local_root, &["commit", "-q", "-m", "unpushed local work"]);

        assert_eq!(
            base_ref_currency(local_root, "develop"),
            BaseRefCurrency::Ahead
        );
        assert!(
            ensure_base_ref_current(local_root, "develop").is_ok(),
            "unpushed local work must not be misreported as staleness"
        );
    }

    #[test]
    fn currency_is_diverged_when_local_and_remote_both_moved_independently() {
        let (remote, local) = currency_fixture();
        let remote_root = remote.path();
        let local_root = local.path();

        // Advance the remote independently...
        advance_remote(remote_root, "remote-only.txt");
        // ...and the local branch independently, from the same ancestor.
        std::fs::write(local_root.join("local-only.txt"), "x").unwrap();
        run_git(local_root, &["add", "-A"]);
        run_git(
            local_root,
            &["commit", "-q", "-m", "local-only divergent commit"],
        );

        assert_eq!(
            base_ref_currency(local_root, "develop"),
            BaseRefCurrency::Diverged
        );

        let err = ensure_base_ref_current(local_root, "develop").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("develop"), "{msg}");
        assert!(msg.contains("origin/develop"), "{msg}");
    }

    /// 45-01 / AUTO-01 (REVIEWS risk 1.2). A configured base branch that has
    /// never been pushed has no `origin/<base>` ref, and that must classify
    /// as `Undeterminable` — the fail-open disposition — rather than as
    /// staleness. Pinned as a REGRESSION test: the behaviour already exists,
    /// and the risk is that a future change silently converts a local-only
    /// planning branch into a hard refusal.
    #[test]
    fn base_ref_currency_is_undeterminable_when_the_remote_ref_is_absent() {
        let (_remote, local) = currency_fixture();
        let root = local.path();

        // A local-only planning branch: no `origin/workspace/example` exists,
        // even though this clone DOES have a remote and DOES have
        // `origin/develop`.
        run_git(root, &["checkout", "-q", "-b", "workspace/example"]);

        assert_eq!(
            base_ref_currency(root, "workspace/example"),
            BaseRefCurrency::Undeterminable
        );

        // NEGATIVE CONTROL: a branch that DOES have a matching `origin/` ref
        // in the same repository classifies as `Current`. Without this the
        // test cannot distinguish "correctly detected the absence" from
        // "always returns Undeterminable".
        assert_eq!(
            base_ref_currency(root, "develop"),
            BaseRefCurrency::Current,
            "a branch with a matching origin ref must not be Undeterminable"
        );
    }

    /// A repo whose `origin` never answers: git runs `core.sshCommand` through the
    /// shell with the host and the remote command appended, so `sh -c 'sleep 30'
    /// sleeper` swallows them and sleeps, and no network is touched.
    fn never_answering_remote_fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        run_git(root, &["init", "-q"]);
        run_git(root, &["config", "user.email", "t@e.st"]);
        run_git(root, &["config", "user.name", "t"]);
        run_git(root, &["config", "commit.gpgsign", "false"]);
        run_git(root, &["config", "core.hooksPath", "/dev/null"]);
        run_git(root, &["checkout", "-q", "-b", "develop"]);
        std::fs::write(root.join("f.txt"), "1").unwrap();
        run_git(root, &["add", "-A"]);
        run_git(root, &["commit", "-q", "-m", "c1"]);
        run_git(
            root,
            &["remote", "add", "origin", "ssh://devflow.invalid/never.git"],
        );
        run_git(
            root,
            &["config", "core.sshCommand", "sh -c 'sleep 30' sleeper"],
        );
        dir
    }

    #[test]
    fn a_fetch_from_a_remote_that_never_answers_takes_the_fetch_failed_path() {
        let dir = never_answering_remote_fixture();
        let mut out = Vec::new();
        let started = std::time::Instant::now();
        let currency =
            base_ref_currency_within(&mut out, dir.path(), "develop", Duration::from_millis(500)).0;
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(3),
            "the fetch outlived its bound: {elapsed:?}"
        );
        let out = String::from_utf8(out).unwrap();
        assert!(
            out.contains("could not fetch"),
            "the fetch-failed warning is missing: {out:?}"
        );
        assert_eq!(currency, BaseRefCurrency::Undeterminable);
    }

    /// Control for the bound: a fetch that answers within it still sees a remote
    /// that moved.
    #[test]
    fn a_fetch_within_the_bound_still_sees_a_remote_that_moved() {
        let (remote, local) = currency_fixture();
        advance_remote(remote.path(), "f2.txt");
        let mut out = Vec::new();
        assert_eq!(
            base_ref_currency_within(&mut out, local.path(), "develop", BASE_REF_FETCH_BOUND).0,
            BaseRefCurrency::Behind { count: 1 }
        );
    }

    #[test]
    fn the_base_ref_fetch_bound_is_ten_seconds() {
        assert_eq!(BASE_REF_FETCH_BOUND, Duration::from_secs(10));
    }

    /// The disposition half of the same contract: `Undeterminable` returns
    /// `Ok(())`, so an unpushed planning branch launches.
    #[test]
    fn ensure_base_ref_current_fails_open_for_a_local_only_planning_branch() {
        let (remote, local) = currency_fixture();
        let remote_root = remote.path();
        let root = local.path();

        run_git(root, &["checkout", "-q", "-b", "workspace/example"]);
        assert!(
            ensure_base_ref_current(root, "workspace/example").is_ok(),
            "a local-only planning branch must launch, not be refused"
        );

        // NEGATIVE CONTROL: a genuinely diverged base still returns `Err` in
        // the same repository, proving the function did not simply become
        // unconditionally permissive.
        advance_remote(remote_root, "remote-only.txt");
        run_git(root, &["checkout", "-q", "develop"]);
        std::fs::write(root.join("local-only.txt"), "x").unwrap();
        run_git(root, &["add", "-A"]);
        run_git(root, &["commit", "-q", "-m", "local-only divergent commit"]);
        assert!(
            ensure_base_ref_current(root, "develop").is_err(),
            "a diverged base must still refuse"
        );
    }

    /// The warning's TEXT, asserted where the disposition test cannot reach
    /// it. `ensure_base_ref_current` emits it through a bare `println!` with
    /// no injectable writer, so a test asserting only `Ok(())` stays green
    /// after the message is deleted or reworded — review round 2 found
    /// exactly that gap.
    #[test]
    fn undeterminable_currency_warning_names_the_branch_and_its_disposition() {
        let message = undeterminable_currency_warning("workspace/example");

        assert!(
            message.contains("workspace/example"),
            "the warning must name the base: {message}"
        );
        assert!(
            message.contains("origin/workspace/example"),
            "the warning must name the remote ref it could not compare against: {message}"
        );
        assert!(
            message.contains("fail-open"),
            "the warning must state its disposition: {message}"
        );

        // NEGATIVE CONTROL: the assertion must discriminate between the two
        // dispositions, not match any message this module produces. The
        // `Diverged` refusal is the other one.
        assert!(
            !message.contains("have diverged"),
            "the fail-open warning must not read like the Diverged refusal: {message}"
        );
    }

    #[test]
    fn currency_is_undeterminable_with_no_remote_configured() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);

        assert_eq!(
            base_ref_currency(root, "develop"),
            BaseRefCurrency::Undeterminable
        );
        assert!(
            ensure_base_ref_current(root, "develop").is_ok(),
            "a probe that cannot see the remote at all must never refuse"
        );
    }

    /// OPS-03: a project with no remote at all gets one line saying so, not
    /// the fetch failure followed by the undeterminable-currency warning —
    /// both of which follow from the same single cause.
    #[test]
    fn a_project_without_a_remote_prints_one_missing_remote_line() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let remotes = devflow_core::test_support::git_command(root)
            .args(["remote"])
            .output()
            .unwrap();
        assert!(remotes.status.success());
        assert_eq!(
            String::from_utf8_lossy(&remotes.stdout).trim(),
            "",
            "fixture must have no remote at all"
        );

        let mut out = Vec::new();
        assert!(
            ensure_base_ref_current_to(&mut out, root, "develop").is_ok(),
            "a missing remote must never refuse"
        );
        let printed = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = printed.lines().collect();
        assert_eq!(
            lines.len(),
            1,
            "a missing remote must produce exactly one line: {printed:?}"
        );
        assert!(
            lines[0].contains("no `origin` remote"),
            "the one line must name the missing remote: {printed:?}"
        );
    }

    /// Control for the line above: a remote that exists and is ahead of the
    /// checked-out base still gets its currency refusal, unchanged, and no
    /// missing-remote line.
    #[test]
    fn a_remote_that_is_behind_still_warns() {
        let (remote, local) = currency_fixture();
        let local_root = local.path();
        advance_remote(remote.path(), "f2.txt");

        let mut out = Vec::new();
        let err = ensure_base_ref_current_to(&mut out, local_root, "develop")
            .expect_err("a checked-out base behind its remote must refuse");
        assert_eq!(
            err.to_string(),
            stale_base_message(
                "develop",
                "origin/develop",
                1,
                &BaseHolder::UnderRoot(PathBuf::from(".")),
                None
            ),
            "a base behind its remote must get the stale-base refusal"
        );
        let printed = String::from_utf8(out).unwrap();
        assert!(
            !printed.contains("no `origin` remote"),
            "a configured remote must not be reported missing: {printed:?}"
        );
    }

    /// Finding 3 of #659: git fetches through a symbolic ref, so with `origin/develop` one the
    /// fetch would move the branch it points to and drop what only that branch has. The check
    /// then fetches and compares nothing and names the command that removes the pointer. No ref
    /// but the tracking one moves, a worktree stays clean, and after that command the base reads
    /// as behind. Controls: a plain tracking ref and a missing one are fetched into.
    #[test]
    fn a_symbolic_tracking_ref_is_not_fetched_into() {
        const TRACKING: &str = "refs/remotes/origin/develop";
        for target in [
            Some("refs/heads/work"),
            Some("refs/remotes/origin/other"),
            Some("refs/heads/not-there"),
            None,
        ] {
            let (remote, local) = currency_fixture();
            let root = local.path();
            // It points to the tracking ref, so it would show that one's commit.
            run_git(root, &["symbolic-ref", "-d", "refs/remotes/origin/HEAD"]);
            let worktrees = tempfile::tempdir().unwrap();
            let work = worktrees.path().join("work");
            let to = work.to_str().unwrap();
            run_git(root, &["worktree", "add", "-q", "-b", "work", to]);
            advance_remote(&work, "unpushed.txt");
            run_git(
                root,
                &["update-ref", "refs/remotes/origin/other", "develop"],
            );
            advance_remote(remote.path(), "remote.txt");
            match target {
                Some(target) => run_git(root, &["symbolic-ref", TRACKING, target]),
                None => run_git(root, &["update-ref", "-d", TRACKING]),
            }
            // Every ref but the tracking one, and what the worktree's files are to its commit.
            let others = || {
                let read = |dir: &Path, args: &[&str]| {
                    let out = devflow_core::test_support::git_command(dir)
                        .args(args)
                        .output()
                        .unwrap();
                    String::from_utf8(out.stdout).unwrap()
                };
                let refs = read(root, &["for-each-ref", "--format=%(refname) %(objectname)"]);
                let refs: Vec<_> = refs
                    .lines()
                    .filter(|line| !line.starts_with(TRACKING))
                    .map(str::to_string)
                    .collect();
                (refs, read(&work, &["status", "--porcelain"]))
            };
            let before = others();
            assert_eq!(before.1, "", "premise: the worktree is clean");

            let mut out = Vec::new();
            let (currency, _) = base_ref_currency_to(&mut out, root, "develop");
            let printed = String::from_utf8(out).unwrap();
            assert_eq!(others(), before, "{target:?}: {printed}");
            if let Some(target) = target {
                assert_eq!(
                    currency,
                    BaseRefCurrency::Undeterminable,
                    "{target}: {printed}"
                );
                assert_eq!(printed.matches("warning").count(), 1, "{printed}");
                for part in [TRACKING, target, "not the branch"] {
                    assert!(printed.contains(part), "no {part}: {printed}");
                }
                assert!(ensure_base_ref_current(root, "develop").is_ok(), "{target}");
                let command = named_command(&printed);
                let out = run_copied(root, command);
                assert!(out.status.success(), "{command}: {out:?}");
                assert_eq!(others(), before, "{target}: {command}");
                assert_eq!(
                    base_ref_currency(root, "develop"),
                    BaseRefCurrency::Behind { count: 1 },
                    "{target}"
                );
            } else {
                assert_eq!(currency, BaseRefCurrency::Behind { count: 1 }, "{printed}");
            }
            // The base is checked out, so `start` refuses it.
            assert!(refusal(root).contains("1 commit(s) behind"), "{target:?}");
            assert_eq!(others(), before, "{target:?}");
            let (tracked, tip) = (commit_of(root, TRACKING), "refs/heads/develop");
            assert_eq!(tracked, commit_of(remote.path(), tip), "{target:?}");
        }
    }

    /// The fetch subprocess failing must not itself fail the check — the
    /// comparison proceeds against whatever the remote-tracking ref
    /// currently resolves to locally (here, still `Current` from the
    /// initial clone), rather than collapsing to `Undeterminable`.
    #[test]
    fn currency_fetch_failure_falls_back_to_existing_remote_ref() {
        let (remote, local) = currency_fixture();
        let local_root = local.path();
        // Delete the remote so any subsequent `git fetch` fails — but
        // `origin/develop` already resolves locally from the initial clone.
        drop(remote);

        assert_eq!(
            base_ref_currency(local_root, "develop"),
            BaseRefCurrency::Current,
            "a failing fetch must fall back to the already-resolved remote-tracking ref, \
             not collapse to Undeterminable"
        );
    }

    /// [`currency_fixture`] with `develop` checked out in a worktree at `holder` and the
    /// clone's own checkout on another branch. The remote's `develop` moved by one commit;
    /// with `diverged` the holder's did too.
    fn held_base_fixture(
        holder: impl FnOnce(&Path) -> PathBuf,
        diverged: bool,
    ) -> (tempfile::TempDir, tempfile::TempDir, PathBuf) {
        let (remote, local) = currency_fixture();
        advance_remote(remote.path(), "remote.txt");
        run_git(local.path(), &["checkout", "-q", "-b", "other"]);
        let holder = holder(local.path());
        let holder_arg = holder.to_str().unwrap();
        run_git(
            local.path(),
            &["worktree", "add", "-q", holder_arg, "develop"],
        );
        if diverged {
            advance_remote(&holder, "local.txt");
        }
        (remote, local, holder)
    }

    /// The refusal for `develop` in the repository at `root`.
    fn refusal(root: &Path) -> String {
        ensure_base_ref_current(root, "develop")
            .expect_err("a stale or diverged base that is checked out must refuse")
            .to_string()
    }

    /// The first command `message` names between backticks.
    fn named_command(message: &str) -> &str {
        message
            .split('`')
            .skip(1)
            .step_by(2)
            .find(|quoted| quoted.starts_with("git "))
            .unwrap_or_else(|| panic!("no git command in the message: {message}"))
    }

    /// Run `command` in `dir` through a shell, as an operator who copied it does.
    fn run_copied(dir: &Path, command: &str) -> std::process::Output {
        devflow_core::git::hermetic_command("sh", dir)
            .args(["-c", command])
            .output()
            .unwrap()
    }

    /// Control for the refusals: git does not check `develop` out in the clone's own
    /// checkout while a worktree holds it.
    fn assert_checkout_is_refused(root: &Path) {
        let out = run_copied(root, "git checkout develop");
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("already used by worktree"),
            "control: `git checkout develop` was not refused for the worktree: {out:?}"
        );
    }

    /// D-13.3: the command in the stale-base refusal, run from the project root, moves the
    /// base to the remote's tip while a worktree holds it, and the check then passes. The
    /// second path needs quoting. For a holder outside the project the command runs in the
    /// holder. Control: `git checkout develop` fails there.
    #[test]
    fn the_stale_refusal_command_works_while_a_worktree_holds_the_base() {
        let outside = tempfile::tempdir().unwrap();
        for inside in [Some(".worktrees/phase-07"), Some("it's $HOME"), None] {
            let (remote, local, holder) = held_base_fixture(
                |root| match inside {
                    Some(path) => root.join(path),
                    None => outside.path().join("elsewhere"),
                },
                false,
            );
            let root = local.path();
            assert_checkout_is_refused(root);

            let message = refusal(root);
            let command = named_command(&message);
            let out = run_copied(if inside.is_some() { root } else { &holder }, command);
            assert!(out.status.success(), "{command}: {out:?}");
            assert_eq!(
                commit_of(root, "refs/heads/develop"),
                commit_of(remote.path(), "refs/heads/develop"),
                "the base is not at the remote's tip after: {command}"
            );
            assert!(
                ensure_base_ref_current(root, "develop").is_ok(),
                "{command}"
            );
        }
    }

    /// D-13.3: the same for the diverged refusal. Its command merges the remote's commits
    /// into the base where it is checked out, and the check then passes.
    #[test]
    fn the_diverged_refusal_command_works_while_a_worktree_holds_the_base() {
        let outside = tempfile::tempdir().unwrap();
        for inside in [Some(".worktrees/phase-07"), Some("it's $HOME"), None] {
            let (_remote, local, holder) = held_base_fixture(
                |root| match inside {
                    Some(path) => root.join(path),
                    None => outside.path().join("elsewhere"),
                },
                true,
            );
            let root = local.path();
            assert_checkout_is_refused(root);
            let before = commit_of(root, "refs/heads/develop");

            let message = refusal(root);
            assert!(message.contains("have diverged"), "{message}");
            let command = named_command(&message);
            let out = run_copied(if inside.is_some() { root } else { &holder }, command);
            assert!(out.status.success(), "{command}: {out:?}");
            assert_eq!(
                commit_of(root, "refs/heads/develop^1"),
                before,
                "the base's own commits are not kept by: {command}"
            );
            assert!(
                ensure_base_ref_current(root, "develop").is_ok(),
                "{command}"
            );
            assert!(message.contains("through a pull request"), "{message}");
        }
    }

    /// T-az5-03 (#658): while no worktree has the diverged base, each command the refusal
    /// prints moves the base and nothing else. The checkout is on `topic`, with a commit of
    /// its own, or detached at it, there with tags that have the names of the base and of its
    /// remote branch. The first command keeps the base's commit and the second drops it;
    /// `topic` stays where it was after both.
    #[test]
    fn the_diverged_refusal_moves_only_the_base_while_nothing_holds_it() {
        for detached in [false, true] {
            for number in 0..2 {
                let (remote, local) = currency_fixture();
                let root = local.path();
                advance_remote(remote.path(), "remote.txt");
                advance_remote(root, "local.txt");
                run_git(root, &["checkout", "-q", "-b", "topic"]);
                advance_remote(root, "topic.txt");
                if detached {
                    run_git(root, &["checkout", "-q", "--detach"]);
                    for tag in ["refs/tags/develop", "refs/tags/origin/develop"] {
                        run_git(root, &["update-ref", tag, "refs/heads/topic"]);
                    }
                }
                let topic = commit_of(root, "refs/heads/topic");

                let message = refusal(root);
                assert!(message.contains("have diverged"), "{message}");
                let named = message.split('`').skip(1).step_by(2);
                let commands: Vec<_> = named.filter(|quoted| quoted.starts_with("git ")).collect();
                assert_eq!(commands.len(), 2, "{message}");
                let command = commands[number];
                let out = run_copied(root, command);
                assert!(out.status.success(), "{command}: {out:?}");

                assert_eq!(
                    commit_of(root, "refs/heads/topic"),
                    topic,
                    "detached: {detached}; `topic` was moved by: {command}"
                );
                let at_origin = commit_of(remote.path(), "refs/heads/develop");
                // The base is origin's commit, with its own on top for the first command.
                let expected = ["refs/heads/develop^", "refs/heads/develop"][number];
                assert_eq!(commit_of(root, expected), at_origin, "{command}");
                if number == 1 {
                    assert_eq!(commit_of(root, "HEAD"), topic, "{command}");
                }
                assert!(
                    ensure_base_ref_current(root, "develop").is_ok(),
                    "{command}"
                );
            }
        }
    }

    /// WR-52: a worktree whose directory was deleted still holds the base, and no command can
    /// run there. The refusals name the prune first, and all their commands work in turn.
    #[test]
    fn the_refusal_commands_work_when_the_worktree_is_gone() {
        for diverged in [false, true] {
            let (_remote, local, holder) =
                held_base_fixture(|root| root.join(".worktrees/phase-07"), diverged);
            let root = local.path();
            std::fs::remove_dir_all(holder).unwrap();
            assert_checkout_is_refused(root);

            let message = refusal(root);
            let named = message.split('`').skip(1).step_by(2);
            let commands: Vec<_> = named.filter(|quoted| quoted.starts_with("git ")).collect();
            assert_eq!(commands[0], "git worktree prune", "{message}");
            for command in commands {
                let out = run_copied(root, command);
                assert!(out.status.success(), "{command}: {out:?}");
            }
            assert!(ensure_base_ref_current(root, "develop").is_ok());
        }
    }

    /// D-13.3: the primary checkout is named as `.`, also when the project root is given
    /// through a symlink, since git lists real paths.
    #[test]
    fn refusals_name_the_primary_checkout_when_it_holds_the_base() {
        for (diverged, command) in [
            (
                false,
                "git -C . merge --ff-only refs/remotes/origin/develop",
            ),
            (true, "git -C . merge refs/remotes/origin/develop"),
        ] {
            let (remote, local) = currency_fixture();
            advance_remote(remote.path(), "remote.txt");
            if diverged {
                advance_remote(local.path(), "local.txt");
            }
            let links = tempfile::tempdir().unwrap();
            let link = links.path().join("project");
            std::os::unix::fs::symlink(local.path(), &link).unwrap();
            for root in [local.path(), &link] {
                assert_eq!(named_command(&refusal(root)), command);
            }
            let out = run_copied(local.path(), command);
            assert!(out.status.success(), "{command}: {out:?}");
        }
    }

    /// WR-02, T-56-23: neither refusal holds an absolute path, with the holder under the
    /// project root and outside it. The outside one is described instead of named.
    #[test]
    fn currency_messages_contain_no_absolute_path() {
        let outside = tempfile::tempdir().unwrap();
        for diverged in [false, true] {
            for (inside, names_the_holder) in [
                (true, "git -C .worktrees/phase-07 merge "),
                (false, "in the worktree that has `develop` checked out"),
            ] {
                let (_remote, local, holder) = held_base_fixture(
                    |root| match inside {
                        true => root.join(".worktrees/phase-07"),
                        false => outside.path().join(format!("diverged-{diverged}")),
                    },
                    diverged,
                );
                let message = refusal(local.path());
                assert!(message.contains(names_the_holder), "{message}");
                for path in [local.path(), &holder, outside.path()] {
                    for path in [path.to_path_buf(), path.canonicalize().unwrap()] {
                        assert!(!message.contains(path.to_str().unwrap()), "{message}");
                    }
                }
                let words = message.split([' ', '`', '\'', '(']);
                let absolute: Vec<&str> = words.filter(|word| word.starts_with('/')).collect();
                assert!(absolute.is_empty(), "{absolute:?} in: {message}");
            }
        }
    }

    /// T-az5-04 (#658): the commands `start` names for its base do their job in a repository
    /// with tags `develop` and `origin/develop` on an old commit, and a tag `develop` at
    /// origin. Git reads a short name as such a tag, and then it refuses, or merges nothing
    /// and reports success.
    #[test]
    fn printed_start_repairs_work_beside_tags_of_the_same_name() {
        let tagged = |root: &Path, commit: &str| {
            for tag in ["refs/tags/develop", "refs/tags/origin/develop"] {
                run_git(root, &["update-ref", tag, commit]);
            }
        };
        // What is wrong once the commands in `message` have run in `root`: a command that
        // failed, or a base that still lacks a commit of the remote's.
        let follow = |root: &Path, remote: &Path, message: &str| {
            let named = message.split('`').skip(1).step_by(2);
            let mut wrong = Vec::new();
            for command in named.filter(|quoted| quoted.starts_with("git ")) {
                let out = run_copied(root, command);
                if !out.status.success() {
                    let said = String::from_utf8_lossy(&out.stderr);
                    wrong.push(format!("`{command}` failed: {said}"));
                }
            }
            let tip = commit_of(remote, "refs/heads/develop");
            let has_tip = devflow_core::test_support::git_command(root)
                .args(["merge-base", "--is-ancestor", &tip, "refs/heads/develop"])
                .output();
            if !has_tip.unwrap().status.success() {
                wrong.push(format!(
                    "`develop` lacks the remote's commit after: {message}"
                ));
            }
            wrong
        };
        let mut wrong = Vec::new();

        // The base is only at origin.
        let (remote, local) = currency_fixture();
        let root = local.path();
        let old = commit_of(root, "HEAD");
        advance_remote(remote.path(), "remote.txt");
        run_git(root, &["fetch", "-q", "origin"]);
        run_git(root, &["checkout", "-q", "-b", "other"]);
        run_git(root, &["branch", "-q", "-D", "develop"]);
        tagged(root, &old);
        let message = missing_default_base_message("develop", true);
        wrong.extend(follow(root, remote.path(), &message));

        // It is behind, and a fast-forward of the ref failed. Origin moved again since, and
        // has a tag `develop` too.
        let (remote, local) = currency_fixture();
        let root = local.path();
        run_git(root, &["checkout", "-q", "-b", "other"]);
        tagged(root, &commit_of(root, "HEAD"));
        tagged(remote.path(), &commit_of(remote.path(), "HEAD"));
        advance_remote(remote.path(), "remote.txt");
        let message =
            stale_base_message("develop", "origin/develop", 1, &BaseHolder::Nowhere, None);
        wrong.extend(follow(root, remote.path(), &message));

        // It is behind or has diverged where a worktree holds it, also a deleted one.
        for (diverged, gone) in [(false, false), (true, false), (false, true), (true, true)] {
            let (remote, local, holder) =
                held_base_fixture(|root| root.join(".worktrees/phase-07"), diverged);
            let root = local.path();
            tagged(root, &commit_of(root, "refs/remotes/origin/develop"));
            if gone {
                std::fs::remove_dir_all(holder).unwrap();
            }
            wrong.extend(follow(root, remote.path(), &refusal(root)));
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// #659 B: whoever follows a refusal of `start` keeps an untracked `devflow.toml` that git
    /// ignores, wherever the base is checked out: at the root, below it, outside it, in a
    /// worktree that is gone, or nowhere. Each command is followed in a fixture of its own.
    /// Control: with the words about the file left out, the same command loses the bytes, all but
    /// `git branch -f`, which touches no file. Second control: a file only in the project's
    /// directory is not named for a merge in another worktree.
    #[test]
    fn no_command_of_start_replaces_an_untracked_devflow_toml() {
        const MINE: &str = "capture_retention = 7\n";
        const ASIDE: &str = "move `devflow.toml` out of ";
        for (diverged, holder, number) in [
            (false, "root", 0),
            (true, "root", 0),
            (false, "below", 0),
            (true, "below", 0),
            (false, "outside", 0),
            (true, "outside", 0),
            (false, "gone", 0),
            (true, "gone", 0),
            (false, "nowhere", 0),
            (true, "nowhere", 0),
            (true, "nowhere", 1),
        ] {
            let case = format!("diverged: {diverged}, held at: {holder}, command {number}");
            for heeds in [true, false] {
                let outside = tempfile::tempdir().unwrap();
                let (remote, local) = currency_fixture();
                let root = local.path();
                std::fs::write(
                    remote.path().join("devflow.toml"),
                    "capture_retention = 3\n",
                )
                .unwrap();
                advance_remote(remote.path(), "remote.txt");
                if diverged {
                    advance_remote(root, "local.txt");
                }
                let mut there = root.to_path_buf();
                if holder != "root" {
                    run_git(root, &["checkout", "-q", "-b", "other"]);
                    let at = match holder {
                        "outside" => outside.path().join("elsewhere"),
                        _ => root.join(".worktrees/phase-07"),
                    };
                    if holder != "nowhere" {
                        run_git(
                            root,
                            &["worktree", "add", "-q", at.to_str().unwrap(), "develop"],
                        );
                    }
                    if holder == "gone" {
                        std::fs::remove_dir_all(&at).unwrap();
                    } else if holder != "nowhere" {
                        there = at;
                    }
                }
                std::fs::write(root.join(".git/info/exclude"), "devflow.toml\n").unwrap();
                let refuse = || {
                    if diverged || holder != "nowhere" {
                        return refusal(root);
                    }
                    run_git(root, &["fetch", "-q", "origin"]);
                    stale_message_for(root)
                };
                if there != root {
                    std::fs::write(root.join("devflow.toml"), MINE).unwrap();
                    let message = refuse();
                    assert!(!message.contains(ASIDE), "{case}: {message}");
                }
                let file = there.join("devflow.toml");
                std::fs::write(&file, MINE).unwrap();

                let message = refuse();
                let kept_at = outside.path().join("kept.toml");
                let says_so = message.contains(ASIDE);
                if says_so && heeds {
                    std::fs::rename(&file, &kept_at).unwrap();
                }
                let named = message.split('`').skip(1).step_by(2);
                let mut commands: Vec<_> =
                    named.filter(|quoted| quoted.starts_with("git ")).collect();
                if holder == "nowhere" {
                    commands = vec![commands[number]];
                }
                for command in commands {
                    let at = if holder == "outside" { &there } else { root };
                    let out = run_copied(at, command);
                    assert!(out.status.success(), "{case}: {command}: {out:?}");
                }
                let kept = [&file, &kept_at]
                    .iter()
                    .any(|path| std::fs::read_to_string(path).is_ok_and(|text| text == MINE));
                let touches_no_file = number == 1;
                assert_eq!(kept, heeds || touches_no_file, "{case}: {message}");
                assert!(ensure_base_ref_current(root, "develop").is_ok(), "{case}");
            }
        }
    }

    /// #661 item 1: the rebase that the refusal of a diverged base names replays each commit of the
    /// base, so one that added a `devflow.toml` replaces an ignored one also when a later commit
    /// removed it and neither tip has any. The added file can be on a merged side branch, which git
    /// leaves out of a path's plain history. Control: with the words left out the same command
    /// loses the bytes. Second control: commits that never had the file are not named, and neither
    /// is a merge, which the refusal names where a worktree has the base, there or gone, and which
    /// replays nothing.
    #[test]
    fn the_rebase_of_start_does_not_replace_a_devflow_toml_through_an_older_commit() {
        const MINE: &str = "capture_retention = 7\n";
        const ASIDE: &str = "move `devflow.toml` out of the project's directory";
        for (history, held, heeds) in [
            ("linear", "nowhere", true),
            ("linear", "nowhere", false),
            ("side branch", "nowhere", true),
            ("side branch", "nowhere", false),
            ("never", "nowhere", true),
            ("linear", "root", true),
            ("side branch", "root", true),
            ("linear", "gone", true),
            ("side branch", "gone", true),
        ] {
            let case = format!("{history}, develop checked out: {held}, moved: {heeds}");
            let (remote, local) = currency_fixture();
            let root = local.path();
            advance_remote(remote.path(), "remote.txt");
            if history == "side branch" {
                run_git(root, &["checkout", "-q", "-b", "side"]);
            }
            if history != "never" {
                std::fs::write(root.join("devflow.toml"), "capture_retention = 3\n").unwrap();
                run_git(root, &["add", "devflow.toml"]);
                run_git(root, &["commit", "-q", "-m", "settings"]);
                run_git(root, &["rm", "-q", "devflow.toml"]);
                run_git(root, &["commit", "-q", "-m", "no settings"]);
            }
            if history == "side branch" {
                run_git(root, &["checkout", "-q", "develop"]);
                advance_remote(root, "local.txt");
                run_git(root, &["merge", "-q", "--no-edit", "side"]);
            } else {
                advance_remote(root, "local.txt");
            }
            if held != "root" {
                run_git(root, &["checkout", "-q", "-b", "other"]);
            }
            if held == "gone" {
                let at = root.join(".worktrees/phase-07");
                let to = at.to_str().unwrap();
                run_git(root, &["worktree", "add", "-q", to, "develop"]);
                std::fs::remove_dir_all(&at).unwrap();
            }
            std::fs::write(root.join(".git/info/exclude"), "devflow.toml\n").unwrap();
            let file = root.join("devflow.toml");
            std::fs::write(&file, MINE).unwrap();

            let message = refusal(root);
            let replays_one = history != "never" && held == "nowhere";
            assert_eq!(message.contains(ASIDE), replays_one, "{case}: {message}");
            let back =
                message.contains("; move it back afterwards, unless there is another one then)");
            assert_eq!(back, replays_one, "{case}: {message}");
            let elsewhere = tempfile::tempdir().unwrap();
            let kept_at = elsewhere.path().join("kept.toml");
            if replays_one && heeds {
                std::fs::rename(&file, &kept_at).unwrap();
            }
            let named = message.split('`').skip(1).step_by(2);
            let mut commands: Vec<_> = named.filter(|quoted| quoted.starts_with("git ")).collect();
            if held == "nowhere" {
                // The second one drops the base's commits instead.
                commands.truncate(1);
            }
            let rebases = commands.iter().any(|command| command.contains("rebase"));
            assert_eq!(rebases, held == "nowhere", "{case}: {message}");
            for command in commands {
                let out = run_copied(root, command);
                assert!(out.status.success(), "{case}: {command}: {out:?}");
            }
            let kept = [&file, &kept_at]
                .iter()
                .any(|path| std::fs::read_to_string(path).is_ok_and(|text| text == MINE));
            assert_eq!(kept, heeds, "{case}: {message}");
            assert!(ensure_base_ref_current(root, "develop").is_ok(), "{case}");
        }
    }

    /// #653: a base that another process moves after `start` compared it with origin's stays where
    /// that process put it, and `start` refuses. The refusal names no git command, since the ones
    /// for a base that is only behind could drop the new commit. Controls: a base that did not move
    /// is fast-forwarded, and to the commit that was compared, also when `origin/develop` was
    /// rewritten since: nothing has compared the base with the new one.
    #[test]
    fn a_base_that_moves_after_the_comparison_is_left_alone() {
        const BASE: &str = "refs/heads/develop";
        for moved_to in [
            "nowhere",
            "nowhere, origin's did",
            "a commit of its own",
            "a commit in its checkout",
            "an older commit",
            "deleted",
        ] {
            let (remote, local) = currency_fixture();
            let root = local.path();
            advance_remote(root, "both.txt");
            run_git(root, &["push", "-q", "origin", "develop:refs/heads/sent"]);
            run_git(remote.path(), &["merge", "-q", "--ff-only", "sent"]);
            advance_remote(remote.path(), "remote.txt");
            if moved_to != "a commit in its checkout" {
                run_git(root, &["checkout", "-q", "-b", "other"]);
            }
            let compared = base_ref_currency_to(&mut Vec::new(), root, "develop");
            assert_eq!(compared.0, BaseRefCurrency::Behind { count: 1 });
            let origin = tip_of(root, &Revision::origin_branch("develop"));

            match moved_to {
                "nowhere" => {}
                "nowhere, origin's did" => {
                    run_git(
                        root,
                        &["update-ref", "refs/remotes/origin/develop", "develop~1"],
                    );
                }
                "a commit of its own" => {
                    advance_remote(root, "late.txt");
                    run_git(root, &["update-ref", BASE, "HEAD"]);
                }
                "a commit in its checkout" => advance_remote(root, "late.txt"),
                "an older commit" => run_git(root, &["update-ref", BASE, "develop~1"]),
                _ => run_git(root, &["update-ref", "-d", BASE]),
            }
            let tip = || tip_of(root, &Revision::local_branch("develop"));
            let before = tip();
            let mut printed = Vec::new();
            let settled = settle_base_ref(&mut printed, root, "develop", compared);
            if moved_to.starts_with("nowhere") {
                assert!(settled.is_ok(), "{moved_to}: {settled:?}");
                assert_eq!(tip(), origin, "{moved_to}");
                continue;
            }
            let refusal = settled.expect_err(moved_to).to_string();
            assert_eq!(tip(), before, "{moved_to}: {refusal}");
            assert!(printed.is_empty(), "{moved_to}");
            assert!(
                refusal.contains("changed while") && !refusal.contains("`git "),
                "{moved_to}: {refusal}"
            );
            assert!(refusal.ends_with("with `--base develop`."), "{refusal}");
        }
    }

    /// #661: git writes through a base that is a symbolic ref, so an update would move the branch it
    /// points to, under a checkout too. `start` refuses, moves neither and names no git command,
    /// also when the pointer is made after the comparison. Control: once the base is a branch of its
    /// own, at the same commit, the same state is fast-forwarded and the other branch stays.
    #[test]
    fn a_base_that_points_to_another_branch_is_not_moved() {
        const BASE: &str = "refs/heads/develop";
        for (diverged, checked_out, late) in [
            (false, true, false),
            (false, true, true),
            (false, false, false),
            (false, false, true),
            (true, true, false),
        ] {
            let case = format!("diverged: {diverged}, checked out: {checked_out}, late: {late}");
            let (remote, local) = currency_fixture();
            let root = local.path();
            advance_remote(remote.path(), "remote.txt");
            if diverged {
                advance_remote(root, "local.txt");
            }
            run_git(root, &["checkout", "-q", "-b", "other"]);
            if !checked_out {
                run_git(root, &["checkout", "-q", "-b", "third"]);
            }
            let point = || run_git(root, &["symbolic-ref", BASE, "refs/heads/other"]);
            if !late {
                point();
            }
            let compared = base_ref_currency_to(&mut Vec::new(), root, "develop");
            if late {
                point();
            }
            let other = || commit_of(root, "refs/heads/other");
            let before = other();
            let settled = settle_base_ref(&mut Vec::new(), root, "develop", compared);
            let refusal = settled.expect_err(&case).to_string();
            assert_eq!(other(), before, "{case}: {refusal}");
            let kind = tracking_ref_kind(root, &Revision::local_branch("develop"));
            assert_eq!(kind, TrackingRef::PointsTo("refs/heads/other".to_string()));
            assert!(
                refusal.contains("only points to `refs/heads/other`")
                    && !refusal.contains("`git ")
                    && refusal.ends_with("with `--base develop`."),
                "{case}: {refusal}"
            );
            if !diverged {
                run_git(root, &["symbolic-ref", "-d", BASE]);
                run_git(root, &["update-ref", BASE, &before]);
                assert!(ensure_base_ref_current(root, "develop").is_ok(), "{case}");
                assert_eq!(commit_of(root, BASE), commit_of(root, "origin/develop"));
                assert_eq!(other(), before, "{case}");
            }
        }
    }

    /// WR-83 of #662: every refusal of a stale or diverged base ends on the command with that
    /// base, whatever goes before. A `--base`, or a `devflow.toml` that had to go, may be all that
    /// named it, for `develop` too, and a plain `start` then takes another one.
    #[test]
    fn the_command_to_run_again_keeps_the_base() {
        let place = BaseHolder::UnderRoot(PathBuf::from("."));
        for (base, word) in [
            ("develop", "develop"),
            ("trunk", "trunk"),
            ("wip;$x", "'wip;$x'"),
        ] {
            let remote = format!("origin/{base}");
            let end = format!(", then re-run `devflow start` with `--base {word}`.");
            for holder in [&place, &BaseHolder::Nowhere, &BaseHolder::Gone] {
                for aside in [None, Some("move it")] {
                    let stale = stale_base_message(base, &remote, 1, holder, aside);
                    assert!(stale.ends_with(&end), "{stale}");
                    let own_fetch = stale.contains("git fetch --no-tags --refmap= origin ");
                    assert_eq!(own_fetch, stale.contains("git fetch"), "{stale}");
                    let diverged = diverged_base_message(base, &remote, holder, aside);
                    assert!(diverged.ends_with(&end), "{diverged}");
                }
            }
        }
    }

    /// The refusal of a `develop` that is behind and that no worktree has, which `start` gives
    /// when its fast-forward failed.
    fn stale_message_for(root: &Path) -> String {
        let origin = Revision::origin_branch("develop");
        let (holder, aside) = crate::setup::place_to_join(root, "develop", &origin);
        assert_eq!(holder, BaseHolder::Nowhere);
        stale_base_message("develop", "origin/develop", 1, &holder, aside.as_deref())
    }

    /// Finding 4 of #659: git takes a branch named `@`, and reads that name as `HEAD` where it
    /// would switch to it. So for such a base each command of the stale and the diverged refusal
    /// is run while `topic`, which has a commit of its own, is checked out: `topic` and `HEAD`
    /// stay where they are, and where a command was named for it the base gets origin's commit.
    /// Control: the commands for any other base, with `@` in them, move `topic` or fail.
    #[test]
    fn the_currency_commands_for_a_base_named_at_move_only_that_base() {
        const AT: &str = "refs/heads/@";
        for (diverged, holder) in [
            (false, "nowhere"),
            (true, "nowhere"),
            (false, "below"),
            (true, "below"),
            (false, "gone"),
            (true, "gone"),
        ] {
            let case = format!("diverged: {diverged}, held {holder}");
            let fixture = || {
                let (remote, local) = currency_fixture();
                let root = local.path();
                run_git(root, &["update-ref", AT, "develop"]);
                advance_remote(remote.path(), "remote.txt");
                run_git(remote.path(), &["update-ref", AT, "develop"]);
                if diverged {
                    advance_remote(root, "local.txt");
                    run_git(root, &["update-ref", AT, "develop"]);
                }
                run_git(root, &["checkout", "-q", "-b", "topic"]);
                advance_remote(root, "topic.txt");
                if holder != "nowhere" {
                    let at = root.join(".worktrees/at");
                    run_git(root, &["worktree", "add", "-q", at.to_str().unwrap(), "@"]);
                    if holder == "gone" {
                        std::fs::remove_dir_all(at).unwrap();
                    }
                }
                run_git(root, &["fetch", "-q", "origin"]);
                (remote, local)
            };
            let (remote, local) = fixture();
            let root = local.path();
            let stands = |root: &Path| {
                let head = named_ref(root, "HEAD");
                (
                    commit_of(root, "refs/heads/topic"),
                    commit_of(root, "HEAD"),
                    head,
                )
            };
            let before = stands(root);

            let origin = Revision::origin_branch("@");
            let (held, aside) = crate::setup::place_to_join(root, "@", &origin);
            let message = if diverged {
                diverged_base_message("@", "origin/@", &held, aside.as_deref())
            } else {
                stale_base_message("@", "origin/@", 1, &held, aside.as_deref())
            };
            let named = message.split('`').skip(1).step_by(2);
            let commands: Vec<_> = named.filter(|quoted| quoted.starts_with("git ")).collect();
            for command in &commands {
                let out = run_copied(root, command);
                assert!(out.status.success(), "{case}: {command}: {out:?}");
                assert_eq!(stands(root), before, "{case}: `topic` moved by: {command}");
            }
            let tip = commit_of(remote.path(), AT);
            let has_tip = devflow_core::test_support::git_command(root)
                .args(["merge-base", "--is-ancestor", &tip, AT])
                .status();
            assert!(has_tip.unwrap().success(), "{case}: {message}");
            if diverged && holder != "below" {
                assert!(message.contains("disposable"), "{case}: {message}");
                assert!(message.contains("as `HEAD`"), "{case}: {message}");
            }

            // Control: what a base with any other name gets.
            if holder == "below" {
                continue;
            }
            let (_remote, local) = fixture();
            let root = local.path();
            let before = stands(root);
            let then = if diverged {
                "git rebase 'refs/remotes/origin/@'"
            } else {
                "git merge --ff-only 'refs/remotes/origin/@'"
            };
            run_git(root, &["worktree", "prune"]);
            let out = run_copied(root, &format!("git checkout '@' && {then}"));
            assert!(
                !out.status.success() || stands(root) != before,
                "{case}: control: {out:?}"
            );
        }
    }

    /// The full name of the ref that `HEAD` or another symbolic ref is.
    fn named_ref(root: &Path, name: &str) -> String {
        let out = devflow_core::test_support::git_command(root)
            .args(["symbolic-ref", name])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    /// IN-02 (#655): the git commands the refusals and `cleanup` and `discard` print hold a
    /// base name git accepts and `sh` does not read as one word in quotes. Control: a plain
    /// name is printed as it is, but for the refspec, whose own characters need them.
    #[test]
    fn copied_git_commands_quote_the_base_name() {
        let dir = tempfile::tempdir().unwrap();
        crate::test_support::init_repo(dir.path());
        let commands = |base: &str| {
            let remote = format!("origin/{base}");
            // The first refusal names a command only for a branch this clone has from origin.
            let tracking = Revision::origin_branch(base);
            let tracked = ["update-ref", tracking.as_str(), "refs/heads/develop"];
            run_git(dir.path(), &tracked);
            [
                crate::commands::ensure_base_is_a_local_branch(dir.path(), base, "a test")
                    .unwrap_err()
                    .to_string(),
                stale_base_message(base, &remote, 2, &BaseHolder::Nowhere, None),
                stale_base_message(base, &remote, 2, &BaseHolder::Elsewhere, None),
                diverged_base_message(base, &remote, &BaseHolder::Nowhere, None),
                diverged_base_message(base, &remote, &BaseHolder::Elsewhere, None),
                crate::commands::recreate_base(base),
            ]
            .join("\n")
            .split('`')
            .skip(1)
            .step_by(2)
            .filter(|quoted| quoted.starts_with("git "))
            .map(str::to_string)
            .collect::<Vec<_>>()
        };
        let (plain, special) = (commands("trunk"), commands("wip;$x"));
        assert_eq!(plain.len(), 7, "{plain:?}");
        const REFSPEC: &str = "+refs/heads/trunk:refs/remotes/origin/trunk";
        for (plain, special) in plain.iter().zip(&special) {
            let plain = plain.replace(&format!("'{REFSPEC}'"), "SPEC");
            assert!(!plain.contains('\''), "control: {plain}");
            let quoted = plain
                .replace("refs/remotes/origin/trunk", "FULL")
                .replace("trunk", "'wip;$x'")
                .replace("FULL", "'refs/remotes/origin/wip;$x'")
                .replace("SPEC", &format!("'{}'", REFSPEC.replace("trunk", "wip;$x")));
            assert_eq!(special, &quoted);
        }
    }

    /// Every word [`shell_word`] writes is read back by `sh` as the one word it was given.
    #[test]
    fn shell_word_reads_back_as_the_same_word() {
        use proptest::prelude::*;
        let dir = tempfile::tempdir().unwrap();
        let config = proptest::test_runner::Config {
            failure_persistence: None,
            ..proptest::test_runner::Config::with_cases(128)
        };
        proptest!(config, |(word in prop_oneof!["[ -~]{0,12}", "[^\0]{0,12}"])| {
            let out = run_copied(dir.path(), &format!("printf '<%s>' {}", shell_word(&word)));
            prop_assert_eq!(String::from_utf8_lossy(&out.stdout), format!("<{word}>"));
        });
    }

    // -----------------------------------------------------------------
    // D-07 (35.1-03): the unattended-launch check.
    //
    // Every refusing test below carries its PASSING counterpart inside the
    // same function, reached by changing exactly one thing. A test that only
    // ever asserts `Err` cannot tell a working condition from a fixture that
    // was broken for an unrelated reason.
    // -----------------------------------------------------------------

    /// The GSD config shape a real project has, reduced to the keys that
    /// matter here. `set_auto_chain_active` must find somewhere to put the
    /// flag, so a parsing object is the whole requirement.
    const VIABLE_GSD_CONFIG: &str = "{\n  \"workflow\": {\n    \"auto_advance\": false\n  }\n}\n";

    fn write_gsd_config(root: &Path, contents: &str) {
        let dir = root.join(".planning");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), contents).unwrap();
    }

    /// A plan file for `phase`, written where `verify::phase_plan_files` looks.
    fn write_plan_for_phase(root: &Path, phase: PhaseId, body: &str) {
        let padded = phase.padded();
        let dir = root
            .join(".planning/phases")
            .join(format!("{padded}-probe"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{padded}-01-PLAN.md")), body).unwrap();
    }

    /// A wholly VIABLE fixture: a parsing GSD config, Claude (the stream shape),
    /// and a plan declaring only an ordinary blocking checkpoint.
    /// Every test below starts from this and breaks exactly one thing, so a
    /// refusal is attributable to the condition under test.
    fn viable_unattended_fixture(phase: PhaseId) -> (tempfile::TempDir, State) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        write_gsd_config(&root, VIABLE_GSD_CONFIG);
        write_plan_for_phase(
            &root,
            phase,
            "---\nphase: probe\n---\n\n<task type=\"checkpoint:human-verify\" gate=\"blocking\">\n</task>\n",
        );
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root);
        state.stage = Stage::Code;
        (dir, state)
    }

    /// D-07 scope: Plan (the first stage) and Code only. Stages named explicitly
    /// rather than iterated, so adding a `Stage` variant surfaces here as a
    /// compile-time prompt to decide rather than as a silently-widened set.
    #[test]
    fn unattended_check_does_not_apply_outside_plan_and_code() {
        assert!(unattended_launch_check_applies(Stage::Plan));
        assert!(unattended_launch_check_applies(Stage::Code));
        assert!(!unattended_launch_check_applies(Stage::Validate));

        // A wholly NOT-viable fixture parked at a non-applicable stage still
        // passes — the early return is what is being measured, so the fixture
        // is deliberately one that would otherwise refuse twice over.
        let dir = tempfile::tempdir().unwrap();
        let mut state = State::new(
            PhaseId::new(80),
            AgentKind::Codex,
            Mode::Auto,
            dir.path().to_path_buf(),
        );
        state.stage = Stage::Validate;
        assert!(
            preflight_unattended_launch_check(dir.path(), &state).is_ok(),
            "Validate must return before evaluating any condition"
        );
        state.stage = Stage::Code;
        assert!(
            preflight_unattended_launch_check(dir.path(), &state).is_err(),
            "opposite-result case: the SAME fixture at an applicable stage must refuse — \
             without this, the assertions above would also pass for a check that never \
             refuses anything"
        );
    }

    /// D-08: the report prints in BOTH modes, and is asserted on the bytes the
    /// check actually emitted rather than on a re-derivation of them.
    #[test]
    fn unattended_check_reports_every_condition_in_both_modes() {
        let (dir, mut state) = viable_unattended_fixture(PhaseId::new(81));
        // One condition failing, one holding.
        write_gsd_config(dir.path(), "{ this is not json");

        let mut auto_report = Vec::new();
        let auto = unattended_launch_check_reporting_to(dir.path(), &state, &mut auto_report);
        let auto_report = String::from_utf8(auto_report).unwrap();

        state.mode = Mode::Supervise;
        let mut supervise_report = Vec::new();
        let supervise =
            unattended_launch_check_reporting_to(dir.path(), &state, &mut supervise_report);
        let supervise_report = String::from_utf8(supervise_report).unwrap();

        assert!(auto.is_err(), "auto must refuse the failing condition");
        assert!(supervise.is_ok(), "D-08: supervise reports and proceeds");

        for report in [&auto_report, &supervise_report] {
            assert!(
                report.contains("unattended-launch prerequisites"),
                "header missing from {report}"
            );
            assert!(
                report.contains("GSD config can hold the chain flag"),
                "{report}"
            );
            assert!(
                report.contains("no plan declares a human-only checkpoint"),
                "{report}"
            );
            assert_eq!(
                report.lines().count(),
                3,
                "one header plus exactly two condition lines: {report}"
            );
        }
        assert!(
            auto_report.contains("mode auto") && supervise_report.contains("mode supervise"),
            "the reports must differ in the one field that differs, or they are not \
             evidence that both modes were exercised"
        );
    }

    /// C1, NOT-viable fixture 1 of 2. An absent GSD config refuses; creating a
    /// valid one — the single change between the two halves — passes. Without
    /// the second half, an `Err` here could equally mean the fixture was broken
    /// in some way that has nothing to do with the config.
    #[test]
    fn unattended_check_refuses_when_the_gsd_config_is_absent() {
        let (dir, state) = viable_unattended_fixture(PhaseId::new(83));
        let config = dir.path().join(".planning/config.json");
        std::fs::remove_file(&config).unwrap();

        let err = preflight_unattended_launch_check(dir.path(), &state).unwrap_err();
        assert!(err.contains("GSD config can hold the chain flag"), "{err}");
        assert!(err.contains("DOES NOT HOLD"), "{err}");

        std::fs::write(&config, VIABLE_GSD_CONFIG).unwrap();
        assert!(
            preflight_unattended_launch_check(dir.path(), &state).is_ok(),
            "restoring the config — the ONLY change — must make the same fixture pass"
        );
    }

    /// 56 D-10: the runner reads its worktree, so a config that only the primary checkout
    /// has does not pass, and neither does one that does not parse. Both refusals name the
    /// recorded base and `devflow init`, for a `resume`. A state with no recorded base names
    /// none.
    #[test]
    fn the_runner_check_reads_the_worktree_and_not_the_primary_checkout() {
        let phase = PhaseId::new(5610);
        let (primary, _) = viable_unattended_fixture(phase);
        let (worktree, mut state) = viable_unattended_fixture(phase);
        state.project_root = primary.path().to_path_buf();
        state.worktree_path = Some(worktree.path().to_path_buf());
        state.base_branch = Some("trunk".to_string());
        let check = |state: &State| preflight_unattended_launch_check(primary.path(), state);
        assert!(check(&state).is_ok(), "control: {:?}", check(&state));

        let config = worktree.path().join(".planning/config.json");
        std::fs::remove_file(&config).unwrap();
        let missing = check(&state).expect_err("the primary checkout's config was read");
        std::fs::write(&config, "{ this is not json").unwrap();
        let malformed = check(&state).expect_err("a malformed config passed");
        for refusal in [&missing, &malformed] {
            assert!(
                refusal.contains("`trunk`") && refusal.contains("`devflow init`"),
                "the refusal does not name the recorded base and the fix: {refusal}"
            );
        }
        state.base_branch = None;
        let unrecorded = check(&state).unwrap_err();
        assert!(
            unrecorded.contains("`devflow init`") && !unrecorded.contains("forked from"),
            "the refusal names a base the state does not record: {unrecorded}"
        );

        std::fs::write(&config, VIABLE_GSD_CONFIG).unwrap();
        assert!(check(&state).is_ok(), "restored: {:?}", check(&state));
    }

    /// 56 Open Question 2: only `start` asks for a JSON object. The runner's check accepts
    /// any JSON value, as before.
    #[test]
    fn the_runner_check_still_accepts_any_json_value() {
        let (dir, state) = viable_unattended_fixture(PhaseId::new(5611));
        for text in ["[]", "1", "null", "\"x\"", "{}"] {
            write_gsd_config(dir.path(), text);
            let checked = preflight_unattended_launch_check(dir.path(), &state);
            assert!(checked.is_ok(), "{text}: {checked:?}");
        }
    }

    /// C1, and the observability of the three-state design. A malformed config
    /// is COULD NOT BE DETERMINED, not DOES NOT HOLD: unreadable and absent are
    /// different facts and the operator's next action differs. If the two
    /// collapsed to one label, the fourth `ConditionState` variant and the
    /// distinction it encodes would be unobservable from outside the module.
    #[test]
    fn unattended_check_refuses_when_the_gsd_config_is_malformed() {
        let (dir, state) = viable_unattended_fixture(PhaseId::new(84));
        let config = dir.path().join(".planning/config.json");
        std::fs::write(&config, "{ this is not json").unwrap();

        let err = preflight_unattended_launch_check(dir.path(), &state).unwrap_err();
        assert!(
            err.contains("COULD NOT BE DETERMINED"),
            "a malformed config is undetermined, not does-not-hold: {err}"
        );
        assert!(
            !err.contains("DOES NOT HOLD"),
            "the absent-file label must not be reused for an unreadable file: {err}"
        );

        std::fs::write(&config, VIABLE_GSD_CONFIG).unwrap();
        assert!(
            preflight_unattended_launch_check(dir.path(), &state).is_ok(),
            "valid JSON — the ONLY change — must make the same fixture pass"
        );
    }

    /// C3, NOT-viable fixture 2 of 2. The two halves differ only in the plan's
    /// gate value, which is what proves the check DISCRIMINATES between the
    /// checkpoint class phase 35.1 makes auto-approvable and the class no mode
    /// can approve — rather than refusing any phase that plans a checkpoint.
    #[test]
    fn unattended_check_refuses_a_phase_whose_plan_declares_a_human_only_checkpoint() {
        let phase = PhaseId::new(86);
        let (dir, state) = viable_unattended_fixture(phase);
        write_plan_for_phase(
            dir.path(),
            phase,
            "---\nphase: probe\n---\n\n<task type=\"checkpoint:human-verify\" gate=\"blocking-human\">\n</task>\n",
        );
        // GSD lists the plan as still to run, so the refusal is rule 6's
        // DoesNotHold and not a failed plan read.
        let stub = GsdStub::answering(dir.path(), &[]);
        stub.script_init_execute_phase(&init_reply_listing(&[&plan_file_for_phase(phase)]));

        let err = preflight_unattended_launch_check(dir.path(), &state).unwrap_err();
        assert!(err.contains("DOES NOT HOLD"), "{err}");
        assert!(
            err.contains("no plan declares a human-only checkpoint"),
            "{err}"
        );
        assert!(err.contains("rule 6"), "{err}");

        write_plan_for_phase(
            dir.path(),
            phase,
            "---\nphase: probe\n---\n\n<task type=\"checkpoint:human-verify\" gate=\"blocking\">\n</task>\n",
        );
        assert!(
            preflight_unattended_launch_check(dir.path(), &state).is_ok(),
            "the ordinary blocking gate — the ONLY change — is exactly what this \
             phase makes auto-approvable and must pass"
        );
    }

    /// The plan file [`write_plan_for_phase`] writes for `phase`.
    fn plan_file_for_phase(phase: PhaseId) -> String {
        format!("{}-01-PLAN.md", phase.padded())
    }

    /// GSD's `init.execute-phase` reply for a found phase listing `incomplete`.
    fn init_reply_listing(incomplete: &[&str]) -> String {
        let listed = serde_json::to_string(incomplete).unwrap();
        format!(
            r#"{{"phase_found":true,"phase_dir":"p","plans":{listed},"summaries":[],"incomplete_plans":{listed},"incomplete_count":{}}}"#,
            incomplete.len()
        )
    }

    /// A phase whose fixture plan declares a `blocking-human` gate.
    fn blocking_human_fixture(phase: PhaseId) -> (tempfile::TempDir, State) {
        let (dir, state) = viable_unattended_fixture(phase);
        write_plan_for_phase(
            dir.path(),
            phase,
            "---\nphase: probe\n---\n\n<task type=\"checkpoint:human-verify\" gate=\"blocking-human\">\n</task>\n",
        );
        (dir, state)
    }

    /// #432: once GSD counts the human-only plan as executed (the operator
    /// handled its checkpoint and it was summarized), a relaunch is not refused.
    #[test]
    fn a_summarized_blocking_human_plan_does_not_refuse_an_unattended_launch() {
        let (dir, state) = blocking_human_fixture(PhaseId::new(89));
        let stub = GsdStub::answering(dir.path(), &[]);
        stub.script_init_execute_phase(&init_reply_listing(&[]));

        let result = preflight_unattended_launch_check(dir.path(), &state);
        assert!(
            result.is_ok(),
            "a human-only plan GSD counts as executed must not refuse: {result:?}"
        );
    }

    /// Rule 6 follows what GSD's execute-phase dispatches: it reruns a plan
    /// whose SUMMARY is `status: blocked` (phase-plan-index counts it as
    /// incomplete, although `init.execute-phase` does not list it), so that
    /// human-only plan still refuses an unattended launch (#506).
    #[test]
    fn a_blocking_human_plan_with_a_blocked_summary_still_refuses_an_unattended_launch() {
        let phase = PhaseId::new(88);
        let (dir, state) = blocking_human_fixture(phase);
        let summary = format!("{}-01-SUMMARY.md", phase.padded());
        std::fs::create_dir_all(dir.path().join("p")).unwrap();
        std::fs::write(
            dir.path().join("p").join(&summary),
            "---\nstatus: blocked\n---\n",
        )
        .unwrap();
        let stub = GsdStub::answering(dir.path(), &[]);
        stub.script_init_execute_phase(
            &serde_json::json!({
                "phase_found": true, "phase_dir": "p", "plans": [plan_file_for_phase(phase)],
                "summaries": [summary], "incomplete_plans": [], "incomplete_count": 0
            })
            .to_string(),
        );

        let err = preflight_unattended_launch_check(dir.path(), &state).unwrap_err();
        assert!(err.contains("no mode auto-approves"), "{err}");
        assert!(err.contains("rule 6"), "{err}");
    }

    /// gsd-core 1.24.0's phase-plan-index counts a plan summarized when any
    /// listed candidate SUMMARY is not blocked, so execute-phase does not rerun
    /// a plan with a complete and a blocked SUMMARY; rule 6 does not refuse it.
    /// GSD lists the blocked SUMMARY first here (#519 IN-a).
    #[test]
    fn a_blocking_human_plan_with_a_complete_and_a_blocked_summary_does_not_refuse() {
        let phase = PhaseId::new(87);
        let (dir, state) = blocking_human_fixture(phase);
        let blocked = format!("{}-01-SUMMARY.md", phase.padded());
        let complete = format!("{}-01-PLAN-SUMMARY.md", phase.padded());
        std::fs::create_dir_all(dir.path().join("p")).unwrap();
        std::fs::write(
            dir.path().join("p").join(&blocked),
            "---\nstatus: blocked\n---\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("p").join(&complete),
            "---\nstatus: complete\n---\n",
        )
        .unwrap();
        let stub = GsdStub::answering(dir.path(), &[]);
        stub.script_init_execute_phase(
            &serde_json::json!({
                "phase_found": true, "phase_dir": "p", "plans": [plan_file_for_phase(phase)],
                "summaries": [blocked, complete], "incomplete_plans": [], "incomplete_count": 0
            })
            .to_string(),
        );

        let result = preflight_unattended_launch_check(dir.path(), &state);
        assert!(
            result.is_ok(),
            "a plan with a complete candidate SUMMARY is summarized for GSD: {result:?}"
        );
    }

    /// Rule 6's pass control: a human-only plan whose SUMMARY is `status:
    /// complete` or `status: halted` is executed for GSD and does not refuse
    /// (#519 IN-b).
    #[test]
    fn a_blocking_human_plan_with_a_complete_or_halted_summary_does_not_refuse() {
        for status in ["complete", "halted"] {
            let phase = PhaseId::new(86);
            let (dir, state) = blocking_human_fixture(phase);
            let summary = format!("{}-01-SUMMARY.md", phase.padded());
            std::fs::create_dir_all(dir.path().join("p")).unwrap();
            std::fs::write(
                dir.path().join("p").join(&summary),
                format!("---\nstatus: {status}\n---\n"),
            )
            .unwrap();
            let stub = GsdStub::answering(dir.path(), &[]);
            stub.script_init_execute_phase(
                &serde_json::json!({
                    "phase_found": true, "phase_dir": "p", "plans": [plan_file_for_phase(phase)],
                    "summaries": [summary], "incomplete_plans": [], "incomplete_count": 0
                })
                .to_string(),
            );

            let result = preflight_unattended_launch_check(dir.path(), &state);
            assert!(
                result.is_ok(),
                "a human-only plan whose SUMMARY is `status: {status}` must not refuse: {result:?}"
            );
        }
    }

    /// #432 must-trip: the same plan still listed as incomplete refuses.
    #[test]
    fn an_unsummarized_blocking_human_plan_still_refuses() {
        let phase = PhaseId::new(90);
        let (dir, state) = blocking_human_fixture(phase);
        let stub = GsdStub::answering(dir.path(), &[]);
        stub.script_init_execute_phase(&init_reply_listing(&[&plan_file_for_phase(phase)]));

        let err = preflight_unattended_launch_check(dir.path(), &state).unwrap_err();
        assert!(err.contains("no mode auto-approves"), "{err}");
        assert!(err.contains("rule 6"), "{err}");
    }

    /// A plan read that fails (no launcher) or answers without the keys
    /// (`{}`) over a human-only plan is undetermined, never a pass.
    #[test]
    fn a_failed_plan_read_over_a_blocking_human_plan_is_undetermined() {
        let (dir, state) = blocking_human_fixture(PhaseId::new(91));
        let no_stub = preflight_unattended_launch_check(dir.path(), &state).unwrap_err();

        let stub = GsdStub::answering(dir.path(), &[]);
        stub.script_init_execute_phase("{}");
        let empty_reply = preflight_unattended_launch_check(dir.path(), &state).unwrap_err();

        for err in [&no_stub, &empty_reply] {
            assert!(err.contains("COULD NOT BE DETERMINED"), "{err}");
            assert!(err.contains("rule 6"), "{err}");
            assert!(err.contains("init.execute-phase"), "{err}");
        }
    }

    /// No human-only plan means no GSD plan read: the stub's `{}` reply would
    /// fail any read that happened, so a pass proves none did.
    #[test]
    fn a_phase_without_human_only_plans_makes_no_gsd_plan_read() {
        let (dir, state) = viable_unattended_fixture(PhaseId::new(92));
        let stub = GsdStub::answering(dir.path(), &[]);
        stub.script_init_execute_phase("{}");

        let result = preflight_unattended_launch_check(dir.path(), &state);
        assert!(
            result.is_ok(),
            "no human-only plan, so no plan read: {result:?}"
        );
    }

    /// Without this, "refuse on anything that is not a definite pass" would
    /// refuse every launch made before the phase was planned, and the check
    /// would be unusable at the stage where refusing is cheapest.
    #[test]
    fn unattended_check_treats_an_unplanned_phase_as_pending_at_plan_and_undetermined_at_code() {
        let phase = PhaseId::new(87);
        let (dir, mut state) = viable_unattended_fixture(phase);
        std::fs::remove_dir_all(dir.path().join(".planning/phases")).unwrap();

        state.stage = Stage::Plan;
        assert!(
            preflight_unattended_launch_check(dir.path(), &state).is_ok(),
            "an unplanned phase at Plan is pending, not failing"
        );

        state.stage = Stage::Code;
        let err = preflight_unattended_launch_check(dir.path(), &state).unwrap_err();
        assert!(
            err.contains("COULD NOT BE DETERMINED"),
            "by Code the plans should exist; their absence is an anomaly, not a pass: {err}"
        );
    }

    /// D-08. The two halves differ by EXACTLY one field assignment, which is
    /// what makes this a control rather than two unrelated cases. The fixture
    /// is the most comprehensively NOT-viable one available: both
    /// conditions refuse.
    #[test]
    fn unattended_check_reports_but_does_not_refuse_in_supervise_mode() {
        let phase = PhaseId::new(88);
        let (dir, mut state) = viable_unattended_fixture(phase);
        std::fs::remove_file(dir.path().join(".planning/config.json")).unwrap();
        std::fs::remove_dir_all(dir.path().join(".planning/phases")).unwrap();

        let err = preflight_unattended_launch_check(dir.path(), &state).unwrap_err();
        assert!(err.contains("GSD config can hold the chain flag"), "{err}");
        assert!(
            err.contains("no plan declares a human-only checkpoint"),
            "{err}"
        );

        state.mode = Mode::Supervise; // the one and only change
        assert!(
            preflight_unattended_launch_check(dir.path(), &state).is_ok(),
            "D-08: an operator rehearsing viability must not be blocked out of a \
             supervised run by the rehearsal"
        );
    }

    /// CR-01's property, extended to this check: an earlier failing check must
    /// not hide this one. That is what makes `run_preflight`'s `Advance` arm
    /// safe to skip the re-check — the human approving the gate has already
    /// been shown every applicable reason.
    ///
    /// The fixture fails BOTH: a driver declaring Plan `RequiresExistingArtifact`
    /// with no CONTEXT.md on develop trips `preflight_interactivity_check_with`,
    /// and a malformed GSD config trips this check's C1.
    #[test]
    fn generic_preflight_checks_surfaces_the_unattended_reason_alongside_an_earlier_failure() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        write_gsd_config(root, "{ this is not json");

        let phase = PhaseId::new(90);
        write_plan_for_phase(
            root,
            phase,
            "---\nphase: probe\n---\n\n<task type=\"auto\">\n</task>\n",
        );
        let mut state = State::new(phase, AgentKind::Codex, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Plan;

        let err = generic_preflight_checks_with(root, &state, &PlanNeedsContext).unwrap_err();
        assert!(
            err.contains("cannot run the plan stage headlessly"),
            "the interactivity reason must survive aggregation: {err}"
        );
        assert!(
            err.contains("GSD config can hold the chain flag"),
            "the unattended reason must survive aggregation: {err}"
        );

        // The unattended reason is ordered ahead of interactivity precisely so
        // the display cut cannot elide it (see the placement comment in
        // `generic_preflight_checks`).
        let shown = crate::pipeline_outcomes::render_gate_context(
            &err,
            crate::commands::GATE_CONTEXT_DISPLAY_CHARS,
        );
        assert!(
            shown.contains("GSD config can hold the chain flag"),
            "{shown}"
        );
    }

    /// T-35.1-16: no reason may embed the absolute config path. The refusal
    /// string reaches a persisted gate file and the operator's notification.
    #[test]
    fn unattended_refusal_reason_contains_no_absolute_path() {
        let (dir, state) = viable_unattended_fixture(PhaseId::new(82));
        std::fs::remove_file(dir.path().join(".planning/config.json")).unwrap();
        let fixture_root = dir.path().to_string_lossy().into_owned();

        let err = preflight_unattended_launch_check(dir.path(), &state).unwrap_err();
        assert!(!err.contains(&fixture_root), "{err}");
        assert!(!err.contains("/home/"), "{err}");
        assert!(!err.contains("/Users/"), "{err}");
        assert!(!err.contains("/tmp/"), "{err}");
    }

    /// #393: an auto run by `agent` passes the unattended check, whose report
    /// holds the header and exactly the two condition rows.
    fn assert_unattended_check_admits(agent: AgentKind) {
        let (dir, mut state) = viable_unattended_fixture(PhaseId::new(91));
        state.agent = agent;
        let mut report = Vec::new();
        let checked = unattended_launch_check_reporting_to(dir.path(), &state, &mut report);
        let report = String::from_utf8(report).unwrap();
        assert!(
            checked.is_ok(),
            "an auto run by {agent} is refused: {checked:?}\n{report}"
        );
        assert_eq!(
            report.lines().count(),
            3,
            "one header plus exactly two condition lines: {report}"
        );
    }

    /// #393: pi runs a Code stage on the capture shape, which engages the
    /// chain-flag guard, so an auto run by pi passes the unattended check.
    #[test]
    fn unattended_check_admits_pi_in_auto_mode() {
        assert_unattended_check_admits(AgentKind::Pi);
    }

    /// #393: the same as [`unattended_check_admits_pi_in_auto_mode`] for codex.
    #[test]
    fn unattended_check_admits_codex_in_auto_mode() {
        assert_unattended_check_admits(AgentKind::Codex);
    }

    /// A `pi` stub that answers `pi auth check` ready, as [`PiDriver::health`]
    /// requires, and `pi list` empty.
    ///
    /// [`PiDriver::health`]: devflow_core::agents::pi::PiDriver
    const PI_READY_STUB: &str = "#!/bin/sh\ncase \"$1\" in\n  auth) printf '%s\\n' '{\"status\":\"ready\"}'; exit 0 ;;\nesac\nexit 0\n";

    /// A PATH dir holding git, sh and a ready `pi` stub.
    fn path_dir_with_a_ready_pi() -> tempfile::TempDir {
        let dir = agent_free_dir_with_agent_stub("pi");
        devflow_core::test_support::write_executable(&dir.path().join("pi"), PI_READY_STUB);
        dir
    }

    /// A `pi` stub whose `pi auth check` hangs (60 s) and every other call exits 0,
    /// with `sleep` linked beside it: the bounded probe (#287) must time it out.
    const PI_HUNG_STUB: &str =
        "#!/bin/sh\ncase \"$1\" in\n  auth) exec sleep 60 ;;\nesac\nexit 0\n";

    /// A PATH dir holding git, sh, `sleep` and a `pi` whose health check hangs.
    fn path_dir_with_a_hung_pi() -> tempfile::TempDir {
        let dir = agent_free_dir_with_agent_stub("pi");
        devflow_core::test_support::write_executable(&dir.path().join("pi"), PI_HUNG_STUB);
        let real_sleep = ["/usr/bin/sleep", "/bin/sleep"]
            .into_iter()
            .map(Path::new)
            .find(|path| path.is_file())
            .expect("sleep must exist to run this test");
        std::os::unix::fs::symlink(real_sleep, dir.path().join("sleep")).unwrap();
        dir
    }

    /// D-17 (#287): a rotation member whose health check hangs is refused within the
    /// probe bound and named as a timeout, not as `is not ready`, and the refusal
    /// carries the timed-out member so `resume` can record it. 10 s is plan 55-04's
    /// 5 s bound plus margin.
    #[test]
    fn a_hung_rotation_member_is_refused_as_a_timeout() {
        const NAME: &str = "preflight::tests::a_hung_rotation_member_is_refused_as_a_timeout";
        enter_path_isolated_child!(NAME, path_dir_with_a_hung_pi());
        let dir = tempfile::tempdir().unwrap();
        let state = State::new(
            PhaseId::new(5808),
            AgentKind::Claude,
            Mode::Supervise,
            dir.path().to_path_buf(),
        );

        let started = std::time::Instant::now();
        let refusal = validate_fallback_rotation(&state, &[AgentKind::Pi], RotationSource::Flag)
            .expect_err("a hung member is refused");
        let took = started.elapsed();

        assert!(
            took < Duration::from_secs(10),
            "the refusal came within the bound plus margin: {took:?}"
        );
        assert_eq!(refusal.timed_out, Some(AgentKind::Pi), "{refusal}");
        let message = refusal.to_string();
        assert!(message.contains("--fallback-agent pi"), "{message}");
        assert!(
            message.contains(agents::HEALTH_CHECK_TIMED_OUT),
            "named as a timeout: {message}"
        );
        assert!(
            !message.contains("is not ready"),
            "a timeout is not `is not ready`: {message}"
        );
    }

    /// D-17 (#287): a health check that times out in the launch preflight emits its
    /// own `agent_health_check_timed_out` event (`during: preflight`) naming the agent
    /// and the stage, then takes the existing refusal path: the preflight gate, here
    /// answered with abort.
    #[test]
    fn a_hung_health_check_in_preflight_emits_its_own_event() {
        const NAME: &str = "preflight::tests::a_hung_health_check_in_preflight_emits_its_own_event";
        enter_path_isolated_child!(NAME, path_dir_with_a_hung_pi());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let phase = PhaseId::new(5809);
        let mut state = State::new(phase, AgentKind::Pi, Mode::Supervise, root.to_path_buf());
        state.stage = Stage::Validate;
        workflow::save_state(&state).unwrap();
        preanswer_gate(
            root,
            phase,
            Stage::Validate,
            &serde_json::from_str(
                r#"{"approved":false,"abort":true,"note":"abort: test cleanup","responded_by":"test"}"#,
            )
            .unwrap(),
        );

        let driver = agents::driver_for(AgentKind::Pi);
        let outcome = run_preflight(root, &mut state, driver.as_ref()).unwrap();

        assert_eq!(outcome, PreflightOutcome::Stop, "the abort ends the launch");
        let events: Vec<serde_json::Value> =
            std::fs::read_to_string(devflow_core::events::events_path(root))
                .unwrap()
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .collect();
        let named = |name: &str| -> Vec<&serde_json::Value> {
            events
                .iter()
                .filter(|event| event["event"] == name)
                .collect()
        };
        let timed_out = named("agent_health_check_timed_out");
        assert_eq!(timed_out.len(), 1, "one timeout event: {events:?}");
        assert_eq!(timed_out[0]["stage"], "validate", "{}", timed_out[0]);
        assert_eq!(timed_out[0]["agent"], "pi", "{}", timed_out[0]);
        assert_eq!(timed_out[0]["during"], "preflight", "{}", timed_out[0]);
        let fired = named("gate_fired");
        assert_eq!(fired.len(), 1, "the preflight gate opened: {events:?}");
        assert!(
            fired[0]["context"]
                .as_str()
                .is_some_and(|context| context.contains(agents::HEALTH_CHECK_TIMED_OUT)),
            "the gate names the timeout: {}",
            fired[0]
        );
        let position = |name: &str| {
            events
                .iter()
                .position(|event| event["event"] == name)
                .unwrap()
        };
        assert!(
            position("agent_health_check_timed_out") < position("gate_fired"),
            "the timeout is recorded before the refusal path: {events:?}"
        );
    }

    /// The fallback check for a claude auto run with `fallback`.
    fn auto_fallback_check(fallback: AgentKind) -> Result<(), CliError> {
        let dir = tempfile::tempdir().unwrap();
        let state = State::new(
            PhaseId::new(92),
            AgentKind::Claude,
            Mode::Auto,
            dir.path().to_path_buf(),
        );
        validate_fallback_agent(&state, fallback).map_err(CliError::from)
    }

    /// FAIL-01 (D-02): a rotation that lists an agent twice is refused naming it, and
    /// one that names the run's own agent is refused naming that agent, both before any
    /// per-member check. Control: a rotation of two different installed, healthy
    /// agents is accepted, so the refusals are the duplicate's and the self member's.
    #[test]
    fn a_rotation_listing_an_agent_twice_is_refused_naming_it() {
        const NAME: &str =
            "preflight::tests::a_rotation_listing_an_agent_twice_is_refused_naming_it";
        enter_path_isolated_child!(NAME, {
            let dir = path_dir_with_a_ready_pi();
            add_agent_stub(dir.path(), "codex");
            dir
        });
        let dir = tempfile::tempdir().unwrap();
        let state = State::new(
            PhaseId::new(92),
            AgentKind::Claude,
            Mode::Auto,
            dir.path().to_path_buf(),
        );

        let twice = validate_fallback_rotation(
            &state,
            &[AgentKind::Codex, AgentKind::Codex],
            RotationSource::Flag,
        )
        .expect_err("a member listed twice is refused")
        .to_string();
        assert!(twice.contains("codex"), "names the member: {twice}");
        assert!(twice.contains("twice"), "says it is listed twice: {twice}");

        let own = validate_fallback_rotation(&state, &[AgentKind::Claude], RotationSource::Flag)
            .expect_err("the run's own agent is refused")
            .to_string();
        assert!(
            own.contains("run's own agent (claude)"),
            "names the run's own agent: {own}"
        );

        let accepted = validate_fallback_rotation(
            &state,
            &[AgentKind::Codex, AgentKind::Pi],
            RotationSource::Flag,
        );
        assert!(
            accepted.is_ok(),
            "two different ready agents are accepted: {accepted:?}"
        );
    }

    /// FAIL-01 (D-01, D-04): the rotation notice is exactly one line, naming the
    /// members in order, or `none left` for an empty rotation.
    #[test]
    fn the_rotation_notice_names_the_members_in_order_or_none_left() {
        let mut out = Vec::new();
        print_rotation_notice_to(
            &mut out,
            &[AgentKind::Codex, AgentKind::Pi],
            AgentKind::Claude,
        );
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "fallback rotation after claude: codex, pi (in order, on a rate limit at any stage)\n"
        );
        let mut out = Vec::new();
        print_rotation_notice_to(&mut out, &[], AgentKind::Codex);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "fallback rotation after codex: none left\n"
        );
    }

    /// #393: pi, installed and healthy, can stand behind an auto run.
    #[test]
    fn a_pi_fallback_is_accepted_for_an_auto_run() {
        const NAME: &str = "preflight::tests::a_pi_fallback_is_accepted_for_an_auto_run";
        enter_path_isolated_child!(NAME, path_dir_with_a_ready_pi());
        let checked = auto_fallback_check(AgentKind::Pi);
        assert!(checked.is_ok(), "pi is refused as a fallback: {checked:?}");
    }

    /// #393: codex, installed and healthy, can stand behind an auto run.
    #[test]
    fn a_codex_fallback_is_accepted_for_an_auto_run() {
        const NAME: &str = "preflight::tests::a_codex_fallback_is_accepted_for_an_auto_run";
        enter_path_isolated_child!(NAME, agent_free_dir_with_agent_stub("codex"));
        let checked = auto_fallback_check(AgentKind::Codex);
        assert!(
            checked.is_ok(),
            "codex is refused as a fallback: {checked:?}"
        );
    }

    /// Control for the two above: an installed antigravity is still refused for
    /// an auto run, for its missing `devflow_ask` registration and not for a
    /// missing binary (the stub is on the PATH, and the installed check runs
    /// first).
    #[test]
    fn an_antigravity_fallback_is_refused_for_its_missing_ask_registration() {
        const NAME: &str =
            "preflight::tests::an_antigravity_fallback_is_refused_for_its_missing_ask_registration";
        enter_path_isolated_child!(
            NAME,
            agent_free_dir_with_agent_stub(agent_program(AgentKind::Antigravity))
        );
        let refused = auto_fallback_check(AgentKind::Antigravity)
            .expect_err("antigravity has no devflow_ask registration")
            .to_string();
        assert!(refused.contains("antigravity"), "{refused}");
        assert!(refused.contains("devflow_ask"), "{refused}");
        assert!(
            !refused.contains("not found"),
            "refused for the binary, not the registration: {refused}"
        );
    }

    /// #393: the no-registration refusal suggests only agents an auto run
    /// accepts: each `--agent X` it names has a registration and passes the
    /// unattended check.
    #[test]
    fn the_ask_registration_refusal_suggests_only_agents_an_auto_run_accepts() {
        let refusal = ensure_ask_registration(AgentKind::Antigravity)
            .expect_err("antigravity has no devflow_ask registration")
            .to_string();
        let suggested: Vec<AgentKind> = refusal
            .split("--agent ")
            .skip(1)
            .map(|rest| {
                let name: String = rest
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect();
                name.parse()
                    .unwrap_or_else(|err| panic!("`{name}` in {refusal}: {err}"))
            })
            .collect();
        assert!(
            suggested.len() >= 3,
            "the refusal suggests {suggested:?}: {refusal}"
        );
        for agent in suggested {
            let registered = ensure_ask_registration(agent);
            assert!(
                registered.is_ok(),
                "suggested {agent} is refused: {registered:?}"
            );
            assert_unattended_check_admits(agent);
        }
    }

    /// D-08: a failing preflight increments the retry counter on disk, not the
    /// caller's copy. The state is read while the handler is held at its gate, because
    /// the abort that ends the test clears the file.
    #[test]
    fn a_preflight_retry_counter_commits_on_the_re_read_state() {
        const NAME: &str =
            "preflight::tests::a_preflight_retry_counter_commits_on_the_re_read_state";
        enter_path_isolated_child!(NAME, agent_free_git_only_path_dir());
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(63);
        let mut state = State::new(phase, AgentKind::Claude, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Plan;
        workflow::save_state(&state).unwrap();
        workflow::update_state(root, phase, |on_disk| {
            on_disk.preflight_retries = 1;
            Ok::<(), workflow::WorkflowError>(())
        })
        .unwrap();

        let on_disk = state_on_disk_at_gate(root, phase, Stage::Plan, || {
            run_preflight(root, &mut state, &AlwaysFailAdapter).unwrap();
        });

        assert_eq!(on_disk.preflight_retries, 2);
    }
}
