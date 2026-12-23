//! End-to-end tests of a recalibration run in `devflow __ask` (Phase 55.2 D-08
//! to D-10): two misses make Jev score only, until the operator has answered
//! twenty questions.
//!
//! No test reaches TypeSafe: the hermetic command drops `TYPESAFE_*`, and
//! each server here gets `TYPESAFE_BASE_URL` pointing at a [`FakeJev`].

mod common;

use common::ask_client::{AskClient, AskFixture};
use common::jev_ask::{
    REPLY_WAIT, SEEDED_PHASE, answered, append_events, approval_line, ask, ask_recommending,
    client_at, client_for, devflow_as_operator, escalate_all_line, routine_impact, scoring_a,
    seed_labels, write_history,
};
use devflow_core::auto_answer::DEFAULT_MODEL;
use devflow_core::gates::{GateId, Gates};
use devflow_core::question::QuestionChoice;
use devflow_core::recalibration::{
    self, RUN_ANSWERS, RecalibrationState, bound_run_id, recalibration_path,
};
use devflow_core::stage::Stage;
use devflow_core::test_support::{FakeJev, FakeReply, jev_answer, jev_impact_answer};
use devflow_core::{calibration, config};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};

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

/// The open gate's file.
fn gate_file(fixture: &AskFixture) -> Value {
    let text = std::fs::read_to_string(fixture.gate_path()).expect("read the gate file");
    serde_json::from_str(&text).expect("the gate file is JSON")
}

/// The gate of `question`: its id, and its `auto_answer` object, which the
/// event and the gate file must both carry.
fn gated(fixture: &AskFixture, question: &str) -> (String, Value) {
    let (gate_id, auto_answer) = asked_and_gated(fixture, question);
    let gate = gate_file(fixture);
    assert_eq!(gate["auto_answer"], auto_answer, "{gate}");
    (gate_id, auto_answer)
}

/// The gate of `question`: its id, and the `auto_answer` object of its event.
fn asked_and_gated(fixture: &AskFixture, question: &str) -> (String, Value) {
    let event = asked(fixture, question);
    let gate_id = event["gate_id"]
        .as_str()
        .unwrap_or_else(|| panic!("no gate opened for {question:?}: {event}"));
    let gate = gate_file(fixture);
    assert_eq!(gate["gate_id"], gate_id, "{gate}");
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

/// Assert that `auto_answer` was never scored, for `reason`, and names no run.
fn assert_never_scored(auto_answer: &Value, reason: &str) {
    assert_eq!(auto_answer["reason"], reason, "{auto_answer}");
    assert!(auto_answer.get("pre_check").is_none(), "{auto_answer}");
    assert_eq!(bound_run_id(auto_answer), None, "{auto_answer}");
}

/// The run records, one per line; none when there is no file.
fn run_records(root: &Path) -> Vec<Value> {
    std::fs::read_to_string(recalibration_path(root))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("every run record is JSON"))
        .collect()
}

/// The answers the active run has.
fn answers_of_the_run(root: &Path) -> usize {
    match recalibration::state(root, &config::auto_answer_config(root)) {
        RecalibrationState::Active(run) => run.answered,
        other => panic!("no run is active: {other:?}"),
    }
}

/// Append `count` questions of another phase, each with `auto_answer` and
/// answered `option` by the operator, named after `name`.
fn seed_answers(root: &Path, name: &str, count: usize, auto_answer: &Value, option: &str) {
    seed_answers_at(root, 1_000, name, count, auto_answer, option);
}

/// [`seed_answers`] whose questions are all asked and answered at `ts`.
fn seed_answers_at(
    root: &Path,
    ts: u64,
    name: &str,
    count: usize,
    auto_answer: &Value,
    option: &str,
) {
    let events: Vec<Value> = (0..count)
        .flat_map(|n| {
            let question_id = format!("{name}{n}");
            [
                json!({
                    "v": 1, "ts": ts, "phase": SEEDED_PHASE, "event": "question_asked",
                    "stage": "plan", "question_id": question_id, "kind": "decision",
                    "question": format!("Seeded {name} {n}?"),
                    "options": [{"id": "a", "label": "a"}, {"id": "b", "label": "b"}],
                    "run_started_at": "1", "auto_answer": auto_answer,
                }),
                json!({
                    "v": 1, "ts": ts, "phase": SEEDED_PHASE,
                    "event": "question_answered", "stage": "plan", "question_id": question_id,
                    "answer": {"option_id": option}, "policy": "operator_via_gate",
                    "answered_by": "op",
                }),
            ]
        })
        .collect();
    append_events(root, &events);
}

