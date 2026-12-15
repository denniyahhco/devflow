# Phase 55: Failover Generalized - Pattern Map

**Mapped:** 2026-12-14
**HEAD:** `1a6b6d8` (no `crates/`, docs or README change since research's `997aa31`; `git log 997aa31..HEAD -- crates docs OPERATIONS.md README.md` is empty, so RESEARCH.md's line numbers still hold and are re-read below)
**Files analyzed:** 22 (17 source/test files modified, 1 fixture directory new, 4 docs)
**Analogs found:** 22 / 22 (every file is a modification of an existing mechanism; the analog is usually the same file's nearest precedent)

All analog paths below are git-tracked source (checked with `git ls-files`); none is a gitignored mirror.

## File Classification

| New/Modified File | Role | Data Flow | Closest Analog | Match Quality |
|-------------------|------|-----------|----------------|---------------|
| `crates/devflow-core/src/state.rs` | model (persisted run state) | CRUD (serde state file) | same file: `fallback_agent`/`fallback_consumed`/`rate_limit_auto_relaunch_used` (296-319), `relaunch_note` (361-370) | exact |
| `crates/devflow-core/src/config.rs` | config (fail-hard key reader) | file-I/O, transform | same file: `FallbackAgentKey` + `fallback_agent_to` (479-554); `probability_value` (1005-1013); `LEGACY_AUTO_ANSWER_TABLE`/`RENAMED_TABLE_NOTE` (556-562) | exact |
| `crates/devflow-core/src/agent_result.rs` (Codex quota, D-07b) | utility (classifier) | transform | same file: `parse_codex_event_result` `turn.failed` branch (732-765), `detect_codex_rate_limit` retry extraction (273-327), `rate_limited_result` (2605-2616) | exact |
| `crates/devflow-core/src/agent_result.rs` (utilization reader, FAIL-02) | utility (pure reader) | transform | `rate_limit_event_denial` (1461-1490), `is_top_level` (1205-1210), `capture_rate_limit_denial` (2389-2394) | exact |
| `crates/devflow-core/src/agent_result.rs` (denial archive, FAIL-05) | utility | file-I/O | `history_dir` (3443-3447), `prune_history` (3693-3731, to stay out of), `write_ask_registration` temp+rename (`pipeline_launch.rs:278-295`) | role-match |
| `crates/devflow-core/src/agent_result.rs` (#272, #274) | utility | transform | `detect_claude_rate_limit` (251-271); `capture_shows_rate_limit_denial` (2349-2355); `#[deprecated]` precedent `agent.rs:507`, `monitor.rs:165` | exact |
| `crates/devflow-core/src/monitor.rs` (FAIL-04 + archive call) | service (stream supervisor) | streaming | same file: reader thread (1030-1080), `join_within`/`close_shared_capture` (751-815), `finish_stream_threads` (821-847), `run_stage` tail (1524-1551), `fire_idle_timeout` denial branch (1750-1760) | exact |
| `crates/devflow-core/src/prompt.rs` | utility (prompt text) | transform | `override_block` + `OVERRIDE_INTRODUCTION` (338-347), `note_block` (326-333) | exact |
| `crates/devflow-core/src/agents/mod.rs` | utility (shared bounded probe) | request-response (subprocess) | `opencode.rs::spawn_with_timeout` (377-…) + `PROBE_TIMEOUT` (117) | exact (move) |
| `crates/devflow-core/src/agents/opencode.rs` | driver | request-response | itself (callers at 91, 598) | exact |
| `crates/devflow-core/src/agents/pi.rs` | driver (health) | request-response | `opencode.rs` `health` (88-100) | exact |
| `crates/devflow-core/src/agents/hermes.rs` | driver (health) | request-response | `opencode.rs` `health` (88-100) | exact |
| `crates/devflow-core/src/doc_check.rs` | test (doc gate) | batch | same file: `FALLBACK_ROW_FRAGMENTS`/`FAILOVER_EVENT_FRAGMENTS`/`FALLBACK_GUIDE_FRAGMENTS` (858-880), test at 891 | exact |
| `crates/devflow-core/tests/fixtures/rate-limit-events/*.jsonl` (new) | test fixture | file-I/O | `crates/devflow-core/tests/fixtures/idle-replay/*.jsonl` loaded via `include_str!` (`monitor/idle_budget/replay.rs:27, 331`) | exact |
| `crates/devflow-cli/src/main.rs` | route (clap CLI) | request-response | same file: `Start.fallback_agent` (125-139), `Resume.fallback_agent` (225-237); repeatable-arg precedent `Score.projects: Vec<…>` (196-201) | exact |
| `crates/devflow-cli/src/commands.rs` | controller (`start`, `status`) | request-response | same file: `FallbackSource` (338-344), fallback resolution in `start` (380-416), `fallback_line` (3841-3851) | exact |
| `crates/devflow-cli/src/preflight.rs` | middleware (launch checks) | request-response | same file: `validate_fallback_reason` (944-959), `validate_fallback_agent[_from_config]` (962-983), `print_fallback_notice_to` (992-1001) | exact |
| `crates/devflow-cli/src/pipeline_launch.rs` | controller (runner, handoff, resume) | event-driven | same file: `failover_target` (2112-2116), `HandoffReason` (2121-2134), `hand_off_agent` (2193-2248), `handoff_refusal` (2255-2276), `fail_over_on_rate_limit` (2341-2398), `resume_loaded` (2923-3117), `refuse_recorded_canary_for_resume` (3212-3231), `refuse_fallback_for_resume` (3241-3262), RateLimited dispatch (3513-3529), `prepare_stage_launch` (138-223) | exact |
| `crates/devflow-cli/src/pipeline_gate.rs` | controller (stage boundaries) | event-driven | same file: `transition` (206-302), `enter_stage` (307-343), `loop_back_to_code` (538-562), `prepare_loop_back_to_code` render (655-663) | exact |
| `crates/devflow-cli/src/pipeline_outcomes.rs` | controller (gate builder) | request-response | same file: `handle_rate_limited_outcome` (110-131), `rate_limit_gate_context` (153-198), `other_agent_for_resume` (205-212) | exact |
| `crates/devflow-cli/tests/failover_e2e.rs` | test (e2e) | event-driven | same file: `a_rate_limited_claude_run_hands_off_to_codex_and_completes_code` (683-767), stub consts (36-160) | exact |
| `crates/devflow-cli/tests/fallback_agent_config.rs` | test (CLI boundary) | request-response | same file: `fallback_flag_wins_over_the_config_key` (177-207) | exact |
| `OPERATIONS.md`, `README.md`, `docs/guides/configuration.md`, `docs/guides/unattended-mode.md` | docs | — | `OPERATIONS.md:41-42` (start/resume rows), `:759+` (Rate-limit failover), `docs/guides/configuration.md:10-18` | exact |

`crates/devflow-cli/src/commands/rate_limit_view.rs` is a read-time coupling, not a planned edit: the exhausted-rotation gate must keep the exact clause it searches for (see Shared Patterns, "Gate text coupling").

---

## Pattern Assignments

### `crates/devflow-core/src/state.rs` (model, CRUD)

**Analog:** the fallback fields in the same struct. `State` is `#[non_exhaustive]` (state.rs:20-34), so every new field is additive; it is built via `State::new` (528-571).

**Field pattern with "predating" doc** (state.rs:296-306):
```rust
    #[serde(default)]
    pub fallback_agent: Option<AgentKind>,
    /// Whether this run has already handed off to [`Self::fallback_agent`]
    /// (D-05). Set in the same state write that makes the fallback the run's
    /// agent, ...
    /// `false` means EITHER "the fallback has not been used" OR "the state was
    /// written by a binary predating this field" — both behave identically.
    #[serde(default)]
    pub fallback_consumed: bool,
```
New rotation fields (remaining, spent) copy this: `#[serde(default)]` and a doc stating what the default means for a predating state. Operator Q1 (RESEARCH "Operator answers"): a loaded state's old `fallback_agent`/`fallback_consumed` is NOT mapped to the rotation.

**Persisted-type-not-rendered-text pattern for the handoff note** (state.rs:329-344, 361-370):
```rust
    /// It holds the type, never a rendered prompt, because renderers differ
    /// per driver: a Claude slash command must never reach Codex or Pi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_fix: Option<crate::prompt::FixType>,
    ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relaunch_note: Option<String>,
```
The handoff note is `{from: AgentKind, reason: <enum>}` with `#[serde(default, skip_serializing_if = "Option::is_none")]`; no free text (Security: prompt injection via the block). If the reason enum is `pub` in core, give it `#[non_exhaustive]` and `#[serde(rename_all = "snake_case")]` like `FixType` (prompt.rs:400-403).

**Constructor** (state.rs:553-555): add the new fields' defaults beside `fallback_agent: None, fallback_consumed: false`. When the old fields get `#[deprecated]`, `State::new` needs `#[allow(deprecated)]` (RESEARCH Pitfall 1).

**Round-trip test pattern** (state.rs:735-771, `fallback_fields_round_trip_and_tolerate_states_predating_them`): serialize, assert the key name in the JSON `Value`, reload, then load the 6-key `predating` literal and assert defaults. Copy for the rotation and handoff-note fields; mark the existing test `#[allow(deprecated)]`.

**Deprecation attribute precedent** (`crates/devflow-core/src/monitor.rs:165`, `agent.rs:507`):
```rust
#[deprecated(note = "replaced by per-class idle budgets (#362); no longer read")]
pub const MAX_IDLE_EXTENSIONS_WITH_TASKS_OPEN: u32 = 10;
```
Test-side allow precedent: `agent.rs:1130` `#[allow(deprecated)] // D-13: retained ... deprecated-but-not-removed public fn`.

---

### `crates/devflow-core/src/config.rs` (config, file-I/O)

**Analog:** `FallbackAgentKey` + `fallback_agent_to` (479-554). Copy the whole shape for `fallback_agents` (list) and the threshold key.

**Crate-private key struct** (config.rs:479-494):
```rust
/// Crate-private and separate from [`DevflowConfig`] on purpose (R-3 / A-3,
/// Phase 51): `DevflowConfig` is public with public fields and is not
/// `#[non_exhaustive]`, so a new field there would break downstream struct
/// literals. Unknown keys are ignored, ...
#[derive(serde::Deserialize)]
struct FallbackAgentKey {
    #[serde(default)]
    fallback_agent: Option<String>,
}
```

**Reader body: missing → Ok(None), unreadable → warn+None, bad value → Err** (config.rs:522-554):
```rust
fn fallback_agent_to(
    project_root: &Path,
    err: &mut dyn std::io::Write,
) -> Result<Option<AgentKind>, String> {
    let path = project_root.join("devflow.toml");
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "failed to read devflow config; no fallback_agent key read");
            let _ = writeln!(
                err,
                "warning: could not read {} ({error}); no `fallback_agent` was read from it",
                path.display()
            );
            return Ok(None);
        }
    };
    let refusal = |error: &dyn std::fmt::Display| {
        format!(
            "devflow.toml: cannot read `fallback_agent`: {error}\nfix the file, or remove \
             the `fallback_agent` key"
        )
    };
    let table = toml::from_str::<toml::Table>(&contents)
        .map_err(|error| format!("devflow.toml: {error}"))?;
    let key = toml::Value::Table(table)
        .try_into::<FallbackAgentKey>()
        .map_err(|error| refusal(&error))?;
    key.fallback_agent
        .map(|value| value.parse::<AgentKind>().map_err(|error| refusal(&error)))
        .transpose()
}
```
For the old-key refusal (D-01), check `table.contains_key("fallback_agent")` on the parsed `toml::Table` before `try_into` and return the one-line rename error. Precedent for naming a renamed config item: `LEGACY_AUTO_ANSWER_TABLE` / `RENAMED_TABLE_NOTE` (556-562):
```rust
pub const LEGACY_AUTO_ANSWER_TABLE: &str = "triage";
pub const RENAMED_TABLE_NOTE: &str = "[triage] was renamed to [auto_answer]";
```
Duplicate-member refusal (D-02) can live here (list-only check) or in `preflight.rs`; the "equal to the run's agent" half needs the agent and belongs in `preflight.rs`.

**Threshold value parsing** (config.rs:1003-1013), adapt to an open interval and `Err` instead of `None`:
```rust
fn probability_value(value: &toml::Value) -> Option<f64> {
    let probability = match value {
        toml::Value::Float(number) => *number,
        toml::Value::Integer(0) => 0.0,
        toml::Value::Integer(1) => 1.0,
        _ => return None,
    };
    (probability.is_finite() && (0.0..=1.0).contains(&probability)).then_some(probability)
}
```
D-08: refuse unless `0.0 < x && x < 1.0` and finite (fail-hard, not warn-and-default as `[auto_answer]` does).

**Test pattern** (config.rs:1807-1879, `fallback_agent_key_resolves_from_devflow_toml`): a `resolve` closure over `Option<&str>` file contents in a tempdir; cases for no file, no key, valid, case-insensitive, unknown agent (refusal names key and file), unparseable file (generic `devflow.toml: ` prefix, does not blame the key), non-string value. Copy for `fallback_agents` plus: old key present → rename error; duplicate member → refusal naming it. Unreadable-file sink test: config.rs:1356-1365.

---

### `crates/devflow-core/src/agent_result.rs` — Codex quota classification (D-07b)

**Analog:** the `turn.failed` branch of `parse_codex_event_result` (732-765), which today always returns `Failed`:
```rust
    if let Some(terminal) = terminal
        && terminal.get("type").and_then(serde_json::Value::as_str) == Some("turn.failed")
    {
        let reason = terminal
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| "codex turn failed".to_string());
        ...
        let mut result = AgentResult {
            status: AgentStatus::Failed,
            ...
            decided_by_layer: Some(1),
            checkpoint: None,
        };
