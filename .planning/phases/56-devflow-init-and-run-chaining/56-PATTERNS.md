# Phase 56: devflow init and run chaining - Pattern Map

**Mapped:** 2026-12-28 at commit e0dd6e0
**Files analyzed:** 37 (5 new, 32 modified)
**Analogs found:** 37 / 37; four pieces inside those files have only a partial analog (see "No Analog Found")

Companion to `56-RESEARCH.md`. Research holds the revision site lists (A and B), the `start` step table, the wait-kind
table, the gate-site table and the file sizes; they are not repeated. This file says which code to copy and what trips a copy.
Line numbers were read in this worktree. `cli/` is `crates/devflow-cli/`, `core/` is `crates/devflow-core/`.

## Facts found while mapping that a plan needs

| # | Fact | Source | Effect on a plan |
|---|------|--------|------------------|
| 1 | The orphan check is at `cli/src/pipeline_launch/orphan_check.rs`, not `cli/src/orphan_check.rs` | `git ls-files` | Use this path in `files_modified` and `read_first` |
| 2 | `devflow_core::durable` is `pub(crate)`, so the CLI cannot call `replace_durably` | `core/src/lib.rs:64` | `init` writes `devflow.toml` with the CLI's own temp-and-rename idiom (`stop_record.rs:535`) |
| 3 | `read_tree` drops GSD runtime files (`.planning/state.json`, `.gsd/…`) from its answer; `raw_tree_entries` does not | `pipeline_outcomes.rs:1766-1811` | `init`'s clean-tree check copies `raw_tree_entries`. With `read_tree`, a modified tracked `.planning/state.json` reads as clean |
| 4 | `GitFlow::commit_path` returns `Ok(())` when git's output contains "nothing to commit" | `core/src/git.rs:401-421` | `Ok` does not prove a commit exists. After it, `init` re-reads the base's tree through the setup checks before it writes `devflow.toml` |
| 5 | `tests/removed_surface_scan.rs` fails on `--force` or `git branch -D` in any non-test CLI source line | lines 48-58 | New refusals (`init`, D-13.3, D-13.5) must not contain either, except `--force-with-lease` |
| 6 | `GatePrompt` is built as a struct literal at `pipeline_outcomes.rs` 2761 and 3121 and in one `From` impl (`pipeline_gate.rs` 1164) | grep | A new field must be set at all three; the `From` impl gives `None` |
| 7 | `config::base_branch_with(env, root)` is private to core | `core/src/config.rs:360` | D-25's in-CLI property calls the public `config::base_branch`, so the test must run with `DEVFLOW_BASE_BRANCH` unset |
| 8 | `discard_base` calls `git_flow_for_project` first, which warns on a bad configured base even when the run recorded one | `commands.rs:3265-3280` | D-13.5's "print which base they used" hangs here: this function is where recorded and project base part ways |
| 9 | `proptest` is used in two places only: `pipeline_outcomes.rs` tests and `tests/recalibration_properties.rs`. Neither touches git or files | grep | The collision property has a config analog, not a fixture analog |

## File Classification

### New files

| File | Role | Data Flow | Closest Analog | Match Quality |
|------|------|-----------|----------------|---------------|
| `cli/src/setup.rs` (check functions) | utility | transform (git reads to findings) | `gsd_derived_paths_warning` + `collect_planning_doc_findings` in `commands.rs`; module shape from `cli/src/discard_registry.rs` | role-match |
| `cli/src/init.rs` (verb) | controller (CLI verb) | file-I/O + git write | `gsd_derived_paths_warning` (reads), `write_stop_intent` (write), `GitFlow::commit_path` (commit) | role-match, composed |
| `cli/tests/init_e2e.rs` | test (e2e) | request-response | `cli/tests/start_refusals_e2e.rs` | exact |
| `cli/tests/base_revision_e2e.rs` | test (e2e) | request-response | `cli/tests/start_refusals_e2e.rs`, `base_branch_fixture` | role-match |
| `cli/tests/bare_revision_scan.rs` | test (source scan) | batch | `cli/tests/removed_surface_scan.rs` | exact |

### Modified files

