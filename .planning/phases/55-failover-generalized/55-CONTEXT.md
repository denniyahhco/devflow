# Phase 55: Failover Generalized - Context

**Gathered:** 2026-12-13
**Status:** Ready for planning, with five auto-selected decisions awaiting the operator's word (see "Provenance")

<domain>
## Phase Boundary

A quota denial at Plan, Code or Validate, or rate-limit telemetry crossing a configured threshold before a denial,
hands the run to the next agent in a configured, ordered rotation, as many times as the rotation allows. The agent
taking over is told whose work it inherits and why. The capture classifier never mistakes a torn line for a rate
limit. Phase 51's single hop at Code becomes a rotation of length one. An exhausted rotation ends at Phase 52's
rate-limit gate (52-CONTEXT D-15..D-17). Requirements: FAIL-01..FAIL-06, plus the folded issues #169, #287, #272,
#274, #323 (ROADMAP) and #547, #548 (triage 2026-12-13).

Out of scope: the question channel and the ledger (ROADMAP: "nothing here needs" them); `devflow init` and run
chaining (Phase 56); the `gate answer` follow-ups #557/#559/#560/#561, which are on a separate backlog branch.

</domain>

<decisions>
## Implementation Decisions

### Provenance (read this first)
This discuss ran in `--auto`: no question was put to the operator. Every decision below is one of:
- **[operator]**: already decided by the operator in ROADMAP.md, REQUIREMENTS.md or an earlier CONTEXT, cited.
- **[auto]**: Claude's recommended option, selected without the operator. It is a recommendation, not an operator
  decision.
- **[auto, needs operator]**: an [auto] choice that changes DevFlow's operator surface or run behaviour. Operator
  rule 2026-12-07: such a change needs the operator's word first. The planner may plan against it; Code must not
  start on it until the operator has confirmed or changed it. These are D-01, D-02, D-06, D-08 and D-13.

### Rotation configuration surface
- **D-01 [auto, needs operator]:** The rotation is the ordered list of agents that follow the starting agent. The
  start stays `--agent`. `--fallback-agent <agent>` becomes repeatable, and the order given is the rotation order;
  `devflow.toml` gets a list key `fallback_agents = ["codex", "pi"]`, and the flag wins when given (Phase 51 R-3's
  rule). The single-value `fallback_agent` key is replaced by the list, with no compatibility read (operator
  2026-10-12: no migration work). No environment variable (51 R-3). Rejected alternative: a list that includes the
  starting agent, which can contradict `--agent`.
  — **Reversibility:** costly — the flag, the toml key and the persisted state field are operator surface and state
  format.
- **D-02 [auto, needs operator]:** Each agent is used at most once per run: no wrap-around. A rotation member equal
  to the starting agent, or listed twice, is refused at `start`/`resume` naming the duplicate (51 D-02 widened).
  The launch-time checks of 51 D-03 (binary, driver health, `devflow_ask` registration, launch shape) apply to every
  member and stay best effort; the full preflight runs again at each handoff (51 D-07).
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
- **D-06 [auto, needs operator]:** The exhausted-rotation gate is 52's gate unchanged: it names the reset time and
  resume command of the agent the run is on (the last one denied), and its one automatic relaunch goes to that
  agent (52 D-15, D-16). The budget stays one automatic relaunch per run. Issue #547 asks whether that budget is
  right; this phase does not widen it without the operator's answer. Rejected for now: relaunching on whichever
  rotation member resets first, which needs every member's reset time tracked.
- **D-07 [auto]:** Carried from Phase 51 and applied to every stage: the tree is handed over as-is (D-10); a hop does
  not count toward the infra ceiling (D-06); a handoff refused at runtime falls through to the next member, and
  when none is left to the gate, with an `agent_handoff_refused` event per refusal (D-07); a relaunch that fails
  after the handoff is never silent (D-04); the recorded canary is invalidated at each handoff (D-04).
- **D-07a [auto]:** The interrupted operation is continued, not the stage's default prompt (51 D-09, whose Plan half
  R-2 dropped and this phase restores): a Plan handoff with an incomplete plan on disk does not report the stage
  done (control: a complete plan still short-circuits); a Code handoff during an audit-fix pass runs the audit-fix
  workflow (control: a plain Code handoff runs execute-phase); a Validate handoff reruns validation. Mechanism is
  the planner's.

