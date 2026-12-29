---
phase: 56-devflow-init-and-run-chaining
reviewed: 2026-12-29T18:50:01Z
depth: deep
diff_base: 3f120f76cee3f2f7fb56701905e5fa58a896ed03
head: 26f5c44ed451bc5a39f2a8fca757a1e9a8d3af50
files_reviewed: 20
files_reviewed_list:
  - CHANGELOG.md
  - OPERATIONS.md
  - crates/devflow-cli/src/commands.rs
  - crates/devflow-cli/src/init.rs
  - crates/devflow-cli/src/pipeline_gate.rs
  - crates/devflow-cli/src/pipeline_launch.rs
  - crates/devflow-cli/src/pipeline_outcomes.rs
  - crates/devflow-cli/src/preflight.rs
  - crates/devflow-cli/src/run_ownership.rs
  - crates/devflow-cli/src/setup.rs
  - crates/devflow-cli/tests/bare_revision_scan.rs
  - crates/devflow-cli/tests/discard_debris_e2e.rs
  - crates/devflow-cli/tests/init_e2e.rs
  - crates/devflow-cli/tests/start_refusals_e2e.rs
  - crates/devflow-cli/tests/supervisor_e2e.rs
  - crates/devflow-core/src/agent_result.rs
  - crates/devflow-core/src/git.rs
  - crates/devflow-core/src/monitor.rs
  - docs/guides/quickstart.md
  - docs/guides/unattended-mode.md
findings:
  critical: 0
  warning: 5
  info: 1
  total: 6
  necessity: 0
status: issues_found
---

# Phase 56: Code Review Report

**Reviewed:** 2026-12-29T18:50:01Z
**Depth:** deep
**Files Reviewed:** 20 (the changes in `3f120f7..26f5c44`, their callers and the code they call)
**Status:** issues_found

