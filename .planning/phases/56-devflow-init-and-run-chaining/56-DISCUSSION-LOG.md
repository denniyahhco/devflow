# Phase 56: devflow init and run chaining - Discussion Log

> **Audit trail only.** Do not use as input to planning, research, or execution agents.
> Decisions are captured in CONTEXT.md — this log preserves the alternatives considered.

**Date:** 2026-12-27
**Phase:** 56-devflow-init-and-run-chaining
**Mode:** `--auto`: every area selected, recommended option taken, nothing asked
**Areas discussed:** Base branch in a main-only repository, What init writes and commits, doctor's checks and exit
status, --base semantics, One spelling for the base name, Typed stops in wait, Validate gate text

---

## Base branch in a main-only repository

| Option | Description | Selected |
|--------|-------------|----------|
| Explicit flag, no push | `init --create-base <branch>`; prints the push command | ✓ |
| Create and push `develop` | What #261's 2026-12-04 comment suggests |  |
| Interactive prompt | DevFlow has no prompts, and an agent could not answer one |  |

**User's choice:** none; [auto] picked the recommended option
**Notes:** A start accepts a base with no remote counterpart, so the push is not needed to launch.

---

## What init writes and commits

| Option | Description | Selected |
|--------|-------------|----------|
| Commit `.gitignore` only; ignore `devflow.toml` | Tree ends clean, and no branch name leaks to other checkouts | ✓ |
| Commit both files | A personal branch name could reach `develop` |  |
| Leave both uncommitted | `doctor` would warn about a dirty tree right after `init`, and worktrees would miss the ignore lines |  |
| Use `.git/info/exclude` | No commit needed, but other clones get nothing |  |

**User's choice:** none; [auto] picked the recommended option
**Notes:** `develop` in this repository already ignores `devflow.toml`.

---

## doctor's checks and exit status

| Option | Description | Selected |
|--------|-------------|----------|
| Check effects, exit 0 | Same functions as `init`; `start` does the refusing | ✓ |
| Exit non-zero on a failed check | Changes what callers of `doctor` see today |  |

**User's choice:** none; [auto] picked the recommended option
**Notes:** The effect check and enforcement in `start` are operator decisions from 2026-09-18.

---

## --base semantics

| Option | Description | Selected |
|--------|-------------|----------|
| Per run, `start` only | Recorded in the run state; a resume keeps it | ✓ |
| Also on `resume` | A run's fork point cannot move |  |

**User's choice:** none; [auto] picked the recommended option
**Notes:** No merge target to design: DevFlow has had no merge step since Phase 52.

---

## One spelling for the base name

| Option | Description | Selected |
|--------|-------------|----------|
| Refuse a name git reads as something else | One check covers every use of the raw name | ✓ |
| Fork from `refs/heads/<base>` | Fixes the fork only; the other readers still use the raw name, and `git checkout refs/heads/x` detaches HEAD |  |

**User's choice:** none; [auto] picked the recommended option
**Notes:** Probed: a tag sharing the base's name makes the fork fail as ambiguous.

---

## Typed stops in wait

| Option | Description | Selected |
|--------|-------------|----------|
| `--json` with `kind` | Reuses the 13 stop names already in the code | ✓ |
| New exit codes | Breaks the operator's 0/1/75 map that agents loop on |  |

**User's choice:** none; [auto] picked the recommended option
**Notes:** #423 allows either form.

---

## Validate gate text

| Option | Description | Selected |
|--------|-------------|----------|
| Route per gate kind, with a re-read note | Says what approve does now, and that a changed status decides | ✓ |
| Keep the generic rule and add an example | Still opens with "finishes the run" |  |

**User's choice:** none; [auto] picked the recommended option
**Notes:** Text only; no route changes.

---

## Claude's Discretion

Message wording, module placement, the JSON key and new kind names, and whether `devflow-core` needs an additive item.

## Deferred Ideas

#635 (settings review and update path), `--through` (Phase 57), pushing and scaffolding from `init`.
