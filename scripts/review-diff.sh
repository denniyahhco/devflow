#!/usr/bin/env bash
# The cross-model review command this workspace points DevFlow's `[review] command`
# at (phase 55.1, D-06). DevFlow runs it once per review round, after Validate
# passes, with the round contract in DEVFLOW_REVIEW_* variables, stdin from
# /dev/null, and stdout and stderr in the round's command.log. It writes the D-04
# result JSON to DEVFLOW_REVIEW_RESULT and exits 0; any other exit is a review
# failure.
#
# The procedure follows the external-review skill (~/.claude/skills/external-review):
#   - a `git archive` snapshot of DEVFLOW_REVIEW_HEAD under DEVFLOW_REVIEW_DIR, removed
#     on exit, so no lane can touch the worktree (D-21);
#   - the agy, codex and pi lanes with the challenge lens, in parallel, each under
#     `timeout --foreground` with stdin from /dev/null, all in this script's process
#     group so DevFlow's group kill reaches every lane (D-05, D-06);
#   - pi skipped in DeepSeek peak hours (20:00-22:59 and 01:00-04:59 US Eastern);
#   - a lane line starting [CRITICAL] or [MAJOR] blocks; [MINOR] and [INFO] do not;
#     a finding a later round reports as resolved is `[FIXED] <title>` (D-12, D-27).
# A round that does not block and has at least DEVFLOW_REVIEW_MIN_LANES returned
# lanes gets a review note through record-external-review, which pushes only
# refs/notes/external-review (D-17, D-18). This script never pushes a branch.
#
# Workspace-only (.workspace-divergence): it names this operator's host CLIs and
# models. Knobs: REVIEW_DIFF_LANE_TIMEOUT (default 35m), REVIEW_DIFF_EASTERN_HHMM
# (overrides the Eastern clock, for tests), REVIEW_DIFF_AGY_MODEL,
# REVIEW_DIFF_CODEX_MODEL, REVIEW_DIFF_PI_MODEL.
set -euo pipefail

readonly DEFAULT_LANES=agy,codex,pi
readonly AGY_MODEL="${REVIEW_DIFF_AGY_MODEL:-gemini-4-neon-high}"
readonly CODEX_MODEL="${REVIEW_DIFF_CODEX_MODEL:-gpt-6.2-sol}"
readonly PI_MODEL="${REVIEW_DIFF_PI_MODEL:-deepseek-flash}"
readonly LANE_TIMEOUT="${REVIEW_DIFF_LANE_TIMEOUT:-35m}"
# A finding line: its first token is a severity, after optional blanks, one list
# or heading marker (`-`, `*`, `+`, `1.`, `1)`, `#`..`######`) and an opening
# `**` or `__` (#605).
readonly MARKUP_RE='^[[:space:]]*(([-*+]|[0-9]+[.)]|#{1,6})[[:space:]]+)?(\*\*|__)?'
readonly FINDING_RE="${MARKUP_RE}\\[(CRITICAL|MAJOR|MINOR|INFO)\\]"
readonly BLOCKING_RE="${MARKUP_RE}\\[(CRITICAL|MAJOR)\\]"
readonly CITATION_RE='[A-Za-z0-9_./-]+:[0-9]+'
readonly PHASE_PATTERN='^[0-9]+(\.[0-9]+)*$'

die() {
    echo "review-diff: error: $*" >&2
    exit 2
}

say() {
    echo "==> $*"
}

