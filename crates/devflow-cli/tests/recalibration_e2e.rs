//! End-to-end tests of a recalibration run in `devflow __ask` (Phase 55.2 D-08
//! to D-10): two misses make Jev score only, until the operator has answered
//! twenty questions.
//!
//! No test reaches TypeSafe: the hermetic command drops `TYPESAFE_*`, and
//! each server here gets `TYPESAFE_BASE_URL` pointing at a [`FakeJev`].

mod common;

use common::ask_client::{AskClient, AskFixture};
use common::jev_ask::{
    REPLY_WAIT, answered, approval_line, ask, client_for, escalate_all_line, routine_impact,
    scoring_a, seed_labels, write_history,
};
use devflow_core::gates::{GateId, Gates};
use devflow_core::question::QuestionChoice;
use devflow_core::recalibration::{bound_run_id, recalibration_path};
use devflow_core::stage::Stage;
use devflow_core::test_support::FakeJev;
use devflow_core::{calibration, config};
use serde_json::Value;

/// The id of the first `devflow_ask` call in these tests.
const CALL_ID: u64 = 3;

/// Write `keys` as the `[auto_answer]` table of the fixture's `devflow.toml`,
/// which every ask reads again.
fn configure(fixture: &AskFixture, keys: &str) {
    std::fs::write(
        fixture.root().join("devflow.toml"),
        format!("[auto_answer]\nenabled = true\n{keys}\n"),
    )
    .expect("write the fixture's devflow.toml");
}

/// An ask fixture at Code configured with `keys`.
fn fixture_with(keys: &str) -> AskFixture {
    let fixture = AskFixture::new(Stage::Code);
    configure(&fixture, keys);
    fixture
}

/// Ask the routine question `question`, offering `a` and `b`.
fn ask_routine(client: &mut AskClient, id: u64, question: &str) {
    ask(client, id, "decision", question, &["a", "b"]);
}

/// The `question_asked` event of `question`, once it is on the log.
fn asked(fixture: &AskFixture, question: &str) -> Value {
    let find = || {
        let events = fixture.events_named("question_asked");
        events
            .into_iter()
            .find(|event| event["question"] == question)
    };
    common::wait_for(
        || find().is_some(),
        REPLY_WAIT,
        &format!("the question_asked event of {question:?}"),
    );
    find().expect("the event was there")
}

/// The gate of `question`: its id, and its `auto_answer` object, which the
/// event and the gate file must both carry.
fn gated(fixture: &AskFixture, question: &str) -> (String, Value) {
    let event = asked(fixture, question);
    let gate_id = event["gate_id"]
        .as_str()
        .unwrap_or_else(|| panic!("no gate opened for {question:?}: {event}"));
    let text = std::fs::read_to_string(fixture.gate_path()).expect("read the gate file");
    let gate: Value = serde_json::from_str(&text).expect("the gate file is JSON");
    assert_eq!(gate["gate_id"], gate_id, "{gate}");
    assert_eq!(gate["auto_answer"], event["auto_answer"], "{gate}");
    (gate_id.to_string(), event["auto_answer"].clone())
}

/// Answer the gate `gate_id` with `option` as the operator, without the 8 s
/// `devflow gate answer` then follows the run for.
fn answer(fixture: &AskFixture, gate_id: &str, option: &str) {
    let choice = QuestionChoice::Option {
        option_id: option.to_string(),
    };
    let gate = GateId::parse(gate_id).expect("a gate id");
    let (phase, stage) = (fixture.phase(), fixture.stage());
    Gates::answer_question(fixture.root(), phase, stage, &gate, &choice, "op")
        .expect("answer the gate");
}

/// Assert that `auto_answer` is a question Jev only scored, at 0.99 / 0.99, for
/// a recalibration run: no impact, no draw. Returns the run's id.
fn assert_scored_for_a_run(auto_answer: &Value) -> String {
    assert_eq!(auto_answer["outcome"], "escalated", "{auto_answer}");
    assert_eq!(auto_answer["reason"], "recalibrating", "{auto_answer}");
    assert_only_scored(auto_answer);
    bound_run_id(auto_answer)
        .unwrap_or_else(|| panic!("the question names no run: {auto_answer}"))
        .to_string()
}

/// Assert that `auto_answer` carries scores and neither an impact nor a draw.
fn assert_only_scored(auto_answer: &Value) {
    assert_eq!(auto_answer["pre_check"], 0.99, "{auto_answer}");
    assert_eq!(auto_answer["top_option"], "a", "{auto_answer}");
    assert_eq!(auto_answer["top_probability"], 0.99, "{auto_answer}");
    for key in ["impact", "impact_failure", "audit_draw"] {
        assert!(auto_answer.get(key).is_none(), "{key}: {auto_answer}");
    }
}

/// D-08: the first two questions the new release asks are tests, and the
/// operator picks the other option at both. The third is scored, not sampled or
/// decided, for a run it started. The answers leave the calibration history of
/// an earlier release alone (D-01), though it is due a proposal.
#[test]
fn two_misses_start_a_recalibration_run() {
    let fixture = fixture_with("timeout_secs = 5\naudit_rate = 1.0");
    let root = fixture.root();
    // 20 labels had the last proposal; the next one is due at the 40th.
    seed_labels(root, 39);
    write_history(root, &[escalate_all_line(), approval_line()]);
    let history = || std::fs::read(calibration::calibration_path(root)).expect("read the history");
    let before = history();
    let fake = FakeJev::serve(vec![
        scoring_a(0.99, 0.99),
        routine_impact(),
        scoring_a(0.99, 0.99),
        routine_impact(),
        scoring_a(0.99, 0.99),
        // Not asked for: with it, a test drawn by mistake fails on its outcome.
        routine_impact(),
    ]);
    let mut client = client_for(&fixture, &fake);

    for (id, question) in [(CALL_ID, "The first test?"), (CALL_ID + 1, "The second?")] {
        ask_routine(&mut client, id, question);
        let (gate_id, auto_answer) = gated(&fixture, question);
        assert_eq!(auto_answer["outcome"], "audit", "{auto_answer}");
        assert!(auto_answer["audit_draw"].is_number(), "{auto_answer}");
        assert!(!recalibration_path(root).exists(), "a run started early");
        answer(&fixture, &gate_id, "b");
        let reply = answered(&client, id);
        assert_eq!(reply["answer"]["option_id"], "b", "{reply}");
    }
    assert_eq!(fake.request_count(), 4);

    let third = "The one after two misses?";
    ask_routine(&mut client, CALL_ID + 2, third);
    let (gate_id, auto_answer) = gated(&fixture, third);
    let run_id = assert_scored_for_a_run(&auto_answer);
    assert_eq!(fake.request_count(), 5, "one request, for the scores");
    let runs = std::fs::read_to_string(recalibration_path(root)).expect("read the run records");
    assert_eq!(runs.lines().count(), 1, "{runs}");
    let run: Value = serde_json::from_str(&runs).expect("the run record is JSON");
    assert_eq!(run["record"], "run_started", "{run}");
    assert_eq!(run["run_id"], run_id.as_str(), "{run}");

    // The question ends like any other.
    answer(&fixture, &gate_id, "a");
    assert_eq!(answered(&client, CALL_ID + 2)["answer"]["option_id"], "a");
    assert!(client.finish().success());
    assert_eq!(history(), before, "an answer wrote to the history");

    // Control: the history was due. The writer the answers no longer call
    // appends to it.
    let config = config::auto_answer_config(root);
    let proposal = calibration::record_if_due(root, &config).expect("the history reads");
    assert!(proposal.is_some(), "no proposal was due");
    assert_ne!(history(), before);
}
