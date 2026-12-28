# Phase 56: devflow init and run chaining - Research

**Researched:** 2026-12-28
**Domain:** Rust CLI over git subprocesses (project setup, base-branch handling, machine-readable output, gate text)
**Confidence:** HIGH for the site lists and git behaviour (read in source or probed); MEDIUM for the design proposals (not built)

<user_constraints>
## User Constraints (from CONTEXT.md)

### Locked Decisions

### Provenance
Gathered with `/gsd-discuss-phase 56 --auto`. **[operator]** marks a decision the operator made earlier, with its
source. **[auto]** marks Claude's pick, not yet seen by the operator. **[review]** marks a decision changed by review
round 1 or 2 (codex, claude and agy lanes; each change was checked against the source first). Facts marked *(probed)* were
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
  and names the commands: `git switch -c develop main`, then `devflow init` (the start point is named so the new
  branch holds the planning files whatever is checked out). When a local `develop` exists without the planning files,
  the message says so instead. `init` creates no branch and switches none; there is no `--create-base` flag (dropped
  after review: most of `init`'s failure cases came from it, and it made a setup verb change the branching model).
  `init` never pushes. Whenever the base ends with commits its remote branch lacks, or has no remote branch, `init`
  prints the push line and says why it matters: once the remote branch moves, `start` refuses the base as diverged
  (`preflight.rs` 496 to 499, 708 to 716). Where the base is protected, the commit goes up through a pull request.
- **D-04 [review]:** `base_branch` is written even when it is `develop`. An existing untracked `devflow.toml` keeps
  every byte: after parsing it and finding no `base_branch` key, the line is prepended at byte 0 (after a BOM), which is
  valid for any TOML document without that key and needs no scanner. A key already set to the chosen branch is left
  alone; one set to another branch is refused, naming both values; a file that does not parse is refused. A
  `devflow.toml` that git tracks and that lacks the key is refused, naming the line to add and commit, because `init`
  would otherwise leave a tracked edit behind.
- **D-05 [auto; operator 2026-12-28]:** `init` adds the missing `.gitignore` lines and commits that file alone, on the
  base branch, so phase worktrees get them and the tree ends clean. The lines are the GSD derived files `start`
  already warns about (`GSD_DERIVED_PATHS`, without `.gsd/` per D-27), `.worktrees/` (without it a phase worktree shows
  as untracked, *probed*), `.devflow/` (DevFlow's own run files; nothing ignores them today, and this repository lists
  them by hand), and `devflow.toml` per D-06. What counts is the base branch's committed tree: its `.gitignore` and
  the files it tracks. Rules that hold only on another branch, in `.git/info/exclude` or in a global ignore file do
  not count, because a phase worktree does not get them. When the base tracks a derived file, `init` refuses before
  changing anything and names the `git rm --cached` line; it does not run it.
- **D-06 [auto; operator 2026-12-28]:** `devflow.toml` is per checkout: `init` ignores it unless git already tracks it. This is what
  `develop` does in this repository, and it keeps one person's branch name from redirecting other checkouts. A second
  clone runs `devflow init` itself. The run reads the file from the project root, so phase worktrees need no copy.
- **D-07 [review]:** `init` checks everything before it writes, and refuses, changing nothing, when:
  - it is not in a git work tree, or not at the top level of the main work tree (a subdirectory, a linked worktree, a
    bare repository);
  - HEAD is detached or has no commit yet;
  - a DevFlow run is live in the project (`init` commits on the primary checkout);
  - the tree has uncommitted or untracked files, naming them. Exceptions: untracked files that the new ignore lines
    cover (`.devflow/` included), and a `.gitignore` whose only change is `init`'s own lines (a retry after a failed
    commit);
  - the base's committed tree needs `init`'s `.gitignore` commit and the base is not the checked-out branch, naming
    `git switch <base>`;
  - `DEVFLOW_BASE_BRANCH` is set to a different value, naming `unset DEVFLOW_BASE_BRANCH`, since it would outrank the
    file `init` writes.
- **D-08 [auto, order added by review]:** One verb, one job. Order of changes: commit `.gitignore`, then write
  `devflow.toml` last. A failed commit (a hook, no identity, a
  signing prompt) is reported with git's error and the exact line to run again; running `devflow init` again then
  finishes the job, by D-07's `.gitignore` exception. Run again on a project that is set up, it
  says so, changes nothing and exits 0. It has no `--force`, never updates other settings and asks no interactive
  question. #217's wider list (scaffolding, hooks, branch protection, memory registration) is out.

### devflow doctor and start (#261)
- **D-09 [operator 2026-09-18, #261, for the effect check; auto for the rest; operator 2026-12-28 for exit 0]:**
  `doctor` gains a setup section that checks effects, not the presence of a file. Each line says which branch or
  checkout it read:
  1. the resolved base is an existing local branch whose tip holds a `.planning/config.json` that parses as a JSON
     object (the same test the runner applies), naming the base and where its value came from
     (`DEVFLOW_BASE_BRANCH`, `devflow.toml` or the default). A base value that does not resolve (for example `main`) is
     shown as a failed check, not as a crash;
  2. `devflow.toml`, if present, parses;
  3. on the base's committed tree, the `.gitignore` rules of D-05 are present and no derived file is tracked (a
     tracked `devflow.toml` is allowed, per D-06);
  4. the base is not ahead of its remote branch (a warning that names the push, per D-03);
  5. the primary checkout is clean (a warning, since a dirty tree is normal between runs).

  Each failure names its fix. `doctor` stays read-only and exits 0; `--json` gains one additive key. Outside a git
  project the section is skipped. `init` and `doctor` use the same check functions, and D-04, D-05 and D-07 refuse every
  case `init` cannot fix, so a successful `init` is followed by a setup section with no failed check.
- **D-10 [review]:** `unattended_config_condition` (`preflight.rs` near line 912) is not a `start` refusal: it is called
  from the runner's stage preflight (near lines 1264 to 1304), after the fork, reads the worktree, and blocks only in
  auto mode. The dry run never reaches it. So `start` and `start --dry-run` gain one check function of their own: the
  base's tip must hold a `.planning/config.json` that parses as a JSON object. In auto mode a miss is a refusal that
  names the base, where its value came from and `devflow init`; in supervise mode it is a note on the stream `start`
  uses for its other notes (stderr on a real start). Where it runs:
  - real `start`: after the remote currency step, which may fast-forward the base (the ordering comment at
    `commands.rs` 1230 to 1244 gives the reason), and before any worktree or branch is created;
  - dry run: on the local tip as it is, and its "not checked by the dry run" line says the base was not brought up to
    date first. This amends 52.1 D-27 ("the dry run reads no base tree") for this one read; OPERATIONS.md follows.

  The runner's own message may also name the recorded base and `devflow init` (the state records the base name, not
  its source), so a `resume` gets the fix named too.
- **D-11 [review]:** A default base `develop` with no local branch is refused by `start` and by `start --dry-run`, before
  the remote currency check and before any git scaffolding or run state. With `origin/develop` present the message
  names `git branch develop origin/develop`; otherwise `devflow init`. A project root that is not a git work tree gets
  a refusal of its own first, saying that; none exists before base resolution today (`project_root` in `main.rs`
  returns the directory when it finds no `.git`, and the dry run exits 0 there). Today the dry run passes a
  repository without `develop` with exit 0 *(probed)*; a real start then fails at the currency check when
  `origin/develop` exists (read in `preflight.rs` 477 to 499, not run) or at git's `invalid reference: develop` when it
  does not *(probed with git alone)*. The comments that call this a useful fall-open are corrected in the same
  change: `commands.rs`, `preflight.rs` and `config.rs` near line 113. The new message does not say "merges phase work
  back into it".

### start --base (#186, #207)
- **D-12 [auto, widened by review; operator 2026-12-28]:** `devflow start --base <branch>` applies to that run only.
  Order: flag, `DEVFLOW_BASE_BRANCH`, `devflow.toml`, `develop`. The base name is resolved once, with the flag, and that
  one value is used everywhere in `start`. Two places in `gather_guard_facts` read the project's configuration by
  themselves today and must not when the flag is given: `GitFlow::for_project` (`commands.rs` near line 1638, which
  warns about an invalid environment or file value on every start) and `config::base_branch` (near line 1641, when a
  leftover branch or worktree exists). A valid flag is neither refused nor warned about because of a bad value it
  outranks. The order of `start`'s refusals does not change: the run guards (live, finished, leftover) still come
  before the check that the base is a local branch. The flag passes the same checks as a configured base (`main`
  stays refused), is honoured by `--dry-run` and `--no-worktree`, and is never written to `devflow.toml`. `resume` has no
  `--base`. Default behaviour never follows the checked-out branch.
- **D-13 [review; operator 2026-12-28]:** What this phase guarantees for a run forked from a branch other than the
  project's base, a phase branch included:
  1. **One commit, checked, forked and recorded.** After the currency step, `start` resolves `refs/heads/<base>` to a
     commit once. D-10's check reads that commit, both fork modes fork from that commit, and the run records it in a
     new additive state field beside `State::base_branch`. A base that moves in between changes nothing.
  2. **`--no-worktree` forks without checking the base out** (`git checkout -b <branch> <commit>`). The current
     two-step form checks the base out first, which git refuses when a phase worktree holds it *(probed)*.
  3. **The stale-base and diverged refusals name a command that works** when the base is checked out in another
     worktree; today both say `git checkout <base>` (`preflight.rs` near lines 530 and 713).
  4. **"The phase's own commits" survives a deleted base.** The steps that measure the phase's own work (commit counts,
     the review base, the orphan check, the idle-timeout commit log) use `refs/heads/<base>` while it exists. Once it
     is gone they use the recorded fork commit, with a printed notice, but only while that commit is still an
     ancestor of the phase branch. If it is not (the phase branch was rebased), they stop with a message naming the
     deleted base and the fork commit. `phase_commit_count_in` returns a plain zero when its range is invalid
     (`agent_result.rs` near line 2783), so the choice is made before it is called.
  5. **"Is it merged" is not answered from the fork commit.** `cleanup` and `discard` decide whether a branch is safe
     to delete by counting `<base>..<branch>` and reading zero as merged. A fork commit never moves, so that count
     could never reach zero. When the recorded base is gone these two keep today's safeguards, say that the merge
     cannot be checked because the base branch no longer exists, and name it. When the run's state is gone too, they
     compare against the project's base, as today, and print which base they used.

  The start note says the run forks from the base and is measured against it, and drops "phase work merges back into
  it". Left to Phase 57: the PR base of a stacked phase at close-out, which branch a stacked run counts as merged
  into, and whether `cleanup` keeps a branch that a live run names as its base.
