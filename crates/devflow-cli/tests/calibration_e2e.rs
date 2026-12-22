//! End-to-end tests of what calibration left behind in `devflow __ask` (#386,
//! Phase 55.2 D-01): the operator's gate answers are still labels, and neither
//! they nor an old record in `.devflow/calibration.jsonl` writes a proposal or
//! changes a threshold.
//!
//! No test reaches TypeSafe: the hermetic command drops `TYPESAFE_*`, and
//! each server here gets `TYPESAFE_BASE_URL` pointing at a [`FakeJev`].

mod common;

use common::ask_client::{AskClient, AskFixture};
use common::jev_ask::{
    PROPOSAL_ID, REPLY_WAIT, answer_gate, answered, approval_line, ask, ask_recommending,
    client_for, devflow_as_operator, escalate_all_line, routine_impact, scoring_a, seed_labels,
    write_history,
};
use devflow_core::auto_answer::DEFAULT_MODEL;
use devflow_core::stage::Stage;
use devflow_core::test_support::{FakeJev, FakeReply, jev_answer};
use serde_json::{Value, json};
use std::path::Path;

/// The id of the first `devflow_ask` call in these tests.
const CALL_ID: u64 = 3;

/// The research-first standing answer, as the repository's devflow.toml
/// carries it.
const RESEARCH_FIRST: &str = "[[standing_answer]]\nname = \"research-first\"\n\
     question_prefix = \"Research before planning\"\nrecommended = \"research\"\n";

/// The question the research-first rule is for, as GSD asks it.
const RESEARCH_QUESTION: &str = "Research before planning? This phase has no research yet.";

/// An ask fixture at Code whose `devflow.toml` turns auto-answer on with
/// `audit_rate = 0` beside `keys`, then carries `rest`. No test here depends
/// on the audit draw.
fn fixture_with(keys: &str, rest: &str) -> AskFixture {
    let fixture = AskFixture::new(Stage::Code);
    std::fs::write(
        fixture.root().join("devflow.toml"),
        format!("[auto_answer]\nenabled = true\ntimeout_secs = 2\naudit_rate = 0\n{keys}\n{rest}"),
    )
    .expect("write the fixture's devflow.toml");
    fixture
}

/// Every line of `.devflow/calibration.jsonl`; empty when there is no file.
fn calibration_lines(root: &Path) -> Vec<Value> {
    std::fs::read_to_string(devflow_core::calibration::calibration_path(root))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("every calibration line is JSON"))
        .collect()
}

/// Close `client`'s server and wait for it to exit cleanly, so nothing it does
/// after a reply is still to come when the caller looks at the files.
fn assert_server_ended(client: AskClient) {
    let status = client.finish();
    assert!(status.success(), "the ask server exited {status}");
}

/// Assert that `root` has no calibration history.
fn assert_no_proposal(root: &Path) {
    assert!(
        !devflow_core::calibration::calibration_path(root).exists(),
        "a calibration file was written: {:#?}",
        calibration_lines(root)
    );
}

/// The operator's answer is the 20th label, at which earlier releases wrote a
/// proposal under the calibration lock (D-01). It is sent while another process
/// holds that lock, and nothing is written once the lock is free.
#[test]
fn an_answer_needs_no_calibration_lock_and_writes_no_proposal() {
    let fixture = fixture_with("", "");
    let root = fixture.root();
    seed_labels(root, 19);
    let lock_path = devflow_core::calibration::calibration_lock_path(root);
    std::fs::create_dir_all(lock_path.parent().expect("the lock has a directory"))
        .expect("create .devflow");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .expect("open the calibration lock");
    lock.lock().expect("hold the calibration lock");
    // Below the default option threshold 0.92, so a gate opens.
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.91)]);
    let mut client = client_for(&fixture, &fake);

    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );
    let gate_id = fixture.wait_for_gate_id();
    // The lock is freed the moment the reply arrives, so a writer waiting for
    // it would still get it.
    let reply = std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            let reply = answered(&client, CALL_ID);
            drop(lock);
            reply
        });
        answer_gate(&fixture, &gate_id, "a");
        waiter.join().expect("the reply waiter")
    });
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");
    assert_eq!(fake.request_count(), 1, "one Jev request");

    assert_server_ended(client);
    assert_eq!(window_of(root).labels_total, 20, "the answer is a label");
    assert_no_proposal(root);
}

