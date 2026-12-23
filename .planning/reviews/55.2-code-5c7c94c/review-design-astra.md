# Design review

**Do not delegate `reverify_needed` approval under the current implementation. Do not give the PR judge merge authority while coding agents retain the operator’s bypass privileges.** Both proposals have an authorization problem that better prompting cannot solve.

I inspected the supplied snapshot and workflow offline. I did not run DevFlow, contact GitHub, or modify files. Live rulesets, token permissions, installed versions and runner configuration remain unverified. GitHub-specific enforcement recommendations below require validation against the live configuration before rollout.

## A. Monitoring a dispatched stage

### A1 — MAJOR — Automatic reverify approval can become final approval

> “a reverify_needed gate (stale verification report) = the agent, automatically” — `.review/proposals.md:19`

**Evidence:** `crates/devflow-cli/src/pipeline_outcomes.rs:13397–13453` contains an explicit regression test for precisely this distinction.

| Status when gate opens | Status when approval is processed | Result |
|---|---|---|
| Stale | Stale | Relaunch Code for re-verification |
| Stale | Passed, with valid PASS on clean HEAD | Finish the run, absent another required review |

The approval follows the **fresh evidence**, not the original gate label. Even supplying the correct gate ID does not restrict the resulting transition.

The proposal delegates an action that can exercise authority explicitly reserved for the operator.

**Change:** Never use generic `gate approve` for automatic re-verification. If automation is necessary, implement a narrowly scoped internal transition that can only launch re-verification. Any changed evidence returns control to the normal supervise decision path.

### A2 — MAJOR — Re-verification is a coding operation

> “supervise mode takes the reverify_needed route without a gate, as auto mode does.” — `.review/proposals.md:20`

**Evidence:**

- `OPERATIONS.md:1066–1078` describes relaunching `/gsd-execute-phase N`, followed by another Validate.
- `crates/devflow-cli/src/pipeline_outcomes.rs:853–859` maps both `stale` and `missing` to this gate, including when the Validate agent failed.
- `OPERATIONS.md:1078–1084,1092–1095` describes repeated failure accounting and caps.

This is an agent execution with the capabilities of Code. The prompt asks it to rerun the verifier. Nothing in that request guarantees it will limit itself to verification.

A missing report, a stale report following legitimate changes, and a failing validator with missing evidence deserve different treatment.

**Change:** Keep the supervise gate by default. Consider an opt-in, single automatic retry only for stale evidence following a successful Validate agent result. Preserve failure accounting, the clean-tree check, existing caps and final human approval. Escalate missing evidence, failed validation and repeated staleness.

### A3 — MAJOR — Notification delivery is best effort

> “Notify hook, so a stop is never missed” — `.review/proposals.md:17`

> “runs once at each stop point, from the runner's environment only, bounded at 30 s.” — `.review/proposals.md:8`

**Evidence:**

- `OPERATIONS.md:1340–1343` explicitly excludes dead runners and sufficiently short-lived questions.
- `OPERATIONS.md:1354–1363` documents cancellation and two-second limits for stop and failed resume notifications.
- `OPERATIONS.md:1372–1381` documents the failed-resume exception and loss of configuration on resume.
- `crates/devflow-cli/src/pipeline_gate.rs:572–576,1255–1259` records `notify_fired` after invoking the hook.

The event establishes an invocation path. It does not establish that a private channel received or displayed the message.

**Failure scenarios:** Network outage, notification service failure, cancellation during delivery, runner death, or delivery followed by a timeout and duplicate retry.

**Change:** Treat notifications as hints. Make persistent DevFlow state authoritative. Reconcile outstanding runs independently of notification delivery. Send minimal metadata, and retrieve the actual gate locally.

### A4 — MAJOR — The watcher reproduces the observed failure

> “after start, loop on `devflow wait --for 600` in the background” — `.review/proposals.md:18`

The motivating incident already establishes that the harness can destroy a background watcher.

**Evidence:**

- `.review/proposals.md:12` records that incident.
- `OPERATIONS.md:40–44` documents the detached systemd runner and read-only wait behavior.
- `crates/devflow-cli/src/wait.rs:594–614` distinguishes terminal state, live execution and runner death.

