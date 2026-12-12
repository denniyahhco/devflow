//! `devflow history`'s readable view (#500, D-16, D-33).
//!
//! Stand-in: prints today's timeline lines unchanged.

use devflow_core::history::{self, AttemptTimeline};
use std::path::PathBuf;

/// The history of `timeline` as printed lines.
pub(crate) fn render_history(
    timeline: &AttemptTimeline,
    _attempts: &[PathBuf],
    _verbose: bool,
    _tz_offset_secs: i32,
    _colour: bool,
) -> Vec<String> {
    history::render_timeline(timeline)
        .lines()
        .map(String::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::history::AttemptEntry;
    use devflow_core::phase_id::PhaseId;

    /// 2026-12-09 00:00 UTC.
    const DAY: i64 = 1_796_774_400;

    /// A timeline of phase 7 holding `events`, each given the envelope.
    fn timeline(events: &[serde_json::Value]) -> AttemptTimeline {
        let entries = events
            .iter()
            .map(|event| {
                let mut event = event.clone();
                event["v"] = 1.into();
                event["phase"] = 7.into();
                AttemptEntry {
                    timestamp: event["ts"].as_u64().unwrap(),
                    event: Some(event),
                    capture_files: Vec::new(),
                    review_files: Vec::new(),
                }
            })
            .collect();
        AttemptTimeline {
            phase: PhaseId::new(7),
            entries,
        }
    }

    fn render(events: &[serde_json::Value], offset: i32) -> Vec<String> {
        render_history(&timeline(events), &[], false, offset, false)
    }

    fn launched(ts: i64, stage: &str) -> serde_json::Value {
        serde_json::json!({"ts": ts, "event": "stage_launched", "stage": stage,
            "agent": "claude", "launch": "stream", "runner_pid": 1})
    }

    fn started(ts: i64) -> serde_json::Value {
        serde_json::json!({"ts": ts, "event": "workflow_started", "agent": "claude",
            "mode": "supervise"})
    }

    /// A question gate `gate` fired at `ts` with its question `question`, answered
    /// by the operator `waited` seconds later.
    fn question_gate(
        ts: i64,
        stage: &str,
        gate: &str,
        question: &str,
        waited: i64,
    ) -> Vec<serde_json::Value> {
        vec![
            serde_json::json!({"ts": ts, "event": "gate_fired", "stage": stage,
                "unexpected": false, "context": "How should X be handled?",
                "gate_kind": "question", "gate_id": gate}),
            serde_json::json!({"ts": ts, "event": "question_asked", "stage": stage,
                "question_id": question, "gate_id": gate, "kind": "decision",
                "question": "How should X be handled?",
                "options": [{"id": "n", "label": "Narrow"}, {"id": "w", "label": "Widen"}],
                "recommended": "w"}),
            serde_json::json!({"ts": ts + waited, "event": "question_answered",
                "stage": stage, "question_id": question, "gate_id": gate,
                "answer": {"option_id": "n"}, "policy": "operator_via_gate",
                "answered_by": "denniyahh"}),
            serde_json::json!({"ts": ts + waited, "event": "gate_claimed_answer_removed",
                "stage": stage, "gate_id": gate, "approved": true, "note": null,
                "responded_by": "denniyahh"}),
        ]
    }

    /// An auto-answered question at `ts`: Jev chose `a` at 96%, needing 92%.
    fn jev_question(ts: i64, stage: &str, question: &str) -> Vec<serde_json::Value> {
        vec![
            serde_json::json!({"ts": ts, "event": "question_asked", "stage": stage,
                "question_id": question, "kind": "decision", "question": "Stay additive?",
                "options": [{"id": "a", "label": "Stay additive"}, {"id": "b", "label": "Break"}],
                "recommended": "a",
                "auto_answer": {"outcome": "decided", "top_option": "a",
                    "top_probability": 0.96, "threshold": 0.92}}),
            serde_json::json!({"ts": ts, "event": "question_answered", "stage": stage,
                "question_id": question, "answer": {"option_id": "a"},
                "policy": "auto_answer", "answered_by": "auto:jev"}),
        ]
    }

    fn finished(ts: i64, stage: &str) -> serde_json::Value {
        serde_json::json!({"ts": ts, "event": "workflow_finished", "reason": "stopped_at",
            "stage": stage})
    }

    #[test]
    fn events_group_under_a_stage_header() {
        let mut events = vec![started(DAY), launched(DAY + 10, "plan")];
        events.extend(jev_question(DAY + 70, "plan", "q1"));
        events.extend(question_gate(DAY + 600, "plan", "g1", "q2", 1860));
        events.push(finished(DAY + 3610, "plan"));
        events.push(launched(DAY + 7210, "plan"));
        events.push(finished(DAY + 9010, "plan"));
        let lines = render(&events, 0);
        let header = "Plan — 2 launches, 1 h 30 m, 2 questions (1 Jev, 1 to you)";
        let at = lines
            .iter()
            .position(|line| line == header)
            .unwrap_or_else(|| panic!("no stage header {header:?}:\n{}", lines.join("\n")));
        let first_launch = lines
            .iter()
            .position(|line| line.contains("launched:"))
            .unwrap_or_else(|| panic!("no launch line:\n{}", lines.join("\n")));
        assert!(
            at < first_launch,
            "the header comes first:\n{}",
            lines.join("\n")
        );
    }

    #[test]
    fn a_rate_limit_gate_fired_line_names_its_cause() {
        let gate_at = DAY + 3600;
        let events = vec![
            started(DAY),
            launched(DAY + 10, "code"),
            serde_json::json!({"ts": gate_at, "event": "gate_fired", "stage": "code",
                "unexpected": true, "gate_kind": "rate_limit", "gate_id": "g9",
                "context": "[never-silent] Answers — approve: relaunches the code stage now; \
                    abort: ends the run. stage code failed: rate limited with no usable \
                    fallback; the limit resets at 2026-12-09 03:20 UTC, in 2 h 20 m."}),
            serde_json::json!({"ts": gate_at + 8460, "event": "rate_limit_timer_fired",
                "stage": "code", "gate_id": "g9", "outcome": "answered"}),
            serde_json::json!({"ts": gate_at + 8460, "event": "gate_resolved",
                "stage": "code", "gate_id": "g9", "gate_kind": "rate_limit",
                "approved": true, "action": "relaunch",
                "responded_by": "devflow-rate-limit-timer", "route": "relaunch_now"}),
            launched(gate_at + 8460, "code"),
        ];
        let lines = render(&events, 0);
        let text = lines.join("\n");
        assert!(
            lines
                .iter()
                .any(|line| line.contains("gate: rate limited, resets 03:20")),
            "the gate line names the rate limit and its reset:\n{text}"
        );
        assert!(
            !text.contains("gate_fired"),
            "no bare gate_fired line:\n{text}"
        );
    }

    #[test]
    fn times_are_local_clock_with_durations() {
        let launch_at = DAY + 72 * 60; // 01:12 UTC
        let mut events = vec![started(launch_at - 5), launched(launch_at, "plan")];
        events.extend(question_gate(launch_at + 600, "plan", "g1", "q1", 31 * 60));
        let lines = render(&events, 3600);
        let text = lines.join("\n");
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("  02:12  launched: Plan")),
            "01:12 UTC shows as 02:12 at +01:00:\n{text}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("gate: question for you (waited 31 m)")),
            "the gate line says how long it waited:\n{text}"
        );
        assert!(!text.contains("17967"), "no epoch seconds:\n{text}");
    }
}