This is an incremental pass over the fixes made after the first review and after the two external reviews (#658, #659).
The first pass is in `56-REVIEW.pass-1.md`. Ids go on from it (WR-82, IN-89).

## Narrative Findings (AI reviewer)

## Summary

No Critical. All five Warnings come from the fixes themselves, or are cases that a fix left out. Two matter most:

- **WR-83:** the new advice to move `devflow.toml` aside also moves away the setting that names the base. Whoever follows
  it to the end gets a `devflow start` that forks from `develop` instead, with no note.
- **WR-85:** `devflow start` now creates tags in the operator's repository, which it did not do before.

Each Warning was reproduced in a throwaway repository with `target/debug/devflow` (4.0.0-alpha.4, `5bf7fb7`, clean),
git's own configuration in a scratch HOME. `git diff 5bf7fb7..HEAD` over the crates is empty, so that build has HEAD's
code. No necessity finding.

## Warnings

### WR-83: the "move `devflow.toml` out" advice drops the configured base, and the next `devflow start` forks from `develop` in silence

**Classification:** WARNING
**File:** `crates/devflow-cli/src/setup.rs:366-381` (`settings_aside`), with `crates/devflow-cli/src/preflight.rs:863` and
`:915` (the closing "then re-run `devflow start`"), `crates/devflow-cli/src/setup.rs:647`
**Issue:** The file the operator is told to move away can be the one that names the base. When the base's own
`devflow.toml` has no `base_branch`, the steps as printed end on the default `develop`. The only hint is "what you still
want of its settings you can take over afterwards", and the last printed step is to run `start` again.

Reproduced: `develop` and `trunk` both have the planning files, an ignored `devflow.toml` holds `base_branch = "trunk"`,
`trunk` is checked out, and `origin/trunk` has a new commit that adds a `devflow.toml` with only `capture_retention = 7`.

1. `devflow start --phase 7` refuses `trunk` as behind: move `devflow.toml` out, run
   `git -C . merge --ff-only refs/remotes/origin/trunk`, "then re-run `devflow start`".
2. After those steps, `devflow start --phase 7 --mode auto --dry-run` passes against `develop`. It prints no note about
   the base, because `develop` by default gets none.
3. `devflow init` then says to add `base_branch = "develop"` to the tracked file and commit it, which would make the
   wrong base permanent on `trunk`.

A real run would do its work from the wrong branch and be measured against it. The tests for this advice
(`no_command_of_start_replaces_an_untracked_devflow_toml`, `no_command_of_init_or_doctor_replaces_an_untracked_devflow_toml`)
only use `develop` as the base, so they cannot see it.
**Fix:** When the file to move is what names the base and that base is not `develop`, keep the name in the command to run
again, and say why:

```rust
// stale_base_message / diverged_base_message, with the base's source passed in
let again = if aside.is_some() && source == StartBaseSource::File {
    format!("devflow start --base {}", shell_word(base))
} else {
    "devflow start".to_string()
};
```

Do the same for `again` in `init` (`devflow init --base <base>`, which then asks for the right line). Add a row with a
base other than `develop` to both tests, and assert which base the re-run uses.

### WR-84: `init` still names a merge from `main` that cannot bring the planning files, and following it loops

**Classification:** WARNING
**File:** `crates/devflow-cli/src/init.rs:782-787`
**Issue:** Finding 2 of #659 was that a `develop` which deleted the planning files keeps them deleted through a merge.
The fix covers only `origin/develop` (`merge_for_planning_files`). The branch for "only `main` has it" names
`git merge refs/heads/main` without any check, although the doc comment of `no_base` says "A merge is one only when it is
sure to bring the files" (`init.rs:730-731`).

Reproduced: `main` has `.planning/config.json`, and `develop` was forked from it and removed `.planning/`. `init` says
"To bring the planning files to `develop`, you can run `git merge refs/heads/main`. Then run `devflow init`." Git answers
"Already up to date.", and `init` prints the same refusal again. With one more commit on `main` the merge does something,
and the files are still absent.
**Fix:** Name the merge only when `develop` has no commit that `main` lacks, as the origin case does. Otherwise use the
text that case already has:

```rust
} else if is_here {
    let (develop, main) = (Revision::local_branch(DEVELOP), Revision::local_branch(MAIN));
    let own = setup::git_read(root, &["rev-list", "--count", &main.range_to(&develop)]);
    let brings = own.is_ok_and(|count| count.trim_ascii() == b"0");
    // brings: the merge, as now. Otherwise: bring the files over by hand and commit them on `develop`.
}
```

A `develop` with commits of its own that never had the files would lose a merge that works. To keep it, ask instead
whether the merge base of the two has the file: the deletion case is exactly the one where it does. Add the "deleted" case
to `a_develop_without_planning_files_is_named`.

### WR-85: `devflow start` now creates tags in the operator's repository

**Classification:** WARNING
**File:** `crates/devflow-cli/src/preflight.rs:563-565` (`fetch_within`); the claim at `:515`
**Issue:** The fetch got a destination in ec2504c (`+refs/heads/<base>:refs/remotes/origin/<base>`). Git follows tags on
its own when a refspec has a destination, and did not for the old form without one. So `start` now creates every tag at
origin that points into the fetched history. The doc comment still says "The fetch updates ONLY the remote-tracking ref",
and the changelog entry names only `origin/<base>`. A tag the operator deleted locally comes back, and tags are written
even when `start` then refuses.

Reproduced with the binary: a clone with no tags, and an origin with one new commit and the tags `old` and `v9`. After a
`devflow start` that refused the base as behind, the clone has `old` and `v9`. With git alone, the old form created no
tag and the new form did. Control: the new form with `--no-tags` moves `origin/develop` and creates none.
**Fix:**

```rust
.args(["fetch", "--quiet", "--no-tags", ORIGIN])
```

In `a_moved_base_is_seen_when_the_fetch_refspec_leaves_it_out`, add a tag at the remote and assert that the clone has no
tag afterwards.

### WR-86: only `start` knows that `origin/<base>` can be a symbolic ref; `init` and `doctor` name a merge of a local branch as origin's

**Classification:** WARNING
**File:** `crates/devflow-cli/src/setup.rs:544-558` (`standing_to_origin`), used at `setup.rs:641`, `:912`,
`init.rs:845`, `init.rs:1137`; the check they lack is `preflight.rs:607` (`tracking_ref_kind`)
**Issue:** c9ceff0 made `start` stop comparing when `refs/remotes/origin/<base>` is a symbolic ref, because "it then holds
another ref's commit and not origin's". `init` and `doctor` still compare with it and advise from the result.

Reproduced: `refs/remotes/origin/develop` points to `refs/heads/side`, which has one unpushed commit.

- `init`: "First, run `git merge --ff-only refs/remotes/origin/develop`, because the last fetched `origin/develop` has 1
  commit(s) that `develop` lacks."
- `doctor`: the same repair, and "`devflow start` refuses the base as behind", which is not so: `start` warns and goes on.

Following it fast-forwards `develop` to the unpushed commit of `side`, which origin never had. The setup is rare, but it
is the one #659 finding 3 was fixed for, and `setup.rs` opens by saying that the three commands never judge one project
differently.
**Fix:** Ask `tracking_ref_kind` in `standing_to_origin`, and return an `Err` for `PointsTo` that names the
`git symbolic-ref -d` command `start` prints. `doctor` then shows a warning, and `init` refuses before its commit. Do not
return `Ok(None)`: `init` would read that as nothing to merge. `branch_from_origin` needs the same question before it
offers `git branch <base> refs/remotes/origin/<base>`.

### WR-87: "fetch the branch first" does not work in the single-branch clone it is meant for

**Classification:** WARNING
**File:** `crates/devflow-cli/src/commands.rs:181-184`
**Issue:** For a named base with no local branch and no `origin/<base>`, `start` says "Name a local branch, or fetch the
branch first when origin has it, and re-run." In a normal clone `origin/<base>` is there after any fetch. The clone that
lands here although origin has the branch is mostly one whose refspec leaves it out. There, `git fetch origin <base>`
writes only `FETCH_HEAD`, and `start` prints the same refusal again.

Reproduced with `git clone --single-branch` and `--base there`: refusal, `git fetch origin there` succeeds, the identical
refusal. `init --base there` does not mention a fetch at all.
**Fix:** Name the fetch with its destination, as the stale-base text already does, only when `validate_base_branch`
accepts the name and it is not `HEAD`:

```rust
let refspec = shell_word(&format!("+{}:{}", Revision::local_branch(base), Revision::origin_branch(base)));
format!("If origin has it, run `git fetch origin {refspec}` and re-run, which then names the command that makes it.")
```

`a_named_base_that_origin_lacks_gets_no_command_that_fails` asserts that no git command is printed here, so either change
that assertion or say in words that a plain fetch is not enough in such a clone.

## Info

### IN-90: a new test took the doc comment of the test below it

**Classification:** INFO
**File:** `crates/devflow-cli/src/pipeline_outcomes.rs:18198-18201`, `:18233`
**Issue:** `the_exact_read_names_paths_as_git_has_them` was inserted between a doc comment and its test. The comment
"Control: a lock left by an interrupted GSD process still blocks a pass and is named" now describes the new test, and
`read_tree_still_reports_a_left_over_gsd_lock` has none.
**Fix:** Move the two comment lines down to line 18233, and give the new test its own: that `exact_tree_entries` returns
unquoted paths, and of a rename only the new one.

## Coverage

**Checked, no finding**

- `exact_tree_entries`: the `-z` parse, the second field of a rename or copy, and names with spaces, quotes and newlines.
- `ignored_paths` and `missing_in_scratch`: literal paths, nested files, and directories asked as directories.
- `--no-overwrite-ignore` on the fork and on the undo, and `undo_checkout_start` deciding by where `HEAD` is.
- `replace_settings`, which compares the file right before the rename.
- The `stage` in `workflow_finished`, `workflow_aborted` and `resume_launch_failed`, against its readers in `wait.rs` and
  `history_view.rs`.
- The note about a deleted base in the idle-timeout record and in the verdict.
- `switches_by_name`: a branch named `HEAD` made with `git update-ref` can be switched to, so `@` is the only exception
  among the names tried.
- `discard`'s refusal for each place the base can be checked out.
- The four docs files against the behaviour of `init` and `start`, apart from the points above.

**Read in part:** `init_e2e.rs` (the tests for the choice of base, the merges and `devflow.toml`; not the other changed
ones), and the unit tests of `setup.rs`. The changed unit and property tests in `init.rs` were not read.

**Not run:** the test suite, clippy and `scripts/check.sh`. No run was launched; `start` was only taken to a refusal or
used with `--dry-run`.

---

_Reviewed: 2026-12-29T18:50:01Z_
_Reviewer: Claude (gsd-code-reviewer)_
_Depth: deep_
