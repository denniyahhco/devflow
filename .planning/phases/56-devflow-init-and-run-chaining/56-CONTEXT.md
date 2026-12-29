# Phase 56: devflow init and run chaining - Context

**Gathered:** 2026-12-27 (revised after review rounds 1 and 2, see `56-CONTEXT-REVIEW.md`)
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
- **D-02 [operator 2026-12-29, #659 A]:** How it picks the branch, each step before the next: (1) `--base <branch>`;
  (2) a `base_branch` in `devflow.toml` that is valid and a local branch; (3) a valid `base_branch` that is only at
  origin gets a refusal of its own, naming `git branch <branch> refs/remotes/origin/<branch>` and then `devflow init`,
  whatever other branches there are; (4) the local `develop` when it tracks the file; (5) a refusal. `init` takes no
  other branch without being told, also not the only one that tracks the file, because every topic branch cut from the
  trunk tracks it too. The refusal of step 5 lists the local branches that have the file (never `main` or a
  `feature/phase-*`), says whether the last fetched `origin/develop` has it, does not have it or is not in this clone,
  and names the ways on: the merge of `origin/develop`, only while `develop` is strictly behind it and that tree has the
  file, because a merge into a `develop` with commits of its own can keep a deletion (#659 finding 2; `doctor` names the
  merge under the same condition); `git branch develop refs/remotes/origin/develop` when `develop` is only at origin and
  has the file; else to bring the files to `develop`; and `devflow init --base <branch>` for another branch. With the
  file neither at origin's `develop` nor on a branch that can be listed: the ways of D-03 and D-11, or that the project
  needs GSD set up (`/gsd-new-project`) and its `.planning/` committed. `init` runs no GSD command. The commands name the
  start point by its full ref, for D-14: beside a tag of the same name git takes the short name for the tag (#658).
  This replaces the rule that the only local branch with the file is taken, both exceptions to it (a `develop` that is
  only at origin [operator 2026-12-28], a `develop` that lacks only a merge [operator 2026-12-29, #656]) and the WR-81
  case of the same day that named that merge also for diverged branches. It narrows D-01: `init` finds the branch that
  tracks the file only where that is `develop`, and otherwise lists what it found.
- **D-03 [operator 2026-12-28]:** A repository whose only planning branch is `main` is refused. The message says that
  DevFlow needs an integration branch other than `main`, that creating one changes the repository's branching model,
  and names the commands: `git switch -c develop refs/heads/main`, then `devflow init` (the start point is named so
  the new branch holds the planning files whatever is checked out). When a local `develop` exists without the planning
  files, the message says so instead. `init` creates no branch and switches none; there is no `--create-base` flag
  (dropped after review: most of `init`'s failure cases came from it, and it made a setup verb change the branching
  model). `init` never pushes. Whenever the base ends with commits its remote branch lacks, or has no remote branch,
  `init` prints the push line and says why it matters: once the remote branch moves, `start` refuses the base as
  diverged (`preflight.rs` 496 to 499, 708 to 716). Where the base is protected, the commit goes up through a pull
  request.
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
  names `git branch develop refs/remotes/origin/develop`; otherwise `devflow init`. A project root that is not a git
  work tree gets a refusal of its own first, saying that; none exists before base resolution today (`project_root` in
  `main.rs` returns the directory when it finds no `.git`, and the dry run exits 0 there). Today the dry run passes a
  repository without `develop` with exit 0 *(probed)*; a real start then fails at the currency check when
  `origin/develop` exists (read in `preflight.rs` 477 to 499, not run) or at git's `invalid reference: develop` when
  it does not *(probed with git alone)*. The comments that call this a useful fall-open are corrected in the same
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
- `GateFile`, `GateLabel` and `OpenGate` (`devflow-core/src/gates.rs`) are public and exhaustive: no new fields. A
  question gate already stores extra keys beside them (`WithQuestion`).
- Abort, `cleanup` and `discard` delete the run's state file, so nothing recorded in it outlives them.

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
*Context gathered: 2026-12-27; revised after review rounds 1 and 2; operator decisions recorded 2026-12-28*
