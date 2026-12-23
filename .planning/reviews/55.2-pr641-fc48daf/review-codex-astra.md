**Do not merge.** I found one upgrade path that bypasses recalibration and two incorrect operator-facing messages.

### [MAJOR] An old ask server can erase two new misses — `crates/devflow-core/src/recalibration.rs:119–135`

```rust
let (cutover, _) = asks().find(|(_, scored)| scored.get("impact_threshold").is_some())?;
```

```rust
let says_nothing = unscored && (option.is_none() || pre_check.is_none());
```

```rust
last_changed.map(|(position, _)| after(position)),
```

1. Upgrade a project with an approved `escalate_all` record, leaving an existing ask server running.
2. The new binary records two test misses at the default thresholds.
3. Before the next new ask, the old server scores a question under its approved calibration. It records a pre-check score and null thresholds.
4. The new binary receives another routine, high-confidence question.

The old event counts as a threshold change. Both misses disappear from the trigger window, and Jev can decide the next question without recalibration.

No operator configuration edit, damaged file or concurrent request is required. This differs from the deferred threshold-edit race. The legacy regression test places legacy evidence before cutover, so it misses this ordering.

**Evidence:** Traced both versions through the diff and evaluated the window predicate separately. The miss count changed from two to zero. Keeping the legacy event but restoring the default thresholds retained both misses.

**Likelihood:** Plausible during an upgrade with overlapping phases and an existing approved calibration. This violates D-01, D-07 and D-08.

### [MINOR] The twentieth answer can falsely announce that Jev resumed — `crates/devflow-cli/src/commands.rs:4875–4879`

```rust
config.shadow_scoring.is_none()
    && config.threshold.is_some()
    && config.pre_check_threshold.is_some()
    && config.impact_threshold.is_some()
```

Leave the twentieth recalibration question open, set `enabled = false` in `devflow.toml`, then answer it.

The disabled configuration retains its default thresholds. `verb_line.rs:310–312` therefore announces:

> your answer ended recalibration and Jev resumed (its agreement table is in `devflow status`)

Jev is disabled, and `commands.rs:4796–4802` suppresses the promised table.

**Evidence:** Traced. The same predicate also reports resumption with `timeout_secs = 1`, although the documented budget makes every impact call impossible.

**Likelihood:** Occasional when adjusting settings during recalibration.

### [MINOR] A valid option ID produces a false gate explanation — `crates/devflow-cli/src/commands.rs:7280–7283`

```rust
"it could not be sent to Jev (an empty question or option label once the \
 recommendation is removed)"
```

Ask `Which implementation?` with options `recommended` / `Use SQLite` and `alternative` / `Use Postgres`.

Both labels and the question remain intact. `auto_answer.rs:1045–1048` rejects the first option's **ID** because it contains `recommend`. The gate incorrectly blames an empty question or label.

`recalibration_e2e.rs:851–859` actually exercises this distinction and asserts the incorrect explanation.

**Evidence:** Traced. **Likelihood:** Occasional with descriptive option IDs. Violates D-17's requirement to explain why Jev was never reached.

I reviewed the full diff in sections, the PR description, commit list, decisions and previous dispositions, and traced configuration, upgrade, gate, history, public API and regression-test paths. No Rust tests were run or files modified. The reported CI, semver and live-model results remain independently unverified.

VERDICT: do not merge