| File | Role | Data Flow | Analog (in-tree model for the change) | Match |
|------|------|-----------|----------------------------------------|-------|
| `core/src/git.rs` | service | CRUD over git | `commits_not_in_develop` (method), `branch_exists` (full ref) | role-match |
| `core/src/state.rs` | model | persisted state | `launch_failure` and `review_base` fields | exact |
| `core/src/gates.rs` | store | file-I/O | `open_question_registered_with` + `WithQuestion` + `AutoAnswerSnapshot` | exact |
| `core/src/agent_result.rs` | service | transform | `phase_commit_count_in` split | exact |
| `core/src/monitor.rs` | service | event-driven | `enumerate_phase_commits`' own degrade path | exact |
| `core/src/config.rs`, `core/src/gsd_runtime_files.rs` | config / utility | n/a | comment edits only | n/a |
| `cli/src/main.rs` | route | request-response | `Doctor { json }`, `Start` args | exact |
| `cli/src/commands.rs` | controller | request-response | itself (per-part excerpts below) | exact |
| `cli/src/preflight.rs` | middleware (guards) | request-response | `resolve_start_base`, the `refs/`-qualified fast-forward | exact |
| `cli/src/phase_worktree.rs` | service | file-I/O | itself | exact |
| `cli/src/wait.rs` | controller | polling | `StopKind::outcome` | exact |
| `cli/src/pipeline_gate.rs` | service | event-driven | `GatePrompt.retry_review` (a field carried across refusals) | exact |
| `cli/src/pipeline_outcomes.rs` | service (router) | transform | `review_gate_context`, `way_on_sentence_for` | exact |
| `cli/src/code_gaps.rs` | service | event-driven | itself, plus `unread_evidence` for a hand-built `Evidence` | exact |
| `cli/src/pipeline_launch.rs`, `cli/src/pipeline_launch/orphan_check.rs`, `cli/src/review.rs`, `cli/src/run_ownership.rs` | service | transform | each site's own error arm | exact |
| `cli/tests/{start_refusals,doctor_json,wait,supervisor,cleanup_rules,discard_debris}_e2e.rs`, `cli/tests/phase7_cli.rs` | test | request-response | extend in place | exact |
| `cli/tests/snapshots/devflow-help.txt` | test data | n/a | regenerate (command in `help_snapshot.rs:6`) | n/a |
| `OPERATIONS.md`, `README.md`, `docs/guides/{unattended-mode,quickstart,configuration}.md` | docs | n/a | existing command-table rows | n/a |

## Pattern Assignments: devflow-core

### `core/src/git.rs` (service, D-14, D-13.1-2)

**Analog:** `commits_not_in_develop`, lines 232-240. Error-not-zero is the contract to keep; only the range spelling changes.
```rust
pub fn commits_not_in_develop(&self, branch: &str) -> Result<usize, GitError> {
    let range = format!("{}..{branch}", self.config.develop);      // both sides become refs/heads/<name>
    let count = self.git_output(["rev-list", "--count", &range, "--"])?;
    count.trim().parse().map_err(|err| {
        GitError::Command(format!("git rev-list --count {range} printed {count:?}, not a count: {err}"))
    })
}
```

**Fork method to replace in callers** (lines 178-184): `feature_start` checks the base out, then `checkout -b`. Add a new public method beside
it, same branch-name line and `info!`, body `self.git(["checkout", "-b", &branch, commit])?`. Keep `feature_start`'s signature (public).

**Private runners** (lines 501-519): `git` returns `()`, `git_output` returns stdout; both turn a non-zero exit into `GitError::Command(stderr_or_status(..))`.

**Protected set** (lines 343-376, `cleanup_merged_to`): compares plain names from `branch --merged` output with `config.develop`.
Qualify only the `--merged` argument.

**Value type:** see "No Analog Found". `ensure_base_is_a_local_branch` (`commands.rs:155`) shows the local convention for spelling a full
ref once and sharing it: `let qualified = format!("refs/heads/{base}");`.

---

### `core/src/state.rs` (model, D-13.1)

**Analog:** `launch_failure` (line 531) for the serde attribute, `review_base` (545-552) for the doc shape.
```rust
/// The base the first review round reviewed from: `git merge-base` of the
/// run's base branch and HEAD (55.1, D-10).
///
/// Lifecycle: recorded once, in the start commit of round 1; fixed for the
/// rest of the run.
#[serde(default)]
pub review_base: Option<String>,
```
Use `#[serde(default, skip_serializing_if = "Option::is_none")]`, as `launch_failure` does. The doc comment states three things here by
convention: what it holds, a `Lifecycle:` paragraph, and what `None` means ("written by a binary predating this field"). Add
`<field>: None` in `State::new` (review_base is at 731). Put it beside `base_branch` (249), whose doc comment also needs D-13's wording.

---

### `core/src/gates.rs` (store, D-22 short form)

**Analog:** the `auto_answer` key, end to end. Four pieces, all to be mirrored.

