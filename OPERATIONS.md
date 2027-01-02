# DevFlow Operations Reference

The accurate, operator-facing reference for running DevFlow v2 day to day.
This page describes the CLI **as built** (verified against `main.rs` by the
`--help` snapshot test); the README/ARCHITECTURE rewrite lands in Phase 15b.

## The pipeline

Each phase runs a linear stage chain, driven end-to-end by one runner per run,
which runs as a systemd user unit ([Run shape](#run-shape)):

```
Plan → Code → Validate
```

- **Plan / Code** launch a headless coding agent with the stage's
  GSD command. A Plan that reports success moves on to Code only when every
  `NN-*-PLAN.md` of the phase is committed in the run's tree: an untracked
  or changed plan, or git failing to answer, stops at Plan's
  `stage_failure` gate naming the files. Plans under a `.planning/` that
  git ignores are not checked.
- **Validate** passes only when the agent reports an explicit
  `verdict: pass` **and** GSD's own reader, `gsd query verification status`,
  reports `passed` for the phase ([How Validate decides](#how-validate-decides)).
  Any other answer routes by GSD's status: gaps loop back to Code (after
  `MAX_CONSECUTIVE_FAILURES` = 3 failures a gate is forced), and a reader
  that cannot answer stops at a gate. Validate is the last pipeline stage.
  A passing run finishes after any configured [external review](#external-review-before-a-run-finishes)
  and leaves the worktree and branch in place.
- In `--mode auto`, a passing Validate and a clean or absent external review
  can finish automatically. In `--mode supervise`, finishing also requires
  human approval.
- Every run gets an isolated git worktree under `.worktrees/phase-NN/` by
  default (`--no-worktree` opts out).

## Commands

| Command | Purpose |
|---|---|
| `devflow init [--base <branch>] [PROJECT]` | Set a GSD project up for DevFlow: name its base branch in `devflow.toml` and commit the ignore rules its runs need. Run it once per checkout, from the repository's top directory. It checks what it can before it writes, and a refusal changes nothing in the checkout and says what to do. Once it has checked where it runs, it locks the empty file `devflow-init.lock` in git's directory, also when it then refuses or has nothing to do; it makes the file when it is not there and never removes it, and refuses when it cannot open the file to read and write, as with one that another user's `init` left. What only the commit itself shows, such as a hook, a signing prompt or `core.safecrlf`, comes after `.gitignore` is written. It refuses a directory that is not the top of the main work tree (one below it, a linked worktree, a bare repository), a detached HEAD, a branch without a commit, another `devflow init` still running in the project, a live run or one whose state cannot be read, uncommitted or untracked files (those its new rules cover do not count; untracked files under `.gsd/` do, and are to be removed or kept out of git, not committed), a base that tracks a file GSD or DevFlow writes, and a `DEVFLOW_BASE_BRANCH` that names another branch. The base must be checked out when `init` has a commit to make (while another worktree has it, `init` lists the lines to commit there), with no merge, cherry-pick, revert or `git am` in progress and a `.gitignore` that git neither ignores nor hides by an index flag, and must have every commit of the last fetched `origin/<base>`: a commit on a base that is behind would make the two diverge, so `init` names the `git merge` to run first, and asks you to move an untracked `devflow.toml` aside where that merge would replace it. It fetches nothing, so run `git fetch` before it when others push to the base. Then it makes one local commit that holds only `.gitignore`, on the base branch, with whichever of `.planning/state.json`, `.planning/milestone.lock`, `.worktrees/`, `.devflow/` and `devflow.toml` that branch does not ignore yet (none missing, no commit), and writes `base_branch` to `devflow.toml` last, as one line at the top that changes nothing else in the file. A `devflow.toml` that does not parse, sets another base, is a symbolic link, or is tracked by git without that line is refused, naming what to change. The base is `--base`, else the `base_branch` already in `devflow.toml` when that is a local branch, else `develop` when it has `.planning/config.json`. It takes no other branch on its own, also not the only one that has the file: it lists the local branches that have it (`main` and `feature/phase-*` never count), says whether the last fetched `origin/develop` has it, and names `devflow init --base <branch>`. When `origin/develop` has the file, it also names the way to it: the merge while `develop` is strictly behind, or `git branch develop refs/remotes/origin/develop` when there is no local `develop`; a `develop` with commits of its own gets no merge named, because one can leave the file out. A `base_branch` in `devflow.toml` that is only at origin is refused before `develop` is looked at, with the `git branch` command that makes it. The integration branch of a repository with only `main` has to be made first too (`git switch -c develop refs/heads/main`). The base's `.planning/config.json` must hold a JSON object. When origin lacks a commit of the base, or the branch, `init` prints the `git push` line: once the remote branch moves on too, `start` refuses the base as diverged. An `init` with nothing to commit also finishes on a base that is behind, and prints the merge, before the push when both have commits of their own. If git refuses the commit, or a later step fails, it says how far it got; run it again to finish. Given the path of a project other than the current directory, it says which directory its commands are for. In a project that is set up it says `already set up`, changes nothing in the checkout and exits 0. It never pushes, creates or switches a branch, or runs a GSD command |
| `devflow start --phase N --agent claude\|codex\|pi --mode auto\|supervise [--no-worktree] [--base <branch>] [--dry-run] [--until plan\|code\|validate] [--reviews] [--fallback-agent <agent>]... [--no-auto-answer] [--reviewers <list>] [--review-rounds <n>]` | Begin a phase: launches the run as the phase's systemd user unit, then waits up to 8 s for the run's next stop and exits 0, 1 or 75 like `devflow wait`, printing that one line ([Run shape](#run-shape)); the unit's runner owns the agent and auto-advances. It runs only a new phase and removes or replaces nothing (52.1 D-09.1, D-20), refusing in this order: a live run (its runner lock is held), naming `devflow stop --phase N`; a finished run, naming the close-out and `devflow cleanup` (#643); an incomplete run, naming `devflow resume --phase N`; a state file that does not load, gate files left with no run, or a leftover phase worktree or branch, each naming `devflow discard --phase N`. A state that only a killed `start` left (it never prepared the run) counts as no run, and `start` proceeds over it. `--base <branch>` names the local branch this run forks from and is measured against, with `--no-worktree` and `--dry-run` too. The base is the first of these that is set: `--base`, `DEVFLOW_BASE_BRANCH`, `devflow.toml`'s `base_branch`, `develop`; the checked-out branch is never used by itself. The flag applies to that run only and is not written to `devflow.toml`; `resume` has no `--base` and keeps the base the run recorded. It passes the checks of a configured base (`main`, an empty name, one that begins with `-`, a commit ID, a `refs/heads/` path and a name with no local branch are refused), and a bad value it outranks is neither refused nor warned about, though a `devflow.toml` that does not parse is still refused. When the base is not `develop`, or `--base` was given, `start` prints a note naming the base and its source. `--dry-run` makes the same checks in the same order, read-only: the user-manager probe, these refusals (with no phase holder, write lock or reservation), the agent-binary check, the base branch's resolution and the base's planning config, so it prints the refusal a real `start` would print; it never fetches, fast-forwards, creates a worktree or writes under `.devflow/`. It reads the planning config from the base's local tip as it is, while a real `start` first brings the base up to date with origin, so the two can differ when the base is behind. A dry run that passes prints one line that says so and names the start checks it skipped (base currency, phase reachability, and the CONTEXT.md/PLAN.md checks on the base), then the pipeline (52.1 D-26, D-27). `--until <stage>` runs through `<stage>` then halts cleanly (no orphaned monitor, no `doctor` false positive) instead of continuing; `--until validate` halts nothing, prints a note saying so and records an `until_noop` event: the run ends as one without `--until` does ([How a run ends](#how-a-run-ends)). `--until define` and `--until ship` are rejected by clap as invalid values: there is no Define or Ship stage. Refuses before scaffolding anything if the base cannot be used or phase N's ROADMAP heading is not on it (see [Preflight refusals](#preflight-refusals)). `--reviews` runs Plan as `/gsd-plan-phase N --reviews`, replanning from the phase's review: it is refused, before anything is scaffolded, unless exactly `.planning/phases/NN-<slug>/NN-REVIEWS.md` is on the base the run forks from (a copy only in the primary checkout, or a REVIEWS.md elsewhere under the phase directory, does not count; a base git cannot list, or two `NN-*` phase directories on it, refuse too, naming git's error or both directories; the dry run names this check as one it skips), kept across `resume`, and ended when Plan completes or the run leaves Plan. `--fallback-agent <agent>` is repeatable: the agents it names, in the order given, are the run's fallback rotation. A quota denial at Plan, Code or Validate hands the run to the first unused member, which relaunches that stage in the same worktree on the same branch; a later denial hands it to the next. The rotation is walked once, with no wrap-around ([Rate-limit failover](#rate-limit-failover)). It is saved in `state-NN.json`. A member is refused when it equals `--agent`, when it is listed twice, when its binary is missing, when it has no `devflow_ask` registration (only `claude`, `codex` and `pi` have one), or when its driver is unhealthy or its health check does not finish within 5 s. That launch check is best effort: the full preflight runs again at each handoff, a member refused there is passed over for the next one, and when none is left the run waits at the stage's rate-limit gate; a relaunch that fails after a handoff stops at that stage's never-silent gate. Without the flag, `start` uses `devflow.toml`'s `fallback_agents` list (for example `fallback_agents = ["codex", "pi"]`) and prints a note naming it; a key member equal to `--agent` is skipped for that run with a note, not refused (operator amendment to D-02, 2026-12-16); the flag wins the value, but a key that lists a member twice still refuses `start` under the flag, and no environment variable selects a rotation member. A `devflow.toml` that still has the old single-value `fallback_agent` key is refused, with a one-line message naming the rename to `fallback_agents`, or, when `fallback_agents` is also set, naming the removal of the old key. `devflow.toml`'s `rotate_at_utilization` (a number strictly between 0 and 1; off when unset) hands the next stage to the next member before any denial ([Rate-limit failover](#rate-limit-failover)); `start` refuses a value outside that range, or one that is not a number, naming the key. After every refusal, `start` (a dry run too) warns on stderr, and does not refuse, when git does not ignore GSD's derived files `.planning/state.json` or `.planning/milestone.lock`, naming the `.gitignore` lines to add, and names `git rm --cached` for each of them that git tracks and for every tracked file under `.gsd/` (GSD ignores that directory itself, so no line is asked for it); a check git could not answer is listed under its own header. A real start reads the ignore rules of the tree the run forks (its worktree, or the primary checkout on the new feature branch with `--no-worktree`), a dry run those of the primary checkout; outside a git work tree it says nothing. `--no-auto-answer` turns auto-answer (Jev) off for this run (`auto_answer_off` in `state-NN.json`): every question goes to the operator; it is refused, a dry run included, when `devflow.toml`'s `[auto_answer] enabled` is not true `--reviewers` overrides the configured reviewers with a comma-separated or repeated list. `--review-rounds` overrides the round cap. Both overrides are saved in `state-NN.json`. An invalid review table, an override without a configured review command, or an override naming too few reviewers is refused before any state write, including on a dry run. |
| `devflow resume --phase N [--agent <agent>] [--fallback-agent <agent>]... [--reviews] [--no-auto-answer] [--reviewers <list>] [--review-rounds <n>]` | Resume a rate-limited or infra-paused phase from its saved stage (loads `state-NN.json`, does not recreate the branch/worktree or reset to Plan) and launches it as a new unit, then, as `start` does, waits up to 8 s for the run's next stop and exits 0, 1 or 75 like `devflow wait`, printing that one line ([Run shape](#run-shape)) — the command a rate-limit gate names for after the reset. A run halted by `--until` resumes at the stage the halted move was going to, with the counters a normal advance resets: a plain `--until plan` halt resumes at Code, and a halt reached through a Plan→Validate move (a Plan gate's answer that runs Validate again) resumes at Validate. A run halted by `devflow pause` resumes the same way, at the stage the halted move was going to (after an auto fix-pass loop-back it relaunches Code with its fix), and keeps an `--until` cap the pause did not fire. Every resume clears a pause request still pending, recording `pause_cleared` with reason `resume` and printing a line. A paused run whose runner and holder have exited (after a reboot) is not live and resumes the same way. A run the operator stopped resumes at its saved stage. A finished run is refused, naming the close-out and `devflow cleanup`, and nothing is launched. It normally reruns the stage, with [interrupted reviews](#external-review-before-a-run-finishes) able to resume directly, so a pending gate is asked again: it sets any unused answer aside and reports it, and reports an answer that was claimed with no record that it was applied (see [Answering gates](#answering-gates)). `--agent <agent>` hands the run to another agent (an `agent_handoff` event with reason `resume --agent`); naming an unused member of the run's rotation hands the run to it and drops it from the rotation. When the run's recorded delivery canary refuses its agent, a plain `resume` is refused before it changes anything, naming both ways out: `--agent <same>` (the run's own agent) clears the recorded refusal so the relaunch runs the canary once more, recording `canary_cleared_by_resume` and saying so on stderr, and `--agent <other>` hands off, which clears it too. A second refusal for the same agent ends at a gate again. `--fallback-agent <agent>`, repeatable, replaces the run's unused rotation with the agents given, in order, checked as on `start` (it may name an agent the run used earlier); like any resume it is accepted only on a run that is not live. Without it the saved rotation is kept as it is: `resume` does not re-read `devflow.toml`'s `fallback_agents`. A resume without `--agent` that advances to the next stage, or relaunches Code after a pause at a loop-back to Code, routes on utilization as a stage boundary does ([Rate-limit failover](#rate-limit-failover)), in one commit with any advance; when every unused member is refused there, the resume is refused before it writes anything, naming the exhausted rotation, the reading, the threshold and `devflow resume --phase N --agent <agent>` for the agent the run is on. `resume` refuses a `rotate_at_utilization` it cannot read, as `start` does. `--reviews` reruns Plan as a reviews pass (`/gsd-plan-phase N --reviews`) on a run its `--until plan` cap halted after Plan, instead of advancing; the cap still holds, so the run halts again after Plan and a plain `resume` then advances. It is refused, before anything is written, in any other state, naming why, and when the phase's `NN-REVIEWS.md` is missing from the run's checkout, naming the path, or the run's checkout has two `NN-*` phase directories, naming both. `--no-auto-answer` turns auto-answer (Jev) off for the resumed run; it is refused, before anything is written, when `devflow.toml`'s `[auto_answer] enabled` is not true or the run already has auto-answer off. A resume without it keeps the run's setting. `--reviewers` and `--review-rounds` each replace the corresponding saved override only when given. An invalid review table, an override without a command, or an override naming too few reviewers is refused before any state write. A resume without `--reviewers` also refuses a saved list that falls below the current `min_lanes`. |
| `devflow status` | Every phase with a state: the header lists the active runs and names each other phase's kind (finished, stopped, worktree missing). Per phase: `run: active`, `run: stopped`, `run: finished`, or `run: not active` when its recorded worktree no longer exists (the worktree line is marked `(missing)`); a stopped or finished run's `stop reason:` verbatim; `rotation: unused <agents>; spent <agents>` (the rotation members not used yet, in order, and the agents a hop left, each `none` when empty), or `rotation: none` when the run has neither; stage, gate state (`gate: pending`, with the kind of gate after it in `--verbose`, and `waiting for you: gate: <kind>` in the default headline; see [Answering gates](#answering-gates)), elapsed, last action; and, when `devflow.toml` has an `[auto_answer]` table, the `auto-answer:`, `auto-answer thresholds:` and `recalibration:` lines (see [Auto-answer (Jev)](#auto-answer-jev)). An open question gate shows the line about what Jev did with it ([On the gate](#on-the-gate)). Each phase's first line is its run's liveness answer from the runner lock (`live`, `live (stopping)`, `finished`, `stopped`, `crashed`, …) with the verb that applies; see [Run liveness](#run-liveness). Also shows a held state write lock with its holder, and lists set-aside gate answers |
| `devflow logs [-f] [--phase N] [--stderr]` | Print/follow a phase's captured agent output |
| `devflow wait --phase N [--for <seconds>] [--json] [PROJECT]` | Wait for a phase's run to reach its next stop point and report it in one line on stdout with one exit code, returning within 8 s by default, so an agent whose harness hands commands back after about 10 s learns of every stop by calling it in a loop. `--for <seconds>` sets this call's bound to a whole number of seconds from 1 to 600, for a harness that allows a longer command (Claude Code allows 600 s); `--for 0` is refused with "--for must be at least 1 second (1-600)", a value over 600 with "--for is capped at 600 seconds (1-600); call devflow wait again to wait longer", and a value that is not a whole number with "--for takes whole seconds (1-600)", each before anything is waited on. When `start`, `resume` or a gate answer follows the run the same way, the bound is always 8 s and takes neither `--for` nor an environment variable, it covers that follow only, and the launch has its own bound. A stop already reached is reported at once. It exits 0 at an expected stop, naming the commands that answer or continue it: an open approval gate (saying first, at a verification gate, what approve does in a few words, such as `approve runs a gap-closure pass; it does not finish the run`, then naming only the answers its kind accepts, each with `--stage` and `--gate-id`), an open question gate (naming `devflow gate answer N --stage S --gate-id ID`), a finished run, a run halted at its `--until` cap or by `devflow pause`, and a run the operator stopped (`devflow stop`). It exits 1 at a failure: a `stage_failure` gate, a rate-limit gate, a gate whose kind cannot be read, a run stopped for any other reason (such as a refused relaunch or a failed resume launch, with its reason), an aborted run (read from the event log once its state is gone), a runner that is gone while the run neither finished nor stopped, a state file that does not load on two polls in a row, a liveness read that failed, and a phase with no run and no record of one. It exits 75 while the run is still running, with a line naming its stage and `devflow wait --phase N` to call again; a gate that is still opening, or whose answer is already on disk, is still running. A finished or stopped run whose runner is still exiting is reported with its own code and the note `(its runner is still exiting)`. `--json` prints one JSON object on stdout instead of the line, with the same exit code; only `wait` has it, so after `start`, `resume` or a gate answer call `wait --json` next. The object always has eight keys, and a value that is not known is `null`: `kind` (a string, below), `phase` (always a string, `"7"` or `"7.1"`), `stage` (a string or `null`: the stage the run is at, or the one a pause completed), `exit_code` (a number), `message` (the line this call prints without `--json`), `gate_id` and `gate_kind` (strings or `null`: the gate the run waits at) and `runner_exiting` (true when the line carries the note above). `kind` is one of sixteen names. Exit code 0: `gate_open`, `question_open`, `finished`, `until_cap`, `paused`, `stopped`. Exit code 1: `stage_failure_gate`, `rate_limit_gate`, `unknown_gate` (a gate whose kind cannot be read), `failed`, `aborted`, `runner_dead`, `no_run`, `state_unreadable`, `liveness_unreadable`. Exit code 75: `running`. Exit code 0 alone does not tell these stops apart, so a script that chains phases reads `kind`. `finished` means the run ended after a passing Validate; it does not mean the phase is merged, and DevFlow keeps no record of a merge. An error before the wait starts (a bad argument, a project path that does not exist) stays text on stderr with nothing on stdout; an existing directory that holds no project is an answer, `no_run`. `wait` only reads: it answers, pauses or stops nothing and writes nothing, so killing it leaves the run untouched |
| `devflow history [N] [--verbose]` | Show a phase's run grouped by stage at the local clock, with gate causes, one line per question and `devflow logs --phase N --attempt K` for each kept launch output; `--verbose` shows every event with retained capture and review evidence |
| `devflow ledger <phase> [PROJECT] [--json]` | List a phase's questions from `.devflow/events.jsonl` (no other file is read or written) as an audit you can read at a glance (#501). The first line after the title counts who decided them (`9 questions: 2 by Jev, 1 by standing rule, 6 by you (2 against the recommendation)`). Then one section per way a question was settled, in log order, an empty one left out: **Decided by Jev** (auto-answer decided it), **Standing rule** (a `[[standing_answer]]` rule answered it; see [Standing answers](#standing-answers)), **Answered by you**, **Answered by an agent**, **Answered by another answerer**, **Waiting for you** and **Closed without an answer**. Each question leads with its outcome by option label and who chose it (`→ Stay additive (new types only) · Jev 96%, needs 92%`), with a flag on what deserves a look: a Jev decision within 2 points at or above its threshold (`⚑ at the threshold`, `⚑ near the threshold`) and your answer against the recommendation (`⚑ against the recommendation (<label>)`). Below it, once and in plain words, why auto-answer sent the question to you (`Jev was unsure: 91% for Add OpenCode and Hermes, needs 92%`, `Jev's pre-check failed: 30%, needs 37%`, `sent to you: material impact (impact 90%, limit 50%; Jev 97% for Add OpenCode and Hermes, needs 92%; pre-check 78%, needs 37%)`, `sent to you: impact check failed: it timed out (…)`, `sent to you: recalibration running (…)`, `only you may answer it (blocking-human)`, `Jev could not answer: it timed out`, `Jev's answer could not be recorded, so it was not used`, …); for a question sent to you as a test (see [Tests and recalibration](#tests-and-recalibration)), `test: open, Jev's pick is hidden until you answer (<scores>)`, `test: Jev agreed (97%)`, `test: Jev disagreed: it would have chosen <label> (97%)`, `test: answered in the operator's own words; no result`, or `test: answered by agent:<name>, not scored`; while a question has no answer, open or closed, no line names Jev's pick, only its scores; each override (`overridden Dec 8 16:00 by you → <label> (was <label>)`); and when it was asked and answered (`asked Dec 8 15:38 · answered 16:09 (31 m)`, `answered at once`), at the local clock. A question's stage and kind show only when they differ between questions; the pre-check shows when it failed, on an open test, and beside a material-impact, failed impact check or recalibration reason. The view ends with every question id by group and the command that overrides an answer (`devflow ledger override <phase> --question-id <id> --option <option>`), and the id of every past override. A phase with no questions prints `no questions`. `--json` is the full fold, unchanged by the view: four arrays `decided`, `standing`, `audited` and `escalated`, each entry with its question id, stage, kind and gate, the question, the options, the auto-answer object (scores, the pinned model id and the thresholds in force; `top_option`, Jev's pick, only once the question is answered), the escalation `reason` as its code (`pre_check_below_threshold`, `top_probability_below_threshold`, `blocking_human`, `no_threshold`, `single_option`, `not_sendable`, `material_impact`, `impact_check_failed`, `recalibrating`, `recalibration_unavailable`, `unmeasured_model`, `calibrated_escalate_all` (in older logs only), an auto-answer fallback reason such as `timeout` or `ledger_unwritable`, or `not_auto_answered`), the answer with its policy and `answered_by`, `jev_agreed` for a test you answered with an option (`audited` holds the tests), and any overrides in log order with the effective (last) answer. A question nobody has answered has no `answer` key at all, not an empty one; a phase with no questions has four empty arrays |
| `devflow ledger override <phase> --question-id <id> (--option <id> \| --text <answer>) [--project PATH]` | Replace the answer of one answered question in the phase's ledger (D-15, D-18): it appends one `question_overridden` event (`question_id`, `override_id`, `answer`, `was`, `overridden_by`, `run_started_at`) to `.devflow/events.jsonl`, and `devflow ledger` then shows the original answer, the override and the effective answer. Any answered question can be overridden, whoever answered it (auto-answer, a standing answer, the operator or an agent), and again: the last override is the effective answer. The override re-opens the question to the agent: for a question of the phase's current run the next stage DevFlow launches for that run receives it in its prompt; otherwise the reply says it is recorded in the ledger and the corpus and no launch of that run remains to carry it. It is the operator's verb: `overridden_by` is the operator name an unmarked `gate answer` records. **Refuses, writing nothing:** `DEVFLOW_ANSWERED_BY` set (an `agent:` marker included); a question id not in the ledger; a question of a run `devflow discard` removed; a question still open, naming `devflow gate answer <phase> --gate-id <gate id>`; a question closed without an answer; an option the question did not offer; an empty `--text`; and an answer equal to the effective one. `--option` and `--text` are exclusive and one is required. An override the event log cannot take is refused too: it exits non-zero, says the override was not recorded, and acknowledges nothing |
| `devflow gate list` | Gates awaiting a response |
| `devflow gate approve <phase> [--stage S] [--note ...] [--gate-id ID]` | Approve a gate: the run takes the approve route the gate's text names. At a verification gate that depends on GSD's status, and at `gaps_found` it runs a gap-closure pass and does not finish the run ([What each answer runs](#what-each-answer-runs)). After the answer it then waits up to 8 s for the run's next stop and exits 0, 1 or 75 like `devflow wait`, printing one line: it opens with the answer taken (`<answer> taken at the <stage> gate <id>`), then, after `; `, the run's next stop as `devflow wait` reports it; when the answer was written but no waiter will act, the line names the repair instead and the verb exits 1. The gate it answered is named only as the answer taken, never reported back as the stop |
| `devflow gate reject <phase> --note ... [--stage S] [--gate-id ID]` | Reject — the stage is fixed and relaunched; the run stays alive, whatever the note says. After the answer it then waits up to 8 s for the run's next stop and exits 0, 1 or 75 like `devflow wait`, printing one line: it opens with the answer taken (`<answer> taken at the <stage> gate <id>`), then, after `; `, the run's next stop as `devflow wait` reports it; when the answer was written but no waiter will act, the line names the repair instead and the verb exits 1. The gate it answered is named only as the answer taken, never reported back as the stop, and after a refused answer only the gate that reopens is |
| `devflow gate signoff <phase> --stage validate [--gate-id <id>] --note "<sign-offs>"` | Sign off a Validate gate where GSD reads `human_needed` (#484): accepted at either `human_needed` gate (`human_needed` or `disagreement_over_human_needed`) only while a fresh GSD read at the moment of the verb returns `human_needed`. The run then takes `/gsd-verify-work` with the note as the sign-off results, then Validate. `--stage` and `--note` are required. Without `--gate-id` it signs off the gate open now at that stage; with it, a gate opened since is refused (#512). **Refuses, writing nothing:** another GSD status or a failed GSD read (naming what was read), a stage other than `validate`, a blank note, a malformed or stale gate id, a gate that is not a verification gate (a question gate's refusal names its `devflow gate answer` line), and a gate with no registered waiter; each refusal names the answers that apply. After the answer it then waits up to 8 s for the run's next stop and exits 0, 1 or 75 like `devflow wait`, printing one line: it opens with `signoff taken at the validate gate <id>`, then, after `; `, the run's next stop as `devflow wait` reports it; when the answer was written but no waiter will act, the line names the repair instead and the verb exits 1 |
| `devflow gate abort <phase> [--note ...] [--stage S] [--gate-id ID]` | Abort — the only answer that ends the run. It exits 0 once it has published the abort and follows nothing; `devflow wait` exits 1 once it observes the finished abort: each code describes its own operation |
| `devflow gate answer <phase> [--gate-id <id>] (--option <id> \| --text <answer>) [--stage S]` | Answer a question gate with one of the options it offers, or with free text; the agent's `devflow_ask` call returns that answer. Without `--gate-id` it answers the one gate open now, as `gate approve` does; with it, a gate opened since is refused (#512). Exactly one of `--option` and `--text` is given, an option id must match an offered id exactly (no case folding), and `--text ""` is an empty answer, not an unanswered question. `gate approve` and `gate reject` are refused on a question gate; `gate abort` still ends the run. After the answer it then waits up to 8 s for the run's next stop and exits 0, 1 or 75 like `devflow wait`, printing one line: it opens with the answer taken (`<answer> taken at the <stage> gate <id>`), then, after `; `, the run's next stop as `devflow wait` reports it; when the answer was written but no waiter will act, the line names the repair instead and the verb exits 1. When Jev scored the question, the answer is followed by its pick, which no output named before: `(agrees with Jev, which picked "120 s" at 97%)`, `(disagrees with Jev, which picked …)` or `(in own words; Jev picked …)`. The answer that completes a recalibration run also says so ([Tests and recalibration](#tests-and-recalibration)). The question it answered is named only as the answer taken, never reported back as the stop |
| `DEVFLOW_ANSWERED_BY=agent:<name>` (environment, on any `gate answer`, `approve`, `reject` or `abort`) | Records who answered (#343). Unset, the answer is the operator's: `$USER`, or `devflow-cli` when `USER` is unset or empty. A delegated agent session sets it once, to `agent:<name>` (`<name>` is 1-32 lowercase letters, digits, `-` or `_`, starting with a letter or digit), and every answer it gives is recorded as that agent's in the gate response, the `question_answered` event, the agent's `devflow_ask` reply, `devflow history` and `gate show`. Any other value is refused and nothing is written; `auto:*` (and the pre-rename `triage:*`) is refused because only DevFlow's own auto-answer records an auto-answer, and `rule:*` because only an operator-written standing answer in `devflow.toml` records a rule answer. The marker is cooperative: an agent that does not set it is recorded as the operator, and nothing detects that. Only operator answers count as auto-answer reference labels |
| `devflow gate sweep [--max-age-secs N] [--dry-run] [--root PATH]` | Answer or report aged, unattended gates across every registered root (or one `--root`) — bounds an abandoned run's lifetime without `kill(1)`. On-demand only; nothing schedules it. Never writes an approval, and leaves a question gate alone at any age: it ends at its own timeout, by `gate answer` or by `gate abort` |
| `devflow pause --phase N [PROJECT] [--root PATH]` | Ask a phase's live run to stop at the next stage boundary instead of mid-stage. It records a pause request on the run and returns at once, printing one line naming the stage that will finish; that stage finishes, then the run stops at its boundary (stopped, stop reason `paused after <stage> completed (devflow pause)`, see [How a run ends](#how-a-run-ends)), and `devflow resume --phase N` continues at the next stage. A run that is not live (stopped, finished, crashed, or no run) is refused in one line naming its liveness and the verb that applies, as `devflow status` words it, and a phase another DevFlow verb holds is refused naming that verb's pid. A run waiting at a gate is refused in one line naming that gate, only the answers that gate's kind accepts and `devflow gate abort` (each with `--stage` and `--gate-id`), and `devflow stop --phase N`: no gate sits between a finished stage and the next, so there is no boundary to wait for. A supervise-mode run in Validate is refused in one line saying Validate ends at a gate in supervise mode, naming the same approve, reject and stop commands. In auto mode a pause in Validate is accepted; its line says it is cleared if Validate passes (the run finishes) or ends at a gate, and names an open question gate as any stage does. If the request is renamed into place but its directory sync fails, the request is in effect (the runner reads it), so the pause is still accepted with its `pause_requested` event and exits 0, and its line says the request is on disk but its durability is not confirmed, naming the error. A stage waiting on a `devflow_ask` question accepts the pause; the line says the question stays open, and the pause takes effect when that stage finishes. A pause made just after a gate was answered stops the run before the stage the answer launches, keeping the answer for `devflow resume`. This also holds when the answer relaunches the same stage (a retry or relaunch, a reject with a note, Validate again, the gaps Plan pass again): the run stops before that relaunch, keeping a reject's note, and `devflow resume --phase N` relaunches that stage. A second pause while one is pending changes nothing and says so, and a gate the run opens after the pause was accepted clears it (see [How a run ends](#how-a-run-ends)). `pause` signals nothing, answers no gate and writes only the request; `devflow stop --phase N` still ends a run mid-stage. `--root` overrides the positional project root |
| `devflow stop --phase N [PROJECT] [--root PATH]` | End a phase's run by stopping its user unit ([Run shape](#run-shape)) with `systemctl --user stop`, which returns once the unit is down: the manager sends SIGTERM to every process in the unit, the runner and the agent alike, and SIGKILL to any still there after 10 s. The runner records `stopped` and its stop reason; a run waiting at a gate has that gate closed and stays resumable. `stop` then reports how the run ended, from the state: **stopped**, quoting the stop reason and naming `devflow resume --phase N`; **already finished**; **stopped during launch**, when the runner had recorded nothing yet, naming `devflow start --phase N` (these three exit 0); **crashed**, when the runner ended without recording a stop, naming `devflow resume --phase N` and `devflow discard --phase N`; or a state that does not load, naming `devflow discard --phase N` (these two exit non-zero). With no live run it says there is nothing to stop and exits 0. Otherwise `stop` holds the phase holder while it stops the unit and reads the outcome, so a `resume` cannot rewrite the state in between. While another DevFlow verb (`start`, `resume`, `discard` or `cleanup`) holds the phase, live runner or not, including `start`'s launch window, it stops nothing, names that verb's pid and exits non-zero: run `devflow stop --phase N` again once that verb returns. `stop` signals no pid itself, answers no gate and writes no state; the runner records its own stop. `--root` overrides the positional project root. `stop` adds no exit codes |
| `devflow cleanup [PROJECT]` | Remove, phase by phase, only what is safe to remove and what a run record names, and say why it keeps the rest (52.1 D-09.5; #177, D-05). A run record is a run's `.devflow/state-NN.json`, or a machine-global registry entry for this project. Cleanup removes a worktree only at the exact path a run's `.devflow/state-NN.json` recorded, and a run state and a `feature/phase-NN` branch only for a phase a run record names; it never chooses a branch or a worktree by its name or by its merge state. A finished run's recorded worktree and its state, and a dead start's reservation (a state whose `start` never prepared the run), are removed only when the branch is merged into the base (the base the run recorded, else the project's), the worktree is clean (untracked files count) and no run is live; a removed worktree takes only its phase's merged `feature/phase-NN` with it, and any other branch it had checked out is kept. A worktree or branch no run record names is kept and named: a recovery ref, a hand-made branch or worktree, a worktree left after `gate abort`, a worktree whose state does not load, and a phase worktree made outside DevFlow (for example by `scripts/phase-worktree.sh`, which never had a run). A kept worktree at a phase's derived `.worktrees/phase-NN` with its derived `feature/phase-NN` checked out names `devflow discard --phase N`, which is the verb that removes a phase's derived worktree (an explicit operator verb naming the phase; the unattended cleanup does not); any other kept worktree, and one whose phase has a finished run, names `git worktree remove <path>`. A finished run with no worktree left (a `--no-worktree` run, or one whose worktree was removed by hand) has its `feature/phase-NN` deleted and then its state removed, once that branch is merged into the base and no checkout has it checked out (#643). Cleanup first prunes the registration of a worktree whose directory is gone, so a directory deleted by hand counts as removed in the same pass; git prunes no locked worktree, so a finished run's locked one is kept, naming `git worktree unlock <path>` and, with a detached HEAD, the commit to put on a branch first. It removes nothing this way while the worktree the run recorded is still there: one git still lists at a path the worktree step did not take (as when `.worktrees` is a symlink), matched by its path or, as the recorded path may no longer resolve, by the entry git keeps under the directory name it was created with, which follows a `git worktree move`, or a directory still on disk that git no longer lists, at the recorded path or, as a moved project takes its worktrees along, under the project's own `.worktrees/`. The state is then kept, naming `git worktree remove <path>` or the directory, and `devflow cleanup` again. The worktrees are listed again under the phase's holder for this, and a list, a branch or a directory that cannot be read keeps everything and makes the exit non-zero. Everything else is kept, with one line naming what keeps it and the way on. A finished run that is not yet safe to remove (a branch with commits not merged into the base, uncommitted changes, or a detached HEAD) is kept naming what holds it and `devflow cleanup` again, never `devflow discard`, which would drop its results from the recalibration trigger (#643). For any other run, a branch with commits not merged into the base, or uncommitted changes, name `devflow discard --phase N`; a run that stopped or did not complete is kept whatever its branch, naming `devflow resume --phase N` and `devflow discard --phase N`; a run state with no worktree that is neither a finished run's nor a dead start's reservation names `devflow discard --phase N`. A phase whose only state artifact is an orphaned state write temp (`.devflow/.state-NN.json.<pid>.<seq>.tmp` with no `state-NN.json`) has those temps removed when no run is live, and one line names them; this step never removes a state file, and removes nothing when a state file appeared after cleanup's scan (#291). No cleanup path deletes a branch with commits not merged into the base: only `discard --delete-unmerged-branch feature/phase-NN` does. When the base itself no longer exists, cleanup keeps the branch, its worktree and its state, says that the merge cannot be checked, and names `git branch <base> <commit>` and what to run after it ([The run's base branch](#the-runs-base-branch)); that keep does not make the exit non-zero. Each phase is handled under its foreground holder, claimed first: a phase another foreground verb holds, including a `devflow stop` still waiting for its unit, is kept with that verb's pid named, the pass goes on, and cleanup exits non-zero at the end, so the wait below applies only when no verb holds the phase. Then, after its liveness read, a unit still stopping is waited out, for up to 15 s, as `discard` does. A held runner lock (also on a phase with no run state or worktree) is a live run: that phase is kept, its line names `devflow stop --phase N` (and the runner's pid when it reads), and keeping it does not make the exit non-zero (#497). A liveness answer that cannot be read (with systemctl's stderr), a unit that does not read inactive within the wait, a runner lock that cannot be probed, or a removal that fails also keeps that item and names why (when the worktree was already removed and its branch then fails to go, the branch and the run state are both kept and named, so the verb that removes them once the branch can be deleted (`devflow cleanup` again for a finished run, otherwise `devflow discard --phase N`) still reads the run's base; a run state that fails to go is named, #552), the pass goes on to the next phase, and cleanup exits non-zero at the end. It then deletes the merged `feature/phase-NN` branch of each recorded phase that has no run state left and that the pass did not keep, when no checkout has it checked out, under that phase's foreground holder and after its liveness read (#553): a live run's branch is kept, and a phase another verb holds, a liveness answer that cannot be read, or a delete that fails keeps the branch, names why and makes cleanup exit non-zero. No state is left to name the run's own base there, so this step compares with the project's base and says so (``deleted merged branch feature/phase-NN (merged into `develop`, the project's base)``); with that base gone it keeps the branch, says so on stderr and still exits 0. Claiming that holder can create `.devflow/`, `.devflow/.gitignore`, the phase's `.devflow/.holder-NN` and its `.devflow/.state-NN.lock`. `.devflow/.holder-NN` and `.devflow/.runner-NN` are never removed |
| `devflow discard --phase N [PROJECT] [--delete-unmerged-branch BRANCH]` | Remove one phase's worktree (`.worktrees/phase-NN`, with everything in it: uncommitted and ignored files too), its run state (`.devflow/state-NN.json`) and its feature branch (`feature/phase-NN`). It first lists what it will remove: the worktree with its count of uncommitted changes, the state file, and the branch with whether it is merged into the base (the base the run recorded, else the project's, which a line of its own then names). Each of the three is listed and removed only if it exists, so it also clears a leftover branch or worktree that has no state, and a state file that does not load. It also lists and removes the debris a killed run leaves (D-06): the phase's files under `.devflow/gates/` (gate requests, answers, claims, unheld waiter registrations and write temps), each stage's through its gate close, which sets an unclaimed answer aside rather than deleting it, and a question server's pickup receipt (`NN-{stage}.{gate_id}.taken.json`), which discard removes itself; and the phase's `*.hold-tmp` temps whose creator has exited, through the orphan sweep, which then also removes any other orphan temp in `.devflow/` and `.devflow/gates/` and names each. A temp whose creator still runs is kept and named. So a phase with nothing but gate files or temps is discarded too. Nothing else under `.devflow/` is removed (never `.holder-NN`, `.runner-NN` or a set-aside answer), and no other phase or branch is touched. **Refuses, removing nothing:** a live run, whatever the state names: its runner lock is held, or whether it is cannot be read (a unit still stopping is waited out first; see [Run liveness](#run-liveness)), each naming `devflow stop --phase N`. A gate of the phase whose waiter registration is held, or cannot be probed: something may still wait on it. A pickup receipt (`gates/NN-{stage}.{gate_id}.taken.json`) whose stage's ask lock (`.devflow/.ask-NN-{stage}`) is held, or cannot be probed: its question server may still be closing the question it answered. A phase another foreground DevFlow process holds, including a `devflow stop` still waiting for its unit to go down: run `devflow discard` again once that verb returns. A branch with commits not merged into the base, unless `--delete-unmerged-branch` names it: the value must be exactly `feature/phase-NN`, and a different name is refused. A branch whose merge state cannot be read. A branch whose base no longer exists, with or without `--delete-unmerged-branch`: nothing can say whether it is merged, so recreate the base with `git branch <base> <commit>` and run the same command again ([The run's base branch](#the-runs-base-branch)). A branch checked out in the primary checkout (`start --no-worktree`): it names `git switch <base>` (another branch when the base is gone) and never switches itself. A branch checked out in any other worktree than the phase's own. A directory at `.worktrees/phase-NN` that git does not list as a worktree. A phase worktree that is not on `feature/phase-NN` (another branch, or a detached HEAD, whose commits no branch may keep). A phase worktree whose status cannot be read (after its directory was deleted by hand, run `git worktree prune` first). A phase with no state, worktree, branch, gate file or hold temp. It holds the phase's foreground holder from its first check to its last removal, so a `start` cannot begin in between. A removal that fails prints a `warning:` line and the exit is non-zero. `.devflow/events.jsonl` is kept, so `devflow ledger` still lists the discarded run's questions, and `devflow ledger override` refuses them (D-16). The recalibration trigger drops a discarded run's results, so remove a finished, merged run with `devflow cleanup` instead; `discard` removes a finished run like any other, after a `warning:` line saying its results go with it (#643). When a run state loads, discard first appends `run_discarded` with its `started_at` to the event log; if that append fails, it removes nothing and exits non-zero, and if a removal fails after it, the error says the discard is recorded and `devflow discard --phase N` can be rerun to finish it |
| `devflow doctor [--json]` | Environment audit (agents installed, versions, RUST_LOG) plus per-phase reconciliation, including each phase's runner liveness (see [Run liveness](#run-liveness)), plus whether the project is set up: (1) the base branch exists locally and its `.planning/config.json` is a JSON object, (2) `devflow.toml` parses, (3) the base's committed `.gitignore` files ignore `.planning/state.json`, `.planning/milestone.lock`, `.worktrees/`, `.devflow/` and `devflow.toml` (which may be tracked instead), and it tracks no GSD or DevFlow run file, (4) neither the base nor the last fetched `origin/<base>` has a commit the other lacks (the repair is the merge before the push, and that merge also comes before any other repair that is a commit on the base), (5) the primary checkout is clean, untracked files that the base's rules cover left out. Each setup line names the branch or checkout it read, and a failed one its repair; (4) and (5) only warn. The text says which directory the repairs are for when that is not the current one. `doctor` writes nothing in the project and exits 0 whatever it finds; `--json` emits one object with the keys `environment`, `reconciliation`, `planning_doc_staleness`, `stray_processes`, `set_aside_gate_answers` and `setup` (null outside a git project; otherwise one object per setup check with `check`, `read_from`, `severity`, `detail` and `repair`) |

(`devflow runner` is internal and registered as the hidden `__runner`
subcommand: it is the command of a phase's user unit, which `devflow start`
and `devflow resume` launch through `systemd-run` ([Run shape](#run-shape)).
It takes the phase's runner lock, reports ready to systemd, and runs every
stage of the phase in its own process, each stage's agent its child, waiting
at each gate until it is answered from any shell. Never run it by hand.)

(`devflow ask` is internal and registered as the hidden `__ask` subcommand: an
agent DevFlow launched spawns it as its MCP server (stdio) and calls its one
tool, `devflow_ask`. A call opens a `question` gate at the stage's
`.devflow/gates/NN-<stage>.json` and returns once the operator answers it with
`devflow gate answer`. Never run it by hand.)

(`devflow score` is internal and registered as the hidden `__auto-answer-score`
subcommand: `devflow __auto-answer-score --project <name>=<path> [--project …]
[--exclude <name>:<phase> …] [--model <id>]` measures Jev on the operator's
own past answers. It mines each named project's event log and DISCUSSION-LOG
files, prints the mining counts per project, then, only when
`TYPESAFE_API_KEY` is set, scores each question against its own project's
other answers and writes `corpus.jsonl`, `scores.jsonl` and `report.md` under
`triage/` in the user data dir: `DEVFLOW_DATA_DIR`, else
`$XDG_DATA_HOME/devflow`, else `~/.local/share/devflow`; the directory
keeps its pre-4.0 name so data scored before the rename is found. It is mode
0700 and each file 0600. The corpus and the scores hold question and
answer text and never belong in a repository; the report holds counts and
scores only.)

## How a stage agent reaches `devflow_ask`

Every stage launch (Plan, Code, Validate) of claude, codex or pi registers the
server for that launch only. DevFlow never writes `~/.claude.json`,
`~/.codex/config.toml` or anything under `~/.pi/agent/`. The server is the runner's own binary, run as
`__ask --project <root> --phase <N> --stage <stage> --timeout-secs <T>
--run-started-at <started_at>`, where `T` is the gate timeout
(`DEVFLOW_GATE_TIMEOUT_SECS`, three days by default).

- **claude**: DevFlow writes `.devflow/ask-NN.mcp.json`, one line holding one
  stdio server named `devflow`, and appends `--mcp-config <that file>` as the
  last two arguments. The server's `timeout` is `(T + 60) * 1000` ms.
- **codex**: DevFlow passes `-c mcp_servers.devflow.command`, `.args` (the
  flags above plus `--hold-cap-secs 900`), `.tool_timeout_sec=960`,
  `.default_tools_approval_mode="approve"` and `.enabled=true` before the
  prompt, each value escaped as a TOML string.
- **pi**: pi has no per-launch MCP config flag, and its project `.pi/mcp.json`
  loads only under `--approve`, which DevFlow never passes. So DevFlow writes
  `.devflow/ask-NN.mcp.ts`, a one-line pi extension that registers the stdio
  server `devflow` (the flags above plus `--hold-cap-secs 900`, `exposure:
  "direct"`, `timeout: 960`), and passes `-e <that file>` before the prompt;
  `--no-approve` stays, so the project's own `.pi/` resources still do not load.
  pi lists the tool as `mcp__devflow__devflow_ask`.

The client waits 60 s longer than the server holds a call, so the server's
result arrives first. claude holds its call until the question is answered or
the gate timeout `T` ends it. codex and pi hold one call 15 minutes (900 s) at
most: the call then returns a `pending` result naming the question id, and the
agent calls `devflow_ask` again with that id, while the question stays open at
its gate the whole time. Their client timeout is therefore 16 minutes (960 s),
not `T + 60`; pi's own default (60 s) would cancel the call. How pi's model
answers a `pending` result has not been observed. `T` still counts from the question's first call: a question
unanswered for `T` is closed as `timed_out` whether or not a call holds it.

Token cost: the cap bounds each held codex call, not codex's polling. While it
waits, codex polls the held call about every 21 s; one 15-minute hold was
measured once at 1,346,920 input tokens (1,306,880 of them cached). So an
unanswered codex question costs at least that per 15 minutes held, re-calls
included, until it is answered or `T` ends it. Nothing past 15 minutes was
measured. claude made no model request while waiting, and neither did pi over
one 15-minute hold (the same two model turns as an instant call). No launch passes `--strict-mcp-config` or
turns off a global server: your own MCP servers stay on, and DevFlow adds one
server and removes none. The server name `devflow` is reserved for DevFlow; do
not give one of your own servers that name. A global server that fails to start
is the agent's own startup error, as it is outside DevFlow.

Because the server is the runner's own binary, reinstalling DevFlow while a run
is live can leave the binary path pointing at a removed or changed file. The
tool is then unavailable, and the agent falls back to reporting the checkpoint
in its result.

antigravity has no registration yet, so `devflow
start`, `resume`, a fallback handoff and every stage launch refuse it before
any agent process starts, with a message naming the agent and `devflow_ask`.
Its registration is backlog 999.248. Every registration file DevFlow writes
is under `.devflow/`, never in the project tree. `devflow discard --phase N`
removes the phase's `.devflow/ask-NN.mcp.json` and `.devflow/ask-NN.mcp.ts`.

## Question events

Each question leaves its record in `.devflow/events.jsonl`. Every line has the
usual `v`, `ts`, `phase` and `event` fields, and these:

| Event | When | Fields |
|---|---|---|
| `question_asked` | the question's gate opened | `stage`, `question_id`, `gate_id`, `kind` (`decision`, `blocking-human` or `discuss`), `question`, `options` (each `{id, label, description?}`), `context`, `recommended` |
| `question_answered` | `gate answer` reached the agent | `stage`, `question_id`, `gate_id`, `answer` (`{option_id}` or `{text}`), `policy` (`operator_via_gate`; `auto_answer` for an auto-answer, `standing_answer` for a standing answer, both with no `gate_id`), `answered_by` |
| `standing_answer_skipped` | standing answers matched the question but did not answer it, after its `question_asked` | `stage`, `question_id`, `reason` (`conflict`, `option_not_offered` or `recommendation_differs`), `rules` (rule names in file order: for `recommendation_differs`, the rules whose recommended option differs; otherwise every matching rule) |
| `auto_answer_fallback` | auto-answer could not score the question or its impact, beside its `question_asked` once the gate opened | `stage`, `question_id`, `run_started_at`, `reason`, `detail` |
| `question_closed` | the question ended without an answer | `stage`, `question_id`, `gate_id`, `reason`, `closed_by` (the responder for `aborted_by_operator`, otherwise null) |

The `question_closed` reasons:

- `cancelled_by_client`: the agent cancelled the call.
- `client_disconnected`: the agent's connection to the server ended.
- `terminated`: the server was sent SIGTERM or SIGINT.
- `run_stopped`: the run was stopped.
- `runner_gone`: the run's runner was no longer live.
- `timed_out`: no answer came within the gate timeout.
- `aborted_by_operator`: `gate abort`.
- `agent_exited`: the runner closed a question gate the stage's agent left
  open.
- `closed_on_resume`: `devflow resume` closed a leftover question gate.

A question has a `question_answered` or a `question_closed`, never both, so an
aborted question has a `question_closed` and no `question_answered`. `devflow
history` pairs the three events by `question_id`, and shows `not yet answered`
for a question that is still open.

**Abort.** `gate abort` on a question ends the run. The question server records
the abort in the run state (`abort_requested`) before it closes the gate, then
tells the agent the question closed with `aborted_by_operator`. Once the agent
exits, the runner ends the run the way any gate abort does: one
`workflow_aborted` event, no saved state left, and no further stage launched.
The abort removes the state file, so no later `start` or `resume` aborts
again.

**A question its agent left open.** A killed server cannot close its gate.
After every agent exit, the runner closes a question gate still open at the
stage and records `question_closed` with `agent_exited`. If you answered that
gate with `gate abort` before the server read it, the runner applies the abort
instead: it records `aborted_by_operator` and ends the run. `devflow resume`
records `closed_on_resume` for a leftover question gate before it closes it,
and reports any answer it sets aside; the rerun asks again. Neither path
touches a gate of any other kind.

**What is stored.** `question_asked` keeps each question's full text, options
and context in `.devflow/events.jsonl`. That file stays on this machine,
in the project's `.devflow/` directory. It is also the record Phase 54 reads its question corpus from.

## Auto-answer (Jev)

With auto-answer on (`devflow.toml`'s `[auto_answer]` table; its keys are in
[the configuration guide](docs/guides/configuration.md#auto-answer-auto_answer)),
`devflow __ask` sends a `decision` or `discuss` question to TypeSafe's Jev
model before it opens a gate. A `blocking-human` question is never sent: it
always goes to you. A question with only one option is not sent either, since
Jev could only pick that option: it goes to you as `single_option`. Jev returns two scores: the probability that you would
take an offered option at all (checked against `pre_check_threshold`) and the
probability of the option it picks (checked against `threshold`). When both
scores are at or above their thresholds, Jev would decide the question, and it
goes through two more steps:

1. **Material impact.** A second Jev call scores how much the answer affects the
   project's architecture or primary functionality, or the safety of someone's
   work or data. At or above
   `impact_threshold` the question goes to you as `material_impact`, however
   sure Jev is of the option. When the impact cannot be scored it goes to you as
   `impact_check_failed`.
2. **The random test.** A share of what is left goes to you as a test
   ([Tests and recalibration](#tests-and-recalibration)). A material question is
   never a test.

Auto-answer answers the rest with Jev's option and no gate opens. Any other
result opens the question gate as before. While an error in `[auto_answer]`
leaves no threshold in force, every question goes to you without a request.

**Key and endpoint.** The key is read from `TYPESAFE_API_KEY` in the
environment of the agent's `devflow __ask` server; it is sent only as the
request's bearer header, never on a command line, and never written to an
event, `status` or an error. `TYPESAFE_BASE_URL` overrides the endpoint; it may
only be TypeSafe's API host over https or a loopback address, and anything
else is refused (the `endpoint_refused` fallback below). The Jev call connects
straight to that address: `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` are not
used, so where TypeSafe is reachable only through a proxy, every question falls
back as `unreachable`. A redirect is not followed: it falls back as
`http_status` (for example `HTTP 302 unexpected status`).

**Your time first.** Jev never uses the time you need to answer: its two calls
together get `timeout_secs`, or the question's time left less a reserve kept for
the gate when that is shorter. A call with less than 1 s left is not made
(`ask_budget_spent`), so with `timeout_secs = 1` the impact call never runs and
Jev decides nothing.

**When auto-answer cannot answer.** Every failure sends the question to you,
and appends an `auto_answer_fallback` event naming the reason, beside the
question's `question_asked` once its gate opens (a call that times out waiting
for the stage's ask lock opens no gate and writes neither). A failed impact call
writes the same event, with a `detail` that starts `impact check:`; its question
keeps the scores of the first call. The reasons:

| Reason | Meaning |
|---|---|
| `no_api_key` | `TYPESAFE_API_KEY` is not set; no request is sent |
| `endpoint_refused` | `TYPESAFE_BASE_URL` is neither TypeSafe over https nor loopback; no request is sent |
| `unreachable` | the endpoint could not be reached |
| `timeout` | no reply within the time the call had |
| `http_status` | an error status, recorded as `HTTP <code> <reason>` (for example `HTTP 429 rate limited`), never the reply's text |
| `unparsable` | the reply is not JSON, or lacks a field or a probability it must carry |
| `model_mismatch` | the reply names a model other than the configured `model` |
| `ask_budget_spent` | less than 1 s was left for the call, of the question's time or of `timeout_secs` |
| `ledger_unwritable` | auto-answer's answer could not be appended to the event log, so it was not given |

**In `status`.** When `devflow.toml` has an `[auto_answer]` table (or a
leftover `[triage]` table, or does not parse), `status` prints one
`auto-answer:` line for the project: `on (Jev, threshold T, pre-check P)`;
`on (Jev), escalating every question (no threshold)`; `on (Jev), every question
comes to you: this model has no default thresholds; …`; `off (enabled = false in
devflow.toml)`; `off (devflow.toml does not parse)`; or `off (devflow.toml
[triage] was renamed to [auto_answer])`. Without any of these there is no line.
With auto-answer on, the [thresholds](#thresholds) and
[recalibration](#tests-and-recalibration) lines follow it. Each phase whose run fell back or has auto-answer off gets its own
`auto-answer:` line, by precedence: `fell back to the operator N time(s) this
run; last: <reason> (<detail>)` when this run (the `auto_answer_fallback` events
whose `run_started_at` is the run's `started_at`) fell back; or `off for this
run (--no-auto-answer)`. When `TYPESAFE_BASE_URL` names a host other than
TypeSafe's, an `on` or `fell back` line ends `via <host>`.

**The record.** A question auto-answer answered has a `question_asked` with no
`gate_id` and a `question_answered` with policy `auto_answer` and `answered_by`
`auto:jev`; every `question_asked` auto-answer scored carries an `auto_answer`
object with its outcome, scores, thresholds and the pinned model id, and, when
they apply, `impact`, `impact_failure`, `audit_draw` and `audit_rate`, and the
`recalibration_run_id` of the run it counts for. `devflow ledger
<phase>` lists the decided and escalated questions with Jev's scores (`--json`
adds the model id), and `devflow ledger override` replaces an answer (see
[Commands](#commands)).

**Renamed in 4.0.** A `devflow.toml` still holding `[triage]` gets a warning
and the status line above, and the old table is never read. Event logs written
before the rename (`triage` object, `triage:jev`, policy `triage`,
`triage_fallback`) are still read, so their answers stay out of the labels.

### On the gate

`devflow gate show`, `devflow status` and the pending-gate block of `devflow
status --verbose` print one line under an open question that says what Jev did
with it:

| Line | Meaning |
|---|---|
| `Jev never saw this question: <why>` | it was not sent: auto-answer is off for the project or the run, only you may answer it, a standing answer sent it to you, it has a single option, it could not be sent, or no threshold is in force |
| `Jev scored this question, sent to you: <why> (<scores>)` | for example `material impact (impact 90%, limit 50%; Jev 97% for its top option, needs 92%; pre-check 78%, needs 37%)` |
| `this is a test: Jev's pick is hidden until you answer (<scores>)` | Jev would have decided it, and the random draw sent it to you |
| `Jev could not answer, so there is no score: <why>` | the call failed or was not made |
| `Jev's answer could not be recorded, so it was not used` | Jev decided it, but the event log could not take the answer |
| `this gate has no record of Jev, …` or `this gate's record of Jev cannot be read, …` | whether Jev saw the question is not known |

Until you answer, no DevFlow command names the option Jev picked, so the pick
cannot anchor your answer. That holds for every question without an answer, not
only a test, and also for one that closed unanswered, since a rerun asks it
again under a new id.
The scores and thresholds do show, in `devflow ledger` (text and `--json`) and
`devflow history --verbose` too. The event log and the gate file themselves hold
the pick. After you answer, `devflow gate answer` names it and says whether you
agreed.

### Thresholds

You set the thresholds by hand; DevFlow never changes or proposes one. For each
of `threshold` (option), `pre_check_threshold` and `impact_threshold`, the value
in force is the `[auto_answer]` key in `devflow.toml`, or the code default when
the key is absent: 0.92, 0.37 and 0.5.

The defaults were measured for `jev-1.14.0` and are in force only for it. Any
other `model` has none: Jev scores each question but every one comes to you,
until `devflow.toml` sets all three keys.

With auto-answer on, `devflow status` names each value and where it came from:
`auto-answer thresholds: option 0.96 from devflow.toml, pre-check 0.37 from
default, impact 0.5 from default`. A key with no value reads `unset`; an
`impact_threshold` that is not a number in [0, 1] reads `invalid in
devflow.toml`, and every question Jev would decide comes to you.

`.devflow/calibration.jsonl`, written by earlier releases, is left in place and
no longer read, so an old proposal or approval changes nothing.

**Changing a value together with a new build.** A `devflow __ask` server keeps
the binary it was started with but reads `devflow.toml` again at every question,
so a new value also reaches servers that run the old build. In this order:

1. Install the new build, and check that the version the installed binary
   prints names its commit.
2. Check that no unfinished run reads the `devflow.toml` you are about to
   change. A run reads the one in the `project_root` of its
   `.devflow/state-NN.json`, which is the project's main checkout, not the
   phase's worktree. Wait for such a run to end or to start its next stage; do
   not kill it.
3. Edit the file, and check the values and their sources in `devflow status`.

### Tests and recalibration

**The random test.** `audit_rate` (10% by default) is the share of the questions
Jev would decide that go to you at a normal gate instead, so Jev keeps being
measured on exactly the questions it answers. Every question that gets that far
records its `audit_draw` and the `audit_rate` in force on its `auto_answer`
object, drawn or not; a test has outcome `audit` there, and is listed under
`audited` in `devflow ledger --json`. `audit_rate = 0` turns the tests off, and
then only your overrides of Jev's answers count as results.

**What counts as a result.** At most one per question, by its answer after any
overrides:

- A test you answered with Jev's option is a pass, with another option a miss.
- A question Jev decided is a miss once you override it to another option;
  overriding back to Jev's option takes the miss away.
- An answer in your own words is no result, since Jev could not have picked it.
  Neither is a test a delegated agent answered (`agent:<name>`), even after an
  override, nor any question of a phase in `exclude_label_phases` or of a
  discarded run. `devflow cleanup` keeps a finished run's results; `devflow
  discard` drops them, also for a run that finished (#643).

**Two misses in five.** When two of the last five results are misses, the next
question Jev would score starts a recalibration run; two misses are enough even
before there are five results. A question Jev is still scoring or checking for
impact when the second miss comes is not decided either: it comes to you. Unless
a call to Jev failed or the impact check sent it to you, it also starts the run
if no other question has, and counts for it. Until a question has started
the run, `devflow status` shows `recalibration: due; the next question Jev scores
starts a run`. The count is per model and starts again when a recalibration run
ends and when `threshold` or `pre_check_threshold` changes. Questions asked
before the first build with this rule never count. A model with no default
thresholds starts no run until `devflow.toml` sets all three
([Thresholds](#thresholds)). An invalid `impact_threshold` does not stop a due
run.

**The recalibration run.** Jev stops deciding and only scores: every question it
scores comes to you as `recalibrating`, with no impact call and no test draw,
until you have answered 20 of them with an option or in your own words. Standing
answers still answer and `blocking-human` questions still come to you unscored.
`devflow status` shows `recalibration: 19 of 20 answers; Jev only scores and
decides nothing until all 20 are in`.

The run ends by itself at the 20th answer, and the next question is decided
again on the thresholds in `devflow.toml`. The line of that `devflow gate
answer` says `your answer ended recalibration and Jev resumed`; when the answer
is not on record yet as the command returns, it says that is not known yet and
names `devflow status`. Changing `model` ends the run at the next question Jev
scores, without a table.

**The agreement table.** Once the run has ended, `devflow status` shows it until
the next one starts: for each option score and each pre-check score that
occurred, how often you took Jev's option at that score or above, for example
`option score 0.97 or more: 10 of 10 (100%)`. An answer in your own words counts
as not taking it. The table uses your first answer to each question; a later
override does not change it. The table is only for you to read: nothing in it
changes a threshold, and DevFlow suggests none. If it says Jev is wrong too
often at your threshold, raise `threshold` in `devflow.toml`.

**When recalibration is unavailable.** The run's records are in
`.devflow/recalibration.jsonl`, and the answers are counted from
`.devflow/events.jsonl`. While either cannot be read, a single damaged line
included, Jev only scores (`recalibration_unavailable`) and `devflow status`
says `recalibration: unavailable, so Jev only scores and decides nothing:
<why>`. Repair or remove what it names. A cause that passes, such as a busy lock,
affects that one question and shows only on the ask server's stderr, not in
`devflow status`.

Do not delete `.devflow/events.jsonl` alone: once a recalibration run is on
record, its records refer to questions in that log, and Jev only scores until
`.devflow/recalibration.jsonl` is removed too. Removing only
`recalibration.jsonl` forgets the run but not the misses that started it, so the
next question can start a new one.

## Standing answers

A `[[standing_answer]]` rule in `devflow.toml` (its keys and matching are in
[the configuration guide](docs/guides/configuration.md#standing-answers-standing_answer))
answers a matching question before auto-answer, with no gate and no Jev call,
whether auto-answer is on or off. A `blocking-human` question is never answered
by a rule.

**The record.** A question a rule answered has a `question_asked` with no
`gate_id` and a `standing_answer` object (`name`, `option_id`: the rule and the
option it chose), and a `question_answered` with policy `standing_answer` and
`answered_by` `rule:<name>`. `devflow ledger <phase>` lists it in its own
**Standing answers** section (`--json` key `standing`), with a `standing
answer: <name> chose <option>` line; `devflow history` shows the answer row.

**When a rule does not answer.** A question whose text matches a `recommended`
rule but whose recommendation is another option, or none, goes to you at a
gate and is never auto-answered. When matching rules disagree (`conflict`) or
a rule's option is not offered (`option_not_offered`), the question goes on as
if no rule matched. Each case appends a `standing_answer_skipped` event
(`recommendation_differs` for the first) naming the reason and the matching
rules, shown in `devflow history --verbose` as `standing answer skipped for <id>:
<reason> (<rules>)`.

**Undo.** `devflow ledger override <phase> --question-id <id>` replaces a
rule's answer like any other. Rule answers never teach auto-answer (D-01): a
`rule:<name>` answer is never a corpus label or a precedent; your override of
one is. No shell verb can record a rule answer: `DEVFLOW_ANSWERED_BY=rule:*` is
refused.

## Run shape

Every run is a systemd user unit named from the project and the phase,
`devflow-<digest>-NN.service`, where `<digest>` is 16 hex digits derived from
the canonical project root. One project's phase therefore always names the same
unit, and systemd refuses a second active one. `devflow start` and `devflow
resume` launch it with `systemd-run --user`, which returns once the unit's runner
holds the phase's run lock and has reported ready; each then waits up to 8 s for
the run's next stop and exits 0, 1 or 75 like `devflow wait`, printing that one
line (the bound covers that wait, not the launch). A unit whose last run
failed stays loaded, reading `failed`, until systemd collects it, and
systemd-run refuses a unit still loaded, so the launch first runs
`systemctl --user reset-failed` on a unit that reads `failed` (a reset that
fails is warned about and the launch goes on). The unit runs the hidden
`__runner` subcommand in the project root: it runs the stages, waits at gates
and advances. It receives the caller's environment variables by name, so no
value appears on a command line. A launch that fails names the unit and
systemd-run's error; `start` then leaves no state behind, so it can be run
again, and `resume` marks the run stopped again. On success both print the
unit and how to watch it:

```
started phase 15 in supervise mode as user service devflow-<digest>-15.service
  status:     devflow status
  watch live: devflow logs --phase 15 -f
```

- **Watch** with `devflow logs --phase N -f` (the agent's captured output) and
  `devflow status`, from any shell. `systemctl --user status <unit>` shows the
  unit itself.
- **Answer gates** with `devflow gate approve` or `devflow gate reject` (or
  `gate abort`) from any shell; the runner picks the answer up ([Answering
  gates](#answering-gates)).
- **Stop** with `devflow stop --phase N [PROJECT]`, which stops the unit (see
  its row under [Commands](#commands)); `devflow resume --phase N` continues a
  stopped run as a new unit.
- **Lingering.** Without lingering, the user manager ends at logout and every
  run under it ends with it. `start` and `resume` warn when lingering is off
  (`warning: lingering is off for this user, so the run ends at logout`),
  naming `loginctl enable-linger`, and launch anyway.
- **No user manager, no launch.** On a host where no systemd user manager
  answers (none runs for the user, or this shell cannot reach it because
  `XDG_RUNTIME_DIR` is unset or not the user's own), `start` and `resume`
  refuse with systemctl's error and write nothing. There is no fallback launch
  without a unit.

## Run liveness

Whether a phase's run is live has one answer: its runner lock,
`.devflow/.runner-NN`, and then its unit. The runner holds the lock for its
whole life, and the kernel lets go of it when the runner exits, however it
ends. `devflow status`, `doctor`, `stop`, `cleanup`, `discard`, `start` and
`resume` read the lock first: a held lock is a live runner, whatever the state
file says. With the lock free they read the phase's unit
(`devflow-<digest>-NN.service`, see [Run shape](#run-shape)): a unit that is
neither `inactive` nor `failed` is a runner still exiting. When no systemd
user manager runs for the user, the lock alone answers and the verb says so on
stderr (`checked by its runner lock only`). A lock that cannot be probed, or a
unit whose state cannot be read, is an error, never read as free or inactive.
No verb reads the agent pid file or a supervisor socket to decide whether a run
is live.

`devflow status` names each phase's run with one word and the verb that
applies (`phase N: <word> — …`):

| Answer | Meaning | Verb |
|---|---|---|
| `live` | The runner lock is held. The line gives the runner's pid when its record reads, and the stage; a run waiting at a gate says so | At a gate, `devflow gate approve N` or `devflow gate reject N --note <reason>`, and at a `human_needed` or `disagreement_over_human_needed` gate also `devflow gate signoff N --stage validate --gate-id <id> --note <sign-offs>`; at a question gate, `devflow gate answer N --gate-id <id> (--option <id> \| --text <answer>)`, with the ids `devflow status` prints; otherwise watch it with `devflow logs --phase N -f`. End it with `devflow stop --phase N` |
| `live (stopping)` | The lock is free and the unit is not yet inactive: the runner is exiting | Wait for it to stop, or `devflow stop --phase N` |
| `finished` | The run finished after Validate and met any review requirement | Close the phase out, then remove the run with `devflow cleanup`, which keeps its results for [recalibration](#tests-and-recalibration) |
| `stopped` | The run recorded a stop | `devflow resume --phase N` (`--agent <other>` while its recorded delivery canary refuses the agent), or `devflow discard --phase N` |
| `crashed` | No runner, and the run neither finished nor stopped, so nothing advances it; the line says when a gate was pending | `devflow resume --phase N`, or `devflow discard --phase N` |
| `idle` | The state's `devflow start` never prepared the run | The `devflow start --phase N …` line it prints |
| `debris` | No state, and gate files remain with nothing waiting on them | `devflow discard --phase N` |
| `unloadable` | The state file does not load | `devflow discard --phase N` |
| `error` | Whether a run is live could not be read; the line gives why | Fix what it names; nothing is guessed |

How the other verbs use it:

- **`devflow start` / `devflow resume`** refuse while the runner lock is held,
  naming `devflow stop --phase N`, and when the answer cannot be read. A unit
  still stopping is waited out, for up to 15 s, under the phase's holder, and
  then read again. They also refuse while another foreground DevFlow process
  holds `.devflow/.holder-NN`.
- **`devflow cleanup`** reads each phase under its holder. A unit still stopping
  is waited out as `discard` waits, then read again. A phase whose runner lock is
  held is a live run: it is kept and named on stderr with `devflow stop --phase N`
  (and the runner's pid when it reads), and keeping it is not a failure, so it does
  not make the exit non-zero (#497). A phase whose answer cannot be read, whose
  unit does not read inactive within the wait, or that another verb holds is kept
  and named on stderr too; cleanup goes on to the next phase and exits non-zero at
  the end, as it does when a removal fails. What it removes from a phase no run
  holds is the `devflow cleanup` row's rule; the rest it keeps names
  `devflow cleanup` again for a finished run, otherwise `devflow discard --phase N`,
  or `git worktree remove <path>` for a worktree no run record names that is not a
  phase's derived worktree, or whose phase has a finished run.
- **`devflow discard`** refuses the same, removing nothing, after waiting out a
  stopping unit as `start` does.
- **`devflow doctor`** reports a phase whose answer could not be read
  (repair `devflow status`, which prints the error; the finding names no path)
  and a phase no runner runs that is neither stopped nor finished (repair
  `devflow resume --phase N`, or the `devflow start` line a run its `start`
  never prepared needs). A live or stopping runner, and a stopped or finished
  run, are not findings. No repair names `resume` while the runner may be live.
  `doctor --json` gives each finding a `runner` object: `liveness` (`live`,
  `stopping`, `not_live` or `error`) and the runner's `pid` when its record
  reads. It also warns about a held
  state write lock, naming its holder, and lists set-aside gate answers.
- **`devflow stop`** stops the unit; see its row under [Commands](#commands).

**Where the cache lives.** A launch registers its project under
`registry::cache_dir()`: the cache directory is `DEVFLOW_CACHE_DIR` when set, then `$XDG_CACHE_HOME/devflow`,
then `~/.cache/devflow`. A launch with none of `DEVFLOW_CACHE_DIR`,
`XDG_CACHE_HOME` and `HOME` set fails (`cannot resolve DevFlow's cache
directory for this launch`).

**Signals.** `SIGTERM` or `SIGINT` sent to the runner ends a running agent,
launches no next stage, and records `stopped`. A runner waiting at a gate
closes the gate and records `stopped`, so the run stays resumable. `devflow
stop` sends them through the unit's manager.

`devflow stop` records a stop intent for the launch it stops
(`.devflow/stop-intent-NN.json`, removed when it returns), and the runner reads
it when it records the stop (#531). A stop no such intent names (systemd
ending the unit, a hand `systemctl --user stop`, a raw `kill`) reads as
unexpected: the reason names systemd's unit `Result` when it is not `success`
(`stopped by systemd (oom-kill), not by devflow stop: …`). Otherwise the reason
names the signal that ended the run, as in `stopped by SIGTERM from outside DevFlow: no devflow stop was running`
or the same message with `SIGINT`. The
`runner_stopped` event carries `unexpected`, `cause` and `unit_result`, `wait`
reports it as a failure, and the notify hook fires once with `unexpected` set.
The runner unit sets `OOMPolicy=continue`, so the kernel OOM-killing one of
the agent's children (an MCP server) does not stop the run; the agent sees
that tool die.

**Platform.** A run needs a systemd user manager ([Run shape](#run-shape)).
DevFlow is unverified on macOS: no macOS host or CI has run it.

**Upgrading from 2.x.** Install a 3.x or later binary only while no 2.x run is
live; it makes no promise about a 2.x state.json, which may fail to load.

## Preflight refusals

Checks `devflow start` performs, in order, before it scaffolds anything (a
worktree, a feature branch, or the run's state). The refusals over a live,
finished or incomplete run and over leftovers come after the first of them and
are in the `devflow start` row under [Commands](#commands):

| Check | Condition | Operator action |
|---|---|---|
| Git work tree (56 D-11) | The project directory is not in a git work tree, or git cannot say. Checked before the user manager is asked, and nothing is written there | Run `devflow start` in the project's repository, or give it that path |
| Agent binary present | The agent's executable (`claude`/`codex`/`pi`) is not found on `PATH` | Install the agent, or run `devflow doctor` |
| Agent can see `devflow_ask` (Phase 53) | `--agent` or `--fallback-agent` is antigravity, which has no MCP registration (backlog 999.248) | Use `--agent claude`, `--agent codex` or `--agent pi` |
| The base is a local branch (56 D-11) | No local branch has the base's name, `develop` included when nothing names a base; or the name is `main`, is blank or begins with `-` | `git branch develop refs/remotes/origin/develop` when this clone has `origin/develop`, otherwise `devflow init` or `--base`; for a base you named, create it or correct the name |
| The base is current with origin (25e) | The base has diverged from `origin/<base>`, or is behind it and checked out somewhere. A base that is behind and checked out nowhere is fast-forwarded instead. With no `origin`, or no `origin/<base>` to compare with, `start` warns and goes on. It does the same, and fetches nothing, where `refs/remotes/origin/<base>` is a symbolic ref, and names the command that removes it | Run the command the refusal names. Where a worktree of the project holds the base, that is, from the project root, `git -C <path> merge --ff-only refs/remotes/origin/<base>` for a base that is behind, and `git -C <path> merge refs/remotes/origin/<base>`, or a pull request for a protected base, for one that has diverged. Where that command would replace your untracked `devflow.toml`, the refusal asks you to move the file aside first. For a base named `@`, which git reads as `HEAD`, it names no checkout |
| Phase reachable from the base (23f) | Phase N's ROADMAP heading is missing from the base. Both forms count, `### Phase 7:` and `### Phase 07:` (`### Phase 7.1:` and `### Phase 07.1:`), and the refusal names both (#478, #556). A missing `.planning/phases/NN-*/` directory is named beside it but does not refuse by itself. Skipped if the base has no `.planning/ROADMAP.md` at all | Merge the branch carrying the phase's planning artifacts into the base, then re-run |
| The base has a planning config (56 D-10) | In `--mode auto`: the commit the run would fork from has no `.planning/config.json`, or one that git cannot read, that does not parse, or that is not a JSON object. In `--mode supervise` the same finding is one `note:` line on stderr and the run starts | Commit GSD's config on the base, or run `devflow init`, with `--base <branch>` for a branch other than `develop`, to set DevFlow up on the branch that has it |
| Codex headless Plan | No longer a refusal (#330): codex runs discuss inside Plan and asks its questions through `devflow_ask`, like claude and pi, so phase N needs no `-CONTEXT.md` on the base before `--agent codex` | Answer the `discuss` gates as they open (`devflow gate answer`) |

`--dry-run` makes the same checks except currency and reachability, and says so.
It reads the planning config from the base's local tip, which it does not bring
up to date first.

### The run's base branch

A run forks from one branch, its base, and its own work is measured against that
branch. The base is `--base`, else `DEVFLOW_BASE_BRANCH`, else `base_branch` in
`devflow.toml`, else `develop`. The name always means the local branch, also
when a tag has the same name (#207). `start` brings the base up to date, resolves
it to one commit, checks that commit, forks from it and records the branch and
the commit in the run's state, so a base that moves after that changes nothing.

DevFlow does not merge a phase into its base. It only asks whether you have, when
`cleanup` or `discard` decides whether a branch is safe to delete.

**When the base branch is deleted during the run**, DevFlow measures the phase's
own commits (the commit counts, the review base, the check for plans without a
summary) from the recorded fork commit and prints a note that names the base. If
the phase branch was rebased since, that commit no longer belongs to it, and a
step that needs the measurement stops, naming the base and the commit; restore
the base branch to go on. A run started by 4.0.0-alpha.4 or older recorded no
fork commit, so once its base is gone its commits cannot be counted.

**`cleanup` and `discard` keep the branch while its base is gone.** A fork commit
cannot say whether work was merged, so both report that the branch cannot be
checked for a merge, because the base branch no longer exists. The way on is to
recreate the base where the phase's work was merged, then run the same command
again:

```bash
git branch <base> <commit>
```

Choose a commit that really holds the merge. A base recreated at the phase
branch's own tip makes the branch read as merged, and it is then deleted.
`--delete-unmerged-branch` does not get past a missing base: it accepts the loss
of commits the listing counted, and here none could be counted. When no run
state records a base, both compare with the project's base and name it.

**A run on another phase's branch.** `--base feature/phase-NN` works while that
phase is unmerged, also while its worktree has the branch checked out: the run
starts, and its commits and its review are measured from that branch. The rest is
not covered yet. "Merged" then means merged into that phase's branch, not into
`develop`; `cleanup` does not keep a branch because another run has it as its
base; and choosing the base of the pull request is up to you.

## Answering gates

When a gate fires you'll get the notify hook (below), and `devflow status` names
the kind of gate the run waits at. For a verification gate its headline says
`waiting for you: gate: gaps found`, and `devflow status --verbose` says
`gate: pending (gaps found)` (#459). In the same places a failed stage reads
`stage failed` and a rate limit `usage limit`; a preflight gate has no word of its
own (`waiting for you: gate`, `gate: pending`). Answer from any terminal:

```bash
devflow gate list
devflow gate approve 15 --note "lgtm"
devflow gate reject 15 --note "tests are thin, tighten coverage"   # fix and relaunch
devflow gate abort 15 --note "wrong direction"                     # ends the run
```

There are three answers. `gate approve` runs what the gate's text says approve
does, which is not always the next step forward: at `gaps_found` it runs a
gap-closure pass and does not finish the run. `gate reject` always means
fix and relaunch: the run stays alive. `gate abort` is the only answer that
ends the run. A note's wording never changes which one it is, so a rejection
that reads "do not abort, fix the test" relaunches the stage. An answer that
both approves and aborts is refused when it is written. A Validate gate where
GSD reads `human_needed` also takes `gate signoff`, which records the
operator's sign-offs (below).

### What each answer runs

Every gate's context opens with one sentence that names what each answer runs
on that gate, or that it is not offered, and that abort ends the run. The cause
follows it, so the notify hook, the pending-gate banner and `gate list` show
the way on first. `gate approve`, `gate reject` and `gate abort` print the same
route (a `route:` line) once the answer is written. The sentence and the print
come from the routers the supervisor dispatches through, read over the gate
file's kind and the run's recorded delivery canary (and, for a verification
gate, GSD's status), never from the gate's text. An answer the supervisor would
refuse is refused by the command before anything is written: it exits non-zero and names the answers that apply.

**Verification gates** are the gates opened over a GSD status or a failed GSD
read: `clean_pass`, `gaps_found`, `reverify_needed`, `human_needed`,
`disagreement_over_passed`, `disagreement_over_human_needed`,
`ambiguous_verdict`, `failure_cap`, `reader_failure` and
`no_gap_closure_plan`. Approve reads GSD's verification status again when the
supervisor picks the answer up, and routes on that fresh read, never on the
status the gate was opened over:

| Fresh GSD status | Validate pass on the current commit, over a clean tree | Auto mode, after Validate | Approve |
|---|---|---|---|
| `passed` | yes | [route on review status](#external-review-before-a-run-finishes) | [route on review status](#external-review-before-a-run-finishes) |
| `passed` | no | gate | run Validate again |
| `gaps_found` | any | the gap-closure loop | the gap-closure loop: Plan `--gaps`, Code `--gaps-only`, then Validate. It does not finish the run |
| `stale` or `missing` | any | Code: the plans not yet executed, else [the re-verify pass](#how-validate-decides) | the same |
| `human_needed` | any | gate | read again; the gate reopens with the fresh facts |
| no answer (a reader failure) | any | gate | read again; the gate reopens with the fresh facts |

The gate's text says the same in words, for the status the gate opened over
(#541). At `gaps_found` it reads: "approve: GSD's status is `gaps_found` (gaps
remain), so approve runs a gap-closure pass (Plan `--gaps`, Code `--gaps-only`,
then Validate) and does not finish the run (approve reads GSD's status again; if
it has changed, the new status decides)". At `stale` and `missing` it says that
approve relaunches Code for the plans not yet executed, or for a re-verify pass
when there are none, or opens a gate if the plans cannot be read (#655). Where no
status could be read, and at
a `no_gap_closure_plan` gate, it says that approve "does not accept this result"
and continues from what GSD's status then is. `gate show`, `gate list` and the
pending-gate block of `status` print this text. `devflow wait` prints a short
form of it, `approve runs a gap-closure pass; it does not finish the run`, which
the gate file holds under `approve_clause`; a gate opened by an older DevFlow has
none. Both are written once, when the gate opens, and the read at pickup is what
decides. [External review](#external-review-before-a-run-finishes) gates keep
their own text.

In supervise mode every Validate ends at a gate. So does an ambiguous verdict
in auto mode, over every status in the table: it counts no Validate failure, so
the gap-closure loop or the re-verify pass would have nothing to bound it. An
approve follows the
Approve column whether the run is in auto or supervise mode, a `failure_cap`
approve included: that one restarts the count first. `gate approve` prints the
route the table gives over a read it makes itself, and says that the
supervisor reads again at pickup; a status that changes between the two reads
can route differently from the print.

A finish needs a fresh `passed` and a Validate pass recorded on the current
commit. A commit made during a gate wait sends approve back to Validate, and so
does an uncommitted change: a pass counts only on a clean tree, `.planning/`
included, and the gate names the dirty paths. A Validate that ran over a dirty
tree records no pass, so cleaning the tree afterwards does not revive one: the
finish needs another Validate over the clean tree. One case DevFlow settles
itself: when the agent passes, GSD reports `passed`, and the only uncommitted
changes are untracked, added or modified files in the phase's own directory
(`.planning/phases/<phase>/`, where GSD's code review, security audit and
verifier write), DevFlow commits them through GSD's commit, hooks included,
before it records the pass, reads GSD's status again on the commit, and writes
a `validate_artifacts_commit` event; the run routes on that second read.
DevFlow commits nothing, and the clean-tree rule decides as before, when a
change sits anywhere else (a staged GSD runtime file included), a file is
deleted, renamed or unmerged, git quotes a path (a non-ASCII name, a quote, a
backslash or a control character), a merge, rebase, cherry-pick, revert or
`git am` is in progress, or GSD resolves a planning directory other than the
project's own `.planning/`. Approving an
`ambiguous_verdict` gate no longer advances the run: an ambiguous verdict
records no Validate pass, so approve over `passed` runs Validate again, and a
Validate that stays ambiguous can finish only through a later clean pass.

GSD's own `/gsd-plan-phase`, run without `--auto` as DevFlow's Plan stage runs
it, writes `workflow._auto_chain_active` into `.planning/config.json` and does
not commit it. So in a project whose committed config lacks that key, the
first Validate gate names `.planning/config.json` as a dirty path; commit the
file once, and later Validates read a clean tree (GSD's later writes of the
same value leave it unchanged). A `devflow resume` runs DevFlow's existing
chain-flag repair before it relaunches, and when the flag is the file's only
difference from the branch's last commit the repair commits the file itself,
with a commit message and notice that say a killed run leaked the flag, which
is not so here (backlog 999.219, not fixed in Phase 52). `devflow start
--no-worktree` on a checkout that still holds that uncommitted write (from an
earlier run or a hand-run `/gsd-plan-phase`) commits it the same way when git
carries the write across start's branch checkout and the flag is the file's
only difference from develop; otherwise the checkout refuses and start fails
first, or the repair declines with a warning and the file stays dirty. That run
launches in the project checkout, and start makes no dirty-tree check before
the repair. `devflow start` runs the repair before its own Plan writes the key,
so a worktree run that is not resumed, or a `--no-worktree` run whose checkout
held no such write at start, needs the one manual commit. DevFlow makes no
other write for it and exempts no path.

Reject with a note runs `/gsd-quick` with the note, then Validate, on every
verification gate, `human_needed` included (#484). A reject whose note is empty
or only whitespace is refused. At either `human_needed` gate (`human_needed`
or `disagreement_over_human_needed`) the sign-off answer is `gate signoff`: it
runs `/gsd-verify-work`, GSD's own route for that status, with the note as the
sign-off results, then Validate (#409), and is refused with nothing written
unless a fresh GSD read returns `human_needed`. Abort ends the run.

Accepted limits, fixed upstream: a `gaps_found` report gone stale runs the
gap-closure loop, whose execute-phase re-verifies (open-gsd/gsd-core#6078); and
a quick fix to a file the report does not cover can leave GSD's `passed`
unchanged (open-gsd/gsd-core#6096), so the finish still needs a fresh Validate
pass on that commit.

**Status-less gates** read no GSD status, and none of them can finish a run:

| Gate kind | Approve | Reject with a note | Abort |
|---|---|---|---|
| `stage_failure` | retries the stage | relaunches the stage with the note | ends the run |
| `rate_limit` | relaunches the stage now on the same agent, into the same limit until it resets; for a gate that names no reset (`not_before` unset, the utilization stop among them), relaunches it now on the same agent | relaunches the stage with the note | ends the run |
| `stage_failure` on a run whose recorded delivery canary refuses its agent | stops the run; the way on is `devflow resume --phase N --agent <other>` | the same, and the note is kept for that resume | ends the run |
| `preflight` | relaunches the stage with the failed check overridden | not offered: refused | ends the run |
| `question` (answered with `devflow gate answer <phase> --gate-id <id> (--option <id> \| --text <answer>)`) | refused, naming `gate answer` | refused, naming `gate answer` | ends the run |
| a gate file with no `gate_kind` (a 3.x or hand-written file) | refused | refused | ends the run |

`--stage` is only needed when one phase somehow has several open gates.
`--gate-id <ID>` binds the answer to the gate `gate list` or `gate show`
displayed, and a gate opened since is refused; without it the command answers
the gate open now.

Every gate opened gets a fresh `gate_id`, named in its request file
`.devflow/gates/NN-<stage>.json`. An answer belongs to that one gate. `gate
approve`, `gate reject` and `gate abort` write it to
`.devflow/gates/NN-{stage}.{gate_id}.response.json`. Before they publish, they
move an answer in that gate's own slot that does not bind to it aside, so a
refused answer never blocks a valid one, and they refuse to overwrite an
unconsumed answer that does bind. With no registered waiter they write nothing
and name the repair.

To answer by hand, copy `gate_id` from the gate file and publish the same path
with the same body, renaming it into place so no reader sees it half written:

```json
{"gate_id": "<copied from the gate file>", "approved": true, "note": "lgtm"}
```

`approved` is `true` or `false`, and `note` is optional. Add `"abort": true`
(with `"approved": false`) to end the run; without the field the answer is not
an abort. Otherwise a rejection loops back to Code. A body with both
`"approved": true` and `"abort": true` is read as an abort, never as an
approval. `devflow gate list`
stops listing a gate once an answer bound to it is in its slot. A
process waiting at the gate reads its answer slot with a backoff (1s, 2s, … capped
at 60s, so a long wait costs few reads, and a stop is still seen within about a
second), claims the answer with `.devflow/gates/NN-{stage}.{gate_id}.ack.json`,
and moves on. The first process to publish that claim consumes the answer.

**Answers that do not bind.** An answer with a missing or other id, an
unparsable one, a legacy unkeyed `NN-<stage>.response.json`, or one left unused
when its gate closes is never consumed or deleted. It is set aside as
`NN-{stage}.{gate_id|noid}.{secs}.{pid}.{seq}.quarantined.json` and logged as
`gate_answer_quarantined` with its reason. `status` and `doctor` list it. A set-aside file persists until removed by hand:
nothing in DevFlow deletes it, so remove it once read.

**A late answer.** `DEVFLOW_GATE_TIMEOUT_SECS` ends the wait, not the gate, and
a run that timed out has ended at that gate. `devflow resume --phase N` reruns
the stage and asks again. It reports any unused answer it set aside, and any
answer that "was claimed, with no record that it was applied" (logged
`resume_found_unapplied_answer`; the event's name means that record is missing,
and the closed gate's claim is logged `gate_claimed_answer_removed`). The
answer's consumer may have ended before acting on it, or it may have acted with
the gate left open, so the line says only what is known, and the rerun asks
again either way.

## Rate-limit failover

A rate-limited stage gets one of two answers.

- **Failover.** The run has an unused member in its fallback rotation
  (`--fallback-agent`, repeatable, on `devflow start` or `devflow resume`, or
  `devflow.toml`'s `fallback_agents` list at `devflow start`), and the quota
  denial hit Plan, Code or Validate. The supervisor walks the rotation in order
  and hands the run to the first member that passes the handoff's preflight. It
  relaunches the stage in the same worktree, on the same branch, with the tree
  as it is: nothing is reset, stashed or cleaned. The relaunch continues the
  interrupted operation (an unfinished Plan, a gaps-only Code pass, a Validate)
  rather than the stage's default prompt. The hop records the agent the run
  left as spent and drops the new agent from the unused list, in
  `state-NN.json`, so a later denial hands the run to the next member. The
  rotation is walked once: there is no wrap-around, and a member is never the
  agent the run is on. A hop does not count toward the infra ceiling. A
  stopped run can take a new rotation with
  `devflow resume --phase N --fallback-agent <agent>...`, which may name an
  agent the run used before.
- **Rate-limit gate.** Otherwise the run waits at the stage's never-silent
  gate: no rotation configured, every member used, or every remaining member
  refused at the handoff. The full preflight runs again at each handoff,
  because the check at launch is best effort, so a member can still be refused
  there (its binary gone, say, or its health check not finishing within 5 s).
  A refused member records an `agent_handoff_refused` event, stays unused, and
  the walk goes on to the next. Once a run has spent an agent or refused a
  member, the gate says `the fallback rotation is exhausted` and names the
  spent and refused agents. It is the same gate as with no rotation: its reset
  time, its resume command and its one automatic relaunch are those of the
  agent the run is on, the last one denied. The gate shows in
  `devflow gate list` and `devflow gate show`, and fires the notify command.
  It is its own kind of gate (`gate_kind: rate_limit`). Its context leads with
  the routers' way-on sentence. When the denial named a reset more than 6 hours
  away, the first clause after it is the way to another agent: `devflow stop
  --phase N`, then `devflow resume --phase N --agent <other>` (always the
  placeholder: an agent the rotation left may still be limited, since its reset is
  not tracked, #582), then, on an exhausted rotation, the spent agents, with a
  warning that a spent agent may still be rate-limited, and the refused ones, then the reset as
  `the limit resets at <YYYY-MM-DD HH:MM> UTC, in <distance>`, then
  `devflow resume --phase N` for the same agent. The commands come before the
  lists on purpose, so a display cut keeps them (operator decision, plan 55-08). Within 6 hours, or with a reset already past, it is
  `devflow resume --phase N` (with `--agent <agent>` when the run is not on
  `claude`) first, then the reset in the same form (`the denial carried no
  reset time` when the denial named none), then the cause. `devflow gate abort`
  ends the run and clears its state, so it is not a way to another agent:
  `resume` refuses afterwards. On a `--mode auto` run, `devflow resume --agent`
  admits any agent with a `devflow_ask` registration (`claude`, `codex` or
  `pi`) that passes the handoff's preflight. `devflow gate approve N`
  relaunches the stage
  now, on the same agent, into the same limit until it resets
  (`relaunch_now`; with no reset known, the print says only that it relaunches
  now on the same agent); `devflow gate reject N
  --note <text>` relaunches it with the note in the stage's prompt
  (`relaunch_with_note`; an empty note is refused); `devflow gate abort N` ends
  the run. The run's recorded delivery canary does not change these answers.
  When the denial named a reset time, the gate file records `not_before` (the
  reset plus 60 seconds), and `devflow gate sweep` leaves the gate alone until
  then, however old it is. Waiting for quota does not count toward the infra
  ceiling, so it cannot abort the run.

  **The one automatic relaunch.** When the denial named a reset time, the
  waiting supervisor relaunches the stage by itself once `not_before` has
  passed with the gate still unanswered: it answers the gate as
  `devflow-rate-limit-timer` (the answer's `responded_by`), and the stage
  relaunches on the same agent, as an approve would. The wake is the reset plus
  60 seconds whatever the gate timeout. The gate keeps waiting past
  `DEVFLOW_GATE_TIMEOUT_SECS` when the reset is later, and the relaunch still
  happens at the wake. This happens at most once per run: the supervisor
  records `rate_limit_auto_relaunch_used: true` in `state-NN.json` before it
  writes the answer. If an operator answered first, the supervisor takes that
  answer and the flag goes back to false. A gate's answer is claimed once, so
  the timer and an operator answering the same gate launch the stage once.

  - A second denial after the automatic relaunch opens the same kind of gate.
    The gate records its `not_before`, but no timer is armed, and it waits for
    an operator.
  - A denial with no reset time is an ordinary blocking gate. Nothing is
    guessed and nothing relaunches by itself.
  - An operator's answer (`gate approve` relaunches now, `gate reject --note`
    relaunches with the note in the stage's prompt, `gate abort` ends the run)
    does not use up the run's one automatic relaunch. A later denial with a
    reset time still gets it.
  - A resume, a stop and resume, or a supervisor takeover after the automatic
    relaunch was used does not arm it again.
  - A crash after the supervisor recorded the flag leaves no automatic
    relaunch: nothing re-arms the timer or writes its answer again. Run the
    `devflow resume --phase N` command the gate names. `devflow resume` is
    refused while the waiting runner holds its runner lock, so it is the way
    on once that runner has ended. It closes the phase's gates and relaunches the
    stage itself.

  The timer's write is recorded as a `rate_limit_timer_fired` event (below).

**Routing on utilization.** With `rotate_at_utilization = <x>` in
`devflow.toml` (a number strictly between 0 and 1; there is no default, no flag
and no environment variable), the run moves to the next unused rotation member
before a denial. The check runs when the next stage launches: at a stage
boundary, and on a `devflow resume` without `--agent` that advances to the next
stage (after an `--until` or `devflow pause` stop) or relaunches Code after a
`devflow pause` halted a loop-back to Code (after Validate, or after a gate
answer's fix pass at Plan or Code), never in the middle of a stage. It reads
the finished stage's capture: the highest of
`rate_limit_info.utilization` and every `rate_limit_info.unifiedWindows.*.utilization`
on the last top-level `rate_limit_event`, skipping a figure whose `resetsAt`
has passed. Only a Claude run carries that telemetry, so a run on another agent
never routes early, and neither does a capture with no such event. At or above
the threshold, the rotation is walked as on a denial, and the handoff is
recorded as `agent_handoff` with reason `utilization` and the reading and
threshold as `utilization` and `threshold`; the agent left is spent, as after
a denial. Below it, or with no unused member, the next stage runs on the same
agent. When the rotation has members and every one is refused, the run waits at
a plain blocking gate in the stage it entered (`gate_kind: rate_limit`, no
reset time, so no timer). Its context opens with `Utilization reached
rotate_at_utilization (<reading> >= <threshold>) and every fallback member was
refused.`, then lists the spent and refused agents, `devflow resume --phase N --agent
<agent>` for the agent the run is on and `devflow resume --phase N --agent
<other>`, then every answer it accepts: approve continues the stage on the same
agent, reject with a note relaunches it with the note, abort ends the run (#575).
`devflow wait` and `devflow status` word it, like any `rate_limit` gate, as a
usage-limit gate (`waiting at its <stage> usage-limit gate`, `usage limit`, and
`usage limit — waiting for you` on the status banner), not as a rate limit, since
no limit was hit; `devflow history` names a `rate_limit` gate whose context gives
no reset time as `usage limit`. `wait` still exits 1. At a resume, which cannot open that gate in the foreground, the
same case refuses the resume before it writes anything, with the same facts. A
`rotate_at_utilization` a stage boundary cannot read skips the check with a
warning and a `utilization_check_skipped` event, and the run goes on; `start`
and `resume` refuse such a value up front.

**What the agent taking over is told.** After any handoff, the relaunched
stage's prompt ends with a block naming the agent it takes over from and why
(a quota denial, utilization over the threshold, a refused delivery canary, or
the operator's `devflow resume --agent`), and says the working tree may hold
that agent's uncommitted work, which it must not reset, stash, clean or check
out over. The block is rebuilt from `state-NN.json` at each launch, so a
restart between the handoff and the relaunch keeps it. A first launch carries
none of it.

**Codex quota denials.** A Codex stage whose final `turn.failed` carries one of
Codex's quota messages at the start of `error.message` (`You've hit your usage
limit`, `Your workspace is out of credits`, `Quota exceeded. Check your plan
and billing details.`, or `exceeded retry limit, last status: 429`) is
rate-limited, not failed, so it takes the rotation or the rate-limit gate like
a Claude denial. A Codex reset is a local time with no zone, so the gate
records no `not_before` and arms no timer. Any other `turn.failed` is still an
ordinary failure. A capture that also holds a Claude `system`, `user` or
`assistant` event, or an Antigravity `init` event (from a hook or a nested CLI printing to
the stage's stdout) is not read as Codex at all: its quota denial, any other
`turn.failed` and its result marker are left to the later checks, rather than
a stray Codex line overturning another agent's stage. Other foreign events do
not stop it being read as Codex (#592; #598 tracks reading captures by the
launched agent).
These strings come from the Codex CLI binary; no live Codex denial has been
captured yet.

**The denial archive.** For each stage capture, the first top-level
`rate_limit_event` whose `rate_limit_info.status` is neither `allowed` nor
`allowed_warning` is copied verbatim to
`.devflow/history/rate-limit-events/phase-NN-<stage>-<capture start ms>-<key>.json`
(`<key>` is the event's `uuid`, or a hash of the line). Capture pruning does
not reach that directory, so the first real denial of each capture survives as
evidence. `allowed_warning` is excluded because Claude emits it on every turn
past 75% utilization. The stage end reading the same capture again writes no
second file.
The archive is written when the stage ends, once its capture is final; a
capture still open to a reader left running past the bounded close is not
archived then. The next launch, before it rolls the capture into history,
archives a denial not yet kept as `phase-NN-unstaged-<capture modified ms>-<key>.json`
(with `-2`, `-3`, … after the milliseconds when that name is taken), so a
denial left by a runner that crashed or left the capture open is kept when
that archive is written. The archive is best effort: when the capture cannot
be read or the archive cannot be written, the rollover goes on, and the
capture is then pruned from history like any other. The warning it logs is a
tracing event, shown only when `RUST_LOG` names a filter. A capture whose
denial is already kept carries a `.denial-archived` marker beside it until it
rolls over, so a rollover retried after it failed archives that denial once
when that marker was written. A runner that dies between writing an archive and
its marker, or a marker write that fails, can still leave a second copy: the
rollover's `unstaged` file beside the stage end's, or a numbered one when the
`unstaged` name is already taken.

Only top-level events decide a rate limit: a subagent's rate-limit event or
`result` in the capture does not. A stage that went silent with no quota
denial in its capture ends as an idle timeout, which takes neither answer. Its
failure names the last top-level `result` event's `terminal_reason`, `origin`
and `errors` when the capture carries them, as in
`idle timeout (last result: terminal_reason aborted_tools; origin task-notification; …)`.
When the capture has a torn JSON line with no parsed result after it (a torn
final line, or one after a quota denial), the clause starts with
`torn JSON line with no parsed result after it`, and the verdict stays an idle
timeout. After the torn-line segment the clause names the idle budget class in
force and its budget, as in `idle timeout (extended budget 1800s)`; the
reason's body adds the silence and the open item that set the budget, or
`nothing open`, and `devflow gate show` prints all of it. When the run's base
branch no longer exists, the body also says from which commit the commits it
names were counted, or why they could not be. For a Claude or Codex capture the torn line may have been a quota denial; the
classifier reads only Claude's and Codex's denials, so for other agents it says
nothing about one either way. A torn final line outranks a quota denial parsed before
it, because the torn line may be a later event that replaced the denial: the
stage is never classified as rate-limited, so no failover and no rate-limit
gate follow. At an idle timeout it is recorded as one, flagged torn, and stops at a
gate, in either order the torn line can arrive. A partial line the agent was
writing when it was killed reaches the capture only at end of output, after the
monitor's idle check: when the check saw a complete quota denial, the monitor
first logs the stage as rate-limited and writes no idle-timeout record, then,
once the capture is final, finds it torn, logs that the denial suppression is
withdrawn, and writes the torn-flagged record (#255). A partial line that never
reaches end of output, because a process the agent started still holds its
stdout, is appended to the capture with no newline when the runner takes the
capture at the end of its bounded wait (the `stream_wait_bounded` event's
`pending_bytes_appended`), so it too reads as torn, not rate-limited (#302).

The failover events in `events.jsonl`:

| Event | When | Keys |
|---|---|---|
| `agent_handoff` | The run changed agent | `stage`, `from_agent`, `to_agent`, `reason` (`rate_limited` for a failover after a quota denial, `utilization` when the finished stage's reading reached `rotate_at_utilization` at a stage boundary, a loop-back to Code, or a resume without `--agent` that advances or relaunches Code after a pause at a loop-back to Code, `resume --agent` for `devflow resume --agent`), `tree_dirty` (the tree handed over had uncommitted changes), `commit_count` (commits on the phase branch); each of those two is `null` when it could not be measured. A `utilization` handoff also carries `utilization` (the reading) and `threshold` |
| `agent_handoff_refused` | A rotation member was refused at the handoff; the walk goes on to the next member, and the rate-limit gate (or the plain utilization gate) follows when none is left. Also written when `devflow resume --agent <other>` is refused (`from_agent` is the run's agent), after any `agent_health_check_timed_out` | `stage`, `from_agent`, `to_agent`, `reason` |
| `agent_health_check_timed_out` | An agent's health check did not finish within its 5 s bound and was killed; the check counts as a refusal | `stage`, `agent`, `during` (`handoff` for a rotation member at a handoff, followed by its `agent_handoff_refused`; `preflight` for the run's agent before a stage launch, which then takes the preflight refusal path; `resume` for an agent `devflow resume` checks before it hands off: a `--fallback-agent` member, with no further event, or the agent `devflow resume --agent <other>` hands to, followed by that resume's `agent_handoff_refused`; the resume is refused and the run left as it was, a resume that would advance to the next stage included: the `--agent` target is checked once, in the commit that would write the advance) |
| `canary_cleared_by_resume` | `devflow resume --agent <same>` cleared the delivery canary refusal recorded for the run's agent, so the relaunch runs the canary once more | `stage`, `agent` |
| `utilization_check_skipped` | A stage boundary could not read `rotate_at_utilization`, so it did not route on utilization; the run goes on | `stage`, `reason` |
| `rate_limit_timer_fired` | The rate-limit gate's reset plus margin passed with the gate unanswered, and the supervisor's timer tried its one answer | `stage`, `gate_id`, `outcome` (`answered`; `operator_answered_first`, when an operator's answer was taken instead and the automatic relaunch stays unused; `failed`, when the write failed, the automatic relaunch is spent and the gate waits for an operator) |
| `agent_handoff_relaunch_failed` | The handoff happened (after a denial or a utilization hop), but the stage could not be relaunched under the new agent: the launch failed, the runner could not begin the stage, or its preflight refused the new agent. A preflight refusal is recorded once, before the preflight gate opens or the preflight retry ceiling aborts, so it is on disk while that gate waits, and approving the gate still launches the stage; what that gate then does is the preflight's, as with no hop: a timeout or an unclaimable answer reaches the runner as any launch error does (`runner_advance_failed` and an infra failure), and the hop is not named a second time. Once the gate is approved, a launch that still fails names the hop again, with its own error. A launch error while a stop is requested, an abort that could not be recorded, or an answer whose decision could not be read is left to the runner, with no event and no infra failure counted; so is a stage that cannot begin, or an agent that cannot be spawned, once a stop has landed | `stage`, `from_agent`, `to_agent`, `reason` (the launch error, or the failing preflight check) |
| `gate_relaunch_refused` | A retry or loop-back answer to a stage's failure gate was not relaunched, because the delivery canary recorded for the run refuses its agent; the run is marked stopped | `stage`, `agent`, `reason` (the recorded refusal) |

`agent_handoff_relaunch_failed` for a launch error is followed by the stage's
never-silent failure gate (`gate_fired`), or by an abort when the run is at the
infra ceiling; for a preflight refusal it is followed by the preflight gate, or
by `preflight_retry_ceiling_reached` and the abort. When the new agent's delivery canary refused, a plain resume would
only fail again: the refusal stays recorded for the run and refuses every later
launch under that agent. And after a shutdown that could not be confirmed, a
successor may still be running. The gate names the cause as
`the handoff to <agent> could not relaunch the <stage> stage: <error>`. When the
recorded canary refuses the agent, the gate context (and so the notify hook)
leads with the routers' sentence: approve and reject both stop the run, and the
way on is `devflow resume --phase N --agent <other>`. The cause follows it.

The way on when the fallback's canary refused:

- Answering the gate with a retry (`devflow gate approve` or `devflow gate
  reject`) does not relaunch the stage, because the recorded refusal would
  refuse it again. The supervisor marks the run stopped, with a stop reason
  naming the refusal and `devflow resume --phase N --agent <other>`, writes a
  `gate_relaunch_refused` event, and exits. The same applies to any stage's
  failure gate whose run has a refusing canary recorded for its agent.
- `devflow stop --phase N` answers the gate with an abort, which ends the run
  and removes its state.
- To continue, answer the gate with a retry and wait until `devflow status`
  shows the run not live. Its hint then names both ways out:
  `devflow resume --phase N --agent <same>` (the run's own agent; it runs the
  delivery canary again) and `devflow resume --phase N --agent <other>` (it
  hands off). Either clears the recorded canary. `--agent <same>` records
  `canary_cleared_by_resume` and prints that it cleared the refusal; if the
  canary refuses again, the run ends at a gate again rather than looping.
  `--agent <other>` hands the run to that agent, which runs its own canary. A
  plain `devflow resume --phase N` is refused by the recorded canary before it
  changes anything, naming both commands, so the stop reason that names the
  way on is kept.

## How Validate decides

A Validate verdict has two halves: the validate agent's own `verdict`, and
the status GSD's reader reports for the phase. DevFlow never parses
`VERIFICATION.md` itself. After every Validate it runs
`gsd query verification status <phase dir>` through GSD's `gsd_run`
launcher, found under the run's `HOME` (`.claude/gsd-core/bin/`, then
`.codex/gsd-core/bin/`, then `.pi/agent/gsd-core/bin/`). The read runs in the
phase's worktree, where the Validate agent wrote its report (the main checkout
when the run uses `--no-worktree`), and is killed after 60 seconds.

| GSD status | After an agent pass | After an agent fail |
|---|---|---|
| `passed` | A configured [external review](#external-review-before-a-run-finishes) runs first. Auto can then finish. Supervise opens the Validate gate for approval | a gate: the agent and GSD disagree; approving runs Validate again |
| `gaps_found` | auto: a gap-closure pass: Plan runs `/gsd-plan-phase N --gaps`, then Code runs `/gsd-execute-phase N --gaps-only`, then Validate runs again; supervise: a `gaps_found` gate, whose approval runs that gap-closure pass and never finishes the run, and whose abort (`devflow gate abort`) ends the run | the same |
| `stale` or `missing` | auto: back to Code for the plans not yet executed, else for the re-verify pass, or a gate if the plans cannot be read (below); supervise: a `reverify_needed` gate, and nothing launches until it is answered | the same |
| `human_needed` | a gate in both modes; approving reads GSD again and reopens the gate while it still says `human_needed` | a gate: the agent and GSD disagree |
| no answer | a `[never-silent]` gate naming the failure: no launcher, a non-zero exit, a timeout, output that is not JSON, a status outside GSD's set, no phase directory, and the like. It is never a pass and never a silent retry | the same |

A gap-closure pass keeps going until a Validate reads `passed`. A `devflow
stop`, a resume or a crash in the middle of it keeps it: a resumed Plan still
runs `--gaps` and a resumed Code still runs `--gaps-only`. After its Plan
pass DevFlow checks that the pass wrote a plan with `gap_closure: true` (read
through GSD's `frontmatter get`) whose file is newer than the phase's
`VERIFICATION.md`. An earlier round's gap plan does not count. Without one the
run stops at a Plan gate of kind `no_gap_closure_plan`; if the check cannot
read the plans it stops at a `[never-silent]` `reader_failure` gate. Approving
either gate reruns the gaps Plan pass, and `devflow gate abort` ends the run.

The re-verify pass. A `stale` or `missing` status says the phase's report is
out of date or was never written, not that the code has gaps. DevFlow
relaunches Code with `/gsd-execute-phase N`, telling the agent to resume at the
phase gates and re-run the verifier, and the prompt quotes GSD's status, route
and next action as GSD gave them. First it reads the phase's plans through GSD: when
one is not executed yet, or its SUMMARY is `status: blocked`, Code runs as the full
execute pass instead, and when the plans cannot be read the run stops at a
`stage_failure` gate. DevFlow does not read GSD's status when the
re-verify pass ends: Validate runs after it as after any Code pass, and that Validate's
own read decides. A report that is still `stale` takes the re-verify pass
again, and the run finishes only over `passed`. A `devflow stop` keeps the
pass: a stopped re-verify pass resumes as the re-verify pass, and one taken in
the middle of a gap-closure pass ends that pass, so it resumes as the re-verify
pass and not as `--gaps-only`.

The re-verify prompt cannot make an agent run the verifier (gsd-core#6096). What
bounds an agent that skips it is the count: every Validate whose status is
`stale`, `missing` or `gaps_found` counts one Validate failure, whether the
agent passed or failed and in either mode, and a Validate counts at most once
even when the agent also failed. An ambiguous verdict counts nothing and stops
at a gate instead. Three such rounds whose commits change nothing outside
`.planning/` reach the consecutive-failure gate instead of looping.

DevFlow does not check a `gaps_found` report's own digest. A `gaps_found`
report whose covered files changed after it was written still runs the
gap-closure pass, whose execute-phase re-verifies at its end. The upstream fix
is open-gsd/gsd-core#6078. Re-running `/gsd-execute-phase N` by hand refreshes
the report.

An agent pass over any status but `passed` counts as a Validate failure, so the
consecutive-failure and per-phase caps still bound the loop; at a cap the run
stops at a gate whatever the status says. A gaps Plan pass that wrote no
gap-closure plan counts one failure the same way. When that brings the phase
to its per-phase ceiling, its `no_gap_closure_plan` gate says so, and an answer
that continues the run restarts the per-phase count (a
`phase_failure_budget_reset` event); `devflow gate abort` does not. An ambiguous verdict (the external
verification probe succeeded but the agent reported gaps or no verdict)
records no Validate pass and counts no Validate failure: it stops at an
`ambiguous_verdict` gate at once (a `reader_failure` gate over a failed read),
over every GSD status and in either mode, and never takes the gap-closure loop
or the re-verify pass on its own. A gate context quotes GSD's status as GSD printed it
and says `passed` only when GSD reported `passed`, apart from the way-on
sentence that leads every verification gate, whose finish rule names `passed`.

Sign-offs that can only run after the run ends. A `human_needed` report can
ask for proofs that need the parked run to be over, such as a live run of the
build the phase made. The `human_needed` gate, and the gate an approve reopens
over a fresh `human_needed`, name the route: install the phase head to a
separate root while the gate waits, `cargo install --path crates/devflow-cli
--locked --root <scratch>`, and run `<scratch>/bin/devflow` for the proofs,
while the parked run keeps the installed binary. Then answer with
`devflow gate signoff N --stage validate --gate-id <id> --note "<sign-offs done
and results>"` (`devflow status` prints it with the gate's id filled in), which
runs `/gsd-verify-work` with the note and Validate again. In a repository that
records external reviews as git notes under `refs/notes/external-review` (one per
reviewed commit), a gate that takes a sign-off also says whether the newest such
note on a commit HEAD contains covers the code committed at HEAD, `.planning/` and
uncommitted changes aside, and warns when code changed after it, or when no such
commit has a note: a proof collected then may have to be repeated (#644). When git
cannot answer (a failed read, or a shallow clone that has the ref, whose history is
not all there) it says the cover could not be read. The sentence follows the answers in the gate's
context, so `devflow gate show` prints it as it read when the gate opened, and the
shortened context of `devflow gate list` and of a notification cuts it. `devflow
status` prints the same reading under the gate on lines of its own, taken when
`status` runs, so it follows code that changes while the gate waits; it prints none when
the run's state does not load, or its worktree is gone or has lost its `.git` file. It changes no
answer or route. Without that
ref the gate says nothing about it. `gate signoff` is
refused with nothing written unless a fresh GSD read returns `human_needed`.
A `gate reject` here runs the quick pass, `/gsd-quick` with the note, like a
reject at any other verification gate, and records no sign-off. The pass records each
sign-off in the phase's UAT file. A check that can only run after the run ends
is recorded as a skip whose reason starts `Deferred follow-up:`, the one form
GSD's UAT predicate accepts as deferred, and GSD then sets the report to
`passed` itself; no one edits VERIFICATION.md by hand (#409). If GSD then reads
`stale`, Code runs before the gate opens (#389): the plans not yet executed, else
the re-verify pass. In either mode, that Validate outcome goes straight to Code
and counts no Validate failure, even over an ambiguous verdict or a failure
counter at its cap; only plans that cannot be read open a gate instead. The
Validate after that Code pass gates as usual. It applies
only after a `gate signoff` at either `human_needed` Validate gate whose
sign-off pass completed, or a reject at the `human_needed` Validate gate whose
quick pass completed; a reject at any other Validate gate or at a gaps Plan
gate does not take it. Name `gate signoff`: a reject records no sign-off, and
`gate approve` also takes `--note`, but an approve reads GSD again and reopens
the gate without it. DevFlow does not judge the sign-offs itself (Phase 52
D-45/D-46): GSD's next read decides.

What a run records:

- Each Validate read is one `gsd_verification` event: the agent's verdict and
  GSD's status, or the failure's short label. GSD's message can name absolute
  paths, so it goes only to the gate context and stderr, never to an event.
- Every gate file records which gate it is in `gate_kind` (for example
  `clean_pass`, `gaps_found`, `reverify_needed`, `reader_failure`,
  `failure_cap`), and the `gate_fired` event carries the same value. Gates
  outside Validate's routes record one too: `stage_failure` for a failed stage
  at any stage, `rate_limit` for a rate limit no fallback takes and `preflight`
  for a failed preflight check.
  A gate file written by a 3.x binary has no `gate_kind` and still loads.
- An agent pass is recorded in the state file's `validate_pass_head`, the
  commit the Validate ran on; any other verdict clears it. A commit that cannot
  be read stops at the `[never-silent]` gate.
- `devflow start` records the GSD version that answers the run's reads in one
  `gsd_runtime` event.

## External review before a run finishes

The review loop starts after GSD returns a fresh `passed` and the Validate
agent's PASS applies to the current commit over a clean tree. The same
requirements apply when you approve a verification gate. The review
configuration and result format are in the
[configuration guide](docs/guides/configuration.md#external-review-review).

| Review state | After Validate in auto | After Validate in supervise | On approval |
|---|---|---|---|
| No review configured | Finish | Open the Validate gate | Finish |
| Round due | Run the round | Run the round | Run the round |
| Clean | Finish | Open the Validate gate | Finish |
| Blocking below the cap | Run Quick with the findings, then Validate and review again | Same as auto | Same as auto |
| Blocking at the cap | Open the cap gate | Open the cap gate | Finish and record the open findings |
| Round failed | Open the failure gate | Open the failure gate | Retry the same round without counting the failure |
| A reviewer file changed | Open the reviewer-change gate | Open the reviewer-change gate | Acknowledge the exact named versions and run the review |

Reject with a note to run Quick and Validate. At the cap, the rejection
allows one more review round. A failed round still needs a valid review
after the fix. The reviewer-change gate lists every changed reviewer file
and the version approval acknowledges. Rejection lets you restore or
correct the change before the reviewer runs. Abort at any of these gates
ends the run.

Round 1 reviews from the merge base with the run's base branch. Later rounds
start from the last reviewed commit and receive the previous report. A
configured run requires a review even if the table or command is removed.
Removing it or invalidating the settings leads to a `config` failure.
Restore the settings and approve to retry, or abort to end the run. The
requirement protects against accidental or shared config edits. An agent
with access to persisted run state can change it.

A stop during a round kills the command's process group and records
`advance_stopped` at safe point 5. The interrupted round does not count.
Resume reruns it without relaunching Validate while the recorded PASS
still applies to an unchanged commit over a clean tree and the round is
due. Otherwise it launches Validate. During a round, `status` and `wait`
show “reviewing, round n of cap”.

The event log records `review_started` and `review_finished`, with an
outcome of `clean`, `blocking`, `failed`, or `stopped`. A fix prompted by
findings records loop-back reason `review_findings`. Approval at the cap
records `review_cap_approved` with the round, report and available open
finding titles before the workflow finish.

The finish line lists the review reports. DevFlow files no issues and
writes no review note. The review command may record a note. Reports live
under `.devflow/reviews/phase-NN/round-<n>/`. Round 1 clears the phase's
review directory, and `devflow discard --phase N` removes it along with
the run's other runtime files. At close-out, copy only the reports the
finished run accepted, listed in `review_reports` in `state-NN.json`,
into the phase directory.

## How a run ends

A run records how it ended with one `workflow_finished` event in
`.devflow/events.jsonl`, followed by one `notify_fired` event carrying the
same `reason`. The notify command runs once, between the two (see
[Notify hook](#notify-hook-never-miss-a-gate)). A finish also records one
`gsd_phase_complete` event between them ([GSD marks the phase
complete](#gsd-marks-the-phase-complete)).

| `workflow_finished` payload | When | State afterwards |
|---|---|---|
| `{"reason":"finished","stage":"validate","shipped":false}` | Validate passed and the [external review requirement](#external-review-before-a-run-finishes) was met. Supervise also requires approval | kept, with `stopped: true`, `finished: true` and a stop reason naming the finish |
| `{"reason":"stopped_at","stage":"<stage>"}` | `--until plan` or `--until code` halted the run after that stage | kept, with `stopped: true`, `finished: false` |
| `{"reason":"paused","stage":"<stage>"}` | `devflow pause` halted the run after that stage completed | kept, with `stopped: true`, `finished: false` and stop reason `paused after <stage> completed (devflow pause)` |

A pause that halts the run before a gate answer relaunches the same stage
(a retry, a reject with a note, Validate again, the gaps Plan pass again)
records the same `paused` payload and stop reason although that stage did
not complete this time, and `devflow resume --phase N` reruns that stage
with the answer kept.

A pause and an `--until` cap due at the same boundary end as the cap
(`stopped_at`), recording `pause_cleared` with reason `until` first. Unlike
`--until`, a pause also halts after Validate when the run moves on to the
gap-closure Plan or an auto fix pass.

A pending pause is cleared, with a `pause_cleared` event naming the stage
and the reason, when the run opens a failed-stage, rate-limit, preflight or
Validate gate (`gate`; a pause is then refused at that gate), when Validate
passes and the run finishes (`finished`; the finish line and the notify
context say so), or when an `--until` cap halts at the same boundary
(`until`). A question gate a stage opens through `devflow_ask` keeps it, and
the pause takes effect when that stage finishes. In supervise mode a pause
is refused for the whole of Validate, since that stage always ends at the
Validate gate.

Validate is the last stage, so `--until validate` halts nothing: a run whose
Validate passes ends as `finished`, exactly like a run without `--until`, and
a `gaps_found` verdict runs the gap-closure loop (see
[How Validate decides](#how-validate-decides)) as it would without `--until`.
It never reports `stopped_at` for Validate. `devflow start --until validate`
says so in one printed note and records one `until_noop` event with
`{"until":"validate"}`; `--until plan` and `--until code` do neither.

A `devflow stop` taken while the run advances toward its finish (for example
just after the Validate gate was approved) loses to a finish that is
permitted: when GSD's fresh status is `passed` and the Validate pass is on the
current commit over a clean tree, the run is recorded finished, one
`workflow_finished` is recorded, and `stop` prints that the run already
finished and that nothing was stopped (the supervisor answers
`already_finished`, never `handed_off`). A stop that lands where no finish is
permitted (the approve runs Validate again, the gap loop, or Code for the
plans not yet executed or the re-verify pass) is honoured at the next advance safe point as before, and the run ends
stopped and unfinished.

Apart from GSD's completion commit (below), finishing never merges, pushes,
tags, deletes or resets anything and runs no hook: the worktree and the
`feature/phase-NN` branch are left as Validate left them. The phase is removed from the machine-global gate registry. `cleanup`
keeps a finished run's worktree, its state and its branch, naming its stop reason and `devflow cleanup` again, until the branch is merged into the base and the worktree
is clean; then it removes the worktree and the state. `devflow discard --phase N`
removes them at once, warning that it drops the run's results from the recalibration trigger, and an unmerged branch only when `--delete-unmerged-branch`
names it. While the base branch no longer exists, both keep the branch
([The run's base branch](#the-runs-base-branch)). `devflow resume`
refuses a finished run and launches nothing. `devflow start` refuses a finished
phase too and writes nothing: it names the close-out and `devflow cleanup`.
Close the branch out first (merge it into the base), then run `devflow cleanup`.

### GSD marks the phase complete

After a finish records `workflow_finished`, DevFlow asks GSD to mark the phase
complete, in the run's evidence root (the worktree in worktree mode). DevFlow
edits no planning file itself; it runs GSD's own tools, the read bounded to 60 s and each
writer to 300 s:

1. `gsd_run query planning.inspect`, to read where GSD will write. A planning
   directory GSD resolves under a `GSD_PROJECT` or workstream scope is refused
   before any write, because GSD would update ROADMAP.md and STATE.md there,
   not in the evidence root's `.planning/`: run
   `gsd_run query phase.complete N` by hand in that scope.
2. `gsd_run query phase.complete N --json-errors`, which updates ROADMAP.md,
   STATE.md and REQUIREMENTS.md and commits nothing.
3. `gsd_run query roadmap.update-plan-progress N --json-errors`, which sets the
   phase's `## Progress` row in ROADMAP.md to Complete with its date (#381;
   `phase.complete` can leave that row unedited). When GSD reports it updated
   ROADMAP.md, that file joins the commit.
4. When GSD reports it updated files, GSD's own commit of exactly those files:
   `gsd_run query commit "docs(phase-N): complete phase execution" --json-errors --files …`
   (STATE.md and STATE-ARCHIVE.md as well when GSD's STATE prune ran). The
   commit runs the repository's git hooks, as any commit does.

None of this can undo the finish: the run stays finished and
`workflow_finished` stands whatever GSD answers. One line is printed on
success; a refusal or failure is printed to stderr with GSD's full text. The
`gsd_phase_complete` event records the outcome:

| `gsd_phase_complete` payload | When |
|---|---|
| `{"ok":true,"committed":true,"commit_failure":null,"progress_row_failure":null}` | GSD marked the phase complete and committed what it wrote |
| `{"ok":true,"committed":false,"commit_failure":null,"progress_row_failure":null}` | GSD marked the phase complete but updated no file, or its commit committed nothing |
| `{"ok":true,"committed":false,"commit_failure":"<label>","progress_row_failure":null}` | GSD marked the phase complete and its commit failed (a hook, signing or a timeout): commit its files by hand |
| `{"ok":false,"step":"planning_root","failure":"scoped_planning_dir","reason":null,"message":"<dir>"}` | GSD resolves a scoped planning directory; nothing ran after the read |
| `{"ok":false,"step":"<step>","failure":"<label>","reason":"<GSD's reason or null>","message":"<GSD's text or null>"}` | `phase.complete` refused (for example `phase_verification_incomplete` when the verification went stale), or GSD could not be read; no commit runs |

`step` names the call that did not go through: `find_gsd` (no GSD launcher was found, or `HOME` is unset),
`planning_root` (the read before any writer) or `phase_complete` (GSD's writer or its reply). A failed Progress-row
update or commit names no step: the event's `progress_row_failure` or `commit_failure` carries it. A read is killed
after 60 seconds and each of GSD's writers (`phase.complete`, the Progress-row update, the commit) after 300; a
killed call records `gsd_reader_timed_out`. The commit of Validate's artifacts, before the finish, is the same
writer and has the same 300 seconds. DevFlow does not repeat a call.

The finish is recorded before these calls, and the runner stays alive until they end: at their limits, one read
and three writers add up to 16 minutes. In that time `devflow status` still shows the phase as running, with the
finished stop reason under it; `devflow wait` keeps waiting for the runner, and a wait that reaches its own
deadline first reports the finish with "(its runner is still exiting)"; `devflow cleanup` keeps the phase because
its runner holds the runner lock. A `devflow stop` in that time stops the unit and can kill a writer part way
(#685).

Every `gsd_phase_complete` event carries the run's `launch_id`. While the finished run's record is kept,
`devflow status` prints a `GSD completion:` line when the event of that launch is `ok: false`, or names a failed
Progress-row update or a failed commit; an event of another launch of the phase is not shown. The line says what
DevFlow saw, and each command it names (`gsd_run query phase.complete <N>`,
`gsd_run query roadmap.update-plan-progress <N>`) is conditional on the phase still needing it: when
`phase.complete` itself failed or was killed, GSD may have written all the same, and the line says to look first.
It reports what the finish recorded, not what GSD holds now.

A non-null `progress_row_failure` is the label of a failed Progress-row update,
after which the commit still ran with what `phase.complete` wrote, when it
reported a file it wrote, and the repository's hooks judged it.

The `message` is only GSD's own text, cut to 450 characters, with the
evidence root replaced by `.` and the GSD home by `~` (each as given and as
its canonical path); every other failure class records its label with
`message: null`.

**Re-verifying after a post-Validate fix.** A fix committed after Validate
passed makes GSD's verification stale, so `phase.complete` refuses it. Run
`/gsd-execute-phase N` by hand (record it as a hand-run stage in the phase
notes), then `gsd_run query phase.complete N` (D-10). DevFlow has no
re-verify step of its own.

## Notify hook (never miss a gate)

Set `DEVFLOW_GATE_NOTIFY_CMD` to any shell command; it runs once at every
stop point `devflow wait` reports, with metadata in env vars — never
interpolated into the command: an open approval gate, an agent's question
gate, a stage-failure or rate-limit gate, a finish, an `--until` halt, a
`devflow pause` halt, a `devflow stop`, a failure stop (a refused relaunch,
a failed `devflow resume` launch) and an abort. `DEVFLOW_GATE_CONTEXT` names
which, and the `notify_fired` event records it as `stop`. For a finish
`DEVFLOW_GATE_STAGE` is `validate`, for an `--until` halt it is the stage
the run stopped after ([How a run ends](#how-a-run-ends)). A runner that is
gone cannot run the hook; `devflow wait` reports that one. A question gate
an agent opens and the operator closes before the runner's next look, half a
second later, is not notified, since that stop no longer exists.

```bash
# ntfy.sh example
export DEVFLOW_GATE_NOTIFY_CMD='curl -s -d "devflow gate: phase $DEVFLOW_GATE_PHASE $DEVFLOW_GATE_STAGE — $DEVFLOW_GATE_CONTEXT" ntfy.sh/my-topic'
```

Env provided to the hook: `DEVFLOW_GATE_PHASE`, `DEVFLOW_GATE_STAGE`,
`DEVFLOW_GATE_CONTEXT`, `DEVFLOW_NON_SILENT_GATE` (`1` when the gate exists
only because a stage failed unexpectedly).

Each hook run is bounded by `NOTIFY_HOOK_TIMEOUT` (30 s): at the bound, or on
a cancel (the gate's wait ended first), DevFlow kills and reaps the hook's
process group and writes a failure line naming the timeout or the cancel, so
no hook can hold up a gate. A `devflow stop` cancels a gate's hook still
running, and the stop's own notification is cut off after 2 s, so the
runner's unit stops within its 10 s stop timeout with 2 s to spare. A
failed `devflow resume` launch runs the hook in the `devflow resume` process
before that verb exits 1, cut off after the same 2 s, so a slow hook holds
that verb at most 2 s longer; the 8 s bound covers only a follow, which a
failed launch never reaches.

`DEVFLOW_GATE_CONTEXT` holds the first 450 characters of the gate's context,
the same start the pending-gate banner and `devflow gate list` show; a longer
context ends in `… [truncated; full output in .devflow/]`. Every context leads
with the way-on sentence, so the start names each answer's route. The gate
file stores a failure's reason whole (up to 4096 characters), and `devflow
gate show <phase>` prints all of it.

The command comes only from `DEVFLOW_GATE_NOTIFY_CMD` in the runner's own
environment, which it inherits from the `devflow start` or `devflow resume`
that launched it, or, for a failed `devflow resume` launch, from that
verb's own environment, the caller's. A `resume` from a shell without the variable runs without
notification, as a fresh start does; an empty value
(`DEVFLOW_GATE_NOTIFY_CMD= devflow resume …`) also runs none. DevFlow never
runs a command read from a file: a `gate_notify_cmd` value in
`.devflow/state-NN.json`, from an older release or an edit, is ignored, and
nothing writes one (#321). To change the hook, stop the run and resume it
from a shell with the new value.

The runner notifies every gate, an agent's question gate included: while a
stage runs, the runner looks for its question gate every half second and
runs the hook once per question. The `devflow __ask` server that opens a
question gate runs no hook: the coding agent, and so the server it starts,
never receives the variable.

## Environment variables

| Variable | Default | Purpose |
|---|---|---|
| `DEVFLOW_GATE_NOTIFY_CMD` | unset | Shell command fired once at every stop point `devflow wait` reports (a gate, a question, a run's end, a stop, a failure stop, an abort); read only from the runner's environment, or a failed `devflow resume`'s, never from a file; each run is bounded by `NOTIFY_HOOK_TIMEOUT` (30 s), a stop's and a failed resume launch's by 2 s |
| `DEVFLOW_GATE_TIMEOUT_SECS` | 259200 (3d) | How long a monitor waits at a gate, holding its gate registration rather than a lock. Not a deadline for answering: the gate request and phase state are files that never expire, and timing out is a clean resumable stop. Past it the run has ended at that gate: `devflow resume` reruns the stage and asks again, setting any unused answer aside |
| `DEVFLOW_GATE_MAX_UNATTENDED_AGE_SECS` | 259200 (3d) | Age threshold `devflow gate sweep` uses to decide a gate is abandoned. Held **equal to** `DEVFLOW_GATE_TIMEOUT_SECS`, never shorter: `gate sweep` writes an abort response, so a threshold below the poll timeout lets a sweep reap gates a live monitor is still polling — turning a clean resumable timeout into an `abort()` that clears state, machine-wide across every registered root. An unparsable value or explicit `0` falls back to the default rather than reaping every gate on the machine |
| `DEVFLOW_CACHE_DIR` | unset (falls back to `$XDG_CACHE_HOME/devflow`, then `$HOME/.cache/devflow`) | Test/override hook for the machine-global registry directory (`devflow gate list --all-roots`) |
| `DEVFLOW_CAPTURE_RETENTION` | 5 | Capture generations retained per phase; overrides `devflow.toml` |
| `DEVFLOW_EXTERNAL_VERIFY_ENABLED` | true | Enable PLAN-declared external post-condition probes; overrides `devflow.toml`. Accepts `true` or `false`; an invalid value prints a `warning:` line at `start` and `resume` and falls back to `devflow.toml` or the default |
| `DEVFLOW_BASE_BRANCH` | `develop` | The base: the local branch a run forks from and is measured against (D-01, `45-CONTEXT.md`; [The run's base branch](#the-runs-base-branch)); overrides `devflow.toml`'s `base_branch` key, and `devflow start --base` overrides both for one run. DevFlow does not merge phase work into it. Set the base when your `.planning/` artifacts live on a branch other than `develop`: a worktree forked from `develop` does not carry a `.planning/config.json` that exists only on a planning branch, and `start --mode auto` then refuses (999.110/AUTO-01). `devflow init` writes the key for you, and refuses while this variable names another branch. **An explicitly supplied value that is `main`, blank, or begins with `-` is a hard error, not a silent fallback to `develop`**, and the value must name an existing local branch — a remote-tracking name, a `refs/heads/` path, `HEAD` or a commit SHA is refused. A base other than `develop`, or one given with `--base`, is announced at `devflow start`, naming the source |
| `DEVFLOW_ANTIGRAVITY_IDLE_TIMEOUT_SECS` | 900 | The idle timeout for the pipe-owning Antigravity monitor (phase 41, D-08): how long the monitor waits with NO output on the child's `stream-json` stream before recording an `idle_timeout` verdict and terminating it. Antigravity has one window and no budget classes (D-01; its own class table is #353): the CLI writes nothing while a tool runs (201s silent for a 200s shell command, antigravity-cli 1.5.16) and opens no task the monitor can read, so the window must cover the longest tool call; at 120s, Phase 42's Validate and Ship stages were killed this way. Every stream line restarts the window. While the stage's question gate is open, the gate holds the window one window at a time up to 16 minutes of silence (960 s, the codex hold cap plus its client margin); a longer silence, or silence after the question is answered, is killed naming the gate. An unset or unparseable value gets the default. Same 120s floor and clamp semantics as `DEVFLOW_CLAUDE_IDLE_TIMEOUT_SECS`. Claude's variable is never read for Antigravity and vice versa |
| `DEVFLOW_CLAUDE_IDLE_TIMEOUT_SECS` | 120 | Sets Claude's short budget only: how long the pipe-owning Claude monitor waits with NO output on the child's stream, while nothing longer is running, before recording an `idle_timeout` verdict and terminating it (#362). The other budgets are fixed: a Bash call's declared `timeout` plus 60 s (180 s with none); an API retry's delay plus 120 s; each of those at most 30 minutes; 30 minutes while a subagent, background task, compaction, MCP call other than `devflow_ask`, web fetch, unknown event or a stream joined partway is open; and the 960 s question hold (16 minutes, the codex hold cap plus its client margin) while the stage's question gate is open. When several are open the largest applies, and no budget is below the short one. Each bounds one continuous silence, because every stream line restarts the window, so a healthy long-running stage is never bounded by wall clock. `stream_event` lines from `--include-partial-messages` count as output but are not captured. The default is the lowest short budget at which every recorded replay stream survives, never below the floor (D-12). An unset or unparseable value gets the default. Clamped to a 120s floor: a lower value is raised and the clamp is printed loudly at `devflow start`. The floor is 4x the CLI's measured `tool_progress` keepalive interval (a fixed 30.00s, measured 2026-08-03 over five workload-controlled trials on CLI 2.1.220), so it survives three consecutive missed keepalives; the earlier 30s floor sat exactly ON the keepalive interval and would have killed healthy stages running any tool call longer than ~30s, including `cargo test --workspace`. An idle kill names its class, budget, silence and open item, for example `extended budget 1800s, silent 1800s, open: task local_agent <id>, age <n>s` |
| `RUST_LOG` | `off` | Tracing verbosity (stderr). Unset or empty prints no tracing lines; set a level such as `info` or `debug` to see them |
| `DEVFLOW_LOG_FORMAT` | plain | `json` for machine-readable log lines |
| `DEVFLOW_E2E_CHILD_TIMEOUT_SECS` | 90 | Test-only: bounds `gate_sweep_e2e.rs`'s patience with a spawned `devflow __runner` child so CI cannot hang indefinitely; not read by any production code path |
| `DEVFLOW_E2E_POLL_BUDGET_SECS` | 10 (30 when CI is set) | Test-only: the polling budget of `phase7_cli.rs`'s wait helpers; a timeout names the budget used; not read by any production code path |

Only Claude and Antigravity read an idle-timeout variable, each its own. Codex and pi
read none, Claude's included (#378). Codex, whose capture-shape
output was measured to grow at each tool call's start and end, gets a fixed 1800 s
(30 minute) idle window on the capture shape: a stage whose stdout and stderr captures
both stop growing for that long is ended and recorded as an idle timeout, its reason naming
`single window budget 1800s`. 1800 s is the stream shape's extended budget, above the
longest declared Bash timeout measured in real stages (1550 s, 1610 s with its margin).
An open question gate for the stage never shortens it. pi gets no window: it writes
only when it exits, so capture growth cannot tell a long healthy run from a hung one,
and in the trial it ended a never-returning tool call on its own after 31 s (a hung
tool call only, not a hung model turn).

## `.devflow/` file inventory

| File | What it is |
|---|---|
| `state-NN.json` | A phase's persisted stage-machine state (per phase since 14a) |
| `.state-NN.lock` | The phase's short state write lock: held for one state write, usually milliseconds and never across a gate wait, and never removed |
| `.gates-NN.lock` | The per-phase gate lock: held for a few file operations, never removed |
| `.holder-NN` | D-17 foreground holder: held by a foreground verb for its lifetime (`start` or `resume` until its unit is launched, `discard`, `cleanup` for each phase it handles, and `stop` from just before its unit stop to the end of its reload (D-12)), recording its pid and start time. While another verb holds it, `stop` refuses, live runner or not, and never signals the holder; never removed |
| `supervisor-<launch_id>.live` | An older build's launch reservation; no current build writes one, since a launch takes no reservation (D-07). No DevFlow verb reads or removes an abandoned one (D-06) |
| `ask-NN.mcp.json` | The phase's claude `devflow_ask` registration, rewritten at each stage launch; removed by `devflow discard --phase N` |
| `ask-NN.mcp.ts` | The phase's pi `devflow_ask` registration (a pi extension), rewritten at each stage launch; removed by `devflow discard --phase N` |
| `.ask-NN-<stage>` | The stage's ask lock: held by an `__ask` server while one question of the stage is open, so two servers never open questions on the same stage at once; never removed |
| `*.hold-tmp` | A hold being taken, here or under `gates/`. An orphan is removed by `devflow discard --phase N` when phase N has one |
| `phase-NN-stdout` / `phase-NN-stderr.log` | Agent capture files (what `logs` tails) |
| `phase-NN-exit` / `phase-NN-agent-pid` | Exit code + PID the supervisor records |
| `gates/NN-<stage>.json` | Gate request, naming its `gate_id`, and at a verification gate what approve does (`approve_clause`) |
| `gates/NN-{stage}.{gate_id}.response.json` | The answer to that one gate |
| `gates/NN-{stage}.{gate_id}.ack.json` | The claim: the first process to publish it consumes the answer |
| `gates/NN-{stage}.{gate_id}.taken.json` | A question server's pickup receipt (#557): written once the server has taken the operator's answer or abort, before it closes the gate, and removed once `question_answered` or `question_closed` is on the event log. While it exists `devflow gate answer` and `devflow gate abort` read the answer as taken; if it could not be written (the server says so on stderr), an answer taken during the server's close can still read as "no registered waiter". One is left behind when that event could not be appended, when the receipt could not be removed after it was, or when a part-written one could not be removed (the server says so on stderr each time); while one is left, `devflow start` refuses the phase over it, and `devflow discard --phase N` removes it, refusing while the stage's ask lock is held or cannot be probed (its question server may still be closing). It is an advisory marker, not written durably: only its existence is read |
| `gates/NN-{stage}.{gate_id}.waiter` | The waiter's registration: its held lock says something waits on that gate. An abandoned one is removed by the stage's next gate close, and so by `devflow discard --phase N` |
| `gates/NN-{stage}.{gate_id\|noid}.{secs}.{pid}.{seq}.quarantined.json` | An answer set aside. It persists until removed by hand |
| `events.jsonl` | Append-only event log (schema v1, one JSON object per line, phase id on every line) — tail it from any tool |
| `history/phase-NN/` | Bounded archive of prior stage stdout/exit captures |
| `reviews/phase-NN/round-<n>/` | Result and report files for an external review round |

Everything under `.devflow/` and `.worktrees/` is runtime state
(git-ignored); `devflow discard --phase N` is the sanctioned reset of one phase.

## A typical dogfood session

```bash
devflow start --phase 15 --agent claude --mode supervise .
devflow status                       # any time, from any terminal
devflow logs -f --phase 15           # watch the agent work
# ...notify hook pings you at the Validate gate...
devflow gate list
devflow gate approve 15 --note "reviewed the validation"
devflow status                       # finished — worktree and branch kept
```

To end a run early, `devflow stop --phase 15` stops its unit, and
`devflow resume --phase 15` later continues it from its saved stage.

When something wedges: `devflow status` to see each phase's state and the verb
that repairs it, then `devflow resume --phase N` to continue the run, or
`devflow discard --phase N` to remove it (its worktree, state, branch, gate
files and hold temps; exits non-zero if anything could not be removed), then
re-`start`. `discard` refuses a run that may still be live, and names
`devflow stop --phase N` first.
