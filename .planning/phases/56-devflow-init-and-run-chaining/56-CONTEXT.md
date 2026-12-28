# Phase 56: devflow init and run chaining - Context

**Gathered:** 2026-12-27 (revised the same day after review round 1, see `56-CONTEXT-REVIEW.md`)
**Status:** Ready for planning. The operator confirmed the open picks on 2026-12-28 (see "Confirmed by the operator")

<domain>
## Phase Boundary

Four things, each from a GitHub issue:
1. `devflow init` sets a GSD project up for DevFlow with one command, and `devflow doctor` checks that setup (#261).
2. `devflow start --base <branch>` forks one run from a named branch (#186), and a base name always means the local
   branch of that name, at the fork and in every later git call (#207).
3. `devflow wait --json` says which kind of stop it reached (#423 part 1).
4. A Validate gate says in plain words what `approve` does (#541, #459).
5. Two small fixes on the first-start path: the ignore list no longer names `.gsd/` (#479), and `start` accepts a
   zero-padded ROADMAP heading (#478, #556).

Out of scope: `--through` multi-phase chaining (#423 part 2, Phase 57), despite this phase's name; the life of a run
stacked on an unmerged phase branch beyond D-13 (Phase 57); updating the settings of a project already set up (#635);
changing which stops exist or what an answer does.

</domain>

<decisions>
## Implementation Decisions

### Provenance
Gathered with `/gsd-discuss-phase 56 --auto`. **[operator]** marks a decision the operator made earlier, with its
source. **[auto]** marks Claude's pick, not yet seen by the operator. **[review]** marks a decision changed by review
round 1 (codex, claude and agy lanes; each change was checked against the source first). Facts marked *(probed)* were
run on 2026-12-27 with devflow 4.0.0-alpha.4 (766562f) and git 2.56.1 in a throwaway repository; the rest were read
in the source.

### Confirmed by the operator (2026-12-28)
The operator agreed to these in the discuss session, after review round 1:
- **D-03:** `init` never pushes, and has no `--create-base` flag. A `main`-only repository is refused with the git
  command to run first.
- **D-05:** `init` makes one local commit, holding only its `.gitignore` lines.
- **D-06:** `devflow.toml` is ignored, not committed. Known cost: project-wide settings in that file (fallback agents,
  review settings) are per checkout too. Splitting personal from project settings belongs to #635 and #616.
- **D-09:** `doctor` still exits 0 when a setup check fails.
- **D-12:** `--base` exists on `start` only.
- **D-13:** this phase makes a run forked from an unmerged phase branch start and measure correctly. Its close-out and
  cleanup protection are Phase 57's. If the phase must be trimmed, D-13 is the part to narrow to "fork from a named
  branch", moving the rest to Phase 57; that needs the operator's word.
- **D-15:** `wait --json` with a `kind` field; the exit codes stay as they are. #423 asked that exit 0 alone no longer
  stand for every stop; this meets it for `--json` callers only.
- **Scope:** #479 and #478 with its duplicate #556 are added (D-27, D-28).

### devflow init (#261)
- **D-01 [operator 2026-09-18, #261]:** `devflow init` finds the local branch that tracks `.planning/config.json` and
  writes it to `devflow.toml` as `base_branch`. No branch name is hardcoded.
- **D-02 [review]:** How it picks the branch, in order: `--base <branch>` when given; else a `base_branch` already in
  `devflow.toml` that passes the checks (the project is set up); else `develop` when it tracks the file; else the only
  local branch that tracks it. The checked-out branch gets no preference, because every topic branch cut from the
  trunk tracks the file too. Phase branches (`feature/phase-*`) and `main` are never candidates. Several candidates:
  refuse, list them, name `--base`. No branch tracks the file: refuse and say the project needs GSD set up
  (`/gsd-new-project`) and its `.planning/` committed. `init` runs no GSD command.
- **D-03 [operator 2026-12-28]:** A repository whose only planning branch is `main` is refused. The message says that
  DevFlow needs an integration branch other than `main`, that creating one changes the repository's branching model,
  and names the commands: `git switch -c develop`, then `devflow init`. `init` creates no branch and switches none;
  there is no `--create-base` flag (dropped after review: most of `init`'s failure cases came from it, and it made a
  setup verb change the branching model). `init` never pushes: it prints the `git push -u` line when a remote exists
  and the base has no upstream. A start does not need the push when the remote has no branch of that name
  (`ensure_base_ref_current` returns `Undeterminable` and warns); remote currency stays `start`'s own check.
- **D-04 [review]:** `base_branch` is written even when it is `develop`. An existing untracked `devflow.toml` keeps
  every byte: after parsing it and finding no `base_branch` key, the line is prepended at byte 0 (after a BOM), which is
  valid for any TOML document without that key and needs no scanner. A key already set to the chosen branch is left
  alone; one set to another branch is refused, naming both values; a file that does not parse is refused. A
  `devflow.toml` that git tracks and that lacks the key is refused, naming the line to add and commit, because `init`
  would otherwise leave a tracked edit behind.
- **D-05 [auto; operator 2026-12-28]:** `init` adds the missing `.gitignore` lines and commits that file alone, on the base branch, so phase
  worktrees get them and the tree ends clean. The lines are the GSD derived files `start` already warns about
  (`GSD_DERIVED_PATHS`, without `.gsd/` per D-27), `.worktrees/` (without it a phase worktree shows as untracked, *probed*), and `devflow.toml`
  per D-06. When git already tracks a derived file, `init` refuses before changing anything and names the
  `git rm --cached` line; it does not run it.
- **D-06 [auto; operator 2026-12-28]:** `devflow.toml` is per checkout: `init` ignores it unless git already tracks it. This is what
  `develop` does in this repository, and it keeps one person's branch name from redirecting other checkouts. A second
  clone runs `devflow init` itself. The run reads the file from the project root, so phase worktrees need no copy.
- **D-07 [review]:** `init` checks everything before it writes, and refuses, changing nothing, when:
  - it is not at the top level of the main work tree (a subdirectory, a linked worktree, a bare repository);
  - HEAD is detached or has no commit yet;
  - a DevFlow run is live in the project (`init` commits on the primary checkout);
  - the tree has uncommitted or untracked files, naming them. Two exceptions: untracked files that the new ignore lines
    cover, and a `.gitignore` whose only change is `init`'s own lines (a retry after a failed commit);
  - the base is not the checked-out branch and `.gitignore` needs lines, naming `git switch <base>`;
  - `DEVFLOW_BASE_BRANCH` is set to a different value, naming `unset DEVFLOW_BASE_BRANCH`, since it would outrank the
    file `init` writes.
- **D-08 [auto, order added by review]:** One verb, one job. Order of changes: commit `.gitignore`, then write
  `devflow.toml` last. A failed commit (a hook, no identity, a
  signing prompt) is reported with git's error and the exact line to run again; running `devflow init` again then
  finishes the job, by D-07's `.gitignore` exception. Run again on a project that is set up, it
  says so, changes nothing and exits 0. It has no `--force`, never updates other settings and asks no interactive
  question. #217's wider list (scaffolding, hooks, branch protection, memory registration) is out.

### devflow doctor and start (#261)
- **D-09 [operator 2026-09-18, #261, for the effect check; auto for the rest]:** `doctor` gains a setup section that
  checks effects, not the presence of a file:
  1. the resolved base is an existing local branch whose tip tracks `.planning/config.json`, naming the base and where
     its value came from (`DEVFLOW_BASE_BRANCH`, `devflow.toml` or the default). A base value that does not resolve
     (for example `main`) is shown as a failed check, not as a crash;
  2. `devflow.toml`, if present, parses;
  3. the `.gitignore` rules of D-05 are in force and no derived file is tracked (a tracked `devflow.toml` is allowed,
     per D-06);
  4. the tree is clean (a warning, since a dirty tree is normal between runs).

  Each failure names its fix. `doctor` stays read-only and exits 0; `--json` gains one additive key. Outside a git
  project the section is skipped. `init` and `doctor` use the same check functions, and D-04, D-05 and D-07 refuse every
  case `init` cannot fix, so a successful `init` is followed by a passing setup section.
- **D-10 [review]:** `unattended_config_condition` is not a `start` refusal: it runs in the runner's stage preflight,
  after the fork, reads the worktree, and blocks only in auto mode (`preflight.rs` near lines 1264 to 1304). The dry
  run never reaches it. So `start` and `start --dry-run` gain a check of their own, in the path they share, before any
  git scaffolding: the base branch's tip must hold `.planning/config.json`. In auto mode a miss is a refusal that names
  the base, where its value came from (known at this point) and `devflow init`; in supervise mode it is a printed
  note. The runner's check stays as it is and does not try to name the source, which the run state does not record.
- **D-11 [review]:** A default base `develop` with no local branch is refused by `start` and by `start --dry-run`,
  before the remote currency check and before any git scaffolding or run state. With `origin/develop` present the message
  names `git branch develop origin/develop`; otherwise `devflow init`. Outside a git work tree the existing refusal
  stands and this one is not reached. Today the dry run passes such a repository with exit 0 *(probed)*; a real
  start then fails at the currency check when `origin/develop` exists (read in `preflight.rs` 477 to 499, not run) or
  at git's `invalid reference: develop` when it does not *(probed with git alone)*. The comments that call this a
  useful fall-open are corrected in the same change: `commands.rs`, `preflight.rs` and `config.rs` near line 113. The
  new message does not say "merges phase work back into it".

### start --base (#186, #207)
- **D-12 [auto, widened by review; operator 2026-12-28]:** `devflow start --base <branch>` applies to that run only. Order: flag,
  `DEVFLOW_BASE_BRANCH`, `devflow.toml`, `develop`. The base is resolved once, with the flag, and that one value is
  used everywhere in `start`, including `gather_guard_facts`, which today calls `config::base_branch` by itself when a
  leftover branch or worktree exists (`commands.rs` near line 1641). A valid flag is not refused because of a bad
  environment or file value it outranks. It passes the same checks as a configured base (`main` stays refused), is
  honoured by `--dry-run` and `--no-worktree`, and is never written to `devflow.toml`. `resume` has no `--base`. Default
  behaviour never follows the checked-out branch.
- **D-13 [review; operator 2026-12-28]:** The run records the base name in `State::base_branch` and also the commit it forked from, in a new
  additive state field. Later steps that measure the phase's own commits (commit counts, review base, orphan check,
  discard, cleanup) use `refs/heads/<base>` while that branch exists and the recorded fork commit, with a printed
  notice, once it is gone. None falls back to `develop` silently, and none fails for good because a predecessor branch
  was merged and deleted. Two more fixes the stacked case needs:
  - `--no-worktree` creates the phase branch straight from the base (`git checkout -b <branch> refs/heads/<base>`). The
    current two-step form checks the base out first, which git refuses when a phase worktree holds it *(probed)*.
  - The stale-base refusal names a command that works when the base is checked out in another worktree; today it says
    `git checkout <base>` (`preflight.rs` near lines 524 and 721).

  The start note says the run forks from the base and is measured against it, and drops "phase work merges back into
  it". Not decided here, left to Phase 57: the PR base of a stacked phase at close-out, and whether `cleanup` should
  keep a branch that a live run names as its base.
- **D-14 [review]:** #207 is closed where the issue says it must be, at the consumers. `start` still requires
  `refs/heads/<base>` to exist (`show-ref --verify`, as today). Every git call that takes the base as a revision is
  given `refs/heads/<base>`: the worktree fork, the `--no-worktree` fork, merge-base, commit ranges, the reachability
  and currency checks. The plain name is kept where git wants a branch name. So a branch named `@`, or one sharing its
  name with a tag, forks from the branch the operator named instead of being refused. A stricter check at `start`
  alone would not do: with a tag of the same name, `git merge-base <name> HEAD` silently uses the tag, and
  `git rev-parse --symbolic-full-name <name>` exits 0 with empty output *(both probed)*, so a tag created during a run
  would redirect later steps. `worktree::add` keeps its signature; its caller passes the qualified ref. The doc comment
  that says this gap is open (R-01) is updated.

### devflow wait --json (#423 part 1)
- **D-15 [auto; operator 2026-12-28]:** `devflow wait --json` prints exactly one JSON object on stdout with a `kind`. The exit codes do not
  change: 0, 1 and 75 are the operator's map (54.3 D-03; Q1 = A, 2026-12-02), and agents loop on them. The plain line
  changes only as D-22 says. Errors before the wait starts (bad arguments, no project) stay plain text on stderr with
  nothing on stdout. — **Reversibility:** costly — callers' scripts will depend on the field names and kind values.
- **D-16 [review]:** The values of `kind` are fixed here. From `StopKind::name()`: `gate_open`, `question_open`,
  `stage_failure_gate`, `rate_limit_gate`, `unknown_gate`, `finished`, `until_cap`, `paused`, `stopped`, `failed`,
  `aborted`, `runner_dead`. For the outcomes that are not stops: `running`, `no_run`, `state_unreadable`,
  `liveness_unreadable`. These four live in a wrapper type around `StopKind`, not in it: `StopKind::ALL` is pinned at
  13 by the exit-code map and notify-hook tests (54.3 D-10). `superseded` is not listed, because a standalone `wait`
  starts from now (`WaitFrom::Now`) and cannot reach it. Every outcome carries a kind by construction.
- **D-17 [review]:** The keys are fixed here: `kind`, `phase`, `stage`, `exit_code`, `message` (the plain line),
  `gate_id`, `gate_kind`, and `runner_exiting` (true when the stop was found while the runner still holds its lock,
  which the plain line already says). An absent value is `null`, never guessed. The object describes the run that
  exists for the phase when `wait` looks; it is not tied to an earlier launch.
- **D-18 [auto]:** `finished` means the run ended after a passing Validate. It does not mean merged, and the help and
  OPERATIONS.md say so. No merge field: DevFlow keeps no record of a merge, and inferring one from branch history is
  the mistake #423 reports. Phase 57 decides how a chain learns of a merge.
- **D-19 [auto]:** Only `wait` gets `--json`. A caller of `start`, `resume` or a gate verb runs `wait --json` next.

### Validate gate text (#541, #459)
- **D-20 [review]:** The approve clause of a verification gate is written from the evidence the gate opened with, not
  from its kind. The router says so itself: `next_step` routes "never from a gate's kind" (`pipeline_outcomes.rs` near
  line 961), and one kind covers several routes (a `clean_pass` gate can run Validate again or another review round;
  `failure_cap` and `ambiguous_verdict` gates can sit over `gaps_found`). The clause is
  `step_phrase(next_step(Trigger::Approve(opening evidence)))`, led by the GSD status in plain words. For `gaps_found`:
  approve runs a gap-closure pass (Plan `--gaps`, Code `--gaps-only`, then Validate) and does not finish the run. The
  external-review gates keep the text they have (`review_gate_context`). Where GSD's status could not be read
  (`reader_failure`), and for `no_gap_closure_plan`, the general rule stays, reworded so it does not read as "approve
  accepts the result".
- **D-21 [auto]:** A short trailing note keeps the reason the generic text existed: approve reads GSD's status again,
  and if it has changed, the new status decides.
- **D-22 [review]:** The clause is written once, when the gate opens, and stored with the gate, so every surface shows
  the same words without reading evidence again: `gate show`, `gate list`, the pending-gate block of `status`, and the
  `wait` line, which carries a short form beside the approve command (#541 asks for all of these). Research confirms
  where the gate keeps it; `wait` reads only the gate's stage, kind and id today. `devflow status` names the gate kind
  in both places it prints a pending gate: the default headline (`pending_gate_word`, which says only "gate" for every
  verification kind) and the `gate: pending` line of `--verbose`, which keeps those words and adds the kind after
  them, so existing matches still work (#459).
- **D-23 [auto]:** Only text changes. No route, gate kind or answer changes, including the `gaps_found` gate at Code.

### Proof
- **D-24 [review]:** Each part has a case that must fail for the right reason, asserted on the message or on an
  outcome a wrong implementation cannot produce:
  - init: a `main`-only GSD fixture is refused by `devflow init` with D-03's message and by
    `start --mode auto --dry-run`; after `git switch -c develop` and `devflow init` the dry run is accepted, and a
    fixture whose base lacks `.planning/config.json` is refused with D-10's message; `doctor`'s setup section passes; a real fork with the agent
    stubbed passes the runner's own unattended check, and fails it when the base's committed config is removed while
    the primary checkout's copy stays. Refusals (several candidates with none preferred, `main` only, a dirty tree, a
    conflicting `base_branch`, a tracked derived file, a differing `DEVFLOW_BASE_BRANCH`) each leave HEAD, the index,
    the tree and `devflow.toml` unchanged. A rejecting commit hook followed by a second `devflow init` ends set up.
  - small fixes: D-27 and D-28 carry their own cases.
  - base: with the branch, HEAD and a same-named tag on three different commits, the fork's HEAD and the review base
    are the branch's commit, for `@` and for the tag case, in both fork modes. A run stacked on a phase branch that is
    checked out in its own worktree starts in both fork modes and records the fork commit; after that branch is
    deleted, commit counts and the review base still work and print the notice.
  - wait: the same branch history once at a question gate and once finished gives `question_open` and `finished`, both
    with exit 0, one JSON object each, and the gate's id and kind on the first.
  - gate text: expected wording is written by hand for each combination of GSD status, pass-on-HEAD and review fact,
    including one kind with two different routes; no expected value is taken from the router. The old generic clause
    is absent at `gaps_found`.
- **D-25 [review]:** Property tests in `crates/devflow-cli/tests/` (where `proptest` is a dependency), for two rules:
  after `init`'s edit of a valid `devflow.toml` without the key, the production resolver (environment unset) returns
  the chosen branch and every original byte follows the inserted line unchanged; and for generated collisions of a
  branch name with tags and remote branches, the fork's HEAD equals `refs/heads/<name>` (bounded cases, one shared
  repository fixture).

### Small fixes on the first-start path (#479, #478, #556)
- **D-27 [operator 2026-12-28, #479]:** `.gsd/` leaves `GSD_DERIVED_PATHS`: GSD writes its own `.gsd/.gitignore`, so
  the project needs no rule, and `init` must not write one. The check that names files git already tracks under
  `.gsd/` stays, since an ignore rule does not untrack a committed file. Proof: a fresh worktree with no `.gsd/`
  prints no `.gsd/` warning; a repository with a committed file under `.gsd/` still gets the `git rm --cached` line.
- **D-28 [operator 2026-12-28, #478, #556]:** `start`'s reachability check accepts a ROADMAP heading in either form,
  `### Phase 7:` or `### Phase 07:`, and `### Phase 7.1:` or `### Phase 07.1:`, matching the phase id up to the colon.
  Proof: 7 and 07 both pass for phase 7; 07.1 passes for phase 7.1; a roadmap holding only `### Phase 70:` is still
  refused for phase 7. #550 (GSD workstreams) is not part of this.

### Process steps
- **D-26 [informational]:** The run goes through DevFlow (`devflow start --phase 56 --agent claude --mode supervise
  --until plan`), then an external challenge review of the plans before Code. The review tier is stated in
  `56-RUN-NOTES.md` when planning starts.

### Claude's Discretion
- Message wording, the module `init` lives in, the name of doctor's JSON key and of the new state field.
- Whether an additive `devflow-core` item is needed beyond the state field. `BaseBranchSource` is a public enum without
  `non_exhaustive`, so a new variant is a breaking change; resolving the flag in the CLI avoids it. Run the semver
  check in AGENTS.md before committing any change to a `pub` item, the new `State` field included.

</decisions>

<canonical_refs>
## Canonical References

**Downstream agents MUST read these before planning or implementing.**

### Scope
- `.planning/ROADMAP.md` § Phase 56 and § Phase 57 — the goal, and what moved to Phase 57
- GitHub issues #261 (with its 2026-12-04 comment), #423 (part 1), #186, #207, #541, #459, #479, #478, #556 — read
  with `gh issue view`
- `.planning/phases/56-devflow-init-and-run-chaining/56-CONTEXT-REVIEW.md` — review round 1: what changed and why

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
- `crates/devflow-cli/src/wait.rs`: `StopKind` lists 13 stops with stable names and one exit-code map. `WaitOutcome`
  holds only `code` and `line`, and five sites build it without a `StopKind`. `Carried::at_deadline` is where a stop
  found while the runner is still exiting is reported.
- `crates/devflow-cli/src/commands.rs`: `gsd_derived_paths_warning` / `GSD_DERIVED_PATHS` (the ignore check, which
  already lists tracked files apart), `ensure_base_is_a_local_branch`, `doctor_checks` / `doctor_json_body`,
  `uncommitted_changes`, `gather_guard_facts`.
- `crates/devflow-cli/src/preflight.rs`: `resolve_start_base` (not the only place `start` resolves the base, see D-12),
  `ensure_base_ref_current`, `unattended_config_condition` (runner side, see D-10).
- `crates/devflow-cli/src/pipeline_outcomes.rs`: `next_step`, `step_phrase`, `review_gate_context`,
  `way_on_sentence_for`, `approve_route`.
- Consumers of the base as a revision (D-14): `worktree::add`'s caller, `GitFlow::feature_start` and
  `commits_not_in_develop` (`devflow-core/src/git.rs`), `review_base_for` (`review.rs`), `plan_snapshot.rs` ranges,
  `phase_reachability_on_base`, the orphan check.

### Established Patterns
- `config::base_branch` fails hard on a bad explicit value; only the default arm cannot fail. Keep that.
- Approve routes on a fresh read (D-45 rule 2). The text of D-20 states what the opening evidence would route to;
  D-21's note covers a change between opening and answer.
- `GateKind` is in `crates/devflow-core/src/gates.rs`; no variant is needed here.
- A test pins `doctor --json`'s keys (`doctor_json_is_unchanged`); the new key changes it on purpose. A test near
  `pipeline_outcomes.rs` line 14012 asserts the old generic approve rule and changes with D-20.
- The workspace has `toml`, not `toml_edit`; D-04 needs neither a new dependency nor a scanner.

### Integration Points
- `main.rs` `Command` enum: new `Init`, a `base` argument on `Start`, `json` on `Wait`; help snapshots follow.

</code_context>

<specifics>
## Specific Ideas

- The case to satisfy is #261's 2026-12-04 comment: `/gsd-new-project` done, roadmap committed, only `main` exists. After
  `git switch -c develop` and one `devflow init`, `devflow start --phase 1 --mode auto` gets past its setup checks.
- #423's incident: a script read exit 0 at a question gate as "phase done" and started five dependent phases.

</specifics>

<deferred>
## Deferred Ideas

- **#635** (review the default settings, and update an existing project's settings). The issue suggests deciding it with
  this phase so `init` and the update path share a design. Kept out: D-04 and D-08 leave existing settings untouched, so
  a later update path does not have to undo anything `init` does.
- `--through` chaining, how a chain learns of a merge, and the close-out of a stacked phase: Phase 57.
- **#638** (an observer that reports every stop) needs D-16's kinds and follows this phase; **#353** (Antigravity over
  ACP) is placed shortly after this phase by the operator (2026-12-25).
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
*Context gathered: 2026-12-27; revised after review round 1 the same day; operator decisions recorded 2026-12-28*