1. The written shape (lines 2710-2729); a reader of `GateFile` ignores extra keys:
```rust
#[derive(Serialize)]
struct WithQuestion<'a> {
    #[serde(flatten)]
    gate: &'a GateFile,
    #[serde(skip_serializing_if = "Option::is_none")]
    question: Option<&'a QuestionSpec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_answer: Option<&'a serde_json::Value>,
}
```
2. The additive public open function that leaves the old signature alone (789-803): `open_question_registered` calls
   `open_question_registered_with(.., None)`. Do the same for `open_registered` (693).
3. The one private path all opens take: `open_registered_with_hooks` (714) into `open_gate_as` (768) into `write_gate_file` (1847). Both inner
   functions take `question: Option<PublishedQuestion<'_>>`; the new text needs a slot there (a wider private struct, or one more
   parameter). Private, so no semver effect. `open_gate_as` has other callers passing `None`.
4. The reader that takes id and key from one read (835-852, `AutoAnswerSnapshot` 2731-2736):
```rust
#[derive(Deserialize)]
struct AutoAnswerSnapshot {
    gate_id: String,
    #[serde(default)]
    auto_answer: Option<serde_json::Value>,
}
```
   `wait` already holds the file's text (`pending_gate_from_read`), so it wants a reader over `&str`, not a second file read.

**Error handling:** a failed publish calls `registration.finish()` and returns the error, leaving neither file (813-829). Keep it.

**Guard:** `state_and_gate_modules_mutate_files_only_through_the_durable_helpers` (`durable.rs`) refuses `fs::write(`, `rename(`, `hard_link(`,
`remove_file(` in `gates.rs`. Write only through `write_atomic`, as `write_gate_file` does.

---

### `core/src/agent_result.rs` (service, D-13.4) and `core/src/monitor.rs`

**Analog for an additive variant:** `phase_commit_count` and `phase_source_commit_count` (2715-2743) are thin public wrappers over the private
`phase_commit_count_in(project_root, git_flow, phase, pathspec)` (2746). Add new public functions taking the measured revision; the old
two call the same body with the full ref.

**Contract to preserve** (2754-2787): `None` when git could not run, `Some(0)` when git ran and said the range is invalid. That second arm is why a
deleted base reads as zero, and why the choice is made before the range is built.
```rust
    let range = format!("{}..{branch}", git_flow.develop);
    ...
    if !output.status.success() {
        return Some(0);
    }
```

**`monitor.rs` `enumerate_phase_commits`** (2152-2216): it already loads state for `base_branch`, so read the fork commit from the same load.
Its degrade shape is what D-13.4's stop must use here:
```rust
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return (Vec::new(), Some(format!("git log {range} failed: {stderr}")));
    }
```

`git_flow_for_run(project_root, state.base_branch.as_deref())` (`config.rs:455`) is how every run-side site gets its base name. Do not re-resolve
from the environment (CR-02).

## Pattern Assignments: devflow-cli, setup and init

### `cli/src/setup.rs` (NEW, utility)

**Module shape:** `cli/src/discard_registry.rs` lines 1-38: a `//!` header saying which issue and why the module exists, `pub(crate)` functions,
`Result<_, String>`, `#[cfg(test)] mod tests` in the file, declared in `main.rs` as `mod name;` with a blank line between.

**Three-way git answer:** `gsd_derived_paths_warning`, `commands.rs` 695-746. Yes, no and could-not-check are kept apart; a check git could not
answer is never read as "no".
```rust
        match git_command(project_root)
            .args(["check-ignore", "-q", "--no-index", probe])
            .output()
        {
            Ok(out) if out.status.success() => {}
            Ok(out) if out.status.code() == Some(1) => to_add.push(*line),
            Ok(out) => unchecked.push(format!(
                "could not check {probe}: {} ({})",
                String::from_utf8_lossy(&out.stderr).trim(),
                out.status
            )),
            Err(err) => unchecked.push(format!("could not check {probe}: {err}")),
        }
```
Copy the shape, not the directory: this one reads the working tree. D-05 and D-09 read the base's committed tree.

**Existence of a local branch:** `local_branch_exists`, `commands.rs` 2723-2740, returns `Result<bool, String>` with exit 0, 1 and other kept apart. Prefer it
to `GitFlow::branch_exists`, which reads an unrunnable git as "no". For a base value with a refusal message, reuse
`ensure_base_is_a_local_branch` (146).

**Work-tree test** (`commands.rs` 696-702): `rev-parse --is-inside-work-tree`, success and stdout `true`. D-11's first refusal and the doctor skip use it.

**Finding type:** `PlanningDocFinding` (9626-9632) with `severity`, `detail`, `repair` and a note that no path or username is carried.
`Severity` (8919) is `pub(crate)`.
```rust
pub(crate) struct PlanningDocFinding {
    pub(crate) source: String,
    pub(crate) claim: String,
    pub(crate) severity: Severity,
    pub(crate) detail: String,
    pub(crate) repair: Option<String>,
}
```

