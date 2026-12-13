## Verdict per issue (before the findings)

- **#552**: closed for the two named cases (verified: run exits 1 and counts 1 item; both new tests fail on the pre-fix code and pass here). The *repair loop* is not closed — see C1.
- **#553**: holder + liveness half is genuinely fixed (test 4 fails without the guard, verified). The `kept_phases` half has **no test that fails without it** — see C2.
- **#554**: narrowed, not closed — see C4.
- **#555**: closed. `blocked_plans` now skips unpaired SUMMARYs before `read_summary`, the old test at `plan_snapshot.rs:931` still holds, and the new control (`:986`) genuinely pins the pairing (it demands `SummaryStatus` naming `92-02-SUMMARY.md`, which only happens if the pair matched). All 32 `plan_snapshot` tests pass.

Verified by building this snapshot in a scratch copy (`/tmp/buildchk`, snapshot untouched) and running: `cleanup_rules_e2e` (39/39), `gate_verb_line_e2e`+`discard_debris_e2e`+`closed_stdout_e2e`+`phase7_cli`+`cleanup_rules_e2e` (121/121), `verb_line` (9/9), `plan_snapshot` (32/32), plus three purpose-built probes.

## CONFIRMED

**1. (major) #552's failure is reported once, then the only record that names the item is destroyed, and the line names no verb that fixes it.**
`crates/devflow-cli/src/commands.rs:2140-2151` — the state removal runs regardless of `branch_removed`, so `PartlyRemoved` is returned *after* the state is gone. Reproduced: first `cleanup` exits 1 with stdout `removed worktree …/.worktrees/phase-203` + `removed run state …/.devflow/state-203.json`, stderr `keeping phase 203's branch feature/phase-203: it could not be deleted: …`; after releasing the ref lock a **second `cleanup` exits 0** with stdout `no worktrees to clean up` and the branch still on disk. `recorded_phases` is state files ∪ registry entries (`run_ownership.rs:80-96`) and a finished run deregisters (`pipeline_gate.rs:403`), so nothing will ever name that leftover branch again.
Doc contradiction, same defect: `OPERATIONS.md:60` — *"(when the worktree was already removed and its branch or run state then fails to go, **the rest is kept** and named, #552)"*. The rest is not kept: the state is removed in that very run (and when the *state* is the failure, its branch was already deleted at `commands.rs:2117`).
Fix shape: skip the state removal when `branch_removed` is false (keeping the run record so the next cleanup re-names and retries it), or name `devflow discard --phase N` on `commands.rs:2128-2130` and correct the "rest is kept" parenthetical.