A harness-owned watcher remains dependent on the harness. When it disappears, a subsequently dead runner cannot notify anyone.

**Change:** Run the observer under the systemd user manager, independently of the coding harness. Reconcile on observer startup and harness reattachment. A single periodic observer covering active runs may be sufficient for one operator.

Avoid introducing another persistent database. DevFlow already persists the relevant state.

### A5 — MAJOR — Waiting and answering need separate ownership

> “Written rules for who answers” — `.review/proposals.md:19`

**Evidence:**

- `OPERATIONS.md:49–54` documents optional gate IDs and cooperative agent attribution.
- `crates/devflow-core/src/gates.rs:1068–1109,3172–3220` implements response arbitration and tests competing answers.
- `devflow.toml:15–35` already enables automatic question answering and a standing answer.
- `OPERATIONS.md:201–216` describes the existing material-impact classifier.

DevFlow already handles competing responses. That protects against two answers being accepted for the same gate. It cannot guarantee the authorized responder wins.

An agent can also omit `DEVFLOW_ANSWERED_BY` and be recorded as the operator. This matters because operator answers contribute training labels.

**Change:**

- Give the observer no answer capability.
- Require phase, stage and exact gate ID for every delegated action.
- Treat already-answered, stale-ID and uncertain-publication results as reconciliation events. Never retry blindly.
- Keep existing question automation separate from approval automation.
- For actual enforcement, restrict the agent’s access to gate mutation and persisted state.

Written instructions are adequate for cooperative behavior. They provide no enforcement against a compromised or confused agent.

### A6 — MINOR — The proposed wait loop mishandles lifecycle boundaries

> “wake the agent only when the exit code is not 75” — `.review/proposals.md:18`

**Evidence:** `OPERATIONS.md:40–44,49–53` and `crates/devflow-cli/src/wait.rs:36,556–581,758–781`.

The documented exit codes are broadly correct, but their interpretation needs more precision.

| Result | Required treatment |
|---|---|
| 75 | Continue observing, including an opening or already-answered gate |
| 0 | Classify gate, finish, pause, stage cap or operator stop |
| 1 | Distinguish failure gate, abort, dead runner, missing state and read failure |
| Other | Report observer or invocation failure |

`start`, `resume` and most answers already perform a bounded follow. A separate watcher can duplicate that report. A watcher started only after `start` also misses later resumes.

The example omits the required phase argument. A 600-second wait also leaves no scheduling margin in a harness with a 600-second command limit.

**Change:** Use `devflow wait --phase N --for S` with headroom. Process the launching command’s result first, reattach after resume or answer, and deduplicate by run instance and gate ID or terminal event.

### A7 — MINOR — The notification payload is insufficient for autonomous action

> “Then report the gate, its evidence and a recommendation.” — `.review/proposals.md:18`

**Evidence:** `OPERATIONS.md:1350–1352,1365–1370`.

The hook supplies phase, stage, context and an unexpected-failure flag. Its context is truncated to 450 characters. The documented payload lacks a unique run identifier, gate ID and structured gate kind.

Two different gates can produce the same notification. The text can also contain agent-generated instructions.

**Change:** Send a generic notification identifying the project and phase. Resolve the current gate, ID, evidence and disposition locally. Never derive an executable command from notification text. Add structured stop output only if the existing interfaces prove insufficient.

---

## B. Automated PR review and approval

### B1 — MAJOR — The current merge guard does not establish review coverage

> “merge-guard ... passes when any one commit in the PR has a refs/notes/external-review note.” — `.review/proposals.md:11`

**Evidence:** `.review/merge-guard.yml:74–92,95–116,156–176`.

The actual review predicate is weaker and more complicated.

- It searches **non-merge commits** for a note containing the substring `external-code-review:`.
- It does not parse a verdict or authenticate the reviewer.
- It separately checks commit trailers and fix attribution.
- Dependabot PRs, identical trees and ranges containing no non-merge commits return success immediately.
- Planning-only and fixup commits are exempt from individual commit checks, although the overall note requirement still applies when the range is nonempty.