require_contract() {
    local name
    for name in DEVFLOW_REVIEW_RESULT DEVFLOW_REVIEW_DIR DEVFLOW_REVIEW_BASE DEVFLOW_REVIEW_FROM \
        DEVFLOW_REVIEW_HEAD DEVFLOW_REVIEW_ROUND DEVFLOW_REVIEW_CAP DEVFLOW_REVIEW_MIN_LANES \
        DEVFLOW_REVIEW_PHASE; do
        [ -n "${!name:-}" ] || die "$name is not set (DevFlow's review round sets it)"
    done
    for name in DEVFLOW_REVIEW_ROUND DEVFLOW_REVIEW_CAP DEVFLOW_REVIEW_MIN_LANES; do
        [[ "${!name}" =~ ^[0-9]+$ ]] || die "$name must be a whole number, got '${!name}'"
    done
    [[ "$DEVFLOW_REVIEW_PHASE" =~ $PHASE_PATTERN ]] ||
        die "DEVFLOW_REVIEW_PHASE must look like 55 or 55.1, got '$DEVFLOW_REVIEW_PHASE'"
    case "$DEVFLOW_REVIEW_DIR" in
        /*) ;;
        *) die "DEVFLOW_REVIEW_DIR must be an absolute path, got '$DEVFLOW_REVIEW_DIR'" ;;
    esac
    [ -d "$DEVFLOW_REVIEW_DIR" ] || die "DEVFLOW_REVIEW_DIR $DEVFLOW_REVIEW_DIR is not a directory"
    local tool
    for tool in git jq timeout tar; do
        command -v "$tool" > /dev/null 2>&1 || die "$tool is not on PATH"
    done
}

# The full commit id `$1` names; `$2` is the variable it came from.
resolve_commit() {
    local value="$1" name="$2" sha
    case "$value" in
        -*) die "$name must name a commit, got '$value'" ;;
    esac
    sha="$(git rev-parse --verify --quiet "$value^{commit}")" ||
        die "$name ($value) is not a commit in $(pwd)"
    printf '%s\n' "$sha"
}

# The US Eastern time as a base-10 number HHMM (0459 is 459, not invalid octal).
eastern_hhmm() {
    local t="${REVIEW_DIFF_EASTERN_HHMM:-$(TZ=America/New_York date +%H%M)}"
    [[ "$t" =~ ^[0-9]{4}$ ]] || die "the Eastern time must be HHMM, got '$t'"
    echo "$((10#$t))"
}

in_deepseek_peak_hours() {
    local t
    t="$(eastern_hhmm)"
    (((t >= 2000 && t < 2300) || (t >= 100 && t < 500)))
}

remove_snapshot() {
    [ -n "${SNAPSHOT:-}" ] && [ -d "$SNAPSHOT" ] || return 0
    chmod -R u+w -- "$SNAPSHOT" 2> /dev/null || true
    rm -rf -- "$SNAPSHOT"
}

# The snapshot of HEAD plus .review/{diff.patch,commits.txt,previous-report.md}.
build_snapshot() {
    remove_snapshot
    mkdir -p "$SNAPSHOT"
    if ! git archive --format=tar "$HEAD_SHA" | tar -x -C "$SNAPSHOT"; then
        die "git archive $HEAD_SHA into $SNAPSHOT failed"
    fi
    mkdir -- "$SNAPSHOT/.review" || die "the archived tree already contains .review"
    git --no-pager diff --no-color --no-ext-diff "$RANGE_FROM" "$HEAD_SHA" > "$SNAPSHOT/.review/diff.patch"
    git --no-pager log --no-color --oneline "$RANGE_FROM..$HEAD_SHA" > "$SNAPSHOT/.review/commits.txt"
    if [ -n "$PREVIOUS_REPORT" ]; then
        cp -- "$PREVIOUS_REPORT" "$SNAPSHOT/.review/previous-report.md"
    fi
}

write_prompt() {
    {
        cat << 'EOF'
You are a skeptical reviewer. Challenge the change described below. Do not
summarize or praise it. Find, with the exact file and the exact line for each:
1. Contradictions between the change and the requirements or plans it cites.
2. Unstated assumptions that would break under real use or edge loads.
3. Decisions or steps that do not survive contact with the actual codebase or tools.
4. Scope leaks (work that belongs in another phase, item, or abstraction layer).
5. Acceptance criteria or tests that are not falsifiable or have no negative control.
6. Missing edge cases, concurrency hazards, or unhandled failure modes.

Be specific and unsparing. Prefer 5 sharp, reproducible findings with file:line
citations to 20 vague ones. Where a finding is speculation, label it as speculation.

EOF
        echo "The change: phase $DEVFLOW_REVIEW_PHASE, external review round $DEVFLOW_REVIEW_ROUND of" \
            "$DEVFLOW_REVIEW_CAP, commits $RANGE_FROM..$HEAD_SHA."
        echo "The current directory is a snapshot of the tree at $HEAD_SHA. Read:"
        echo "- .review/diff.patch: the diff under review (git diff $RANGE_FROM $HEAD_SHA)"
        echo "- .review/commits.txt: the commits in that range"
        if [ -n "$PREVIOUS_REPORT" ]; then
            echo "- .review/previous-report.md: the report of the previous review round"
        fi
        echo "Read any other file in the snapshot you need. Modify no file."
        echo
        echo "Output format (a program reads it):"
        echo "- Start every open finding on its own line with [CRITICAL], [MAJOR], [MINOR] or"
        echo "  [INFO], then a one-line title and file:line. CRITICAL and MAJOR block the change;"
        echo "  MINOR and INFO do not."
        if [ -n "$PREVIOUS_REPORT" ]; then
            echo "- For each blocking finding of the previous report that this change fixes, write"
            echo "  a line starting [FIXED] followed by its title. Never put a severity tag on a"
            echo "  fixed finding."
            echo "- Report a finding of the previous report that is still open again, with its"
            echo "  severity."
            echo "- Look for regressions the fixes introduced."
        fi
        echo "- When no finding is open, end with a final line that is exactly: NO FINDINGS"
    } > "$REVIEW_DIR/prompt.txt"
}

# Sets LANE_CMD to the command for lane `$1` (the external-review skill's recipes).
lane_command() {
    case "$1" in
        agy)
            LANE_CMD=(agy --print "$PROMPT" --model "$AGY_MODEL" --effort high
                --print-timeout 30m --add-dir "$SNAPSHOT")
            ;;
        codex)
            LANE_CMD=(codex exec --skip-git-repo-check -s workspace-write -m "$CODEX_MODEL"
                -c 'model_reasoning_effort="high"' "$PROMPT")
            ;;
        pi)
            LANE_CMD=(pi --provider litellm --model "$PI_MODEL" -p "$PROMPT")
            ;;
    esac
}

# Runs lane `$1` in the snapshot, bounded, stdin closed; writes its exit status.
# `--foreground` keeps timeout in this script's process group (without it GNU
# timeout moves itself and the lane to a new group that a group kill misses).
run_lane() {
    local lane="$1" rc=0
    lane_command "$lane"
    cd "$SNAPSHOT"
    timeout --foreground --kill-after=30s "$LANE_TIMEOUT" "${LANE_CMD[@]}" < /dev/null \
        > "$REVIEW_DIR/lane-$lane.md" 2> "$REVIEW_DIR/lane-$lane.err" || rc=$?
    printf '%s\n' "$rc" > "$REVIEW_DIR/lane-$lane.exit"
}

set_outcome() {
    OUTCOME[$1]="$2"
    REASON[$1]="${3:-}"
}

# The last non-blank line of file `$1`, without leading or trailing blanks.
last_nonblank_line() {
    { grep -a '[^[:space:]]' "$1" || true; } | tail -n 1 |
        sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//'
}

classify_lane() {
    local lane="$1" out="$REVIEW_DIR/lane-$1.md" rc
    rc="$(cat "$REVIEW_DIR/lane-$lane.exit" 2> /dev/null || true)"
    if [ -z "$rc" ]; then
        set_outcome "$lane" dropped "no exit status"
    elif [ "$rc" = 124 ] || [ "$rc" = 137 ]; then
        set_outcome "$lane" dropped "timed out after $LANE_TIMEOUT"
    elif [ "$rc" != 0 ]; then
        set_outcome "$lane" dropped "exit $rc"
    elif ! grep -aq '[^[:space:]]' "$out"; then
        set_outcome "$lane" dropped "empty output"
    elif grep -aEq "$FINDING_RE" "$out"; then
        set_outcome "$lane" findings
    elif [ "$(last_nonblank_line "$out")" = "NO FINDINGS" ]; then
        set_outcome "$lane" clean
    else
        set_outcome "$lane" dropped "no severity markers"
    fi
    if [ "${OUTCOME[$lane]}" != dropped ]; then
        CITATIONS[$lane]="$({ grep -aoE "$CITATION_RE" "$out" || true; } | wc -l | tr -d '[:space:]')"
        local line
        while IFS= read -r line; do
            line="$(printf '%s' "$line" | sed -E -e "s/${MARKUP_RE}//" \
                -e 's/^(\[[A-Z]+\])(\*\*|__)/\1/' -e 's/[[:space:]]*$//')"
            BLOCKING_FINDINGS+=("$lane: $line")
        done < <(grep -aE "$BLOCKING_RE" "$out" || true)
    fi
}

lane_json() {
    local lane="$1" citations=""
    case "${OUTCOME[$lane]}" in
        findings | clean) citations="${CITATIONS[$lane]:-0}" ;;
    esac
    jq -cn --arg name "$lane" --arg outcome "${OUTCOME[$lane]}" --arg reason "${REASON[$lane]}" \
        --arg citations "$citations" \
        '{name: $name, outcome: $outcome}
         + (if $reason == "" then {} else {reason: $reason} end)
         + (if $citations == "" then {} else {citations: ($citations | tonumber)} end)'
}

write_report() {
    local lane
    {
        echo "# External review: phase $DEVFLOW_REVIEW_PHASE, round $DEVFLOW_REVIEW_ROUND of $DEVFLOW_REVIEW_CAP"
        echo
        echo "- Range: $RANGE_FROM..$HEAD_SHA"
        echo "- HEAD: $HEAD_SHA"
        echo "- Blocking: $BLOCKING"
        echo
        echo "| Lane | Outcome | Reason | Citations |"
        echo "|------|---------|--------|-----------|"
        for lane in "${LANES[@]}"; do
            echo "| $lane | ${OUTCOME[$lane]} | ${REASON[$lane]} | ${CITATIONS[$lane]:-} |"
        done
        if [ "${#BLOCKING_FINDINGS[@]}" -gt 0 ]; then
            echo
            echo "## Blocking findings"
            echo
            printf -- '- %s\n' "${BLOCKING_FINDINGS[@]}"
        fi
        for lane in "$@"; do
            [ -f "$REVIEW_DIR/lane-$lane.md" ] || continue
            echo
            echo "## $lane"
            echo
            if grep -aq '[^[:space:]]' "$REVIEW_DIR/lane-$lane.md"; then
                cat "$REVIEW_DIR/lane-$lane.md"
            else
                echo "(no output)"
            fi
        done
    } > "$REPORT"
}

write_result() {
    local lane lanes_json
    lanes_json="$(for lane in "${LANES[@]}"; do lane_json "$lane"; done | jq -cs .)"
    jq -n --argjson blocking "$BLOCKING" --argjson lanes "$lanes_json" --arg report "$REPORT" \
        '{blocking: $blocking, lanes: $lanes, report: $report, blocking_findings: $ARGS.positional}' \
        --args "${BLOCKING_FINDINGS[@]}" > "$DEVFLOW_REVIEW_RESULT.tmp"
    mv -f -- "$DEVFLOW_REVIEW_RESULT.tmp" "$DEVFLOW_REVIEW_RESULT"
}

note_report_path() {
    local pattern="^0*${DEVFLOW_REVIEW_PHASE//./\\.}-" path
    local matches=()
    for path in "$SNAPSHOT"/.planning/phases/*; do
        [ -d "$path" ] && [[ "${path##*/}" =~ $pattern ]] || continue
        matches+=("${path##*/}")
    done
    if [ "${#matches[@]}" -eq 1 ]; then
        printf '.planning/phases/%s/%s-REVIEW-R%s.md\n' \
            "${matches[0]}" "${matches[0]%%-*}" "$DEVFLOW_REVIEW_ROUND"
    else
        case "$REVIEW_DIR" in
            */.devflow/*) printf '.devflow/%s/report.md\n' "${REVIEW_DIR#*/.devflow/}" ;;
            *) printf '.devflow/reviews/phase-%s/round-%s/report.md\n' \
                "$DEVFLOW_REVIEW_PHASE" "$DEVFLOW_REVIEW_ROUND" ;;
        esac
    fi
}

