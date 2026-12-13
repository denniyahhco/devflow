# Phase 55: Failover Generalized - Discussion Log

> **Audit trail only.** Do not use as input to planning, research, or execution agents.
> Decisions are captured in CONTEXT.md — this log preserves the alternatives considered.

**Date:** 2026-12-13
**Phase:** 55-failover-generalized
**Areas discussed:** Rotation configuration, Rotation semantics, Exhausted rotation and the relaunch budget, Utilization routing, Handoff prompt, Archive and fixtures, Folded issues
**Mode:** `/gsd-discuss-phase 55 --auto` (Claude Fable 5.2). No question was put to the operator; each selection below is Claude's recommended option. The auto-advance to `/gsd-plan-phase` was not taken: this project plans through `devflow start --until plan` (CLAUDE.md, Dogfooding).

---

## Rotation configuration

| Option | Description | Selected |
|--------|-------------|----------|
| Fallbacks after `--agent` | Repeatable `--fallback-agent`, toml list `fallback_agents`; the start stays `--agent` | ✓ |
| Full list including the start | `rotation = [claude, codex, pi]`; can contradict `--agent` |  |
| Keep one fallback, add a second key | Two overlapping surfaces |  |

**User's choice:** none; `--auto` selected the recommended option.
**Notes:** D-01. Changes operator surface: needs the operator's word before Code.

---

## Rotation semantics

| Option | Description | Selected |
|--------|-------------|----------|
| Each agent once, no wrap | Bounded by the list length | ✓ |
| Wrap around after resets | Needs per-agent reset tracking and a loop bound |  |

**User's choice:** none; `--auto` selected the recommended option.
**Notes:** D-02, D-03, D-04.

---

## Exhausted rotation and the relaunch budget (#547)

| Option | Description | Selected |
|--------|-------------|----------|
| 52's gate unchanged | Reset time and one automatic relaunch on the last agent; one per run | ✓ |
| Relaunch on the earliest reset | Track every member's reset time |  |
| Wider budget | One per stage or per limit window, with a loop bound |  |

**User's choice:** none; `--auto` selected the recommended option.
**Notes:** D-06. #547 stays open for the operator.

---

## Utilization routing

| Option | Description | Selected |
|--------|-------------|----------|
| Off unless a threshold is set; stage boundary only | One toml key, no default | ✓ |
| Default threshold on | Changes behaviour for every run with a rotation |  |
| Interrupt a stage in flight | Not what ROADMAP criterion 2 describes |  |

**User's choice:** none; `--auto` selected the recommended option.
**Notes:** D-08, D-09.

---

## Handoff prompt

| Option | Description | Selected |
|--------|-------------|----------|
| One block for all three reasons, shared with `resume --agent` | Canary refusal reaches it only through `resume --agent` | ✓ |
| Rotate automatically on canary refusal | Not in FAIL-01..06 |  |

**User's choice:** none; `--auto` selected the recommended option.
**Notes:** D-10, D-11.

---

## Archive and fixtures

| Option | Description | Selected |
|--------|-------------|----------|
| First non-allowed event per run, verbatim | One file under `.devflow/history/` | ✓ |
| First ever per project | Later shape changes go unrecorded |  |
| Every non-allowed event | Unbounded files |  |

**User's choice:** none; `--auto` selected the recommended option.
**Notes:** D-13, D-14. The recorded live event the fixtures are checked against does not exist yet.

---

## Folded issues

| Option | Description | Selected |
|--------|-------------|----------|
| #274: deprecated thin wrapper | Additive; removal waits for the major release | ✓ |
| #274: remove now | A semver break in the published crate |  |

**User's choice:** none; `--auto` selected the recommended option.
**Notes:** D-15, D-17.

---

## Claude's Discretion

Key and event names, prompt wording, archive file name, state field shape, plan and wave layout.

## Deferred Ideas

Earliest-reset relaunch and a wider relaunch budget (#547); automatic rotation on canary refusal; `devflow_ask` for opencode, hermes and antigravity; wrap-around rotation.
