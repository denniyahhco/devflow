//! What the `devflow __ask` suites that score with a [`FakeJev`] share: the
//! server's environment, Jev's replies, asking and answering a question, and
//! the event log and calibration records an earlier release left.

use super::ask_client::{AskClient, AskFixture, AskOverrides};
use devflow_core::auto_answer::DEFAULT_MODEL;
use devflow_core::test_support::{FakeJev, FakeReply, jev_answer, jev_impact_answer};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// The bearer key the fake is sent; not a real key.
pub const TEST_KEY: &str = "test-key-not-secret";

/// How long a reply that must come is waited for.
pub const REPLY_WAIT: Duration = Duration::from_secs(30);

/// A `devflow __ask` that sends its Jev requests to `fake`, past its handshake.
pub fn client_for(fixture: &AskFixture, fake: &FakeJev) -> AskClient {
    client_at(fixture, fake.url())
}

/// [`client_for`] with the Jev endpoint at `url`.
pub fn client_at(fixture: &AskFixture, url: String) -> AskClient {
    let mut client = AskClient::spawn_with(
        fixture,
        AskOverrides {
            env: vec![
                ("TYPESAFE_BASE_URL".to_string(), url),
                ("TYPESAFE_API_KEY".to_string(), TEST_KEY.to_string()),
            ],
            ..AskOverrides::default()
        },
    );
    client.handshake();
    client
}

/// A fake Jev reply as `DEFAULT_MODEL` picking `a` at `accept` / `top`.
pub fn scoring_a(accept: f64, top: f64) -> FakeReply {
    FakeReply::json(jev_answer(
        DEFAULT_MODEL,
        accept,
        "a",
        &[("a", top), ("b", 1.0 - top)],
    ))
}

/// A fake Jev reply as `DEFAULT_MODEL` scoring a question's impact at 0.1,
/// under the 0.5 default, so a question Jev would decide is decided.
pub fn routine_impact() -> FakeReply {
    FakeReply::json(jev_impact_answer(DEFAULT_MODEL, 0.1))
}

/// Ask a `kind` question offering `options` under call `id`.
pub fn ask(client: &mut AskClient, id: u64, kind: &str, question: &str, options: &[&str]) {
    ask_recommending(client, id, kind, question, options, None);
}

/// [`ask`] with `recommended` set when given.
pub fn ask_recommending(
    client: &mut AskClient,
    id: u64,
    kind: &str,
    question: &str,
    options: &[&str],
    recommended: Option<&str>,
) {
    let options: Vec<Value> = options
        .iter()
        .map(|option| json!({ "id": option, "label": option }))
        .collect();
    let mut arguments = json!({ "question": question, "options": options, "kind": kind });
    if let Some(recommended) = recommended {
        arguments["recommended"] = json!(recommended);
    }
    client.request(
        id,
        "tools/call",
        json!({ "name": "devflow_ask", "arguments": arguments }),
    );
}

/// The `structuredContent` of the reply to `id`, waiting for it.
pub fn answered(client: &AskClient, id: u64) -> Value {
    let reply = client.reply(id, REPLY_WAIT).expect("the call replies");
    assert_ne!(reply["result"]["isError"], true, "{reply}");
    reply["result"]["structuredContent"].clone()
}

/// Answer the gate `gate_id` with `option` as the operator.
pub fn answer_gate(fixture: &AskFixture, gate_id: &str, option: &str) {
    let output = fixture
        .devflow()
        .args([
            "gate",
            "answer",
            "1",
            "--gate-id",
            gate_id,
            "--option",
            option,
        ])
        .output()
        .expect("run devflow gate answer");
    let line = super::the_still_running_line(&output, "1");
    assert!(
        !line.contains(gate_id),
        "the answering call reported the question it answered ({gate_id}): {line}"
    );
}