/// Two tests of `model` under `threshold` and the default pre-check that the
/// operator answered against Jev, so a run is due.
fn seed_two_misses(root: &Path, model: &str, threshold: f64) {
    let test = json!({
        "outcome": "audit", "pre_check": 0.99, "top_option": "a", "top_probability": 0.99,
        "threshold": threshold, "pre_check_threshold": 0.37, "impact_threshold": 0.5,
        "model": model, "audit_draw": 0.0, "audit_rate": 1.0, "impact": 0.1,
    });
    seed_answers(root, "miss", 2, &test, "b");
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
    let runs = run_records(root);
    assert_eq!(runs.len(), 1, "{runs:#?}");
    assert_eq!(runs[0]["record"], "run_started", "{runs:#?}");
    assert_eq!(runs[0]["run_id"], run_id.as_str(), "{runs:#?}");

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

/// D-10: with 19 answers Jev still only scores. The 20th ends the run, and the
/// very next question is decided, on the threshold `devflow.toml` has by then.
#[test]
fn the_next_ask_decides_after_answer_twenty() {
    let fixture = fixture_with("timeout_secs = 5\naudit_rate = 1.0\nthreshold = 0.995");
    let root = fixture.root();
    seed_two_misses(root, DEFAULT_MODEL, 0.995);
    let fake = FakeJev::serve(vec![
        scoring_a(0.99, 0.99),
        scoring_a(0.99, 0.99),
        scoring_a(0.99, 0.99),
        routine_impact(),
    ]);
    let mut client = client_for(&fixture, &fake);

    ask_routine(&mut client, CALL_ID, "The run's first question?");
    let (gate_id, scored) = gated(&fixture, "The run's first question?");
    let run_id = assert_scored_for_a_run(&scored);
    answer(&fixture, &gate_id, "a");
    answered(&client, CALL_ID);
    seed_answers(root, "run", RUN_ANSWERS - 2, &scored, "a");
    assert_eq!(answers_of_the_run(root), RUN_ANSWERS - 1);

    // Jev's 0.99 is under the old threshold and over this one. No question is
    // drawn as a test any more, so only the count of answers differs between
    // the next two.
    configure(
        &fixture,
        "timeout_secs = 5\naudit_rate = 0\nthreshold = 0.95",
    );
    ask_routine(&mut client, CALL_ID + 1, "The one that completes it?");
    let (gate_id, scored) = gated(&fixture, "The one that completes it?");
    assert_eq!(assert_scored_for_a_run(&scored), run_id);
    assert_eq!(scored["threshold"], 0.95, "{scored}");
    assert_eq!(fake.request_count(), 2, "one request each, for the scores");
    answer(&fixture, &gate_id, "b");
    answered(&client, CALL_ID + 1);

    ask_routine(&mut client, CALL_ID + 2, "The one after the run?");
    let event = asked(&fixture, "The one after the run?");
    assert_eq!(event["auto_answer"]["outcome"], "decided", "{event}");
    assert_eq!(event["auto_answer"]["threshold"], 0.95, "{event}");
    assert_eq!(bound_run_id(&event["auto_answer"]), None, "{event}");
    let reply = answered(&client, CALL_ID + 2);
    assert_eq!(reply["answered_by"], "auto:jev", "{reply}");
    assert_eq!(fake.request_count(), 4);
    assert_eq!(run_records(root).len(), 1, "the run's end is not a record");
}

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

/// Questions Jev is never sent keep their way: with a run due they do not
/// start it, and in a run they do not count (D-08).
#[test]
fn questions_jev_is_never_sent_leave_recalibration_alone() {
    let fixture = fixture_with(
        "timeout_secs = 5\naudit_rate = 1.0\n[[standing_answer]]\nname = \"always-a\"\n\
         question_prefix = \"By rule\"\noption = \"a\"",
    );
    let root = fixture.root();
    seed_two_misses(root, DEFAULT_MODEL, 0.92);
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99)]);
    let mut client = client_for(&fixture, &fake);
    let mut id = CALL_ID;
    let mut ask_the_unscored = |client: &mut AskClient, when: &str| {
        let mut next = || {
            id += 1;
            id
        };
        let call = next();
        ask_routine(client, call, &format!("By rule, {when}?"));
        let reply = answered(client, call);
        assert_eq!(reply["answered_by"], "rule:always-a", "{reply}");

        for (kind, options, reason) in [
            ("blocking-human", &["a", "b"][..], "blocking_human"),
            ("decision", &["a"][..], "single_option"),
        ] {
            let (call, question) = (next(), format!("{reason}, {when}?"));
            ask(client, call, kind, &question, options);
            let (gate_id, auto_answer) = gated(&fixture, &question);
            assert_never_scored(&auto_answer, reason);
            answer(&fixture, &gate_id, "a");
            answered(client, call);
        }

        fixture.edit_state(|state| state.auto_answer_off = true);
        let (call, question) = (next(), format!("Off for the run, {when}?"));
        ask_routine(client, call, &question);
        let (gate_id, auto_answer) = asked_and_gated(&fixture, &question);
        assert_eq!(auto_answer, Value::Null);
        answer(&fixture, &gate_id, "a");
        answered(client, call);
        fixture.edit_state(|state| state.auto_answer_off = false);
    };

    ask_the_unscored(&mut client, "with a run due");
    assert!(!recalibration_path(root).exists(), "one of them started it");
    assert_eq!(fake.request_count(), 0);

    // Control: a question Jev is sent starts the run that was due.
    ask_routine(&mut client, CALL_ID, "One Jev scores?");
    let (gate_id, auto_answer) = gated(&fixture, "One Jev scores?");
    assert_scored_for_a_run(&auto_answer);
    answer(&fixture, &gate_id, "a");
    answered(&client, CALL_ID);
    assert_eq!(answers_of_the_run(root), 1);

    ask_the_unscored(&mut client, "in a run");
    assert_eq!(answers_of_the_run(root), 1);
    assert_eq!(fake.request_count(), 1);
}

/// D-09: with run records it cannot read, DevFlow lets Jev score and no more,
/// and leaves the file as it is.
#[test]
fn a_damaged_run_file_lets_jev_only_score() {
    let fixture = fixture_with("timeout_secs = 5\naudit_rate = 0");
    let path = recalibration_path(fixture.root());
    std::fs::create_dir_all(path.parent().expect("the file has a directory"))
        .expect("create .devflow");
    std::fs::write(&path, "not a record\n").expect("write the run file");
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99), routine_impact()]);
    let mut client = client_for(&fixture, &fake);

    ask_routine(&mut client, CALL_ID, "Is this decided?");
    let (_, auto_answer) = gated(&fixture, "Is this decided?");
    assert_eq!(auto_answer["outcome"], "escalated", "{auto_answer}");
    assert_eq!(
        auto_answer["reason"], "recalibration_unavailable",
        "{auto_answer}"
    );
    assert_only_scored(&auto_answer);
    assert_eq!(bound_run_id(&auto_answer), None, "{auto_answer}");
    assert_eq!(fake.request_count(), 1);
    let text = std::fs::read_to_string(&path).expect("read the run file");
    assert_eq!(text, "not a record\n");
}

