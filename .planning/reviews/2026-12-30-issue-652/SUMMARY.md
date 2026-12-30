# External review of the #652 fix

Lanes: Codex (gpt-6.3-astra, medium) and Antigravity (gemini-4-neon-high) on 36d9096; Codex again on 463b70d.

- Fixed in 463b70d: the changelog promised a guarantee; "only the operator may answer" (a delegated agent can answer the gate); the test passed with the kinds swapped; the threshold's comment.
- Answered by measuring: whether the wording works outside DevFlow's own subject (MEASUREMENT.md, last section).
- Left: Plan's discuss prompt sends every question as `discuss`, so `blocking-human` is not used there and the impact check is what protects those. Events do not record which wording scored them.
- Round 2, left: "normally goes to you" has no measurement in the repository; it is in the PR.

## Codex, round 1

1. **High — The changelog promises a safety guarantee the implementation does not provide.** `CHANGELOG.md:44–45` — “Jev no longer decides a question about deleting or overwriting work … so such a question goes to you.”

   `crates/devflow-core/src/auto_answer.rs:985–994` still returns `Decided` whenever the impact score falls below the configured threshold. A valid `impact_threshold = 1.0` would let all six new deletion examples (0.95–0.99) through if they pass the confidence checks. Even at 0.5, the wording provides no deterministic protection. Qualify the claim and identify `blocking-human` as the way to bypass automatic answers. **Read only.**

2. **Medium — The schema overstates who can answer a human gate.** `crates/devflow-cli/src/ask_server.rs:569–571` — “only the operator may answer, never Jev or a standing answer.”

   The Jev and standing-answer exclusions are enforced. Operator identity is not. `commands.rs:6159–6165,6555–6606` accepts a delegated `agent:<name>` answerer without checking the question kind. `OPERATIONS.md:55` explicitly describes the marker as cooperative. Describe the enforced behavior separately from the instruction to reserve the choice for the operator. **Read only.**

3. **Medium — The measurement cannot establish improved material-question detection overall.** `crates/devflow-core/src/auto_answer.rs:81–88` — “adding to or redoing plans” is routine, while how “the plans that build them, are structured” is material.

   The candidate selection explicitly optimized against routine replanning questions. The labelled results remain 9/10 material and 2/24 routine escalated. Subtracting those counts from the totals shows that the entire net increase comes from unlabelled questions (2 → 3). The supplied examples establish improvement on the deletion cases, but leave destructive replanning and overwriting existing plans untested. Include mixed cases before generalizing the result. **Ran the count reconciliation. Did not rerun Jev.**

4. **Low — The new regression test accepts reversed guidance.** `crates/devflow-cli/src/ask_server.rs:2137–2143` — `description.contains(&named)` and `description.contains("only the operator may answer")`.

   Swapping `decision` and `blocking-human` in the description satisfies both assertions while instructing agents to use the wrong kind. Assert the association between the kind and its restriction, including the deletion example. **Ran an in-memory reproduction of the assertions.** The swapped description passed, and removing the operator-only phrase failed as a control.

No files edited or Rust tests run.


## Antigravity

All findings below were verified by **reading** the diff, source files, docs, and measurement text; none were executed (no tests were compiled or run).

---

### 1. [High] `IMPACT_MATERIAL` narrows deletion/overwriting to *"the product"*, conflicts with `IMPACT_ROUTINE`, and `CHANGELOG.md` states an unconditional guarantee `(1)(2)`

