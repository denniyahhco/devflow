---
phase: 55
reviewed: 2026-12-15
lens: challenge
lanes: codex (gpt-6.2-sol, high), Antigravity (gemini-4-neon-high, high)
target: 55-01..55-12 PLAN.md at 0a34eff
raw: .planning/reviews/2026-12-15-phase-55-plans/
---

# Phase 55 plan review (challenge lens)

Both lanes returned a full review (exit 0). The snapshot was unchanged afterwards. Items marked **verified** were
checked against source by the orchestrating session; the rest are the reviewers' citations, not re-checked.
Both lanes confirm: every plan's `wave` matches its `depends_on` DAG level, no new `DEVFLOW_*` read or `Command`
variant, devflow-core additions are additive, `lint-plan-bashisms.sh` passes on all 12 plans.

## Must fix

1. **Wave gates break on tests owned by later waves.**
   - 55-01 stops writing `state.fallback_agent`, but `fallback_agent_config.rs:268`
     (`config_key_alone_is_persisted_in_the_run_state`) asserts `saved["fallback_agent"] == "codex"` and is only updated
     in 55-05 (wave 2); 55-VALIDATION.md runs that suite after every wave. **Verified.** (both lanes)
   - 55-06 appends the handoff block to every handoff prompt; `pipeline_launch.rs` ~9895/9907
     (`a_code_failover_during_a_gaps_only_pass_replays_gaps_only`) asserts the exact argv and is updated only in 55-08.
     (Antigravity)
   Fix: each plan updates the existing tests its change breaks, in the same plan.
2. **55-05 renames `print_fallback_notice_to` but `pipeline_launch.rs:28` imports it**, and 55-05 does not list
   `pipeline_launch.rs` (55-06 owns it in the same wave). Also unlisted and broken by the new notice text:
   `tests/wait_e2e.rs:954` (no plan lists `wait_e2e.rs`), and `commands.rs` tests
   `start_persists_the_fallback_agent_in_the_run_state` and `a_fallback_dry_run_keeps_its_notices_on_stdout`.
   **Verified** (import, wait_e2e). (Antigravity)
3. **55-07: `archive_first_denial_event` takes `stage: Stage` but is called with `spec.stage`, which is
   `Option<Stage>`** (`monitor.rs:1360`). Say what happens on `None`. **Verified.** (Antigravity)
4. **55-07 swaps `v3_rate_limit_event` onto the phase 44 line and claims every caller still passes**, but
   `agent_result.rs:5660` expects `rate limited until 1785645600` and `:5681/5684` match the literal
   `"resetsAt":1785645600,`. Derive the expected reset from the fixture; drop the field through parsed JSON.
   **Verified.** (both lanes)
5. **55-07 archive dedup is cross-capture, not per capture (D-13).** A skip when *any* archived name ends in
   `-{key}.json` means two captures with the same UUID-less denial produce one archive. The pruning-survival test can
   pass with the archive misplaced or with pruning disabled (codex ran `prune_history` in scratch): assert the old
   capture is actually pruned while both archives survive. (codex)
6. **55-11 routes on utilization at every `resume` without `--agent`, including same-stage resumes** (after `stop`, a
   crash, a failure or rate-limit gate, or `resume --reviews`), against D-08 "never mid-stage" and the plan's own
   must-have (55-11:24 vs :167). Gate the check on the resume actually entering the next stage. (both lanes)
7. **55-11 resume can advance and then refuse:** `hand_off_agent` re-runs preflight after the advance commit, so a member
   that passes the first check and fails the second leaves the run advanced with no launch. Test a member that
   refuses only on the second call. (codex)
8. **55-11 Task 2's gate tells the operator to run a command Task 3 refuses.** `handle_utilization_exhausted` prints
   `devflow resume --phase N{agent}`, and `{agent}` renders empty for claude (`pipeline_outcomes.rs` ~158), so the
   operator gets `devflow resume --phase N`, which Task 3 refuses. Print `--agent <agent>` explicitly. Also: approving
   that gate archives the prior capture under the new stage's label, and the resume notice after a re-arming handoff
   prints the CLI list instead of `state.fallback_agents`. (Antigravity)
9. **55-02 torn-line tee can deadlock:** the plan holds both locks around `tee_to_capture`, which takes the capture
   mutex itself; the existing close uses a deadline-bounded `try_lock`. Pass the held guard; add a control that holds
   the capture lock past the deadline. Also clear `pending` on every completed line, not only lines the filter keeps.
   (codex; filter point Antigravity)
10. **Codex quota classification (D-07b) is narrower than the research.** 55-03 matches the two "hit your usage limit"
    prefixes and the "Quota exceeded" sentence, but not "Your workspace is out of credits." (55-RESEARCH.md:442), which
    still falls to `Failed`. **Verified** (no "out of credits" in 55-03). Antigravity also notes no HTTP 429 /
    "Too Many Requests" form and a missing `!retry.is_empty()` guard. The 55-08 two-hop stub uses "Try again later.",
    so it never exercises a Codex local-time reset. (both lanes)
