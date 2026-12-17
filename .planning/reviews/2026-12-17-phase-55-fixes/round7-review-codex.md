## CONFIRMED

1. **History still credits a failed or superseded timer with a relaunch.** With a `gate_fired` followed by `rate_limit_timer_fired` with `outcome: "failed"`, the rebuilt CLI printed `relaunched by the rate-limit timer` while the gate was still open. It printed the same line for `operator_answered_first` followed by an operator abort. The round 7 filter covers the launch label, but `resolution()` still uses either timer event to end the wait and assign credit. Use the claimed answer for attribution when present. In the timer-only fallback, count only `answered` or a legacy event without an outcome. [history_view.rs:591](crates/devflow-cli/src/history_view.rs:591) · [history_view.rs:625](crates/devflow-cli/src/history_view.rs:625)

2. **Item 2 erases the distinction between a denial with an unknown reset and a utilization stop.** The existing Codex scenario produces a real quota denial with `the denial carried no reset time`. I fed that context and an operator relaunch through the rebuilt CLI. It printed `gate: usage limit` and `relaunch after usage limit`, the same two labels as the utilization control. Both renderers infer the cause from whether a reset parsed. Record the cause separately from the reset and recognize the generated denial context in older logs. [history_view.rs:395](crates/devflow-cli/src/history_view.rs:395) · [history_view.rs:579](crates/devflow-cli/src/history_view.rs:579) · [failover_e2e.rs:2008](crates/devflow-cli/tests/failover_e2e.rs:2008)

3. **The named positive control never exercises the timer fallback.** Its `gate_resolved` event takes the earlier relaunch branch, and its assertions inspect the gate line only. Deleting the timer-only fallback would leave both that control and the new failed-timer test green. Use one timer-only fixture with an exact launch-label assertion for `answered`, a missing outcome, `failed`, and `operator_answered_first`. I verified the first two produce `relaunch after rate limit` through the CLI. [history_view.rs:570](crates/devflow-cli/src/history_view.rs:570) · [history_view.rs:1193](crates/devflow-cli/src/history_view.rs:1193) · [history_view.rs:1224](crates/devflow-cli/src/history_view.rs:1224)

4. **The marker-order test silently loses coverage when the process can read mode-000 files.** At UID 1000, moving the marker check below the read made the test fail in a scratch harness using the extracted archive functions. If the permission probe succeeds, the test skips both ordering assertions. The directory case still passes after reordering because the regular-file guard returns first. Use a deterministic read failure and assert zero read calls with the marker present and one without it. [agent_result.rs:3741](crates/devflow-core/src/agent_result.rs:3741) · [agent_result.rs:9107](crates/devflow-core/src/agent_result.rs:9107) · [agent_result.rs:9150](crates/devflow-core/src/agent_result.rs:9150)

5. **The archive test allows the symlink guard to regress.** In the same scratch harness, replacing `symlink_metadata` with `metadata` left the existing test green. A fixture with a capture symlink to a regular file containing a denial passed with the current helper and wrote an archive with the mutation. Exercise that fixture independently through stage-end and rollover, with the regular target passed directly as the positive control. [agent_result.rs:3779](crates/devflow-core/src/agent_result.rs:3779) · [agent_result.rs:9102](crates/devflow-core/src/agent_result.rs:9102)

## SUSPECTED

None.

## RESIDUAL RISKS

No additional residual risks identified. The two round 7 tests passed locally. Privileged and non-Linux runs remain unverified.