**Tree listing at a revision, failing closed:** `require_reviews_file_on_base`, `commands.rs` 1019-1054 (`ls-tree -r --name-only <rev> -- <path>`, with an
`unreadable` closure). `phase_artifact_on_base` (76-100) fails open; do not copy that one for setup checks.

---

### `cli/src/init.rs` (NEW, controller)

**TOML read, missing / unreadable / unparsable kept apart:** `review_config`, `review.rs` 122-137.
```rust
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("devflow.toml: {} could not be read ({error})", path.display())),
    };
    let table = toml::from_str::<toml::Table>(&contents)
        .map_err(|error| format!("devflow.toml: {error}"))?;
```
Do not go through `config::load_config`: it warns and returns defaults on a bad file.

**Atomic write:** `write_stop_intent`, `stop_record.rs` 535-560. Sibling temp named with the pid, `sync_all`, rename, temp removed on failure.
```rust
    let written = std::fs::File::create(&temp).and_then(|mut file| {
        file.write_all(body.to_string().as_bytes())?;
        file.sync_all()
    });
    let published = written.and_then(|()| std::fs::rename(&temp, path));
    if published.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
```
The temp sits in the project root, so a crash can leave it untracked there; the next `init` would then refuse on a dirty tree. Pick a name the ignore
lines cover (for example inside `.devflow/`, same filesystem) or name the leftover in the refusal.

**Naming dirty files:** `raw_tree_entries`, `pipeline_outcomes.rs` 1791-1811: `-c core.quotePath=true status --porcelain --untracked-files=all`, giving
`(status columns, path)`. The columns are what tells a staged `.gitignore` (`M `) from an unstaged one (` M`) for D-07's retry exception.

**Commit:** `GitFlow::new(root).commit_path(".gitignore", message)`; `new` is documented as right for trunk-irrelevant work. See fact 4. On `Err` the
text is git's combined output, which D-08 asks to show.

**Live run:** `status_phases` (`commands.rs` 4718, private) then `runner_liveness(root, phase) -> Result<RunnerLiveness, String>` (3351). Usage model: the
`rows` build in `status` (4947-4953). `Err` is a refusal.

**Linked worktree:** `registered_worktree`, `commands.rs` 2684-2694, shows the `rev-parse --git-common-dir` call and joining its possibly relative output onto the root.

**Error type and exit:** return `CliError::Message(String)`; `main` prints it and exits non-zero. Refusal wording convention, from `discard_items`
(3946-3950): `discard refused: <what> (<git's error>); nothing was removed. <Fix>, then run <verb> again`. For `init`: "init refused: …; nothing was changed. …".

## Pattern Assignments: devflow-cli, start

### `cli/src/main.rs` (route)

**`--json` flag:** `Doctor`, lines 397-405.
```rust
    Doctor {
        /// Output as JSON.
        #[arg(long)]
        json: bool,
        /// Project root (optional — doctor works without a project too).
        #[arg(default_value = ".")]
        project: PathBuf,
    },
```
**`--base` flag:** copy `until: Option<Stage>` in `Start` (124): `#[arg(long, value_name = "BRANCH")] base: Option<String>`. Validate it in `resolve_start_base`,
not in a clap parser, so the message matches a configured base's.

**Dispatch:** every arm wraps `project_root(project)?` (1029: `Command::Doctor { json, project } => doctor(&project_root(project)?, json)`). `Init` is the one arm
that must pass the raw `project` path (research, "`init` cannot use `project_root()`").

**Printing a wait:** `follow_and_exit`, 747-767, called at 813 (`start`), 877 (`resume`) and 978 (`wait`). The JSON form belongs to the `Wait` arm (974-984) only;
keep the flush and the `process::exit(code)` order. A wait-only sibling avoids a parameter the other callers do not use.
```rust
    let outcome = wait::wait(root, phase, &from, std::time::Instant::now() + bound);
    println!("{}", outcome.line);
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    match outcome.code {
        0 => Ok(()),
        code => std::process::exit(code),
    }
```

---

### `cli/src/commands.rs` (controller): start, dry run, D-27

**One resolved base, used everywhere:** `start_reserved` 1206-1228 and `start_dry_run` 951. Today:
```rust
    let resolved_base = crate::preflight::resolve_start_base(project_root)?;
    let base = resolved_base.value.as_str();
    fork.base = resolved_base.value.clone();
    state.base_branch = Some(resolved_base.value.clone());
```
The source label match at 1219-1223 (`"DEVFLOW_BASE_BRANCH"`, `"devflow.toml (base_branch)"`, `"built-in default"`) is where a `--base` label joins. The same
label is needed by D-09.1 and D-10, so move it out of `start_reserved`.