/// A model the code defaults were not measured for.
const UNMEASURED_MODEL: &str = "jev-1.15.0";

/// D-09: a model without thresholds only scores anyway, but with run records DevFlow
/// cannot read, that is the reason its question records. Control: without the file the
/// reason is the model's.
#[test]
fn a_damaged_run_file_is_the_reason_for_an_unmeasured_model_too() {
    let fixture = fixture_with(&format!(
        "timeout_secs = 5\naudit_rate = 0\nmodel = \"{UNMEASURED_MODEL}\""
    ));
    let scoring = || {
        let options = [("a", 0.99), ("b", 0.01)];
        FakeReply::json(jev_answer(UNMEASURED_MODEL, 0.99, "a", &options))
    };
    let fake = FakeJev::serve(vec![scoring(), scoring()]);
    let mut client = client_for(&fixture, &fake);

    ask_routine(&mut client, CALL_ID, "Without a run file?");
    let (gate_id, auto_answer) = gated(&fixture, "Without a run file?");
    assert_eq!(auto_answer["reason"], "unmeasured_model", "{auto_answer}");
    answer(&fixture, &gate_id, "a");
    answered(&client, CALL_ID);

    std::fs::write(recalibration_path(fixture.root()), "not a record\n")
        .expect("write the run file");
    ask_routine(&mut client, CALL_ID + 1, "With a damaged one?");
    let (_, auto_answer) = gated(&fixture, "With a damaged one?");
    assert_eq!(
        auto_answer["reason"], "recalibration_unavailable",
        "{auto_answer}"
    );
    assert_only_scored(&auto_answer);
    assert_eq!(bound_run_id(&auto_answer), None, "{auto_answer}");
}

/// D-09: a run counts for the model it started under, also once that model has
/// lost its thresholds; and a question under another model ends it, though the
/// request to Jev fails.
#[test]
fn a_run_follows_the_model_it_started_under() {
    let keys = |rest: &str| format!("timeout_secs = 5\naudit_rate = 1.0\n{rest}");
    let model = format!("model = \"{UNMEASURED_MODEL}\"");
    let thresholds = "threshold = 0.92\npre_check_threshold = 0.37\nimpact_threshold = 0.5";
    let fixture = fixture_with(&keys(&format!("{model}\n{thresholds}")));
    let root = fixture.root();
    seed_two_misses(root, UNMEASURED_MODEL, 0.92);
    let scoring = || {
        let options = [("a", 0.99), ("b", 0.01)];
        FakeReply::json(jev_answer(UNMEASURED_MODEL, 0.99, "a", &options))
    };
    let fake = FakeJev::serve(vec![scoring(), scoring(), FakeReply::status(500, "")]);
    let mut client = client_for(&fixture, &fake);

    ask_routine(&mut client, CALL_ID, "With thresholds?");
    let (gate_id, auto_answer) = gated(&fixture, "With thresholds?");
    let run_id = assert_scored_for_a_run(&auto_answer);
    answer(&fixture, &gate_id, "a");
    answered(&client, CALL_ID);

    configure(&fixture, &keys(&model));
    ask_routine(&mut client, CALL_ID + 1, "Without thresholds?");
    let (gate_id, auto_answer) = gated(&fixture, "Without thresholds?");
    assert_eq!(assert_scored_for_a_run(&auto_answer), run_id);
    answer(&fixture, &gate_id, "a");
    answered(&client, CALL_ID + 1);
    assert_eq!(answers_of_the_run(root), 2);

    configure(&fixture, &keys(""));
    ask_routine(&mut client, CALL_ID + 2, "Under another model?");
    let (_, auto_answer) = gated(&fixture, "Under another model?");
    assert_eq!(auto_answer["outcome"], "fallback", "{auto_answer}");
    assert_eq!(auto_answer["reason"], "http_status", "{auto_answer}");
    let records = run_records(root);
    assert_eq!(records.len(), 2, "{records:#?}");
    assert_eq!(records[1]["record"], "model_changed", "{records:#?}");
    assert_eq!(records[1]["run_id"], run_id.as_str(), "{records:#?}");
}

/// A Jev endpoint in front of `fake` that holds back each reply containing
/// `marker` while the returned lock is held. `fake` has the request by then.
fn holding_replies(fake: &FakeJev, marker: &'static str) -> (String, Arc<Mutex<()>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind the holding endpoint");
    let url = format!("http://{}", listener.local_addr().expect("its address"));
    let fake = fake.url().replace("http://", "");
    let hold = Arc::new(Mutex::new(()));
    let held = Arc::clone(&hold);
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let mut client = client.expect("accept a request");
            let mut upstream = TcpStream::connect(&fake).expect("reach the fake Jev");
            let mut request = client.try_clone().expect("clone the client");
            let mut forward = upstream.try_clone().expect("clone the upstream");
            std::thread::spawn(move || std::io::copy(&mut request, &mut forward));
            let mut reply = String::new();
            let _ = upstream.read_to_string(&mut reply);
            if reply.contains(marker) {
                drop(held.lock());
            }
            let _ = client.write_all(reply.as_bytes());
        }
    });
    (url, hold)
}

/// Who records the run in [`ask_across_the_second_miss`].
#[derive(Clone, Copy, PartialEq)]
enum Starts {
    /// Another question, asked after the second miss.
    AnotherAsk,
    /// The held question itself: no other is asked after the second miss.
    TheHeldAsk,
}