```
Insert the quota check on `reason` here, before building the `Failed` result, and return `rate_limited_result(retry)` (2605-2616):
```rust
fn rate_limited_result(retry: String) -> AgentResult {
    AgentResult {
        status: AgentStatus::RateLimited,
        exit_code: None,
        reason: Some(format!("rate limited until {retry}")),
        ...
        decided_by_layer: Some(1),
        checkpoint: None,
    }
}
```
**Retry-text extraction to mirror** (`detect_codex_rate_limit`, 315-327):
```rust
    let lower = stdout.to_ascii_lowercase();
    if let Some(idx) = lower.find("try again at ") {
        let start = idx + "try again at ".len();
        let retry = stdout[start..]
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .trim_end_matches(['.', ',', ';'])
            .trim();
```
Matcher constants: use RESEARCH "Codex classification sketch" (U+2019 and ASCII apostrophe prefixes, plus `Quota exceeded. Check your plan and billing details.`). Read only the final top-level `turn.failed.error.message`, never `item.*` text (T-30-12; see doc at 1425-1433).

**Test analog** (`codex_event_stream_parses_turn_failed`, 4913; fixture string at 4918):
```rust
"{\"type\":\"turn.failed\",\"error\":{\"message\":\"sandbox denied write\"}}\n",
```
This exact string is the control for "an ordinary `turn.failed` stays `Failed`".

---

### `crates/devflow-core/src/agent_result.rs` — utilization reader (FAIL-02)

**Analog:** `rate_limit_event_denial` (1461-1490): last top-level `rate_limit_event`, then direct `.get()` reads on `rate_limit_info`, never `json_find_key`:
```rust
    let event = eligible
        .iter()
        .rev()
        .find(|v| is_top_level_of_type(v, "rate_limit_event"))?;

    let info = event.get("rate_limit_info")?;
    let status = info.get("status")?.as_str()?;
```
Provenance guard (1205-1210):
```rust
fn is_top_level(event: &serde_json::Value) -> bool {
    matches!(
        event.get("parent_tool_use_id"),
        None | Some(serde_json::Value::Null)
    )
}
```
**Public-entry shape to mirror** (`capture_rate_limit_denial`, 2389-2394): read the phase capture by `stdout_path`, parse once with `ParsedCapture::parse`, return a pure answer:
```rust
pub(crate) fn capture_rate_limit_denial(project_root: &Path, phase: PhaseId) -> CaptureDenial {
    let Some(raw) = read_capture(&stdout_path(project_root, phase)) else {
        return CaptureDenial::NotDenied;
    };
    classify_capture_denial(&ParsedCapture::parse(&raw)).0
}
```
The CLI calls it, so the utilization reader must be `pub` (additive). Predicate: max over `rate_limit_info.utilization` and each `unifiedWindows.*.utilization`, finite and in `[0,1]`; operator Q3: skip any window whose `resetsAt <= now` (take `now` as a parameter so tests are deterministic).

---

### `crates/devflow-core/src/agent_result.rs` — denial archive (FAIL-05)

**Path constructor analog** (3443-3447):
```rust
pub fn history_dir(project_root: &Path, phase: PhaseId) -> PathBuf {
    devflow_dir(project_root)
        .join("history")
        .join(format!("phase-{}", phase.padded()))
}
```
Add a sibling constructor (e.g. `.devflow/history/rate-limit-events/`), NOT under `phase-NN/`: `prune_history` (3693-3731) counts every filename there as a stamp:
```rust
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            name.rsplit_once('-')
                .map(|(stamp, _suffix)| stamp.to_string())
        })