**Guard facts:** `gather_guard_facts` 1628-1655 is called by the real start, the dry run and `resume`. It takes `(project_root, phase, verb)`; add the flag's value
as an `Option<&str>` that `resume` passes as `None`. Use `GitFlow::new` for `branch_exists`.

**Insertion point for commit C and D-10:** between line 1244 (`ensure_base_ref_current`) and 1257 (`ensure_phase_reachable_on_base`), and just after it. Every later
use of `base` as a revision takes C: 1257, 1269 (`phase_artifact_on_base`), 1284 (`require_reviews_file_on_base`), 1288, 1308 (worktree), 1337 (`feature_start`).

**Notes on a real start:** `eprintln!("note: …")`, as at 1223. `println!` in `start_reserved` fails `start_writes_no_stdout_line_before_its_follow`.

**Dry run's skipped-checks line:** `dry_run_not_checked_line` 968-979. D-10 rewords "base currency" to say the local tip was read as it is.

**`GSD_DERIVED_PATHS`** 681-685 is a list of `(probe path, ignore line)`. Keep that tuple shape for the ignore list, which `init` extends with `.worktrees/`, `.devflow/`
and `devflow.toml`; the tracked-file list becomes separate and keeps `.gsd/`. In `gsd_derived_paths_warning` the loop body splits into two loops; `derived_paths_warning_text`
(752) already takes `to_add`, `unchecked` and `untrack` apart and needs no change.

---

### `cli/src/preflight.rs` (middleware)

**`resolve_start_base`** 115-123, the hook for D-12 (flag) and D-11 (drop the `Default` exemption):
```rust
    let resolved = devflow_core::config::base_branch(project_root).map_err(CliError::Message)?;
    if resolved.source != devflow_core::config::BaseBranchSource::Default {
        crate::commands::ensure_base_is_a_local_branch(project_root, &resolved.value)?;
    }
    Ok(resolved)
```
With a flag, call `config::validate_base_branch(value)` (public, `config.rs:312`) and `ensure_base_is_a_local_branch`, and do not call `config::base_branch` at all: it
returns `Err` for a bad value the flag outranks.

**Qualified refs, already right in this file:** the fast-forward's resolves, lines 730-731.
```rust
                let local_sha = resolve(&format!("refs/heads/{base}"));
                let remote_sha = resolve(&format!("refs/remotes/{remote_ref}"));
```
`base_ref_currency_within` (460-519) uses one `remote_ref` for both messages and git. Split it: `origin/<base>` for text, the full ref for `rev-parse`, both
`is_ancestor` calls and the `rev-list` range. `fetch_within` (427-430) takes the refspec.

**Refusal messages:** `unreachable_message` 254-280 and `stale_base_message` 524-533 are pure functions so they can be tested without git, and carry no absolute path. The
diverged text is inline at 708-717; lift it into a pure function too for D-13.3. `worktree::list` (`core/src/worktree.rs:96`) gives `WorktreeInfo { path, branch, head }` to find who holds the base.

**D-28 heading:** 203-209. The colon is what keeps 7 from 70; the change is one more candidate string.
```rust
    let heading = format!("### Phase {phase}:");
    let roadmap_entry_found = roadmap_text
        .lines()
        .any(|line| line.trim_start().starts_with(&heading));
```
Second candidate: `format!("### Phase {padded}:", padded = phase.padded())`.

**D-10 message model:** `unattended_config_condition` 912-930 separates "not there" from "could not be read" and never prints the config's absolute path. Keep that split in the
new base-tree check, plus a third arm for "parses but is not an object".

---

### `cli/src/phase_worktree.rs` (service)

`ensure_phase_worktree` 23-54 takes `base: &str` for two jobs: the start point (line 42) and the name in `leftover_refusal`. Add a separate start-point parameter:
`worktree::add(project_root, &wt, &branch, <commit>, true)`. `worktree::add` needs no change. Its test, `ensure_phase_worktree_forks_from_the_supplied_base`, asserts both directions in one body; extend it.

## Pattern Assignments: measuring sites

**Error arms already in place.** Each site has a way to report a failed read; D-13.4's stop goes through it.

