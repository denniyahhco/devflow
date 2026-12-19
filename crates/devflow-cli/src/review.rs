//! The external review round before a run finishes (Phase 55.1, issue #289).

#[cfg(test)]
mod tests {
    use super::*;
    use devflow_core::mode::Mode;
    use devflow_core::phase_id::PhaseId;
    use devflow_core::state::{AgentKind, State};
    use std::path::Path;

    fn state_at(root: &Path) -> State {
        State::new(
            PhaseId::new(7),
            AgentKind::Claude,
            Mode::Auto,
            root.to_path_buf(),
        )
    }

    fn configured() -> ReviewConfig {
        ReviewConfig {
            command: vec!["x".to_string()],
            reviewers: Vec::new(),
            min_lanes: DEFAULT_MIN_LANES,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            rounds: DEFAULT_ROUNDS,
        }
    }

    /// A state whose last valid round reviewed `head` with `blocking`, after
    /// `reports` recorded rounds.
    fn reviewed(root: &Path, head: &str, blocking: bool, reports: usize) -> State {
        let mut state = state_at(root);
        state.review_head = Some(head.to_string());
        state.review_blocking = Some(blocking);
        state.review_reports = (1..=reports)
            .map(|round| format!(".devflow/reviews/phase-07/round-{round}/report.md"))
            .collect();
        state
    }

    fn fact(state: &State, root: &Path, head: &str) -> ReviewFact {
        let config = configured();
        fact_from(Ok(Some(&config)), state, root, Ok(head), &[])
    }