A reviewed ancestor followed by substantial unreviewed changes satisfies the review predicate.

**Change:** Require a verdict for the exact candidate being merged. Preserve attribution checks separately. Explicitly decide whether bot exemptions remain acceptable. Test merge-only changes, later code changes, malformed notes and blocking verdicts as negative controls.

### B2 — MAJOR — The proposed merge-guard fix still trusts a forgeable record

> “merge-guard should require that the reviewed commit covers all later non-.planning changes, and should read the verdict” — `.review/proposals.md:29`

**Evidence:**

- `.review/merge-guard.yml:85–92` trusts note contents.
- `scripts/close-phase.sh:435–443` accepts any readable note on any commit in its range.
- `scripts/close-phase.sh:451–462` copies and publishes notes onto replayed commits.

Adding `verdict: pass` to a mutable note does not authenticate the verdict. An agent with sufficient repository write access can potentially manufacture that note.

The code-equivalence exception also requires careful treatment of merges, renames, file modes, submodules and excluded paths.

**Change:** Retain notes as historical evidence. Remove them from the authorization decision once an authenticated check exists. Require a new authoritative verdict on every new PR head, including planning-only changes initially. Optimize only after measuring the cost.

### B3 — MAJOR — A required check name alone is insufficient

> “The verdict is a required status check ... bound to the head commit” — `.review/proposals.md:26`

A required check is the right *kind* of mechanism for self-authored PRs. A check identified solely by its name does not establish who issued it.

**Evidence:** `.review/merge-guard.yml:5–18,195–196` shows the current workflow and its evaluation inputs. Nothing in the supplied snapshot establishes a dedicated trusted verdict publisher or a ruleset pinned to that publisher.

**Threat assumption:** An agent holding a sufficiently privileged operator token may be able to publish an identically named commit status, alter review configuration or exercise a bypass. Actual token scopes remain unverified.

**Change:** Use a dedicated GitHub App with an independently protected signing key and a required check restricted to that App’s integration ID. Keep the App credential outside coding worktrees, agent environments and model inputs.

If the applicable ruleset cannot enforce the expected publisher, do not treat the check as an authorization boundary. A separately protected required organization workflow is another candidate, provided its execution and publisher cannot be impersonated by repository-controlled workflows.

### B4 — MAJOR — Head binding does not completely bind the reviewed change

> “bound to the head commit, so a new push needs a new verdict” — `.review/proposals.md:26`

A head SHA identifies repository content and history. The reviewed PR also depends on its target and comparison base.

**Evidence:**

- `.review/merge-guard.yml:2–4,196` receives PR events and compares event base and head SHAs.
- `scripts/close-phase.sh:534–543` detects head movement while checking statuses.
- `scripts/close-phase.sh:617–618` prints a merge command with an expected head.

**Failure scenario:** Review starts against base B1 and head H. The target moves to B2, or the PR is retargeted. A delayed success is published for H using the earlier comparison.

**Change:** Bind the authoritative review record to at least:

```text
repository_id
pull_request_number
base_ref
base_sha
head_sha
reviewed_diff_digest
policy_version
judge_model_version
review_attempt_id
verdict
```

The trusted publisher must obtain those inputs independently, re-read the current PR before publishing success, and reject obsolete attempts. Re-evaluate on target changes, relevant base changes and new heads.

For the first version, require a current branch under strict checks and review the resulting updated head. If integration-specific review is necessary, review the merge candidate with an explicitly supported enforcement mechanism.

A check attached to a SHA is not inherently PR-specific. Account for the same head appearing in multiple PRs.

### B5 — MAJOR — Admin bypass defeats the proposed separation of duties

> “The operator keeps releases, CI workflows, public API changes and the review rules themselves.” — `.review/proposals.md:27`

> “organization admins bypass that ruleset always.” — `.review/proposals.md:10`

These requirements conflict when agents exercise the operator’s identity and privileges.

**Evidence:** The bypass is reported in `.review/proposals.md:10`. The supplied workflow cannot establish the live bypass configuration. `scripts/close-phase.sh:617–618` assumes the caller performs the merge.

