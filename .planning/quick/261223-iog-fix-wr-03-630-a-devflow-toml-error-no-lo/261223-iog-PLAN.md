---
phase: quick-261223-iog
plan: 01
type: execute
wave: 1
depends_on: []
files_modified:
  - crates/devflow-cli/tests/recalibration_e2e.rs
  - crates/devflow-cli/tests/recalibration_properties.rs
  - crates/devflow-core/src/recalibration.rs
  - crates/devflow-core/src/corpus.rs
  - OPERATIONS.md
autonomous: true
requirements: ["#630"]
estimate:
  tokens: 25000
  raw_tokens: 50000
  tasks: 2
  confidence: high
must_haves:
  truths:
    - "WR-03 (D-07): after two misses, a question asked under a devflow.toml error and the repair of the file, the next question records recalibrating, not decided; true for an invalid model, exclude_label_phases, threshold and pre_check_threshold"
    - "A question that Jev scored while a threshold was missing still starts the count again, and so does a threshold that was really changed"
    - "IN-06: OPERATIONS.md says that an invalid impact_threshold does not stop a due run, and that a model with no default thresholds starts no run until devflow.toml sets all three"
    - "IN-07: the comment on read_events_strict names only the reader that exists"
  artifacts:
    - path: crates/devflow-core/src/recalibration.rs
      provides: "the rule in window_start, and its statement in the trigger_window doc comment"
      contains: "says_nothing"
    - path: crates/devflow-cli/tests/recalibration_e2e.rs
      provides: "the regression test through a real ask server, one case per error and a control"
      contains: "a_config_error_does_not_make_the_trigger_forget_misses"
    - path: crates/devflow-cli/tests/recalibration_properties.rs
      provides: "the same rule as a property"
      contains: "an_unscored_question_without_a_threshold_is_no_change"
    - path: OPERATIONS.md
      provides: "when a run starts"
      contains: "An invalid `impact_threshold` does not stop a due"
  key_links:
    - from: crates/devflow-core/src/config.rs
      to: crates/devflow-core/src/recalibration.rs
      via: "a config error clears one or both thresholds; the ask logs them as null; window_start reads them back"
    - from: crates/devflow-cli/tests/recalibration_e2e.rs
      to: crates/devflow-core/src/recalibration.rs
      via: "devflow __ask, state_for_ask, trigger_window, window_start"
---