/// The question id of the `question_asked` line asking `question`.
fn question_id_of(fixture: &AskFixture, question: &str) -> String {
    let asked = fixture.events_named("question_asked");
    asked
        .iter()
        .find(|line| line["question"] == question)
        .and_then(|line| line["question_id"].as_str())
        .unwrap_or_else(|| panic!("no question_asked for {question:?}: {asked:#?}"))
        .to_string()
}

/// The project's calibration window under its own `devflow.toml`.
fn window_of(root: &Path) -> devflow_core::calibration::Window {
    devflow_core::calibration::window(root, &devflow_core::config::auto_answer_config(root))
        .expect("the window reads")
}

/// An ask fixture at Code whose `devflow.toml` turns auto-answer on with
/// `audit_rate` (`fixture_with` keeps it at 0).
fn audited_fixture(audit_rate: &str) -> AskFixture {
    let fixture = AskFixture::new(Stage::Code);
    std::fs::write(
        fixture.root().join("devflow.toml"),
        format!("[auto_answer]\nenabled = true\ntimeout_secs = 2\naudit_rate = {audit_rate}\n"),
    )
    .expect("write the fixture's devflow.toml");
    fixture
}

const AUDITED_QUESTION: &str = "How long should the budget be?";

#[test]
fn an_audited_questions_operator_answer_is_a_window_label() {
    // Jev at 0.99 / 0.99 is above the default thresholds, so only the audit
    // sends the question to the operator.
    let audited = audited_fixture("1.0");
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99), routine_impact()]);
    let mut client = client_for(&audited, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        AUDITED_QUESTION,
        &["a", "b"],
    );

    let auto_answer = gated_auto_answer(&audited);
    assert_eq!(auto_answer["outcome"], "audit", "{auto_answer}");
    answer_gate(&audited, &audited.wait_for_gate_id(), "a");
    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");

    let window = window_of(audited.root());
    assert_eq!(window.labels_total, 1, "{window:#?}");
    let label = &window.labels[0];
    assert_eq!(label.accept, Some(0.99), "{label:#?}");
    assert_eq!(label.top_probability, Some(0.99), "{label:#?}");
    assert_eq!(label.top_option.as_deref(), Some("a"), "{label:#?}");
    assert!(label.hit, "{label:#?}");

    // Control: with no audit the same question is auto-answered, no label.
    let unaudited = audited_fixture("0");
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99), routine_impact()]);
    let mut client = client_for(&unaudited, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        AUDITED_QUESTION,
        &["a", "b"],
    );
    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answered_by"], "auto:jev", "{reply}");
    assert!(!unaudited.gate_path().exists(), "a gate file was written");
    let window = window_of(unaudited.root());
    assert_eq!(window.labels_total, 0, "{window:#?}");
}

#[test]
fn an_operator_override_of_a_rule_answer_is_not_a_window_label() {
    let fixture = fixture_with("", RESEARCH_FIRST);
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99), routine_impact()]);
    let mut client = client_for(&fixture, &fake);
    let (phase, root) = (
        fixture.phase().to_string(),
        fixture.root().display().to_string(),
    );

    ask_recommending(
        &mut client,
        CALL_ID,
        "decision",
        RESEARCH_QUESTION,
        &["research", "skip"],
        Some("research"),
    );
    let rule = answered(&client, CALL_ID);
    assert_eq!(rule["answered_by"], "rule:research-first", "{rule}");
    assert_eq!(rule["answer"]["option_id"], "research", "{rule}");
    assert_eq!(
        fake.request_count(),
        0,
        "a rule-matched question was scored"
    );
    let q1 = question_id_of(&fixture, RESEARCH_QUESTION);
    let asked_q1 = fixture
        .events_named("question_asked")
        .into_iter()
        .find(|line| line["question_id"] == q1.as_str())
        .expect("q1 was asked");
    for key in ["pre_check", "top_probability"] {
        assert!(
            asked_q1.get(key).is_none()
                && asked_q1
                    .get("auto_answer")
                    .and_then(|object| object.get(key))
                    .is_none(),
            "the rule answer carries a {key} score: {asked_q1}"
        );
    }

    let scored_question = "How long should the budget be?";
    ask(
        &mut client,
        CALL_ID + 1,
        "decision",
        scored_question,
        &["a", "b"],
    );
    let auto = answered(&client, CALL_ID + 1);
    assert_eq!(auto["answered_by"], "auto:jev", "{auto}");
    assert_eq!(
        fake.request_count(),
        2,
        "the scored question was not scored"
    );
    let q2 = question_id_of(&fixture, scored_question);

    let override_of = |qid: &str, option: &str| {
        devflow_as_operator(
            &fixture,
            &[
                "ledger",
                "override",
                &phase,
                "--question-id",
                qid,
                "--option",
                option,
                "--project",
                &root,
            ],
        );
    };
    override_of(&q1, "skip");
    let window = window_of(fixture.root());
    assert_eq!(window.labels_total, 0, "{window:#?}");
    let corpus = devflow_core::corpus::mine_project(fixture.root(), "p", &[]);
    assert_eq!(corpus.entries.len(), 1, "{:?}", corpus.entries);
    assert_eq!(corpus.entries[0].id, format!("events:{q1}"));
    assert_eq!(
        corpus.entries[0].answer,
        devflow_core::auto_answer::PrecedentAnswer::Option {
            option_id: "skip".into()
        }
    );

    override_of(&q2, "b");
    let window = window_of(fixture.root());
    assert_eq!(window.labels_total, 1, "{window:#?}");
    assert_eq!(window.labels[0].entry_id, format!("events:{q2}"));
}

