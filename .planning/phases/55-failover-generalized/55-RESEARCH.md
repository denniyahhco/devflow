# Phase 55: Failover Generalized - Research

**Researched:** 2026-12-14
**Domain:** Rust supervisor internals: rate-limit classification, stream capture, persisted run state, agent handoff, prompt assembly
**Confidence:** HIGH for in-repo mechanics (every claim read at HEAD `997aa31`); MEDIUM for Codex's quota payload (upstream source, not a live capture); LOW for Claude utilization semantics below the warning threshold (community reports plus 416 local events, no denial ever captured)

<user_constraints>
## User Constraints (from CONTEXT.md)

### Locked Decisions

### Provenance (read this first)
This discuss ran in `--auto`: no question was put to the operator. Every decision below is one of:
- **[operator]**: already decided by the operator in ROADMAP.md, REQUIREMENTS.md or an earlier CONTEXT, cited.
- **[auto]**: Claude's recommended option, selected without the operator. It is a recommendation, not an operator
  decision.
- **[operator 2026-12-14]**: an [auto] choice that changes DevFlow's operator surface or run behaviour, revised after
  the context review and approved by the operator (rule 2026-12-07: such a change needs the operator's word). These are
  D-01, D-02, D-06, D-08, D-13 and D-14.

### Rotation configuration surface
- **D-01 [operator 2026-12-14]:** The rotation is the ordered list of agents that follow the starting agent. The
  start stays `--agent`. `--fallback-agent <agent>` becomes repeatable, and the order given is the rotation order;
  `devflow.toml` gets a list key `fallback_agents = ["codex", "pi"]`, and the flag wins when given (Phase 51 R-3's
  rule). No environment variable (51 R-3). The single-value `fallback_agent` key is not read (operator 2026-10-12: no
  migration work), but a `devflow.toml` that still carries it is refused with a one-line "rename `fallback_agent` to
  `fallback_agents`" error, because unknown keys are otherwise ignored (`config.rs` "Unknown keys are ignored") and a
  silently dropped fallback breaks the loader's fail-hard rule for fallbacks (`config.rs` fallback_agent doc). In
  `devflow-core` the change is additive: a new list field on `State` (with `#[serde(default)]`) and a new config
  accessor; the existing `pub` `State.fallback_agent`, `State.fallback_consumed` and `config::fallback_agent` stay,
  deprecated, so `cargo semver-checks --release-type minor` passes. Rejected alternative: a list that includes the
  starting agent, which can contradict `--agent`.
  — **Reversibility:** costly — the flag, the toml key and the persisted state field are operator surface and state
  format.
- **D-02 [operator 2026-12-14]:** No wrap-around: an armed rotation is walked once, in order, and an agent appears in it
  at most once. A rotation member equal to the agent the run is on, or listed twice, is refused at `start`/`resume`
  naming the duplicate (51 D-02 widened). An explicit `resume --fallback-agent ...` arms a new rotation and may name an
  agent that was used earlier in the run (D-03); "once per run" is not a rule. The launch-time checks that exist today
  apply to every member and stay best effort: binary installed, `devflow_ask` registration, driver health
  (`preflight.rs`; the 51 D-03 launch-shape check was removed in 54.3, #393). The full preflight runs again at each
  handoff (51 D-07).
- **D-03 [auto]:** `devflow resume --fallback-agent ...` replaces the remaining rotation and re-arms it, as it
  re-arms a spent fallback today (51 D-01, 54.8 D-13/#299). `resume --agent <x>` stays a handoff with reason
  `resume --agent`.
- **D-04 [auto]:** `devflow status` shows the rotation in place of `fallback: armed|spent|none`: the agents still
  unused, in order, and the ones spent. Wording is the planner's, kept to one line.

### Handoff at every stage (FAIL-01)
- **D-05 [operator]:** A denial at Plan, Code or Validate hands the run to the next unused rotation member in the
  same worktree on the same branch; a second denial hands it again; an exhausted rotation ends at the rate-limit
  gate. Control: no rotation → the first denial ends at that gate; Phase 51's single-hop test passes as a rotation
  of length one (ROADMAP Phase 55 criterion 1; supersedes 51 R-2).
- **D-06 [operator 2026-12-14]:** The exhausted-rotation gate is 52's gate unchanged: it names the reset time and
  resume command of the agent the run is on (the last one denied), and its one automatic relaunch goes to that agent
  (52 D-15, D-16). The budget stays one automatic relaunch per run; #547 (whether that budget is right) stays open for
  the operator. A rotation exhausted by a utilization handoff (D-08) has no denial and so no reset time: it ends at a
  plain blocking gate with no timer, as 52 treats a denial without `resetsAt` (52-CONTEXT: "nothing is guessed"). The
  gate text says the rotation is exhausted and lists the agents spent. Controls: a known reset arms the timer; no reset
  gives a plain gate; a spent budget gives a plain gate; an operator answer racing the timer launches once. Rejected for
  now: relaunching on whichever rotation member resets first, which needs every member's reset time tracked.
- **D-07 [auto]:** Carried from Phase 51 and applied to every stage: the tree is handed over as-is (D-10); a hop does
  not count toward the infra ceiling (D-06); a handoff refused at runtime falls through to the next member, and
  when none is left to the gate, with an `agent_handoff_refused` event per refusal (D-07); a relaunch that fails
  after the handoff is never silent (D-04); the recorded canary is invalidated at each handoff (D-04).
- **D-07a [auto]:** The interrupted operation is continued, not the stage's default prompt (51 D-09). Plan: a relaunch
  already finishes an unfinished Plan (54.7-10, #460); this phase checks that a handoff takes that path, not that it
  rebuilds it. Code: a handoff during a gaps-only pass (`FixType::GapsOnly`) reruns the gaps pass (control: a plain
  Code handoff runs execute-phase). Validate: a handoff reruns validation. There is no "audit-fix" workflow; the
  earlier wording was wrong. Mechanism is the planner's.
- **D-07b [auto]:** A Codex denial must be classified as a rate limit before a hop can leave Codex. Today a Codex
  `turn.failed` becomes `AgentStatus::Failed` whatever its `error.message` says (`agent_result.rs`, the
  `turn.failed` branch), so a 429 from Codex takes the failure gate, not the rotation. The plan adds that
  classification and tests a two-hop rotation whose second leg is Codex's native JSONL; control: an ordinary
  `turn.failed` still takes the failure gate. The real Codex quota payload is unverified (reviewer finding, codex lane).

### Utilization-aware routing (FAIL-02)
- **D-08 [operator 2026-12-14]:** Off unless configured: there is no default threshold. One `devflow.toml` key sets it
  (name is the planner's, e.g. `rotate_at_utilization = 0.9`); a value outside `0 < x < 1` is refused; no flag and no
  environment variable. The predicate: the highest utilization on the last top-level `rate_limit_event` of the stage's
  capture, taken over `rate_limit_info.utilization` and every `unifiedWindows.*.utilization` (a real event carries
  both, e.g. top-level 0.77 with `five_hour` 0.11 and `seven_day` 0.77: phase 44 evidence
  `dogfood-run-01-define-stdout.jsonl` line 11). It is checked when the next stage actually launches, including after
  a `resume` or a `--until`/pause stop, never mid-stage (ROADMAP criterion 2). An agent whose stream carries no such
  telemetry never routes early; with no unused rotation member left, the run continues on the current agent. A
  utilization handoff spends the agent it leaves, like a denial (D-02). Controls: below threshold stays; windows that
  disagree route on the highest; an out-of-range threshold is refused.
- **D-09 [operator]:** The event log records the handoff with utilization, not denial, as its reason. Control:
  telemetry below the threshold keeps the next stage on the same agent (ROADMAP criterion 2).

### What the agent taking over is told (FAIL-03)
- **D-10 [operator]:** The relaunched agent's prompt names the agent it takes over from, why (denial, utilization,
  canary refusal), and that the tree may hold that agent's uncommitted work which must not be discarded, verbatim
  in the captured prompt. Control: a first launch with no handoff carries none of that text (ROADMAP criterion 3).
- **D-11 [auto]:** One sentence block, built in one place for every reason, and also used by
  `resume --agent`, which carries its own reason ("operator resume --agent") rather than borrowing one of the three.
  The block is rebuilt from persisted state at relaunch, so a restart between the handoff commit and the relaunch keeps
  it (control: interrupt after the handoff commit, resume, inspect the replacement's prompt). A canary refusal does not rotate by itself: that reason reaches the prompt only through
  `devflow resume --agent <other>` after a refusal. Automatic rotation on canary refusal is not in FAIL-01..06.

### Classifier, archive and fixtures (FAIL-04, FAIL-05)
- **D-12 [operator]:** Both torn-line orders classify as torn, never `RateLimited`, each with its own named test
  and a paired control where the complete line does classify as `RateLimited` (ROADMAP criterion 4). FAIL-04 and
  FAIL-05 can be the phase's first wave (ROADMAP sequencing note).
- **D-13 [operator 2026-12-14]:** In each stream capture, the first top-level `rate_limit_event` whose status is a
  denial (neither `allowed` nor `allowed_warning`) is archived verbatim as one file under `.devflow/history/`, named
  for the phase, stage and time, where capture-retention pruning cannot delete it (the planner checks the pruning
  code; a reviewer reported `prune_history` trims the per-phase capture directory, unverified). Per capture, as
  FAIL-05 says ("first ... seen in a stream capture"), not per run. `allowed_warning` is excluded because real Claude
  streams emit it on every turn past 75% utilization (phase 44 evidence, line 11), which would otherwise archive a
  warning and never the denial; this narrows FAIL-05's "non-`allowed`" wording (operator 2026-12-14). Controls: an
  `allowed` or `allowed_warning` event is not archived; a second capture's first denial is archived; re-reading the
  same capture does not write a second file.
- **D-14 [operator 2026-12-14]:** The denial fixtures are checked against the field set of the committed live
  `rate_limit_event` in `.planning/milestones/v2.8.0-phases/44-codex-end-to-end-verification/44-evidence/dogfood-run-01-define-stdout.jsonl`
  (an `allowed_warning` event with `utilization` and `unifiedWindows`), flipping only `status`, as the existing
  synthetic-denial fixture does. No live denial capture and no operator checkpoint are needed for the field-set check.
  The 2026-11-08 probe's event is synthetic and is not a source. A real denial archived by D-13 during the phase, if
  one occurs, is added as a further fixture.
- **D-15 [auto]:** Folded classifier issues: #272 the single-document classifier matches top-level fields only, as
  OPERATIONS.md promises (check OPERATIONS.md's current wording first); #274 `capture_shows_rate_limit_denial` is
  already a thin wrapper over `capture_rate_limit_denial`, so it only gains `#[deprecated]` (additive; removal waits
  for a release that allows it); #169 is settled by D-12's tests. #548 (end leftover process-group members before the
  bounded stdout wait) is a stop-path ordering change on its own, not part of FAIL-04: an escaped (`setsid`) writer is
  out of reach of a group kill, so FAIL-04's tests drive the real bounded reader with three cases (open pipe and no
  partial bytes, open pipe and a partial denial, the same denial complete).

### Canary re-run and remaining folded issues (FAIL-06)
- **D-16 [operator]:** A delivery canary refusal can be re-run for the same agent, and
  `devflow resume --agent <same>` says what it did. Today `resume` treats `--agent <same>` like no `--agent`
  (`pipeline_launch.rs`, the recorded-canary refusal), so the plan splits three cases: no `--agent` still refuses,
  `--agent <same>` re-runs the canary once, `--agent <other>` hands off. Control: a second refusal for the same agent ends at a gate
  again, not in a loop (ROADMAP criterion 5).
- **D-17 [auto]:** #287: every driver's health check has a deadline, at a handoff and in the `start`/`resume`
  preflight alike; a hung check is a refusal
  with its own event, tested with a hanging stub. #323: add the three missing tests (a non-Claude primary hop, the
  production gate-context render, a failed relaunch one short of the infra ceiling).

### Process steps
- **D-18 [informational]:** The phase is dogfooded (CLAUDE.md): `devflow start --phase 55 --agent claude --mode
  supervise --until plan`, then an external challenge-lens review of the plans on codex and Antigravity before Code.
  The review tier is stated in the phase notes when planning starts.
- **D-19 [informational]:** #433: time `cargo mutants --in-diff` once on this phase's diff during the diff review,
  then decide whether it runs on every Tier A review. #434: if this phase's VALIDATION.md has no "Before Code"
  section, remove the unused launch guard from the shared hook.

### Claude's Discretion
Key and event names, the prompt sentence's wording, the archive file name, the state field shape for the rotation
and its spent members, and plan and wave layout.

### Deferred Ideas (OUT OF SCOPE)
- Relaunching on whichever rotation member resets first, and a wider automatic-relaunch budget (#547, open for the operator).
- Automatic rotation on a canary refusal.
- A `devflow_ask` registration for opencode, hermes and antigravity (backlog 999.248).
- Wrap-around rotation.

Out of scope (Phase Boundary): the question channel and the ledger; `devflow init` and run chaining (Phase 56); the
`gate answer` follow-ups #557/#559/#560/#561.
</user_constraints>

<phase_requirements>
## Phase Requirements

| ID | Description | Research Support |
|----|-------------|------------------|
| FAIL-01 | A quota denial at any stage hands the run to the next agent in a configured rotation (an ordered list), as many times as the rotation allows. Supersedes 51 R-2. | `failover_target` is the single Code-only gate to replace (pipeline_launch.rs:2112-2116); `hand_off_agent` already does the one-commit substitution (2193-2248); Codex quota text for D-07b (see Codex payload below); exhausted-rotation gate reuses `handle_rate_limited_outcome` (pipeline_outcomes.rs:110-131) |
| FAIL-02 | Utilization-aware routing before a denial | Real event field sets catalogued (416 local events); stage boundary choke points `transition` (pipeline_gate.rs:206-302), `loop_back_to_code` (538-562), `resume_loaded` (pipeline_launch.rs:2923-3117); capture still on disk at those points |
| FAIL-03 | Relaunched prompt names predecessor, reason, and uncommitted-work warning | Prompt assembly choke point `prepare_stage_launch` (pipeline_launch.rs:138-223), where the override block is already appended last; persisted-state lifecycle pattern from `relaunch_note` (state.rs:361-370, cleared in `enter_stage` pipeline_gate.rs:333-334) |
| FAIL-04 | Both torn-line orders classify as torn, never `RateLimited` | Order 1 is `fire_idle_timeout`'s pre-EOF read (monitor.rs:1751-1760); order 2 is `join_within`/`close_shared_capture` dropping the reader's unterminated bytes (monitor.rs:751-815) because `read_until` holds them privately (1048) |
| FAIL-05 | First denial `rate_limit_event` per capture archived under `.devflow/history/`; fixtures match live shape | `prune_history` only deletes `{stamp}-stdout/-exit/-REVIEW.md` in `history/phase-NN/` (agent_result.rs:3694-3731); live field sets below; `.planning/` is not on `develop`, so the live line must be copied into `crates/` |
| FAIL-06 | Canary refusal re-runnable for the same agent; `resume --agent <same>` reports | `refuse_recorded_canary_for_resume` returns `Ok` only for a different agent (pipeline_launch.rs:3212-3231); `handoff_to = agent.filter(\|r\| *r != state.agent)` drops `--agent <same>` silently (2969) |
</phase_requirements>

## Project Constraints (from CLAUDE.md)

- `devflow-core` is published: any `pub` change must be additive; run `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` and require exit 0 with a non-zero `Checked N checks` count. The bare command runs 0 checks (the local hook blocks it). [VERIFIED: CLAUDE.md; hook output this session]
- Gates are named Rust tests: `cargo nextest run -p <pkg> --lib --no-tests=fail -E 'test(=module::path::name)'` (`--bin devflow` for the CLI); never a filtered `cargo test` or `rg -c` as a gate. The CLI package is `devflow`, not `devflow-cli`. [VERIFIED: CLAUDE.md]
- Every literal `std::env::var("DEVFLOW_…"`/`var_os(`/`env_value(` read and every `Command` variant must be documented in README/ARCHITECTURE/CONTRIBUTING/OPERATIONS.md or `docs/guides/`, or allowlisted, in the same change, or `doc_check` fails. This phase adds no env var (D-01, D-08) and no new subcommand. [VERIFIED: CLAUDE.md]
- `scripts/check.sh all` runs `cargo clippy --workspace --all-targets -- -D warnings` (scripts/check.sh:43). [VERIFIED: scripts/check.sh:43]
- `build.rs` embeds commit and dirty flag; never compare a rebuilt binary's sha256 with a stored one. [VERIFIED: CLAUDE.md]
- Set an executable bit with `git add <f> && git update-index --chmod=+x <f>` (`core.fileMode=false`). [VERIFIED: CLAUDE.md]
- Dogfooding: run Plan through `devflow start --phase 55 --agent claude --mode supervise --until plan` on the installed binary (installed: `devflow 4.0.0-alpha.4 (4b98f7d…, clean)`; no `crates/` change since 4b98f7d). Defects found while dogfooding are filed as GitHub issues the same session; no independent bypass of a defect in the behaviour under test. [VERIFIED: CLAUDE.md; `devflow --version`; `git log 4b98f7d..HEAD -- crates` empty]
- GitHub Issues is the only defect store; no `999.x` backlog entries (pre-commit refuses them). [VERIFIED: CLAUDE.md]
- Heavy Rust runs (e.g. `cargo mutants`) go to the mac via `mac-run` (local bash guard blocks `cargo mutants`; `ssh mac` reachable this session). [VERIFIED: hook output; `ssh mac true` succeeded]
- Workspace/develop split: `.planning/` does not exist on `origin/develop`, so no Rust test may read a `.planning/` file. [VERIFIED: `git cat-file -e origin/develop:.planning/...` → "exists on disk, but not in 'origin/develop'"]

## Summary

Phase 55 changes a mechanism that already exists in one narrow form. Everything a rotation needs is present at HEAD: one
substitution function (`hand_off_agent`, pipeline_launch.rs:2193) that refuses before writing, commits the agent switch
and canary/session invalidation in one write, and emits `agent_handoff`; one dispatch site that chooses between
failover and the rate-limit gate (`advance_with`'s `RateLimited` arm, pipeline_launch.rs:3513-3529); one gate builder
(`handle_rate_limited_outcome`, pipeline_outcomes.rs:110) whose one automatic relaunch is driven by the gate file's
`not_before` and the run's `rate_limit_auto_relaunch_used`. The Code-only restriction lives in exactly one predicate,
`failover_target` (2112-2116). FAIL-01 is therefore a state-shape change (a list instead of a scalar plus a consumed
flag) plus a loop over remaining members at that one site, not a new subsystem. The Plan half of 51's original worry
(T-51-33, a relaunch accepting a partial plan) is already closed by #460's completion check in the Plan prompt
(prompt.rs:505-508, 546-575).

The two pieces of genuinely new code are (1) the torn-reader fix for FAIL-04 order 2 and (2) the utilization reader for
FAIL-02. For order 2 the root cause is concrete: the stream reader calls `read_until(b'\n')` (monitor.rs:1048), which
keeps unterminated bytes in a buffer local to the reader thread; when an escaped process holds stdout, `join_within`
detaches the reader and `close_shared_capture` closes the capture (monitor.rs:751-815) without those bytes, so the
verdict sees a clean denial and returns `RateLimited`. The fix that keeps the classifier unchanged is to make the
reader publish its pending unterminated bytes into shared state and have the bounded close append them to the capture
before closing it; the existing rule "a torn line after the denial outranks it" (agent_result.rs:2416-2429) then does
the rest. For FAIL-02, a survey of 416 real `rate_limit_event` lines in the operator's local captures shows that
`allowed` events carry no top-level `utilization` but do carry `unifiedWindows.{five_hour,seven_day}.utilization`, and
`allowed_warning` events carry both, so D-08's max-over-all-windows predicate has data to read on healthy streams.

Two findings change scope assumptions. First, Codex's real quota error (upstream `openai/codex` source) reaches the JSONL
capture only as free text in `error.message`, beginning `You’ve hit your usage limit` with a typographic apostrophe
(U+2019) and ending `Try again at <local time>.`, a form `reset_time::parse_reset_time` cannot read, so a Codex denial
always yields a plain gate with no timer. Second, #548's premise looks stale at HEAD: `run_stage` already calls
`wait_owned_agent` (which SIGKILLs same-group leftovers, stop.rs:678-697) before `finish_stream_threads`
(monitor.rs:1524 then 1550), which is the order #548 asks for.

**Primary recommendation:** Build in four layers, in order: (1) classifier and capture fixes with no rotation dependency
(FAIL-04, FAIL-05 archive and fixtures, #272, #274, D-07b Codex classification, #287 health deadline); (2) additive
`devflow-core` state and config for the rotation and threshold; (3) generalize `failover_target`/`hand_off_agent` to a
rotation walk at every stage with the persisted handoff note and prompt block (FAIL-01, FAIL-03); (4) the utilization
check at stage boundaries, the canary re-run, #323's tests and docs (FAIL-02, FAIL-06). Layers 3 and 4 both edit
`pipeline_launch.rs` and must not run as parallel plans.

## Architectural Responsibility Map

DevFlow is a CLI supervisor, so the tiers are its own layers rather than web tiers.

| Capability | Primary Tier | Secondary Tier | Rationale |
|------------|-------------|----------------|-----------|
| Rotation state (remaining, spent, handoff note) | `devflow-core` state (`state.rs`) | CLI commits it (`commit` under the write lock) | Each stage launch is a separate process; only persisted state survives (state.rs:280-284) |
| Rotation and threshold config keys | `devflow-core` config (`config.rs`) | CLI `start` combines with flags | Fail-hard key readers already live in core (`fallback_agent`, config.rs:517) |
| Rotation walk and handoff | CLI runner (`pipeline_launch.rs`) | `preflight.rs` checks | `hand_off_agent` and the `RateLimited` dispatch are CLI-private |
| Exhausted-rotation gate | CLI (`pipeline_outcomes.rs`, `pipeline_gate.rs`) | `commands/rate_limit_view.rs` read-time render | Gate text and timer already live there |
| Denial classification (Claude, Codex) | `devflow-core` `agent_result.rs` | — | Layer 1 verdict and monitor share one rule (D-16 of phase 51) |
| Torn-line capture integrity | `devflow-core` `monitor.rs` (reader thread, bounded close) | `agent_result.rs` (reads the capture) | Only the monitor holds the unterminated bytes |
| Denial archive | `devflow-core` (`monitor.rs` after the stream threads finish, or `agent_result.rs` helper) | — | The monitor owns each capture's lifetime and knows its stage |
| Utilization read | `devflow-core` `agent_result.rs` (pure reader) | CLI decides at stage boundaries | Mirrors `capture_rate_limit_denial` |
| Handoff prompt block | `devflow-core` `prompt.rs` (text) | CLI `prepare_stage_launch` (placement) | `override_block` is the precedent: core renders, CLI appends |
| Health-check deadline | `devflow-core` `agents/*` | CLI callers | `opencode.rs` already owns a bounded probe (`spawn_with_timeout`) |

## Standard Stack

No new dependency is needed. Every capability uses crates already in the workspace.

### Core
| Library | Version | Purpose | Why Standard |
|---------|---------|---------|--------------|
| serde / serde_json | workspace (`serde_json` 1.0.157, `preserve_order`) | State fields, event parsing, verbatim archive line | Already the state and event format [VERIFIED: Cargo.toml:29] |
| toml | workspace `"1"` | `fallback_agents` and threshold keys | Existing key readers use `toml::from_str::<toml::Table>` then `try_into` [VERIFIED: Cargo.toml:30; config.rs:546-550] |
| clap | workspace `"4"`, `derive` | Repeatable `--fallback-agent` (`Vec<AgentKind>`) | Already the CLI parser [VERIFIED: Cargo.toml:31] |
| libc | `0.2` | Already used for group kills in tests and monitor | [VERIFIED: crates/devflow-core/Cargo.toml:23] |

### Supporting (tooling)
| Tool | Version | Purpose | When to Use |
|------|---------|---------|-------------|
| cargo-nextest | 0.9.152 | Named-test gates | Every gate [VERIFIED: `cargo nextest --version`] |
| cargo-semver-checks | installed | Additive `pub` check | Before committing any `devflow-core` `pub` change [VERIFIED: `~/.cargo/bin`] |
| cargo-mutants | installed (run via `mac-run`) | D-19 timing | Once, during the diff review [VERIFIED: `~/.cargo/bin`; hook requires `mac-run`] |
| util-linux `setsid` | 2.42.4 | Escaped-holder fixture for FAIL-04 order 2 | Existing monitor tests already use it [VERIFIED: `setsid --version`; monitor.rs:4740, 6157] |

### Alternatives Considered
| Instead of | Could Use | Tradeoff |
|------------|-----------|----------|
| Appending the reader's pending bytes to the capture at the bounded close | A side file or a flag on `stream_wait_bounded` that the verdict reads | A side channel needs a new reader in `evaluate_layer1` and a lifetime rule like the idle-timeout record's (agent_result.rs:3492-3515); writing the bytes keeps one source of truth and reuses the existing torn rule. Recommend the bytes. |
| Moving `spawn_with_timeout` to a shared helper | A thread-plus-deadline wrapper around `driver.health()` at the three call sites | A wrapper cannot kill the hung child and leaks a thread and a process per hang; the opencode helper kills the probe's process group. Recommend sharing the helper. |

**Installation:** none.

## Package Legitimacy Audit

This phase installs no external package.

| Package | Registry | Age | Downloads | Source Repo | Verdict | Disposition |
|---------|----------|-----|-----------|-------------|---------|-------------|
| (none) | — | — | — | — | — | — |

**Packages removed due to [SLOP] verdict:** none
**Packages flagged as suspicious [SUS]:** none

## Architecture Patterns

### System Architecture Diagram

```
 stage capture (.devflow/phase-NN-stdout)
        │  written line by line by the monitor reader (whole lines only)
        ▼
 ┌────────────── monitor::run_stage ──────────────┐
 │ drive_stream_io ──idle──▶ fire_idle_timeout     │  reads capture BEFORE EOF (order 1)
 │      │                       │ Denied → no record, kill group
 │      ▼                                          │
 │ wait_owned_agent (SIGKILL same-group leftovers) │
 │      ▼                                          │
 │ finish_stream_threads ─bound─▶ close capture    │  drops reader's unterminated bytes (order 2)  ◀─ FAIL-04 fix: append them
 │      ▼                                          │
 │ [new] archive first denial rate_limit_event ────┼──▶ .devflow/history/<archive dir>/…   (FAIL-05)
 └─────────────────────────────────────────────────┘
        ▼
 advance_with → evaluate_layer1 (idle record → Claude stream → … → Codex JSONL [new quota match, D-07b])
        ▼
 outcome_policy::decide_action
   ├─ Advance → transition / loop_back_to_code ──▶ [new] utilization check on the finished capture (FAIL-02)
   │                                                   ├─ ≥ threshold & member left → hand_off_agent(reason=utilization)
   │                                                   └─ else same agent
   ├─ AutoResume(RateLimited) → [new] rotation walk (any stage, FAIL-01)
   │        ├─ member passes handoff_refusal → hand_off_agent(reason=rate_limited) → launch_stage(same stage)
   │        ├─ member refused → agent_handoff_refused, try next
   │        └─ none left → handle_rate_limited_outcome (52 gate; timer iff reset parsed)
   └─ GateReview / GateInfra → unchanged
        ▼
 launch_stage → prepare_stage_launch: prompt = default/override + override block + [new] handoff block (FAIL-03)
        ▼
 runner spawns the next monitor::run_stage

 resume_loaded: [new] --agent <same> clears the recorded canary once (FAIL-06); --fallback-agent… re-arms rotation;
                [new] utilization check (no --agent given) before the prior capture is archived
```

### Recommended Change Map

```
crates/devflow-core/src/
├── state.rs            # new fields: rotation remaining/spent, handoff note (+ pub types); deprecate fallback_agent/consumed
├── config.rs           # fallback_agents() list key, old-key refusal, threshold key; deprecate fallback_agent()
├── agent_result.rs     # Codex quota match (turn.failed / error), utilization reader, denial-event finder,
│                       #   #272 top-level-only single-doc classifier, #274 #[deprecated], live-shape fixtures
├── monitor.rs          # reader publishes pending bytes; bounded close appends them; archive call after threads finish
├── prompt.rs           # handoff_block(from, reason) text, agent-neutral
└── agents/{mod,opencode,pi,hermes}.rs  # shared bounded probe; pi and hermes health use it
crates/devflow-cli/src/
├── main.rs             # --fallback-agent: Vec<AgentKind> on start and resume
├── commands.rs         # start: list resolution + duplicate refusal; status rotation line
├── preflight.rs        # per-member validation; notice text; health deadline refusal event
├── pipeline_launch.rs  # rotation walk replaces failover_target; HandoffReason grows; handoff note commit;
│                       #   prompt block placement; resume --agent <same> canary re-run; utilization at resume
├── pipeline_gate.rs    # utilization check in transition (Entered arm) and loop_back_to_code
└── pipeline_outcomes.rs# exhausted-rotation gate text; other_agent_for_resume reads the rotation
docs: OPERATIONS.md (start/resume/status rows, Rate-limit failover, events table), README.md:117,
      docs/guides/configuration.md, docs/guides/unattended-mode.md; doc_check.rs fragment lists
```

### Pattern 1: One commit per handoff, checks before any write
**What:** `hand_off_agent` runs every refusal check on a clone, then commits the agent, the consumed mark, the cleared
canary and session id, and any re-arm in one `commit`, then emits `agent_handoff` (pipeline_launch.rs:2193-2248). A
refusal leaves the state byte-identical.
**When to use:** Every hop: denial, utilization, `resume --agent`. Extend the same commit to pop the member from the
remaining list, append the left agent to the spent list and write the handoff note, so a crash never leaves a half
handoff.
```rust
// Source: crates/devflow-cli/src/pipeline_launch.rs:2217-2233 (current shape)
commit(state, |s| {
    s.agent = to;
    if reason == HandoffReason::RateLimited {
        s.fallback_consumed = true;
    }
    s.canary = None;
    s.session_id = None;
    if let Some(fallback) = rearm {
        s.fallback_agent = Some(fallback);
        s.fallback_consumed = false;
    }
})?;
```

### Pattern 2: Persisted note rendered at launch, never a rendered prompt in state
**What:** State holds the type (`code_fix: Option<FixType>`, `relaunch_note: Option<String>`), and the prompt is
rendered by the current driver at launch (state.rs:329-344; pipeline_launch.rs:70-105). The handoff note must follow
this: persist `{from, reason}` (enum, no free text), render the block in `prepare_stage_launch` after the override
block (pipeline_launch.rs:189-199, "a prompt can begin with a workflow command", so appended text goes last).
**Lifecycle recommendation:** set in the handoff commit, cleared by `enter_stage` (pipeline_gate.rs:307-343, next to
`relaunch_note = None`), by `prepare_loop_back_to_code`'s commit and by `finish_run`. A utilization handoff at a
boundary must therefore commit after `enter_stage`'s commit, not before, or the note is cleared before its launch.

### Pattern 3: Fail-hard config key reader, separate from `DevflowConfig`
**What:** `DevflowConfig` is `pub`, all fields `pub`, not `#[non_exhaustive]`, so a new field there breaks downstream
struct literals (config.rs:479-486, 86-111). New keys get their own crate-private `Deserialize` struct read from a
`toml::Table`, with a missing file `Ok(None)`, an unreadable file warn-and-none, and a bad value `Err`
(config.rs:517-554).
**Use for:** `fallback_agents` (and the old-key refusal: read the table, and if it has `fallback_agent`, return the
rename error) and the threshold key (parse as `f64`, refuse unless `0.0 < x && x < 1.0`, refuse NaN).

### Pattern 4: Hermetic child tests for launch paths
**What:** CLI tests that launch a stage run themselves in a child process with an agent-free or stub `PATH`
(`run_hermetic_test_in_child`, `enter_agent_free_child!`, pipeline_launch.rs:3545-3557, 3562-3570), and the child
asserts exactly one passing test. `LAUNCH_PROBE` records `(stage, agent)` per `launch_stage` call without spawning
(pipeline_launch.rs:1985-1992, 2009-2014). Use it to assert "relaunched Plan under codex" without a real agent.

### Anti-Patterns to Avoid
- **Rendering the loop-back prompt before a utilization handoff and passing it as `prompt_override`.**
  `loop_back_to_code` renders with the current agent's driver (pipeline_gate.rs:655-663) and passes it to
  `launch_stage`. After a handoff the override would be the old driver's syntax (a Claude slash command reaching
  Codex, which state.rs:337-338 forbids). After a utilization handoff pass `None`; `default_stage_prompt` renders the
  same Code intent from the persisted `code_fix`, `code_fix_note` and `code_fix_report` (pipeline_launch.rs:88-100).
- **Replacing `"status":"allowed"` with string substitution on the live event.** Newer real events carry
  `unifiedWindows.*.status` too (158 of 416 local events), so a `.replace` like `v3_rate_limit_event`
  (agent_result.rs:5551-5557) would flip nested window statuses as well. Flip `rate_limit_info.status` through a
  `serde_json::Value`.
- **Archiving into `history/phase-NN/`.** `prune_history` parses every filename there as a stamp via
  `rsplit_once('-')` (agent_result.rs:3699-3706); a foreign file is counted as a generation and distorts retention,
  and `capture_generations`/`retained_attempts` also scan that directory (history.rs:927-960,
  history_view/attempt_index.rs:16-30). Use a sibling directory under `.devflow/history/`.
- **Reading a `.planning/` file from a Rust test.** It does not exist on `develop`; CI on a PR to `develop` fails.
- **Matching the Codex quota message with a straight apostrophe only.** Upstream writes `You’ve` (U+2019).

## Don't Hand-Roll

| Problem | Don't Build | Use Instead | Why |
|---------|-------------|-------------|-----|
| Bounded subprocess with group kill | A new timeout loop for pi/hermes | `opencode.rs::spawn_with_timeout` (opencode.rs:377), promoted to a shared `agents` helper | It already handles leader-exited-with-live-descendant, pipe readers with deadlines, and a seccomp guard against `setsid` escapes on Linux x86-64; it has hung-probe tests (opencode.rs:1377-1440, 1615) |
| Torn-line precedence | A new torn check in the verdict | Write the pending bytes into the capture; `classify_capture_denial` (agent_result.rs:2416-2429) already ranks a torn tail over a denial | One rule shared by monitor and verdict (51 D-16) |
| Gate with timer | A new rotation-exhausted gate kind | `handle_rate_limited_outcome` + `GateLabel::rate_limit(reset_at)`; timer arms only with `not_before` and unused budget (pipeline_gate.rs:775-780) | D-06 says 52's gate unchanged |
| Read-time reset rendering | New text format for the exhausted gate's reset | Keep the clause `the limit resets at <UTC>` | `rate_limit_view::live_context` finds the clause by exact text `"the limit resets at "` (rate_limit_view.rs:22, 37-61) |
| Reset parsing for Codex | A parser for `3:36 PM` / `Mar 20th, 2027 3:36 PM` local time | Leave `parse_reset_time` as is; Codex denials take the plain gate | Upstream formats local time with no zone (`format_retry_timestamp`); "nothing is guessed" (52 D-16, reset_time.rs:1-13) |

**Key insight:** each problem here has a precedent in the tree with tests and review history behind it; the phase's
risk is in wiring, ordering and lifetimes, not in algorithms.

## Runtime State Inventory

This phase changes a persisted state format and a config key, so the inventory applies.

| Category | Items Found | Action Required |
|----------|-------------|------------------|
| Stored data | `.devflow/state-NN.json` files carry `fallback_agent`/`fallback_consumed` (state.rs:296-306). No users; operator rule 2026-10-12: no migration work (CONTEXT D-01). A state written before the phase loads with the new fields defaulted (empty rotation). | Code edit only: new fields `#[serde(default)]`; old fields kept, deprecated, not read by new code. Decide whether a loaded old state with an unused `fallback_agent` is treated as a one-member rotation (see Open Questions; CONTEXT says the key is not read, it is silent on the state field). |
| Live service config | `devflow.toml` in the operator's projects may carry `fallback_agent = "…"`; `docs/guides/configuration.md:10` shows it. | Code edit: refuse with a rename message (D-01). Docs edit. |
| OS-registered state | None found. Runner units (`systemd --user`) carry no fallback value; the runner reads state at each launch (pipeline_launch.rs:1349-1405). | None. |
| Secrets/env vars | None: no env var selects a fallback (doc_check `no_environment_variable_selects_the_fallback_agent`, doc_check.rs:1887) and D-08 adds none. | None. |
| Build artifacts | The installed `devflow` binary is the dogfood runner. | Reinstall with `cargo install --path crates/devflow-cli --locked --force` before any dogfood run that depends on this phase's source (CLAUDE.md). |

## Codex quota payload (D-07b)

[CITED: github.com/openai/codex `codex-rs/protocol/src/error.rs` and `codex-rs/exec/src/{exec_events.rs,event_processor_with_jsonl_output.rs}` at main `71f031f`, 2026-12-14]. Installed CLI is `codex-cli 0.177.4`; the upstream main may differ from it.

- `codex exec --json` emits a top-level `{"type":"error","message":"…"}` event and then
  `{"type":"turn.failed","error":{"message":"…"}}`. Both carry only `message`; there is no structured error code in
  the JSONL. `turn.failed`'s message falls back to the last `error` event's message, then to `"turn failed"`.
- `UsageLimitReached` renders (for the common plans) as `You’ve hit your usage limit.` plus either
  ` Try again at {formatted}.` or ` Try again later.`; plan-specific variants insert text between, and one variant is
  `You’ve hit your usage limit for {limit_name}. Switch to another model now, or try again at {formatted}.`. The
  apostrophe is U+2019.
- `{formatted}` is local time: `%-I:%M %p` on the same day, else `%b %-d{st|nd|rd|th}, %Y %-I:%M %p`. No zone.
- Other quota-class errors render as `Quota exceeded. Check your plan and billing details.` and
  `Your workspace is out of credits. …`.
- `exec` JSONL has no rate-limit telemetry event (event types: `thread.started`, `turn.started`, `turn.completed`,
  `turn.failed`, `item.started`, `item.updated`, `item.completed`, `error`), so a Codex leg never routes on
  utilization, which matches D-08.

DevFlow today: `parse_codex_event_result` returns `Failed` on a final `turn.failed` with `reason` = `error.message`
(agent_result.rs:732-760) and runs before `detect_codex_rate_limit` in `evaluate_layer1` (2593-2601), so a Codex quota
denial takes the failure gate. Recommendation: in the `turn.failed` branch, classify as `RateLimited` when the
top-level `turn.failed.error.message` starts with `You’ve hit your usage limit` or `You've hit your usage limit`
(both apostrophes), or equals `Quota exceeded. Check your plan and billing details.`; take the retry text after
`try again at ` case-insensitively (as `detect_codex_rate_limit` does, agent_result.rs:297-309), else
`"usage limit"`. Read only that one CLI-set field on that one top-level event (never agent-authored `item.*` text).
Control: `{"type":"turn.failed","error":{"message":"sandbox denied write"}}` (an existing fixture string,
agent_result.rs:4918) stays `Failed`. The existing e2e Codex stub reports a quota as plain text
(`Rate limit exceeded. Try again at 17:00.`, failover_e2e.rs:138-141), which is the heuristic path, not the JSONL path;
D-07b needs a stub that prints `thread.started`, `turn.started`, `error`, `turn.failed` lines.

## Live `rate_limit_event` shapes (FAIL-02, FAIL-05)

[VERIFIED: read-only scan this session of every `rate_limit_event` line under the main checkout's `.devflow/`,
`.worktrees/*/.devflow/` and `.planning/`; 416 events, duplicates across copies included]

- Status counts: `allowed` 374, `allowed_warning` 42, `rejected` 0. No event carried `parent_tool_use_id`.
- `rate_limit_info` key sets observed:
  - 358: `isUsingOverage, overageDisabledReason, overageStatus, rateLimitType, resetsAt, status, unifiedWindows`
  - 36: `isUsingOverage, rateLimitType, resetsAt, status, surpassedThreshold, unifiedWindows, utilization`
  - 16: `isUsingOverage, overageDisabledReason, overageStatus, rateLimitType, resetsAt, status` (older, no windows)
  - 6: `isUsingOverage, overageDisabledReason, overageEnabled, overageStatus, rateLimitType, resetsAt, status, surpassedThreshold, unifiedWindows, utilization`
- `unifiedWindows` keys: only `five_hour` and `seven_day`; each window has `resetsAt, utilization` (242) or
  `resetsAt, status, utilization` (158).
- So an `allowed` event has no top-level `utilization` but its windows do; the max-over-windows predicate of D-08 reads
  healthy streams. An older capture without `unifiedWindows` yields no value, and must not route.

The D-14 source line [VERIFIED: `.planning/milestones/v2.8.0-phases/44-codex-end-to-end-verification/44-evidence/dogfood-run-01-define-stdout.jsonl` line 11, read this session]:
```json
{"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning","resetsAt":1788037200,"rateLimitType":"seven_day","utilization":0.77,"isUsingOverage":false,"surpassedThreshold":0.75,"unifiedWindows":{"five_hour":{"utilization":0.11,"resetsAt":1787838600},"seven_day":{"utilization":0.77,"resetsAt":1788037200}}},"uuid":"848fc661-8d76-4cc8-b695-4d156cec909b","session_id":"cfc3c0bd-b4a4-4241-a34e-2e4896cc2c41"}
```
(Field order above is the order `python3 -m json.tool` printed; copy the raw line bytes from the file, not this block.)
Because `.planning/` is absent on `develop`, the fixture must be a committed copy under `crates/` (for example a `const`
in `agent_result.rs` tests or a file under `crates/devflow-core/tests/fixtures/`), with a comment naming the source file
and line. The FAIL-05 field-set test then compares the denial fixture's `rate_limit_info` key set (and
`unifiedWindows` shape) with that copy.

The classifier's denial set is `const CLAUDE_STREAM_RATE_LIMIT_DENIAL_STATUSES: &[&str] = &["rejected"];`
[VERIFIED: agent_result.rs:1367]. D-13's archive predicate ("neither `allowed` nor `allowed_warning`") is wider: an
unknown future status is archived but not classified. That is intended (it is the evidence 999.212 wants), and the
plan should test it explicitly.

## FAIL-04 mechanics (both torn orders)

**Order 1: partial line read only at EOF after the idle check.** [VERIFIED: monitor.rs:1048-1070, 1751-1760]
The reader tees whole lines (`read_until(b'\n')`). An agent that prints a complete denial, then a partial line, then
falls silent: at the idle wake `fire_idle_timeout` reads the capture, which holds the denial and not the partial line,
gets `CaptureDenial::Denied`, writes no idle-timeout record, logs "classified as rate-limited", and kills the group.
At EOF `read_until` returns the partial bytes and they are teed. The verdict then sees a torn tail and returns the
indeterminate `Failed` (agent_result.rs:1622-1624), so the outcome is already "never RateLimited", but monitor and
verdict disagree (999.207 / #255). #255's fix shape: have the idle path return its suppression decision and, after the
threads finish, re-classify; if the capture is now `Torn`, write the torn-flagged idle-timeout record and log that the
suppression was withdrawn. Where: in `run_stage` after `finish_stream_threads` (monitor.rs:1545-1551), only when the
idle path suppressed on `Denied`. Planner's call whether the final verdict should be the flagged idle timeout (as
`a_denial_followed_by_a_torn_line_at_the_idle_timeout_is_recorded_not_suppressed`, monitor.rs:3016, asserts for the
pre-check order) or stay the indeterminate failure; both are gates, but only the former makes the monitor and verdict
agree.

**Order 2: partial line never reaches the capture (escaped holder).** [VERIFIED: monitor.rs:720, 751-815, 822-847,
1524-1551] Same agent output, plus a `setsid` background process holding stdout. The idle path suppresses on `Denied`
and kills the group; the holder survives; the reader stays blocked inside `read_until` with the partial bytes in its
local buffer; `wait_owned_agent` returns; `finish_stream_threads` waits `READER_DRAIN_WAIT`
(`const READER_DRAIN_WAIT: Duration = crate::agent::TERMINATE_VERIFY_WAIT;`, monitor.rs:720), detaches the reader and
closes the capture without the bytes. Verdict: clean denial, `RateLimited` (reproduced on `21c7c70` per #302).
Fix shape: replace `read_until` with a loop over `BufRead::fill_buf`/`consume` that splits on `\n` itself and, between
reads, keeps the current unterminated bytes in a shared `Arc<Mutex<Vec<u8>>>` (cleared when a line completes); in
`join_within`, when the reader is unfinished, take the capture lock and append the pending bytes (no trailing newline)
before setting the slot to `None`. Keep the `CaptureFilter` and lossy-UTF-8 behaviour unchanged for complete lines.
Record in `stream_wait_bounded` whether pending bytes were appended (a new key, additive).

**Tests (D-15's three cases, each its own name):** drive `run_stage` through the existing `supervise_stream_child`
(monitor.rs:3785-3814, accepts a 1 s idle timeout) or `launch_stage_with` plus `holder_agent`/`record_holder`/
`HeldStdout` (monitor.rs:6097-6238), which already record and SIGKILL the escaped holder by recorded pid and start time.
(a) open pipe, no partial bytes → verdict `RateLimited` (control); (b) open pipe, partial denial bytes → capture ends
torn, `capture_rate_limit_denial == Torn`, verdict not `RateLimited`; (c) the same denial complete with the holder →
`RateLimited`. Order 1 gets its own pair without a holder. Plant the old behaviour as a failing control (#302's fix
shape): run case (b) against the current `read_until` reader first and record that it fails.

## FAIL-05 archive placement

[VERIFIED: agent_result.rs:3443-3447, 3476-3611, 3694-3731; history.rs:927-960; history_view/attempt_index.rs:16-30]
- `history_dir` is `.devflow/history/phase-NN/`. `prune_history` deletes only `{stamp}-stdout`, `{stamp}-exit` and
  `{stamp}-REVIEW.md` there, but counts every filename in the directory as a stamp. A sibling directory such as
  `.devflow/history/rate-limit-events/` is never pruned or scanned by the attempt views.
- Recommended call site: in `monitor::run_stage` after `finish_stream_threads` (so the capture is final, including any
  pending bytes from the FAIL-04 fix), for the stream shape only, with `spec.stage` for the name. Each stage launch's
  capture passes there exactly once.
- "Re-reading the same capture does not write a second file": make the function idempotent by content key, not by call
  count. Live events carry a `uuid`; name the file `phase-NN-<stage>-<epoch>-<uuid>.json` and skip when any file in the
  directory already ends in `-<uuid>.json`; write through a temp file and rename, as `write_ask_registration` does
  (pipeline_launch.rs:278-295). An event without a `uuid` needs a fallback key (for example a hash of the line); name
  choice is the planner's (CONTEXT discretion).
- Archive the line verbatim (the raw bytes of the capture line, not a re-serialized `Value`).

## FAIL-02 utilization check placement

The capture of the stage that just finished is still `.devflow/phase-NN-stdout` until the next launch archives it
(`begin_runner_stage` → `archive_prior_capture`, pipeline_launch.rs:1777-1779; `resume_with_fallback` archives at
2519-2524 after `resume_loaded`). So the check can read it at:
1. `transition`, `Boundary::Entered` arm, after the `enter_stage` commit and before `launch_stage`
   (pipeline_gate.rs:289-300).
2. `loop_back_to_code`, after `prepare_loop_back_to_code` commits and before `launch_stage` (pipeline_gate.rs:547-561),
   passing `None` as the override after a handoff (Anti-Patterns).
3. `resume_loaded`, when no `--agent` was given, after the advance commit (if any) and before the final commit
   (pipeline_launch.rs:2978-3030).
Not at same-stage relaunches (ambiguous re-drive, failover relaunch, gate approve): D-08 says "never mid-stage".
Read the telemetry only when `state.agent == AgentKind::Claude` and the capture is a Claude stream: a capture left by a
different agent (a crash between a handoff commit and its relaunch) must not route the new agent. Take the last
top-level `rate_limit_event` (reuse `is_top_level`, agent_result.rs:1205), max over `rate_limit_info.utilization` and
each `unifiedWindows.*.utilization` that is a finite number in `[0, 1]`.

## Common Pitfalls

### Pitfall 1: `#[deprecated]` fields fail clippy inside this workspace
**What goes wrong:** Deprecating `State.fallback_agent`, `State.fallback_consumed`, `config::fallback_agent` and
`capture_shows_rate_limit_denial` makes every in-workspace use warn, and `scripts/check.sh` runs clippy with
`-D warnings`.
**Why:** rustc's `deprecated` lint fires in the defining crate too. [VERIFIED: scratch crate this session — a
`#[deprecated]` field with `#[serde(default)]` on a `#[non_exhaustive]` struct warned at the struct literal in `new()`
and at a read (2 warnings, lib.rs:10 and :11); the serde derive added no warning]
**How to avoid:** `#[allow(deprecated)]` on `State::new`, on the tests that pin the old fields (state.rs:742-770),
and on `capture_shows_rate_limit_denial`'s tests; better, stop writing the old fields from new code so only `State::new`
and the old tests touch them.
**Warning signs:** `scripts/check.sh clippy` fails with `use of deprecated field`.

### Pitfall 2: The loop-back override is rendered by the old driver
See Anti-Patterns. Detect with a test that hands off at the Validate→Code loop-back to Codex and asserts the prompt
names `execute-phase.md` (workflow style), not `/gsd-execute-phase` (Claude style).

### Pitfall 3: Handoff note cleared before its launch
**What goes wrong:** At a stage boundary, committing the handoff before `enter_stage` lets `enter_stage` clear the note.
**How to avoid:** order the utilization handoff after the boundary commit; test that the captured prompt of the
launched stage carries the block.

### Pitfall 4: Stale or foreign telemetry routes a fresh stage
**What goes wrong:** After a long stop, the finished capture's windows may have reset; after a crash mid-handoff, the
capture is another agent's.
**How to avoid:** agent check above; for staleness, see Open Question 3 (a window whose `resetsAt` is past could be
ignored; D-08 does not say).

### Pitfall 5: Gate text coupled to `live_context`
**What goes wrong:** Rewording the exhausted-rotation gate without the exact `the limit resets at ` clause stops
`status`/`gate show` from rendering the read-time distance (rate_limit_view.rs:22, 37-61).
**How to avoid:** keep the clause produced by `rate_limit_gate_context` (pipeline_outcomes.rs:163-174) and add the
"rotation exhausted; spent: …" words in the lead.

### Pitfall 6: `doc_check` fragments still match after the rename, by accident
**What goes wrong:** `FALLBACK_ROW_FRAGMENTS` and `FALLBACK_GUIDE_FRAGMENTS` look for `fallback_agent`, a substring of
`fallback_agents` (doc_check.rs:858-880), so docs that only mention the new key pass and docs that still describe the
old key also pass.
**How to avoid:** change the fragments to `fallback_agents`, add the new event reason(s) to `FAILOVER_EVENT_FRAGMENTS`
(doc_check.rs:866-873), and add a planted control.

### Pitfall 7: Codex's typographic apostrophe
See D-07b. A fixture typed with `'` passes a matcher that misses every real message.

### Pitfall 8: Filtered test gates that match nothing
`cargo nextest ... -E 'test(=…)'` with `--no-tests=fail`, one named test per command, module-qualified
(`agent_result::tests::name`, `pipeline_launch::tests::name`); integration tests take `--test failover_e2e` and the bare
function name.

### Pitfall 9: Old state with an unused scalar fallback
A run started on 4.0.0-alpha.4 with `--fallback-agent codex` and resumed on the new binary has
`fallback_agent: "codex", fallback_consumed: false` and an empty new rotation. If new code ignores the old fields, the
fallback silently disarms for that run. No users (operator rule), but the operator's own dogfood runs may be mid-flight.
See Open Question 1.

## Code Examples

### Current dispatch to replace (FAIL-01)
```rust
// Source: crates/devflow-cli/src/pipeline_launch.rs:2112-2116
fn failover_target(state: &State, stage: Stage) -> Option<AgentKind> {
    let fallback = state.fallback_agent?;
    (stage == Stage::Code && !state.fallback_consumed && fallback != state.agent)
        .then_some(fallback)
}
```
```rust
// Source: crates/devflow-cli/src/pipeline_launch.rs:2121-2134 (wire strings are the `agent_handoff` reason)
enum HandoffReason {
    ResumeAgent,
    RateLimited,
}
impl HandoffReason {
    fn as_wire_str(self) -> &'static str {
        match self {
            HandoffReason::ResumeAgent => "resume --agent",
            HandoffReason::RateLimited => "rate_limited",
        }
    }
}
```
Keep `"rate_limited"` and `"resume --agent"` unchanged (they are in the OPERATIONS events table and doc_check's
`FAILOVER_EVENT_FRAGMENTS`); add one wire string for utilization (name is the planner's, e.g. `"utilization"`).

### Current resume handling of `--agent` (FAIL-06)
```rust
// Source: crates/devflow-cli/src/pipeline_launch.rs:3216-3218, 2969
if agent.is_some_and(|requested| requested != state.agent) {
    return Ok(());
}
// …
let handoff_to = agent.filter(|requested| *requested != state.agent);
```
`--agent <same>` falls through to the recorded-canary refusal and then to no handoff, with no message. The three-way
split: no `--agent` → unchanged refusal; `--agent <same>` with a recorded refusing canary → clear `canary` in the
resume's final commit (pipeline_launch.rs:3061-3097) and print what was done; `--agent <same>` with no refusal → print
that the run is already on that agent and nothing changed; `--agent <other>` → handoff as now. A second refusal ends at
a gate because the re-run canary records its refusal again and `canary_gate` refuses every later launch
(pipeline_launch.rs:540-581); the clear happens only inside an operator's `resume`, so nothing loops.

### Codex classification sketch (D-07b)
```rust
// Sketch, not existing code. Reads one CLI-set field on the final top-level turn.failed.
const CODEX_QUOTA_PREFIXES: &[&str] = &["You\u{2019}ve hit your usage limit", "You've hit your usage limit"];
const CODEX_QUOTA_EXACT: &str = "Quota exceeded. Check your plan and billing details.";
fn codex_quota_retry(message: &str) -> Option<String> {
    let quota = CODEX_QUOTA_PREFIXES.iter().any(|p| message.starts_with(p)) || message == CODEX_QUOTA_EXACT;
    if !quota { return None; }
    let lower = message.to_ascii_lowercase();
    Some(match lower.find("try again at ") {
        Some(i) => message[i + "try again at ".len()..].trim().trim_end_matches('.').to_string(),
        None => "usage limit".to_string(),
    })
}
```
(`to_ascii_lowercase` keeps byte offsets because it only changes ASCII bytes; U+2019 is untouched.)

## State of the Art

| Old Approach | Current Approach | When Changed | Impact |
|--------------|------------------|--------------|--------|
| Failover at Code only, one hop (51 R-2) | Rotation at Plan/Code/Validate, many hops | This phase | `failover_target` and `fallback_line` rewritten |
| Plan relaunch could accept a partial plan (T-51-33) | Plan prompt checks committed plans + STATE.md ready | 54.7-10 (#460) | Plan handoff is safe to enable |
| Cron-resume on rate limit | 52's rate-limit gate with one automatic relaunch | Phase 52 | Exhausted rotation ends at that gate |
| `capture_shows_rate_limit_denial` (bool) | `capture_rate_limit_denial` (three-valued) | Phase 51 D-16 | #274: deprecate the bool wrapper |

**Deprecated/outdated:**
- `State.fallback_agent`, `State.fallback_consumed`, `config::fallback_agent`: kept, `#[deprecated]` (D-01).
- The `fallback_agent` toml key: refused with a rename message (D-01).

## Assumptions Log

| # | Claim | Section | Risk if Wrong |
|---|-------|---------|---------------|
| A1 | `codex-cli 0.177.4` (installed) emits the same `error`/`turn.failed` shape and `You’ve hit your usage limit` text as upstream main `71f031f` | Codex quota payload | A Codex denial stays `Failed` and the second hop never happens; the D-07b stub test still passes, so only a live denial would show it |
| A2 | Adding `#[deprecated]` to `pub` items is a minor-level (not major) finding for `cargo semver-checks --release-type minor` | Pitfall 1, D-01 | semver-checks fails; fall back to doc-comment deprecation only |
| A3 | `utilization` and `unifiedWindows.*.utilization` are fractions in `[0, 1]` (observed 0.11, 0.77; community reports say `allowed` events may omit top-level utilization) | FAIL-02 | A threshold compares against the wrong scale; mitigated by refusing values outside `[0,1]` as "no telemetry" |
| A4 | `devflow discard`/`cleanup` do not delete `.devflow/history/` | FAIL-05 | Archived denials lost on discard; checked only the first 80 lines of `discard_debris` (commands.rs:2463-2540) |
| A5 | #548's stated ordering problem no longer exists at HEAD (`wait_owned_agent` kills same-group leftovers before `finish_stream_threads`) | Summary, Open Questions | #548 needs a code change after all; read from source, not run |

## Open Questions (RESOLVED)

1. **Old `fallback_agent` in a loaded state file.**
   - What we know: D-01 refuses the old toml key and keeps the old state fields, deprecated; new code reads a new list.
   - What's unclear: whether a loaded state with `fallback_agent: Some(x), fallback_consumed: false` and an empty new
     list should behave as a one-member rotation, or be ignored (silently disarming an in-flight dogfood run).
   - Recommendation: ask the operator; the cheap safe choice is to treat it as a one-member rotation at load in the CLI
     (no core change), or refuse `resume` with a message naming `--fallback-agent`.
2. **Utilization handoff when every remaining member is refused.**
   - What we know: D-08 says "with no unused rotation member left, the run continues on the current agent"; D-06 says a
     rotation exhausted by a utilization handoff ends at a plain blocking gate; D-07 says refused members fall through,
     and with none left, to the gate.
   - What's unclear: whether "all members refused at a utilization boundary" should stop at a gate (D-06/D-07) or
     continue on the still-working agent (D-08's spirit). Also whether a refused member stays unused (51 D-05: "A
     refused handoff does not set it") or is dropped.
   - Recommendation: confirm with the operator; research reading is D-08 = empty list beforehand → continue; D-06/D-07
     = members existed but all refused → plain gate; refused members stay unused.
3. **Stale telemetry after a long stop.** D-08 checks at resume too. A window whose `resetsAt` is already past no
   longer describes current usage. Recommendation: ask whether to ignore windows with `resetsAt <= now`; not decided
   by CONTEXT.
4. **`resume --agent X` where X is an unused rotation member.** 51 D-02 refuses `--agent` onto the saved unused
   fallback (pipeline_launch.rs:3241-3261). Widened: refuse naming the member (consistent), or drop X from the
   remaining list. Recommendation: refuse, as today, unless `--fallback-agent …` re-arms.
5. **#548.** The issue says `drive_stream_io` runs before `wait_owned_agent`, delaying a same-group leftover by the
   bounded wait. At HEAD, `wait_owned_agent` (with the #317 group SIGKILL) runs before `finish_stream_threads`
   (monitor.rs:1524, 1550; stop.rs:663-697). Recommendation: one test with a same-group leftover holding stdout that
   asserts no `stream_wait_bounded` event and prompt return; if it passes on HEAD, close #548 with that evidence.
6. **pi and other agents as rotation members.** No classifier reads a pi or Antigravity quota denial; a rotation ending
   on pi turns a pi quota error into the failure gate, not the rate-limit gate. Out of FAIL-01..06's explicit scope;
   worth a follow-up issue.
7. **Should the D-14 field-set test also cover the newer window shape** (`unifiedWindows.*.status`, 158 local events)?
   D-14 names only the phase 44 line. Recommendation: commit both shapes as fixtures with provenance; the newer one comes
   from the operator's local captures (gitignored), so its content needs the operator's OK before it is committed.

### Operator answers (plan-phase, 2026-12-14, answered_by: denniyahh via devflow_ask)

These settle Open Questions 1, 2, 3, 4 and 7. They are operator decisions, not research recommendations.

- **Q1 (old `fallback_agent` in a loaded state): ignore.** A loaded state's old `fallback_agent`/`fallback_consumed` is not mapped to a rotation; the run has no rotation until re-armed. (Operator chose this over the recommended one-member mapping.)
- **Q2 (utilization handoff, every remaining member refused): plain blocking gate; refused members stay unused.** An empty list beforehand continues on the current agent (D-08); members existed but all refused stops at a plain gate (D-06/D-07).
- **Q3 (stale telemetry): ignore windows with `resetsAt <= now`** when evaluating the utilization threshold at a boundary or resume.
- **Q4 (`resume --agent X`, X an unused rotation member): allow, and drop X from the remaining rotation.** This replaces 51 D-02's refusal for rotation members. (Operator chose this over the recommended refusal.)
- **Q7 (newer window-shape fixture): commit both shapes with provenance.** Copy one newer-shape line (`unifiedWindows.*.status`) from local captures into `crates/` after a content check for secrets/PII, alongside the phase 44 line; the D-14 field-set test covers both.
- **Q2 refinement (resume time; asked 2026-12-14 local time, answered 2026-12-15): refuse the resume before any write.** When a `resume` without `--agent` finds utilization over the threshold and every rotation member is refused, the resume is refused with the gate's facts; nothing is written, no timer, refused members stay unused. Chosen over a persisted marker that makes the runner open the plain gate first (a foreground resume holds no runner). In-run boundaries still end at the plain gate.
- Q5 (#548) is settled by the one confirming test described above; Q6 (pi/Antigravity quota classification) stays out of scope as a follow-up.

## Environment Availability

| Dependency | Required By | Available | Version | Fallback |
|------------|------------|-----------|---------|----------|
| cargo / rustc | build, tests | ✓ | workspace toolchain (`rust-toolchain.toml`) | — |
| cargo-nextest | gates | ✓ | 0.9.152 | `scripts/install-nextest.sh` |
| cargo-semver-checks | D-01 additive check | ✓ | installed | — |
| cargo-mutants | D-19 | ✓ (run on mac) | installed; `mac-run` reachable | `AGENTS_LOCAL_HEAVY=1` with a stated reason |
| util-linux `setsid` | FAIL-04 order-2 tests | ✓ | 2.42.4 | — |
| `claude` CLI | dogfood run | ✓ | 2.1.347 | — |
| `codex` CLI | dogfood review lane, A1 | ✓ | codex-cli 0.177.4 | — |
| installed `devflow` | dogfood Plan | ✓ | 4.0.0-alpha.4 (4b98f7d, clean) | reinstall after source changes |
| gh CLI | issue filing | ✓ | used this session | — |

**Missing dependencies with no fallback:** none.
**Missing dependencies with fallback:** none.

## Validation Architecture

### Test Framework
| Property | Value |
|----------|-------|
| Framework | Rust built-in test harness run by cargo-nextest 0.9.152 |
| Config file | `.config/nextest.toml` (`--retries 0` per CLAUDE.md) |
| Quick run command | `cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=<module>::tests::<name>)'` / `cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=<module>::tests::<name>)'` / `cargo nextest run -p devflow --test failover_e2e --no-tests=fail -E 'test(=<name>)'` |
| Full suite command | `scripts/check.sh all` (fmt, clippy `-D warnings`, `cargo nextest run --workspace`, doctests); container parity `scripts/check-in-container.sh` |

Test names below are proposals unless marked "exists". Each new test needs a planted failing control (the repo's
"control must fail for the right reason" rule): assert on the failure text, not only the exit code.

### Phase Requirements → Test Map
| Req ID | Behavior | Test Type | Automated Command | File Exists? |
|--------|----------|-----------|-------------------|-------------|
| FAIL-01 | Single hop still works as a rotation of length one (control) | e2e | `cargo nextest run -p devflow --test failover_e2e --no-tests=fail -E 'test(=a_rate_limited_claude_run_hands_off_to_codex_and_completes_code)'` | ✅ exists (failover_e2e.rs:684); update to list syntax |
| FAIL-01 | No rotation → first denial ends at the rate-limit gate (control) | e2e | `… --test failover_e2e … -E 'test(=a_rate_limited_claude_run_without_a_fallback_waits_at_a_gate)'` | ✅ exists (1082) |
| FAIL-01 | Denial at Plan hands off and Plan relaunches under the next member | unit (LAUNCH_PROBE) | `… --bin devflow … -E 'test(=pipeline_launch::tests::a_denial_at_plan_hands_off_to_the_next_rotation_member)'` | ❌ Wave 0 |
| FAIL-01 | Denial at Validate hands off and Validate reruns | unit | `… -E 'test(=pipeline_launch::tests::a_denial_at_validate_hands_off_and_reruns_validation)'` | ❌ |
| FAIL-01 | Two hops: claude → codex → pi, second leg Codex native JSONL | e2e | `… --test failover_e2e … -E 'test(=a_two_hop_rotation_leaves_codex_on_its_jsonl_quota_denial)'` | ❌ |
| FAIL-01 | Exhausted rotation with reset arms the timer; without reset plain gate; gate lists spent agents | unit | `… -E 'test(=pipeline_outcomes::tests::an_exhausted_rotation_gate_names_the_spent_agents_and_the_reset)'` | ❌ |
| FAIL-01 | A refused member falls through to the next, one `agent_handoff_refused` each | unit | `… -E 'test(=pipeline_launch::tests::a_refused_rotation_member_falls_through_to_the_next)'` | ❌ |
| FAIL-01 | Gaps-only Code handoff reruns the gaps pass; plain Code runs execute-phase (control) | unit | `… -E 'test(=pipeline_launch::tests::a_handoff_in_a_gaps_pass_reruns_the_gaps_pass)'` | ❌ |
| FAIL-01/D-07b | Codex `turn.failed` usage-limit → `RateLimited`; ordinary `turn.failed` → `Failed` | unit | `cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=agent_result::tests::a_codex_usage_limit_turn_failed_is_rate_limited)'` and `…(=agent_result::tests::an_ordinary_codex_turn_failed_stays_failed)` | ❌ |
| FAIL-01/D-01 | `fallback_agents` list parses; old `fallback_agent` key refused with rename message; duplicate / equal-to-agent refused | unit | `… -p devflow-core --lib … -E 'test(=config::tests::fallback_agents_key_resolves_and_the_old_key_is_refused)'` | ❌ |
| FAIL-01/D-01 | Repeatable flag keeps order; flag wins over key | unit + e2e | `… --bin devflow … -E 'test(=tests::start_accepts_a_repeated_fallback_agent_flag)'` (main.rs tests module); `… --test fallback_agent_config … -E 'test(=fallback_flag_wins_over_the_config_key)'` | partial (main.rs:1503; fallback_agent_config.rs:177) |
| FAIL-01/D-04 | `status` shows the rotation on one line | unit | `… -E 'test(=commands::tests::status_shows_the_unused_and_spent_rotation)'` | ❌ |
| FAIL-02 | Above threshold → next stage launches on next member, event reason utilization | unit | `… -E 'test(=pipeline_gate::tests::utilization_over_the_threshold_hands_the_next_stage_to_the_next_member)'` | ❌ |
| FAIL-02 | Below threshold stays (control); windows disagree → highest wins; no telemetry never routes | unit | `… -p devflow-core … -E 'test(=agent_result::tests::stage_utilization_takes_the_highest_window)'`; `… --bin devflow … -E 'test(=pipeline_gate::tests::utilization_below_the_threshold_keeps_the_agent)'` | ❌ |
| FAIL-02 | Threshold outside `0<x<1` refused | unit | `… -p devflow-core … -E 'test(=config::tests::an_out_of_range_rotation_threshold_is_refused)'` | ❌ |
| FAIL-02 | Loop-back handoff renders the new driver's prompt | unit | `… -E 'test(=pipeline_gate::tests::a_utilization_handoff_at_the_loop_back_renders_the_new_drivers_prompt)'` | ❌ |
| FAIL-03 | Relaunched prompt carries from-agent, reason, don't-discard text verbatim; first launch carries none | unit + e2e | `… -p devflow-core … -E 'test(=prompt::tests::the_handoff_block_names_the_agent_the_reason_and_the_uncommitted_work)'`; e2e assertion in the two-hop test on `claude_prompts()`/stub stdin log | ❌ |
| FAIL-03 | Restart between handoff commit and relaunch keeps the block | unit | `… --bin devflow … -E 'test(=pipeline_launch::tests::a_resume_after_the_handoff_commit_keeps_the_handoff_block)'` (use `test_hold("after_failover_commit")`, pipeline_launch.rs:2358-2359) | ❌ |
| FAIL-04 | Order 1: partial line teed at EOF after the idle check → torn, not `RateLimited`; complete-line control → `RateLimited` | integration (in-crate, real `run_stage`) | `… -p devflow-core --lib … -E 'test(=monitor::tests::a_partial_line_read_at_eof_after_the_idle_check_is_torn)'` and `…(=monitor::tests::a_complete_denial_at_the_idle_check_is_rate_limited)` | ❌ |
| FAIL-04 | Order 2: escaped holder, partial denial → torn; complete denial with holder → `RateLimited`; holder and no partial → unchanged | integration | `…(=monitor::tests::a_partial_line_held_by_an_escaped_process_is_torn)`, `…(=monitor::tests::a_complete_denial_held_by_an_escaped_process_is_rate_limited)`, `…(=monitor::tests::an_escaped_holder_with_no_partial_bytes_changes_nothing)` | ❌ |
| FAIL-05 | First denial archived once per capture; `allowed`/`allowed_warning` not archived; second capture archived; re-read no second file | unit | `… -p devflow-core … -E 'test(=agent_result::tests::the_first_denial_event_of_a_capture_is_archived_once)'` | ❌ |
| FAIL-05 | Archive survives `prune_history` | unit | `…(=agent_result::tests::capture_pruning_keeps_archived_denial_events)` | ❌ |
| FAIL-05 | Denial fixtures match the live field set (copied live line) | unit | `…(=agent_result::tests::denial_fixtures_carry_the_live_rate_limit_event_field_set)` | ❌ |
| FAIL-06 | `resume --agent <same>` clears a refusing canary once and says so; no `--agent` still refuses; `--agent <other>` hands off | unit | `… --bin devflow … -E 'test(=pipeline_launch::tests::resume_with_the_same_agent_reruns_a_refused_canary_once)'` | ❌ |
| FAIL-06 | Second refusal for the same agent ends at a gate, not a loop | e2e | `… --test failover_e2e … -E 'test(=a_second_canary_refusal_for_the_same_agent_ends_at_a_gate)'` | ❌ |
| #272 | Nested 429 / `parent_tool_use_id` result no longer classifies; top-level still does | unit | `… -p devflow-core … -E 'test(=agent_result::tests::the_single_document_classifier_reads_top_level_fields_only)'` | ❌ |
| #274 | Wrapper deprecated, still agrees with the three-valued answer | unit | existing callers at agent_result.rs (tests ~7710-7749 per #274) under `#[allow(deprecated)]` | ✅ (adjust) |
| #287 | Hung pi/hermes health probe → refusal with its own event, at handoff and at start/resume | unit | `… -p devflow-core … -E 'test(=agents::pi::tests::health_fails_closed_on_a_hung_probe)'`; `… --bin devflow … -E 'test(=pipeline_launch::tests::a_hung_member_health_check_is_a_refused_handoff)'` | ❌ (opencode analogue exists, opencode.rs:1615) |
| #323 | Non-Claude primary hop; production gate-context render; failed relaunch at `MAX_INFRA_FAILURES - 1` | unit/e2e | `…(=pipeline_launch::tests::a_codex_primary_hands_off_on_a_rate_limit)`, `…(=pipeline_outcomes::tests::the_rate_limit_gate_context_is_the_production_render)`, `…(=pipeline_launch::tests::a_failed_relaunch_one_short_of_the_infra_ceiling_gates)` | ❌ |
| docs | OPERATIONS/README/guides name the list key, the repeatable flag and the new event reason | unit | `… -p devflow-core … -E 'test(=doc_check::operations_md_documents_the_fallback_agent_and_its_events)'` | ✅ exists (doc_check.rs:891); update fragments |
| D-01 | `devflow-core` change is additive | tool | `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` (exit 0, `Checked N checks` with N > 0) | n/a |

### Sampling Rate
- **Per task commit:** the task's named tests, one command each, chained with `&&`.
- **Per wave merge:** `cargo nextest run -p devflow-core --lib` and `cargo nextest run -p devflow --bin devflow`, plus `--test failover_e2e` and `--test fallback_agent_config`.
- **Phase gate:** `scripts/check.sh all` green, then `scripts/check-in-container.sh` before push.

### Wave 0 Gaps
- [ ] Committed live-shape fixture under `crates/` (copy of phase 44 line 11, provenance comment) for FAIL-05 and the e2e denial strings in `failover_e2e.rs` (`CLAUDE_REJECTED_RATE_LIMIT_EVENT`, failover_e2e.rs:46-47).
- [ ] Codex JSONL stub turn in `failover_e2e.rs` printing `error` + `turn.failed` with the U+2019 message.
- [ ] A `pi` stub in `failover_e2e.rs` (for the third rotation member), or use `claude` as the third leg if `pi`'s stub is too costly.
- [ ] A hanging-stub helper for health probes (reuse opencode's hung-probe pattern, opencode.rs:1377-1440).
- [ ] Shared bounded-probe helper moved out of `opencode.rs` before pi/hermes use it.

## Security Domain

`security_enforcement` is absent from `.planning/config.json`, so this section applies.

### Applicable ASVS Categories

| ASVS Category | Applies | Standard Control |
|---------------|---------|-----------------|
| V2 Authentication | no | — |
| V3 Session Management | no | — |
| V4 Access Control | no | — |
| V5 Input Validation | yes | Typed parsing of toml keys (`AgentKind::from_str`, range-checked `f64`); classifier reads only CLI-set top-level fields |
| V6 Cryptography | no | — |
| V12 Files and Resources | yes | Archive path built from phase id, stage enum, epoch and a validated uuid only; temp-plus-rename write |

### Known Threat Patterns for this stack

| Pattern | STRIDE | Standard Mitigation |
|---------|--------|---------------------|
| Agent-authored text forging a denial (e.g. echoing `You’ve hit your usage limit` in an `item.completed`) to force a hop | Spoofing / Tampering | Match only `turn.failed.error.message` on the final top-level event; never scan `item.*` text (T-30-12 precedent, agent_result.rs:1425-1433) |
| A subagent's `rate_limit_event` routing the run | Spoofing | Top-level only (`is_top_level`, agent_result.rs:1205), as the denial classifier already does |
| A `uuid` from the capture used in a filename (path traversal) | Tampering | Accept the uuid only if it is hex-and-dash; otherwise use the fallback key |
| Prompt injection through the handoff block | Tampering | Build the block from enums (`AgentKind`, reason) only; no capture or note text in it |
| A standing fallback selected by environment | Elevation | No env var (51 R-3), pinned by `no_environment_variable_selects_the_fallback_agent` (doc_check.rs:1887) |
| A hung health probe parking the supervisor (#287) | Denial of service | Bounded probe with group kill; expiry is a named refusal |

## Sources

### Primary (HIGH confidence)
- Repository at HEAD `997aa31`, read this session: `crates/devflow-core/src/{state.rs,config.rs,agent_result.rs,monitor.rs,prompt.rs,reset_time.rs,doc_check.rs,stop.rs,history.rs,agents/{mod,opencode,pi,hermes,codex}.rs}`, `crates/devflow-cli/src/{pipeline_launch.rs,pipeline_gate.rs,pipeline_outcomes.rs,preflight.rs,commands.rs,main.rs,commands/rate_limit_view.rs,history_view/attempt_index.rs}`, `crates/devflow-cli/tests/{failover_e2e.rs,fallback_agent_config.rs}`, `OPERATIONS.md:41-43, 759-900`, `README.md:117`, `scripts/check.sh`
- GitHub issues #169, #255, #272, #274, #280, #287, #302, #309, #322, #323, #548 (`gh issue view`), and `.planning/audits/2026-11-22-backlog-migration.md` for the 999.x mapping
- `.planning/reviews/2026-12-14-phase-55-context/SUMMARY.md`
- Local captures scan (416 `rate_limit_event` lines) and the phase 44 evidence line
- Scratch crate test of `#[deprecated]` field behaviour (rustc, this session)

### Secondary (MEDIUM confidence)
- [openai/codex `codex-rs/protocol/src/error.rs`](https://github.com/openai/codex/blob/main/codex-rs/protocol/src/error.rs) at `71f031f` — usage-limit message templates
- [openai/codex `codex-rs/exec/src/exec_events.rs`](https://github.com/openai/codex/blob/main/codex-rs/exec/src/exec_events.rs) and `event_processor_with_jsonl_output.rs` — `error`/`turn.failed` JSONL shape

### Tertiary (LOW confidence)
- [claudeissues #41185](https://claudeissues.com/issue/41185-rate-limit-event-include-utilization-in-allowed-status) and [#91857](https://claudeissues.com/issue/91857-agent-sdk-rate-limit-event-already-carries-per-bucket-unifiedwindows-utilization) — `allowed` events omit top-level utilization, `unifiedWindows` present (consistent with the local scan)
- [zag-agent codex_usage_limits docs](https://docs.rs/zag-agent/0.18.0/zag_agent/providers/codex_usage_limits/) — Codex puts the limit text in an `error`/`turn.failed` message

## Metadata

**Confidence breakdown:**
- Standard stack: HIGH — no new dependency; versions read from Cargo.toml and installed tools.
- Architecture: HIGH — every choke point read at HEAD with line numbers.
- Pitfalls: HIGH for in-repo ones (deprecation lint reproduced; prune behaviour read); MEDIUM for Codex payload; LOW for utilization semantics below the warning threshold.

**Research date:** 2026-12-14
**Valid until:** 2027-01-13 for in-repo findings (re-check line numbers after any merge into `feature/phase-55`); 7 days for the Codex payload (fast-moving upstream).
</content>
</invoke>
