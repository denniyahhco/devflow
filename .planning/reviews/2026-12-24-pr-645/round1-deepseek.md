## Findings

### 1. [blocking] CONFIRMED — the new #644 sentence is cut out of every normal gate display

`crates/devflow-cli/src/pipeline_outcomes.rs:2316-2325`
```rust
// #644: ahead of the long route text, so a shortened context keeps more of it.
if matches!(kind, GateKind::HumanNeeded | GateKind::DisagreementOverHumanNeeded) {
    message.push_str(&crate::review_cover::sentence(&evidence_root(&state.project_root, state)));
}
```
`crates/devflow-cli/src/pipeline_outcomes.rs:3168-3173`
```rust
let context = format!(
    "GSD verification, read again: {}. GSD still needs a human sign-off.{}{}",
    gsd_status_name(report.status),
    crate::review_cover::sentence(&evidence_root(project_root, state)),
    post_run_sign_off_route(state.phase)
);
```
The comment is wrong about placement: `lead_with_way_on` prepends the way-on sentence at line 2369 (`let message = lead(&message);`), not after the review sentence. For a phase such as `645`, the `HumanNeeded` way-on sentence is 386 characters and the fixed cause `The validate agent reported pass. GSD verification: human_needed. GSD needs a human sign-off.` adds 94, so the context is already 480 characters before the review sentence starts. The warning sentence is another 145–176 characters.

`crates/devflow-core/src/gates.rs:2142` sets `GATE_CONTEXT_DISPLAY_CHARS = 450`. The pending-gate banner (`crates/devflow-cli/src/commands.rs:5342`, `:5398`), `gate list`, and the notify hook (`crates/devflow-core/src/gates.rs:2274`) all render through `render_gate_context(..., 450)`, which keeps only the first 411 characters plus the truncation suffix. The new sentence therefore starts past the cut and never appears in any of those surfaces; only `devflow gate show` shows it.

Trigger: any `human_needed`, `disagreement_over_human_needed`, or reopened gate in a repo with the notes ref. Wrong result: the operator is not warned in the banner, status, gate list, or notification, contradicting `OPERATIONS.md:1119-1121` (“a gate that takes a sign-off also says… and warns when code changed after it”).

### 2. [should-fix] CONFIRMED — cleanup’s message for a finished run still tells the operator to run `discard`

`crates/devflow-cli/src/commands.rs:2259-2268`
```rust
let held = cleanup_worktree_holds(project_root, wt, existing);
if !held.is_empty() {
    println!(
        "keeping worktree {} for phase {phase} ({}): {}; run `devflow discard --phase \
         {phase}` to remove the worktree, the run's state and the branch ...",
```
`OPERATIONS.md:1271-1275`
```markdown
`cleanup` keeps a finished run's worktree, its state and its branch, naming its stop reason and
`devflow discard --phase N`, until the branch is merged into the base and the worktree is clean;
... `devflow discard --phase N` removes them at once and drops the run's results from the recalibration trigger
```
Trigger: a finished run whose branch is unmerged (the `cleanup_fixture(..., false, ...)` case in `crates/devflow-cli/tests/phase7_cli.rs:2020-2037`), or whose worktree is dirty. `cleanup` keeps it and prints `devflow discard --phase N`. Following that advice now appends `run_discarded` and removes the finished run’s recalibration results — exactly what #643 says to avoid (`OPERATIONS.md:367-368`). The test at `phase7_cli.rs:2036` still asserts this discard advice for a finished run. A finished unmerged/dirty run has no verb that removes it while keeping its results; cleanup should direct the operator to merge/clean and rerun cleanup rather than to `discard`.

### 3. [should-fix] CONFIRMED — `devflow start` documentation still names `discard` for finished runs

`OPERATIONS.md:40`
```markdown
refusing in this order: a live run (its runner lock is held), naming `devflow stop --phase N`; a finished run, naming the close-out and `devflow discard --phase N`;
```
`crates/devflow-cli/src/commands.rs:1706-1709` now prints:
```rust
"phase {phase} finished (its Validate passed), and `start` runs only a new phase — refusing to start; nothing was written. To end it, close the phase out, then remove its run with `devflow cleanup`"
```
Trigger: `devflow start --phase N` over a finished state. Wrong result: the documented refusal names a verb that drops the finished run’s results; the code names `cleanup`. The change updated `OPERATIONS.md:521` and `:1274` but missed the command table row at line 40 (and line 41 still says a finished `resume` refusal names `devflow start`, which the current `resume_guards` text at `commands.rs:1723-1726` does not).

### 4. [should-fix] CONFIRMED — uncommitted or untracked worktree changes still report “covers the current code”