/// A `thresholds` proposal line for `DEFAULT_MODEL` at `pre_check` /
/// `option`, recorded with no `devflow.toml` keys.
fn thresholds_line(pre_check: f64, option: f64) -> Value {
    json!({
        "v": 1, "record": "proposal", "proposal_id": PROPOSAL_ID, "ts": 1,
        "model": DEFAULT_MODEL, "labels_total": 20, "window_labels": 20,
        "last_label": "20:q20", "outcome": "thresholds",
        "pre_check_threshold": pre_check, "threshold": option,
        "rule_pre_check": {"choice": "chosen", "threshold": pre_check,
                           "answered": 20, "agreeing": 20},
        "rule_option": {"choice": "chosen", "threshold": option,
                        "answered": 20, "agreeing": 20},
        "proposed_pre_check": {"threshold": pre_check, "answered": 20, "agreeing": 20},
        "proposed_option": {"threshold": option, "answered": 20, "agreeing": 20},
        "bounded_by": [], "in_force_threshold": 0.92,
        "in_force_pre_check_threshold": 0.37,
        "explicit_threshold": null, "explicit_pre_check_threshold": null,
    })
}

/// D-01: an escalate-all record the operator once approved changes nothing: a
/// routine question Jev is sure of is still answered by Jev, and the file is
/// left as it was.
#[test]
fn an_approved_escalate_all_changes_nothing() {
    let fixture = fixture_with("", "");
    let history = [escalate_all_line(), approval_line()];
    write_history(fixture.root(), &history);
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99), routine_impact()]);
    let mut client = client_for(&fixture, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );

    // A gate opens instead when the record still applies, so wait for either.
    common::wait_for(
        || !fixture.events_named("question_asked").is_empty(),
        REPLY_WAIT,
        "the question_asked line",
    );
    let asked = fixture.events_named("question_asked");
    assert_eq!(asked[0]["auto_answer"]["outcome"], "decided", "{asked:#?}");
    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answered_by"], "auto:jev", "{reply}");
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");
    assert!(!fixture.gate_path().exists(), "a gate file was written");
    assert_eq!(calibration_lines(fixture.root()), history);
}

/// The `auto_answer` object of the fixture's only `question_asked`, once its
/// gate has opened.
fn gated_auto_answer(fixture: &AskFixture) -> Value {
    let gate_id = fixture.wait_for_gate_id();
    common::wait_for(
        || !fixture.events_named("question_asked").is_empty(),
        REPLY_WAIT,
        "the question_asked line",
    );
    let asked = fixture.events_named("question_asked");
    assert_eq!(asked.len(), 1, "{asked:#?}");
    assert_eq!(asked[0]["gate_id"], gate_id.as_str(), "{asked:#?}");
    asked[0]["auto_answer"].clone()
}