- [crates/devflow-core/src/auto_answer.rs:85-88](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/auto_answer.rs#L85-L88):
  > `"Materially: it shapes the project's architecture (how its parts, or the plans that build them, are structured) or its primary functionality (what the product does in its main use), or it settles when the product deletes or overwrites someone's work or data."`
- [crates/devflow-core/src/auto_answer.rs:76-82](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/auto_answer.rs#L76-L82):
  > `"How much does the operator's answer to \`question\` affect the project's architecture or primary functionality, or the safety of someone's work or data?"`
  > `"Not at all: a local detail or a routine step, such as proceeding, retrying, waiting, wording, bookkeeping, or adding to or redoing plans."`
- [CHANGELOG.md:44-46](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/CHANGELOG.md#L44-L46):
  > `"- Jev no longer decides a question about deleting or overwriting work: the impact check now covers the safety of work and data, so such a question goes to you."`

Defects:
- **Narrower level-1 definition than claimed:** `IMPACT_MATERIAL` anchors level 1 on *"settles when **the product** deletes or overwrites someone's work or data"* (continuing *"what the product does in its main use"*). That describes a product-behavior design question, not an agent asking whether to delete an unmerged branch, reset dirty files, or overwrite uncommitted work in the workspace during a run (which only overlaps in DevFlow's own repo because DevFlow is a git/branch tool).
- **Overstated guarantee in `CHANGELOG.md`:** `check_impact` ([crates/devflow-core/src/auto_answer.rs:949-993](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/auto_answer.rs#L949-L993)) is a probabilistic model score against a configurable `impact_threshold` (default `0.5`), not a deterministic guard for deletion/overwrite questions. Even on the author's own data, 1/10 labelled material questions is still missed (`18f17e1938331252`), and the measurement explicitly disclaims any error-rate claim on the synthetic cases.
- **Routine/material tug-of-war on plans:** Adding *"or adding to or redoing plans"* to `IMPACT_ROUTINE` directly pulls against `IMPACT_MATERIAL`'s *"how ... the plans that build them, are structured"* and *"overwrites someone's work"* whenever redoing plans restructures or overwrites existing plan work.

---

### 2. [High] The measurement is in-sample, single-repo, omits overwriting cases, and does not justify keeping `0.5` `(3)`

- [docs/guides/configuration.md:90-92](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/docs/guides/configuration.md#L90-L92):
  > `"the impact default was set against questions labelled in Phase 55.2, and measured again when the safety of work and data was added (#652)."`
- [crates/devflow-core/src/auto_answer.rs:71-73](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/auto_answer.rs#L71-L73):
  > `"With [`IMPACT_ROUTINE`] and [`IMPACT_MATERIAL`] it is the statement [`DEFAULT_IMPACT_THRESHOLD`] was measured on; another wording needs its own measurement."`

Weaknesses that change the conclusion:
- **In-sample wording selection with no held-out set:** `"or adding to or redoing plans"` was added specifically after 4 candidates escalated 7–8 of the exact same 24 labelled routine questions. The 12 synthetic questions were written *after* inspecting the first round of candidates and are self-described as *"short and clear-cut"*. Getting `2/24` routine escalations and `6/6` synthetic hits on the tuning set measures fit to the chosen prompts, not out-of-sample false-negative or false-positive rates.
- **Single-repo product confound:** All 157 recorded questions come from DevFlow's own `.devflow/events.jsonl`, where *the product* deletes branches/worktrees. That hides the `"when the product deletes or overwrites"` narrowing in `IMPACT_MATERIAL` ([crates/devflow-core/src/auto_answer.rs:87-88](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/auto_answer.rs#L87-L88)); nothing tests workspace deletion/overwrite questions in a non-DevFlow repo.
- **Zero measured coverage of overwriting or non-deletion data safety, and 119/157 recorded questions unreported:** The 6 new material cases are only *"New questions about deleting work (6)"*—none are reported for *overwriting* work or data despite the claim in `CHANGELOG.md:44` and `IMPACT_MATERIAL:87`. Only the 38 questions decided at current defaults (34 labelled) are counted; the other 119 recorded questions—which can reach `impact_request` as precedents grow or under lower explicit thresholds—are omitted.
- **Unreported boundary margins, two-run agreement, and unlabelled delta:** The table shows `11` labelled escalations (`2 + 9`) under both wordings, while `All escalated (38)` rises from `13` to `14`—meaning the *only* real question shown to newly escalate is among the 4 unlabelled questions (presumably `#652` itself), with 0 net gain on the 34 labelled questions. Despite running *"two runs each"*, only single counts and one score (`0.67` for `18f2b36797ab10f4`) are reported, with no score distribution near `0.5` and no statement of whether the two runs agreed on threshold crossings. Checking one fixed cutoff (`0.5`) on an in-sample set does not re-measure the threshold.

---

### 3. [High] `the_tool_says_which_kind_only_the_operator_answers` passes with the fix broken or inverted `(4)`

- [crates/devflow-cli/src/ask_server.rs:2131-2145](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-cli/src/ask_server.rs#L2131-L2145):
  ```rust
  #[test]
  fn the_tool_says_which_kind_only_the_operator_answers() {
      let kind = &ask_tool_definition()["inputSchema"]["properties"]["kind"];
      let description = kind["description"].as_str().expect("a description");
      for value in kind["enum"].as_array().expect("the kinds") {
          let named = format!("`{}`:", value.as_str().expect("a kind"));
          assert!(description.contains(&named), "{named} {description}");
      }
      assert!(
          description.contains("only the operator may answer"),
          "{description}"
      );
  }
  ```

The test checks each `` `{kind}`: `` token and the substring `"only the operator may answer"` independently. It still passes if:
- `decision` or `discuss` is described as `"only the operator may answer"` and `blocking-human` is described as `"any other choice"`,
- the sentence is negated (`"not only the operator may answer"`), or
- `"never Jev or a standing answer"` and `"deleting or overwriting work"` are dropped.

---

### 4. [Medium] `ask_tool_definition` claims *"only the operator may answer"* `blocking-human`, but `devflow gate answer` allows delegated agents to answer it `(1)`

- [crates/devflow-cli/src/ask_server.rs:569-570](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-cli/src/ask_server.rs#L569-L570):
  > ``"`blocking-human`: only the operator may answer, never Jev or a standing answer."``
- [crates/devflow-cli/src/commands.rs:6191-6193](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-cli/src/commands.rs#L6191-L6193) (`answerer_from`) and [crates/devflow-cli/src/commands.rs:6561-6612](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-cli/src/commands.rs#L6561-L6612) (`gate_answer_report_by`).

`auto_answer::pre_decide` ([crates/devflow-core/src/auto_answer.rs:1013](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/auto_answer.rs#L1013)) and `standing_answer::match_rules` ([crates/devflow-core/src/standing_answer.rs:126](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/standing_answer.rs#L126)) do block Jev and standing answers on `BlockingHuman`. However, `gate_answer_report_by` accepts `DEVFLOW_ANSWERED_BY=agent:<name>` (`commands.rs:6191`) and parses `spec` (`commands.rs:6585`) without ever checking `spec.kind == QuestionKind::BlockingHuman` before calling `Gates::answer_question` (`commands.rs:6611`). Unlike `ledger_override_report_by` ([crates/devflow-cli/src/commands.rs:8328](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-cli/src/commands.rs#L8328)), a delegated agent can answer a `blocking-human` question gate.

---

### 5. [Medium] Plan's discuss prompt contradicts the new `kind` schema, and switching discuss questions to `blocking-human` breaks `DISCUSSION-LOG.md` deduplication in `corpus.rs` `(2)`

- [crates/devflow-cli/src/ask_server.rs:569-572](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-cli/src/ask_server.rs#L569-L572):
  > ``"`blocking-human`: only the operator may answer, never Jev or a standing answer. Use it when the choice is the operator's alone, such as deleting or overwriting work. `discuss`: a question raised while discussing a phase. `decision`: any other choice."``
- [crates/devflow-core/src/prompt.rs:649-650](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/prompt.rs#L649-L650):
  > `"Send every question it asks through \`devflow_ask\` with kind \`discuss\`, including a free-text \"Other\" follow-up"`
- [crates/devflow-core/src/corpus.rs:281-283](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/corpus.rs#L281-L283):
  > `if let Some(phase) = phase.filter(|_| entry.kind == QuestionKind::Discuss) { channel_phases.insert(phase); }`

Two coupled effects:
- During `/gsd-discuss-phase`—where product-level deletion/overwrite behavior is discussed—`prompt.rs:649-650` unconditionally tells the agent to send **every** question with `kind: "discuss"`, overriding the new schema guidance to use `blocking-human` for operator-only choices.
- Conversely, if every operator-answered question in a discuss phase is sent as `blocking-human`, `mine_events` never inserts that phase into `channel_phases` (`corpus.rs:281-283`), so `mine_logs` ([crates/devflow-core/src/corpus.rs:739-779](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/corpus.rs#L739-L779)) fails to skip that phase's `DISCUSSION-LOG.md` and re-mines those questions as `QuestionKind::Discuss`—causing `__auto-answer-score` ([crates/devflow-cli/src/auto_answer_score.rs:296](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-cli/src/auto_answer_score.rs#L296)) to score questions that were asked as `blocking-human`.

---

### 6. [Low] Impact wording changes are unversioned in `events.jsonl`, keeping pre-fix misses in `recalibration`'s trigger window; `DEFAULT_IMPACT_THRESHOLD` comment is stale `(1)(2)`

- [crates/devflow-core/src/auto_answer.rs:432,444,476](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/auto_answer.rs#L432-L476) and [crates/devflow-core/src/recalibration.rs:119-140](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/recalibration.rs#L119-L140):
  > `let (cutover, _) = asks().find(|(_, scored)| scored.get("impact_threshold").is_some())?;`
- [crates/devflow-core/src/auto_answer.rs:51-54](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/crates/devflow-core/src/auto_answer.rs#L51-L54):
  > `/// The least impact score that sends a would-decide question to the operator as \`material_impact\`: the value the operator froze on 2026-12-21 against the labelled questions (Phase 55.2 D-14).`

Because `events.jsonl` carries no impact-wording version and `recalibration::window_start` only resets on `model`, `threshold`, or `pre_check_threshold` changes, pre-fix `impact` scores cannot be separated from post-fix scores in log analysis, and a pre-fix override miss on a question the new wording now escalates (e.g., `#652` itself) still counts toward the 2-of-5 recalibration trigger after upgrading. Separately, the doc comment on `DEFAULT_IMPACT_THRESHOLD` still cites only the 2026-12-21 Phase 55.2 measurement, unlike [docs/guides/configuration.md:91-92](file:///var/tmp/agents-1000/claude-1000/s/521443772344/scratchpad/rev652/agy/docs/guides/configuration.md#L91-L92).


## Codex, round 2

- **CHANGELOG.md:44–45** — “a question about deleting or overwriting work normally goes to you” remains unsubstantiated. `auto_answer.rs:985–993` escalates solely by score. The snapshot provides no deletion-specific measurements establishing that escalation is the usual outcome.