| Site | Lines | Existing arm to reuse |
|------|-------|------------------------|
| `cli/src/pipeline_launch/orphan_check.rs` | 38-51 | `handle_stage_failure(.., Stage::Code, Some(truncate_reason(&reason)))` |
| `cli/src/review.rs` `review_base_for` | 826-839 | `Err(String)` from `git_line` (1161), which already refuses empty output |
| `cli/src/run_ownership.rs` `no_commits_beyond_base` | 407-416 | `Err(format!("its commits beyond `{base}` could not be counted: {err}"))` |
| `cli/src/commands.rs` `cleanup_worktree_holds` | 2386-2415 | pushes a `held` reason; a failed count already keeps the worktree |
| `cli/src/commands.rs` `cleanup_finished_state` | about 2629-2648 | `unsettled(..)` for an unread answer, `keep(..)` for a known one |
| `cli/src/commands.rs` `discard_items` | 3941-3953 | `CliError::Message("discard refused: …; nothing was removed. …")` |

`review_base_for` today, with the bare name in the last line:
```rust
    let branch = match &state.base_branch {
        Some(branch) => branch.clone(),
        None => devflow_core::config::base_branch(project_root)?.value,
    };
    git_line(worktree, &["merge-base", &branch, "HEAD"])
```

`discard_items`' message says "Make `{base}` resolve", which is the dead end in research Open Question 1. That task waits for the answer.

`current_checkout` (`run_ownership.rs` 310-319) chains `run_git_stdout(..).or_else(..)`. Drop `--short` and strip `refs/heads/`; keep the `rev-parse HEAD` fallback for a detached HEAD.

## Pattern Assignments: wait and doctor

### `cli/src/wait.rs` (controller, D-15 to D-17)

**Analog:** `StopKind::outcome`, lines 171-176, the single builder for all stops.
```rust
    fn outcome(self, line: String) -> WaitOutcome {
        WaitOutcome { code: self.exit_code(), line }
    }
```
The four non-stop builders each write a literal: `unloadable` 410, `no_run` 577, `liveness_error` 735, `still_running` 1237. Once `WaitOutcome` has a required `kind`, the compiler finds them all.

**Name map:** `StopKind::name` (132-148) returns `&'static str` through an exhaustive `match`. The wrapper type's `name` does the same and delegates for stops.

**`runner_exiting`:** `Carried::at_deadline` 326-337 uses struct update, so new fields are carried and only this one is set:
```rust
            return WaitOutcome {
                line: format!("{}{STILL_EXITING}", outcome.line),
                ..outcome.clone()
            };
```

**Gate fields:** `live_stop` 744-791 rebuilds `PendingGate::Read` with the kind recovered from the event log before calling `gate_outcome`; take `gate_id` and `gate_kind` from that value. `open_question` 814-834 is the model for id and extra key from one
read ("One read gives the gate and the question it carries").

**JSON output:** print one document with `println!` and `serde_json::json!`, as `doctor` does. `STILL_RUNNING_EXIT_CODE` is 75.

**Unit test to copy:** `stop_kind_exit_codes_follow_the_operators_map` (2244): build the pairs from `ALL`, compare with a hand-written `vec!`.
**E2e helpers** in `tests/wait_e2e.rs`: `save_run(root, phase, stage, adjust)` (31) and `wait_with_args(home, root, phase, extra, note)` (70), which already accepts extra arguments such as `--json`.

### `cli/src/commands.rs`: doctor (D-09)

**Gather, then two pure renderers.** `doctor` 8809-8851 does all I/O, then calls `doctor_json_body` (9586) or `doctor_text` (8858). Add one parameter to both.
```rust
    serde_json::json!({
        "environment": checks_json_value(checks),
        "reconciliation": render_reconciliation_json(facts),
        "planning_doc_staleness": render_planning_doc_findings_json(doc_findings),
        "stray_processes": render_stray_process_findings_json(stray_findings),
        "set_aside_gate_answers": render_set_aside_findings_json(set_aside),
    })
```
**Section renderers:** `render_planning_doc_findings_json` (9796, an array of `{…, "severity": f.severity.label(), "detail", "repair"}`) and `render_planning_doc_text` (9819):
```rust
    let mut out = String::from("\nplanning docs:\n");
    for finding in findings {
        out.push_str(&format!("  {}\n", mark_line(severity_mark(finding.severity), &finding.detail, "", 0, colour)));
    }
```
That text form prints only `detail`; D-09 wants each failure's fix, so pass `repair` as `mark_line`'s second text argument or put it in `detail`.

**Tests:** `doctor_json_is_unchanged` (20081) pins the whole document with `serde_json::json!`; extend it. `tests/doctor_json_e2e.rs` 21-34 shows the parse of the binary's stdout as one document with exit 0 asserted.

### `cli/src/commands.rs`: status words and pending gate (#459, D-22)