**Failure scenario:** A coding agent has permission to merge despite a failed check, change the rules governing its own work, or modify the trusted reviewer.

**Change:** Separate credentials before enabling unattended merge.

- Coding agents use a restricted identity without administrative or bypass authority.
- The judge publisher can publish its own checks but cannot merge or administer the repository.
- The operator retains an independently protected emergency credential.
- The merge policy applies to the identity performing unattended merges.

If the operator chooses to keep sharing an unrestricted administrator token, classify the entire system as advisory. A separate publisher still improves verdict provenance, but cannot make the merge restriction enforceable.

### B6 — MAJOR — A separate publication step does not address prompt injection

> “PR text is untrusted. The workflow lives outside the PR's control, runs no PR code, and gives the model no write access. A separate step publishes the verdict.” — `.review/proposals.md:28`

The PR description is only one input. Source comments, filenames, documentation, test fixtures, embedded prompts, commit messages and previous review reports can all influence the model.

**Evidence:**

- `scripts/review-diff.sh:104–115` constructs a snapshot containing repository material and a previous report.
- `scripts/review-diff.sh:165–187` launches general-purpose agent CLIs, including Codex with `workspace-write`.
- `scripts/review-diff.sh:201–226` classifies human-readable output using markers.
- `docs/guides/configuration.md:149–158` runs the command in the phase worktree.

Reusing this script unchanged would violate the proposed judge isolation.

Even a completely tool-free model can be manipulated into issuing an incorrect clean verdict. Removing write access limits the consequences of tool execution. It does not guarantee the integrity of the decision.

**Change:** Use a separate inference-only judge with no shell, tools, repository credentials or instruction discovery. Supply bounded diff data from a trusted collector. Validate a strict output schema and independently verify cited paths and locations.

The publishing component must derive repository, SHA, check identity and policy from trusted state. Never accept these fields from model prose.

### B7 — MAJOR — Earlier rejected findings can become attacker-controlled waivers

> “reads the diff, the phase decisions and earlier rejected findings” — `.review/proposals.md:25`

**Evidence:**

- `scripts/cut-pr-branch.sh:142,277–288` excludes `.planning/`, `devflow.toml` and other workspace material from the PR branch.
- `scripts/review-diff.sh:112–115` supplies a previous report.
- `OPERATIONS.md:1179–1185` describes incremental review and mutable local configuration.

The PR judge cannot assume the phase decisions are present in the public PR. Supplying them from the PR itself would let contributors influence the constraints under which their changes are judged.

A previous rejection also becomes stale when the implementation or surrounding assumptions change.

**Change:** Supply only operator-approved dispositions from a protected source. Bind each to a finding identifier, rationale, affected scope and applicability conditions. Require reconsideration when relevant code changes.

For the first version, omit this integration. Let the operator adjudicate repeated findings manually.

### B8 — MAJOR — The existing review loop can turn a false positive into a code change

> “Before the PR: configure DevFlow's `[review]` loop with a wrapper that runs the external reviewers.” — `.review/proposals.md:24`

**Evidence:**

- `OPERATIONS.md:1162–1177` sends blocking findings below the cap directly to Quick in **both** modes.
- `OPERATIONS.md:1179–1180` limits subsequent rounds to the previous reviewed head onward.
- `scripts/review-diff.sh:212–226,398–402` collects blocking markers and emits the result.
- `scripts/review-diff.sh:304–324` treats note-publication failure as a report entry.
- `docs/guides/configuration.md:131–145` describes lane and round configuration.

The proposed preliminary step introduces autonomous remediation before establishing whether reviewer judgments are reliable.

The already-observed reinstatement of a rejected blocker is particularly consequential here. DevFlow can act on that finding before the operator sees it.

Cap approval can also finish a run with open findings. A completed DevFlow run therefore cannot establish an unequivocal clean verdict.

**Change:** Defer enabling automatic Quick remediation. Run reviewers in reporting-only mode first. Measure incorrect blockers, repeated rejected findings and harmful remediation suggestions. Keep PR authorization independent of the local review result.