/// Ask one question whose reply containing `marker`, its `requests`th, comes
/// only after the operator has made the second miss and, with
/// [`Starts::AnotherAsk`], another ask has started the run. Assert that the
/// question goes to the operator, scored for the run, with no further request,
/// and that its answer counts towards the run.
fn ask_across_the_second_miss(marker: &'static str, requests: usize, starts: Starts) {
    // The held request outlives the asks and the override made meanwhile.
    let fixture = fixture_with("timeout_secs = 60\naudit_rate = 0");
    let root = fixture.root();
    let other_fake = FakeJev::serve(vec![
        scoring_a(0.99, 0.99),
        routine_impact(),
        scoring_a(0.99, 0.99),
        routine_impact(),
        scoring_a(0.99, 0.99),
        routine_impact(),
    ]);
    let mut other = client_for(&fixture, &other_fake);
    let override_to_b = |question: &str| {
        let event = asked(&fixture, question);
        let question_id = event["question_id"].as_str().expect("a question id");
        let (phase, project) = (fixture.phase().to_string(), root.display().to_string());
        devflow_as_operator(
            &fixture,
            &[
                "ledger",
                "override",
                &phase,
                "--question-id",
                question_id,
                "--option",
                "b",
                "--project",
                &project,
            ],
        );
    };
    for (id, question) in [(CALL_ID, "Decided first?"), (CALL_ID + 1, "Decided next?")] {
        ask_routine(&mut other, id, question);
        assert_eq!(answered(&other, id)["answered_by"], "auto:jev");
    }
    override_to_b("Decided first?");

    // One miss: the held question reads that no run is active.
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99), routine_impact()]);
    let (url, hold) = holding_replies(&fake, marker);
    let held = hold.lock().expect("hold the reply");
    let mut client = client_at(&fixture, url);
    ask_routine(&mut client, CALL_ID, "Held at Jev?");
    common::wait_for(
        || fake.request_count() == requests,
        REPLY_WAIT,
        "the request whose reply is held",
    );
    assert!(!recalibration_path(root).exists(), "a run started early");

    override_to_b("Decided next?");
    let mut answers_before = 0;
    if starts == Starts::AnotherAsk {
        ask_routine(&mut other, CALL_ID + 2, "The one that starts the run?");
        let (gate_id, auto_answer) = gated(&fixture, "The one that starts the run?");
        assert_scored_for_a_run(&auto_answer);
        // The stage has one gate at a time, so this one makes room.
        answer(&fixture, &gate_id, "a");
        answered(&other, CALL_ID + 2);
        answers_before = 1;
    } else {
        assert!(
            !recalibration_path(root).exists(),
            "nothing has read it yet"
        );
    }

    drop(held);
    let event = asked(&fixture, "Held at Jev?");
    let mut scored = event["auto_answer"].clone();
    let fields = scored.as_object_mut().expect("an auto_answer object");
    let impact = fields.remove("impact");
    let expected = (requests == 2).then(|| json!(0.1));
    assert_eq!(impact, expected, "the impact score: {event}");
    let run_id = assert_scored_for_a_run(&scored);
    assert_eq!(fake.request_count(), requests, "{event}");
    let records = run_records(root);
    assert_eq!(records.len(), 1, "{records:#?}");
    assert_eq!(records[0]["run_id"], run_id.as_str(), "{records:#?}");
    let (gate_id, _) = gated(&fixture, "Held at Jev?");
    let impact = match requests {
        2 => "impact 10%, limit 50%; ",
        _ => "",
    };
    assert_eq!(
        shown_about_jev(&fixture),
        format!(
            "Jev scored this question, sent to you: recalibration running ({impact}Jev 99% for \
             its top option, needs 92%; pre-check 99%, needs 37%)"
        )
    );
    answer(&fixture, &gate_id, "a");
    answered(&client, CALL_ID);
    assert_eq!(answers_of_the_run(root), answers_before + 1);
}

/// D-08: a run that starts while Jev scores a question keeps the question from
/// being decided, checked for impact or drawn as a test.
#[test]
fn an_in_flight_ask_escalates_when_recalibration_starts_before_decision() {
    ask_across_the_second_miss("\"pick\"", 1, Starts::AnotherAsk);
}

/// The same for a run that starts during the impact check.
#[test]
fn a_run_that_starts_during_the_impact_check_stops_the_decision() {
    ask_across_the_second_miss("\"impact\"", 2, Starts::AnotherAsk);
}

/// D-08: a second miss while Jev scores a question stops its decision, though
/// no other question has recorded the run yet: this one does, and counts for
/// it.
#[test]
fn a_miss_while_jev_scores_stops_the_decision() {
    ask_across_the_second_miss("\"pick\"", 1, Starts::TheHeldAsk);
}

/// The same for a second miss during the impact check.
#[test]
fn a_miss_during_the_impact_check_stops_the_decision() {
    ask_across_the_second_miss("\"impact\"", 2, Starts::TheHeldAsk);
}

/// Two ask processes that both find a run due start one between them: both
/// wait for the calibration lock this test holds, then share the run the first
/// of them records.
#[cfg(target_os = "linux")]
#[test]
fn two_ask_processes_share_one_run() {
    let fixture = fixture_with("timeout_secs = 60\naudit_rate = 1.0");
    let root = fixture.root();
    seed_two_misses(root, DEFAULT_MODEL, 0.92);
    let lock_path = calibration::calibration_lock_path(root);
    let lock = std::fs::File::create(&lock_path).expect("create the calibration lock");
    lock.lock().expect("hold the calibration lock");
    let lock_path = lock_path.canonicalize().expect("the lock's real path");
    let has_opened_the_lock = |client: &AskClient| {
        std::fs::read_dir(format!("/proc/{}/fd", client.pid()))
            .expect("list the server's open files")
            .filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
            .any(|target| target == lock_path)
    };

    let fakes = [(); 2].map(|()| FakeJev::serve(vec![scoring_a(0.99, 0.99), routine_impact()]));
    let mut clients = fakes.each_ref().map(|fake| client_for(&fixture, fake));
    for (client, question) in clients.iter_mut().zip(["From one?", "From the other?"]) {
        ask_routine(client, CALL_ID, question);
        common::wait_for(
            || has_opened_the_lock(client),
            REPLY_WAIT,
            "the server to wait for the calibration lock",
        );
    }
    assert!(!recalibration_path(root).exists(), "a run started unlocked");
    drop(lock);

    let first = fixture.wait_for_gate_id();
    answer(&fixture, &first, "a");
    let run_ids = ["From one?", "From the other?"]
        .map(|question| assert_scored_for_a_run(&asked(&fixture, question)["auto_answer"]));
    assert_eq!(run_ids[0], run_ids[1]);
    let records = run_records(root);
    assert_eq!(records.len(), 1, "{records:#?}");
    assert_eq!(records[0]["run_id"], run_ids[0].as_str(), "{records:#?}");
}

