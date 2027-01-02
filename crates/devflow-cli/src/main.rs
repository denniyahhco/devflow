use clap::{Parser, Subcommand};
use devflow_core::mode::Mode;
use devflow_core::stage::Stage;
use devflow_core::state::AgentKind;
use std::path::PathBuf;

// #495 (D-14): the binary's own `println!`/`print!`. This must stay the first module:
// macro_rules scope is textual, so a module declared above it would use std's
// `println!`, which panics when stdout closes early.
#[macro_use]
mod closed_stdout;

// #513 (D-16, D-33): the colour rule and state painting every text view shares.
mod render;

// #500 (D-16, D-33): `devflow history`'s readable view, grouped by stage.
mod history_view;

// #501 (D-16): `devflow ledger`'s readable view, outcome first.
mod ledger_view;

#[cfg(test)]
mod test_support;

mod staleness;

mod gate_notify;

mod wait;

mod preflight;

mod pipeline_launch;
use pipeline_launch::resume_with_review;

mod pipeline_outcomes;

mod pipeline_gate;

mod ask_server;

mod auto_answer_client;

mod auto_answer_score;

mod phase_worktree;

mod run_ownership;

mod service;

mod log_collapse;

mod commands;
use commands::{
    GateAnswerKind, cleanup, discard, doctor, gate_list, gate_respond, gate_show, gate_sweep,
    history_cmd, logs, pause, start_with_review, status, stop,
};
use devflow_core::phase_id::PhaseId;

mod config_parse;

mod wait_for;

mod verb_line;

mod question_letters;

mod code_gaps;

mod gate_signoff;

mod stop_record;

mod discard_registry;

mod setup;

mod init;

mod review;

mod review_cover;

