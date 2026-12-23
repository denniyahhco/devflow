# Proposals: stage monitoring and PR review automation (2026-12-23)

Status: proposed to the operator, not built. Facts marked "checked" were read from the source, docs or GitHub settings that day.

## Facts

- (checked) `devflow wait --phase N --for S` (S 1-600) only reads. Exit 0 = stop point, 1 = failure, 75 = still running.
- (checked) `DEVFLOW_GATE_NOTIFY_CMD` runs once at each stop point, from the runner's environment only, bounded at 30 s. It is not set in the live Phase 55.2 runner.
- (checked) `[review]` in devflow.toml runs a review command after a passing Validate, loops blocking findings back to Quick, and caps the rounds. No table is configured here.
- (checked) develop's rulesets: 5 required status checks, strict; 0 required approvals; merge or squash. Auto-merge is enabled. The repository is public. A required org workflow, merge-guard, runs on pull_request; organization admins bypass that ruleset always.
- (checked) merge-guard (merge-guard.yml beside this file) passes when any one commit in the PR has a refs/notes/external-review note.
- (observed) A harness session was reset during a run and its background watch died. The runner was not affected.
- (observed) An external reviewer rated as BLOCKER a finding the operator had already rejected in an earlier round.

## A. Monitoring a dispatched stage

1. Notify hook, so a stop is never missed: set DEVFLOW_GATE_NOTIFY_CMD wherever start or resume is launched, sending to a private channel, since the message holds gate text.
2. A script plus skill, so the agent acts: after start, loop on `devflow wait --for 600` in the background and wake the agent only when the exit code is not 75. Then report the gate, its evidence and a recommendation.
3. Written rules for who answers: a reverify_needed gate (stale verification report) = the agent, automatically; material questions, test gates and accepting a gap = the operator; final sign-off = the operator.
4. DevFlow change: supervise mode takes the reverify_needed route without a gate, as auto mode does.

## B. Automated PR review and approval

1. Before the PR: configure DevFlow's `[review]` loop with a wrapper that runs the external reviewers.
2. On the PR: a judge model from another family than the code's author reads the diff, the phase decisions and earlier rejected findings, and must give evidence for each blocker.
3. The verdict is a required status check, not an approval: bound to the head commit, so a new push needs a new verdict; an error, timeout or unparsable answer fails.
4. GitHub auto-merge completes the merge. The operator keeps releases, CI workflows, public API changes and the review rules themselves.
5. Security: PR text is untrusted. The workflow lives outside the PR's control, runs no PR code, and gives the model no write access. A separate step publishes the verdict.
6. Fix first: merge-guard should require that the reviewed commit covers all later non-.planning changes, and should read the verdict, not only that a review happened.
7. Choose the judge by replaying past PRs with known defects and comparing defects caught with false alarms. Run it as advisory for a few PRs before making it required.

## Order

Notify hook and watch skill, then the merge-guard fix, then [review], then the PR judge.