**2. (minor) The #553 test named for `kept_phases` passes with `kept_phases` deleted.**
`crates/devflow-cli/tests/cleanup_rules_e2e.rs:835-854`. Mutation: removing `kept.contains(&phase) ||` at `run_ownership.rs:116` leaves this test **green** (its premise line `devflow stop --phase 105` is also produced by the sweep's own `LivenessKeep::Live` branch at `run_ownership.rs:135-137`). Mutation 2: replacing the guard with `|_phase| Ok(())` also leaves it green (via `kept`). So the mechanism (`commands.rs:1777-1784`) can only be killed by removing *both*, and the set's only unique effect — skipping a phase the pass marked `Unsettled` with no state file left — is untested. The test also never asserts exit 0, so `OPERATIONS.md:60`'s *"keeping it does not make the exit non-zero (#497)"* is unpinned.

**3. (minor) The sweep now writes `.devflow/`, `.holder-NN` and `.state-NN.lock` where the fixture had none — silently.**
`commands.rs:1867-1872` → `claim_foreground_holder` (`commands.rs:6733-6756`) → `liveness::claim_phase_holder` → `ensure_devflow_dir` + a file `liveness.rs:299-321` says *"is never removed, replaced or `unlock()`ed"*, plus the state write lock. Probed with a registry-only merged phase: `after: [".gitignore", ".holder-201", ".state-201.lock"]`; pre-fix the sweep created nothing. `OPERATIONS.md:60` only says holders *"are never removed"* — it never says the unattended sweeper now creates them (and creates `.devflow/` itself in a repo that had none).

**4. (minor) #554's residual window still yields the old "no registered waiter" exit 1.** Order in the ask server: `registration.finish()` (`ask_server.rs:1219`) → `Gates::close_if_current` (`:1221`), whose close does `remove_durably(claim_path)` (`gates.rs:1378`) → `emit_question_answered` (`:1227`, durable append at `:1623-1633`). Between the close and the appended event, all three probes in `verb_line.rs:119-124` are false, so the verb still prints `no_waiter_line` and exits 1 for an answer the server took. Second narrowing: `resolved` (`verb_line.rs:131-139`) only inspects the phase's **last** `question_answered` (`events.rs:271-289`), so any later question answered first hides this one. Not reproduced; the window is now ~one fsync wide instead of unbounded.

**5. (minor) The sweep's "judged again under the guard" claim does not cover checkouts.**
`run_ownership.rs:114` binds `checkouts` once; the closure at `:120-127` reuses it in *both* the pre-guard (`:130`) and post-guard (`:145`) check, although the guard can block up to `UNIT_STOP_WAIT` (15 s) inside `cleanup_liveness`. Comment at `:128-129` — *"judged again under it, so nothing that changed in between is deleted"* — is false for the checkout predicate. Effect is not data loss (`git branch -D` refuses a checked-out branch) but a spurious `failed += 1` → exit 1 for a branch that was fine.

**6. (minor) `same_path` in `remove_run_state_with_worktree` is applied after the worktree is gone, so it degenerates to the textual compare it replaces.**
`commands.rs:2296-2306` with comment *"#552: the worktree was matched by canonical path, so the state is too"*, against `same_path` = canonicalize-or-use-as-written (`run_ownership.rs:161-166`). By the time this runs the worktree was removed at `commands.rs:2105`, so `canonicalize` fails on **both** sides and the comparison is the old `recorded != removed`. Where the recorded path differs textually (symlinked or non-canonical root) but `recorded_worktree_phase` matched it, the state is "deliberately kept" → returns `true` → `Removed` → exit 0, state file left naming a worktree that no longer exists. Reachability not reproduced (the fixtures canonicalize the root).

**7. (minor) Test 2's premise assertion is weaker than its label.** `cleanup_rules_e2e.rs:815-819`: `case.tip_of(&case.branch()).is_some()` under *"premise: the held ref lock keeps the branch"* proves only that the branch exists afterwards; unlike test 1 (`:783-790`, which compares the tip), it does not show the lock is what blocked the delete.

## SUSPECTED

**S1. (minor) `kept_phases` suppresses the sweep with no line at all when no state file remains.** A phase reached by `state_temp_phases` whose temp removal fails returns `Unsettled` (`commands.rs:2010-2013`); its merged branch is then neither deleted nor mentioned, and only the temp line is printed. Same shape for any `Unsettled` outcome with no state file. Not reproduced; doc-compatible ("that the pass did not keep") but the branch is silently dropped.

**S2. (minor) Contradictory output on a sweep-only failure.** `commands.rs:1855` prints `no worktrees to clean up` on stdout, then the sweep fails and the process exits 1 (observed in the test-2 fixture). A caller reading stdout gets a clean bill of health; only stderr and the exit code disagree.

**S3. (minor) Cost only:** each answered question now reads the phase's whole `events.jsonl` twice (`verb_line.rs:133-137`).

**Checked, no finding:** no lock-ordering change or deadlock on the holder/state-write axis — the sweep reuses `claim_foreground_holder`, whose holder→state-write order (`commands.rs:6737-6755`) is the order `cleanup_phase` already used (`:1941-1952`), and `stop`'s deliberate bypass (`commands.rs:6619-6621`) is untouched. No stdout→stderr regression: the moved lines (`commands.rs:2128`, `:2317`; `run_ownership.rs:151`) are not pinned by any doc or test, and `OPERATIONS.md:529-535` already specifies cleanup's keep lines go to stderr.
