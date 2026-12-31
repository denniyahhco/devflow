/// A stopped reviewer with a fresh Validate PASS resumes from the round.
/// A new commit after the stop invalidates that evidence and relaunches Validate.
#[test]
fn a_resume_after_a_stop_mid_review_reruns_the_round_without_relaunching_validate() {
    use crate::test_support::{gsd_says, validate_evidence, write_review_config};
    use devflow_core::gsd_reader::GsdStatus;

    const NAME: &str = "pipeline_launch::tests::a_resume_after_a_stop_mid_review_reruns_the_round_without_relaunching_validate";
    if !devflow_core::test_support::in_child_test(NAME) {
        let path_dir = agent_free_dir_with_agent_stub("codex");
        let output = crate::test_support::run_hermetic_test_in_child(NAME, path_dir.path(), &[]);
        devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
        return;
    }
    for head_advanced in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let phase = PhaseId::new(5602);
        let _gsd = validate_evidence(root, phase, &[gsd_says(GsdStatus::Passed); 12]);
        let stub_dir = tempfile::tempdir().unwrap();
        let stub = stub_dir.path().join("review");
        let calls = stub_dir.path().join("calls");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$DEVFLOW_REVIEW_ROUND\" >> '{}'\nprintf '# Review\\n' > \"$DEVFLOW_REVIEW_DIR/report.md\"\nprintf '%s\\n' '{{\"blocking\":false,\"lanes\":[{{\"name\":\"codex\",\"outcome\":\"clean\"}},{{\"name\":\"antigravity\",\"outcome\":\"clean\"}}],\"report\":\"report.md\"}}' > \"$DEVFLOW_REVIEW_RESULT\"\n",
            calls.display()
        );
        devflow_core::test_support::write_executable(&stub, &script);
        write_review_config(
            root,
            &format!("command = [{:?}]\n", stub.display().to_string()),
        );
        let mut state = State::new(phase, AgentKind::Codex, Mode::Auto, root.to_path_buf());
        state.stage = Stage::Validate;
        state.verification_baseline_captured = true;
        state.review_running = true;
        state.review_required = true;
        state.stopped = true;
        state.stop_reason = Some(ADVANCE_STOP_REASON.to_string());
        state.base_branch = Some(
            git_stdout(root, &["rev-parse", "--abbrev-ref", "HEAD"])
                .trim()
                .to_string(),
        );
        state.validate_pass_head =
            Some(git_stdout(root, &["rev-parse", "HEAD"]).trim().to_string());
        workflow::save_state(&state).unwrap();
        if head_advanced {
            git_stdout(
                root,
                &[
                    "commit",
                    "--allow-empty",
                    "-qm",
                    "Change after review stopped",
                ],
            );
        }

        resume_loaded(root, phase, state, None, vec![], false, false).unwrap();
        let mut reloaded = workflow::load_state(root, phase).unwrap();
        assert!(!reloaded.stopped);
        LAUNCH_PROBE.set(Some(Vec::new()));
        let result = runner_first_step(&mut reloaded);
        let launches = LAUNCH_PROBE.take().unwrap();
        let started = events_named(root, "review_started");
        let saved = workflow::load_state(root, phase).unwrap();
        if head_advanced {
            assert_eq!(launches, [(Stage::Validate, AgentKind::Codex)]);
            assert!(started.is_empty());
            assert!(!calls.exists());
            assert!(!saved.review_running);
        } else {
            assert!(
                launches.is_empty(),
                "resume relaunched Validate: {launches:?}"
            );
            assert!(result.unwrap().is_none());
            assert_eq!(std::fs::read_to_string(calls).unwrap(), "1\n");
            assert_eq!(started.len(), 1);
            assert_eq!(started[0]["round"], 1);
            assert_eq!(events_named(root, "workflow_finished").len(), 1);
            assert!(saved.finished);
        }
    }
}
