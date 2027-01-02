# Quick Start

Get DevFlow running in your project.

## Installation

```bash
# Build and install from source
git clone https://github.com/denniyahh/devflow.git
cd devflow
cargo install --path crates/devflow-cli
```

## Set Your Project Up

DevFlow runs the phases of a GSD roadmap, so set GSD up first
(`/gsd-new-project`) and commit its `.planning/` directory. Phases start from an
integration branch, `develop` by default, and never from `main`. If your project
has only `main`, create one:

```bash
cd your-project
git switch -c develop main
```

Then set DevFlow up and check the result:

```bash
devflow init
devflow doctor
```

`init` names `develop` in `devflow.toml` as the branch phases start from, when
that branch holds the planning files. For another branch, run
`devflow init --base <branch>`; `init` lists the ones that have the files. It adds the ignore rules a run needs to `.gitignore` as one local
commit on that branch, and never pushes: when `origin` lacks that commit it prints
the `git push` line for you. If something is in the way it changes nothing in the
checkout and says what to do. `devflow.toml` stays out of git, so run `devflow init` once in
each clone. `doctor` lists what is missing in a `setup` section, with the
repair.

## Start a Phase

```bash
devflow start --phase 1 --agent claude --mode auto
```

Add `--dry-run` to see whether the start would be refused without launching
anything.

This creates a feature branch (in its own git worktree by default), launches
the run as a systemd user unit named from the project and the phase, and
persists that phase's progress to `.devflow/state-01.json` (state is
per-phase, not a single shared file). `start` launches the unit, then waits
up to 8 s for the run's next stop (the bound covers the wait, not the launch)
and exits 0, 1 or 75 like `devflow wait`, printing that one line; the run keeps
going after your shell exits. With lingering off it ends when
you log out (`loginctl enable-linger` turns lingering on), and a host without
a systemd user manager cannot launch a run.

## Watch and Stop

From any shell:

```bash
devflow status
devflow logs --phase 1 -f      # follow the agent's output
devflow stop --phase 1         # stop the run's unit
devflow resume --phase 1       # continue a stopped run as a new unit
```

## Finishing

A passing Validate can finish the run after any configured
[external review](../../OPERATIONS.md#external-review-before-a-run-finishes).
DevFlow keeps the worktree and the `feature/phase-NN` branch for you to
integrate. In `--mode supervise` the run pauses at a human gate before
it finishes:

```bash
devflow gate list
devflow gate approve 1 --note "lgtm"
```

Read the gate's text first: it says what approving does. When gaps remain, approve
runs a gap-closure pass and does not finish the run.

See the [operator reference](https://github.com/denniyahh/devflow/blob/develop/OPERATIONS.md)
for the full gate-answering reference.

## Prerequisites

- **Rust** stable (build from source)
- **git** 2.30+
- An installed AI agent (Claude Code, Codex, or Pi)
- A systemd user manager (`systemctl --user`), which runs each run's unit

Verify your setup:

```bash
devflow doctor
```