    #[test]
    fn parse_result_accepts_the_d04_shape() {
        let dir = tempfile::tempdir().unwrap();
        let round_dir = dir.path().join("round-1");
        std::fs::create_dir_all(&round_dir).unwrap();
        std::fs::write(round_dir.join("report.md"), "# review\n").unwrap();
        let result_path = round_dir.join("result.json");
        let lanes = r#"[
            {"name": "codex", "outcome": "findings", "citations": 4},
            {"name": "antigravity", "outcome": "clean"},
            {"name": "pi", "outcome": "dropped", "reason": "timed out"}
        ]"#;
        std::fs::write(
            &result_path,
            format!(r#"{{"blocking": true, "lanes": {lanes}, "report": "report.md"}}"#),
        )
        .unwrap();
        let result = parse_result(&result_path, &round_dir, 2).expect("the D-04 shape parses");
        assert!(result.blocking);
        assert_eq!(result.report, round_dir.join("report.md"));
        assert_eq!(result.lanes.len(), 3);
        assert_eq!(result.lanes[0].name, "codex");
        assert_eq!(result.lanes[0].outcome, LaneOutcome::Findings);
        assert_eq!(result.lanes[0].citations, Some(4));
        assert_eq!(result.lanes[0].reason, None);
        assert_eq!(result.lanes[1].outcome, LaneOutcome::Clean);
        assert_eq!(result.lanes[2].outcome, LaneOutcome::Dropped);
        assert_eq!(result.lanes[2].reason.as_deref(), Some("timed out"));
        assert!(
            result.blocking_findings.is_empty(),
            "no array, no titles: {result:?}"
        );

        std::fs::write(
            &result_path,
            format!(
                r#"{{"blocking": true, "lanes": {lanes}, "report": "report.md",
                    "blocking_findings": ["the cap is off by one", "a stop leaks the group"]}}"#
            ),
        )
        .unwrap();
        let result = parse_result(&result_path, &round_dir, 2).expect("the titles parse");
        assert_eq!(
            result.blocking_findings,
            vec![
                "the cap is off by one".to_string(),
                "a stop leaks the group".to_string()
            ]
        );
    }

    #[test]
    fn no_command_key_means_not_configured() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let state = state_at(root);
        let not_configured = |shape: &str| {
            let config = review_config(root);
            assert!(matches!(config, Ok(None)), "{shape}: {config:?}");
            assert_eq!(
                fact_from(Ok(None), &state, root, Ok("head"), &[]),
                ReviewFact::NotConfigured,
                "{shape}"
            );
        };
        not_configured("no devflow.toml");
        std::fs::write(root.join("devflow.toml"), "rotate_at_utilization = 0.5\n").unwrap();
        not_configured("no [review] table");
        std::fs::write(
            root.join("devflow.toml"),
            "[review]\nreviewers = [\"codex\"]\n",
        )
        .unwrap();
        not_configured("a [review] table without command");

        std::fs::write(root.join("devflow.toml"), "[review]\ncommand = [\"x\"]\n").unwrap();
        let config = review_config(root)
            .expect("the table parses")
            .expect("a command key configures the review");
        assert_eq!(config.command, vec!["x".to_string()]);
        assert_eq!(config.min_lanes, 2);
        assert_eq!(config.timeout_secs, 2700);
        assert_eq!(config.rounds, 3);
        assert!(config.reviewers.is_empty());
    }

    #[test]
    fn a_required_review_with_no_command_is_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut required = state_at(root);
        required.review_required = true;
        let optional = state_at(root);
        let shapes: [(&str, Option<&str>); 3] = [
            ("no devflow.toml", None),
            ("no [review] table", Some("rotate_at_utilization = 0.5\n")),
            (
                "a [review] table without command",
                Some("[review]\nreviewers = [\"codex\"]\n"),
            ),
        ];
        for (shape, contents) in shapes {
            match contents {
                Some(contents) => std::fs::write(root.join("devflow.toml"), contents).unwrap(),
                None => {
                    let _ = std::fs::remove_file(root.join("devflow.toml"));
                }
            }
            let config = review_config(root);
            assert!(matches!(config, Ok(None)), "{shape}: {config:?}");
            match fact_from(Ok(None), &required, root, Ok("head"), &[]) {
                ReviewFact::Failed {
                    failure: ReviewFailure::Config(detail),
                    ..
                } => assert!(
                    detail.contains("[review] command") && detail.contains("requires a review"),
                    "{shape}: the detail names the key and the requirement: {detail}"
                ),
                other => panic!("{shape}: a required review with no command fails: {other:?}"),
            }
            // Control: the same shape without the flag is no review at all.
            assert_eq!(
                fact_from(Ok(None), &optional, root, Ok("head"), &[]),
                ReviewFact::NotConfigured,
                "control, {shape}"
            );
        }

        std::fs::write(root.join("devflow.toml"), "[review\ncommand = 1\n").unwrap();
        let error = review_config(root).expect_err("an unparsable file is refused");
        assert!(error.starts_with("devflow.toml:"), "{error}");
        for state in [&required, &optional] {
            assert!(
                matches!(
                    fact_from(Err(&error), state, root, Ok("head"), &[]),
                    ReviewFact::Failed {
                        failure: ReviewFailure::Config(_),
                        ..
                    }
                ),
                "an invalid config fails whether or not a review is required"
            );
        }
    }

    #[test]
    fn a_fix_pass_makes_the_review_due_on_the_same_head() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut state = reviewed(root, "head-a", true, 1);
        assert!(
            matches!(
                fact(&state, root, "head-a"),
                ReviewFact::BlockingUnderCap(_)
            ),
            "{:?}",
            fact(&state, root, "head-a")
        );
        state.review_fix_pending = true;
        assert_eq!(fact(&state, root, "head-a"), ReviewFact::Due);
        state.review_fix_pending = false;
        assert_eq!(fact(&state, root, "head-b"), ReviewFact::Due);
    }

    #[test]
    fn blocking_one_round_below_and_at_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let below = reviewed(root, "h", true, 2);
        match fact(&below, root, "h") {
            ReviewFact::BlockingUnderCap(summary) => {
                assert_eq!((summary.round, summary.cap), (2, 3));
                assert_eq!(
                    summary.report_path,
                    root.join(".devflow/reviews/phase-07/round-2/report.md")
                );
            }
            other => panic!("2 rounds of 3 is under the cap: {other:?}"),
        }
        let at = reviewed(root, "h", true, 3);
        assert!(
            matches!(fact(&at, root, "h"), ReviewFact::BlockingAtCap(_)),
            "3 rounds of 3 is at the cap"
        );
        let mut one = reviewed(root, "h", true, 1);
        one.review_round_cap = Some(1);
        assert!(
            matches!(fact(&one, root, "h"), ReviewFact::BlockingAtCap(_)),
            "a cap of 1 makes the first blocking round the last"
        );
        for reports in [1, 3, 5] {
            assert!(
                matches!(
                    fact(&reviewed(root, "h", false, reports), root, "h"),
                    ReviewFact::Clean(_)
                ),
                "a clean result is clean after {reports} rounds"
            );
        }
    }
}