- `pending_gate_word` 4812-4831: an exhaustive `match` returning `&'static str`. Verification kinds fall into `PendingGate::Read { .. } => "gate"`; naming them needs either a longer match or an owned `String`.
- `status_state_lines` 5423-5439 has `(true, _) => "pending".to_string()`, printed as `gate: {gate}`. It receives `&State`, not the gate, so the kind has to be read (`read_pending_gate(root, phase, Some(state.stage))`, 3504) or passed in.
- `pending_gate_from_read` 3523-3541: one read, classified. Add the short form to `PendingGate::Read` from the same `text`.
- `gate_answer_clause` (3545) stays as it is: `status` and refusals print it too.

## Pattern Assignments: gate text

### `cli/src/pipeline_outcomes.rs` (router, D-20, D-21)

**The swap point:** `way_on_sentence_for` 1467-1520, first arm:
```rust
    let approve = match answer_family(Some(kind)) {
        AnswerFamily::Verification => Some(VERIFICATION_APPROVE_RULE.to_string()),
```
Callers reach it through `lead_with_way_on(kind, at, canary_refusal, cause)` (1542) and `lead_with_way_on_for` (1552). `lead_with_way_on_for` was added beside the first to carry one
more fact (`reset_known`) without touching other callers; an evidence-aware sibling follows the same move. Non-verification callers do not change.

**Clause source:** `step_phrase(&next_step(Trigger::Approve(evidence)))`; `Trigger::Approve` takes `&Evidence`. `gsd_status_name` (506) gives the status word.

**Ordering of text:** answers first, variable tail last, so they survive the display cut. `review_gate_context` 2362 and `lead_with_way_on_for` 1559-1569 (keeps a leading `[never-silent]` marker) both do it.

**Hand-built evidence for `code_gaps.rs`:** the shape of `unread_evidence` 1526-1537.
```rust
    Evidence {
        read: Err(EvidenceFailure::HeadRead("…".to_string())),     // code_gaps: Ok(report)
        agent_pass_on_head: false,
        no_pass_cause: None,
        review: ReviewFact::NotConfigured,
    }
```
In `after_code_failure` the `report` is matched by value in `Ok(report)`; build the `Evidence` before `report.status` is used, or keep a copy of the status.

**Opening:** `open_verification_gate(project_root, state, (stage, label), prompt, ceiling_gate)` 2787. Sites that pass `(context, event_context).into()` go through the `From` impl; a site with a short form needs the struct literal used at 2761.

### `cli/src/pipeline_gate.rs` (service)

`GatePrompt` 1158-1162 is "held by the waiter across refusals", so a field in it survives the reopen loop. `open_and_await` 1423 publishes inside `loop { … }` with
`Gates::open_registered(project_root, state.phase, stage, label, &context)?` (1459). `context` is rebuilt after a refusal there; the short form is passed unchanged from `prompt` each time round.

## Pattern Assignments: tests

### e2e fixture (`tests/init_e2e.rs`, `tests/base_revision_e2e.rs`)

**Analog:** `tests/start_refusals_e2e.rs`: `mod common;`, `git` (21), `git_stdout` (35), `init_repo` (43), `branch_tip` (81, full ref), `start_phase` (112).
```rust
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "tag.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
```
- Git goes through `devflow_core::test_support::git_command(root)`; the binary through `common::hermetic_devflow(&home)`, always with `.arg(root)` and `.current_dir(root)`. `tests/hermetic_spawn_sites.rs` refuses a raw spawn.
- A test that lets a run launch binds `common::LaunchedRunReaper::for_home(..)` before the start.
- The rejecting-hook case sets `core.hooksPath` to a directory of its own and writes the hook with `devflow_core::test_support::write_executable`.
- "Changed nothing" is a snapshot compared before and after: HEAD, `git status --porcelain`, `git diff --cached`, `.gitignore` and `devflow.toml` bytes, refs.
- Remote cases: `currency_fixture` (`preflight.rs` 2647, a real clone) and `advance_remote`. It is a unit-test helper, so an e2e test needs its own copy.

**Refusal through the start guard, nothing scaffolded:** `start_refuses_a_phase_promoted_only_on_the_working_branch_and_scaffolds_nothing`, `tests/start_reachability_e2e.rs` 112.

### Source scan (`tests/bare_revision_scan.rs`)

**Analog:** `tests/removed_surface_scan.rs`, whole file. Take over `workspace_root`, `files_with_extension`, the finder that returns `line: text`, the `mod tests {` cut, and this order inside the test: plants counted 1, decoys counted 0,
`assert!(sources.len() > 10)` so an empty walk cannot pass, then the real scan against an empty list.
```rust
    source.lines().enumerate()
        .take_while(|(_, line)| !line.contains("mod tests {"))
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
```
Per-function scoping, if needed: `strip_line_comments` and `function_body`, `commands.rs` 22386-22437 (private to its test module; copy them).

