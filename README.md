# DevFlow

**An opinionated take on AI-driven development — not a universal agent platform, just the workflow that actually holds up under real, unattended use.**

[![CI](https://github.com/denniyahh/devflow/actions/workflows/ci.yml/badge.svg)](https://github.com/denniyahh/devflow/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-stable-orange.svg)](https://www.rust-lang.org)

DevFlow bakes in the specific methods and guardrails one developer converged on after running coding agents against real work: worktree isolation, gated human checkpoints, never-silent failure handling, and durable state that survives a crash or a `kill -9`. It isn't trying to be a lowest-common-denominator platform for every agent and every workflow — it's the system that solved the pain points that kept recurring with looser, more "flexible" tooling.

## The Problem

You use AI coding agents (Claude Code, Codex, Pi) to build features. But every phase requires the same tedious mechanical work:

1. Create a feature branch
2. Launch the agent with the right command
3. Wait for it to finish
4. Run tests and lints
5. Update docs
6. Bump the version
7. Create a release branch and PR
8. Merge to main/develop
9. Clean up merged branches

DevFlow handles all of this. You say `devflow start --phase 3 --agent claude --mode auto` and walk away.

> **Where the automation stops.** Steps 1–6 and 9 are automated end to end. The
> release cut itself — opening the `develop` → `main` PR, tagging, and publishing
> — is deliberately still manual; `scripts/cut-release.sh check` runs the preflight
> but does not execute the release.
>
> **If you squash-merge `develop` → `main`,** be aware that the squash commit has
> no parent link back to `develop`, so `develop` never learns `main` moved and your
> *next* release will conflict against a stale merge-base. `scripts/cut-release.sh check`
> detects this (`origin/main is NOT an ancestor of HEAD`), but DevFlow does not yet
> ship the repair. Until it does, merge `main` back into `develop` after each
> release with a real merge commit:
>
> ```bash
> git checkout develop
> git merge -X ours origin/main      # -X ours: develop's content wins; history-link only
> # verify this changed nothing:
> git diff --stat origin/main..HEAD  # inspect before pushing
> ```
>
> Confirm it worked with `git merge-base --is-ancestor origin/main origin/develop`.
> A real merge is required — squashing this step collapses the two parents and
> discards the link, which is the whole point.

## Quick Start

```bash
# Install
curl -fsSL https://raw.githubusercontent.com/denniyahh/devflow/main/scripts/install.sh | bash

# Or build from source
cargo install devflow

# Set the project up, once per checkout
cd your-project
devflow init

# Start working on Phase 3 with Claude Code in auto mode
devflow start --phase 3 --agent claude --mode auto

# Check status and watch the agent, from any shell
devflow status
devflow logs --phase 3 -f

# Answer a gate, or stop the run
devflow gate approve 3 --note "lgtm"
devflow stop --phase 3
```

Each run is a systemd user unit named from the project and the phase: `start` and `resume` launch it, then wait up to 8 s for the run's next stop (the bound covers that wait, not the launch) and exit 0, 1 or 75 like `devflow wait`, printing that one line; the run keeps going after the shell exits. With lingering off (`loginctl enable-linger` turns it on) the run ends at logout, and on a host without a systemd user manager `start` refuses to launch. See [OPERATIONS.md](OPERATIONS.md#run-shape).

## Pipeline

```
Plan → Code → Validate
```

The 3-stage pipeline is driven by GSD-native execution. State is persisted per-phase to `.devflow/state-NN.json` and survives restarts. After a passing Validate and any configured [external review](OPERATIONS.md#external-review-before-a-run-finishes), DevFlow can finish and keep the worktree and branch for integration. `--mode auto` runs unattended until it reaches a gate. `--mode supervise` also requires human approval before finishing.

## Architecture

```
crates/
├── devflow-core/     ← Library: state machine, config, git, versioning, agent adapters
└── devflow-cli/      ← Binary: thin CLI wrapper around core
```

**Key design decisions:**

- **Opinionated, not universal** — Claude Code, Codex, and Pi are supported today through the modular `AgentDriver` contract, but DevFlow is built around specific workflow decisions, not a lowest-common-denominator abstraction over every agent. Adding a supported agent follows a small checklist — see [ARCHITECTURE.md](ARCHITECTURE.md#extension-points--adding-an-agent).
- **Worktree isolation by default** — agents run in isolated git worktrees (`.worktrees/phase-NN/`) unless `--no-worktree` is passed, preventing cross-phase contamination.
- **One user unit per run** — a runner under the systemd user manager runs the stages, waits at gates and auto-advances the state machine; `devflow stop` stops the unit. No cron, no polling, no tmux.
- **Four-layer evaluation** — operator-declared external post-conditions can fail a stage before agent-controlled signals; ordinary work then uses `DEVFLOW_RESULT`, exit code + commit count, and the final commit heuristic.
- **Per-stage prompts** — a `StageIntent` carries each stage's data (phase, fix kind) with no agent-specific syntax; each driver's `render_prompt` turns it into its own instruction (Claude renders the legacy slash-command text; Codex/Pi render a workflow-file reference).

## Agent Protocol

Agents communicate completion through the `DEVFLOW_RESULT` marker in stdout:

```
DEVFLOW_RESULT: {"status": "success", "commits": 3, "summary": "added tests"}
```

The Validate stage additionally requires a `verdict` field (`"pass"` or `"gaps"`) — a bare `status: success` is not enough to finish the run; only `verdict: "pass"` is.

DevFlow evaluates agent output in four layers:

| Layer | Method | Authority |
|---|---|---|
| 0. External verification | Run PLAN-frontmatter `external_verify` commands only when they exactly match the operator-approved JSON command array | Authoritative failure |
| 1. Marker | Parse `DEVFLOW_RESULT` JSON from stdout | Authoritative for ordinary plans |
| 2. Exit code + commits | Exit 0 **and** commits on the feature branch = success; otherwise failed | Fallback |
| 3. Commit heuristic | Exit code unknown: commits exist = probable success (with warning) | Last resort |

In Claude's stream, DevFlow checks the final turn's latest top-level `rate_limit_event` for `rate_limit_info.status` set to `rejected` and its final top-level result for subtype `error_rate_limit`. For a single Claude JSON document, it checks for subtype `error_rate_limit` or a numeric 429 in `api_error_status`, `status`, or `status_code`. A Codex `turn.failed` that carries one of Codex's quota messages counts as a rate limit too, unless the capture also holds a Claude `system`, `user` or `assistant` event or an Antigravity `init` event. When Plan, Code or Validate is rate-limited and the run's fallback rotation has an unused member (`--fallback-agent`, repeatable, in order, or `fallback_agents = ["codex", "pi"]` in `devflow.toml`), the next member takes over the run and relaunches that stage in the same worktree on the same branch; a later denial hands it to the member after that, and the rotation is walked once. A member refused at the handoff is passed over for the next, and a relaunch that fails after a handoff stops at the stage's gate, or aborts the run when it is at the infra-failure ceiling. With `rotate_at_utilization` set in `devflow.toml`, a Claude stage whose quota utilization reached it hands the next stage to the next member before any denial. Otherwise (no rotation, or every member used or refused) the run waits at the stage's gate, which names `devflow resume --phase N` and the reset time when the denial carried one, and says the rotation is exhausted once the run has used or refused a member. See [OPERATIONS.md](OPERATIONS.md#rate-limit-failover).

## Commands

### Core Workflow

| Command | Description |
|---|---|
| `devflow start --phase N --agent X --mode auto\|supervise [--base <branch>] [--no-worktree] [--dry-run]` | Begin a phase: branch/worktree from the project's base branch, or from `--base` → launch the run as a user unit → wait up to 8 s for its next stop (the bound covers the wait, not the launch) and exit 0, 1 or 75 like `devflow wait`, printing that one line |
| `devflow status [--verbose]` | One headline per phase: its stage, what it is doing or waiting on and for how long, its mode, agent and age; a waiting question with its lettered options, what Jev did with it, and the one command that answers it; and only the facts that need you. `--verbose` prints the full detail: project root, runner pid, fallback, worktree path, and every open branch and worktree. Colour is on only when stdout is a terminal and `NO_COLOR` is unset or empty |
| `devflow gate list` | List gates awaiting a response |
| `devflow gate approve\|reject <phase> [--stage STAGE] [--note "..."] [--gate-id ID]` | Answer a gate: a point where a run stops for your answer |
| `devflow logs [--phase N] [--follow] [--stderr] [--attempt K]` | Print or follow (`-f`) an agent's captured output for a phase; a `devflow_ask` call waiting for an answer prints one waiting line and one closing line on stderr instead of a heartbeat every 30 s. `--attempt K` prints a finished launch's kept stdout. `devflow history` shows K as the launch's number among the phase's launches, and pruning old output never changes it. If the attempt was pruned, the error names the attempts still kept. |
| `devflow wait --phase N [--for <seconds>] [--json] [PROJECT]` | Wait for the run's next stop point, so you know when to act: the run lives in a systemd user unit and keeps going after `start`, `resume` and `gate answer` return. Each call is bounded, 8 s by default or `--for` 1-600 s (0 or more than 600 is refused), under the 10 s after which Codex and Antigravity move a tool call to the background, and prints the stop in one line: exit 0 at a stop that expects an answer or a resume, 1 at a failure, 75 while it is still running. `--json` prints one JSON object instead, whose `kind` tells an open gate from a pause or a finished run, which exit 0 alone does not. It only reads, so on 75 call it again. The wait inside `start`, `resume` and the gate answers stays 8 s |
| `devflow resume --phase N` | Continue a stopped or paused run from its saved stage, as a new unit |
| `devflow stop --phase N [PROJECT]` | Stop the phase's run by stopping its user unit; `resume` continues it |
| `devflow history [N] [--verbose]` | A phase's run grouped by stage at the local clock: each launch labelled (`Code, relaunch after rate limit`), each gate with why it fired and how long it waited, each question on one line (`devflow ledger N` has the detail), and a kept launch's output as `devflow logs --phase N --attempt K`. DevFlow's internal events are hidden; `--verbose` prints every event with its capture and review evidence |
| `devflow cleanup` | Remove what a run record names once it is safe (a finished run's recorded worktree and state, a dead start's reservation, a recorded phase's merged `feature/phase-NN`); keep every worktree and branch no run record names, naming the verb that removes it |

### Setup & Recovery

| Command | Description |
|---|---|
| `devflow init [--base <branch>]` | Set a GSD project up for DevFlow: commit the ignore rules its runs need and name its base branch in `devflow.toml` |
| `devflow discard --phase N` | Remove a phase's worktree, run state, branch, and the gate files and hold temps a killed run left, after listing them; refuses a live run |
| `devflow doctor [--json]` | Check that the required tools and agents are installed and that the project is set up, naming the repair for each problem; it changes nothing in the project |

## Configuration

DevFlow stores runtime state per-phase in `.devflow/state-NN.json` (git-ignored). Run `devflow init` once in each checkout: it names the project's base branch in `devflow.toml` and commits the ignore rules a run needs. Workflow choices remain CLI flags; `devflow.toml` can also hold a few reliability settings:

```toml
capture_retention = 5
external_verify_enabled = true
```

PLAN-declared verification shell is agent-writable and requires explicit
operator authorization bound to the reviewed bytes, for example
`DEVFLOW_TRUST_EXTERNAL_VERIFY='["test -f shipped.txt"]'`. Changed commands
fail closed without execution.

Key flags:

| Flag | Description |
|---|---|
| `--phase N` | Phase number to execute |
| `--agent claude\|codex\|pi` | Agent to launch |
| `--mode auto\|supervise` | `auto` can finish after a passing Validate and any configured [external review](OPERATIONS.md#external-review-before-a-run-finishes). `supervise` also requires human approval before finishing |
| `--no-worktree` | Run directly in the primary checkout instead of an isolated worktree (worktree is the default) |
| `--base <branch>` | Fork this run from another local branch than the project's base, and measure it against that branch |

Gate responses and unattended-run notifications are file-based: a fired gate writes `.devflow/gates/NN-{stage}.json`, which names the gate's `gate_id`, and (if `DEVFLOW_GATE_NOTIFY_CMD` is set) runs that command with `DEVFLOW_GATE_PHASE`/`DEVFLOW_GATE_STAGE`/`DEVFLOW_GATE_CONTEXT` in its environment. `devflow gate approve|reject` fill the answer in for you (`--gate-id <ID>` binds it to the gate `gate list` or `gate show` displayed), first moving aside an answer in that gate's own slot that does not bind to it. To answer by hand, copy `gate_id` from the gate file and publish `.devflow/gates/NN-{stage}.{gate_id}.response.json` with `{"gate_id": "...", "approved": true, "note": "..."}` (`approved` is `true` or `false`, `note` is optional), writing it under another name and renaming it into place, because a partly written file is set aside. An answer with a missing or other id is never consumed or deleted: it is set aside as `NN-{stage}.{gate_id|noid}.{secs}.{pid}.{seq}.quarantined.json`, listed by `devflow status` and `devflow doctor`, and stays until you remove it by hand.

The poll timeout defaults to 3 days and is configurable via `DEVFLOW_GATE_TIMEOUT_SECS`; it bounds how long a run waits at the gate, not how long you have to answer, and the run holds no lock while it waits. The gate file never expires, but past the timeout the run has ended at that gate: `devflow resume` reruns the stage and asks again, setting any unused answer aside and reporting it. See [OPERATIONS.md](OPERATIONS.md#answering-gates).

`DEVFLOW_CAPTURE_RETENTION` and `DEVFLOW_EXTERNAL_VERIFY_ENABLED` override the
corresponding TOML values.

## Supported Agents

| Agent | CLI | Flag |
|---|---|---|
| Claude Code | `claude` | `--agent claude` |
| OpenAI Codex | `codex` | `--agent codex` |
| Pi | `pi` | `--agent pi` |

Agents must be installed separately. Run `devflow doctor` to verify availability.

## Requirements

- **Rust** stable, edition 2024 (build from source) — see `rust-toolchain.toml`
- **git** 2.30+
- **A POSIX shell** (sh/bash)
- **A systemd user manager** (`systemctl --user`), systemd 254 or later, to launch runs; lingering keeps a run alive past logout

Agents (Claude Code, Codex, Pi) must be installed separately. See [DEPENDENCIES.md](DEPENDENCIES.md) for the full matrix.

## Installation

```bash
# Option 1: One-command install (recommended)
curl -fsSL https://raw.githubusercontent.com/denniyahh/devflow/main/scripts/install.sh | bash

# Option 2: Cargo install
cargo install devflow

# Option 3: Build from source
git clone https://github.com/denniyahh/devflow.git
cd devflow
cargo build --release
cp target/release/devflow ~/.local/bin/
```

Verify your setup:

```bash
devflow doctor
```

## Documentation

- [DEPENDENCIES.md](DEPENDENCIES.md) — full dependency matrix
- [ARCHITECTURE.md](ARCHITECTURE.md) — design documentation
- [OPERATIONS.md](OPERATIONS.md) — operator reference (gate protocol, env vars, `.devflow/` file inventory)
- [CONTRIBUTING.md](CONTRIBUTING.md) — how to contribute
- [CHANGELOG.md](CHANGELOG.md) — version history

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). PRs welcome.

## License

MIT OR Apache-2.0 — see [LICENSE](LICENSE).