- **D-14 [review]:** #207 is closed where the issue says it must be, at the consumers. `start` still requires
  `refs/heads/<base>` to exist (`show-ref --verify`, as today). Every git call that takes a branch as a revision is
  given the full ref, on both sides of a range: `refs/heads/<base>`, `refs/heads/<phase branch>` and
  `refs/remotes/origin/<base>`. The plain name is kept where git wants a branch name (checkout, branch creation and
  deletion, the protected-branch comparison). `GitFlowConfig.develop` therefore stays a plain name, and the
  qualifying happens inside the functions that use it as a revision, through one helper, with a separate way to
  pass D-13's fork commit. Known sites, for the planner to complete:
  - `devflow-core/src/git.rs`: `is_merged_into_develop`, `commits_not_in_develop`, `cleanup_merged_to`,
    `list_feature_branches`, `feature_start`;
  - `devflow-core`: `agent_result::phase_commit_count_in`, `plan_snapshot` ranges, the idle-timeout commit log in
    `monitor.rs`;
  - `devflow-cli`: the worktree fork's caller, `review_base_for`, `phase_artifact_on_base` and the `--reviews` file
    check (`commands.rs`), `phase_reachability_on_base` and the currency check with its fetch (`preflight.rs`, where
    only the fast-forward spells `refs/remotes/` today), the orphan check.

  So a branch named `@`, or one sharing its name with a tag, forks from and is measured against the branch the
  operator named. A stricter check at `start` alone would not do: with a tag of the same name,
  `git merge-base <name> HEAD` silently uses the tag, and `git rev-parse --symbolic-full-name <name>` exits 0 with
  empty output *(both probed)*. A source-scan test, in the style of `doc_check`, fails when a base or phase branch is
  passed bare to a revision argument, so a missed or new site is caught. The doc comment that says this gap is open
  (R-01) is updated.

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
- **D-17 [review]:** The keys and their JSON types are fixed here: `kind` (string), `phase` (always a string, also for
  a whole-number phase, unlike `PhaseId`'s own number-or-string form), `stage` (string or null), `exit_code` (number),
  `message` (string, the plain line), `gate_id` and `gate_kind` (string or null; the kind is the gate kind's
  snake_case name), and `runner_exiting` (always a boolean: true when the plain line carries its "runner is still
  exiting" note, which covers a held lock and a unit that is still stopping). An absent value is `null`, never
  guessed. The object describes the run that exists for the phase when `wait` looks; it is not tied to an earlier
  launch.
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
- **D-22 [review]:** Two texts, both written once when the gate opens, so every surface shows the same words without
  reading evidence again:
  - the full clause goes into the gate's context, which `gate show`, `gate list` and the pending-gate block of `status`
    already print. Every site that opens a verification gate is covered, including the two that build their context
    directly (`code_gaps::after_code_failure` and `reopen_verification_gate`);
  - a short form for the `wait` line, beside the approve command (#541 asks for it there too), is stored in the gate
    file under a key of its own beside the `GateFile` fields, the way a question gate's spec is (`WithQuestion` in
    `gates.rs`). `GateFile`, `GateLabel` and `OpenGate` are public structs without `non_exhaustive`, so they get no new
    field. `wait` reads the short form in the same read that gives it the gate's id; a gate written by an older
    binary has none, and its line stays as it is today.

  The contexts of the external-review gates stay byte for byte as they are: approve compares a reviewer-change gate's
  stored context with a fresh one (`approve_route`). `devflow status` names the gate kind in both places it prints a
  pending gate: the default headline (`pending_gate_word`, which says only "gate" for every verification kind) and
  the `gate: pending` line of `--verbose`, which keeps those words and adds the kind after them, so existing matches
  still work (#459).
- **D-23 [auto]:** Only text changes. No route, gate kind or answer changes, including the `gaps_found` gate at Code.

### Proof
- **D-24 [review]:** Each part has a case that must fail for the right reason, asserted on the message or on an
  outcome a wrong implementation cannot produce:
  - init and start: a `main`-only GSD fixture is refused by `devflow init` with D-03's message; after
    `git switch -c develop main` and `devflow init`, `doctor`'s setup section has no failed check and
    `start --mode auto --dry-run` is accepted. A base without `.planning/config.json`, and one whose file is not a
    JSON object, are refused by `start --mode auto` with D-10's message, and no branch or worktree exists afterwards.
    Separately, the runner's check is called on a worktree whose config was removed while the primary checkout
    keeps its copy: it fails in auto mode and passes once the file is back. A topic checkout that has the ignore
    rules while the base lacks them is not reported as set up. `init`, then a new commit on the remote base, then
    `start`: the refusal is the diverged one D-03 warns of. Each `init` refusal (several candidates, `main` only, a
    dirty tree, a conflicting `base_branch`, a derived file tracked on the base, a differing `DEVFLOW_BASE_BRANCH`)
    leaves HEAD, the index, the tree and `devflow.toml` unchanged. A rejecting commit hook followed by a second
    `devflow init` ends set up. A set-up project with `.devflow/` run files present reports "already set up".
  - base: with the branch, HEAD and a same-named tag on three different commits, the fork's HEAD, the review base,
    the commit count and the reachability read (a ROADMAP that differs on the tag) all use the branch's commit, for
    `@` and for the tag case, in both fork modes. A tag named like the phase branch does not make an unmerged phase
    branch count as merged. The base is advanced between resolution and fork: the checked, forked and recorded
    commits are the same one. A run stacked on a phase branch that is checked out in its own worktree starts in
    both fork modes. After that branch is deleted: commit counts and the review base still work and print the
    notice; after a rebase of the phase branch they stop with D-13's message; `cleanup` and `discard` keep the branch
    and say the merge cannot be checked.
  - wait: one table test from every place an outcome is built to its kind and exit code, covering all sixteen kinds,
    the exit 75 path and `runner_exiting`, and asserting the full key set and the types of D-17. The same branch
    history at a question gate, paused, stopped, at an `--until` cap and finished gives five different kinds, each
    with its expected exit code, one JSON object each.
  - gate text: expected wording is written by hand for each combination of GSD status, pass-on-HEAD and review fact,
    including one kind with two different routes; no expected value is taken from the router. The old generic clause
    is absent at `gaps_found`. Across a process boundary: the evidence changes after the gate opens, the four
    surfaces still show the opening clause for that gate id, and the approve still routes on the fresh evidence. A
    reviewer-change gate still approves (its context is unchanged).
  - small fixes: D-27 and D-28 carry their own cases.
- **D-25 [review]:** Property tests in the CLI crate, where the code under test is reachable (the crate has no
  library target, so an integration test under `tests/` can only drive the binary), for two rules:
  - for any `devflow.toml` the production configuration reader accepts and that has no `base_branch`, and any legal
    branch name (including ones that need TOML escaping): after `init`'s edit the production resolver, with the
    environment unset, returns that branch, and removing the inserted line gives back the original bytes exactly,
    with and without a BOM;
  - for generated collisions of a branch name with a tag and with a ref directly under `refs/`, each on a commit of
    its own, the fork's HEAD and the measured range use `refs/heads/<name>` (bounded cases, one shared repository
    fixture).

### Small fixes on the first-start path (#479, #478, #556)
- **D-27 [operator 2026-12-28, #479]:** `.gsd/` leaves the list of ignore lines `start` asks for and `init` writes: GSD
  writes its own `.gsd/.gitignore`. The check that names files git already tracks under `.gsd/` stays, since an ignore
  rule does not untrack a committed file; today one list drives both checks (`GSD_DERIVED_PATHS`), so they become
  two. Proof: a fresh worktree with no `.gsd/` and no rules still warns about `.planning/state.json` and
  `.planning/milestone.lock` and does not mention `.gsd/`; a repository with a committed file under `.gsd/` gets the
  `git rm --cached` line and no request to ignore `.gsd/`.
- **D-28 [operator 2026-12-28, #478, #556]:** `start`'s reachability check accepts a ROADMAP heading in either form,
  `### Phase 7:` or `### Phase 07:`, and `### Phase 7.1:` or `### Phase 07.1:`, matching the whole phase id up to the
  colon. Its refusal names both forms. Proof, with the phase directory committed in every fixture so only the
  heading decides: all four forms are found; phase 7 is not found in a roadmap holding only `### Phase 07.1:` or
  only `### Phase 70:`, and phase 7.1 is not found in one holding only `### Phase 07.10:`. #550 (GSD workstreams) is
  not part of this.

### Process steps
- **D-26 [informational]:** The run goes through DevFlow (`devflow start --phase 56 --agent claude --mode supervise
  --until plan`), then an external challenge review of the plans before Code. The review tier is stated in
  `56-RUN-NOTES.md` when planning starts.

### Claude's Discretion

- Message wording, the module `init` lives in, the name of doctor's JSON key and of the new state field.
- Whether an additive `devflow-core` item is needed beyond the state field and D-22's gate-file key. `BaseBranchSource` is a public enum without
  `non_exhaustive`, so a new variant is a breaking change; resolving the flag in the CLI avoids it. Run the semver
  check in AGENTS.md before committing any change to a `pub` item, the new `State` field included.

### Deferred Ideas (OUT OF SCOPE)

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
</user_constraints>

<phase_requirements>
## Phase Requirements

| ID | Description | Research Support |
|----|-------------|------------------|
| #261 | `devflow init` sets a GSD project up; `doctor` checks it | "Setup checks and init", "Doctor", Pitfalls 1, 2, 3, 9, 10 |
| #186 | `devflow start --base <branch>` for one run | "Start flow, in order", Site list B, Pitfalls 4, 5 |
| #207 | A base name always means the local branch, at the fork and at every consumer | Site lists A and B, "The revision helper", Pitfalls 4, 6, 7 |
| #423 part 1 | `wait --json` names the kind of stop | "wait outcomes and their kinds" |
| #541 | The `gaps_found` gate says what approve does | "Gate text", approve table, Pitfall 8 |
| #459 | `status` names the gate kind | "Gate text", status words |
| #479 | `.gsd/` leaves the ignore list | "Small fixes" |
| #478, #556 | `start` accepts a zero-padded ROADMAP heading | "Small fixes" |
</phase_requirements>

## Summary

The phase needs no new dependency. Everything it asks for sits on code that exists: `git_command`, `config::base_branch`,
`StopKind`, `next_step` and `step_phrase`, `doctor_json_body`, and the extra-key pattern in `gates.rs`. The risk is
in coverage, not technology. Base and phase branches are passed bare to git in 20-odd places across nine files, and git
silently prefers a tag, or a ref directly under `refs/`, over the branch of the same name.

The locked decisions hold up against the source with five corrections, listed next. The first two change what a task
has to build. The rest are missing sites or a missing way out.

The work splits into a core base (revision helper, fork-commit field, gate-file key), then the CLI parts. `commands.rs`
(27,651 lines) and `preflight.rs` (4,238) are touched by most parts, so those parts have to run one after another.

**Primary recommendation:** Build the core revision type and the `State` fork-commit field first and make every revision
parameter take that type, so a missed site is a compile error. Then do `start`, setup checks, `doctor` and `init` in
that order, with the `wait` kinds and the gate text as independent early plans.

## Where the source disagrees with, or adds to, 56-CONTEXT.md

| # | CONTEXT says | Source or probe says | What to do |
|---|--------------|----------------------|------------|
| 1 | D-10: a `.planning/config.json` that "parses as a JSON object (the same test the runner applies)" | The runner accepts any JSON value. `read_config` is `Ok(serde_json::from_str(&contents)?)` into `Value`, and `auto_chain_active` reads an unknown shape as `false` `[VERIFIED: crates/devflow-core/src/gsd_config.rs:74-83,99-113]`. So `[]` passes the runner's check. Only the write path refuses it ("GSD config root is not a JSON object") `[VERIFIED: crates/devflow-core/src/gsd_config.rs:133-192]` | Build the object test for `start`, `doctor` and `init` as D-10 and D-24 require. Do not reuse `auto_chain_active` for it. Whether the runner is tightened too is Open Question 2 |
| 2 | D-05: "`.devflow/` (DevFlow's own run files; nothing ignores them today)" | DevFlow ignores them itself: `ensure_devflow_dir` writes `<.devflow>/.gitignore` holding `*` `[VERIFIED: crates/devflow-core/src/workflow.rs:132-205]`, pinned by `crates/devflow-core/tests/devflow_dir_gitignore.rs`. Probed: with that file, `git status --porcelain --untracked-files=all` is empty | The `.devflow/` line is harmless and stays, as decided. Do not write a test or message that claims `.devflow/` shows as untracked without it |
| 3 | D-14's site list ("for the planner to complete") | It leaves out seven places: `merge_feature_into_develop`, `feature_start_force`, `no_commits_beyond_base`, `sweep_recorded_merged_branches`, `current_checkout`, the `%(refname:short)` listing and `tag_exists_and_reachable` | Use site lists A and B below |
| 4 | D-13.5: when the recorded base is gone, `cleanup` and `discard` "keep today's safeguards" | `discard` then has no way through. `discard_items` counts first, and an error refuses with "Make `{base}` resolve, then run … again" before `--delete-unmerged-branch` is looked at (`commands.rs` 3916-3980; the flag is judged in `refuse_discard_of_branch`, 4099) | Open Question 1. Needs an answer before that task is written |
| 5 | D-13.4: "the choice is made before it is called" | `evaluate_agent_result` needs a commit count only in Layer 2 with exit 0 at Plan or Code, and in Layer 3 `[VERIFIED: crates/devflow-core/src/agent_result.rs:2827-2860,3350-3396]` | Make the choice lazily, at the count. An up-front stop would discard verdicts that never read the count (Pitfall 5) |

No decision was found to be unbuildable.

## Architectural Responsibility Map

| Capability | Primary Tier | Secondary Tier | Rationale |
|------------|-------------|----------------|-----------|
| Turning a branch name into a revision | `devflow-core` (git layer) | none | `monitor.rs` and `agent_result.rs` need it, so it cannot live in the CLI |
| Choosing base ref or fork commit | `devflow-core` | CLI prints the notice | The choice needs only the state and git; output belongs to the caller |
| Fork commit record | `devflow-core` `State` | none | Persisted run state |
| Base resolution with `--base` | CLI (`preflight.rs`) | `config::base_branch` for the rest | `BaseBranchSource` is an exhaustive public enum, so the flag cannot be a variant |
| Setup checks | CLI, new module | none | Shared by `init`, `doctor`, `start` |
| `init` writes | CLI, new module | `GitFlow::commit_path` | One verb, one job |
| Wait kinds and JSON | CLI (`wait.rs`) | `main.rs` prints | `StopKind` is crate-private |
| Approve clause | CLI (`pipeline_outcomes.rs`) | `gates.rs` stores the short form | The router is in the CLI; the file format is in core |

## Standard Stack

### Core (all already in the workspace)

| Library | Version | Purpose | Why |
|---------|---------|---------|-----|
| `toml` | 1.1.2 (lock) | Parse `devflow.toml`; render the inserted value | `toml::Value::String(name).to_string()` quotes any branch name. Probed with quotes, a backslash and a non-ASCII letter |
| `serde_json` | workspace | `wait --json`, doctor key, gate-file key | Already the output path of `doctor --json` |
| `clap` (derive) | workspace | `Init`, `--base`, `--json` | Existing CLI pattern |
| `proptest` | 1.12.0, dev-dependency of the CLI crate only | D-25 | `[VERIFIED: crates/devflow-cli/Cargo.toml:33]` |
| `tempfile` | 3, dev-dependency only | Test fixtures | Not available to production code (see "Checking ignore rules") |

**Installation:** none.

### Alternatives considered

| Instead of | Could use | Tradeoff |
|------------|-----------|----------|
| Prepending one line | `toml_edit` | Ruled out by D-04; the prepend is enough |
| Git subprocesses | `git2` / `gix` | Out of keeping with the codebase, and a new dependency |

## Package Legitimacy Audit

No external packages are installed in this phase.

**Packages removed due to [SLOP] verdict:** none
**Packages flagged as suspicious [SUS]:** none

## Architecture Patterns

### System Architecture Diagram

```text
devflow init [--base B]
   |  canonical path + git rev-parse (NOT project_root())
   v
 refuse? --(any D-07 case)--> message, exit 1, nothing changed
   | ok
   v
 pick base (D-02) --> setup checks on refs/heads/B's tree
   |                        |
   | rules missing          | all present and key set
   v                        v
 commit .gitignore       "already set up", exit 0
   v
 write devflow.toml (last)

devflow start --base B
   guards --> resolve base once (flag > env > file > develop)
          --> is work tree? local branch? (D-11)
          --> [dry run: D-10 on the local tip, then preview]
          --> currency (may fast-forward B)
          --> C = refs/heads/B^{commit}     <-- one commit from here on
          --> reachability(C) --> D-10 config check(C) --> CONTEXT/PLAN/REVIEWS checks(C)
          --> fork at C: worktree add -b, or checkout -b
          --> state { base_branch: B, <fork commit>: C }

run, later:  measure own commits --> refs/heads/B exists? yes --> range from it
                                              no --> C ancestor of phase branch? yes --> range from C + notice
                                                                                 no --> stop, naming B and C
             "is it merged?"    --> refs/heads/B only, never C

Validate gate opens --> Evidence --> full clause --> gate context --> gate show / list / status
                                 \-> short clause --> gate file key --> wait line
devflow wait --json --> one outcome {kind, code, line, stage, gate} --> one JSON object
```

### Recommended project structure

```text
crates/devflow-core/src/
  git.rs            # revision type + helper, feature_start at a commit, qualified consumers
  state.rs          # fork-commit field
  gates.rs          # additive open function and reader for the short approve clause
crates/devflow-cli/src/
  setup.rs          # NEW: the check functions init, doctor and start share
  init.rs           # NEW: devflow init
```

New modules keep `commands.rs` from growing and let `init` be planned without conflicts. The names are at the planner's
discretion.

### Pattern 1: The revision helper (D-14, D-13)

**What:** one public, additive type in `devflow-core/src/git.rs` that can only be made from a branch name (it becomes
`refs/heads/<name>`), a remote branch (`refs/remotes/origin/<name>`) or a resolved commit. Functions that hand a
value to git as a revision take this type, not `&str`.

**Why a type and not only a function:** eight of the CLI sites take `base: &str` as a parameter. A text scan sees
`base` and cannot tell whether it was qualified. The type settles that at compile time; the source scan then only has
to cover the places that build argument strings themselves.

```rust
// Sketch, not existing code. Names are the planner's choice.
/// A git revision that names one thing whatever tags or refs share its short name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision(String);

impl Revision {
    pub fn local_branch(name: &str) -> Self { Self(format!("refs/heads/{name}")) }
    pub fn origin_branch(name: &str) -> Self { Self(format!("refs/remotes/origin/{name}")) }
    /// A full object id read from git, never operator text.
    pub fn commit(id: &str) -> Self { Self(id.to_owned()) }
    pub fn as_str(&self) -> &str { &self.0 }
}
```

`GitFlowConfig` (`config.rs` 60-69) is a public struct without `non_exhaustive`: no new field, and `develop` stays a plain
name, as D-14 says.

### Pattern 2: Choosing what to measure from (D-13.4)

One core function takes the project root, the base name, the recorded fork commit and the phase branch, and returns one of
three answers:

1. `refs/heads/<base>` exists: that ref, no notice.
2. It is gone, a fork commit is recorded, and `git merge-base --is-ancestor <commit> refs/heads/<phase branch>` succeeds:
   the commit, with a notice.
3. Otherwise: an error naming the deleted base and the fork commit.

**Superseded by 56-01 (plan revision, 2026-12-28):** with no recorded fork commit the start counts as not measured (`Unmeasured`), not as a stop.

A state written by an older binary has no fork commit. When its base is gone it gets answer 3, with text that says no
fork commit was recorded.

Consumers must treat answer 3 differently:

| Consumer | On answer 3 |
|----------|-------------|
| `evaluate_agent_result` Layers 2 and 3 | Stop with the message. `ResultError` is a public exhaustive enum (`Io`, `NoPhaseDir`), so carry it as `ResultError::Io(std::io::Error::other(message))`, not as a new variant `[VERIFIED: crates/devflow-core/src/agent_result.rs:205-213]` |
| `record_validate_failure` (`pipeline_outcomes.rs` 3538) | Stop with the message before the state commit |
| `hand_off_agent` (`pipeline_launch.rs` 2333) | The count goes only into an event, where `None` already means "could not be measured" (`null`). Print the message, keep `null` |
| Orphan check | Opens the stage-failure gate it opens today for a failed read, naming the message |
| `enumerate_phase_commits` (`monitor.rs`) | Never abort: return an empty list and put the message in its existing `Option<String>` note. Its doc comment says losing the verdict is worse than losing the commit names `[VERIFIED: crates/devflow-core/src/monitor.rs:2152-2216]` |
| `review_base_for` | Return the error, as it does for a failed `merge-base` |

### Pattern 3: Extra keys beside `GateFile` (D-22)

`write_gate_file` serializes a private `WithQuestion` struct: the flattened `GateFile` plus optional keys. "A reader of
`GateFile` ignores the extra keys" `[VERIFIED: crates/devflow-core/src/gates.rs:1847-1884,2715-2730]`. Add one optional key
there, one additive public open function beside `open_registered` (693), and nothing to `GateFile`, `GateLabel` or `OpenGate`.
`open_question_registered_with` (803) is the model for adding a variant without changing the old signature.

The short form has to travel with the prompt. `open_and_await` in `pipeline_gate.rs` (about 1424-1470) loops and opens the
gate again after a refused answer, so put the text in `GatePrompt` (about 1158) and write it at every reopen.

### Pattern 4: One read gives the gate and its short form

`pending_gate_from_read` (`commands.rs` 3521-3541) reads the file once and calls `parse_gate_file(&text)`. Parse the extra key
from the same `text` and carry it in the crate-private `PendingGate::Read`. `question_options_clause(&text)` in `wait.rs`
does the same for questions. `PendingGate::Read` is built or matched at twelve places: `commands.rs` 3532, 3551, 4814, 4818,
4822, 10263, 10279, 27644 and `wait.rs` 768, 785, 1723, 3615 (some already use `..`).

`gate_answer_clause` (3545) feeds the `wait` line (`wait.rs` 807) and also `RunStatus::line_reviewing` (3694), which
`status` and the stop and start refusals print. D-22 asks for the short form on the `wait` line only, so add it in
`gate_outcome` (`wait.rs` 794) or behind a separate function. Do not change `gate_answer_clause`'s output.

### Anti-patterns to avoid

- **Qualifying inside `git_command`:** it cannot tell a branch from a revision, and `checkout refs/heads/x` detaches HEAD.
- **Using the fork commit for "is it merged":** D-13.5 rules it out, and the count could never reach zero.
- **Deriving expected gate wording from `step_phrase` in a test:** D-24 asks for wording written by hand.
- **A `StopKind` variant for `running` or `no_run`:** `ALL` is pinned at 13.

## Site list A: devflow-core, every git call that takes a base or phase branch as a revision

All read this session. "Full ref" means `refs/heads/<name>`. "Measure" means Pattern 2 (full ref, else fork commit).

| Site | Function (visibility) | Call | Sides | Needs | Callers |
|------|----------------------|------|-------|-------|---------|
| `git.rs:178-184` | `feature_start` (pub) | `checkout <develop>`, `checkout -b <branch>` | base | New additive method that runs `checkout -b <branch> <commit>` | `commands.rs` 1337; tests |
| `git.rs:187-193` | `feature_start_force` (pub) | same with `-B` | base | Full ref or same treatment | none found in production |
| `git.rs:199-205` | `merge_feature_into_develop` (pub) | `checkout <develop>` (a name, keep), `merge --no-ff <branch>` | phase | Full ref for the merge argument | tests only |
| `git.rs:211-222` | `is_merged_into_develop` (pub) | `merge-base --is-ancestor <branch> <develop>` | both | Full ref, never the fork commit | none found in production |
| `git.rs:232-240` | `commits_not_in_develop` (pub, takes a name) | `rev-list --count <develop>..<branch> --` | both | Full ref, never the fork commit | `run_ownership.rs` 149 and 408, `commands.rs` 2398, 2631, 3943 |
| `git.rs:336-341` | `cleanup_merged_to` (private) | `branch --merged <develop>` | base | Full ref (probed: accepted). Keep the plain-name comparison at 353 | behind pub `cleanup_merged*`; none found in production |
| `git.rs:424-455` | `list_feature_branches` (pub) | `branch --format=%(refname:short)`, two `rev-list` ranges (437, 440), `log -1 <name>` (443) | both | Full ref in all three, and `%(refname:lstrip=2)` for the listing (Pitfall 6) | `commands.rs` 8456 (`status`) |
| `agent_result.rs:2745-2792` | `phase_commit_count_in` (private) | `rev-parse --verify <branch>` (2758), `<develop>..<branch>` (2766) | both | Phase: full ref. Base: measure | behind pub `phase_commit_count`, `phase_source_commit_count` |
| `monitor.rs:2152-2216` | `enumerate_phase_commits` (private) | `log <develop>..<branch>` (2177) | both | Phase: full ref. Base: measure, degrade on error | 2005, 2113 |
| `plan_snapshot.rs:193-231` | `read_commit_refs` (pub, `base: &str`) | `<base>..HEAD` (203), `<base>..<full agent ref>` (214) | base | Caller passes a measured revision; the function itself can stay | `orphan_check.rs` 37 |
| `worktree.rs:59-79` | `add` (pub, `start_point: &str`) | `worktree add -b <branch> <path> <start_point>` | base | Caller passes the commit; no core change | `phase_worktree.rs` |

`phase_commit_count` and `phase_source_commit_count` take `(&Path, &GitFlowConfig, PhaseId)` and `evaluate_layer2` and
`evaluate_layer3` are public with the same config parameter. Changing any of these signatures breaks semver. Add new
functions that take the measured revision and let the old ones call them with the full ref. `evaluate_agent_result`
already receives `&State`, so it can read the fork commit without a signature change.

Checked and not base or phase sites: `origin_main_ancestor_status` (546), `ref_is_ancestor` (575), `push` (303), `branch_exists`
(276, already `refs/heads/`).

## Site list B: devflow-cli

| Site | Function | Call | Needs | Notes |
|------|----------|------|-------|-------|
| `commands.rs:78-100` | `phase_artifact_on_base` | `ls-tree -r --name-only <base>` | At start: commit C. From the runner (`preflight.rs` 793-800): full ref | Fails open |
| `commands.rs:1021-1080` | `require_reviews_file_on_base` | `ls-tree <base>` (1035) | Commit C | Fails closed |
| `phase_worktree.rs:23-54` | `ensure_phase_worktree` | `worktree::add(.., base, true)` (42) | Commit C as start point; keep `base` as the name in `leftover_refusal` | One more parameter |
| `commands.rs:1323-1340` | `start_reserved`, `--no-worktree` | `feature_start` | New method with commit C | |
| `preflight.rs:176-243` | `phase_reachability_on_base` | `rev-parse --verify` (182), `show <base>:.planning/ROADMAP.md` (195), `ls-tree` (221) | Commit C | Messages keep the name |
| `preflight.rs:427-430` | `fetch_within` | `fetch --quiet origin <base>` | `refs/heads/<base>` as the refspec | Pitfall 7 |
| `preflight.rs:460-519` | `base_ref_currency_within` | `origin/<base>` (478), two `merge-base` (493-494), range (502) | `refs/heads/` and `refs/remotes/origin/` | Messages keep `origin/<base>` |
| `review.rs:826-839` | `review_base_for` | `merge-base <branch> HEAD` | Measure | Returns `state.review_base` first when round 1 recorded it. Callers 866, 1247 |
| `orphan_check.rs:29-37` | `after_code_success` | base into `read_commit_refs` | Measure | |
| `pipeline_launch.rs:2333` | `hand_off_agent` | `phase_commit_count` | Measure | Event only |
| `pipeline_launch.rs:4258-4260` | after-agent evaluation | `evaluate_agent_result` | Measure, inside core | |
| `pipeline_outcomes.rs:3538` | `record_validate_failure` | `phase_source_commit_count` | Measure | |
| `run_ownership.rs:149` | `sweep_recorded_merged_branches` | `commits_not_in_develop` | Full ref through core | Project base |
| `run_ownership.rs:408` | `no_commits_beyond_base` | `commits_not_in_develop` | Full ref through core | Guards the deletion of a branch the refused start itself made |
| `run_ownership.rs:310-319` | `current_checkout` | `symbolic-ref --quiet --short HEAD` | `symbolic-ref --quiet HEAD`, then strip `refs/heads/` | Pitfall 6. Its value goes to `git checkout` |
| `commands.rs:2398, 2631, 3943` | `cleanup_worktree_holds`, `cleanup_finished_state`, `discard_items` | `commits_not_in_develop` | Full ref through core, plus D-13.5's "cannot be checked" text | Never the fork commit |
| `commands.rs:9710-9720` | `tag_exists_and_reachable` | `merge-base --is-ancestor <tag> <main>` | Outside D-14 (release tag against `main`) | The scan needs an allowlist entry or `refs/heads/main` |

Already qualified: `ensure_base_is_a_local_branch` (155-176), `local_branch_exists` (2723), `local_branch_resolves` (8528),
`build_phase_facts` (9266-9268), `base_is_checked_out_anywhere` (`preflight.rs` 554), `fast_forward_base_ref` (579) and the
fast-forward's own resolves (721-739).

Keep the plain name in: `GitFlow::checkout`, `delete_branch`, `branch_exists`' argument, every message, and every comparison
with `GitFlowConfig.develop`.

`plan_snapshot.rs:201` reads `rev-parse --abbrev-ref HEAD` for a display label. With a same-named tag it prints `heads/<name>`.
Cosmetic; fix it only if the file is open anyway.

### The source scan (D-14's last sentence)

A scan for "bare base" cannot be done on variable names alone. Combine three things:

1. The `Revision` type covers every function that takes a base as a parameter.
2. A scan of production code (cut at the test module, comments dropped) pins the set of functions that read `.develop`,
   `base_branch` or `feature_prefix`. Today that is 62 lines in 12 files (`src/test_support.rs` included). A new reader fails until it is classified as
   "name" or "through the helper".
3. A negative control: a planted `format!("{}..{branch}", git_flow.develop)` is reported, and the same line through the
   helper is not.

Models in the tree: `start_writes_no_stdout_line_before_its_follow` with its helpers `strip_line_comments` and
`function_body` (`commands.rs` about 22380-22500), `tests/removed_surface_scan.rs` (188 lines, whole file walk with a cut at
`mod tests {`), and `doc_check.rs`, which has a comment-aware and literal-aware lexer (`code_and_mask`, 1544).

## Git behaviour probed (git 2.56.1, throwaway repositories, 2026-12-28)

| Question | Result |
|----------|--------|
| `for-each-ref --format=%(refname:short)` for a branch with a same-named tag | prints `heads/feature/phase-07`; `%(refname:lstrip=2)` prints `feature/phase-07` |
| `symbolic-ref --quiet --short HEAD` on such a branch | prints `heads/topic` |
| `git checkout heads/topic` | detaches HEAD |
| `git checkout topic` with a same-named tag | switches to the branch, with a warning |
| `merge-base feature/phase-07 HEAD` with a same-named tag | uses the tag (exit 0, a warning on stderr) |
| `merge-base --is-ancestor <bare> A` against the full ref, tag on A | bare exits 0, full ref exits 1: a wrong "merged" |
| `branch --merged refs/heads/develop`, `show refs/heads/develop:f`, `ls-tree refs/heads/develop` | all accepted |
| `worktree add -b X <path> <sha>` and `<path> refs/heads/<b>` | fork at the right commit, no upstream config written |
| `git checkout <base>` while another worktree holds it | fatal: already used by worktree |
| `git checkout -b X <sha>` in the same situation | works |
| `git checkout -b X <sha>` with a conflicting local edit | aborts, tree and HEAD unchanged |
| Branch named `@`: `git checkout @` | stays on the current branch, so today's `feature_start` would fork from HEAD |
| `worktree add -b X <path> refs/heads/@` | forks at the branch's commit |
| A ref directly under `refs/` with the branch's name | `rev-parse <name>` returns that ref, not the branch |
| `git fetch origin develop` when the remote also has a tag `develop` | fetches the tag; `refs/remotes/origin/develop` does not move |
| `git fetch --quiet origin refs/heads/develop` in the same case | updates `refs/remotes/origin/develop` |
| `git fetch origin refs/heads/<missing>` and `git fetch origin <missing>` | both exit 128 |
| `git cat-file -e <full ref>:.planning/config.json` | exits 0 only for branches that track it |
| A worktree under `.worktrees/` with no ignore rule | shows as `?? .worktrees/ph/` |

## Start flow, in order

| Step | Where | This phase |
|------|-------|-----------|
| 1. Parse, `project_root()` | `main.rs` 782-814 | Add `base` to `Start` and to `start_with_review` |
| 2. Config refusals (`fallback_agents`, `rotate_at_utilization`, `[review]`) | `commands.rs` 459-575 | None. A `devflow.toml` that does not parse is refused here even with `--base`; D-12 covers only a bad *value* |
| 3. Dry-run branch | `commands.rs` about 577 into `start_dry_run` (933-963) | D-11 and D-10 after `resolve_start_base` (951); new "not checked" line |
| 4. `refuse_without_a_user_manager`, `claim_foreground_holder` | about 586-592 | none |
| 5. `gather_guard_facts` | 1628-1655 | D-12: `GitFlow::for_project` (1638) becomes `GitFlow::new`, since `branch_exists` never reads the trunk; line 1642 takes the flag's value. `resume` also calls this function |
| 6. `reserve_launch` (writes the reservation state) | 1779 | none |
| 7. `start_reserved`: leftover gates, agent binary, ask registration | 1185-1199 | none |
| 8. `resolve_start_base` | 1206 | D-12 flag; D-11 "not a work tree", then "no local `develop`" |
| 9. `fork.base`, `state.base_branch`, base note | 1208-1228 | Drop "phase work merges back into it"; name `--base` as the source |
| 10. `ensure_base_ref_current` | 1244 | Qualified refs; D-13.3 messages |
| 11. **New: resolve commit C** | after 1244 | `rev-parse --verify --quiet refs/heads/<base>^{commit}`; record on `State` |
| 12. `ensure_phase_reachable_on_base` | 1257 | Reads C; D-28 |
| 13. **New: D-10 check** | after 1257 | Reads C. See the note on order |
| 14. CONTEXT.md, REVIEWS.md and PLAN.md checks | 1268-1290 | Read C |
| 15. Fork: `ensure_phase_worktree` (1310) or `feature_start` (1337) | | Both at C |
| 16. Staleness gate, ignore warning (1393), chain-flag repair, `create_run_state` | | D-27 text |

**Order of steps 12 and 13.** D-10 asks for "after the remote currency step and before any worktree or branch is created".
Put it after reachability. `tests/start_reachability_e2e.rs` starts in auto mode with no `.planning/config.json` on the base
and expects the reachability message (line 121; the file never names the config). A base without any `.planning/` still
reaches the D-10 message, because reachability is skipped when the base has no ROADMAP.md (OPERATIONS.md 593-603).

**"Before any run state" (D-11).** The reservation of step 6 is written before step 8 and removed by `abandon_reservation` on
an error. The test must assert that no state remains after the refusal, not that none was ever written.

**Notes on a real start** go to stderr. `start_writes_no_stdout_line_before_its_follow` fails on `println!(` or `stdout()` inside
`start_reserved`, `start_with_review` and `ensure_base_ref_current`.

**Comments to correct (D-11, D-14):** `commands.rs` 118-124 and 141-147 (R-01), `preflight.rs` 105-110, `config.rs` 111-115,
and `state.rs` 238-247 and `phase_worktree.rs` 15-22 where they speak of merging back.

**Messages of `ensure_base_is_a_local_branch`** say "configured base branch" and "merges phase work back into it"
(`commands.rs` 182-196). Both are wrong for `--base`, and D-11 bars the second phrase from the new message. The test
`ensure_base_is_a_local_branch_rejects_commit_ish_that_is_not_a_local_branch` (about 17820) pins the advice
`git branch {base} origin/{base}` for a well-formed name and its absence for a malformed one.

## Semver-bound items

`State` is `#[non_exhaustive]` (`state.rs` 34), so a field is additive. Pattern: `#[serde(default, skip_serializing_if =
"Option::is_none")] pub <name>: Option<String>`, plus the entry in `State::new` (685 on). `review_base` (552) is the closest
model.

Public and exhaustive, so no new field or variant: `GitFlowConfig`, `DevflowConfig`, `BaseBranchSource`, `ResolvedBaseBranch`,
`GateFile`, `GateLabel`, `OpenGate`, `GateKind`, `BranchInfo`, `GitError`, `ResultError`, `GsdConfigError`. The doc comment on
`GateKind` says its exhaustiveness is deliberate.

Check, for each plan that touches a `pub` item:
`cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor`, and read a non-zero
`Checked N checks`. Not run in this research.

`--base` in the CLI: `ResolvedBaseBranch` has no slot for a flag source. Use a CLI type that wraps a value and a source
label (`--base`, `DEVFLOW_BASE_BRANCH`, `devflow.toml (base_branch)`, `built-in default`).

## Setup checks and init

### `init` cannot use `project_root()`

`project_root()` (`main.rs` 1043-1077) walks up to the first `.devflow` or `.git`, and maps a linked worktree to its
main root when that root has a `.devflow`. D-07 requires refusing exactly those cases. Canonicalize the given path and compare with git's own answers:

| D-07 case | Test |
|-----------|------|
| Not a work tree, or bare | `rev-parse --is-inside-work-tree` is not `true` |
| Subdirectory | `rev-parse --show-toplevel` differs from the canonical path |
| Linked worktree | `rev-parse --git-dir` and `--git-common-dir` differ once made absolute |
| Detached HEAD | `symbolic-ref --quiet HEAD` fails |
| No commit yet | `rev-parse --verify --quiet HEAD^{commit}` fails |

The same `project_root()` behaviour is why `start --dry-run` on a directory without git exits 0 today (probed with 4.0.0-alpha.4).

### Other `init` facts

- **Live run:** enumerate phases with `status_phases` (`commands.rs`, private) and ask `runner_liveness` for each. Treat an
  unreadable liveness as a refusal, not as "not live".
- **Clean tree:** `uncommitted_changes` (4202) returns only a count. `init` has to name files, so it needs the lines of
  `status --porcelain -z --untracked-files=all`.
- **Commit:** `GitFlow::commit_path` (`git.rs` 401) adds one path and commits only it. After a rejecting hook the file stays
  staged, so D-07's "retry" exception must accept a staged `.gitignore` as well as an unstaged one.
- **Candidate branches (D-02):** list with `for-each-ref --format=%(refname) refs/heads` and test each with
  `cat-file -e <ref>:.planning/config.json` (probed).
- **`DEVFLOW_BASE_BRANCH`:** the variable is already read in `config.rs` through `env_value("DEVFLOW_BASE_BRANCH")` and documented. If `init` needs
  the raw value, spell the literal so `doc_check` sees it.

### `devflow.toml` edit

Probed with `toml` 1.1.2 on seven documents (plain key, table first, BOM, CRLF, empty, comment only, BOM only). Prepending
`base_branch = <value>` after an optional BOM parsed every time and returned the exact name. Two details:

- `toml::Value::String` renders some names as `'''…'''`. That is valid, and D-25 checks the read-back, not the spelling.
- "Has the key" must be read from the parsed top-level table. `[base_branch]` as a table also counts as present (refuse).
  A `base_branch` inside another table does not.

Write the file with a temp file and rename, so a crash leaves the old bytes.

### Checking ignore rules on the base's committed tree

Rules in the working tree, `.git/info/exclude` and global files must not count, so `git check-ignore` in the project gives
the wrong answer. Recommended: make a scratch directory, `git init -q --template= <dir>`, write the base's committed
`.gitignore` (from `git show <commit>:.gitignore`) into it, and run
`git -c core.excludesFile=/dev/null check-ignore -q --no-index -- <probe path>` there. Probed: it matches `.worktrees/x` under
`.worktrees/`, honours a later `!` rule, and two checks took 20 ms together.

The simpler alternative, looking for the exact line, reports a project with `/.worktrees/` or `.planning/*.json` as not set
up, which conflicts with D-09 ("checks effects"). `tempfile` is a dev-dependency only, so production code has to
create and remove the directory itself. A nested `.planning/.gitignore` in the base also counts for git; copy every tracked
`.gitignore` if that case should pass.

Tracked files come from `git ls-tree -r --name-only <commit> -- <paths>`.

Probe paths: use `.planning/state.json`, `.planning/milestone.lock`, `.worktrees/x`, `.devflow/x` and `devflow.toml`.

## Doctor

- `doctor` (`commands.rs` 8809-8851) gathers, then calls `doctor_json_body` (9586-9600) or `doctor_text` (8858-8878). Add one finding
  list to both.
- `--json` has five top-level keys today: `environment`, `reconciliation`, `planning_doc_staleness`, `stray_processes`,
  `set_aside_gate_answers` `[VERIFIED: crates/devflow-cli/src/commands.rs:9586-9600]`.
- Tests that change on purpose: `doctor_json_is_unchanged` (20081, whole document), `doctor_json_is_a_single_object_with_environment_and_reconciliation`
  (18923, `len() == 5`), `doctor_json_body_carries_stray_processes_as_a_fourth_key` (19137, `len() == 5`). Also every other caller
  of `doctor_json_body` and `doctor_text`, and the key list in OPERATIONS.md line 60.
- `Severity` has `Ok`, `Info`, `Warn`, `Problem`; `severity_mark` turns it into the printed mark. A failed check is `Problem`, D-09's
  items 4 and 5 are `Warn`.
- `doctor` reads the base through `config::base_branch`, which returns an `Err` for `main` or a bad file. Show that as a failed
  check. Do not call `git_flow_for_project` for it: it prints a warning.
- "Outside a git project the section is skipped": give the key an empty array, or `null`, and pin which.
- The `D-09` ahead check must not fetch. Compare with the local `refs/remotes/origin/<base>` and say so in the line.

## wait outcomes and their kinds

`WaitOutcome { code, line }` (`wait.rs` 181-186) is built in **six** places, one more than CONTEXT counts:

| Line | Built by | Kind | Exit | Stage and gate |
|------|----------|------|------|----------------|
| 172 | `StopKind::outcome` | that stop's `name()` | its `exit_code()` | see below |
| 328 | `Carried::at_deadline`, a held stop plus `STILL_EXITING` | the held stop's kind, `runner_exiting: true` | the held code | copied |
| 411 | `unloadable` | `state_unreadable` | 1 | null |
| 586 | no run and no debris | `no_run` | 1 | null |
| 736 | `liveness_error` | `liveness_unreadable` | 1 | null, or the state's stage when it was loaded |
| 1254 | `still_running` | `running` | 75 | `Option<Stage>` it already takes |

`StopKind::outcome` callers: 630 `superseded` and 651 `launch_record_outcome` (follow only), 662 `finished`, 680 `failed`,
688 `until_cap`, 695 `paused`, 705 `stopped`, 710 `failed`, 721 `runner_dead`, 805 `gate_outcome` (`gate_open`,
`stage_failure_gate`, `rate_limit_gate`, `unknown_gate`), 826 `question_open`, 906-924 `recorded_outcome` from the event log
when the state file is gone (`aborted`, `until_cap`, `paused`, `finished`, `failed`, `stopped`).

Names, verbatim from `name()`: `"gate_open"`, `"question_open"`, `"stage_failure_gate"`, `"rate_limit_gate"`, `"unknown_gate"`,
`"finished"`, `"until_cap"`, `"paused"`, `"stopped"`, `"failed"`, `"aborted"`, `"runner_dead"`, `"superseded"`
`[VERIFIED: crates/devflow-cli/src/wait.rs:132-148]`.

Build it so every outcome carries a kind: put `kind`, `stage`, `gate_id`, `gate_kind` and `runner_exiting` in `WaitOutcome`, and give
`StopKind::outcome` and the four non-stop builders their own constructors. Then a missing kind does not compile.

- `gate_kind` can be recovered from the event log for a gate file without one (`fired_kind`, in `live_stop` 744-791). Use the
  recovered kind. An unreadable gate file gives `null` for both gate keys.
- `gate_kind`'s string is `GateKind`'s serde form (`rename_all = "snake_case"`).
- `phase` is `PhaseId`'s `Display`, always a string (`"7"`, `"7.1"`).
- The manager's note goes to stderr already, so `--json` keeps stdout to one object.
- `follow_and_exit` (`main.rs` 747-767) is shared by `start`, `resume` and the gate verbs. Only the `Wait` arm (974-984) gets the
  flag. The process exits with the code after printing, in both forms.
- `superseded` cannot be reached by a standalone `wait` (`WaitFrom::Now`), as D-16 says. The JSON code still needs an answer for
  it, since the type allows it. Print its `name()`; do not panic.

Existing tests to keep green: `stop_kind_exit_codes_follow_the_operators_map` (2244),
`runner_exit_code_and_wait_agree_except_on_an_operator_stop` (2274), `every_notifiable_stop_kind_names_its_proof_test` (3536).
Helpers there: `save_run`, `live_run`, `wait_short`, `gate_of`, `kindless_gate`, `exiting_stop`.

## Gate text

### Every site that opens a verification gate

All go through `open_verification_gate` (`pipeline_outcomes.rs` 2787):

| Call | Function | Context built by | Evidence at hand |
|------|----------|------------------|------------------|
| 2757 | `handle_validate_outcome` | `validate_gate_opening` (2467) | `Evidence` |
| 3117 | `run_review_step` | `validate_gate_opening` | `Evidence` |
| 3154 | `reopen_verification_gate`, reviewer change | `review_gate_context` | Keep byte for byte |
| 3202 | `reopen_verification_gate`, `human_needed` or reader failure | `lead_with_way_on` (3194) | `Evidence` |
| 3445 | `handle_gaps_plan_outcome`, `NoGapClosurePlan` at Plan | `lead_with_way_on` (3439) | none needed: general rule, reworded |
| 3484 | same, `ReaderFailure` at Plan | `lead_with_way_on` (3473) | none needed: general rule, reworded |
| `code_gaps.rs` 50 | `after_code_failure`, `GapsFound` at Code | `lead_with_way_on` (39) | Only a status read. `next_step` for `gaps_found` ignores the other fields, so an `Evidence` with `agent_pass_on_head: false` and `ReviewFact::NotConfigured` is enough |

The remaining `lead_with_way_on*` callers (343, 3742, `preflight.rs` 1426) are not verification gates and do not change.

`validate_gate_opening` skips the review context when the kind is `FailureCap`. A `failure_cap` gate can therefore open over
`passed` with a capped, failed or reviewer-changed review and takes the general text. It needs D-20's clause.

### What approve does, for hand-written expectations

Read from `next_step` (965-1007) and `review_row` (1029-1072):

| Opening evidence | Approve |
|------------------|---------|
| `passed`, pass on HEAD, review not configured or clean | finishes the run |
| `passed`, pass on HEAD, review due | runs a review round |
| `passed`, pass on HEAD, blocking under the cap | `/gsd-quick` with the findings, then Validate |
| `passed`, pass on HEAD, blocking at the cap | finishes the run, overriding the findings |
| `passed`, pass on HEAD, review failed | reruns the round |
| `passed`, pass on HEAD, reviewer changed | runs a round with the changed files acknowledged |
| `passed`, no pass on HEAD | runs Validate again |
| `gaps_found` | gap-closure pass |
| `stale`, `missing` | re-verify pass |
| `human_needed`, or no status read | opens a new gate with the fresh evidence |

Statuses: `Passed`, `GapsFound`, `Stale`, `Missing`, `HumanNeeded`. Verification kinds: `CleanPass`, `GapsFound`, `ReverifyNeeded`,
`HumanNeeded`, `DisagreementOverPassed`, `DisagreementOverHumanNeeded`, `ReaderFailure`, `AmbiguousVerdict`, `FailureCap`,
`NoGapClosurePlan` `[VERIFIED: crates/devflow-core/src/gates.rs:122-175]`.

### Text that exists and where it is pinned

The general rule, verbatim: "reads GSD's verification status again and finishes the run only on `passed` with a Validate
pass on this commit over a clean tree, otherwise taking the route the fresh read names"
`[VERIFIED: crates/devflow-cli/src/pipeline_outcomes.rs:1433-1439]`.

| Pinned by | What it asserts |
|-----------|-----------------|
| `pipeline_outcomes.rs` about 13748-14020, `every_gate_names_only_the_routes_its_answers_run` | One approve clause for every verification gate, compared with `way_on_sentence`. Rewrite this part |
| `pipeline_outcomes.rs` 14012 | The control that replaces `VERIFICATION_APPROVE_RULE` |
| `pipeline_outcomes.rs` about 11928-11937 | At `gaps_found` the text after the sentence contains `gaps_found` and not `passed` |
| `pipeline_outcomes.rs` 10862-10865 | `way_on_sentence` per kind |
| `tests/supervisor_e2e.rs` 2222-2225, used at 1567, 1666, 2273 | `VERIFICATION_WAY_ON`, a copy of the whole sentence |
| `commands.rs` 14671, 27295 | `way_on_sentence` in display tests |
| `commands.rs` about 16961-17080 | The `route:` lines of `gate approve`, which use `step_phrase` |

`way_on_sentence` (1455) is test-only and takes a kind, a phase, a stage and a canary. It has 15 calls in `pipeline_outcomes.rs`
and 2 in `commands.rs`. The verification rows need an evidence argument, or a second helper.

`step_phrase` is also what `gate approve` prints. Leave its words alone and add "and does not finish the run" in the
new clause, or change it and update the `route:` tests in the same commit.

### Status words (#459)

`pending_gate_word` (`commands.rs` 4812-4831) returns `"usage limit"`, `"stage failed"`, `"question"`, `"gate"`, `"unreadable gate"` or
`"gate opening"`, as `&'static str`. The verbose line must keep `gate: pending` (`status_reports_an_open_question_gate`, 14441)
and add the kind after it. OPERATIONS.md 605-608 quotes `gate: pending`.

## Small fixes

**D-27.** The list, verbatim `[VERIFIED: crates/devflow-cli/src/commands.rs:681-685]`:

```rust
const GSD_DERIVED_PATHS: &[(&str, &str)] = &[
    (".planning/state.json", ".planning/state.json"),
    (".planning/milestone.lock", ".planning/milestone.lock"),
    (".gsd/dispatch-isolation-sentinel.json", ".gsd/"),
];
```

Split it into the lines to ignore (the two `.planning/` ones, reused by `init`) and the paths to look for in the index
(those two plus `.gsd/`). Tests that name `.gsd/` and change: `tests/phase7_cli.rs` 1301 (`GSD_IGNORE_LINES`),
`tests/start_refusals_e2e.rs` 1151 and 1171, `commands.rs` 25391-25404. `tests/phase7_cli.rs` 1407 (a tracked file under `.gsd/`)
stays and is D-27's second proof. `devflow-core/src/gsd_runtime_files.rs` 21 refers to `GSD_DERIVED_PATHS` in a comment: update
it, and leave its own path list alone.

**D-28.** `preflight.rs` 203-209 builds `### Phase {phase}:` and matches with `starts_with` on the trimmed line. Match either
`{phase}` or `{phase.padded()}`. The colon keeps 7 from matching `07.1` or `70`. `unreachable_message` (254-280) names both forms;
its tests are at 2479 and 2502.

**Status-quo control for D-28:** a roadmap with `### Phase 07:` and the phase directory committed is refused by the installed
binary only on a real start, since the dry run does not read the roadmap.

## Don't Hand-Roll

| Problem | Don't build | Use instead | Why |
|---------|-------------|-------------|-----|
| Is this a legal branch name | A character denylist | `show-ref --verify` for existence, `check-ref-format` to label | `ensure_base_is_a_local_branch` records why: `rev-parse --verify` accepts `x~1` |
| Quoting a TOML string | `format!("\"{name}\"")` | `toml::Value::String(name).to_string()` | Quotes, backslashes |
| Ignore matching | A pattern matcher | `git check-ignore` in a scratch repository | Negation, anchors, order |
| Committing one file | `git add` plus `git commit` | `GitFlow::commit_path` | It does not sweep in other staged files |
| Finding who holds a branch | Parsing `git worktree list` again | `worktree::list` (`worktree.rs` 96) | Parser with tests |
| Running git | `Command::new("git")` | `git_command(root)` | Clears inherited `GIT_*`; `git_env_hermeticity.rs` and `hermetic_spawn_sites.rs` guard it |

**Key insight:** the bugs here come from treating a branch name as a revision. Fix the type, not each call.

## Common Pitfalls

### Pitfall 1: `init` run from the wrong place
**What goes wrong:** `project_root()` moves a subdirectory up to the checkout's root, and a linked worktree to the main checkout once `.devflow` exists there; `init` commits there.
**How to avoid:** the table under "Setup checks and init".
**Warning sign:** a test for the subdirectory refusal passes only because the parent refuses for another reason. Assert the message.

### Pitfall 2: The object check reuses the runner's
**What goes wrong:** `[]` passes. **How to avoid:** parse to `Value` and require `is_object()`. D-24 already asks for this case.

### Pitfall 3: A topic checkout looks set up
**What goes wrong:** checks read the working tree. **How to avoid:** every setup check except "tree is clean" takes a commit, not a path.

### Pitfall 4: A second read of the base
**What goes wrong:** a step after the currency check resolves `refs/heads/<base>` again and sees a newer commit.
**How to avoid:** after step 11 nothing in `start_reserved` takes the base name except messages, `State::base_branch` and `leftover_refusal`.

### Pitfall 5: Stopping too early on a deleted base
**What goes wrong:** exit codes 137 and 127, a non-zero exit, and Layer 0 and 1 verdicts never read the count. A stop placed before
`evaluate_agent_result` discards them. The code carries a long comment on the same mistake made once before
(`agent_result.rs` 2842-2857). **How to avoid:** resolve inside the count.

### Pitfall 6: `:short` and `--short` add `heads/`
**What goes wrong:** with a same-named tag, `list_feature_branches` drops the branch from `status`, because `heads/feature/…` fails its prefix
test. A refused `--no-worktree` start restores the checkout with `git checkout heads/<name>`, which detaches HEAD.
**How to avoid:** `%(refname:lstrip=2)`, and `symbolic-ref HEAD` with the prefix stripped.

### Pitfall 7: The fetch can bring a tag
**What goes wrong:** the remote-tracking ref does not move, the fetch reports success, and a stale base reads as current.
**How to avoid:** fetch `refs/heads/<base>`. This works in a clone with the default refspec, which is what was probed.

### Pitfall 8: The clause pushes the cause off the display
**What goes wrong:** `status`, `gate list` and the notify hook show 450 characters (`GATE_CONTEXT_DISPLAY_CHARS`, `gates.rs` 2142). The old
approve rule is 178 characters. **How to avoid:** keep the new clause and D-21's note together at or under about that length for the
longest row, and add a test that the GSD status cause starts inside the bound.

### Pitfall 9: An absolute path in a refusal
**What goes wrong:** D-13.3's fix wants to name the worktree that holds the base. `currency_message_contains_no_absolute_path`
(`preflight.rs` 3360) and the doc comment of `stale_base_message` forbid absolute paths. **How to avoid:** a path relative to the project root when
it is under it, otherwise "the worktree that has `<base>` checked out", with `git merge --ff-only`, which needs no checkout.

### Pitfall 10: `init` cannot be run by its own tests in this repository
**What goes wrong:** a test that calls `init` with the wrong directory commits to the real checkout. **How to avoid:** always pass the temp
directory, as the e2e helpers do. Set `commit.gpgsign=false`, an identity and `core.hooksPath` in fixtures.

### Pitfall 11: Fixtures without a config on the base
**What goes wrong:** tests that start in auto mode with no `.planning/config.json` on the base begin to fail with D-10's message, and supervise
ones gain a stderr note. Fixtures without a local `develop` begin to fail with D-11's. `init_start_repo` (`commands.rs` 20322)
commits ROADMAP and CONTEXT only. **How to avoid:** put the config in the shared fixtures in the same plan, and run
the whole CLI suite in that plan, not only its named tests.

## Code Examples

### One commit for check, fork and record

```rust
// Sketch. After ensure_base_ref_current in start_reserved.
let fork_commit = git.resolve_local_branch(base)?;      // refs/heads/<base>^{commit}
state.base_fork_commit = Some(fork_commit.clone());     // new additive field, name open
ensure_phase_reachable_on_base(project_root, phase, base, &Revision::commit(&fork_commit))?;
```

### Property test inside the CLI crate

Existing conventions: `pipeline_outcomes.rs` about 15500-15960 (a strategy function, a `TestRunner` with explicit config and a negative control
that must be caught) and `tests/recalibration_properties.rs` (the `proptest!` macro). Both set `failure_persistence: None`, so
no regression file is written.

```rust
proptest! {
    #![proptest_config(ProptestConfig { cases: 32, failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn a_colliding_name_always_means_the_branch(name in legal_branch_name()) { /* one shared repository */ }
}
```

`legal_branch_name()` should generate and then filter through `git check-ref-format`, and exclude `main` and names starting with
`-`, which `validate_base_branch` refuses.

### A named gate

```bash
cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=setup::tests::a_non_object_config_is_refused)'
```

## State of the Art

| Old approach | Approach in this phase | Impact |
|--------------|------------------------|--------|
| `checkout <base>`, then `checkout -b` | `checkout -b <branch> <commit>` | Works while a worktree holds the base |
| Base validated by spelling, consumed raw (R-01) | One revision type from validation to use | Closes #207 |
| One approve sentence for every verification gate (U10) | A clause from the opening evidence, plus a note that a fresh read decides | #541 |

**Deprecated here:** the "falls open on a missing local `develop`" behaviour and the comments that defend it.

## Plan order and file conflicts

`use_worktrees` is false in `.planning/config.json`, so plans that share a file must not share a wave.

| File (lines) | Touched by |
|--------------|-----------|
| `commands.rs` (27,651) | start, guard facts, D-27, doctor, cleanup and discard, status words, `PendingGate` |
| `preflight.rs` (4,238) | base resolution, currency, reachability, D-10, D-28 |
| `pipeline_outcomes.rs` (17,063) | gate text, `record_validate_failure` |
| `main.rs` (1,782) | `Init`, `--base`, `--json` |
| `wait.rs` (3,634) | kinds, short form |
| `agent_result.rs` (11,515), `monitor.rs` (7,872), `git.rs` (1,811), `state.rs` (1,934) | revision helper, fork commit |
| `gates.rs` (7,583), `pipeline_gate.rs` (6,472) | D-22 storage |
| `review.rs` (3,032), `run_ownership.rs` (564), `phase_worktree.rs` (130), `code_gaps.rs` (80), `orphan_check.rs` (74) | one part each |
| `OPERATIONS.md` (1,476), `README.md` (228), `docs/guides/*` | all parts |

Suggested waves:

1. In parallel: (a) core revision type, fork-commit field and core consumers; (b) `wait` kinds and `--json` (`wait.rs`, the `Wait` arm);
   (c) D-27 and D-28 (`commands.rs`, `preflight.rs` and their tests); (d) gate text and the gate-file key (`gates.rs`, `pipeline_gate.rs`,
   `pipeline_outcomes.rs`, `code_gaps.rs`, `supervisor_e2e.rs`).
2. `start --base`, commit C, both forks, currency messages, and the CLI measuring sites.
3. Shared setup checks with D-10 and D-11 in `start` and the dry run, and the fixtures.
4. `doctor` setup section; then the short form on the `wait` line and the status words (both touch `commands.rs`, so one after the other).
5. `init` with its property test. `cleanup` and `discard` for a deleted base.
6. Source scan, collision property test, cross-process gate test, docs.

Plan 1(b) and the `main.rs` edits of later waves meet only in `main.rs`, in different waves.

**Docs.** A new `Command` variant must be named in a scoped doc in the same change
(`source_devflow_env_vars_and_subcommands_are_documented`, `doc_check.rs` 431), and the reverse also holds: writing "devflow init" before the
variant exists fails `doc_referenced_identifiers_exist_in_source` (376). So the README or OPERATIONS row for `init` goes into the `init` plan. New flags
do not have to be documented to pass the check, but `--base` and `--json` belong in the command tables.
`tests/help_snapshot.rs` compares only the top-level `--help` with `tests/snapshots/devflow-help.txt`, so `Init` changes it and a flag does not.

Docs that state what changes: OPERATIONS.md 40, 44, 60 (command table), 593-603 (preflight table), 605-660 (gate sentence and answers),
1408 (`DEVFLOW_BASE_BRANCH`, "merges back into"); README.md 125, 130, 141; `docs/guides/unattended-mode.md` 133-165 ("It is the whole trunk");
`docs/guides/configuration.md` 229-243; `docs/guides/quickstart.md` 14 and 62.

## Assumptions Log

| # | Claim | Section | Risk if wrong |
|---|-------|---------|---------------|
| A1 | No test pins the full set of keys a fresh `State` serializes in a way that a skipped `None` field would break | Semver-bound items | A state test needs one more edit |
| A2 | A scratch `git init` is acceptable inside the read-only `doctor` (it writes only to the system temp directory) | Checking ignore rules | Fall back to an exact-line check, with false failures |
| A3 | The new clause can be kept near 178 characters for every row | Pitfall 8 | The display bound cuts the cause |
| A4 | The auto-mode fixtures that will meet D-10 are limited to those found by the text `"--mode", "auto"` (`stop_notify_e2e`, `start_reachability_e2e`, `phase7_cli`) and `Mode::Auto` unit fixtures | Pitfall 11 | More fixtures to change |
| A5 | `git fetch origin refs/heads/<base>` updates the tracking ref only where the clone's refspec covers it; single-branch clones were not probed | Pitfall 7 | The currency check reports "undeterminable" there, as it may today |
| A6 | The wave split above fits the plans' real sizes | Plan order | The planner re-cuts |

## Open Questions (RESOLVED)

1. **How does an operator discard a run whose recorded base was deleted?**
   - Known: today the refusal comes before `--delete-unmerged-branch` is considered, so there is no way through. D-13.5 says to keep today's safeguards.
     The operator's standing preference (2026-12-24) is that `discard` removes with a warning rather than blocks.
   - Unclear: whether naming `--delete-unmerged-branch <branch>` should be enough when the merge cannot be checked.
   - Recommendation: yes. Without the flag, keep the branch and say why. With it, delete. This removes no safeguard, since the operator names the branch.
     It changes what a destructive verb does, so the operator should confirm it.
   - **RESOLVED:** D-13.5 governs: discard refuses while the base is gone, with the flag or without it, and the way on is to recreate the base (56-10 Task 2).
     Jev's auto-answer (`18f4564fbe71fbf7`: the flag proceeds with a warning) contradicted D-13.5 and was dropped in the replan (`56-REVIEWS.md` R1).
2. **Does the runner's own config check also start to require an object?**
   - Known: D-10 describes it as the same test, and it is not.
   - Recommendation: leave the runner's check as it is, and only add the base name and `devflow init` to its message, as D-10 allows. A non-object file cannot
     reach it through a `start` in auto mode any more.
   - **RESOLVED:** [auto] as recommended (56-11).
3. **What does `init` do when `devflow.toml` is untracked and not ignored, and the base is checked out?**
   - Known: D-07 exempts untracked files that the new ignore lines cover, and D-05 adds `devflow.toml` to those lines. So it is allowed.
   - Recommendation: add this as an explicit test case, since it is the common "user made the file by hand" path.
   - **RESOLVED:** [auto] as recommended (56-15).

## Environment Availability

| Dependency | Required by | Available | Version | Fallback |
|------------|------------|-----------|---------|----------|
| cargo | build, tests | yes | 1.97.1 | none |
| cargo-nextest | gates | yes | 0.9.154 | none |
| cargo-semver-checks | `pub` changes | yes | 0.52.0 | none |
| git | everything | yes | 2.56.1 | none |
| systemd user manager | live run tests | yes | 262 | fake manager in `tests/common` |
| podman, docker | container parity | yes | 6.2.1, 29.10.2 | none |
| `devflow` (installed) | dogfood run | yes | 4.0.0-alpha.4 (766562f) | none |

**Missing dependencies:** none.

## Validation Architecture

### Test Framework

| Property | Value |
|----------|-------|
| Framework | Rust built-in tests run by cargo-nextest 0.9.154; proptest 1.12.0; insta |
| Config file | `.config/nextest.toml` (300 s limit per test, leaked output pipe fails the test) |
| Quick run command | `cargo nextest run -p devflow --bin devflow --no-tests=fail -E 'test(=<module::path::name>)'` |
| Full suite command | `scripts/check.sh all` |

### Phase Requirements to Test Map

Test names are proposals. "New" means the file or test does not exist yet.

| Req | Behavior | Type | Where | Exists? |
|-----|----------|------|-------|---------|
| #261 D-01..D-04 | base choice, key insertion, refusals leave HEAD, index, tree and `devflow.toml` unchanged | e2e and unit | `tests/init_e2e.rs`, `init::tests` | New |
| #261 D-05..D-08 | commit of `.gitignore` only; hook rejection then retry; second run says set up | e2e | `tests/init_e2e.rs` | New |
| #261 D-09 | setup section: each failed check and its fix; none failed after `init`; topic checkout not reported as set up | unit and e2e | `setup::tests`, `tests/doctor_json_e2e.rs` | Extend |
| #261 D-10, D-11 | missing, unparsable and non-object config; no `develop`; not a work tree; nothing left behind | e2e | `tests/start_refusals_e2e.rs` | Extend |
| #261 D-25 | any accepted `devflow.toml` and any legal name round-trips; bytes come back | property | `init::tests` | New |
| #186 D-12 | flag order; no warning about a value it outranks; `--dry-run`, `--no-worktree` | e2e | `tests/start_refusals_e2e.rs` | Extend |
| #186 D-13.1-3 | base moved between resolution and fork; base held by another worktree; working advice in refusals | unit and e2e | `commands::tests`, `preflight::tests` | Extend |
| #186 D-13.4 | base deleted: counts, review base, orphan check, idle-timeout log use the fork commit with a notice; stop after a rebase | unit | `git::tests`, `agent_result::tests`, `monitor::tests`, `review::tests` | Extend |
| #186 D-13.5 | `cleanup` and `discard` keep the branch and say the merge cannot be checked | e2e | `tests/cleanup_rules_e2e.rs`, `tests/discard_debris_e2e.rs` | Extend |
| #207 D-14 | branch, HEAD and tag on three commits, for `@` and a tag, both fork modes; tag named like the phase branch | e2e and unit | new `tests/base_revision_e2e.rs` | New |
| #207 D-25 | generated collisions | property | `commands::tests` or `setup::tests` | New |
| #207 D-14 | no bare revision in production code, with a planted control | source scan | new `tests/bare_revision_scan.rs` | New |
| #423 D-15..D-17 | table over all sixteen kinds: code, key set, types, `runner_exiting` | unit | `wait::tests` | Extend |
| #423 D-24 | one history, five kinds, one JSON object each, empty stderr contract | e2e | `tests/wait_e2e.rs` | Extend |
| #541 D-20, D-21 | hand-written clause per status, pass-on-HEAD and review fact; old rule absent at `gaps_found` | unit | `pipeline_outcomes::tests` | Rewrite one test, add one |
| #541 D-22 | short form stored, read with the id, kept across a refused answer; older gate file leaves the line as today | unit | `gates::tests`, `wait::tests`, `pipeline_gate::tests` | Extend |
| #541 D-24 | evidence changes after opening: four surfaces keep the clause, approve routes on fresh evidence | e2e | `tests/supervisor_e2e.rs` | Extend |
| #459 | gate kind in the headline and after `gate: pending` | unit | `commands::tests` | Extend |
| #479 D-27 | no `.gsd/` ignore request; tracked file under `.gsd/` still named | e2e | `tests/phase7_cli.rs`, `tests/start_refusals_e2e.rs` | Change |
| #478, #556 D-28 | four heading forms found; three near misses refused | unit | `preflight::tests` | Extend |

Failing controls: write each new case first and watch it fail on its message. For D-14 the control is the tag on a different commit: with a tag on the
branch's own commit the test passes with the bug in place.

### Sampling rate

- **Per task commit:** the task's named tests, then `cargo nextest run -p devflow-core --lib` or `cargo nextest run -p devflow --bin devflow`.
- **Per wave merge:** `scripts/check.sh all`.
- **Phase gate:** `scripts/check.sh all` green, plus `scripts/check-in-container.sh` (2 to 9 minutes, also run by the pre-push hook).

### Wave 0 gaps

- [ ] `tests/init_e2e.rs`: fixture for a GSD project with only `main`
- [ ] `tests/base_revision_e2e.rs`: fixture with branch, HEAD and tag on three commits, and a phase branch held by its own worktree
- [ ] `tests/bare_revision_scan.rs`
- [ ] Shared fixtures gain `.planning/config.json` on the base (Pitfall 11)

Fixtures to reuse: `base_branch_fixture` (`commands.rs` 17753), `init_start_repo` (20322), `currency_fixture` (`preflight.rs` 2647), `init_repo` in
`start_refusals_e2e.rs` 43 (its base already has a config), `common::hermetic_devflow`, `common::fake_bin_dir`, `GsdStub` (`src/test_support.rs`
about 600) and `devflow_core::test_support::git_command`.

## Security Domain

### Applicable ASVS categories

| ASVS category | Applies | Standard control |
|---------------|---------|------------------|
| V2 Authentication | no | none |
| V3 Session Management | no | none |
| V4 Access Control | no | none |
| V5 Input Validation | yes | `validate_base_branch`, `show-ref --verify`, clap parsers, TOML and JSON parsers |
| V6 Cryptography | no | none |
| V12 Files and Resources (ASVS 4 numbering) | yes | Atomic write of `devflow.toml`; canonical paths; scratch directory made with a unique name and removed |

### Threat patterns

| Pattern | STRIDE | Mitigation |
|---------|--------|------------|
| A branch name beginning with `-` read as a git option | Tampering | `validate_base_branch` refuses it; the full ref never starts with `-` |
| A tag planted with a branch's name changes what is forked or measured as merged | Tampering | D-14, full refs everywhere |
| `--base` used to fork from production by another spelling (`refs/heads/main`, a SHA) | Elevation | The flag goes through the same two checks as a configured base |
| Terminal control characters from GSD or git text in the gate clause or the wait line | Spoofing | The clause is fixed text plus a status name; keep `render_gate_context` on display |
| `init` committing files the operator had staged | Tampering | Clean-tree refusal and the pathspec commit |
| Absolute paths with a username in messages or JSON | Information disclosure | Relative paths; the T-18-01 convention for `doctor --json` |

## Project Constraints (from CLAUDE.md)

- `devflow-core` is published. Prefer additive changes and run the semver command above before committing a `pub` change; exit 0 with a non-zero `Checked N checks`
  count means additive.
- The CLI package is `devflow` (binary only): `-p devflow --bin devflow`, never `-p devflow-cli` or `--lib`.
- `<automated>` blocks: one named test per command, `cargo nextest run … --no-tests=fail -E 'test(=module::path::name)'`, joined with `&&`. No filtered
  `cargo test` and no `rg -c`; `scripts/lint-plan-bashisms.sh` refuses both. Prefer a Rust test to a shell pipeline.
- Every literal `DEVFLOW_…` environment read under `crates/`, tests included, and every `Command` variant is documented or allowlisted in the same change.
- Never compare a binary's sha256 with a stored one. Set an executable bit with `git add <f> && git update-index --chmod=+x <f>`.
- `graphify-out/` is never committed. Do not touch the main checkout.
- DevFlow drives the phase. A defect found while running it is filed as a GitHub issue and shown to the operator.
- Changes to CI, hooks, devcontainers or tooling update `.planning/user/DEV-SETUP-CHECKLIST.md`.
- Rules that must always hold get a property test beside the example tests. A guard claim needs a failing control.

## Sources

### Primary (HIGH confidence)
- The source of both crates at commit 381866f, read this session; line numbers are from that commit
- Probes with git 2.56.1, `toml` 1.1.2 and `devflow` 4.0.0-alpha.4 in throwaway directories, 2026-12-28
- GitHub issues #261 (with comments), #423, #186, #207, #541, #459, #479, #478, #556
- `.planning/ROADMAP.md` § Phase 56 and § Phase 57, `56-CONTEXT.md`, `56-CONTEXT-REVIEW.md`

### Secondary (MEDIUM confidence)
- none

### Tertiary (LOW confidence)
- none; no web source was used

**Not run:** no build, no test suite and no semver check was run for this research. Where a table names a line with "about", the number was read but may be off by a few lines.
`.planning/REQUIREMENTS.md` has no entry for this phase; the requirements are the issues.

## Metadata

**Confidence breakdown:**
- Standard stack: HIGH, no new dependency
- Site lists: HIGH, each entry read in source; completeness rests on a scan for `.develop`, `base_branch` and `feature_prefix` plus a scan of git argument lists
- Architecture: MEDIUM, the helper and module shapes are proposals
- Pitfalls: HIGH for 1, 2, 4 to 9 (source or probe); MEDIUM for 3, 10, 11

**Research date:** 2026-12-28
**Valid until:** 2027-01-27, or until `commands.rs`, `preflight.rs` or `pipeline_outcomes.rs` change on `develop`