### Utilization-aware routing (FAIL-02)
- **D-08 [auto, needs operator]:** Off unless configured: there is no default threshold. One `devflow.toml` key
  sets it as a fraction of the window (name is the planner's, e.g. `rotate_at_utilization = 0.9`); no flag and no
  environment variable. It is checked at the stage boundary only: a stage in flight is never interrupted, and the
  next stage launches on the next rotation member (ROADMAP criterion 2). An agent whose stream carries no such
  telemetry never routes early. A utilization handoff spends the agent it leaves, like a denial (D-02).
- **D-09 [operator]:** The event log records the handoff with utilization, not denial, as its reason. Control:
  telemetry below the threshold keeps the next stage on the same agent (ROADMAP criterion 2).

### What the agent taking over is told (FAIL-03)
- **D-10 [operator]:** The relaunched agent's prompt names the agent it takes over from, why (denial, utilization,
  canary refusal), and that the tree may hold that agent's uncommitted work which must not be discarded, verbatim
  in the captured prompt. Control: a first launch with no handoff carries none of that text (ROADMAP criterion 3).
- **D-11 [auto]:** One sentence block, built in one place for all three reasons, and also used by
  `resume --agent`. A canary refusal does not rotate by itself: that reason reaches the prompt only through
  `devflow resume --agent <other>` after a refusal. Automatic rotation on canary refusal is not in FAIL-01..06.

### Classifier, archive and fixtures (FAIL-04, FAIL-05)
- **D-12 [operator]:** Both torn-line orders classify as torn, never `RateLimited`, each with its own named test
  and a paired control where the complete line does classify as `RateLimited` (ROADMAP criterion 4). FAIL-04 and
  FAIL-05 can be the phase's first wave (ROADMAP sequencing note).
- **D-13 [auto, needs operator]:** The first non-`allowed` `rate_limit_event` of each run is archived verbatim as
  one file under `.devflow/history/` named for the phase and time; later ones in the same run are not. Control: an
  `allowed` event is not archived (ROADMAP criterion 5).
- **D-14 [auto]:** The denial fixtures are checked against the field set of a recorded live event that is committed
  to the repo. No live denial capture survives (999.212), so the planner must say where that recorded event comes
  from: a real denial captured by D-13 during this phase, or the 2026-11-08 probe's shape if it is still on disk.
  If neither exists when Code runs, that is a checkpoint for the operator, not a hand-written "live" fixture.
- **D-15 [auto]:** Folded classifier issues: #272 the single-document classifier matches top-level fields only, as
  OPERATIONS.md promises; #274 `capture_shows_rate_limit_denial` becomes a deprecated thin wrapper over the
  three-valued function (additive, passes the semver check; removal waits for the major release); #169 is settled
  by D-12's tests; #548 end leftover process-group members before the bounded stdout wait, planned with the
  FAIL-04 order where an escaped process holds stdout.

### Canary re-run and remaining folded issues (FAIL-06)
- **D-16 [operator]:** A delivery canary refusal can be re-run for the same agent, and
  `devflow resume --agent <same>` says what it did. Control: a second refusal for the same agent ends at a gate
  again, not in a loop (ROADMAP criterion 5).
- **D-17 [auto]:** #287: every driver's health check called at a handoff has a deadline; a hung check is a refusal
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

- ROADMAP's example rotation is `claude, codex, antigravity`. Today only `claude`, `codex` and `pi` have a `devflow_ask` registration, so `antigravity` is refused as a fallback at launch (OPERATIONS.md). This phase does not change that.
- The live evidence to beat (ROADMAP): one probe with a synthetic denial (claude → codex, 2026-11-08) and no surviving raw capture of a real denial.

</specifics>

<deferred>
## Deferred Ideas

- Relaunching on whichever rotation member resets first, and a wider automatic-relaunch budget (#547), unless the operator chooses them at D-06.
- Automatic rotation on a canary refusal.
- A `devflow_ask` registration for opencode, hermes and antigravity (backlog 999.248).
- Wrap-around rotation.

</deferred>

---

*Phase: 55-failover-generalized*
*Context gathered: 2026-12-13*