11. **55-03 Task 2 (#272) leaves the nested `json_find_key(.., "retry_after")` lookup "unchanged (reason text only)"**,
    but that text feeds `parse_reset_time` → `gate.not_before` → the auto-relaunch timer (`pipeline_outcomes.rs`
    ~86-117), so it does decide behaviour. (Antigravity)

## Should fix

- 55-04 Task 2 tells devflow-core tests to use `agent_program`, which lives in devflow-cli `preflight.rs:84`.
- 55-08: the gate's `not_before` is reset + 60 s (`RATE_LIMIT_RELAUNCH_MARGIN_SECS`), not the reset; the literal
  substitution into "rate limited with no usable fallback;" produces broken text, and with every member refused and no
  hop, `fallback_spent` is empty so the gate still says "no usable fallback"; `fallback_spent == [Claude, Codex]` with
  `state.agent == Codex` is an impossible state; the e2e pi stub needs `pi auth check --json` to return
  `{"status":"ready"}` (PiDriver::health), not a `devflow_ask` file.
- 55-09: read `resetsAt` as a number (`as_f64`), since floats occur (`reset_time.rs` ~290); `as_i64` alone treats a
  float as absent and the window never expires.
- 55-12: the stale-wording doc test checks 5 literals and misses Code-only text at OPERATIONS.md ~872/875/880/888 and
  docs/guides/unattended-mode.md:95.
- 55-07 tells callers to use `capture_rate_limit_denial`, which is `pub(crate)`.
- 55-11 and 55-RESEARCH.md date the operator's Q2 confirmation 2026-12-14; it was answered 2026-12-15.

## Unverified (both lanes)

- The installed `codex-cli 0.177.4` quota payload may differ from upstream 71f031f (RESEARCH A1).
- Whether `cargo semver-checks --release-type minor` accepts the new `#[deprecated]` attributes (RESEARCH A2).
- A real Claude `rejected` event's shape: none exists in local captures.

## Operator-directed addition (2026-12-15)

The operator asked for D-19 to be planned rather than left to the diff review and close-out. The replan adds it:

12. **D-19 has no plan (#433, #434).** Add plan coverage for both:
    - **#433:** once every Code plan has landed, time `cargo mutants --in-diff <phase.diff> -p devflow-core -p devflow`
      once on this phase's diff (base `workspace/denniyahh` at 997aa31 to the final Code commit). Record the wall
      time and the surviving mutants on changed lines in a phase document that the Tier A diff review reads. On this
      host the bash-command guard refuses `cargo mutants`: run it through `mac-run` (or `AGENTS_LOCAL_HEAVY=1`
      with a stated reason when `ssh mac` is unreachable). Whether it runs on every Tier A review is the operator's
      call after the timing; the plan records the number, it does not decide.
    - **#434:** 55-VALIDATION.md (at bd4270f) has no "Before Code" section. If the replanned VALIDATION.md still has
      none, remove the launch guard (`BEFORE_CODE_HEADING`, `_before_code_variables`, the refusal text "this
      devflow launch leaves unset what the phase's VALIDATION.md says to set before Code") and its tests from
      `~/.config/agents/hooks/bash-command-guard.py` (`~/.claude/hooks/bash-command-guard.py` is a symlink to it).
      That file is outside this repo, so there is nothing to commit for it here: the plan states that, runs the hook's
      own tests, and comments on #434 with the result.

## Operator-directed amendment (2026-12-15, after reviewing 55-13 at 413c3ed)

13. **Move #433 out of Code; keep #434 in 55-13.** Reviewing 55-13 found its #433 path cannot measure anything:
    - The unmutated baseline cannot pass natively on macOS: `devflow-core` reads `/proc/self/stat` with no target
      gate (`monitor.rs:5942`), so cargo-mutants exits 4 and tests nothing. **Verified** (source).
    - The Mac's pinned toolchain has no `cargo`: a trial `mac-run cargo mutants --list` failed with
      `'cargo' is not installed for the toolchain '1.97.1-x86_64-apple-darwin'`. **Verified** (run 2026-12-15).
    - Every outcome but `measured` fails the plan's gates on purpose, so a measurement that cannot run would stop Code
      and could surface as a Validate gap.
    - Task 1 step 3 ("stop and report" on a failed listing) sets no status and can skip Task 2.

    Operator rule (2026-12-15, now in `~/.config/agents/OPERATIONS.md`): tests run on the Mac go inside a Linux
    container (the project's pinned image), natively on macOS only when the test is about macOS compatibility.

    Fix: 55-13 keeps only #434 (Task 2 as written, with the operator's `push-and-pr` answer). #433 returns to where
    CONTEXT D-19 put it: the diff review after Code, run in a Linux container on the Mac, not a plan task. Record that
    hand-off in 55-RUN-NOTES.md and in VALIDATION.md, and drop the 55-MUTANTS.md artifact, the tracer, the timed run
    and their waivers from the plan set.