```
**Atomic write analog** (`crates/devflow-cli/src/pipeline_launch.rs:278-295`, `write_ask_registration`):
```rust
    let temp = path.with_file_name(format!(".{name}.tmp"));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    std::fs::write(&temp, format!("{text}\n")).map_err(failed)?;
    std::fs::rename(&temp, path).map_err(failed)
```
Archive predicate (D-13): first top-level `rate_limit_event` whose `rate_limit_info.status` is neither `allowed` nor `allowed_warning` (wider than `CLAUDE_STREAM_RATE_LIMIT_DENIAL_STATUSES = &["rejected"]`, 1367). Idempotency by `uuid` (hex-and-dash validated) per RESEARCH "FAIL-05 archive placement"; write the raw line bytes.

**Fixture-mutation anti-pattern to avoid** (5551-5557):
```rust
    fn v3_rate_limit_event(status: &str) -> String {
        ...
        V3_RATE_LIMIT_EVENT_ALLOWED
            .replace(r#""status":"allowed""#, &format!(r#""status":"{status}""#))
    }
```
For the live-shape fixtures (which carry `unifiedWindows.*.status`), flip `rate_limit_info.status` through a `serde_json::Value` instead.

---

### `crates/devflow-core/src/agent_result.rs` — #272 and #274

**#272 analog** (`detect_claude_rate_limit`, 251-271): currently uses `json_has_str`/`json_has_i64` (547-560), which may descend into nested values; the fix restricts reads to top-level `value.get(key)`:
```rust
    let value: serde_json::Value = serde_json::from_str(strip_corruption_padding(stdout)).ok()?;
    let rate_limited = json_has_str(&value, "subtype", "error_rate_limit")
        || json_has_i64(&value, "api_error_status", 429)
        || json_has_i64(&value, "status", 429)
        || json_has_i64(&value, "status_code", 429);
```
**#274 analog**: `capture_shows_rate_limit_denial` (2349-2355) is already a wrapper; add `#[deprecated(note = "...use capture_rate_limit_denial")]` per the `monitor.rs:165` precedent and `#[allow(deprecated)]` on its tests.

---

### `crates/devflow-core/src/monitor.rs` (service, streaming) — FAIL-04 and archive call site

**Order 2: reader holds unterminated bytes privately** (1042-1080):
```rust
        let mut reader_buf = BufReader::new(child_stdout);
        let mut raw = Vec::new();
        let mut forwarding = true;
        let mut filter = CaptureFilter::new(agent);
        loop {
            raw.clear();
            match reader_buf.read_until(b'\n', &mut raw) {
                Ok(0) => break, // real EOF
                Ok(_) => {}
                Err(err) => {
                    warn!("stdout read error, treating as EOF: {err}");
                    break;
                }
            }
            reader_lines_read.fetch_add(1, Ordering::Release);
            ...
            if filter.keep(&line) {
                tee_to_capture(&reader_capture, &line);
            }
```
Shared-state precedent in the same spawn (1025-1029): `Arc::clone(&capture)`, `Arc<AtomicU64>` for `lines_read`. Add an `Arc<Mutex<Vec<u8>>>` pending buffer the same way, and carry it in `StreamThreads` (724-729) beside `capture: SharedCapture`.

**Bounded close to extend** (`join_within` tail, 780-786; `close_shared_capture`, 792-815):
```rust
        Some(UnjoinedStreamThreads {
            unfinished,
            waited,
            capture_closed: close_shared_capture(&capture, wait),
        })
...
fn close_shared_capture(capture: &SharedCapture, wait: Duration) -> bool {
    ...
        match capture.try_lock() {
            Ok(mut slot) => {
                *slot = None;
                return true;
            }
            Err(TryLockError::Poisoned(poisoned)) => {
                *poisoned.into_inner() = None;
                return true;
            }
```
Append pending bytes to the file in the slot before `*slot = None`. Record whether bytes were appended as a new key in the `stream_wait_bounded` payload (830-846):
```rust
    crate::events::emit(
        project_root,
        phase,
        "stream_wait_bounded",
        serde_json::json!({
            "stage": stage.map(|stage| stage.to_string()),
            "waited_ms": u64::try_from(report.waited.as_millis()).unwrap_or(u64::MAX),
            "unfinished": report.unfinished,
            "capture_closed": report.capture_closed,
        }),
    );
```
**Order 1: idle path suppresses on Denied** (1750-1760):
```rust
    let denial = crate::agent_result::capture_rate_limit_denial(project_root, phase);
    if denial == CaptureDenial::Denied {
        warn!(
            "idle timeout after {idle_secs}s, but the capture carries an explicit quota \
             denial — NOT recording an idle-timeout verdict, ..."
        );
        terminate_child_group(child_pid);
        return;
    }
```
**Re-classify / archive call site** (`run_stage` tail, 1545-1551):
```rust
    if let Some(threads) = threads {
        #[cfg(any(test, feature = "test-support"))]
        stream_wait_test_hold(token);
        finish_stream_threads(threads, &spec.project_root, spec.phase, spec.stage);
    }
    info!("{} agent {pid} ended: {outcome:?}", spec.io.label());
```
Both the order-1 re-classification (only when the idle path suppressed on `Denied`) and the FAIL-05 archive call go immediately after `finish_stream_threads`, stream shape only, using `spec.stage`.

**Test harness analogs:**
- No-holder torn test: `a_denial_followed_by_a_torn_line_at_the_idle_timeout_is_recorded_not_suppressed` (3015-3060+): an `sh -c` script printing `{INIT_LINE}`, a denial line, a torn line, `sleep 3`, driven through `supervise_stream_child(root, phase, root, "prompt", Duration::from_secs(1), "sh", &["-c".into(), script], &[], AgentKind::Claude)` (3785-3814), then `evaluate_layer1`.
- Escaped-holder tests: `HeldStdout` (6101-6153, SIGKILLs by recorded pid + start time on drop), `record_holder` (6161-6169), `holder_agent` (6224-6238, `setsid {holder} &`), `stream_wait_events` / `assert_one_reader_bound` (6173-6216). Copy these for the three D-15 cases.

---

### `crates/devflow-core/src/prompt.rs` (utility, transform) — FAIL-03 handoff block

**Analog:** `override_block` (338-347) and `note_block` (326-333):
```rust
/// The introduction of [`override_block`] (D-17).
pub const OVERRIDE_INTRODUCTION: &str = "The operator overrode answers given through \
`devflow_ask`. Each answer below is now the answer; revisit any work that depended on the old \
one.";

pub fn override_block(overrides: &[crate::history::PendingOverride]) -> Option<String> {
    let lines: Vec<String> = overrides.iter().map(override_line).collect();
    note_block(OVERRIDE_INTRODUCTION, &lines.join("\n"))
}
```
New `pub fn handoff_block(from: AgentKind, reason: <reason enum>) -> String` (or `Option<String>` from the persisted note), agent-neutral, built from enums only. One block for every reason including `resume --agent` (D-11). A `pub const` for the fixed sentence lets tests assert it verbatim (as `OVERRIDE_INTRODUCTION` does).

---

### `crates/devflow-core/src/agents/{mod,opencode,pi,hermes}.rs` (#287 health deadline)

**Analog:** `opencode.rs` `health` (88-100) using `spawn_with_timeout` (377+) and `PROBE_TIMEOUT` (117):
```rust
    fn health(&self, _state: &crate::state::State) -> Result<(), String> {
        let mut cmd = std::process::Command::new("opencode");
        cmd.args(["providers", "list"]);
        let output = spawn_with_timeout(&mut cmd, PROBE_TIMEOUT)
            .map_err(|e| format!("could not run `opencode providers list`: {e}"))?;
```
```rust
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
```
Move `spawn_with_timeout` (with its seccomp guard and `PROBE_POLL_INTERVAL`) to a crate-private helper in `agents/mod.rs` (or `agents/probe.rs`); keep opencode's two callers (91, 598).

**Unbounded calls to replace:**
- `pi.rs:131-141`: `std::process::Command::new("pi").args([...]).output()`
- `hermes.rs:56-67`: `std::process::Command::new("hermes").arg("--version").output()`

**Test analog** (`opencode.rs:1615-1639`, `health_fails_closed_on_a_hung_probe`): child-test with a hanging stub on PATH (`stub_hanging_opencode_on_path(60)`), `run_test_in_child`, `assert_child_ran_exactly_one_passing_test`, then `wait_until` the stub's `sleep` descendant is gone. Copy for `agents::pi::tests::health_fails_closed_on_a_hung_probe` and hermes. Note `ClaudeDriver`'s `health` is the trait default `Ok(())` (`mod.rs:199-201`) unless overridden; check each driver before claiming "every driver" is bounded.

---

### `crates/devflow-core/src/doc_check.rs` (test, batch)

**Analog** (858-880):
```rust
const FALLBACK_ROW_FRAGMENTS: &[(&str, &str)] = &[
    ("| `devflow start", "--fallback-agent"),
    ("| `devflow start", "fallback_agent"),
    ("| `devflow resume", "--fallback-agent"),
];
const FAILOVER_EVENT_FRAGMENTS: &[&str] = &[
    "agent_handoff",
    "agent_handoff_refused",
    "agent_handoff_relaunch_failed",
    "rate_limited",
    "tree_dirty",
    "commit_count",
];
const FALLBACK_GUIDE_FRAGMENTS: &[(&str, &str)] = &[
    ("README.md", "--fallback-agent"),
    ("docs/guides/unattended-mode.md", "--fallback-agent"),
    ("docs/guides/configuration.md", "fallback_agent"),
];
```
Change `fallback_agent` → `fallback_agents` (Pitfall 6: substring match), add the utilization wire reason and any new event (e.g. a health-deadline refusal event) to `FAILOVER_EVENT_FRAGMENTS`, add the threshold key to the configuration-guide fragments, and extend the planted controls in `operations_md_documents_the_fallback_agent_and_its_events` (891+). `no_environment_variable_selects_the_fallback_agent` (1887) needs no change (no env var added).

---

### `crates/devflow-core/tests/fixtures/rate-limit-events/` (new, test fixture)

**Analog:** `crates/devflow-core/tests/fixtures/idle-replay/*.jsonl`, loaded by path constant and `include_str!` (`crates/devflow-core/src/monitor/idle_budget/replay.rs:27, 331`):
```rust
const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/idle-replay");
...
        include_str!("../../../tests/fixtures/idle-replay/phase54_kill.jsonl"),
```
Module-doc provenance precedent: replay.rs:1-13 names the source and forbids editing fixtures to pass. For this phase: one file holding the raw bytes of phase 44 evidence line 11 (`.planning/milestones/v2.8.0-phases/44-codex-end-to-end-verification/44-evidence/dogfood-run-01-define-stdout.jsonl`), one newer-shape line with `unifiedWindows.*.status` (operator Q7, after a secrets/PII content check). `.planning/` is absent on `develop`, so no test may read it.

---

### `crates/devflow-cli/src/main.rs` (route, request-response)

**Analog:** the two `fallback_agent: Option<AgentKind>` args (main.rs:125-139 start, 225-237 resume) and the repeatable-arg precedent (196-201):
```rust
        /// A project to mine, as `<name>=<path>`; repeatable.
        #[arg(long = "project", value_name = "NAME=PATH", required = true)]
        projects: Vec<auto_answer_score::ProjectArg>,
```
Change to `#[arg(long = "fallback-agent")] fallback_agents: Vec<AgentKind>` (field name is the planner's) and rewrite the doc comments (they still say "Failover happens only at Code"). Dispatch sites: 775/791 (`commands::FallbackSource::FlagOrConfig(fallback_agent)`) and 838/845 (`resume_with_fallback(..., fallback_agent, ...)`).

**Test analog** (main.rs:1461-1531): `start_fallback` helper + `start_accepts_a_fallback_agent_flag`, `resume_accepts_a_fallback_agent_flag`. Add a repeated-flag case asserting order is kept.

---

### `crates/devflow-cli/src/commands.rs` (controller) — `start` resolution and `status`

**Resolution analog** (commands.rs:338-344, 380-416):
```rust
pub(crate) enum FallbackSource {
    FlagOrConfig(Option<AgentKind>),
}
...
    let (fallback_agent, from_config) = match fallback {
        FallbackSource::FlagOrConfig(flag) => {
            let config_fallback =
                config::fallback_agent(project_root).map_err(CliError::Message)?;
            (
                flag.or(config_fallback),
                flag.is_none() && config_fallback.is_some(),
            )
        }
    };
    if let Some(fallback) = fallback_agent {
        if from_config {
            validate_fallback_agent_from_config(&state, fallback)?;
        } else {
            validate_fallback_agent(&state, fallback)?;
        }
        state.fallback_agent = Some(fallback);
        print_fallback_notice_to(&mut *out, fallback, state.agent);
        if from_config {
            let _ = writeln!(
                out,
                "note: fallback agent {fallback} set by devflow.toml (fallback_agent) — pass \
                 --fallback-agent to choose another"
            );
        }
    }
```
Keep the order (config resolved unconditionally so a broken key refuses even with the flag; checks before `dry_run`). Non-empty flag list wins over the key. Loop the per-member check, refuse duplicates and a member equal to `--agent` (D-02).

**Status analog** (`fallback_line`, 3841-3851; callers 3879, 4844):
```rust
fn fallback_line(state: &State) -> String {
    match state.fallback_agent {
        Some(agent) if state.fallback_consumed => {
            format!("  fallback: spent ({agent} already took over this run)")
        }
        Some(agent) => format!("  fallback: armed ({agent} takes over if Code is rate-limited)"),
        None => "  fallback: none".to_string(),
    }
}
```
Replace with a one-line rotation render (unused in order, then spent; D-04).

Note `commands.rs:21380` lists `print_fallback_notice_to` in a stdout/stderr source-scan table; a rename must update that entry.

---

### `crates/devflow-cli/src/preflight.rs` (middleware)

**Analog** (`validate_fallback_reason`, 944-959):
```rust
fn validate_fallback_reason(state: &State, fallback: AgentKind) -> Result<(), String> {
    if fallback == state.agent {
        return Err(format!(
            "is the run's own agent ({agent}); a fallback must be a different agent",
            agent = state.agent
        ));
    }
    ensure_agent_binary(agent_program(fallback)).map_err(|err| format!("is not ready: {err}"))?;
    ensure_ask_registration(fallback).map_err(|err| format!("is not ready: {err}"))?;
    let mut candidate = state.clone();
    candidate.agent = fallback;
    agents::driver_for(fallback)
        .health(&candidate)
        .map_err(|err| format!("is not ready: {err}"))
}
```
Apply per member; add a list-level duplicate check. The flag/config wrappers (962-983) give the prefix: `--fallback-agent {fallback} {reason}` vs `devflow.toml's fallback_agent ({fallback}) is refused: ...` (rename to `fallback_agents`).

**Notice analog** (992-1001): text `"fallback agent: {fallback} takes over the Code stage once if {agent} is rate-limited"` is now false (every stage, many hops); rewrite for a list.

**Health call sites that #287's deadline must cover:** `preflight.rs:958` (launch check), `preflight.rs:1355` (`run_preflight`), `pipeline_launch.rs:2273-2276` (`handoff_refusal`).

---

### `crates/devflow-cli/src/pipeline_launch.rs` (controller, event-driven)

**1. Selection to replace** (2112-2116):
```rust
fn failover_target(state: &State, stage: Stage) -> Option<AgentKind> {
    let fallback = state.fallback_agent?;
    (stage == Stage::Code && !state.fallback_consumed && fallback != state.agent)
        .then_some(fallback)
}
```
Drop the stage term; return the remaining rotation in order. Its unit test `failover_target_selects_the_fallback_only_at_code` (9114-9152) inverts to "every stage selects the next member".

**2. Reason enum** (2121-2134): keep `"resume --agent"` and `"rate_limited"` wire strings; add a utilization variant:
```rust
enum HandoffReason {
    ResumeAgent,
    RateLimited,
}
impl HandoffReason {
    fn as_wire_str(self) -> &'static str {
        match self {
            HandoffReason::ResumeAgent => "resume --agent",
            HandoffReason::RateLimited => "rate_limited",
        }
    }
}
```

**3. One-commit substitution** (`hand_off_agent`, 2193-2248): checks on a clone first (`handoff_refusal`, 2255-2276), then one `commit`, then `agent_handoff`:
```rust
    commit(state, |s| {
        s.agent = to;
        if reason == HandoffReason::RateLimited {
            s.fallback_consumed = true;
        }
        s.canary = None;
        s.session_id = None;
        if let Some(fallback) = rearm {
            s.fallback_agent = Some(fallback);
            s.fallback_consumed = false;
        }
    })?;
    events::emit(
        project_root,
        state.phase,
        "agent_handoff",
        serde_json::json!({
            "stage": state.stage.to_string(),
            "from_agent": from.to_string(),
            "to_agent": to.to_string(),
            "reason": reason.as_wire_str(),
            "tree_dirty": tree_dirty,
            "commit_count": commit_count,
        }),
    );
```
Extend the same closure: pop `to` from remaining, push `from` to spent (denial and utilization; D-08), write the handoff note, apply a `resume --fallback-agent` re-arm list. Operator Q4: `resume --agent X` where X is an unused member drops X from remaining in this commit.

**4. Walk with fall-through** (`fail_over_on_rate_limit`, 2341-2398): the `Refused` arm emits `agent_handoff_refused` then goes to the gate; generalize to try the next member, one event per refusal (D-07), gate only when none is left:
```rust
        HandoffOutcome::Refused(refusal) => {
            events::emit(
                project_root,
                phase,
                "agent_handoff_refused",
                serde_json::json!({
                    "stage": stage.to_string(),
                    "from_agent": state.agent.to_string(),
                    "to_agent": to.to_string(),
                    "reason": refusal.reason(),
                }),
            );
            handle_rate_limited_outcome(project_root, state, phase, stage, reason)
        }
```
(The relaunch-failure path via `failed_start` + `handle_infra_outcome`, 2370-2378, stays unchanged.) Test hook for D-11's restart control: `test_hold("after_failover_commit")` at 2358-2359.

**5. Dispatch site** (3513-3529):
```rust
            agent_result::AgentStatus::RateLimited => match failover_target(&state, stage) {
                Some(to) => fail_over_on_rate_limit(project_root, &mut state, phase, stage, to, result.reason),
                None => handle_rate_limited_outcome(project_root, &mut state, phase, stage, result.reason),
            },
```

**6. Prompt block placement** (`prepare_stage_launch`, 189-199): append after the override block, last, because "a prompt can begin with a workflow command":
```rust
    if let Some(block) = prompt::override_block(&pending) {
        prompt.push_str("\n\n");
        prompt.push_str(&block);
    }
```
Render from the persisted handoff note on `state` (survives a restart; D-11).

**7. Resume** (`resume_loaded`, 2923-3117): all checks run on `judged` before any commit (2959-2975):
```rust
    refuse_fallback_for_resume(&judged, agent, fallback_agent)?;
    refuse_recorded_canary_for_resume(&judged, agent)?;
    let handoff_to = agent.filter(|requested| *requested != state.agent);
```
- FAIL-06 three-way split: `refuse_recorded_canary_for_resume` (3212-3231) returns `Ok` only for another agent:
  ```rust
      if agent.is_some_and(|requested| requested != state.agent) {
          return Ok(());
      }
  ```
  `--agent <same>` with a recorded refusal clears `s.canary` in the final commit (3061-3097) and prints what was done (stderr, like `eprintln!("handoff: {from} → {requested}")` at 3018).
- Re-arm in the final commit (3088-3091):
  ```rust
        if let Some(fallback) = fallback_agent {
            s.fallback_agent = Some(fallback);
            s.fallback_consumed = false;
        }
  ```
- `refuse_fallback_for_resume` (3241-3262) refuses `--agent` equal to the saved unused fallback; operator Q4 replaces that for rotation members (drop from remaining instead).
- Utilization at resume (no `--agent`): after the advance commit (2976-2998), before the final commit; capture is still on disk (archived later by `resume_with_fallback` at 2519-2524).

**Test patterns:**
- Hermetic child macro (3545-3557):
  ```rust
    macro_rules! enter_agent_free_child {
        ($name:expr, $program:literal) => {
            if !devflow_core::test_support::in_child_test($name) {
                let path_dir = agent_free_dir_with_agent_stub($program);
                let output =
                    crate::test_support::run_hermetic_test_in_child($name, path_dir.path(), &[]);
                devflow_core::test_support::assert_child_ran_exactly_one_passing_test(&output, $name);
                return;
            }
        };
    }
  ```
- `LAUNCH_PROBE` (1985-1992, pushed at 2009-2014) records `(Stage, AgentKind)` per `launch_stage`; usage in `first_step_after_resume` (4560-4571) and `resume_after_an_until_plan_halt_launches_code` (4576-4620).
- Refused-member test: `a_refused_handoff_waits_at_the_gate_and_names_the_refusal` (9193-9245) with `write_rate_limit_capture` (9156-9160), `state_on_disk_at_gate`, `assert_waited_at_the_gate` (9165-9180).
- Plan-stage control to invert: `a_rate_limit_at_plan_with_a_fallback_waits_at_the_plan_gate` (9251+).
- Gaps-only replay: `fail_over_from_code_with_note` (9809-9858) + `a_code_failover_during_a_gaps_only_pass_replays_gaps_only` (9868-9920), using `argv_recording_agents_dir()` and asserting the argv contains `codex.render_prompt(&StageIntent::Code{..})`.
- Infra-ceiling neighbour for #323: `an_unused_fallback_hands_off_one_below_the_infra_ceiling` (9605).
- Re-arm/one-commit: `a_resume_handoff_and_its_fallback_rearm_land_in_one_commit` (6895), `resume_refuses_an_agent_equal_to_the_saved_unused_fallback` (6980).

---

### `crates/devflow-cli/src/pipeline_gate.rs` (controller) — FAIL-02 boundary check, note lifecycle

**Boundary insertion point** (`transition`, `Boundary::Entered` arm, 289-300):
```rust
        Boundary::Entered => {
            events::emit(
                project_root,
                state.phase,
                "transition",
                serde_json::json!({ "from": from.to_string(), "to": to.to_string() }),
            );
            launch_stage(state, None, Some(from))
        }
```
The utilization handoff goes here, after the `enter_stage` commit (235-248) and before `launch_stage` (Pitfall 3: `enter_stage` would clear a note committed earlier).

**Note clearing** (`enter_stage`, 307-343), next to:
```rust
    // U7: a relaunch note is for the stage being left, never the next one.
    state.relaunch_note = None;
```
Also clear in `prepare_loop_back_to_code`'s commit and `finish_run` (RESEARCH Pattern 2).

**Loop-back** (`loop_back_to_code`, 538-562) renders the old driver's prompt and passes it as override:
```rust
    let prompt = prepare_loop_back_to_code(...)?;
    if pause_fired(state) {
        end_paused_run(project_root, state, from);
        return Ok(None);
    }
    launch_stage(state, Some(prompt), Some(from))
```
Render site (655-663): `driver_for(state.agent).render_prompt(&StageIntent::Code{..})`. After a utilization handoff pass `None` so `default_stage_prompt` (pipeline_launch.rs:70-105) renders from persisted `code_fix`/`code_fix_note`/`code_fix_report` with the new driver.

**LAUNCH_PROBE use in this file's tests:** pipeline_gate.rs:3700-3715, 3771-3785.

---

### `crates/devflow-cli/src/pipeline_outcomes.rs` (controller) — exhausted-rotation gate

**Gate builder to reuse unchanged** (110-131):
```rust
pub(crate) fn handle_rate_limited_outcome(
    project_root: &Path,
    state: &mut State,
    phase: PhaseId,
    stage: Stage,
    reason: Option<String>,
) -> Result<Option<StageLaunch>, CliError> {
    let reset_at = reset_time::parse_reset_time(&retry_after_from_reason(reason.as_deref()));
    ...
    let context = rate_limit_gate_context(state, phase, stage, reason, now);
    let answer = run_gate(project_root, state, stage, GateLabel::rate_limit(reset_at), &context)?;
    dispatch_answer(project_root, state, stage, answer, false)
}
```
A utilization-exhausted rotation (no denial) passes `reason` with no parseable reset, which already yields `GateLabel::rate_limit(None)` and no timer (`rate_limit_timer_deadline`, pipeline_gate.rs:774-779). Confirm with the planner whether that gate should still be `GateKind::RateLimit` or a plain gate (D-06 says "plain blocking gate with no timer").

**Context text** (`rate_limit_gate_context`, 153-198): the leads say `"rate limited with no usable fallback; ..."` and `"no usable fallback; for another agent now: ..."`; add "rotation exhausted; spent: …" here, keeping the `the limit resets at {utc}` clause byte-identical.

**Other-agent pick** (205-212):
```rust
fn other_agent_for_resume(state: &State) -> String {
    match state.fallback_agent {
        Some(fallback) if state.fallback_consumed && fallback != state.agent => {
            fallback.to_string()
        }
        _ => "<other>".to_string(),
    }
}
```
Read the rotation's spent list instead of the deprecated scalar.

---

### `crates/devflow-cli/tests/failover_e2e.rs` (test, e2e)

**Analog:** `a_rate_limited_claude_run_hands_off_to_codex_and_completes_code` (683-767): `Rig::new(phase, CLAUDE_TO_CODEX)`, `LaunchedRunReaper::for_home`, `rig.start(&["--fallback-agent", "codex"])`, `rig.wait_for_any(&[...])`, `events_named("agent_handoff")` field asserts, `rig.invocations("claude")` sequence, git tip/parent asserts. Two-hop test copies this with a third stub and asserts two `agent_handoff` events in order.

**Stub constants to extend:**
- `CLAUDE_REJECTED_RATE_LIMIT_EVENT` (46-47) with `@RESETS_AT@` placeholder; replace with the live-shape denial per D-14 (field set from the committed fixture).
- `CODEX_CODE_TURN_IS_RATE_LIMITED` (141-145) prints plain text `Rate limit exceeded. Try again at 17:00.` (heuristic path). D-07b needs a JSONL turn printing `thread.started`, `turn.started`, `error`, `turn.failed` with the U+2019 message.
- `CODEX_CODE_TURN_COMPLETES` (149-152), `CODE_TURN_LEAVES_UNCOMMITTED_WORK` (157-160).
- `rig.claude_prompts()` (606) for asserting the handoff block in the captured prompt (FAIL-03).

Existing tests that pin the old surface and need list syntax / new assertions: `state().fallback_agent` (693), `state.fallback_consumed` (739).

---

### `crates/devflow-cli/tests/fallback_agent_config.rs` (test, CLI boundary)

**Analog:** `fallback_flag_wins_over_the_config_key` (177-207): `init_repo`, write `devflow.toml`, `stub_dir(&[("codex", AGENT_STUB)])`, `dry_run(root, phase, &fake, &["--fallback-agent", "codex"])`, assert stdout contains `fallback_line("codex")`. Update keys to `fallback_agents = [...]`, add a case where the old `fallback_agent` key is refused with the rename message.

---

### Docs (`OPERATIONS.md`, `README.md`, `docs/guides/configuration.md`, `docs/guides/unattended-mode.md`)

- `OPERATIONS.md:41` (`devflow start` row): rewrite the `--fallback-agent` sentence ("one hop per run, at Code only") for a repeatable flag and `fallback_agents`.
- `OPERATIONS.md:42` (`devflow resume` row): "naming the run's saved, unused fallback is refused" changes per Q4.
- `OPERATIONS.md:759+` (`## Rate-limit failover`): rotation, utilization reason, events table.
- `docs/guides/configuration.md:10-18`: `fallback_agent = "antigravity"` example and text; new threshold key.
- `README.md` rate-limit paragraph (~117).
Gate: `doc_check::operations_md_documents_the_fallback_agent_and_its_events`.

---

## Shared Patterns

### Commit-then-emit, checks before any write
**Source:** `crates/devflow-cli/src/pipeline_launch.rs:2193-2248` (`hand_off_agent`), `resume_loaded` 2959-2975
**Apply to:** every hop (denial, utilization, `resume --agent`), the rotation pop/spend, the handoff note, the canary clear on `--agent <same>`.
Run every refusal against a cloned/`judged` state, then one `commit(state, |s| { ... })?`, then `events::emit(project_root, phase, "<event>", serde_json::json!({...}))`.

### Fail-hard config keys outside `DevflowConfig`
**Source:** `crates/devflow-core/src/config.rs:479-554`
**Apply to:** `fallback_agents`, the old-key refusal, the utilization threshold. Missing file `Ok(None)`; unreadable warn-and-none with an `err` sink for tests; unparseable file `devflow.toml: <error>`; bad value key-specific `Err`.

### Top-level-only event reads
**Source:** `crates/devflow-core/src/agent_result.rs:1205-1210` (`is_top_level`), 1461-1490 (`rate_limit_event_denial`)
**Apply to:** utilization reader, denial archive finder, Codex `turn.failed` quota match, #272. Direct `.get()` on the event and `rate_limit_info`; never `json_find_key`/`json_scan` (520, 561).

### Persist types, render at launch
**Source:** `crates/devflow-core/src/state.rs:329-344` (`code_fix` doc), `crates/devflow-cli/src/pipeline_launch.rs:70-105` (`default_stage_prompt`)
**Apply to:** handoff note (enum + agent), loop-back after a utilization handoff (`prompt_override = None`).

### Gate text coupling
**Source:** `crates/devflow-cli/src/commands/rate_limit_view.rs:22, 37-61`
```rust
const RESET_CLAUSE: &str = "the limit resets at ";
...
    let clause = format!("{RESET_CLAUSE}{}", format_utc(reset));
    let Some(start) = context.find(&clause) else {
        return context.to_string();
    };
```
**Apply to:** any rewording of `rate_limit_gate_context`; keep the clause exactly.

### Deprecation without clippy breakage
**Source:** `crates/devflow-core/src/monitor.rs:165`, `crates/devflow-core/src/agent.rs:507, 1130`
**Apply to:** `State.fallback_agent`, `State.fallback_consumed`, `config::fallback_agent`, `capture_shows_rate_limit_denial`. `scripts/check.sh` runs clippy `-D warnings`; every in-workspace use (State::new, old tests) needs `#[allow(deprecated)]` with a reason comment. Verify with `cargo semver-checks check-release -p devflow-core --baseline-rev origin/develop --release-type minor` (exit 0, `Checked N checks` with N > 0).

### Hermetic child tests and named gates
**Source:** `crates/devflow-cli/src/pipeline_launch.rs:3545-3557` (`enter_agent_free_child!`), 3562-3570; `crates/devflow-core/src/agents/opencode.rs:1615-1639`
**Apply to:** every CLI launch-path test and every hung-probe test. Gate each with `cargo nextest run -p <pkg> --lib|--bin devflow --no-tests=fail -E 'test(=module::tests::name)'`, one per command; CLI package is `devflow`.

### Bounded subprocess with group kill
**Source:** `crates/devflow-core/src/agents/opencode.rs:117, 377+`
**Apply to:** pi and hermes `health`, and any new health deadline at handoff and start/resume (#287).

## No Analog Found

None outright. Two pieces are new logic inside an existing structure and should lean on RESEARCH.md's mechanics sections rather than a copied analog:

| File | Role | Data Flow | Reason |
|------|------|-----------|--------|
| `crates/devflow-core/src/monitor.rs` (reader rewrite: `fill_buf`/`consume` loop publishing pending bytes) | service | streaming | No existing reader exposes partial-line bytes; follow RESEARCH "FAIL-04 mechanics", keeping `CaptureFilter` and lossy UTF-8 unchanged |
| `crates/devflow-core/src/agent_result.rs` (utilization max-over-windows with stale-window skip) | utility | transform | No reader of `utilization`/`unifiedWindows` exists outside tests; shape copies `rate_limit_event_denial`, semantics from D-08 and operator Q3 |

## Metadata

**Analog search scope:** `crates/devflow-core/src/{state,config,agent_result,monitor,prompt,doc_check,agent}.rs`, `crates/devflow-core/src/agents/{mod,opencode,pi,hermes}.rs`, `crates/devflow-core/src/monitor/idle_budget/replay.rs`, `crates/devflow-core/tests/fixtures/`, `crates/devflow-cli/src/{main,commands,preflight,pipeline_launch,pipeline_gate,pipeline_outcomes}.rs`, `crates/devflow-cli/src/commands/rate_limit_view.rs`, `crates/devflow-cli/tests/{failover_e2e,fallback_agent_config}.rs`, `OPERATIONS.md`, `docs/guides/configuration.md`
**Files scanned:** 24
**Pattern extraction date:** 2026-12-14 (HEAD `1a6b6d8`)