/// Run `devflow <args>` in `fixture` as the operator; it must succeed.
pub fn devflow_as_operator(fixture: &AskFixture, args: &[&str]) {
    let output = fixture
        .devflow()
        .args(args)
        .env_remove("DEVFLOW_ANSWERED_BY")
        .output()
        .expect("run devflow");
    assert!(
        output.status.success(),
        "devflow {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Append `events` to the project's event log.
pub fn append_events(root: &Path, events: &[Value]) {
    let path = devflow_core::events::events_path(root);
    std::fs::create_dir_all(path.parent().expect("the log has a directory"))
        .expect("create .devflow");
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    for event in events {
        text.push_str(&format!("{event}\n"));
    }
    std::fs::write(&path, text).expect("write the event log");
}

/// The phase the seeded labels belong to: not the fixture's.
pub const SEEDED_PHASE: u32 = 54;

/// `count` labels of another phase: `decision` questions scored by
/// `DEFAULT_MODEL` at accept 0.99 / top 0.99 for `a`, each answered `a` by
/// the operator.
pub fn seed_labels(root: &Path, count: usize) {
    let events: Vec<Value> = (0..count)
        .flat_map(|n| {
            let qid = format!("{:016x}", 0x00ca_1b00 + n);
            let ts = 1_000 + 10 * n as u64;
            [
                json!({
                    "v": 1, "ts": ts, "phase": SEEDED_PHASE, "event": "question_asked",
                    "stage": "plan", "question_id": qid, "gate_id": format!("g-{qid}"),
                    "kind": "decision", "question": "Pick a budget",
                    "options": [{"id": "a", "label": "Thirty seconds"},
                                {"id": "b", "label": "Sixty seconds"}],
                    "context": null, "recommended": "a", "run_started_at": 1,
                    "auto_answer": {
                        "outcome": "escalated", "reason": "top_probability_below_threshold",
                        "pre_check": 0.99, "top_option": "a", "top_probability": 0.99,
                        "model": DEFAULT_MODEL,
                    },
                }),
                json!({
                    "v": 1, "ts": ts + 1, "phase": SEEDED_PHASE, "event": "question_answered",
                    "stage": "plan", "question_id": qid, "gate_id": format!("g-{qid}"),
                    "answer": {"option_id": "a"}, "policy": "operator_via_gate",
                    "answered_by": "op",
                }),
            ]
        })
        .collect();
    append_events(root, &events);
}

/// The proposal id the history fixtures use.
pub const PROPOSAL_ID: &str = "a1b2c3d4e5f60718";

/// An `escalate_all` proposal line for `DEFAULT_MODEL`.
pub fn escalate_all_line() -> Value {
    json!({
        "v": 1, "record": "proposal", "proposal_id": PROPOSAL_ID, "ts": 1,
        "model": DEFAULT_MODEL, "labels_total": 20, "window_labels": 20,
        "last_label": "20:q20", "outcome": "escalate_all",
        "pre_check_threshold": null, "threshold": null,
        "rule_pre_check": {"choice": "none_qualifies"},
        "rule_option": {"choice": "not_computed"},
        "proposed_pre_check": null, "proposed_option": null,
        "bounded_by": [], "in_force_threshold": 0.92,
        "in_force_pre_check_threshold": 0.37,
        "explicit_threshold": null, "explicit_pre_check_threshold": null,
    })
}

/// The operator's approval of [`PROPOSAL_ID`], in the Plan 08 format.
pub fn approval_line() -> Value {
    json!({"v": 1, "record": "approval", "proposal_id": PROPOSAL_ID,
           "ts": 2, "approved_by": "op"})
}

/// Write `lines` as the project's `.devflow/calibration.jsonl`.
pub fn write_history(root: &Path, lines: &[Value]) {
    let path = devflow_core::calibration::calibration_path(root);
    std::fs::create_dir_all(path.parent().expect("the history has a directory"))
        .expect("create .devflow");
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(path, text).expect("write the calibration history");
}