<objective>
Fix WR-03 (#630): an error in `devflow.toml` no longer makes the recalibration trigger forget Jev's misses.
Correct two sentences in OPERATIONS.md (IN-06) and one comment in `corpus.rs` (IN-07).

Purpose: today Jev decides again after failing its test, if one question was asked while the file had an error.
Output: three commits (failing tests, fix, docs), and the red and green evidence in the quick-task SUMMARY.
</objective>

<execution_context>
@~/.claude/gsd-core/workflows/execute-plan.md
@~/.claude/gsd-core/templates/summary.md
</execution_context>

<context>
@CLAUDE.md
@.planning/phases/55.2-auto-answer-reach-and-calibration-on-evidence/55.2-REVIEW.md (WR-03, IN-06, IN-07 only)
</context>

<decisions>
Locked by the operator. The numbers are used in the tasks.

1. In `window_start`, an ask with **at least one** of `threshold` / `pre_check_threshold` missing (null) **and** no
   `pre_check` score is not a threshold change. The review's sketch said "neither threshold"; the operator widened it
   (devflow_ask `18f3f571b652f729`), because an invalid `threshold` or `pre_check_threshold` clears only that key. A
   scored ask with a missing threshold still counts as a change.
2. A regression test that fails before the fix: two misses, an ask under a `devflow.toml` error, the original
   settings; the next ask records `recalibrating`, not `decided`.
3. `crates/devflow-cli/tests/recalibration_properties.rs` holds the same rule.
4. OPERATIONS.md: an invalid `impact_threshold` does not stop a due run; a model with no default thresholds starts no
   run until `devflow.toml` sets all three.
5. The `read_events_strict` comment ends after `calibration::read_log`.

Nothing else. No change to `crates/devflow-core/src/config.rs`, no change to what #629 describes, no reinstall, no
version bump, no edit to the phase's verification or review files.
</decisions>

<checked_while_planning>
The code in `<tested_code>` was run in a scratch copy of `b019163`:

- Without the fix both new tests fail with the texts in Task 1. With it they pass, as do the rest of both test files,
  the 287 `recalibration`, `corpus`, `calibration`, `doc_check`, `auto_answer` and `config` unit tests, and clippy.
- Three wrong rules were tried and each was caught. "Both missing" instead of "either": both new tests fail. Any
  unscored ask ignored: the existing `a_changed_threshold_never_trips` fails. The score ignored: the new property
  fails.
- IN-06, live: with two misses and `impact_threshold = 7`, the next ask recorded `recalibrating` and started a run.

`scripts/check.sh all` was not run on it, so Task 2 is the first full check.
</checked_while_planning>

<tested_code>
Use these as they are.

**A. `crates/devflow-cli/tests/recalibration_e2e.rs`**, directly before the doc comment of
`questions_jev_is_never_sent_leave_recalibration_alone`:

```rust
/// D-07, #630: an error in `devflow.toml` is no threshold change. After two misses, a
/// question asked under it and the file as it was before, the next question starts the
/// run that was due. Control: the same with no error, where only a question Jev is never
/// sent can come between without starting the run itself.
#[test]
fn a_config_error_does_not_make_the_trigger_forget_misses() {
    // Tests count as results, and in effect no question is drawn as one.
    const SETTINGS: &str = "timeout_secs = 5\naudit_rate = 1e-9";
    let cases = [
        ("", "blocking-human", "blocking_human"),
        ("model = 3", "decision", "no_threshold"),
        (
            "exclude_label_phases = \"53.1\"",
            "decision",
            "no_threshold",
        ),
        ("threshold = 1.5", "decision", "no_threshold"),
        ("pre_check_threshold = 1.5", "decision", "no_threshold"),
    ];
    let after_the_repair = cases.map(|(error, kind, reason)| {
        let fixture = fixture_with(&format!("{SETTINGS}\n{error}"));
        let root = fixture.root();
        seed_two_misses(root, DEFAULT_MODEL, 0.92);
        let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99), routine_impact()]);
        let mut client = client_for(&fixture, &fake);

        let during = "One under these settings?";
        ask(&mut client, CALL_ID, kind, during, &["a", "b"]);
        let (gate_id, auto_answer) = asked_and_gated(&fixture, during);
        assert_never_scored(&auto_answer, reason);
        let thresholds = ["threshold", "pre_check_threshold"].map(|key| &auto_answer[key]);
        let unset = thresholds.iter().any(|value| value.is_null());
        assert_eq!(unset, !error.is_empty(), "{error}: {auto_answer}");
        answer(&fixture, &gate_id, "a");
        answered(&client, CALL_ID);
        assert_eq!(run_records(root), Vec::<Value>::new(), "{error}");

        configure(&fixture, SETTINGS);
        let after = "One after the repair?";
        ask_routine(&mut client, CALL_ID + 1, after);
        let auto_answer = asked(&fixture, after)["auto_answer"].clone();
        let why = auto_answer.get("reason").unwrap_or(&auto_answer["outcome"]);
        (error, why.as_str().expect("a word").to_string())
    });
    let recalibrating = cases.map(|(error, ..)| (error, "recalibrating".to_string()));
    assert_eq!(after_the_repair, recalibrating);
}
```

`audit_rate` must stay `1e-9`. With 0 no test counts as a result and the test checks nothing; with 1.0 the unfixed
outcome is `audit`. Under an error use `asked_and_gated`, not `gated`: the gate file then holds `not_reached`, not the
event's object.

**B. `crates/devflow-cli/tests/recalibration_properties.rs`**: the first lines of the file, up to the imports, become

```rust
//! Property tests of the recalibration trigger (Phase 55.2 D-07): a threshold read back
//! from the event log is the one that was configured, a changed one is not, and a question
//! asked under a `devflow.toml` error changes none (#630).
```

add `use proptest::option;` before `use proptest::prelude::*;`, and between the function `trips` and `proptest! {` add

```rust
/// Whether two misses under `configured` still trip the trigger with one more question
/// after the first `misses_before` of them. It recorded the thresholds `logged` and, when
/// Jev scored it, `pre_check`.
fn trips_despite(
    configured: (f64, f64),
    misses_before: usize,
    logged: (Option<f64>, Option<f64>),
    pre_check: Option<f64>,
) -> bool {
    let config = AutoAnswerConfig::with_thresholds(Some(configured.0), Some(configured.1));
    let mut auto_answer = json!({
        "outcome": "escalated", "model": config.model, "threshold": logged.0,
        "pre_check_threshold": logged.1, "impact_threshold": 0.5,
    });
    if let Some(score) = pre_check {
        auto_answer["pre_check"] = json!(score);
    }
    let question = json!({
        "phase": 54, "event": "question_asked", "question_id": "between",
        "auto_answer": auto_answer,
    });
    let mut log = two_misses(configured.0, configured.1);
    // Each miss is two events.
    log.insert(2 * misses_before, question);
    trigger_window(&log, &config, None).tripped()
}
```

and as the last item inside `proptest! { … }`, after a blank line:

```rust
    /// A question that lacks either threshold and that Jev did not score is no change;
    /// with a score it is one.
    #[test]
    fn an_unscored_question_without_a_threshold_is_no_change(
        configured in (0.0..=1.0f64, 0.0..=1.0f64),
        misses_before in 1..=2usize,
        logged in (option::of(0.0..=1.0f64), option::of(0.0..=1.0f64))
            .prop_filter("a missing threshold", |(a, b)| a.is_none() || b.is_none()),
        score in 0.0..=1.0f64,
    ) {
        let trips = |logged, score| trips_despite(configured, misses_before, logged, score);
        prop_assert!(trips(logged, None), "{logged:?} unscored");
        prop_assert!(!trips(logged, Some(score)), "{logged:?} scored {score}");
    }
```

**C. `crates/devflow-core/src/recalibration.rs`, `window_start`**: replace the `threshold` closure and the whole
`last_changed` statement with

```rust
    let number = |scored: &Value, key| scored.get(key).and_then(Value::as_f64);
    let last_changed = asks().rfind(|(_, scored)| {
        let option = number(scored, "threshold");
        let pre_check = number(scored, "pre_check_threshold");
        let unscored = number(scored, "pre_check").is_none();
        let says_nothing = unscored && (option.is_none() || pre_check.is_none());
        text(scored, "model") == Some(config.model.as_str())
            && !says_nothing
            && !(same_threshold(option, config.threshold)
                && same_threshold(pre_check, config.pre_check_threshold))
    });
```

and in the doc comment of `trigger_window` replace the third bullet with

```rust
/// - after the last question that recorded another option or pre-check
///   threshold for the model than `config` has now. One that lacks either
///   threshold and that Jev did not score is no such question: an error in
///   `devflow.toml` clears a threshold without anyone having changed it.
```

**D. `OPERATIONS.md`, "Two misses in five"**: the end of the paragraph, from "Questions asked", becomes

```markdown
ends and when `threshold` or `pre_check_threshold` changes. Questions asked
before the first build with this rule never count. A model with no default
thresholds starts no run until `devflow.toml` sets all three
([Thresholds](#thresholds)). An invalid `impact_threshold` does not stop a due
run.
```
</tested_code>

<tasks>

<task type="tracer" tdd="true">
  <name>Task 1: A question asked under a devflow.toml error no longer drops a due run (WR-03)</name>
  <files>crates/devflow-cli/tests/recalibration_e2e.rs, crates/devflow-cli/tests/recalibration_properties.rs, crates/devflow-core/src/recalibration.rs</files>
  <read_first>
    crates/devflow-core/src/recalibration.rs:76-140;
    crates/devflow-cli/tests/recalibration_e2e.rs:33-137, 193-206 and 311-317;
    crates/devflow-cli/tests/recalibration_properties.rs (63 lines)
  </read_first>
  <behavior>
    - `a_config_error_does_not_make_the_trigger_forget_misses` (decision 2): two misses, one question asked and answered
      under each of `model = 3`, `exclude_label_phases = "53.1"`, `threshold = 1.5` and `pre_check_threshold = 1.5`, then
      the settings from before; the next question records `recalibrating`. The control without an error does too.
    - `an_unscored_question_without_a_threshold_is_no_change` (decision 3): with either threshold missing, an unscored
      question leaves two misses tripping the trigger; the same question with a score does not.
    - The existing `a_threshold_change_starts_the_window_again` stays as it is and passes.
  </behavior>
  <action>
    RED. Add blocks A and B of the tested code, and nothing in production code. Run the first two verify commands. Each
    must fail with the text given under it. A compile error, "no tests to run" or any other message is not the red
    result: stop and find out why. Then run `scripts/check.sh fmt` and `scripts/check.sh clippy`, and commit the two test
    files alone as `test(quick-261223-iog): show a config error dropping a due run`. This commit fails its new tests on
    purpose; say so in its body.

    GREEN. Apply block C (decision 1): the rule in `window_start` and its statement in the `trigger_window` doc comment.
    Run all three verify commands and commit `recalibration.rs` alone as
    `fix(quick-261223-iog): keep misses through a devflow.toml error`.

    Both commits get `Refs #630` in the body and a `Co-Authored-By` trailer naming the executing model. Record each
    command with its failing line and its passing line in the SUMMARY. Leave the planning files to the orchestrator, and
    do not push.
  </action>
  <verify>
    <automated>cargo nextest run -p devflow --test recalibration_e2e --no-tests=fail -E 'test(=a_config_error_does_not_make_the_trigger_forget_misses)'</automated>
    <fails_when>non-zero exit; before the fix the left side is "recalibrating" for the control "" and "decided" for all four errors</fails_when>
    <automated>cargo nextest run -p devflow --test recalibration_properties --no-tests=fail -E 'test(=an_unscored_question_without_a_threshold_is_no_change)'</automated>
    <fails_when>non-zero exit; before the fix the text is "Test failed: (None, None) unscored"</fails_when>
    <automated>cargo nextest run -p devflow-core --lib --no-tests=fail -E 'test(=recalibration::tests::a_threshold_change_starts_the_window_again)'</automated>
    <fails_when>non-zero exit; it passes before and after, and fails if a scored question without a threshold is ignored too</fails_when>
  </verify>
  <done>
    The three commands pass; the log has the test commit before the fix commit; the red texts are in the SUMMARY; the
    only production file changed is `recalibration.rs`.
  </done>
</task>

<task type="auto">
  <name>Task 2: Correct the guide and the comment, then run the full gate (IN-06, IN-07)</name>
  <files>OPERATIONS.md, crates/devflow-core/src/corpus.rs</files>
  <read_first>OPERATIONS.md:366-380; crates/devflow-core/src/corpus.rs:138-146</read_first>
  <action>
    Decision 4: apply block D. It replaces the paragraph's last sentence, on models without thresholds, and adds the one
    on an invalid `impact_threshold`. Keep the line breaks as given; the first two checks match single lines.

    Decision 5: in the doc comment of `read_events_strict`, end the last sentence with a full stop right after
    `calibration::read_log`, dropping the second reader it names. Change no code in that file.

    Then run the checks. Run `scripts/check.sh all` in the background with a bounded time and its output in a log file,
    since it can outlast the 10-minute foreground limit, and read its exit status. When it is green, commit both files as
    `docs(quick-261223-iog): correct when a recalibration run starts`, with `Refs #630` in the body and the
    `Co-Authored-By` trailer.
  </action>
  <verify>
    <automated>grep -Fc 'before the first build with this rule never count. A model with no default' OPERATIONS.md # [HEAD=0 EXPECT>=1 @b019163]</automated>
    <automated>grep -Fc 'An invalid `impact_threshold` does not stop a due' OPERATIONS.md # [HEAD=0 EXPECT>=1 @b019163]</automated>
    <automated>grep -Fc 'state, through `calibration::read_log`.' crates/devflow-core/src/corpus.rs # [HEAD=0 EXPECT>=1 @b019163]</automated>
    <automated>scripts/check.sh all</automated>
    <fails_when>non-zero exit, or the last line is not "==> check.sh: all OK"</fails_when>
  </verify>
  <done>
    The paragraph no longer says that any model lacking a threshold starts no run; the comment names one reader; the full
    gate is green on the committed code; three commits are on `feature/phase-55.2`.
  </done>
</task>

</tasks>

<threat_model>
ASVS level 1; findings of severity high or above block.

## Trust Boundaries

| Boundary | Description |
|----------|-------------|
| `devflow.toml` to DevFlow | the operator's settings, which can be mistyped, decide whether Jev may answer |
| `.devflow/events.jsonl` to DevFlow | the trigger reads recorded thresholds and scores back from it |

## STRIDE Threat Register

| Threat ID | Category | Component | Severity | Disposition | Mitigation Plan |
|-----------|----------|-----------|----------|-------------|-----------------|
| T-iog-01 | Elevation of privilege | `window_start` | medium | mitigate | A config error let Jev decide after two misses. The rule in block C keeps the misses; the end-to-end test covers all four errors (Task 1). |
| T-iog-02 | Tampering | `window_start` | medium | mitigate | A rule that ignores too much would count results from before a real threshold change. The property's scored half and `a_changed_threshold_never_trips` fail then (Task 1). |
| T-iog-SC | Tampering | cargo installs | high | mitigate | No package is installed or added; `proptest` is already a dev-dependency of `devflow`. `Cargo.lock` must not change. If it does, stop. |
</threat_model>

<planner_checkpoints>
- API coverage, assumption delta and schema push do not apply: no external API is integrated, no core assumption changes
  and no ORM schema file is in scope.
- TDD mode: the quick task allows one plan, so Task 1 is `tdd="true"` with a test commit before the fix commit. Task 2
  changes text only.
- `[auto]` No unit test in `recalibration.rs`: the property calls `trigger_window` directly and covers the rule there.
- `[auto]` No `doc_check` test for the OPERATIONS.md wording: the decisions ask for the text only, and the live check
  above confirms it.
- `[auto]` No semver check: no `pub` item changes.
</planner_checkpoints>

<verification>
- `git diff --stat b019163 -- crates OPERATIONS.md Cargo.lock` lists only the five files in `files_modified`.
- `scripts/check.sh all` ends "==> check.sh: all OK".
</verification>

<success_criteria>
- After two misses and a question asked under any of the four errors, the next question records `recalibrating`.
- Both new tests were seen to fail first, for the stated reason, in a commit before the fix.
- A real threshold change, and a scored question without a threshold, still start the count again.
</success_criteria>

<output>
Create `.planning/quick/261223-iog-fix-wr-03-630-a-devflow-toml-error-no-lo/261223-iog-SUMMARY.md` when done, with
`status: complete` in its frontmatter.
</output>