#[derive(Debug, Parser)]
#[command(
    name = "devflow",
    version = build_version(),
    about = "An opinionated, GSD-native take on AI-driven development automation"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Set a GSD project up for DevFlow: name its base branch in `devflow.toml` and commit the ignore rules its runs need.
    ///
    /// It makes at most one local commit, of `.gitignore` alone, on the base branch. It
    /// never pushes and never creates or switches a branch. When it refuses, it has
    /// changed nothing in the checkout and says what to do.
    Init {
        /// The branch phases start from. Without it: the `base_branch` already in
        /// `devflow.toml`, else `develop`, else the only branch with the planning files.
        #[arg(long, value_name = "BRANCH")]
        base: Option<String>,
        /// Project root: the top directory of the repository.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Begin a phase's run (Plan → Code → Validate) and report its next stop point,
    /// exiting like `devflow wait`.
    ///
    /// It launches the run, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the launch) and exits 0, 1 or 75 like `devflow wait`,
    /// printing that one line.
    Start {
        /// Phase number to work on.
        #[arg(long)]
        phase: PhaseId,
        /// Agent to launch.
        #[arg(long, default_value = "claude")]
        agent: AgentKind,
        /// Pipeline mode: `auto` runs unattended and finishes on a passing
        /// Validate; `supervise` gates at Validate.
        #[arg(long)]
        mode: Mode,
        /// Run the agent directly in the primary checkout instead of an
        /// isolated worktree (not recommended for unattended runs).
        #[arg(long)]
        no_worktree: bool,
        /// Local branch this run forks from and is measured against. Applies to
        /// this run only: it outranks DEVFLOW_BASE_BRANCH and devflow.toml's
        /// base_branch, and is not written to devflow.toml.
        #[arg(long, value_name = "BRANCH")]
        base: Option<String>,
        /// Check, read-only, what a real start would refuse, then print the
        /// pipeline that would run; launches and writes nothing and names the
        /// start checks it skips.
        #[arg(long)]
        dry_run: bool,
        /// Run the pipeline through `<stage>` and halt cleanly before
        /// advancing further (e.g. `--until plan` runs Plan then stops
        /// before Code).
        #[arg(long)]
        until: Option<Stage>,
        /// Run the Plan stage as a reviews pass: `/gsd-plan-phase N --reviews`,
        /// incorporating the phase's REVIEWS.md; refused without that file.
        #[arg(long)]
        reviews: bool,
        /// An agent in the fallback rotation (FAIL-01, D-01); repeatable. The
        /// rotation is the ordered list of agents that follow `--agent`: a rate
        /// limit at any stage hands the run to the next unused member, in the
        /// order the flags were given, and each member is used at most once.
        ///
        /// Persisted in the run state (`state-NN.json`) before the first
        /// runner launches, and each member is checked here as far as launch can
        /// tell: it must differ from `--agent`, its binary must be installed, it
        /// must have a `devflow_ask` registration (claude, codex or pi) and its
        /// driver must be healthy. The full preflight runs again at each handoff.
        ///
        /// Replaces the `fallback_agents` key in `devflow.toml` when given. No
        /// environment variable selects a member.
        #[arg(long = "fallback-agent", value_name = "AGENT")]
        fallback_agents: Vec<AgentKind>,
        /// Turn auto-answer off for this run: every question goes to the
        /// operator. Refused when devflow.toml does not enable auto-answer.
        #[arg(long)]
        no_auto_answer: bool,
        /// External reviewers for this run's review rounds (overrides `[review]
        /// reviewers` in devflow.toml); comma-separated or repeated. Refused
        /// without a `[review] command`, and when it names fewer reviewers than
        /// `[review] min_lanes`.
        #[arg(long = "reviewers", value_name = "NAME", value_delimiter = ',')]
        reviewers: Vec<String>,
        /// Review rounds before the cap gate (overrides `[review] rounds`); at
        /// least 1. Refused without a `[review] command`.
        #[arg(
            long = "review-rounds",
            value_name = "N",
            value_parser = clap::value_parser!(u32).range(1..)
        )]
        review_rounds: Option<u32>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Internal: the foreground runner a phase's user unit runs (D-02).
    ///
    /// Takes the phase's runner lock (`.devflow/.runner-NN`) before anything else and
    /// holds it for its whole life, reports ready to systemd once it holds it, then runs
    /// the phase's stages in this process. Hidden: a user unit runs it, never an operator.
    #[command(name = "__runner", hide = true)]
    Runner {
        /// Project root whose phase this runner drives.
        #[arg(long)]
        project: PathBuf,
        /// Phase to run.
        #[arg(long)]
        phase: PhaseId,
    },
    /// Internal: the stdio MCP server an agent DevFlow launched spawns (D-03).
    ///
    /// Speaks newline-delimited JSON-RPC on stdin and stdout and offers one tool,
    /// `devflow_ask`, whose call opens a question gate and returns the operator's
    /// `gate answer`. Hidden: an agent's MCP registration runs it, never an operator.
    #[command(name = "__ask", hide = true)]
    Ask {
        /// Project root of the launching run.
        #[arg(long)]
        project: PathBuf,
        /// Phase of the launching run.
        #[arg(long)]
        phase: PhaseId,
        /// Stage whose gate a question opens.
        #[arg(long)]
        stage: Stage,
        /// How long a question waits for its answer, in seconds.
        #[arg(long)]
        timeout_secs: u64,
        /// The launching run's `started_at`.
        #[arg(long)]
        run_started_at: String,
        /// The longest one call is held, in seconds, before it replies
        /// `pending`; absent holds a call until its question ends.
        #[arg(long)]
        hold_cap_secs: Option<u64>,
    },
    /// Internal: measure Jev on the operator's past answers (D-01, D-04).
    ///
    /// Mines every named project, scores each question leave-one-out with the request
    /// a run sends, and writes the corpus, the scores and a counts-only report under
    /// the user data dir. Hidden: a one-off measurement, not an operator workflow.
    #[command(name = "__auto-answer-score", hide = true)]
    Score {
        /// A project to mine, as `<name>=<path>`; repeatable.
        #[arg(long = "project", value_name = "NAME=PATH", required = true)]
        projects: Vec<auto_answer_score::ProjectArg>,
        /// A project's phase whose labels are left out, as `<name>:<phase>`; repeatable.
        #[arg(long = "exclude", value_name = "NAME:PHASE")]
        excludes: Vec<auto_answer_score::ExcludeArg>,
        /// The Jev model to score with.
        #[arg(long, default_value = devflow_core::auto_answer::DEFAULT_MODEL)]
        model: String,
    },
    /// Relaunch a phase's run from its saved stage (after a rate limit, an infrastructure
    /// failure, an `--until` halt, `devflow pause` or `devflow stop`) and report its next
    /// stop point, exiting like `devflow wait`.
    ///
    /// Unlike `start`, this loads the persisted per-phase state and
    /// relaunches its saved stage — it does NOT create a new branch/worktree
    /// or reset the workflow to Plan (review consensus #5); agent and mode
    /// come from the saved state.
    ///
    /// It relaunches the run, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the launch) and exits 0, 1 or 75 like `devflow wait`,
    /// printing that one line.
    Resume {
        /// Phase to resume.
        #[arg(long)]
        phase: PhaseId,
        /// Hand the saved run to a different agent driver; omit to keep its saved agent.
        #[arg(long)]
        agent: Option<AgentKind>,
        /// An agent in the run's new fallback rotation (FAIL-01, D-03); repeatable.
        /// The flags, in order, replace the unused rotation and re-arm it; the
        /// agents the run already left stay recorded as spent. Accepted on a run
        /// that is not live (stopped, or whose runner has ended); refused over a
        /// live run like any resume.
        ///
        /// Checked as on `devflow start`: no agent may be listed twice or be the
        /// agent the run resumes under, and each member's binary must be installed,
        /// with a `devflow_ask` registration and a healthy driver. Omit it to keep
        /// the saved rotation as it is. `resume` does not read `devflow.toml`; only
        /// `start` does.
        #[arg(long = "fallback-agent", value_name = "AGENT")]
        fallback_agents: Vec<AgentKind>,
        /// Rerun Plan as a reviews pass, `/gsd-plan-phase N --reviews`, on a run its
        /// `--until plan` cap halted after Plan; the cap still holds, so the run halts
        /// again after Plan. Refused in any other state and without the phase's
        /// NN-REVIEWS.md.
        #[arg(long)]
        reviews: bool,
        /// Turn auto-answer off for this run: every question goes to the
        /// operator. Refused when devflow.toml does not enable auto-answer, and
        /// when the run already has auto-answer off; omit it to keep the run's
        /// setting.
        #[arg(long)]
        no_auto_answer: bool,
        /// External reviewers for the run's review rounds from here on (overrides
        /// `[review] reviewers` in devflow.toml); comma-separated or repeated.
        /// Omit it to keep the list set at start, which is checked again against
        /// `[review] min_lanes`.
        #[arg(long = "reviewers", value_name = "NAME", value_delimiter = ',')]
        reviewers: Vec<String>,
        /// Review rounds before the cap gate (overrides `[review] rounds`); at
        /// least 1. Omit it to keep the run's cap.
        #[arg(
            long = "review-rounds",
            value_name = "N",
            value_parser = clap::value_parser!(u32).range(1..)
        )]
        review_rounds: Option<u32>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Inspect and answer gates: the points where a run stops for your answer.
    Gate {
        #[command(subcommand)]
        action: GateCmd,
    },
    /// Print or follow an agent's captured output for a phase.
    Logs {
        /// Phase to show (defaults to the single active phase, else the
        /// most recently written capture file).
        #[arg(long)]
        phase: Option<PhaseId>,
        /// Keep watching for new output until the agent exits.
        #[arg(long, short = 'f')]
        follow: bool,
        /// Show the agent's stderr capture instead of stdout.
        #[arg(long)]
        stderr: bool,
        /// Print a finished launch's kept output instead. `devflow history` shows K as
        /// that launch's number among the phase's launches, and pruning old output never changes it.
        #[arg(long, value_name = "K", value_parser = clap::value_parser!(u32).range(1..), conflicts_with = "follow")]
        attempt: Option<u32>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Wait for the run's next stop point, so you know when to act (answer a gate, resume,
    /// or read a failure); exit 0 at a stop, 1 at a failure, 75 while still running.
    ///
    /// The run lives in a systemd user unit and keeps going after `start`, `resume` and
    /// `gate answer` return; `wait` is how a person or a driving agent learns the run needs
    /// them. Each call is bounded, 8 s by default (`--for` sets 1-600 s), under the 10 s
    /// after which Codex and Antigravity move a tool call to the background. It only reads,
    /// so on 75 call it again.
    Wait {
        /// Phase to wait on.
        #[arg(long)]
        phase: PhaseId,
        /// Seconds to wait, 1-600 (default 8).
        #[arg(long = "for", value_name = "SECONDS", value_parser = wait_for::parse_wait_for)]
        for_: Option<std::time::Duration>,
        /// Print one JSON object that names the kind of stop, instead of the line.
        ///
        /// Its keys are always `kind`, `phase`, `stage`, `exit_code`, `message` (the line),
        /// `gate_id`, `gate_kind` and `runner_exiting`; a value that is not known is null.
        ///
        /// Kinds with exit code 0: `gate_open`, `question_open`, `finished`, `until_cap`,
        /// `paused`, `stopped`. Exit code 0 alone does not tell these stops apart: read `kind`.
        ///
        /// Kinds with exit code 1: `stage_failure_gate`, `rate_limit_gate`, `unknown_gate`,
        /// `failed`, `aborted`, `runner_dead`, `no_run`, `state_unreadable`,
        /// `liveness_unreadable`. With exit code 75: `running`.
        ///
        /// `finished` means the run ended after a passing Validate; it does not mean the phase
        /// is merged.
        #[arg(long)]
        json: bool,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Show a phase's chronological events and retained attempt evidence.
    History {
        /// Phase to show (defaults to the single active phase).
        phase: Option<PhaseId>,
        /// Print every event, including DevFlow's internal ones, with its evidence.
        #[arg(long)]
        verbose: bool,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// List a phase's questions from the event log: those auto-answer decided,
    /// and those escalated to the operator with the reason, answered or not.
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    Ledger {
        #[command(subcommand)]
        action: Option<LedgerCmd>,
        /// Phase to list.
        #[arg(required = true)]
        phase: Option<PhaseId>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
        /// Output as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Remove what a run record names once it is safe: a finished run's recorded
    /// worktree and state when its branch is merged into the base and its worktree
    /// is clean (with no worktree left, its merged branch and its state), a dead
    /// start's reservation, and a recorded phase's merged branch, with no run live.
    /// Keeps every worktree no run record names and says why it keeps the rest,
    /// naming the way on: `devflow cleanup` again for a finished run, otherwise
    /// `devflow discard` (or `git worktree remove`, or `devflow resume` for an
    /// incomplete run).
    Cleanup {
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Remove a phase's worktree, its uncommitted changes, its run state, its
    /// feature branch, and the gate files and hold temps a killed run left,
    /// after listing them. Refuses a live run or a gate something still waits
    /// on; refuses an unmerged branch unless `--delete-unmerged-branch` names it.
    Discard {
        /// Phase to discard.
        #[arg(long)]
        phase: PhaseId,
        /// Also delete the phase's feature branch when it has commits not
        /// merged into the base. The value must be that branch's name.
        #[arg(long, value_name = "BRANCH")]
        delete_unmerged_branch: Option<String>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Show each phase's run: whether it is live, its stage, open gate, fallback and stop
    /// reason.
    Status {
        /// Print every detail: project root, runner pid, fallback, worktree and branches.
        #[arg(long)]
        verbose: bool,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Audit the environment and report what's installed, missing, or broken.
    Doctor {
        /// Output as JSON.
        #[arg(long)]
        json: bool,
        /// Project root (optional — doctor works without a project too).
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Stop the phase's run once its running stage finishes; `devflow resume` continues at the next stage.
    ///
    /// Records a pause request on a live run and returns at once; the runner halts at the
    /// next stage boundary instead of mid-stage. It signals nothing, answers no gate, and is
    /// refused on a run that is not live or waits at a gate.
    Pause {
        /// Phase to pause.
        #[arg(long)]
        phase: PhaseId,
        /// Project root. Overrides the positional argument when supplied.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Stop the phase's run (its DevFlow user service),
    /// ending the runner and the coding agent, and say whether it was stopped, finished,
    /// stopped during launch, or crashed.
    ///
    /// Stops the phase's systemd user unit (`systemctl --user stop`), which ends its
    /// runner and the agent, then reports from the run state: stopped, finished, stopped
    /// during launch, or crashed. With no live run it does nothing; while another DevFlow
    /// verb holds the phase it stops nothing and says so.
    Stop {
        /// Phase to stop.
        #[arg(long)]
        phase: PhaseId,
        /// Project root. Overrides the positional argument when supplied.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum LedgerCmd {
    /// Replace the answer of one answered question in the phase's ledger. The
    /// operator's verb: refused for an unknown, open or closed question, a
    /// discarded run, and an agent-marked caller; nothing is written then.
    #[command(group(
        clap::ArgGroup::new("choice")
            .required(true)
            .multiple(false)
            .args(["option", "text"])
    ))]
    Override {
        /// Phase whose ledger holds the question.
        phase: PhaseId,
        /// The question id `devflow ledger` showed.
        #[arg(long = "question-id")]
        question_id: String,
        /// The id of the new option, one the question offered.
        #[arg(long)]
        option: Option<String>,
        /// A new free-text answer; an empty text is refused.
        #[arg(long)]
        text: Option<String>,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum GateCmd {
    /// List gates awaiting a response.
    List {
        /// List open gates across every root this machine has registered
        /// (`devflow start` registers a launched phase), instead of only
        /// the current project.
        #[arg(long = "all-roots")]
        all_roots: bool,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Approve an open gate — the workflow advances.
    ///
    /// It writes the answer, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the answer) and exits 0, 1 or 75 like `devflow wait`,
    /// printing one line: the answer taken (`<answer> taken at the <stage> gate <id>`),
    /// then, after `; `, the run's next stop as `devflow wait` reports it. When the answer
    /// was written but no waiter will act, the line names the repair and it exits 1. The
    /// gate it answered is named only as the answer taken, never reported back as the stop.
    Approve {
        /// Phase whose gate to approve.
        phase: PhaseId,
        /// Stage of the gate (auto-resolved when the phase has exactly one
        /// open gate).
        #[arg(long = "stage")]
        stage: Option<Stage>,
        /// Optional free-text note recorded with the approval.
        #[arg(long)]
        note: Option<String>,
        /// The gate id `gate list` showed. Without it the command answers the
        /// gate open now; with it, a gate opened since is refused.
        #[arg(long = "gate-id")]
        gate_id: Option<String>,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Reject an open gate — the stage is fixed and relaunched. A rejection
    /// never ends the run, whatever its note says: use `gate abort` for that.
    ///
    /// It writes the answer, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the answer) and exits 0, 1 or 75 like `devflow wait`,
    /// printing one line: the answer taken (`<answer> taken at the <stage> gate <id>`),
    /// then, after `; `, the run's next stop as `devflow wait` reports it. When the answer
    /// was written but no waiter will act, the line names the repair and it exits 1. The
    /// gate it answered is named only as the answer taken, never reported back as the stop.
    Reject {
        /// Phase whose gate to reject.
        phase: PhaseId,
        /// Stage of the gate (auto-resolved when the phase has exactly one
        /// open gate).
        #[arg(long = "stage")]
        stage: Option<Stage>,
        /// Required note explaining what to fix.
        #[arg(long)]
        note: String,
        /// The gate id `gate list` showed. Without it the command answers the
        /// gate open now; with it, a gate opened since is refused.
        #[arg(long = "gate-id")]
        gate_id: Option<String>,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Sign off an open Validate gate where GSD reads `human_needed` — the run takes
    /// `/gsd-verify-work` with the note as the sign-off results, then Validate. Refused,
    /// with nothing written, in any other state: another GSD status, a failed GSD read,
    /// another stage, a blank note, a stale gate id, a gate that is not a verification
    /// gate, or no registered waiter.
    ///
    /// It writes the answer, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the answer) and exits 0, 1 or 75 like `devflow wait`,
    /// printing one line: the answer taken (`<answer> taken at the <stage> gate <id>`),
    /// then, after `; `, the run's next stop as `devflow wait` reports it. When the answer
    /// was written but no waiter will act, the line names the repair and it exits 1. The
    /// gate it answered is named only as the answer taken, never reported back as the stop.
    Signoff {
        /// Phase whose gate to sign off.
        phase: PhaseId,
        /// Stage of the gate: only `validate` is accepted.
        #[arg(long = "stage")]
        stage: Stage,
        /// The gate id `gate list` showed. Without it the command answers the
        /// gate open now; with it, a gate opened since is refused.
        #[arg(long = "gate-id")]
        gate_id: Option<String>,
        /// The sign-off results `/gsd-verify-work` records.
        #[arg(long)]
        note: String,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Abort the run at an open gate — the only answer that ends the run.
    Abort {
        /// Phase whose gate to answer with an abort.
        phase: PhaseId,
        /// Stage of the gate (auto-resolved when the phase has exactly one
        /// open gate).
        #[arg(long = "stage")]
        stage: Option<Stage>,
        /// Optional free-text note recorded as the abort's reason.
        #[arg(long)]
        note: Option<String>,
        /// The gate id `gate list` showed. Without it the command answers the
        /// gate open now; with it, a gate opened since is refused.
        #[arg(long = "gate-id")]
        gate_id: Option<String>,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Answer a question gate with one of the options it offers, or with free
    /// text. Approve and reject are refused on a question gate; abort still
    /// ends the run.
    ///
    /// It writes the answer, then waits up to 8 s for the run's next stop (the bound
    /// covers that wait, not the answer) and exits 0, 1 or 75 like `devflow wait`,
    /// printing one line: the answer taken (`<answer> taken at the <stage> gate <id>`),
    /// then, after `; `, the run's next stop as `devflow wait` reports it. When the answer
    /// was written but no waiter will act, the line names the repair and it exits 1. The
    /// gate it answered is named only as the answer taken, never reported back as the stop.
    #[command(group(
        clap::ArgGroup::new("choice")
            .required(true)
            .multiple(false)
            .args(["option", "text"])
    ))]
    Answer {
        /// Phase whose question gate to answer.
        phase: PhaseId,
        /// Stage of the gate (auto-resolved when the phase has exactly one
        /// open gate).
        #[arg(long = "stage")]
        stage: Option<Stage>,
        /// The gate id `gate list` showed. Without it the command answers the
        /// gate open now; with it, a gate opened since is refused.
        #[arg(long = "gate-id")]
        gate_id: Option<String>,
        /// The id of the chosen option, matched exactly.
        #[arg(long)]
        option: Option<String>,
        /// A free-text answer; an empty text is an answer.
        #[arg(long)]
        text: Option<String>,
        /// Project root.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Print an open gate's full, untruncated context (21a) — `gate list`
    /// truncates context to 300 chars, as the gate banner does; this reads it in
    /// full, control-char sanitized.
    Show {
        /// Phase whose gate to show.
        phase: PhaseId,
        /// Stage of the gate (auto-resolved when the phase has exactly one
        /// open gate).
        #[arg(long = "stage")]
        stage: Option<Stage>,
        /// Project root.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Answer or report aged, unattended gates across every registered root
    /// (23b) — bounds an abandoned run's lifetime without `kill(1)` and
    /// without a live runner. On-demand only: nothing schedules this for you.
    Sweep {
        /// Age threshold in seconds — a gate older than this is reaped.
        /// Defaults to `DEVFLOW_GATE_MAX_UNATTENDED_AGE_SECS` (three days,
        /// held equal to `DEVFLOW_GATE_TIMEOUT_SECS` so a sweep cannot reap a
        /// gate a live monitor is still polling).
        #[arg(long = "max-age-secs")]
        max_age_secs: Option<u64>,
        /// Report what would be reaped without writing anything.
        #[arg(long)]
        dry_run: bool,
        /// Restrict the sweep to one project root instead of every root
        /// this machine has registered (`registry::load_roots`).
        #[arg(long)]
        root: Option<PathBuf>,
    },
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum CliError {
    #[error(transparent)]
    Workflow(#[from] devflow_core::workflow::WorkflowError),
    #[error(transparent)]
    Git(#[from] devflow_core::git::GitError),
    #[error(transparent)]
    Worktree(#[from] devflow_core::worktree::WorktreeError),
    #[error(transparent)]
    Gate(#[from] devflow_core::gates::GateError),
    #[error("{0}")]
    Message(String),
    /// An abort whose `abort_started` record could not be appended to the event log;
    /// nothing was consumed, closed or cleared (#376, 54.3 R2-M4, R3-C4).
    #[error("{0}")]
    AbortNotRecorded(String),
    /// A gate answer whose decision could not be read; nothing was consumed and the
    /// gate stays pending (#507, #519 WR-01).
    #[error("{0}")]
    GateDecisionUnreadable(String),
}

/// `--version`'s text after the binary name: the package version, then the
/// commit `build.rs` embedded and whether the tree was dirty. A build without
/// git embeds an empty commit, which reads `unknown`; any dirty flag other
/// than `true` reads `clean`, matching how the staleness check reads it.
fn version_label(version: &str, commit: &str, dirty: &str) -> String {
    let commit = if commit.is_empty() { "unknown" } else { commit };
    let tree = if dirty == "true" { "dirty" } else { "clean" };
    format!("{version} ({commit}, {tree})")
}

/// [`version_label`] for this binary's own build, built once: clap needs a
/// `'static` string.
fn build_version() -> &'static str {
    static LABEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LABEL.get_or_init(|| {
        version_label(
            env!("CARGO_PKG_VERSION"),
            env!("DEVFLOW_BUILD_COMMIT"),
            env!("DEVFLOW_BUILD_DIRTY"),
        )
    })
}

/// Tracing is off unless `RUST_LOG` names a filter: an unset or empty value
/// prints no tracing lines, so a command's output is its own sentences. A
/// value that does not parse keeps the `info` fallback, and `doctor` reports
/// it as invalid. Both log-format branches build the same filter.
fn main() {
    gate_notify::arm();
    match std::env::var("DEVFLOW_LOG_FORMAT").as_deref() {
        Ok("json") => {
            let filter = match std::env::var("RUST_LOG") {
                Ok(value) if !value.is_empty() => {
                    tracing_subscriber::EnvFilter::try_from_default_env()
                        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"))
                }
                _ => tracing_subscriber::EnvFilter::new("off"),
            };
            tracing_subscriber::fmt()
                .json()
                .with_writer(std::io::stderr)
                .with_env_filter(filter)
                .init();
        }
        _ => {
            let filter = match std::env::var("RUST_LOG") {
                Ok(value) if !value.is_empty() => {
                    tracing_subscriber::EnvFilter::try_from_default_env()
                        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"))
                }
                _ => tracing_subscriber::EnvFilter::new("off"),
            };
            tracing_subscriber::fmt()
                .with_writer(std::io::stderr)
                .with_env_filter(filter)
                .init();
        }
    }
    if let Err(err) = run() {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

/// Follow `phase` from `from` with one `wait` and exit with its code, its line the last
/// one on stdout (#376, D-09, D-03, D-04); `None` (a dry run, an abort) returns at once.
/// The deadline is taken here, when the follow starts: `bound` covers the follow, not the
/// launch or answer before it (CONTEXT D-09 as amended). Start, resume and the gate verbs
/// pass [`wait::WAIT_BOUND`] (D-00b).
fn follow_and_exit(
    root: &std::path::Path,
    phase: PhaseId,
    from: Option<wait::WaitFrom>,
    bound: std::time::Duration,
) -> Result<(), CliError> {
    let Some(from) = from else {
        return Ok(());
    };
    let outcome = wait::wait(root, phase, &from, std::time::Instant::now() + bound);
    print_and_exit(&outcome.line, outcome.code)
}

/// `devflow wait`: wait up to `bound` for `phase`'s next stop from now, print it and exit
/// with its code. With `json`, stdout is the one object of [`wait::WaitOutcome::json`]
/// instead of the line; only `wait` has it (56 D-15, D-19).
fn wait_and_exit(
    root: &std::path::Path,
    phase: PhaseId,
    bound: std::time::Duration,
    json: bool,
) -> Result<(), CliError> {
    let deadline = std::time::Instant::now() + bound;
    let outcome = wait::wait(root, phase, &wait::WaitFrom::Now, deadline);
    if json {
        print_and_exit(&outcome.json(phase).to_string(), outcome.code)
    } else {
        print_and_exit(&outcome.line, outcome.code)
    }
}

/// Print `text` as the last line of stdout, then exit with `code`; 0 returns.
fn print_and_exit(text: &str, code: i32) -> Result<(), CliError> {
    println!("{text}");
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    match code {
        0 => Ok(()),
        code => std::process::exit(code),
    }
}

/// Whether `command` ends quietly when its stdout closes early (#495, D-14): every
/// command but the runner and the ask server. Those two keep std's print behaviour, a
/// failed print panicking as before: the runner's stdout is its unit's journal and the
/// ask server's is the agent's MCP channel, and neither changes here.
fn tolerates_closed_stdout(command: &Command) -> bool {
    !matches!(command, Command::Runner { .. } | Command::Ask { .. })
}

fn run() -> Result<(), CliError> {
    let cli = Cli::parse();
    if tolerates_closed_stdout(&cli.command) {
        closed_stdout::enable();
    }
    match cli.command {
        Command::Start {
            phase,
            agent,
            mode,
            no_worktree,
            base,
            dry_run,
            until,
            reviews,
            fallback_agents,
            no_auto_answer,
            reviewers,
            review_rounds,
            project,
        } => {
            // Worktree is the default; `--no-worktree` is the only switch.
            let worktree = !no_worktree;
            let root = project_root(project)?;
            let follow = start_with_review(
                &root,
                phase,
                agent,
                mode,
                worktree,
                base.as_deref(),
                dry_run,
                until,
                reviews,
                commands::FallbackSource::FlagOrConfig(fallback_agents),
                no_auto_answer,
                review::ReviewFlags {
                    reviewers,
                    rounds: review_rounds,
                },
            )?;
            follow_and_exit(&root, phase, follow, wait::WAIT_BOUND)
        }
        Command::Runner { project, phase } => {
            match pipeline_launch::run_runner(&project_root(project)?, phase)? {
                0 => Ok(()),
                code => {
                    use std::io::Write as _;
                    let _ = std::io::stdout().flush();
                    std::process::exit(code)
                }
            }
        }
        Command::Ask {
            project,
            phase,
            stage,
            timeout_secs,
            run_started_at,
            hold_cap_secs,
        } => {
            let code = ask_server::serve(ask_server::AskArgs {
                project,
                phase,
                stage,
                timeout_secs,
                run_started_at,
                hold_cap_secs,
            });
            use std::io::Write as _;
            let _ = std::io::stdout().flush();
            std::process::exit(code)
        }
        Command::Score {
            projects,
            excludes,
            model,
        } => auto_answer_score::run_score(&auto_answer_score::ScoreArgs {
            projects,
            excludes,
            model,
        }),
        Command::Resume {
            phase,
            agent,
            fallback_agents,
            reviews,
            no_auto_answer,
            reviewers,
            review_rounds,
            project,
        } => {
            let root = project_root(project)?;
            let follow = resume_with_review(
                &root,
                phase,
                agent,
                fallback_agents,
                reviews,
                no_auto_answer,
                review::ReviewFlags {
                    reviewers,
                    rounds: review_rounds,
                },
            )?;
            follow_and_exit(&root, phase, follow, wait::WAIT_BOUND)
        }
        Command::Gate { action } => match action {
            GateCmd::List { all_roots, project } => gate_list(&project_root(project)?, all_roots),
            GateCmd::Approve {
                phase,
                stage,
                note,
                gate_id,
                project,
            } => {
                let root = project_root(project)?;
                let answered =
                    gate_respond(&root, phase, stage, GateAnswerKind::Approve, note, gate_id)?;
                verb_line::print_and_exit(&root, phase, answered)
            }
            GateCmd::Reject {
                phase,
                stage,
                note,
                gate_id,
                project,
            } => {
                let root = project_root(project)?;
                let answered = gate_respond(
                    &root,
                    phase,
                    stage,
                    GateAnswerKind::Reject,
                    Some(note),
                    gate_id,
                )?;
                verb_line::print_and_exit(&root, phase, answered)
            }
            GateCmd::Signoff {
                phase,
                stage,
                gate_id,
                note,
                project,
            } => {
                let root = project_root(project)?;
                let answered =
                    gate_signoff::gate_signoff(&root, phase, stage, gate_id.as_deref(), &note)?;
                verb_line::print_and_exit(&root, phase, answered)
            }
            GateCmd::Abort {
                phase,
                stage,
                note,
                gate_id,
                project,
            } => gate_respond(
                &project_root(project)?,
                phase,
                stage,
                GateAnswerKind::Abort,
                note,
                gate_id,
            )
            .map(|_| ()),
            GateCmd::Answer {
                phase,
                stage,
                gate_id,
                option,
                text,
                project,
            } => {
                let root = project_root(project)?;
                let answered = commands::gate_answer(
                    &root,
                    phase,
                    stage,
                    gate_id.as_deref(),
                    &answer_choice(option, text)?,
                )?;
                verb_line::print_and_exit(&root, phase, answered)
            }
            GateCmd::Show {
                phase,
                stage,
                project,
            } => gate_show(&project_root(project)?, phase, stage),
            GateCmd::Sweep {
                max_age_secs,
                dry_run,
                root,
            } => gate_sweep(max_age_secs, dry_run, root),
        },
        Command::Logs {
            phase,
            follow,
            stderr,
            attempt,
            project,
        } => logs(&project_root(project)?, phase, follow, stderr, attempt),
        Command::Wait {
            phase,
            for_,
            json,
            project,
        } => wait_and_exit(
            &project_root(project)?,
            phase,
            for_.unwrap_or(wait::WAIT_BOUND),
            json,
        ),
        Command::History {
            phase,
            verbose,
            project,
        } => history_cmd(&project_root(project)?, phase, verbose),
        Command::Ledger {
            action:
                Some(LedgerCmd::Override {
                    phase,
                    question_id,
                    option,
                    text,
                    project,
                }),
            ..
        } => commands::ledger_override_report(
            &project_root(project)?,
            phase,
            &question_id,
            &answer_choice(option, text)?,
        )
        .map(|report| println!("{report}")),
        Command::Ledger {
            action: None,
            phase,
            project,
            json,
        } => {
            let phase = phase.ok_or_else(|| {
                CliError::Message("`devflow ledger` needs a phase: devflow ledger <PHASE>".into())
            })?;
            commands::ledger_report(&project_root(project)?, phase, json)
                .map(|report| println!("{report}"))
        }
        Command::Cleanup { project } => cleanup(&project_root(project)?),
        Command::Discard {
            phase,
            delete_unmerged_branch,
            project,
        } => discard(
            &project_root(project)?,
            phase,
            delete_unmerged_branch.as_deref(),
        ),
        // The path as given: `project_root` would turn a directory below the project, or a
        // linked worktree, into the main checkout, and `init` commits where it runs.
        Command::Init { base, project } => init::init(&project, base.as_deref()),
        Command::Status { verbose, project } => status(&project_root(project)?, verbose),
        Command::Doctor { json, project } => {
            doctor(&project_root(project.clone())?, &project, json)
        }
        Command::Pause {
            phase,
            root,
            project,
        } => pause(&project_root(root.unwrap_or(project))?, phase),
        Command::Stop {
            phase,
            root,
            project,
        } => stop(&project_root(root.unwrap_or(project))?, phase),
    }
}

fn project_root(project: PathBuf) -> Result<PathBuf, CliError> {
    if !project.exists() {
        return Err(CliError::Message(format!(
            "project path does not exist: {}",
            project.display()
        )));
    }

    let start = project
        .canonicalize()
        .map_err(|err| CliError::Message(format!("failed to resolve project path: {err}")))?;
    let mut probe = start.as_path();
    loop {
        if probe.join(".devflow").is_dir() {
            return Ok(probe.to_path_buf());
        }
        let git_entry = probe.join(".git");
        // A `.git/` with no `HEAD` is not a repository (an empty stray
        // directory), so the walk goes past it (#420).
        if git_entry.is_dir() && git_entry.join("HEAD").is_file() {
            return Ok(probe.to_path_buf());
        }
        if git_entry.is_file() {
            if let Some(main_root) = linked_worktree_main_root(probe)
                && main_root.join(".devflow").is_dir()
            {
                return Ok(main_root);
            }
            return Ok(probe.to_path_buf());
        }
        match probe.parent() {
            Some(parent) => probe = parent,
            None => return Ok(start),
        }
    }
}

/// The gitdir a `<dir>/.git` file points at (`gitdir: <path>`), resolved
/// against `dir` when relative. `None` when `.git` is not a readable pointer
/// file.
fn gitdir_pointer(dir: &std::path::Path) -> Option<PathBuf> {
    let gitdir_path = first_line_path(&dir.join(".git"), "gitdir:")?;
    Some(if gitdir_path.is_absolute() {
        gitdir_path
    } else {
        dir.join(gitdir_path)
    })
}

/// The first line of `file`, trimmed, with `prefix` stripped and the rest
/// trimmed, as a path; `None` when the file is unreadable, the prefix is
/// absent, or the rest is empty. Unix reads raw bytes so a valid non-UTF-8
/// path survives (#420); other targets read UTF-8.
fn first_line_path(file: &std::path::Path, prefix: &str) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bytes = std::fs::read(file).ok()?;
        let line = bytes.split(|&byte| byte == b'\n').next()?.trim_ascii();
        let rest = line.strip_prefix(prefix.as_bytes())?.trim_ascii();
        (!rest.is_empty()).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(rest)))
    }
    #[cfg(not(unix))]
    {
        let text = std::fs::read_to_string(file).ok()?;
        let rest = text.lines().next()?.trim().strip_prefix(prefix)?.trim();
        (!rest.is_empty()).then(|| PathBuf::from(rest))
    }
}

/// If `worktree` is a git linked worktree (its `.git` file points to a gitdir
/// containing a `commondir` file), return the canonical path of the checkout
/// that owns the common git dir: `<main>` for a common dir `<main>/.git`, or,
/// for a checkout made with `git init --separate-git-dir` (a common dir not
/// named `.git`), the nearest ancestor of `worktree` whose `.git` file points
/// at that same common dir (#420). Returns `None` for submodules, malformed
/// `.git` files, and a worktree no ancestor checkout owns.
fn linked_worktree_main_root(worktree: &std::path::Path) -> Option<PathBuf> {
    let gitdir = gitdir_pointer(worktree)?;
    let commondir_path = first_line_path(&gitdir.join("commondir"), "")?;
    let commondir = if commondir_path.is_absolute() {
        commondir_path
    } else {
        gitdir.join(commondir_path)
    };
    let common_git_dir = commondir.canonicalize().ok()?;
    if common_git_dir.file_name() == Some(std::ffi::OsStr::new(".git")) {
        return common_git_dir.parent().map(std::path::Path::to_path_buf);
    }
    worktree
        .ancestors()
        .skip(1)
        .find(|dir| {
            dir.join(".git").is_file()
                && gitdir_pointer(dir)
                    .and_then(|pointed| pointed.canonicalize().ok())
                    .is_some_and(|pointed| pointed == common_git_dir)
        })
        .map(std::path::Path::to_path_buf)
}

/// The choice `gate answer`'s `--option` / `--text` group names. The group
/// requires exactly one, so the last arm only guards a parser change.
fn answer_choice(
    option: Option<String>,
    text: Option<String>,
) -> Result<devflow_core::question::QuestionChoice, CliError> {
    use devflow_core::question::QuestionChoice;
    match (option, text) {
        (Some(option_id), None) => Ok(QuestionChoice::Option { option_id }),
        (None, Some(text)) => Ok(QuestionChoice::Text { text }),
        _ => Err(CliError::Message(
            "`gate answer` takes exactly one of `--option <id>` or `--text <answer>`".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_label_renders_an_empty_commit_as_unknown() {
        assert_eq!(
            version_label("4.0.0", "", "false"),
            "4.0.0 (unknown, clean)"
        );
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let dirty = version_label("4.0.0", commit, "true");
        assert_eq!(dirty, format!("4.0.0 ({commit}, dirty)"));
        assert!(dirty.ends_with(", dirty)"));
    }

    /// D-10: `gate answer` takes exactly one of `--option` and `--text`; an
    /// empty text is an answer.
    #[test]
    fn gate_answer_requires_exactly_one_of_option_and_text() {
        let parse = |extra: &[&'static str]| {
            let mut args = vec!["devflow", "gate", "answer", "1", "--gate-id", "g"];
            args.extend_from_slice(extra);
            Cli::try_parse_from(args).map(|_| ())
        };
        assert_eq!(
            parse(&[]).expect_err("neither is refused").kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );
        assert_eq!(
            parse(&["--option", "a", "--text", "b"])
                .expect_err("both are refused")
                .kind(),
            clap::error::ErrorKind::ArgumentConflict
        );
        assert!(parse(&["--option", "a"]).is_ok(), "an option alone parses");
        assert!(parse(&["--text", ""]).is_ok(), "an empty text alone parses");
    }

    /// Pitfall 8: the list and the override both parse under `ledger`; the
    /// override takes exactly one of `--option` and `--text`, and a bare
    /// `devflow ledger` names the missing phase.
    #[test]
    fn ledger_and_ledger_override_both_parse() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        match parse(&["devflow", "ledger", "54"]) {
            Ok(Command::Ledger {
                action: None,
                phase: Some(phase),
                ..
            }) => assert_eq!(phase, PhaseId::new(54)),
            other => panic!("`devflow ledger 54` parsed as {other:?}"),
        }
        let override_args = [
            "devflow",
            "ledger",
            "override",
            "54",
            "--question-id",
            "q1",
            "--option",
            "b",
        ];
        match parse(&override_args) {
            Ok(Command::Ledger {
                action:
                    Some(LedgerCmd::Override {
                        phase,
                        question_id,
                        option,
                        text: None,
                        ..
                    }),
                ..
            }) => {
                assert_eq!(phase, PhaseId::new(54));
                assert_eq!(question_id, "q1");
                assert_eq!(option.as_deref(), Some("b"));
            }
            other => panic!("`devflow ledger override` parsed as {other:?}"),
        }
        let base = ["devflow", "ledger", "override", "54", "--question-id", "q1"];
        assert_eq!(
            parse(&base).expect_err("no choice is refused").kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );
        let both = [&base[..], &["--option", "b", "--text", "x"]].concat();
        assert_eq!(
            parse(&both).expect_err("both choices are refused").kind(),
            clap::error::ErrorKind::ArgumentConflict
        );
        let bare = parse(&["devflow", "ledger"]).expect_err("a bare `devflow ledger` parsed");
        assert_eq!(bare.kind(), clap::error::ErrorKind::MissingRequiredArgument);
        assert!(bare.to_string().contains("<PHASE>"), "{bare}");
    }

    #[test]
    fn project_root_walks_up_to_nearest_devflow_ancestor() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let nested = root.join(".worktrees/phase-16/deep");
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        std::fs::create_dir_all(&nested).unwrap();

        assert_eq!(project_root(nested).unwrap(), root.canonicalize().unwrap());

        let idle = dir.path().join("idle/nested");
        std::fs::create_dir_all(&idle).unwrap();
        assert_eq!(
            project_root(idle.clone()).unwrap(),
            idle.canonicalize().unwrap()
        );

        let missing = dir.path().join("missing");
        let error = project_root(missing).unwrap_err().to_string();
        assert!(error.contains("project path does not exist"));
    }

    #[test]
    fn project_root_stops_at_nested_git_repo_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("outer");
        std::fs::create_dir_all(outer.join(".devflow")).unwrap();
        std::fs::create_dir_all(outer.join(".git")).unwrap();

        let inner = outer.join("scratch/fresh");
        let inner_sub = inner.join("src");
        std::fs::create_dir_all(inner.join(".git")).unwrap();
        // A repository's `.git/` holds `HEAD`; an empty one is walked past (#420).
        std::fs::write(inner.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir_all(&inner_sub).unwrap();

        let inner_canon = inner.canonicalize().unwrap();
        assert_eq!(project_root(inner.clone()).unwrap(), inner_canon);
        assert_eq!(project_root(inner_sub).unwrap(), inner_canon);

        // Control: a plain subdirectory with no `.git` still walks up to `outer`.
        let plain = outer.join("scratch/plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(project_root(plain).unwrap(), outer.canonicalize().unwrap());
    }

    #[test]
    fn project_root_follows_own_linked_worktree_and_stops_at_foreign_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("outer");
        std::fs::create_dir_all(outer.join(".devflow")).unwrap();
        std::fs::create_dir_all(outer.join(".git/worktrees/phase-1")).unwrap();
        std::fs::write(outer.join(".git/worktrees/phase-1/commondir"), "../..\n").unwrap();

        let own_wt = outer.join(".worktrees/phase-1");
        let own_wt_deep = own_wt.join("deep");
        std::fs::create_dir_all(&own_wt_deep).unwrap();
        std::fs::write(
            own_wt.join(".git"),
            format!(
                "gitdir: {}\n",
                outer.join(".git/worktrees/phase-1").display()
            ),
        )
        .unwrap();

        assert_eq!(
            project_root(own_wt_deep).unwrap(),
            outer.canonicalize().unwrap()
        );

        // Negative control: a linked worktree of another repo (no `.devflow/`)
        // nested inside `outer` must not resolve to `outer`.
        let foreign = dir.path().join("foreign");
        std::fs::create_dir_all(foreign.join(".git/worktrees/wt")).unwrap();
        std::fs::write(foreign.join(".git/worktrees/wt/commondir"), "../..\n").unwrap();

        let foreign_wt = outer.join("scratch/foreign-wt");
        std::fs::create_dir_all(&foreign_wt).unwrap();
        std::fs::write(
            foreign_wt.join(".git"),
            format!("gitdir: {}\n", foreign.join(".git/worktrees/wt").display()),
        )
        .unwrap();

        assert_eq!(
            project_root(foreign_wt.clone()).unwrap(),
            foreign_wt.canonicalize().unwrap()
        );

        // Negative control: a submodule (`.git` file without `commondir`) nested
        // inside `outer` must not resolve to `outer`.
        let submodule = outer.join("vendor/sub");
        std::fs::create_dir_all(&submodule).unwrap();
        std::fs::create_dir_all(outer.join(".git/modules/sub")).unwrap();
        std::fs::write(
            submodule.join(".git"),
            format!("gitdir: {}\n", outer.join(".git/modules/sub").display()),
        )
        .unwrap();

        assert_eq!(
            project_root(submodule.clone()).unwrap(),
            submodule.canonicalize().unwrap()
        );
    }

    /// Run `git` in `dir` with `args`, which may be non-UTF-8 paths, and
    /// assert it succeeded.
    fn git_ok(dir: &std::path::Path, args: &[&std::ffi::OsStr]) {
        let out = devflow_core::test_support::git_command(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A real checkout at `<base>/checkout` with one commit and `.devflow/`,
    /// plus a linked worktree at `<checkout>/.worktrees/phase-9`. With
    /// `separate_git_dir`, the checkout is made by
    /// `git init --separate-git-dir <base>/storage`, so its `.git` is a file
    /// and the common git dir is not named `.git`. Returns
    /// `(checkout, worktree)`.
    fn checkout_with_linked_worktree(
        base: &std::path::Path,
        separate_git_dir: bool,
    ) -> (PathBuf, PathBuf) {
        use std::ffi::OsStr;
        let os = |s: &'static str| OsStr::new(s);
        let checkout = base.join("checkout");
        let storage = base.join("storage");
        std::fs::create_dir_all(base).unwrap();
        let mut init = vec![os("init"), os("-q")];
        if separate_git_dir {
            init.extend([os("--separate-git-dir"), storage.as_os_str()]);
        }
        init.push(checkout.as_os_str());
        git_ok(base, &init);
        for (key, value) in [
            ("user.email", "devflow@example.com"),
            ("user.name", "DevFlow Tests"),
            ("commit.gpgsign", "false"),
            ("core.hooksPath", "/dev/null"),
        ] {
            git_ok(&checkout, &[os("config"), os(key), os(value)]);
        }
        std::fs::write(checkout.join("README"), "fixture\n").unwrap();
        git_ok(&checkout, &[os("add"), os("README")]);
        git_ok(&checkout, &[os("commit"), os("-q"), os("-m"), os("init")]);
        std::fs::create_dir_all(checkout.join(".devflow")).unwrap();
        let worktree = checkout.join(".worktrees/phase-9");
        git_ok(
            &checkout,
            &[os("worktree"), os("add"), os("-q"), worktree.as_os_str()],
        );
        (checkout, worktree)
    }

    /// #420 item 1: a linked worktree of a `git init --separate-git-dir`
    /// checkout resolves to that checkout, as the conventional `.git` case
    /// does.
    #[test]
    fn project_root_resolves_a_separate_git_dir_linked_worktree_to_its_checkout() {
        let dir = tempfile::tempdir().unwrap();
        let (checkout, worktree) = checkout_with_linked_worktree(dir.path(), true);
        assert!(
            checkout.join(".git").is_file(),
            "--separate-git-dir leaves a `.git` file in the checkout"
        );
        assert_eq!(
            project_root(worktree).unwrap(),
            checkout.canonicalize().unwrap()
        );

        // Negative control: a linked worktree of another separate-git-dir
        // repo (a different common git dir), nested inside the checkout, stops
        // at its own root.
        let (foreign_checkout, _) = checkout_with_linked_worktree(&dir.path().join("other"), true);
        let foreign_wt = checkout.join("scratch/foreign-wt");
        git_ok(
            &foreign_checkout,
            &[
                std::ffi::OsStr::new("worktree"),
                std::ffi::OsStr::new("add"),
                std::ffi::OsStr::new("-q"),
                foreign_wt.as_os_str(),
            ],
        );
        assert_eq!(
            project_root(foreign_wt.clone()).unwrap(),
            foreign_wt.canonicalize().unwrap()
        );
    }

    /// #420 item 2: an empty `.git/` directory (no `HEAD`) is not a
    /// repository, so the walk goes past it to the `.devflow/` root.
    #[test]
    fn project_root_walks_past_an_empty_git_dir() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join(".devflow")).unwrap();
        std::fs::create_dir_all(root.join("src/.git")).unwrap();
        assert_eq!(
            project_root(root.join("src")).unwrap(),
            root.canonicalize().unwrap()
        );
    }

    /// #420 item 3: a linked worktree under a non-UTF-8 directory name routes
    /// to its checkout like a UTF-8 one.
    #[cfg(unix)]
    #[test]
    fn project_root_follows_a_linked_worktree_at_a_non_utf8_path() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join(std::ffi::OsStr::from_bytes(b"wt-\xff"));
        let (checkout, worktree) = checkout_with_linked_worktree(&base, false);
        assert!(checkout.to_str().is_none(), "the fixture path is non-UTF-8");
        assert_eq!(
            project_root(worktree).unwrap(),
            checkout.canonicalize().unwrap()
        );
    }

    /// The `fallback_agents` a `devflow start` command line parses to.
    fn start_fallback(args: &[&str]) -> Result<Vec<AgentKind>, clap::Error> {
        let cli = Cli::try_parse_from(args)?;
        let Command::Start {
            fallback_agents, ..
        } = cli.command
        else {
            panic!(
                "`devflow start` parsed to another command: {:?}",
                cli.command
            );
        };
        Ok(fallback_agents)
    }

    /// The `devflow start` base command line the fallback flag tests extend.
    const START_BASE: [&str; 8] = [
        "devflow",
        "start",
        "--phase",
        "51",
        "--agent",
        "claude",
        "--mode",
        "supervise",
    ];

    /// FAIL-01 (D-01): `--fallback-agent` is repeatable on `start`, and the
    /// rotation keeps the order the flags were given.
    #[test]
    fn start_accepts_a_repeated_fallback_agent_flag() {
        let mut args = START_BASE.to_vec();
        args.extend_from_slice(&["--fallback-agent", "codex", "--fallback-agent", "pi"]);
        assert_eq!(
            start_fallback(&args).expect("a repeated flag parses"),
            vec![AgentKind::Codex, AgentKind::Pi]
        );
        let mut reversed = START_BASE.to_vec();
        reversed.extend_from_slice(&["--fallback-agent", "pi", "--fallback-agent", "codex"]);
        assert_eq!(
            start_fallback(&reversed).expect("a repeated flag parses"),
            vec![AgentKind::Pi, AgentKind::Codex],
            "the order is the flags' order"
        );
    }

    /// The `--reviewers` and `--review-rounds` a `devflow start` or `devflow resume`
    /// command line parses to.
    fn review_args(args: &[&str]) -> Result<(Vec<String>, Option<u32>), clap::Error> {
        let cli = Cli::try_parse_from(args)?;
        match cli.command {
            Command::Start {
                reviewers,
                review_rounds,
                ..
            }
            | Command::Resume {
                reviewers,
                review_rounds,
                ..
            } => Ok((reviewers, review_rounds)),
            other => panic!("parsed to neither start nor resume: {other:?}"),
        }
    }

    /// D-03, D-14 (289-R3 boundary): `--reviewers` takes a comma-separated or repeated
    /// list on `start` and `resume`, and `--review-rounds` takes a whole number from 1,
    /// so `--review-rounds 0` is a parse error and `--review-rounds 1` is the smallest cap.
    #[test]
    fn start_accepts_reviewers_and_review_rounds() {
        const START: [&str; 6] = ["devflow", "start", "--phase", "7", "--mode", "supervise"];
        let with = |extra: &[&'static str]| {
            let mut args = START.to_vec();
            args.extend_from_slice(extra);
            review_args(&args)
        };
        let both = (vec!["codex".to_string(), "agy".to_string()], Some(2));
        assert_eq!(
            with(&["--reviewers", "codex,agy", "--review-rounds", "2"]).expect("the flags parse"),
            both
        );
        assert_eq!(
            with(&[
                "--reviewers",
                "codex",
                "--reviewers",
                "agy",
                "--review-rounds",
                "2"
            ])
            .expect("a repeated flag parses"),
            both,
            "a repeated flag gives the same list"
        );
        assert_eq!(
            review_args(&[
                "devflow",
                "resume",
                "--phase",
                "7",
                "--reviewers",
                "codex,pi"
            ])
            .expect("resume takes the flag"),
            (vec!["codex".to_string(), "pi".to_string()], None)
        );
        assert_eq!(
            with(&[]).expect("both flags are optional"),
            (Vec::new(), None)
        );
        assert_eq!(
            with(&["--review-rounds", "1"]).expect("one round is the smallest cap"),
            (Vec::new(), Some(1))
        );
        assert!(
            with(&["--review-rounds", "0"]).is_err(),
            "--review-rounds 0 is a parse error"
        );
    }

    /// The `fallback_agents` a `devflow resume --phase 51` command line with `extra`
    /// parses to.
    fn resume_fallback(extra: &[&str]) -> Result<Vec<AgentKind>, clap::Error> {
        let mut args = vec!["devflow", "resume", "--phase", "51"];
        args.extend_from_slice(extra);
        let cli = Cli::try_parse_from(args)?;
        let Command::Resume {
            fallback_agents, ..
        } = cli.command
        else {
            panic!(
                "`devflow resume` parsed to another command: {:?}",
                cli.command
            );
        };
        Ok(fallback_agents)
    }

    #[test]
    fn resume_accepts_a_fallback_agent_flag() {
        assert_eq!(
            resume_fallback(&["--fallback-agent", "antigravity"]).expect("a known agent parses"),
            vec![AgentKind::Antigravity]
        );
        assert!(
            resume_fallback(&["--fallback-agent", ""]).is_err(),
            "an empty fallback is a parse error"
        );
        assert_eq!(
            resume_fallback(&[]).expect("the flag is optional"),
            Vec::<AgentKind>::new(),
            "omitting the flag re-arms nothing"
        );
    }

    /// FAIL-01 (D-03): `--fallback-agent` is repeatable on `resume`, and the
    /// replacement rotation keeps the order the flags were given.
    #[test]
    fn resume_accepts_a_repeated_fallback_agent_flag() {
        assert_eq!(
            resume_fallback(&["--fallback-agent", "codex", "--fallback-agent", "pi"])
                .expect("a repeated flag parses"),
            vec![AgentKind::Codex, AgentKind::Pi]
        );
    }

    #[test]
    fn start_accepts_a_fallback_agent_flag() {
        let with = |extra: &[&'static str]| {
            let mut args = START_BASE.to_vec();
            args.extend_from_slice(extra);
            start_fallback(&args)
        };
        assert_eq!(
            with(&["--fallback-agent", "codex"]).expect("a known agent parses"),
            vec![AgentKind::Codex]
        );
        assert!(
            with(&["--fallback-agent", ""]).is_err(),
            "an empty fallback is a parse error"
        );
        assert!(
            with(&["--fallback-agent", "nosuch"]).is_err(),
            "an unknown fallback is a parse error"
        );
        assert_eq!(
            with(&[]).expect("the flag is optional"),
            Vec::<AgentKind>::new(),
            "omitting the flag leaves no fallback"
        );
    }

    /// #495 (D-14): every command tolerates a closed stdout but the runner and the ask
    /// server, which keep std's print behaviour.
    #[test]
    fn a_closed_stdout_is_tolerated_by_every_command_but_the_runner_and_the_ask_server() {
        let tolerates = |args: &[&str]| {
            let cli = Cli::try_parse_from(args).unwrap_or_else(|error| panic!("{args:?}: {error}"));
            tolerates_closed_stdout(&cli.command)
        };
        assert!(
            !tolerates(&["devflow", "__runner", "--project", ".", "--phase", "54"]),
            "the runner keeps std's print behaviour"
        );
        assert!(
            !tolerates(&[
                "devflow",
                "__ask",
                "--project",
                ".",
                "--phase",
                "54",
                "--stage",
                "code",
                "--timeout-secs",
                "60",
                "--run-started-at",
                "2026-12-11T00:00:00Z",
            ]),
            "the ask server keeps std's print behaviour"
        );
        let tolerant: [&[&str]; 5] = [
            &["devflow", "status"],
            &[
                "devflow",
                "gate",
                "approve",
                "54",
                "--gate-id",
                "0123456789abcdef",
            ],
            &["devflow", "discard", "--phase", "54"],
            &["devflow", "cleanup"],
            &["devflow", "history"],
        ];
        for args in tolerant {
            assert!(tolerates(args), "{args:?} tolerates a closed stdout");
        }
    }

    /// Every `.rs` file under `dir`, recursively.
    fn rust_sources(dir: &std::path::Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read a source directory") {
            let path = entry.expect("read a source entry").path();
            if path.is_dir() {
                rust_sources(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                found.push(path);
            }
        }
    }

    /// #495 (D-14): `mod closed_stdout;` is main.rs's first module, under `#[macro_use]`,
    /// so its `println!`/`print!` shadow std's in every module of the binary; and no
    /// source of the binary touches the SIGPIPE disposition, so spawned agents, the
    /// runner and the ask server keep today's.
    #[test]
    fn the_closed_stdout_shadow_reaches_every_module_and_sigpipe_is_untouched() {
        let main: Vec<&str> = include_str!("main.rs").lines().collect();
        let first = main
            .iter()
            .position(|line| line.trim().starts_with("mod "))
            .expect("main.rs declares a module");
        assert_eq!(
            main[first].trim(),
            "mod closed_stdout;",
            "the first module main.rs declares is closed_stdout"
        );
        assert_eq!(
            first.checked_sub(1).map(|above| main[above].trim()),
            Some("#[macro_use]"),
            "closed_stdout is declared under #[macro_use]"
        );

        let token = ["SIG", "PIPE"].concat();
        let mut sources = Vec::new();
        rust_sources(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut sources,
        );
        assert!(
            sources.iter().any(|path| path.ends_with("main.rs")),
            "premise: the walk finds main.rs: {sources:?}"
        );
        let mut offenders = Vec::new();
        for path in &sources {
            let text = std::fs::read_to_string(path).expect("read a source file");
            for (index, line) in text.lines().enumerate() {
                if !line.trim_start().starts_with("//") && line.contains(&token) {
                    offenders.push(format!("{}:{}: {}", path.display(), index + 1, line.trim()));
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "a source names the {token} disposition: {offenders:#?}"
        );
    }
}