record_review_note() {
    [ "$BLOCKING" = false ] || return 0
    local lane joined path rc=0
    local returned=()
    for lane in "${LANES[@]}"; do
        case "${OUTCOME[$lane]}" in
            clean | findings) returned+=("$lane") ;;
        esac
    done
    [ "${#returned[@]}" -ge "$DEVFLOW_REVIEW_MIN_LANES" ] || return 0
    joined="$(IFS=,; printf '%s' "${returned[*]}")"
    path="$(note_report_path)"
    local note_command=(record-external-review "$HEAD_SHA" --lanes "$joined" --report "$path")
    "${note_command[@]}" < /dev/null || rc=$?
    if [ "$rc" -ne 0 ]; then
        {
            printf '\nrecord-external-review failed (exit %d). Record the note by hand:' "$rc"
            printf ' %q' "${note_command[@]}"
            printf '\n'
        } >> "$REPORT"
    fi
}

main() {
    require_contract
    REVIEW_DIR="$DEVFLOW_REVIEW_DIR"
    SNAPSHOT="$REVIEW_DIR/snapshot"
    REPORT="$REVIEW_DIR/report.md"
    trap remove_snapshot EXIT
    trap 'exit 143' TERM
    trap 'exit 130' INT

    HEAD_SHA="$(resolve_commit "$DEVFLOW_REVIEW_HEAD" DEVFLOW_REVIEW_HEAD)"
    local base_sha from_sha
    base_sha="$(resolve_commit "$DEVFLOW_REVIEW_BASE" DEVFLOW_REVIEW_BASE)"
    from_sha="$(resolve_commit "$DEVFLOW_REVIEW_FROM" DEVFLOW_REVIEW_FROM)"
    if [ "$DEVFLOW_REVIEW_ROUND" -le 1 ]; then
        RANGE_FROM="$base_sha"
        PREVIOUS_REPORT=""
    else
        RANGE_FROM="$from_sha"
        PREVIOUS_REPORT="${DEVFLOW_REVIEW_PREVIOUS_REPORT:-}"
        if [ -n "$PREVIOUS_REPORT" ] && [ ! -f "$PREVIOUS_REPORT" ]; then
            die "DEVFLOW_REVIEW_PREVIOUS_REPORT $PREVIOUS_REPORT is not a file"
        fi
    fi

    LANES=()
    declare -gA OUTCOME=() REASON=() CITATIONS=()
    BLOCKING_FINDINGS=()
    local requested name
    IFS=',' read -r -a requested <<< "${DEVFLOW_REVIEWERS:-$DEFAULT_LANES}"
    for name in "${requested[@]}"; do
        name="${name//[[:space:]]/}"
        [ -n "$name" ] && [ -z "${OUTCOME[$name]+set}" ] || continue
        LANES+=("$name")
        OUTCOME[$name]=pending
    done
    [ "${#LANES[@]}" -gt 0 ] || die "DEVFLOW_REVIEWERS names no lane"

    say "review round $DEVFLOW_REVIEW_ROUND of $DEVFLOW_REVIEW_CAP: $RANGE_FROM..$HEAD_SHA, lanes ${LANES[*]}"
    build_snapshot
    write_prompt
    PROMPT="$(cat "$REVIEW_DIR/prompt.txt")"
    rm -f -- "$DEVFLOW_REVIEW_RESULT.tmp"

    local launched=()
    for name in "${LANES[@]}"; do
        case "$name" in
            agy | codex | pi) ;;
            *)
                set_outcome "$name" dropped "unknown lane"
                continue
                ;;
        esac
        rm -f -- "$REVIEW_DIR/lane-$name.md" "$REVIEW_DIR/lane-$name.err" "$REVIEW_DIR/lane-$name.exit"
        if [ "$name" = pi ] && in_deepseek_peak_hours; then
            set_outcome "$name" skipped "DeepSeek peak hours"
            continue
        fi
        if ! command -v "$name" > /dev/null 2>&1; then
            set_outcome "$name" dropped "not installed"
            continue
        fi
        say "lane $name: running (timeout $LANE_TIMEOUT)"
        (run_lane "$name") &
        launched+=("$name")
    done
    wait
    for name in "${launched[@]}"; do
        classify_lane "$name"
        say "lane $name: ${OUTCOME[$name]}${REASON[$name]:+ (${REASON[$name]})}"
    done

    BLOCKING=false
    [ "${#BLOCKING_FINDINGS[@]}" -eq 0 ] || BLOCKING=true
    write_report "${launched[@]}"
    write_result
    record_review_note
    say "result: blocking $BLOCKING, report $REPORT"
}

main "$@"