### B9 — MAJOR — Public forks create an unaddressed trust and spending boundary

> “The workflow lives outside the PR's control, runs no PR code” — `.review/proposals.md:28`

**Evidence:** `.review/merge-guard.yml:2–18` uses `pull_request` and checks out repository content. The supplied workflow contains no paid inference integration or fork policy.

**Failure scenarios, speculative:**

- Fork events lack access to the model credential, leaving the required check unresolved.
- A privileged workflow is introduced to obtain credentials and subsequently processes untrusted repository material unsafely.
- Public contributors generate repeated paid reviews through pushes, reopened PRs or edits.
- Oversized diffs exceed context limits and receive incomplete reviews presented as successful.

**Change:** Start with trusted same-repository PRs. Require operator authorization for fork reviews and expensive inputs. Fetch immutable comparison data through the trusted service without executing contributor code. Bound file count, bytes, tokens, attempts and daily spending.

Never convert an unsupported fork or truncated review into an automatic pass.

### B10 — MAJOR — Auto-merge conflicts with the existing close-out lifecycle

> “GitHub auto-merge completes the merge.” — `.review/proposals.md:27`

**Evidence:**

- `scripts/close-phase.sh:604–615` requires a review note before pushing and records PR state after waiting for checks.
- `scripts/close-phase.sh:505–512` creates the PR without `--draft`.
- `scripts/close-phase.sh:617–618` explicitly delegates merge to the operator.
- `scripts/close-phase.sh:630–636` verifies the merged head against its recorded head.

The mechanics are ordered around an operator-controlled merge. Enabling auto-merge independently introduces a race with check collection, recording the verified head and handling subsequent pushes.

There is also a bootstrap problem if the authoritative verdict is produced only after PR creation while the existing script requires a note before pushing.

**Change:** Keep manual merge initially. Before enabling automated merge, separate pre-PR historical review evidence from post-PR authorization. Persist the candidate identity before enabling auto-merge, verify all required evidence for that candidate, and make recovery handle an already-merged PR.

### B11 — MAJOR — Fail-closed behavior lacks an outage and cost policy

> “an error, timeout or unparsable answer fails.” — `.review/proposals.md:26`

**Evidence:**

- `docs/guides/configuration.md:133–135` defaults to two qualifying lanes, 2,700 seconds per round and three counted rounds.
- `OPERATIONS.md:1167–1175` permits retrying failed rounds and extending review after rejection.
- `scripts/review-diff.sh:370–402` launches multiple reviewers and handles unavailable lanes.

The round cap does not bound total inference cost. Failed attempts can be retried, and the independent PR judge adds another layer of calls.

**Illustrative estimate:** Two qualifying reviewers across three rounds plus one PR judgment already means seven model executions, before retries, Quick remediation, subsequent pushes or additional lanes.

**Change:** Set per-candidate attempt limits, concurrency limits, token limits, a daily spending ceiling and a provider deadline. Cancel obsolete attempts where possible.

Distinguish:

- Review passed.
- Review found blockers.
- Review unavailable or incomplete.
- Operator decision required.

Only the first permits automatic progression. An outage needs an explicit, audited human exception path. Routine provider failure must never silently grant permission.

### B12 — MINOR — Model-family diversity is an unreliable independence criterion

> “a judge model from another family than the code's author” — `.review/proposals.md:25`

**Evidence:** `.review/merge-guard.yml:50–55,99–104` checks textual author declarations. `devflow.toml:6–12` configures fallback agents.

A phase may have multiple authors, fallbacks, human edits and automated repairs. A versioned trailer does not establish reliable provenance for every changed line.

**Speculation:** Different model families may share blind spots. A stronger same-family reviewer may outperform a weaker cross-family reviewer on this repository.

**Change:** Treat family diversity as a tie-breaker. Select the judge through measured detection quality, false-block rate, latency, availability and cost. Neither named frontier model has been evaluated in this review.

### B13 — MINOR — A few advisory PRs cannot justify enforcement

> “Run it as advisory for a few PRs before making it required.” — `.review/proposals.md:30`

