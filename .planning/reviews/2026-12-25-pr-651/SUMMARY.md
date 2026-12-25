# External review: PR #651 (remove the OpenCode and Hermes agents, #648)

Lens: challenge. Lanes: Antigravity (`agy`, gemini-4-neon-high, high effort) and DeepSeek (`pi`, deepseek-flash, thinking high). Both lanes returned in both rounds; none was dropped. Reviewers read a `git archive` snapshot and were told not to build or run tests.

## Round 1: `9396c42` (the whole PR, `ebaee06..9396c42`)

Neither lane found a defect in behaviour. Both confirmed by reading: the probe helper moved unchanged; `agent_result.rs` judges a remaining agent's capture no worse without the OpenCode detector and parser; every deleted test was specific to a removed agent; old event logs stay readable (read as untyped JSON); an old state file naming a removed agent fails to load and `start`/`resume` refuse it, with `discard` able to remove it.

| Finding | Lane | Verdict | Outcome |
|---|---|---|---|
| `DEPENDENCIES.md` and `scripts/install.sh` do not list pi although README points there for the full matrix | both | agree (checked the files) | fixed in `d4474e5` |
| The two rewired seccomp guard tests discard what `spawn_with_timeout` returns | agy (DeepSeek noted it as acceptable) | agree | fixed in `d4474e5`: setsid requires `Ok`; setpgid accepts `Ok` or `ProbeLeftLiveGroupMember`; 12 runs of both passed |
| `probe.rs` module doc says every capability check runs through the helper; pi's does not (#572) | both | agree | fixed in `d4474e5` |
| `config.rs` comment still names the `open-code` spelling | both | agree | fixed in `d4474e5` |
| `agents/mod.rs` test comment says "the other four refuse" | pi | agree | fixed in `d4474e5` |
| Stale `health()`/`capabilities()` wording in probe test comments | pi | agree | fixed in `d4474e5` and `0397b1a` |
| `agent-model.md` omits Antigravity and `probe.rs` | both | agree | fixed in `d4474e5` |
| `OPERATIONS.md` "Their registrations" after the subject became singular | both | agree | fixed in `d4474e5` |

## Round 2: `d4474e5` (the follow-up commit, `9396c42..d4474e5`)

Both lanes traced the stub scripts and `spawn_with_timeout` and found the two new assertions sound: the setsid one cannot fail on a correct build short of the pre-existing 2 s bound, and the setpgid one is neither too loose nor too strict. No defect in behaviour.

| Finding | Lane | Verdict | Outcome |
|---|---|---|---|
| Probe comments still say a capability probe runs through the helper ("health and capability probes run it", `PROBE_TIMEOUT` doc, `spawn_with_timeout` doc) | both | agree | fixed in `0397b1a` |
| "the drivers' `health()` call sites": only pi's | both | agree | fixed in `0397b1a` |
| `agent-model.md` intro says three agents while the table lists four | pi | agree | fixed in `0397b1a` (intro says Antigravity has a driver but is refused) |
| `agent-model.md` prompt-rendering line omits Antigravity | agy | agree (`antigravity.rs:41` calls `render_claude_style`) | fixed in `0397b1a` |
| `DEPENDENCIES.md` sample `doctor` output is in an older layout | pi | pre-existing, not from this PR | left |

## Not reviewed externally

`0397b1a` changes comments and two doc lines only (no non-comment Rust line changes). It answers round 2 and was not sent for a third round.

## Checks

- `cargo nextest run -p devflow-core --lib` at `0397b1a`: 1495 passed.
- Mutation control from the original change (guard not installed): both rewired tests fail on the elapsed-time bound.
- Not established by the reviewers: compilation and test results (they did not build).
