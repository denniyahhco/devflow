# Configuration

Run `devflow init` once in each checkout: it names the project's base branch in
`devflow.toml` and commits the ignore rules a run needs. Workflow options are
flags to `devflow start`; the other keys of `devflow.toml` are optional and
configure reliability, auto-answer and external review.

```toml
base_branch = "develop"             # written by `devflow init`
capture_retention = 5
external_verify_enabled = true
fallback_agents = ["codex", "pi"]   # optional: the rate-limit fallback rotation, in order
rotate_at_utilization = 0.9         # optional: move on before a denial at this quota utilization
```

`base_branch` is the local branch every run forks from and is measured against.
`devflow start` takes the first of these that is set: `--base` (for that run
only, and never written to the file), `DEVFLOW_BASE_BRANCH`, `base_branch`,
`develop`. It never follows the branch you have checked out. `main`, a blank name
and a name with no local branch are refused, not replaced by `develop`.

`devflow.toml` belongs to one checkout: `init` adds it to `.gitignore` unless git
already tracks it, so a second clone runs `devflow init` itself. Runs read it
from the project root, so phase worktrees need no copy. When the file exists
already, `init` adds the one `base_branch` line at the top and leaves the rest as
it is. See the `devflow init` row in the
[operator reference](../../OPERATIONS.md#commands) for what it refuses.

`fallback_agents` is the run's fallback rotation: the agents that take over, in
order, when a stage (Plan, Code or Validate) is denied by a quota. Each is used
once; there is no wrap-around. It is armed by `devflow start` only, when
`--fallback-agent` is not given; the flag (repeatable) overrides the whole
list, `devflow resume` does not read it, and no environment variable sets it.
Each member needs a `devflow_ask` registration (`claude`, `codex` or `pi`;
Antigravity has none and is refused) and may be listed once. A member equal to
the run's `--agent` is skipped for that run, with a note naming it, so the list
can name the agent a run starts on; a `--fallback-agent` equal to `--agent` is
still refused. A list that names an unknown agent or one agent twice, a value
that is not a list, or a `devflow.toml` that does not parse, still refuses
`devflow start` even when `--fallback-agent` is given. The old single-value `fallback_agent` key is no
longer read: a file that still has it is refused with a message naming the
rename to `fallback_agents`, or the removal of the old key when
`fallback_agents` is set too.

`rotate_at_utilization` turns on routing by quota utilization. It is off
unless set, and must be a number strictly between 0 and 1; `start` and
`resume` refuse any other value, naming the key. When a Claude stage's capture
reports a utilization at or above it, the next stage launches on the next
unused member of the rotation, before any denial, and the handoff is recorded
with reason `utilization`. No flag or environment variable sets it. See
OPERATIONS.md's rate-limit failover section for what the rotation and the
threshold do.

## Auto-answer (`[auto_answer]`)

Auto-answer (Jev) asks TypeSafe's Jev model whether a question an agent asks
can be answered the way you answered earlier ones, and answers it when both
scores reach their thresholds and the question has no material impact on the
architecture, the primary functionality or the safety of work and data; every other question waits for you as
before.
It is off unless `devflow.toml` turns it on:

```toml
[auto_answer]
enabled = true
threshold = 0.9            # least probability of the chosen option that decides
pre_check_threshold = 0.7  # least probability that you would take an offered option at all
impact_threshold = 0.5     # least impact score that sends the question to you anyway
audit_rate = 0.25          # share of the questions Jev would decide that you get as a test
model = "jev-1.14.0"
timeout_secs = 10
exclude_label_phases = [51, "52.1"]
```

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Whether auto-answer runs. No `[auto_answer]` table, or no `enabled` key, means off |
| `threshold` | 0.92 | A question is decided only when the chosen option's probability is at least this value |
| `pre_check_threshold` | 0.37 | ...and the probability that you would accept an offered option as offered is at least this value |
| `impact_threshold` | 0.5 | A question Jev would decide goes to you when its impact score is at least this value: Jev is asked how much the answer affects the project's architecture or primary functionality, or the safety of someone's work or data |
| `model` | `jev-1.14.0` | The versioned model id sent; a response from any other model is not used |
| `timeout_secs` | 10 | How long Jev may take for one question, both of its calls together. The impact call is made only with at least 1 s of it left, so with `timeout_secs = 1` Jev never decides |
| `exclude_label_phases` | empty | Phases whose recorded answers are not used as examples of how you answer, nor counted as results when Jev is tested |
| `audit_rate` | 0.1 | The share of the questions Jev would decide that go to you as a test, drawn at random, so its accuracy keeps being measured on exactly those questions. `0` turns the tests off; then only your overrides of Jev's answers can show that it is wrong (see [Tests and recalibration](../../OPERATIONS.md#tests-and-recalibration)) |

Every comparison is "at least": an option or pre-check score equal to its
threshold decides, and an impact score equal to its threshold sends the
question to you. The option and pre-check defaults are the values the Phase 54
measurement on the operator's own answers chose
(`.planning/phases/54-decision-triage/54-BAKEOFF.md`); the impact default was
set against questions labelled in Phase 55.2, and measured again when the
safety of work and data was added (#652).
A `blocking-human` question always goes to you, whatever the thresholds.
`devflow start --no-auto-answer` (or `devflow resume --no-auto-answer`) turns
it off for one run.

A model other than the one the defaults were measured for has no default
thresholds: Jev scores each question, but every one comes to you, until
`threshold`, `pre_check_threshold` and `impact_threshold` are all set (see
[Thresholds](../../OPERATIONS.md#thresholds)).

DevFlow never changes or proposes a threshold: the value in force is the key
set here, or the default. When two of the last five results show Jev was wrong,
Jev stops deciding and only scores until you have answered 20 questions;
`devflow status` then shows how often you took its option at each score, and
you decide whether to change a value here (see
[Tests and recalibration](../../OPERATIONS.md#tests-and-recalibration)).
Changing `threshold` or `pre_check_threshold` starts that count of results
again.

Auto-answer fails safe. A `threshold` or `pre_check_threshold` that is not a
number in [0, 1], a `model` that is not a non-empty string, or an
`exclude_label_phases` entry that is not a phase id sends every question to you
unscored; an `impact_threshold` that is not a number in [0, 1] sends you every
question Jev would decide, still scored; an `enabled` that is not
`true` or `false`, or a `devflow.toml` that does not parse, turns auto-answer
off; a bad `timeout_secs` uses the default; an `audit_rate` that is not a
number in [0, 1] sends you every question Jev would decide as a test. Each case
writes a `warning:` line naming the key. An unknown key in `[auto_answer]` is ignored with a warning.

Renamed in 4.0: a `devflow.toml` still holding the old `[triage]` table gets a
warning (and `status` says `auto-answer: off (devflow.toml [triage] was renamed
to [auto_answer])` when it is the only table), and the old table is never read;
rename it to `[auto_answer]`. Event logs written before the rename are still
read.

Example answers are read only from this file's exclusions. In the edit that
sets `enabled = true`, also list in `exclude_label_phases` every phase whose
recorded answers were not yours (answered by an agent or a default), so they
are never used as evidence of how you answer.

## External review (`[review]`)

Set `command` in `devflow.toml` to review a passing Validate before the run
can finish. This example assumes you have supplied the command in the worktree.

```toml
[review]
command = ["tools/review.sh"]
reviewers = ["first", "second"]
min_lanes = 2
timeout_secs = 2700
rounds = 3
```

| Key | Default | Meaning |
|---|---|---|
| `command` | unset | Argument array. A relative program path containing a slash resolves against the phase worktree. A bare program name resolves through PATH. A new run without a command has no external review |
| `reviewers` | empty | Reviewer names passed comma-separated in `DEVFLOW_REVIEWERS`. The command can use its own defaults when the list is empty |
| `min_lanes` | 2 | Minimum number of lanes that must return a review |
| `timeout_secs` | 2700 | Time limit per round in seconds |
| `rounds` | 3 | Number of counted rounds before a blocking result requires a decision |

DevFlow validates the table values and rejects unknown keys by name as
`review.<key>`. With a command configured, a nonempty reviewer list shorter
than `min_lanes` is refused.

A run started with a command requires a review throughout its life. Removing
the table or command or making the table invalid causes a `config` failure
at the review gate. Restore the configuration and approve to retry the
round. Abort to end the run and drop the requirement. DevFlow reads the
other settings again each round. This protects against accidental or shared
configuration edits. An agent with write access to run state can still change
that requirement.

The command runs in the phase worktree with standard input closed. It receives
these environment variables.

| Variable | Meaning |
|---|---|
| `DEVFLOW_REVIEW_RESULT` | File where the command writes its result JSON |
| `DEVFLOW_REVIEW_DIR` | Directory for this round's files |
| `DEVFLOW_REVIEW_BASE` | Merge base between the run's base branch and the commit under review |
| `DEVFLOW_REVIEW_FROM` | Diff start. The merge base in round 1 and the last reviewed commit in later rounds |
| `DEVFLOW_REVIEW_HEAD` | Commit under review |
| `DEVFLOW_REVIEW_ROUND` | Round number starting at 1 |
| `DEVFLOW_REVIEW_CAP` | Configured round cap |
| `DEVFLOW_REVIEW_MIN_LANES` | Minimum number of qualifying lanes |
| `DEVFLOW_REVIEW_PHASE` | Phase ID |
| `DEVFLOW_REVIEW_PREVIOUS_REPORT` | Path to the last accepted report. Set from round 2 onward |
| `DEVFLOW_REVIEWERS` | Effective reviewer names as a comma-separated list, empty when the command supplies its own defaults |

The result JSON contains a Boolean `blocking`, a `lanes` array, and a
`report` path for an existing file inside `DEVFLOW_REVIEW_DIR`. Each lane
has a `name` and an `outcome` of `findings`, `clean`, `dropped`, or
`skipped`. A lane may include a `reason` and a numeric `citations` count.
DevFlow records the count without using it to decide the result. Only distinct lane names with
a `findings` or `clean` outcome count toward `min_lanes`.

The optional `blocking_findings` array contains one-line titles for display
and the event log. Titles can be shortened to fit the gate. If titles are
absent, the gate points to the report. Routing uses `blocking`. A missing,
unreadable or invalid result, a nonzero exit, a timeout, or too few lanes
returning reviews fails the round even if the result says it blocks.

See [the review loop](../../OPERATIONS.md#external-review-before-a-run-finishes)
for the routes and gate answers.

## Standing answers (`[[standing_answer]]`)

A standing answer is a rule you write once: when an agent asks a question that
starts with a given text, DevFlow gives your answer for you, with no gate and
no Jev call. It is recorded as answered by `rule:<name>`, so the ledger shows
which rule answered. Write one `[[standing_answer]]` table per rule:

```toml
# GSD's plan-phase asks "Research before planning Phase N: ...?"; take its
# recommendation when it is research.
[[standing_answer]]
name = "research-first"
question_prefix = "Research before planning"
recommended = "research"
```

| Key | Meaning |
|---|---|
| `name` | The rule's name, recorded as `rule:<name>`: 1-32 of lowercase letters, digits, `-` and `_`, starting with a letter or digit, unique among the rules |
| `question_prefix` | The start of the question text, matched exactly and case-sensitively; not empty |
| `recommended` | An option id: answer with it when the agent recommends that option |
| `option` | An option id: answer with it whenever the question offers it |

A rule has exactly one of `recommended` and `option`.

How rules apply:

- Rules run before auto-answer, whether auto-answer is on or off;
  `--no-auto-answer` does not turn them off.
- A `blocking-human` question always reaches you; no rule answers it.
- A question whose text matches a `recommended` rule but whose recommendation
  is another option, or none, reaches you at a gate and is never auto-answered
  (#379): the rule says what you answer only when the agent recommends its
  option.
- When matching rules disagree, or a rule's option is not offered, the
  question goes on as if no rule matched (to auto-answer, then to you), and a
  `standing_answer_skipped` event records why.
- A rule that is invalid (a bad or duplicated `name`, an empty
  `question_prefix`, both or neither of `recommended` and `option`, an unknown
  key) is ignored with a `warning:` line, which `devflow status` prints. A
  `name` another entry also uses, valid or not, is a duplicate: every entry
  with it is ignored.

Deleting a table turns its rule off. A rule answer can be replaced with
`devflow ledger override`, and rule answers never count as your answers when
auto-answer learns how you answer.

## `devflow start` flags

| Flag | Description |
|---|---|
| `--phase N` | Phase number to execute |
| `--agent claude\|codex\|pi` | Agent to launch |
| `--mode auto\|supervise` | `auto` can finish on a passing Validate after any configured external review. Review failures, reviewer changes and blocking findings at the cap open gates. `supervise` also requires human approval before finishing |
| `--reviewers <list>` | Override the reviewer names for this run |
| `--review-rounds <n>` | Override the review round cap for this run |
| `--no-worktree` | Run directly in the primary checkout instead of an isolated worktree (worktree is the default) |
| `--base <branch>` | Fork this run from another local branch than the configured base, and measure it against that branch. Applies to this run only |
| `--dry-run` | Check, read-only, what a real start would refuse, then print the pipeline that would run; launches and writes nothing and names the start checks it skips |

`start` removes nothing: over a leftover phase worktree, branch or run state it
refuses, naming `devflow discard --phase N`, which lists what it removes first and
refuses a branch with commits not merged into the base unless you name it; the
refusal over an incomplete run also names `devflow resume --phase N`.

```bash
devflow start --phase 3 --agent claude --mode auto
```

## Environment variables

Runtime behavior — gate notifications, timeouts, and logging — is tuned via
environment variables, not config file fields:

| Variable | Default | Purpose |
|---|---|---|
| `DEVFLOW_GATE_NOTIFY_CMD` | unset | Shell command fired once at every stop point `devflow wait` reports: a gate or question, a run's end, a stop, a failure stop or an abort (e.g. an `ntfy.sh`/desktop-notification call). Read only from the environment of the runner that `start`/`resume` launch, never from a file: a resume without it runs without notification, and a state file's `gate_notify_cmd` is ignored; empty turns it off (see OPERATIONS.md) |
| `DEVFLOW_GATE_TIMEOUT_SECS` | 259200 (3 days) | How long a supervisor waits at a gate, registered as its waiter and holding no lock. Not a deadline for answering — the gate file never expires. Past the timeout the run ends at that gate, and `devflow resume` reruns the stage and asks again, setting any unused answer aside |
| `DEVFLOW_GATE_MAX_UNATTENDED_AGE_SECS` | 259200 (3 days) | Age threshold `devflow gate sweep` uses to call a gate abandoned. Held equal to `DEVFLOW_GATE_TIMEOUT_SECS`, never shorter |
| `DEVFLOW_BASE_BRANCH` | unset | The base branch; outranks `base_branch` in `devflow.toml` and is outranked by `--base`. `devflow init` refuses while it names another branch than the one it would write |
| `DEVFLOW_CAPTURE_RETENTION` | 5 | Override capture generations retained per phase |
| `DEVFLOW_EXTERNAL_VERIFY_ENABLED` | true | Enable or disable PLAN-declared external probes |
| `DEVFLOW_TRUST_EXTERNAL_VERIFY` | unset | Exact reviewed PLAN probe commands as a JSON string array; required in addition to enabling probes |
| `RUST_LOG` | `off` | Tracing verbosity (stderr). Unset or empty prints no tracing lines; set a level such as `info` or `debug` to see them |
| `DEVFLOW_LOG_FORMAT` | plain text | Set to `json` for machine-readable log lines |

Gate metadata (`DEVFLOW_GATE_PHASE`/`DEVFLOW_GATE_STAGE`/`DEVFLOW_GATE_CONTEXT`)
is passed as environment variables to the `DEVFLOW_GATE_NOTIFY_CMD` command,
never interpolated into the command string — the notify command itself is
still `sh -c`-evaluated, so treat it like any other shell command you control.

PLAN files can be written by an agent. DevFlow therefore never executes an
`external_verify` command unless the parent DevFlow process receives the exact
reviewed commands, for example
`DEVFLOW_TRUST_EXTERNAL_VERIFY='["test -f shipped.txt"]'`. If PLAN command
bytes change after review, evaluation fails closed without executing them.

## Git-flow branch names

The production branch `main` and the `feature/phase-NN` names of phase branches
are fixed. The base branch is `develop` unless `base_branch`,
`DEVFLOW_BASE_BRANCH` or `--base` names another; it cannot be `main`.

## The full operator reference

This page only covers the "what can I configure" surface. For the complete
picture — the gate protocol, the notify hook, the `.devflow/` file
inventory, and a worked dogfood session — see
[operator reference](https://github.com/denniyahh/devflow/blob/develop/OPERATIONS.md).
