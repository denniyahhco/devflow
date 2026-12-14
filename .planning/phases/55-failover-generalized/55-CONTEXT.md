# Phase 55: Failover Generalized - Context

**Gathered:** 2026-12-13
**Status:** Ready for planning. Revised 2026-12-14 after a challenge-lens review of this file (codex, Antigravity, DeepSeek;
`.planning/reviews/2026-12-14-phase-55-context/SUMMARY.md`); the operator approved the revised D-01, D-02, D-06, D-08, D-13
and D-14 the same day.

<domain>
## Phase Boundary

A quota denial at Plan, Code or Validate, or rate-limit telemetry crossing a configured threshold before a denial,
hands the run to the next agent in a configured, ordered rotation, as many times as the rotation allows. The agent
taking over is told whose work it inherits and why. The capture classifier never mistakes a torn line for a rate
limit. Phase 51's single hop at Code becomes a rotation of length one. An exhausted rotation ends at Phase 52's
rate-limit gate (52-CONTEXT D-15..D-17). Requirements: FAIL-01..FAIL-06, plus the folded issues #169, #287, #272,
#274, #323 (ROADMAP) and #548 (triage 2026-12-13). #547 (the automatic-relaunch budget) was triaged here and is not
built: D-06 keeps the budget and leaves #547 open for the operator.

Out of scope: the question channel and the ledger (ROADMAP: "nothing here needs" them); `devflow init` and run
chaining (Phase 56); the `gate answer` follow-ups #557/#559/#560/#561 (merged in PR #562 and released in 4.0.0-alpha.4).

</domain>

<decisions>
## Implementation Decisions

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

</decisions>

<canonical_refs>
## Canonical References

**Downstream agents MUST read these before planning or implementing.**

### Scope and requirements
- `.planning/ROADMAP.md` § "Phase 55: Failover Generalized" — goal, five success criteria with controls, folded issues
- `.planning/REQUIREMENTS.md` § "Failover generalized (FAIL)" — FAIL-01..FAIL-06

### Prior decisions this phase builds on
- `.planning/milestones/v3.0.0-phases/51-rate-limit-agent-failover/51-CONTEXT.md` — R-1..R-5, D-01..D-12: the single hop this phase generalizes
- `.planning/phases/52-subtract-and-stabilize/52-CONTEXT.md` D-15..D-17 — the rate-limit gate and its one automatic relaunch
- `.planning/phases/54.8-stop-state-and-recovery-integrity/54.8-10-SUMMARY.md` — D-13/#299: handoff and fallback re-arm in one state commit

### Current behaviour (operator docs)
- `OPERATIONS.md` § "Rate-limit failover" — the two answers, the timer, torn-line rules, the failover events table
- `README.md` (rate-limit paragraph, about line 117) — classifier rules and the fallback summary

### Issues folded in
- GitHub denniyahh/devflow #169, #272, #274, #287, #323, #547, #548, #433, #434

</canonical_refs>

<code_context>
## Existing Code Insights

### Reusable Assets
- `hand_off_agent` (`crates/devflow-cli/src/pipeline_launch.rs`): the one substitution shared by `resume --agent` and failover.
- `State.fallback_agent`, the consumed mark and `rate_limit_auto_relaunch_used` (`crates/devflow-core/src/state.rs`); the `fallback_agent` toml key (`crates/devflow-core/src/config.rs`).
- `capture_rate_limit_denial` (three-valued) and `capture_shows_rate_limit_denial` (`crates/devflow-core/src/agent_result.rs`).
- `canary_gate` (`pipeline_launch.rs`), `crates/devflow-core/src/canary.rs`, `idempotent_stage_prompt` (`crates/devflow-core/src/prompt.rs`).
- Tests: `crates/devflow-cli/tests/failover_e2e.rs`, `fallback_agent_config.rs`.

### Established Patterns
- `devflow-core` is published: additive `pub` changes only, checked with `cargo semver-checks` (CLAUDE.md).
- Every new `DEVFLOW_*` read or `Command` variant is documented in the same change or `doc_check` fails.
- Gates are named Rust tests run through `cargo nextest ... --no-tests=fail -E 'test(=path)'`.

### Integration Points
- A scan found no reader of `utilization` or `unifiedWindows` outside tests: FAIL-02's telemetry parsing is new code (unverified beyond that scan; `crates/devflow-cli/src/commands/rate_limit_view.rs` is the nearest existing reader of rate-limit data).
- The rate-limit gate and timer live in `crates/devflow-cli/src/pipeline_gate.rs`.

</code_context>

<specifics>
## Specific Ideas

- ROADMAP's example rotation is `claude, codex, antigravity`; the acceptance fixture uses `claude, codex, pi`. Today only `claude`, `codex` and `pi` have a `devflow_ask` registration, so `antigravity` is refused as a fallback at launch (OPERATIONS.md). This phase does not change that.
- The live evidence to beat (ROADMAP): one probe with a synthetic denial (claude → codex, 2026-11-08) and no surviving raw capture of a real denial.

</specifics>

<deferred>
## Deferred Ideas

- Relaunching on whichever rotation member resets first, and a wider automatic-relaunch budget (#547, open for the operator).
- Automatic rotation on a canary refusal.
- A `devflow_ask` registration for opencode, hermes and antigravity (backlog 999.248).
- Wrap-around rotation.

</deferred>

---

*Phase: 55-failover-generalized*
*Context gathered: 2026-12-13*