/// What `devflow gate show` says about Jev on the open gate: its last line.
fn shown_about_jev(fixture: &AskFixture) -> String {
    let output = fixture
        .devflow()
        .args(["gate", "show", "1"])
        .output()
        .expect("run devflow gate show");
    let text = String::from_utf8(output.stdout).expect("gate show prints UTF-8");
    assert!(output.status.success(), "{text}");
    text.lines().last().unwrap_or_default().to_string()
}

/// How one question comes to the operator without a score.
struct Unscored {
    /// The `[auto_answer]` keys and any other tables of `devflow.toml`.
    toml: &'static str,
    /// Whether the run was started with auto-answer off.
    off_for_the_run: bool,
    /// The question's kind, options and recommendation.
    ask: (&'static str, &'static [&'static str], Option<&'static str>),
    /// Whether the event log can be appended to.
    log_writable: bool,
    /// The outcome, and the `why` or `reason`, the gate file must carry.
    published: (&'static str, &'static str),
    /// Whether the question's event carries the gate's object too.
    on_the_event: bool,
    /// The line `gate show` ends with.
    shown: &'static str,
    /// The requests Jev gets.
    requests: usize,
}

/// #545, 55.2 D-17: the gate file itself says why Jev never saw a question, from the
/// moment it opens, so a question whose `question_asked` could not be logged says it too.
/// Jev is sent nothing. A question Jev was sent and could not score reads differently.
/// A reason only the gate carries stays off the question's event, and could not count as
/// a test result, an answer of a run or the first question of this release if it were on
/// it.
#[test]
fn never_reached_provenance_is_published_with_the_gate() {
    const ROUTINE: (&str, &[&str], Option<&str>) = ("decision", &["a", "b"], None);
    const OFF: &str = "[auto_answer]\nenabled = false";
    const ON: &str = "[auto_answer]\nenabled = true\ntimeout_secs = 5";
    const RULE: &str = "[auto_answer]\nenabled = true\n[[standing_answer]]\nname = \"always-a\"\n\
                        question_prefix = \"Who\"\noption = \"a\"";
    const RECOMMENDED_RULE: &str = "[auto_answer]\nenabled = true\n[[standing_answer]]\n\
                                    name = \"as-advised\"\nquestion_prefix = \"Who\"\n\
                                    recommended = \"a\"";
    let case = |toml, published, shown| Unscored {
        toml,
        off_for_the_run: false,
        ask: ROUTINE,
        log_writable: true,
        published,
        on_the_event: false,
        shown,
        requests: 0,
    };
    let off = case(
        OFF,
        ("not_reached", "auto_answer_off_project"),
        "Jev never saw this question: auto-answer is off for this project",
    );
    let no_threshold = |toml| {
        case(
            toml,
            ("not_reached", "no_threshold"),
            "Jev never saw this question: no auto-answer threshold is in force (unset, or a \
             configuration error in devflow.toml)",
        )
    };
    let cases = [
        Unscored {
            log_writable: false,
            ..case(off.toml, off.published, off.shown)
        },
        off,
        Unscored {
            off_for_the_run: true,
            ..case(
                ON,
                ("not_reached", "auto_answer_off_run"),
                "Jev never saw this question: auto-answer is off for this run",
            )
        },
        Unscored {
            ask: ("decision", &["a", "b"], Some("b")),
            ..case(
                RECOMMENDED_RULE,
                ("not_reached", "recommendation_differs"),
                "Jev never saw this question: a standing answer sent it to you (its option is \
                 not the recommended one)",
            )
        },
        Unscored {
            log_writable: false,
            ..case(
                RULE,
                ("not_reached", "standing_answer_record_failed"),
                "Jev never saw this question: a standing answer matched it but could not be \
                 recorded",
            )
        },
        Unscored {
            on_the_event: true,
            ..no_threshold("[auto_answer]\nenabled = true\nmodel = 3")
        },
        Unscored {
            ask: ("blocking-human", &["a", "b"], None),
            on_the_event: true,
            ..case(
                ON,
                ("escalated", "blocking_human"),
                "Jev never saw this question: only you may answer it (blocking-human)",
            )
        },
        Unscored {
            ask: ("decision", &["recommended", "b"], None),
            on_the_event: true,
            ..case(
                ON,
                ("escalated", "not_sendable"),
                "Jev never saw this question: it could not be sent to Jev (an empty question or \
                 option label once the recommendation is removed)",
            )
        },
        Unscored {
            ask: ("decision", &["a"], None),
            on_the_event: true,
            ..case(
                ON,
                ("escalated", "single_option"),
                "Jev never saw this question: it has a single option, which Jev does not decide",
            )
        },
        Unscored {
            on_the_event: true,
            requests: 1,
            ..case(
                ON,
                ("fallback", "http_status"),
                "Jev could not answer, so there is no score: the endpoint answered with an \
                 error status",
            )
        },
    ];
    for case in cases {
        let (outcome, why) = case.published;
        let fixture = AskFixture::new(Stage::Code);
        let root = fixture.root();
        std::fs::write(root.join("devflow.toml"), case.toml).expect("write devflow.toml");
        fixture.edit_state(|state| state.auto_answer_off = case.off_for_the_run);
        if !case.log_writable {
            // A link into a missing directory reads as no log and cannot be
            // appended to.
            let log = devflow_core::events::events_path(root);
            std::os::unix::fs::symlink(root.join("missing/events.jsonl"), log)
                .expect("link events.jsonl into a missing directory");
        }
        let fake = FakeJev::serve(vec![FakeReply::status(500, "")]);
        let mut client = client_for(&fixture, &fake);
        let (kind, options, recommended) = case.ask;
        let question = "Who sees this?";
        ask_recommending(&mut client, CALL_ID, kind, question, options, recommended);
        let gate_id = fixture.wait_for_gate_id();

        let published = gate_file(&fixture)["auto_answer"].clone();
        let key = match outcome {
            "not_reached" => "why",
            _ => "reason",
        };
        assert_eq!(published["outcome"], outcome, "{why}: {published}");
        assert_eq!(published[key], why, "{published}");
        assert!(published.get("top_probability").is_none(), "{published}");
        assert_eq!(shown_about_jev(&fixture), case.shown);
        assert_eq!(fake.request_count(), case.requests, "{why}");

        if !case.log_writable {
            assert!(fixture.events().is_empty(), "{why}: the log took a line");
            continue;
        }
        let event = asked(&fixture, question);
        assert_eq!(event["gate_id"], gate_id.as_str(), "{event}");
        assert_eq!(
            event.get("auto_answer").is_some(),
            case.on_the_event,
            "{why}: {event}"
        );
        answer(&fixture, &gate_id, options[0]);
        answered(&client, CALL_ID);
        if outcome == "not_reached" {
            assert_counts_for_nothing(&fixture, &published);
        }
    }
}

/// Assert that the fixture's one answered question, were its event to carry the gate's
/// object `not_reached`, is no result and does not begin the trigger's count. Control: a
/// scored test in its place is one and does.
fn assert_counts_for_nothing(fixture: &AskFixture, not_reached: &Value) {
    let mut config =
        devflow_core::auto_answer::AutoAnswerConfig::with_thresholds(Some(0.92), Some(0.37));
    config.audit_rate = 1.0;
    // The operator's answer is `a`; a miss needs another pick.
    let test = json!({
        "outcome": "audit", "pre_check": 0.99, "top_option": "b", "top_probability": 0.99,
        "threshold": 0.92, "pre_check_threshold": 0.37, "impact_threshold": 0.5,
        "model": DEFAULT_MODEL, "audit_draw": 0.0, "audit_rate": 1.0, "impact": 0.1,
    });
    let log_with = |object: &Value| {
        let mut events = fixture.events();
        for event in &mut events {
            if event["event"] == "question_asked" {
                event["auto_answer"] = object.clone();
            }
        }
        events
    };
    // A test from before this release: its event has no impact threshold, so it counts
    // only when a question before it began the count.
    let mut earlier_test = test.clone();
    earlier_test
        .as_object_mut()
        .expect("the test is an object")
        .remove("impact_threshold");
    let after = |object: &Value| {
        let mut log = log_with(object);
        log.extend(log_with(&earlier_test).into_iter().map(|mut event| {
            event["question_id"] = "later".into();
            event
        }));
        recalibration::trigger_window(&log, &config, None)
            .results
            .len()
    };
    assert!(recalibration::results(&log_with(not_reached), &config).is_empty());
    assert_eq!(after(not_reached), 0, "{not_reached}");
    assert_eq!(recalibration::results(&log_with(&test), &config).len(), 1);
    assert_eq!(after(&test), 2);
}

/// What a release before 55.2 left in a project.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Legacy {
    None,
    /// An approved escalate-all proposal, the labels at which the next proposal is due,
    /// and two tests the operator answered against Jev.
    Approved,
    /// The same with a damaged line in the calibration history.
    Damaged,
}

