# Phase 56: devflow init and run chaining - Context

**Gathered:** 2026-12-27
**Status:** Ready for planning, once the operator has looked at "For the operator to confirm" below

<domain>
## Phase Boundary

Four things, each from a GitHub issue:
1. `devflow init` sets a GSD project up for DevFlow with one command, and `devflow doctor` checks that setup (#261).
2. `devflow start --base <branch>` forks one run from a named branch (#186), and a base name always means the local
   branch of that name (#207).
3. `devflow wait --json` says which kind of stop it reached (#423 part 1).
4. The Validate gate says in plain words what `approve` does (#541, #459).

Out of scope: `--through` multi-phase chaining (#423 part 2, Phase 57), despite this phase's name; updating the settings
of a project already set up (#635); changing which stops exist or what an answer does.

</domain>

<decisions>
## Implementation Decisions

### Provenance
Gathered with `/gsd-discuss-phase 56 --auto`. **[operator]** marks a decision the operator made earlier, with its
source. **[auto]** marks Claude's pick, not yet seen by the operator. Facts marked *(probed)* were run on 2026-12-27
with devflow 4.0.0-alpha.4 (766562f) and git 2.56.1 in a throwaway repository; the rest were read in the source.

### For the operator to confirm
These [auto] picks shape the CLI or the operator's repository, so they need the operator's word before Code
(operator rule 2026-12-07):
- **D-03:** `init` never pushes; it prints the push command. #261's 2026-12-04 comment suggested publishing the branch.
- **D-05:** `init` makes one local commit, holding only its `.gitignore` lines.
- **D-06:** `devflow.toml` is ignored, not committed.
- **D-09:** `doctor` still exits 0 when a setup check fails.
- **D-15:** `wait --json` with a `kind` field; the exit codes stay as they are.
- **D-12:** `--base` exists on `start` only.

### devflow init (#261)
- **D-01 [operator 2026-09-18, #261]:** `devflow init` finds the local branch that tracks `.planning/config.json` and
  writes it to `devflow.toml` as `base_branch`. No branch name is hardcoded.
- **D-02 [auto]:** How it picks the branch, in order: `--base <branch>` when given; else the checked-out branch, when it
  tracks the file and is a legal base; else the only other local branch that tracks it. Phase branches
  (`feature/phase-*`) and `main` are never candidates. Several candidates: refuse, list them, name `--base`. No branch
  tracks the file: refuse and say the project needs GSD set up (`/gsd-new-project`) and its `.planning/` committed.
  `init` runs no GSD command.
- **D-03 [auto]:** A repository whose only planning branch is `main` is refused, naming
  `devflow init --create-base <branch>`. That flag creates the branch from the checked-out commit, switches to it, and
  says it changes the repository's branching model. It refuses a branch that already exists, and cannot be combined
  with `--base`. `init` never pushes: it prints the `git push -u` line when a remote exists. A start does not need the
  push, because `ensure_base_ref_current` lets a base with no remote counterpart through with a warning.
- **D-04 [auto]:** `base_branch` is written even when it is `develop`, so the operator can read and change it. An
  existing `devflow.toml` keeps every byte: the key goes in above the first table. A key already set to the chosen
  branch is left alone; one set to another branch is refused, naming both values; a file that does not parse is
  refused. A set `DEVFLOW_BASE_BRANCH` outranks the file, so `init` says so when it differs.
- **D-05 [auto]:** `init` adds the missing `.gitignore` lines and commits that file alone, on the base branch, so
  phase worktrees get them and the tree ends clean. The lines are the GSD derived files `start` already warns about
  (`GSD_DERIVED_PATHS`), `.worktrees/` (without it a phase worktree shows as untracked, *probed*), and
  `devflow.toml` per D-06. A failed commit (a hook, no identity) is reported with git's error and leaves the edit in
  place. When git already tracks a derived file, `init` names the `git rm --cached` line and does not run it.
- **D-06 [auto]:** `devflow.toml` is per checkout: `init` ignores it unless git already tracks it. This is what
  `develop` does in this repository, and it keeps one person's branch name from redirecting other checkouts. The run
  reads it from the project root, so phase worktrees do not need a copy.
- **D-07 [auto]:** `init` checks before it writes. It refuses, changing nothing, when: it is not in a git work tree; the
  tree has uncommitted or untracked files other than the ones it is about to ignore, naming them, because such edits
  never reach a phase worktree; or the base is not the checked-out branch and `.gitignore` needs lines, naming
  `git switch <base>`.
- **D-08 [auto]:** One verb, one job. Run again on a project that is set up, it says so, changes nothing and exits 0. It
  has no `--force`, never updates other settings and asks no interactive question, so an agent can run it. #217's wider
  list (scaffolding, hooks, branch protection, memory registration) is out.

### devflow doctor and start (#261)
- **D-09 [operator 2026-09-18, #261, for the effect check; auto for the rest]:** `doctor` gains a setup section that
  checks effects, not the presence of a file:
  1. the resolved base is an existing local branch that tracks `.planning/config.json`, naming the base and where its
     value came from (`DEVFLOW_BASE_BRANCH`, `devflow.toml` or the default);
  2. `devflow.toml`, if present, parses;
  3. the `.gitignore` rules of D-05 are in force;
  4. the tree is clean (a warning, since a dirty tree is normal between runs).

  Each failure names its fix. `doctor` stays read-only and exits 0; `--json` gains one additive key. Outside a git
  project the section is skipped. `init` and `doctor` use the same check functions, so a fresh `init` always passes.
- **D-10 [operator 2026-09-18, #261]:** Enforcement stays in `start`. `unattended_config_condition`'s refusal names the
  resolved base, its source, and `devflow init`.
- **D-11 [auto]:** A default base `develop` with no local branch is refused before anything is created, by `start` and by
  `start --dry-run`. With `origin/develop` present the message names `git branch develop origin/develop`; otherwise
  `devflow init`. Today the dry run passes such a repository with exit 0, and git then refuses the fork with
  `invalid reference: develop`, even when `origin/develop` exists *(probed)*. The comments in `commands.rs` and
  `preflight.rs` that call this a useful fall-open are corrected in the same change.

### start --base (#186, #207)
- **D-12 [auto]:** `devflow start --base <branch>` applies to that run only. Order: flag, `DEVFLOW_BASE_BRANCH`,
  `devflow.toml`, `develop`. It passes the same checks as a configured base (`main` stays refused), is honoured by
  `--dry-run` and `--no-worktree`, and is never written to `devflow.toml`. `resume` has no `--base`: a run's fork
  point is fixed. Default behaviour never follows the checked-out branch.
- **D-13 [auto]:** The run records the flag's value in `State::base_branch`, which later steps already read (commit
  counts, review base, orphan check, discard, status). DevFlow has no merge step since Phase 52, so there is no merge
  target to design: the start note says the run forks from the base and is measured against it, and drops "phase work
  merges back into it". Research checks what happens to a stacked run when its base branch is deleted by the
  predecessor's close-out or `devflow cleanup`; the answer must be a named refusal or notice, never a silent fall back
  to `develop`.
- **D-14 [auto]:** A base name must resolve, as git reads it raw, to `refs/heads/<name>`; otherwise it is refused, naming
  what it resolves to. One check in `ensure_base_is_a_local_branch` covers every place the raw name is used, so
  `worktree::add` keeps its signature. `git rev-parse --symbolic-full-name` tells the cases apart *(probed)*: `@` gives
  the checked-out branch, and a name shared with a tag errors as ambiguous. The doc comment that says this gap is open
  (R-01) is updated.

### devflow wait --json (#423 part 1)
- **D-15 [auto]:** `devflow wait --json` prints one JSON object on stdout with a `kind`. The exit codes do not change:
  0, 1 and 75 are the operator's map (54.3 D-03; Q1 = A, 2026-12-02), and agents loop on them. The plain line does not
  change either. — **Reversibility:** costly — callers' scripts will depend on the field names and kind values.
- **D-16 [auto]:** `kind` is the existing `StopKind::name()` value (`gate_open`, `question_open`,
  `stage_failure_gate`, `rate_limit_gate`, `unknown_gate`, `finished`, `until_cap`, `paused`, `stopped`, `failed`,
  `aborted`, `runner_dead`, `superseded`), plus one value for each outcome that has none today: still running, no run,
  a state file that does not load, liveness that could not be read. Every outcome carries a kind by construction, so
  none can print JSON without one.
- **D-17 [auto]:** Other fields: `phase`, `stage` when known, `exit_code`, `message` (the plain line), and for a gate its
  id and gate kind. An absent value is `null`, never guessed.
- **D-18 [auto]:** `finished` means the run ended after a passing Validate. It does not mean merged, and the help and
  OPERATIONS.md say so. No merge field: DevFlow keeps no record of a merge, and inferring one from branch history is
  the mistake #423 reports. Phase 57 decides how a chain learns of a merge.
- **D-19 [auto]:** Only `wait` gets `--json`. A caller of `start`, `resume` or a gate verb runs `wait --json` next.

### Validate gate text (#541, #459)
- **D-20 [auto]:** The approve clause of a verification gate is written for the gate's own kind, taken from the same
  router the approve uses, replacing the single `VERIFICATION_APPROVE_RULE`. For `gaps_found`: approve runs a
  gap-closure pass (Plan `--gaps`, Code `--gaps-only`, then Validate) and does not finish the run. The other kinds with
  a known status say their own route; `clean_pass` says it finishes the run. The clause leads with that route and names
  the GSD status in plain words.
- **D-21 [auto]:** A short trailing note keeps the reason the generic text existed: approve reads GSD's status again, and
  if it has changed, the new status decides. Kinds with no status behind them (`reader_failure`, `ambiguous_verdict`,
  `failure_cap`) keep a general rule, reworded so it does not read as "approve accepts the result".
- **D-22 [auto]:** The same route shows in `gate show`, `gate list`, the pending-gate block of `status`, and the `wait`
  line, which carries a short form beside the approve command. `status` keeps `gate: pending` and adds the gate kind
  after it, so a watcher can match the kind and existing matches still work.
- **D-23 [auto]:** Only text changes. No route, gate kind or answer changes, including the `gaps_found` gate at Code.

### Proof
- **D-24 [auto]:** Each part has a case that must fail for the right reason, asserted on the message:
  - init: several candidate branches; only `main`; a dirty tree; a conflicting `base_branch`. After a successful init on
    a `main`-only GSD fixture with `--create-base`, `doctor`'s setup section passes and the `--mode auto` dry run is
    accepted.
  - base: `@`, and a base sharing its name with a tag, are refused; a run stacked on an unmerged phase branch forks from
    that branch's tip and records it.
  - wait: a run at a question gate reports `question_open`, never `finished`, with exit 0 in both cases; a phase branch
    with no commits is never reported as merged.
  - gate text: every verification kind's text is checked against the route the router returns for that kind.
- **D-25 [auto]:** Property tests, in the project's existing `proptest` location, for two rules: inserting `base_branch`
  leaves every other key and byte of a valid `devflow.toml` as it was, and an accepted base name always resolves to
  `refs/heads/<name>`. The kind-to-route rule is a small finite set, so an exhaustive test covers it.

### Process steps
- **D-26 [informational]:** The run goes through DevFlow (`devflow start --phase 56 --agent claude --mode supervise
  --until plan`), then an external challenge review of the plans before Code. The review tier is stated in
  `56-RUN-NOTES.md` when planning starts.

### Claude's Discretion
- Message wording, the module `init` lives in, the name of doctor's JSON key, and the names of the four new kinds.
- Whether an additive `devflow-core` item is needed. `BaseBranchSource` is a public enum without `non_exhaustive`, so
  a new variant is a breaking change; resolving the flag in the CLI avoids it. Run the semver check in AGENTS.md before
  committing any change to a `pub` item.

</decisions>

<canonical_refs>
## Canonical References

**Downstream agents MUST read these before planning or implementing.**

### Scope
- `.planning/ROADMAP.md` § Phase 56 and § Phase 57 — the goal, and what moved to Phase 57
- GitHub issues #261 (with its 2026-12-04 comment), #423 (part 1), #186, #207, #541, #459 — read with `gh issue view`

### Rules and earlier decisions
- `AGENTS.md` (`CLAUDE.md` links to it) — semver check, named-test gates, `doc_check`, dogfooding rules
- `.planning/phases/54.3-agent-notification-at-every-stop-point/54.3-CONTEXT.md` — D-01 to D-11: `wait`, its exit codes,
  the one list of stop points
- `.planning/spikes/001-planning-repo-topology/` — why `.planning/` sits on a personal branch here; not run, not decided

### Operator docs that change with the code
- `OPERATIONS.md` — command table (`start`, `wait`, `doctor`), preflight refusals, "What each answer runs", "Validate
  verdicts"
- `README.md` — command table
- `docs/guides/unattended-mode.md` — "If your planning artifacts do not live on `develop`"
- `docs/guides/quickstart.md`, `docs/guides/configuration.md` — where a new project learns about `init` and `base_branch`

</canonical_refs>

<code_context>
## Existing Code Insights

### Reusable Assets
- `crates/devflow-cli/src/wait.rs`: `StopKind` already lists 13 stops with stable names and one exit-code map.
  `WaitOutcome` holds only `code` and `line`, and five sites build it without a `StopKind`.
- `crates/devflow-cli/src/commands.rs`: `gsd_derived_paths_warning` / `GSD_DERIVED_PATHS` (the ignore check),
  `ensure_base_is_a_local_branch`, `doctor_checks` / `doctor_json_body`, `uncommitted_changes`.
- `crates/devflow-cli/src/preflight.rs`: `resolve_start_base`, the one place `start` and its dry run resolve the base;
  `unattended_config_condition`.
- `crates/devflow-cli/src/pipeline_outcomes.rs`: `way_on_sentence_for`, `step_phrase`, `approve_route_by_kind`.

### Established Patterns
- `config::base_branch` fails hard on a bad explicit value; only the default arm cannot fail. Keep that.
- The approve clause is generic on purpose: approve routes on a fresh read (D-45 rule 2), so text built from the opening
  status could name a route that does not run. D-21's note is what keeps D-20 true.
- `GateKind` is in `crates/devflow-core/src/gates.rs`; no variant is needed here.
- A test pins `doctor --json`'s keys (`doctor_json_is_unchanged`); the new key changes it on purpose.

### Integration Points
- `main.rs` `Command` enum: new `Init`, a `base` argument on `Start`, `json` on `Wait`; help snapshots follow.
- `GitFlow::feature_start` (the `--no-worktree` fork) checks out the raw base name. Passing it `refs/heads/<base>` would
  detach HEAD, which is why D-14 refuses bad names instead of rewriting them.

</code_context>

<specifics>
## Specific Ideas

- The case to satisfy is #261's 2026-12-04 comment: `/gsd-new-project` done, roadmap committed, only `main` exists. After
  one `devflow init --create-base develop`, `devflow start --phase 1 --mode auto` gets past its setup checks.
- #423's incident: a script read exit 0 at a question gate as "phase done" and started five dependent phases.

</specifics>

<deferred>
## Deferred Ideas

- **#635** (review the default settings, and update an existing project's settings). The issue suggests deciding it with
  this phase so `init` and the update path share a design. Kept out: D-04 and D-08 leave existing settings untouched, so
  a later update path does not have to undo anything `init` does.
- `--through` chaining and how a chain learns of a merge: Phase 57.
- Pushing the base branch, hooks, branch protection and scaffolding from `init` (#217's list).
- A separate setting for the fork point and the merge target: rejected in Phase 45; nothing here needs it.

### Reviewed Todos (not folded)
- "Review the CLI flag audit and decide findings 1-5"
  (`.planning/todos/pending/2026-12-19-review-the-cli-flag-audit-and-decide-findings-1-5.md`): scored 0.6 on the words
  "2026" and "devflow" alone. Its findings wait for the operator, and none is in this phase's scope. Not folded, as in
  Phase 55.2.

</deferred>

---

*Phase: 56-devflow-init-and-run-chaining*
*Context gathered: 2026-12-27*