#[test]
fn a_config_error_escalates_without_asking_jev() {
    let fixture = fixture_with("model = 3", "");
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99)]);
    let mut client = client_for(&fixture, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );

    gated_auto_answer(&fixture);
    assert_eq!(
        fake.request_count(),
        0,
        "Jev was asked under a config error"
    );
}

/// A project with `keys` and the 20 seeded labels at which earlier releases
/// wrote a proposal; a live `blocking-human` question opens a gate with no Jev
/// request and is answered `a`.
fn answer_a_blocking_human_question_with(keys: &str) -> AskFixture {
    let fixture = fixture_with(keys, "");
    seed_labels(fixture.root(), 20);
    let fake = FakeJev::serve(vec![scoring_a(0.99, 0.99)]);
    let mut client = client_for(&fixture, &fake);
    ask(
        &mut client,
        CALL_ID,
        "blocking-human",
        "May I delete the release tag?",
        &["a", "b"],
    );
    let gate_id = fixture.wait_for_gate_id();
    answer_gate(&fixture, &gate_id, "a");
    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");
    assert_eq!(
        fake.request_count(),
        0,
        "a blocking-human question was scored"
    );
    assert_server_ended(client);
    fixture
}

#[test]
fn a_config_error_writes_no_proposal() {
    let broken = answer_a_blocking_human_question_with("exclude_label_phases = \"53.1\"");
    assert_no_proposal(broken.root());

    let valid = answer_a_blocking_human_question_with("");
    assert_no_proposal(valid.root());
}

/// D-02: the `calibration` command is gone, so clap refuses it and the old
/// records stay as they were.
#[test]
fn approve_is_no_longer_a_command() {
    let fixture = fixture_with("", "");
    let history = [thresholds_line(0.35, 0.90)];
    write_history(fixture.root(), &history);

    let output = fixture
        .devflow()
        .args(["calibration", "approve", PROPOSAL_ID, "--project"])
        .arg(fixture.root())
        .env_remove("DEVFLOW_ANSWERED_BY")
        .output()
        .expect("run devflow calibration approve");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("unrecognized subcommand 'calibration'"),
        "stdout: {}; stderr: {stderr}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(!output.status.success(), "{stderr}");
    assert_eq!(calibration_lines(fixture.root()), history);
}

/// A model the code defaults were not measured for.
const UNMEASURED_MODEL: &str = "jev-1.15.0";

/// A fake Jev reply as `model` picking `a` at accept 0.99 / top 0.99.
fn scoring_a_as(model: &str) -> FakeReply {
    FakeReply::json(jev_answer(model, 0.99, "a", &[("a", 0.99), ("b", 0.01)]))
}

/// With `model` set to a model the defaults were not measured for and no
/// threshold key, Jev scores the question far above the defaults and it
/// still goes to the operator, its scores recorded (R1-C2).
#[test]
fn an_unmeasured_model_escalates_every_question_and_keeps_scoring() {
    let fixture = fixture_with(&format!("model = \"{UNMEASURED_MODEL}\""), "");
    let fake = FakeJev::serve(vec![scoring_a_as(UNMEASURED_MODEL)]);
    let mut client = client_for(&fixture, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );

    let auto_answer = gated_auto_answer(&fixture);
    assert_eq!(fake.request_count(), 1, "the question was not scored");
    assert_eq!(auto_answer["reason"], "unmeasured_model", "{auto_answer}");
    assert!(auto_answer["top_probability"].is_number(), "{auto_answer}");
    assert_eq!(auto_answer["model"], UNMEASURED_MODEL, "{auto_answer}");
}

/// The control: the same question on the model the defaults were measured
/// for is answered by auto-answer with no gate.
#[test]
fn the_measured_model_keeps_its_defaults() {
    let fixture = fixture_with("", "");
    let fake = FakeJev::serve(vec![scoring_a_as(DEFAULT_MODEL), routine_impact()]);
    let mut client = client_for(&fixture, &fake);
    ask(
        &mut client,
        CALL_ID,
        "decision",
        "How long should the budget be?",
        &["a", "b"],
    );

    let reply = answered(&client, CALL_ID);
    assert_eq!(reply["answered_by"], "auto:jev", "{reply}");
    assert_eq!(reply["answer"]["option_id"], "a", "{reply}");
    assert!(!fixture.gate_path().exists(), "a gate file was written");
    assert_eq!(fake.request_count(), 2);
}