impl Legacy {
    /// Write it to `root`.
    fn leave_in(self, root: &Path) {
        if self == Legacy::None {
            return;
        }
        let two_misses = legacy_test();
        seed_answers_at(root, LEGACY_TS, "legacy", 2, &two_misses, "b");
        // 20 labels had the last proposal; the next one is due at the 40th.
        seed_labels(root, 39);
        write_history(root, &[escalate_all_line(), approval_line()]);
        if self == Legacy::Damaged {
            let mut history = std::fs::OpenOptions::new()
                .append(true)
                .open(calibration::calibration_path(root))
                .expect("open the history");
            writeln!(history, "{{\"record\": \"approval\", \"propos").expect("damage it");
        }
    }
}

/// When the legacy tests were asked: after the labels, which [`seed_labels`] puts at
/// 1,000 to 1,380. The labels record no threshold, so any test before them is out of the
/// trigger's window for that reason alone.
const LEGACY_TS: u64 = 1_500;

/// When this release's seeded tests were asked.
const CURRENT_TS: u64 = 2_000;

/// The object of a test an earlier release recorded: it has no impact threshold.
fn legacy_test() -> Value {
    json!({
        "outcome": "audit", "pre_check": 0.99, "top_option": "a", "top_probability": 0.99,
        "threshold": 0.92, "pre_check_threshold": 0.37, "model": DEFAULT_MODEL,
        "audit_draw": 0.0, "audit_rate": 1.0,
    })
}

/// The results the trigger looks at in `log`, oldest first: `P` a pass, `M` a miss.
fn window_letters(root: &Path, mut log: Vec<Value>) -> String {
    log.sort_by_key(|event| event["ts"].as_u64());
    let config = config::auto_answer_config(root);
    let window = recalibration::trigger_window(&log, &config, None);
    let letter = |result: &recalibration::JevResult| match result.kind {
        recalibration::JevResultKind::Pass => 'P',
        recalibration::JevResultKind::Miss => 'M',
        other => panic!("an unknown result: {other:?}"),
    };
    window.results.iter().map(letter).collect()
}

/// One question of [`ask_through_two_runs`]: how things stood before it, and what
/// became of it.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    question: &'static str,
    /// [`window_letters`] before the question.
    window: String,
    /// What `status` says about auto-answer before the question.
    status: Vec<String>,
    /// The kinds of the recalibration records before the question.
    records: Vec<Value>,
    /// The requests Jev got for the question.
    requests: usize,
    /// The question's `auto_answer` object; its draw and its run's id only as `true`.
    decision: Value,
}

