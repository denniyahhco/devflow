//! End-to-end tests of a recalibration run in `devflow __ask` (Phase 55.2 D-08
//! to D-10): two misses make Jev score only, until the operator has answered
//! twenty questions.
//!
//! No test reaches TypeSafe: the hermetic command drops `TYPESAFE_*`, and
//! each server here gets `TYPESAFE_BASE_URL` pointing at a [`FakeJev`].

mod common;

use common::ask_client::{AskClient, AskFixture};
use common::jev_ask::{
    REPLY_WAIT, SEEDED_PHASE, answered, append_events, approval_line, ask, client_at, client_for,
    devflow_as_operator, escalate_all_line, routine_impact, scoring_a, seed_labels, write_history,
};
use devflow_core::auto_answer::DEFAULT_MODEL;
use devflow_core::gates::{GateId, Gates};
use devflow_core::question::QuestionChoice;
use devflow_core::recalibration::{
    self, RUN_ANSWERS, RecalibrationState, bound_run_id, recalibration_path,
};
use devflow_core::stage::Stage;
use devflow_core::test_support::{FakeJev, FakeReply, jev_answer};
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
    let events: Vec<Value> = (0..count)
        .flat_map(|n| {
            let question_id = format!("{name}{n}");
            [
                json!({
                    "v": 1, "ts": 1_000 + n, "phase": SEEDED_PHASE, "event": "question_asked",
                    "stage": "plan", "question_id": question_id, "kind": "decision",
                    "question": format!("Seeded {name} {n}?"),
                    "options": [{"id": "a", "label": "a"}, {"id": "b", "label": "b"}],
                    "run_started_at": "1", "auto_answer": auto_answer,
                }),
                json!({
                    "v": 1, "ts": 1_000 + n, "phase": SEEDED_PHASE,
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
        let (gate_id, auto_answer) = gated(&fixture, &question);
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

/// Ask one question whose reply containing `marker`, its `requests`th, comes
/// only after another ask has started a run. Assert that the question goes to
/// the operator, scored for that run, with no further request.
fn ask_across_the_start_of_a_run(marker: &'static str, requests: usize) {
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
    ask_routine(&mut other, CALL_ID + 2, "The one that starts the run?");
    let (gate_id, auto_answer) = gated(&fixture, "The one that starts the run?");
    let run_id = assert_scored_for_a_run(&auto_answer);

    drop(held);
    // The stage has one gate at a time, so this one makes room.
    answer(&fixture, &gate_id, "a");
    let event = asked(&fixture, "Held at Jev?");
    assert_eq!(assert_scored_for_a_run(&event["auto_answer"]), run_id);
    assert_eq!(fake.request_count(), requests, "{event}");
}

/// D-08: a run that starts while Jev scores a question keeps the question from
/// being decided, checked for impact or drawn as a test.
#[test]
fn an_in_flight_ask_escalates_when_recalibration_starts_before_decision() {
    ask_across_the_start_of_a_run("\"pick\"", 1);
}

/// The same for a run that starts during the impact check.
#[test]
fn a_run_that_starts_during_the_impact_check_stops_the_decision() {
    ask_across_the_start_of_a_run("\"impact\"", 2);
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