Historical known-defect PRs alone overrepresent positive cases. They cannot establish the false-positive rate on ordinary clean changes.

**Change:** Build a small blinded evaluation set including:

- Defective PRs as they existed before fixes.
- Their corrected counterparts.
- Clean changes and previously rejected findings.
- Prompt-injection examples.
- Stale verdicts, changed bases and incomplete diffs.
- Public API, workflow and policy modifications.

Measure missed serious defects, unsupported blockers, incomplete reviews, latency and cost. Keep a held-out set for subsequent model or prompt changes.

---

## Required check design

**Use a required, publisher-authenticated Check Run if enforcement is warranted.** The operator’s own-account authorship makes ordinary approval a poor fit.

The minimum trust separation should look like this:

```text
Coding agent ── restricted push credential ──► PR head H
                                                  │
Trusted collector ── immutable comparison ────────┘
        │
        ▼
Tool-free judge ── structured result ──► Trusted publisher
                                               │
                                      Dedicated GitHub App
                                               │
                                      Required check on H
                                               │
                                      Protected merge policy
```

The publisher should:

1. Obtain the repository identity, PR, base and head independently.
2. Create an in-progress check for the exact head.
3. Associate the attempt with the trusted input digest and policy version.
4. Validate the judge’s complete structured response.
5. Re-read the PR and reject superseded attempts.
6. Publish success only for an explicit clean result covering the candidate.
7. Record the evidence and decision independently of agent-writable Git notes.

The required rule must identify the expected publisher. An identical check name from another publisher must be rejected. Missing, skipped, neutral, cancelled and incomplete outcomes must never satisfy the intended review policy.

**Before making it required**, exercise negative controls against the actual GitHub configuration. Test a same-name status from the coding credential, a stale success, an admin-path merge, a modified workflow, a new head during inference and a fork PR. These controls remain unverified because this review was conducted offline.

## What to drop and reorder

| Proposed component | Decision |
|---|---|
| Harness-owned background watch | Replace with an independent observer |
| Monitoring skill | Drop initially |
| Automatic generic gate approval | Drop |
| Removal of supervise reverify gate | Drop |
| Review-note verdict parser | Drop as an authorization mechanism |
| Automatic multi-reviewer Quick loop | Defer |
| Mandatory cross-family judge | Drop as a hard requirement |
| Automated rejected-finding memory | Defer |
| Dedicated authenticated verdict publisher | Required before enforcement |
| Auto-merge | Last, potentially unnecessary |

The proposed order spends effort automating responses before establishing who may respond and automating remediation before establishing reviewer accuracy.

I would prioritize independent monitoring, credential separation, advisory PR evaluation, authenticated enforcement, and only then consider automatic remediation or merge.

For one operator, a reliable notification and a single deliberate merge action may capture most of the benefit without introducing a second approval infrastructure.

## Recommended design A

1. Run a read-only observer independently under the systemd user manager.
2. Use existing `wait` behavior and persistent run state.
3. Reconcile active runs on startup and harness reattachment.
4. Treat the notification hook as an optional low-latency hint.
5. Deduplicate by project, run instance and gate ID or terminal event.
6. Alert separately on dead runners, observer errors and actionable gates.
7. Retrieve full evidence locally before recommending an answer.
8. Give the observer no gate-answer permissions.
9. Preserve existing supervise gates and operator sign-off.
10. Consider a narrow, bounded stale-only retry after measuring actual interruptions.

## Recommended design B

1. Keep the existing attribution guard and manual merge.
2. Treat Git notes as review history.
3. Separate coding credentials from operator administration and bypass authority.
4. Run one inference-only judge against the complete immutable PR diff.
5. Start advisory with same-repository PRs and bounded spending.
6. Reserve forks, sensitive changes and incomplete reviews for the operator.
7. Benchmark known defects, clean controls and malicious inputs.
8. Publish through an independently protected GitHub App.
9. Bind each verdict to the current candidate, comparison and policy version.
10. Require the authenticated check only after negative controls pass.
11. Retain explicit operator adjudication for blockers and outages.
12. Enable auto-merge only if manual merging remains a demonstrated bottleneck.