impl Step {
    /// `question`, about to be asked in `fixture`.
    fn before(fixture: &AskFixture, question: &'static str) -> Self {
        let output = fixture
            .devflow()
            .args(["status", "--verbose"])
            .output()
            .expect("run devflow status");
        let status = String::from_utf8(output.stdout).expect("status prints UTF-8");
        assert!(output.status.success(), "{status}");
        Self {
            question,
            window: window_letters(fixture.root(), fixture.events()),
            status: status
                .lines()
                .skip_while(|line| !line.starts_with("  auto-answer"))
                .take_while(|line| line.starts_with("  "))
                .map(String::from)
                .collect(),
            records: run_records(fixture.root())
                .iter()
                .map(|record| record["record"].clone())
                .collect(),
            requests: 0,
            decision: Value::Null,
        }
    }

    /// Why the question went where it did: its reason, or its outcome without one.
    fn reason(&self) -> &str {
        let text = |key: &str| self.decision[key].as_str();
        text("reason").or(text("outcome")).unwrap_or_default()
    }

    /// What `status` says about recalibration, its first line.
    fn recalibration(&self) -> Option<&str> {
        self.status
            .iter()
            .find_map(|line| line.strip_prefix("  recalibration: "))
    }
}

/// Check that legacy data changed nothing: `with` it, each question saw the same window
/// and status and ended as it did `without`.
fn legacy_changes_nothing(with: &[Step], without: &[Step]) -> Result<(), String> {
    assert_eq!(with.len(), without.len());
    for (with, without) in with.iter().zip(without) {
        let question = with.question;
        if with.window != without.window {
            return Err(format!(
                "{question}: the window is {:?}, without legacy data {:?}",
                with.window, without.window
            ));
        }
        if with != without {
            return Err(format!(
                "{question}: {with:#?}\nwithout legacy data: {without:#?}"
            ));
        }
    }
    Ok(())
}

/// Ask the same questions of a project with `legacy` data: up to two misses, into a run
/// the model change ends, back to the first model, and through a second run to its 20th
/// answer. Jev scores every question alike; only its impact differs.
fn ask_through_two_runs(legacy: Legacy) -> Vec<Step> {
    const EVERY_ONE_A_TEST: &str = "timeout_secs = 5\naudit_rate = 1.0";
    let fixture = fixture_with(EVERY_ONE_A_TEST);
    let root = fixture.root();
    legacy.leave_in(root);
    let history = || std::fs::read_to_string(calibration::calibration_path(root)).ok();
    let before = history();
    assert_eq!(before.is_some(), legacy != Legacy::None);

    let scored = || scoring_a(0.99, 0.99);
    let material = || FakeReply::json(jev_impact_answer(DEFAULT_MODEL, 0.9));
    let other_model = [
        FakeReply::json(jev_answer(
            UNMEASURED_MODEL,
            0.99,
            "a",
            &[("a", 0.99), ("b", 0.01)],
        )),
        FakeReply::json(jev_impact_answer(UNMEASURED_MODEL, 0.1)),
    ];
    let replies = [
        vec![scored(), routine_impact()],
        vec![scored(), material()],
        vec![scored(), routine_impact()],
        vec![scored()],
        other_model.into(),
        vec![scored(), routine_impact()],
        vec![scored(), routine_impact()],
        vec![scored()],
        vec![scored()],
        vec![scored(), routine_impact()],
        vec![scored(), material()],
    ];
    let fake = FakeJev::serve(replies.concat());
    let mut client = client_for(&fixture, &fake);
    let mut steps: Vec<Step> = Vec::new();
    // Asks `question`, and answers it with `option` if it comes to the operator.
    let mut ask_next = |question: &'static str, option: &str| -> Value {
        let mut step = Step::before(&fixture, question);
        let id = CALL_ID + steps.len() as u64;
        let requests = fake.request_count();
        ask_routine(&mut client, id, question);
        let event = asked(&fixture, question);
        if let Some(gate_id) = event["gate_id"].as_str() {
            answer(&fixture, gate_id, option);
        }
        answered(&client, id);
        step.requests = fake.request_count() - requests;
        step.decision = event["auto_answer"].clone();
        for key in ["audit_draw", recalibration::RECALIBRATION_RUN_ID_KEY] {
            if let Some(value) = step.decision.get_mut(key) {
                *value = true.into();
            }
        }
        steps.push(step);
        event["auto_answer"].clone()
    };

    let first_test = ask_next("The first test?", "b");
    ask_next("A material one among tests?", "b");
    seed_answers_at(root, CURRENT_TS, "pass", 4, &first_test, "a");
    ask_next("At one miss in five?", "b");
    ask_next("At two misses in five?", "a");

    configure(
        &fixture,
        &format!(
            "{EVERY_ONE_A_TEST}\nmodel = \"{UNMEASURED_MODEL}\"\nthreshold = 0.92\n\
             pre_check_threshold = 0.37\nimpact_threshold = 0.5"
        ),
    );
    ask_next("Under another model?", "b");
    configure(&fixture, EVERY_ONE_A_TEST);
    ask_next("Back at the first model?", "b");
    ask_next("At one miss since?", "b");
    let scored_for_the_run = ask_next("At two misses since?", "a");

    // Asked now, so they come after the model change on the log too.
    let now = asked(&fixture, "At two misses since?")["ts"].as_u64();
    let now = now.expect("the event has a time");
    seed_answers_at(root, now, "run", RUN_ANSWERS - 2, &scored_for_the_run, "a");
    configure(&fixture, "timeout_secs = 5\naudit_rate = 0");
    ask_next("At nineteen answers?", "b");
    ask_next("At twenty answers?", "a");
    ask_next("A material one after the run?", "a");

    let decided = asked(&fixture, "At twenty answers?");
    let question_id = decided["question_id"].as_str().expect("a question id");
    let phase = fixture.phase().to_string();
    let to_b = ["--question-id", question_id, "--option", "b"];
    devflow_as_operator(
        &fixture,
        &[&["ledger", "override", phase.as_str()][..], &to_b].concat(),
    );
    steps.push(Step::before(&fixture, "After the override"));

    assert_eq!(history(), before, "{legacy:?}: the history changed");
    steps
}

