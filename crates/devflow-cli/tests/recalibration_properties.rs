//! Property tests of the recalibration trigger (Phase 55.2 D-07): a threshold read back
//! from the event log is the one that was configured, a changed one is not, and a question
//! asked under a `devflow.toml` error changes none (#630).

use devflow_core::auto_answer::AutoAnswerConfig;
use devflow_core::recalibration::trigger_window;
use proptest::option;
use proptest::prelude::*;
use serde_json::{Value, json};

/// The event log of two tests Jev missed under these thresholds, through the text a log
/// is written as and read from.
fn two_misses(threshold: f64, pre_check_threshold: f64) -> Vec<Value> {
    let config = AutoAnswerConfig::with_thresholds(Some(threshold), Some(pre_check_threshold));
    ["q1", "q2"]
        .into_iter()
        .flat_map(|question_id| {
            [
                json!({
                    "phase": 54, "event": "question_asked", "question_id": question_id,
                    "auto_answer": {
                        "outcome": "audit", "top_option": "a", "model": config.model,
                        "threshold": threshold, "pre_check_threshold": pre_check_threshold,
                        "impact_threshold": 0.5,
                    },
                }),
                json!({
                    "phase": 54, "event": "question_answered", "question_id": question_id,
                    "answer": {"option_id": "b"}, "answered_by": "op",
                }),
            ]
        })
        .map(|event| serde_json::from_str(&event.to_string()).expect("an event is JSON"))
        .collect()
}

/// Whether two misses under `logged` trip the trigger under `configured`, each an option
/// and a pre-check threshold.
fn trips(logged: (f64, f64), configured: (f64, f64)) -> bool {
    let config = AutoAnswerConfig::with_thresholds(Some(configured.0), Some(configured.1));
    trigger_window(&two_misses(logged.0, logged.1), &config, None).tripped()
}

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

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// Whatever the thresholds, two misses under them trip the trigger.
    #[test]
    fn unchanged_thresholds_always_trip(thresholds in (0.0..=1.0f64, 0.0..=1.0f64)) {
        prop_assert!(trips(thresholds, thresholds), "{thresholds:?}");
    }

    /// Either threshold moved by a millionth or more starts the count again.
    #[test]
    fn a_changed_threshold_never_trips(
        (kept, from, to) in (0.0..=1.0f64, 0.0..=1.0f64, 0.0..=1.0f64)
            .prop_filter("a change", |(_, from, to)| (from - to).abs() >= 1e-6),
    ) {
        prop_assert!(!trips((from, kept), (to, kept)), "option {from} to {to}");
        prop_assert!(!trips((kept, from), (kept, to)), "pre-check {from} to {to}");
    }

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
}