### Property tests (`init::tests`, collision property)

**Analog:** `tests/recalibration_properties.rs` 73-107 for `proptest!`, `prop_filter` and `failure_persistence: None`; `run_rule_six` in `pipeline_outcomes.rs` 15807-15822 for a `TestRunner` with explicit `cases` and a control run that must find a counterexample.
```rust
proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    })]
```
Default is 256 cases. Set `cases` for the git-backed property: each case spawns several git processes and nextest stops a test at 300 s.

### Existing tests that change on purpose

| Test | Location | Change |
|------|----------|--------|
| `every_gate_names_only_the_routes_its_answers_run` | `pipeline_outcomes.rs` 13748; U10 block about 13991-14017 | The "same approve clause for every gate" block goes; hand-written rows replace it |
| `VERIFICATION_WAY_ON` copy | `tests/supervisor_e2e.rs` 2222 | New wording |
| `GSD_IGNORE_LINES` | `tests/phase7_cli.rs` 1301 | Drop `.gsd/` |
| `doctor_json_is_unchanged` and the two `len() == 5` tests | `commands.rs` 20081, 18923, 19137 | One more key |
| `ensure_base_is_a_local_branch_rejects_commit_ish…` | `commands.rs` about 17820 | Keep the paired `contains` / `!contains("git branch")` assertions when rewording |
| `unreachable_message_names_the_base_branch…` | `preflight.rs` 2479 | Both heading forms |

## Shared Patterns

### Running git
**Source:** `devflow_core::git::git_command(root)`. **Apply to:** every new git call. It clears inherited `GIT_*` variables. For one trimmed line of output, copy
`git_line` (`review.rs` 1161-1179): a spawn error, a non-zero exit (with stderr) and empty output are three different `Err` texts.

### Fail closed or open, stated
**Apply to:** every check. Guards before a write or a delete treat an unreadable answer as "refuse" or "keep" and quote the error (`local_branch_exists`, `cleanup_worktree_holds`). Fail-open checks say so in their doc comment and are tested in both directions (`phase_artifact_on_base`).

### Refusals
**Source:** `CliError::Message(format!(..))`. **Apply to:** `init`, `start`, `discard`. Say what was found, that nothing was changed, and the exact command to run next. No absolute path in anything a `start` refusal or doctor finding prints (`unreachable_message`'s doc comment, T-18-01).

### Pure text builders
**Source:** `unreachable_message`, `stale_base_message`, `derived_paths_warning_text`, `doctor_text`, `undeterminable_currency_warning`. **Apply to:** all new operator text. A function from facts to `String`, tested without git; the caller prints.

### Doc comments
Each item cites its decision or issue (`D-14`, `#207`) and states what `None` or an error means. Tests carry a doc comment that names their control.

### Negative controls in the same test body
**Source:** `ensure_phase_worktree_forks_from_the_supplied_base`, `no_cli_message_offers_force_as_the_way_on`. **Apply to:** every D-24 case. Assert on message text or on a commit id, not on the exit code alone.

### Docs in the same commit
A new `Command` variant and its row in OPERATIONS.md (`## Commands`, line 36) and README.md (`### Setup & Recovery`) go in one change (`doc_check`). Row form: `` | `devflow doctor [--json]` | <what it does> | ``.

### Semver
Any `pub` change in core: run the `cargo semver-checks` command in AGENTS.md and read a non-zero `Checked N checks`.

## No Analog Found

| Piece | Role | Data Flow | Nearest thing, and what to use |
|-------|------|-----------|--------------------------------|
| `Revision` value type in `core/src/git.rs` | model | transform | Newtypes exist (`PhaseId`, `GateId`), but none wraps a git ref. Use research Pattern 1 |
| Ignore check in a scratch repository | utility | file-I/O | Neither crate uses `std::env::temp_dir`, and `tempfile` is a dev-dependency. Use research "Checking ignore rules". Remove the directory on every return path, error included |
| Prepending a TOML line at byte 0 | utility | file-I/O | DevFlow never edits `devflow.toml` today. Use research "`devflow.toml` edit" |
| Property test over a git fixture | test | batch | Config analog only (fact 9). Use research "Property test inside the CLI crate" |

## Metadata

**Analog search scope:** `crates/devflow-core/src`, `crates/devflow-cli/src`, `crates/devflow-cli/tests`, `OPERATIONS.md`, `README.md`
**Files read (in ranges):** about 35. All named analogs are git-tracked source.
**Not run:** no build or test. Line numbers marked "about" may be off by a few lines.
**Pattern extraction date:** 2026-12-28