`crates/devflow-cli/src/review_cover.rs:70-88` compares only two commits:
```rust
"diff", "--quiet", "--no-ext-diff", newest, "HEAD", "--",
":(top)", ":(top,exclude).planning"
```
`review_cover.rs:98-105` then says:
```rust
" The newest external review note, on {}, covers the current code."
```
because `git diff <newest> HEAD` exits 0 regardless of the worktree. I reproduced this locally: a reviewed commit with a modified tracked file (`M a`) and an untracked file (`?? untracked`) still gives `git diff --quiet --no-ext-diff $A HEAD -- ':(top)' ':(top,exclude).planning'` exit 0.

Trigger: review note on HEAD, then edit `src/a.rs` without committing, or add an untracked source file, before the Validate gate opens over a `human_needed` report. Wrong result: the gate says the review note “covers the current code” although the worktree code differs from HEAD and from the reviewed tree. If the intent is strictly “code at HEAD” as stated in the requirement, the sentence wording is still wrong for the gate’s current worktree; either compare the worktree as well or say “HEAD” and tell the operator uncommitted changes are ignored.

### 5. [minor] CONFIRMED — shallow clones report “no commit on this branch has an external review note” instead of unknown

`crates/devflow-cli/src/review_cover.rs:61-69`
```rust
let (_, notes) = git(root, &["notes", &notes_arg, "list"], &[0])?;
...
let (_, commits) = git(root, &["rev-list", "HEAD"], &[0])?;
let Some(newest) = commits.lines().find(|commit| reviewed.contains(commit)) else {
    return Ok(ReviewCover::NoneOnBranch);
};
```
`review_cover.rs:107-110` turns that into:
```rust
" Warning: no commit on this branch has an external review note. A live proof collected now may have to be repeated..."
```
I reproduced this with `git clone --depth 1`: `git notes list` still contains the note on the reviewed ancestor commit (e.g. `5002…`), while `git rev-list HEAD` contains only the shallow boundary commit (`d750…`). `read_cover` therefore returns `NoneOnBranch`.

Trigger: shallow clone (or any history where the reviewed commit is outside the available `rev-list HEAD` set but still present in `git notes list`), including HEAD differing from the reviewed commit only in `.planning/`. Wrong result: the gate asserts there is no reviewed commit on the branch when there is one, and reports a warning rather than the required “unknown” read result; it never reports `Covered` even when code at HEAD matches the reviewed tree.

### 6. [minor] CONFIRMED — tests would pass with the warning hidden and do not cover `disagreement_over_human_needed`

`crates/devflow-cli/src/pipeline_outcomes.rs:10950-11025` reads `gate["context"]` from the stored gate file and asserts the warning string occurs once. It never passes the context through `render_gate_context(..., GATE_CONTEXT_DISPLAY_CHARS)` or checks the notify hook/banner, so it passes even though finding 1 makes the warning invisible at every normal display surface.

The same test only exercises `GsdStatus::HumanNeeded` (`contexts(5238, GsdStatus::HumanNeeded, ...)`); it never opens a `DisagreementOverHumanNeeded` gate with the notes ref. Dropping `GateKind::DisagreementOverHumanNeeded` from the new `matches!` at `pipeline_outcomes.rs:2317-2320` would leave all new and existing tests passing. There is also no test for a `state.worktree_path` evidence root, dirty/untracked worktree changes, shallow history, or `git diff`/`rev-list` failures (the unit test only covers a missing repository and a broken notes ref).

## Checked, no finding

- **Root directory**: both call sites use `evidence_root` (`pipeline_outcomes.rs:1647-1652`), which selects the run worktree when present and otherwise the project root. I verified locally that `for-each-ref`, `notes list`, and the `:(top)`/`:(top,exclude).planning` pathspecs work in a linked worktree and from a subdirectory.
- **Pathspec exclusion**: verified locally that top-level `.planning/` changes are excluded while nested `crates/x/.planning/` changes are included.
- **Environment scrubbing**: production calls use `devflow_core::git::git_command`, which removes `GIT_DIR`, `GIT_WORK_TREE`, `GIT_CONFIG_*`, `GIT_NAMESPACE`, and related redirecting variables; `--ref=refs/notes/external-review` overrides `GIT_NOTES_REF`.
- **Control flow / parsers**: `sentence` never returns `Result`; all git failures become a log line plus the “could not be read” sentence. No route or gate comparison reads this text (`approve_route` compares disclosed context only for `ReviewStep::Review` gates, not sign-off gates). Each gate context gets at most one appended sentence.
- **Locale**: only SHAs, exit codes, and `split_whitespace` tokens are read from git output; translated stderr is only logged, so locale cannot change the result.
- **Merges/commit order**: I checked `git rev-list HEAD` with date-skewed linear history and a two-parent merge; descendants still precede ancestors. Date-order across parallel merge parents can pick a different parent’s note as “newest”, but the subsequent tree comparison against HEAD remains conservative (I did not find a false “Covered” from this). Marking as SUSPECTED-only, not a separate finding.