/// D-01, D-07 to D-12: what an earlier release left, an approved proposal, a damaged
/// history, labels and test results, changes no threshold, result, run or decision. The
/// same questions go the same way with and without it, and the way is the one this
/// release's own evidence calls for.
#[test]
fn legacy_proposals_and_old_results_cannot_change_recalibration() {
    let all = [Legacy::None, Legacy::Approved, Legacy::Damaged];
    let [clean, approved, damaged] = std::thread::scope(|scope| {
        all.map(|legacy| scope.spawn(move || ask_through_two_runs(legacy)))
            .map(|run| run.join().expect("ask through two runs"))
    });

    let active = |answers: usize| {
        format!("{answers} of 20 answers; Jev only scores and decides nothing until all 20 are in")
    };
    let due = || Some("due; the next question Jev scores starts a run".to_string());
    let ended = || {
        Some("the run ended after 20 answers and Jev resumed on the thresholds above".to_string())
    };
    // Each question's window (none once a run has ended: `window_letters` does not know
    // where), what `status` said about recalibration, and why it went where it did.
    let expected = [
        ("The first test?", Some(""), None, "audit"),
        (
            "A material one among tests?",
            Some("M"),
            None,
            "material_impact",
        ),
        ("At one miss in five?", Some("PPPPM"), None, "audit"),
        (
            "At two misses in five?",
            Some("PPPMM"),
            due(),
            "recalibrating",
        ),
        ("Under another model?", None, None, "audit"),
        // The first run ended there, and shows no table.
        ("Back at the first model?", None, None, "audit"),
        ("At one miss since?", None, None, "audit"),
        ("At two misses since?", None, due(), "recalibrating"),
        (
            "At nineteen answers?",
            None,
            Some(active(19)),
            "recalibrating",
        ),
        ("At twenty answers?", None, ended(), "decided"),
        (
            "A material one after the run?",
            None,
            ended(),
            "material_impact",
        ),
        // With no tests, the one result is the overridden decision.
        ("After the override", Some("M"), ended(), ""),
    ];
    assert_eq!(clean.len(), expected.len());
    for (step, (question, window, recalibration, reason)) in clean.iter().zip(&expected) {
        assert_eq!(step.question, *question);
        if let Some(window) = window {
            assert_eq!(step.window, *window, "{question}");
        }
        assert_eq!(step.recalibration(), recalibration.as_deref(), "{question}");
        assert_eq!(step.reason(), *reason, "{question}: {step:#?}");
    }
    let last = clean.last().expect("the last step");
    let records = ["run_started", "model_changed", "run_started"];
    assert_eq!(last.records, records);
    assert_eq!(
        clean[0].status[1],
        "  auto-answer thresholds: option 0.92 from default, pre-check 0.37 from default, \
         impact 0.5 from default"
    );

    // D-11, D-12: Jev scored both alike. The routine question it decides was drawn, the
    // material one was not, also while every drawn question was a test.
    let step = |question: &str| {
        let decision = clean.iter().find(|step| step.question == question);
        &decision.expect("the question was asked").decision
    };
    let routine = step("At twenty answers?");
    assert_eq!(routine["audit_draw"], true, "{routine}");
    for question in [
        "A material one among tests?",
        "A material one after the run?",
    ] {
        let material = step(question);
        for key in ["pre_check", "top_option", "top_probability", "threshold"] {
            assert_eq!(material[key], routine[key], "{key}: {material}");
        }
        assert_eq!(material["impact"], 0.9, "{material}");
        assert!(material.get("audit_draw").is_none(), "{material}");
    }

    // Control: with one legacy result taken as current, the first test's miss is the
    // second, and the check says so. The same result as it was recorded is not counted.
    let old_result_and_the_first_test = |old: &Value| {
        let project = tempfile::tempdir().expect("a project");
        seed_answers_at(project.path(), LEGACY_TS, "legacy", 1, old, "b");
        seed_answers_at(
            project.path(),
            CURRENT_TS,
            "first",
            1,
            step("The first test?"),
            "b",
        );
        let log = std::fs::read_to_string(devflow_core::events::events_path(project.path()))
            .expect("read the log")
            .lines()
            .map(|line| serde_json::from_str(line).expect("an event"))
            .collect();
        window_letters(project.path(), log)
    };
    let mut taken_as_current = legacy_test();
    taken_as_current["impact_threshold"] = 0.5.into();
    assert_eq!(old_result_and_the_first_test(&legacy_test()), "M");
    let mut planted = clean.clone();
    planted[1].window = old_result_and_the_first_test(&taken_as_current);
    let refused = legacy_changes_nothing(&planted, &clean).expect_err("a legacy result");
    assert_eq!(
        refused,
        "A material one among tests?: the window is \"MM\", without legacy data \"M\""
    );
    // Two misses start a run, so the decision changes too.
    planted[1].window = clean[1].window.clone();
    planted[1].decision = step("At two misses in five?").clone();
    let refused = legacy_changes_nothing(&planted, &clean).expect_err("a changed decision");
    assert!(
        refused.starts_with("A material one among tests?: ") && refused.contains("recalibrating"),
        "{refused}"
    );

    for (legacy, with) in [(Legacy::Approved, approved), (Legacy::Damaged, damaged)] {
        legacy_changes_nothing(&with, &clean).unwrap_or_else(|why| panic!("{legacy:?}: {why}"));
    }
}
