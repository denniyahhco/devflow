#!/usr/bin/env bash
# Run the mechanical close-out steps of a DevFlow phase from the main checkout
# of a workspace/* branch. Safe to re-run: every step skips what is already
# done, and stops with a message wherever judgment is needed.
#
# Usage:
#   scripts/close-phase.sh pr <N> [--include <sha>]...
#                                       require committed learnings, commit review reports
#                                       when present (requires jq), cut, require a recorded
#                                       external review (carrying the newest phase-commit note to
#                                       its code-identical replay),
#                                       push, open the PR, wait for checks (required
#                                       and org-ruleset workflows such as merge-guard),
#                                       print any Graphify review (optional) and the merge command.
#                                       A re-run after a fix on the phase branch adds the
#                                       fix to the open PR.
#                                       Each --include <sha> (or --include=<sha>) goes to the
#                                       cutter, to replay a commit a previous cut skipped
#   scripts/close-phase.sh finish <N>   after the operator merged the PR: merge the
#                                       phase back, sync develop, push, reinstall devflow
#
# A re-run of pr cuts again over a local PR branch only when its tip is the one this
# script's last cut left (cut.made). Once the PR branch is on the remote, a re-run replays
# the commits the phase branch gained since that cut on top of it, and pushes without force.
# Any other PR branch is refused.
#
# It never merges a PR, never runs devflow cleanup or discard, never deletes a branch, and
# removes only its own .worktrees/_close-out-push. Those steps are printed.
# State and logs live outside the repository, under
# ${XDG_STATE_HOME:-$HOME/.local/state}/devflow-close-out/<repo-hash>/<N>/.
# The only override is CLOSE_PHASE_CUTTER (the cut script, a test seam).
set -euo pipefail

# The path exclusions below are magic pathspecs; literal mode would match nothing.
unset GIT_LITERAL_PATHSPECS

readonly REMOTE=origin
readonly BASE_BRANCH=develop
readonly PUSH_TIMEOUT=45m
readonly CHECKS_TIMEOUT=90m
readonly CHECKS_SETTLE_SECONDS=30
readonly CHECKS_INTERVAL_SECONDS=30
# merge-guard's job times out at 10 minutes; 24 reads 30 s apart cover it.
readonly RULESET_CHECK_ATTEMPTS=24
readonly GRAPHIFY_BOT='graphify-labs[bot]'
readonly PUSH_WORKTREE_REL=.worktrees/_close-out-push
readonly REVIEW_NOTES_REF=refs/notes/external-review
readonly REMOTE_REVIEW_NOTES_REF=refs/notes/external-review-origin
readonly PHASE_PATTERN='^[0-9]+(\.[0-9]+)*$'
# Only the shape is checked: it keeps an option-like value out of the cutter's argv.
readonly INCLUDE_PATTERN='^[0-9a-fA-F]{4,64}$'
readonly ATTRIBUTION='🤖 Generated with [Claude Code](https://claude.com/claude-code)'

die() {
    echo "close-phase: error: $*" >&2
    exit 1
}

say() {
    echo "==> $*"
}

usage() {
    die "usage: scripts/close-phase.sh pr <N> [--include <sha>]... | finish <N>   (N like 54 or 54.2)"
}

require_prerequisites() {
    local tool
    for tool in git gh cargo devflow timeout sha256sum awk base64; do
        command -v "$tool" >/dev/null 2>&1 || die "expected '$tool' on PATH, but it was not found"
    done
}

# Sets REPO_ROOT, WORKSPACE_BRANCH, STATE_DIR, PHASE_BRANCH, PR_BRANCH, CUTTER.
init_context() {
    local git_dir common_dir repo_hash
    REPO_ROOT="$(git rev-parse --show-toplevel)" || die "not inside a git repository"
    cd "$REPO_ROOT"
    git_dir="$(git rev-parse --path-format=absolute --git-dir)"
    common_dir="$(git rev-parse --path-format=absolute --git-common-dir)"
    [ "$git_dir" = "$common_dir" ] || die "run this from the main checkout ($common_dir), not from a linked worktree"
    WORKSPACE_BRANCH="$(git symbolic-ref --short HEAD 2>/dev/null || true)"
    [[ "$WORKSPACE_BRANCH" == workspace/* ]] || die "expected a workspace/* branch checked out, found '${WORKSPACE_BRANCH:-detached HEAD}'"
    if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
        die "expected a clean working tree on $WORKSPACE_BRANCH; commit or stash first"
    fi
    repo_hash="$(printf '%s' "$REPO_ROOT" | sha256sum | cut -c1-12)"
    STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/devflow-close-out/$repo_hash/$PHASE"
    mkdir -p "$STATE_DIR"
    PHASE_BRANCH="feature/phase-$PHASE"
    PR_BRANCH="$PHASE_BRANCH-pr"
    CUTTER="${CLOSE_PHASE_CUTTER:-$REPO_ROOT/scripts/cut-pr-branch.sh}"
}

state_get() {
    sed -n "/^$2=/{s/^$2=//p;q;}" "$STATE_DIR/$1"
}

# Runs a command with output shown and appended to the step log; returns its exit code,
# or 1 when only the log failed. It reports the two apart: LOGGED_STATUS is the command's
# exit code (empty when the log could not be created, so the command never ran) and
# LOG_WRITE_FAILED is 1 when the log could not be written.
# PIPESTATUS is read in the `||` branch, the first command after the pipeline: anything
# later (even `true`) replaces it, and the step would read as success. The log must be
# writable: cut_step reads the cutter's warnings back from it, so a lost log fails the step.
run_logged() {
    local log="$1" st=(0 0)
    shift
    LOGGED_STATUS=""
    LOG_WRITE_FAILED=0
    if ! : >"$STATE_DIR/$log"; then
        LOG_WRITE_FAILED=1
        echo "close-phase: error: could not write $STATE_DIR/$log" >&2
        return 1
    fi
    "$@" 2>&1 | tee -a "$STATE_DIR/$log" || st=("${PIPESTATUS[@]}")
    LOGGED_STATUS="${st[0]}"
    if [ "${st[1]}" -ne 0 ]; then
        LOG_WRITE_FAILED=1
        echo "close-phase: error: could not write $STATE_DIR/$log" >&2
    fi
    [ "${st[0]}" -eq 0 ] || return "${st[0]}"
    [ "$LOG_WRITE_FAILED" -eq 0 ] || return 1
}

# in_dir <dir> <command...>: runs the command with <dir> as its working directory.
in_dir() {
    local dir="$1"
    shift
    (cd "$dir" && "$@")
}

branch_tip() {
    git rev-parse --verify -q "refs/heads/$1" || true
}

remote_tip() {
    local out
    out="$(git ls-remote "$REMOTE" "refs/heads/$1")" || die "cannot reach $REMOTE to read refs/heads/$1"
    printf '%s\n' "$out" | cut -f1
}

# ---- pr: preflight ----------------------------------------------------------

verification_path() {
    local escaped="${PHASE//./\\.}" matches
    mapfile -t matches < <(git ls-tree -r --name-only "$PHASE_BRANCH" |
        grep -E "^\.planning/phases/0*${escaped}-[^/]+/0*${escaped}-VERIFICATION\.md$" || true)
    [ "${#matches[@]}" -eq 1 ] ||
        die "expected exactly one 0*$PHASE-VERIFICATION.md on $PHASE_BRANCH, found ${#matches[@]}"
    printf '%s\n' "${matches[0]}"
}

# Close-out docs commit on the phase branch before the cut: a commit made after it
# moves the source tip, so the next run cuts again and the review note on the replay is lost.
require_learnings() {
    local escaped="${PHASE//./\\.}"
    grep -Eq "^\.planning/phases/0*${escaped}-[^/]+/0*${escaped}-LEARNINGS\.md$" \
        < <(git ls-tree -r --name-only "$PHASE_BRANCH") ||
        die "expected a committed $PHASE-LEARNINGS.md on $PHASE_BRANCH; run /gsd-extract-learnings $PHASE and commit it before the cut (see the phase-close skill)"
    say "Learnings on $PHASE_BRANCH: committed"
}

verification_status() {
    git show "$PHASE_BRANCH:$1" | awk '
        /^---[[:space:]]*$/ { fences++; next }
        fences == 1 && !done && /^status:/ { sub(/^status:[[:space:]]*/, ""); gsub(/["'"'"' \r]/, ""); print; done = 1 }'
}

preflight_pr() {
    local path status
    git rev-parse --verify -q "refs/heads/$PHASE_BRANCH" >/dev/null || die "expected branch $PHASE_BRANCH, but it does not exist"
    path="$(verification_path)"
    status="$(verification_status "$path")"
    [ "$status" = passed ] || die "$path on $PHASE_BRANCH has status '${status:-<none>}', expected 'passed'"
    say "Verification on $PHASE_BRANCH: passed"
    require_learnings
    if [ -z "$(git config core.hooksPath || true)" ]; then
        die "core.hooksPath is unset, so a push would skip the pre-push hook; set it to scripts/hooks first"
    fi
}

# ---- pr: cut ----------------------------------------------------------------

cut_approved() {
    [ -f "$STATE_DIR/cut.ok" ] || return 1
    [ "$(state_get cut.ok source)" = "$1" ] && [ "$(state_get cut.ok pr_branch)" = "$(branch_tip "$PR_BRANCH")" ]
}

phase_worktree() {
    local path="$REPO_ROOT/.worktrees/phase-$PHASE" registered
    registered="$(git worktree list --porcelain | awk -v p="$path" '
        index($0, "worktree ") == 1 { current = substr($0, 10) }
        index($0, "branch ") == 1 && current == p { print substr($0, 8) }')"
    [ "$registered" = "refs/heads/$PHASE_BRANCH" ] ||
        die "expected $path registered as a worktree of $PHASE_BRANCH; create it with scripts/phase-worktree.sh $PHASE"
    printf '%s\n' "$path"
}

# A cap approval does not create a review note. Use the phase's last started
# round to exclude approvals left in the append-only log by an earlier run.
remind_cap_approval() {
    local state="$1" round="$2" report="$3" dest="$4"
    local log="$REPO_ROOT/.devflow/events.jsonl" lanes head
    [ -f "$log" ] || return 0
    lanes="$(jq -Rren --arg phase "$PHASE" --arg report "$report" '
        [inputs | fromjson? | objects | select((.phase | tostring) == $phase)] as $events
        | ([$events[].event] | rindex("review_started")) as $started
        | select($started != null)
        | $events[($started + 1):] as $round
        | select(any($round[]; .event == "review_cap_approved" and .report == $report))
        | [$round[] | select(.event == "review_finished" and .report == $report)
            | .lanes[]? | select(.outcome == "clean" or .outcome == "findings")
            | .name | strings | select(test("^[A-Za-z0-9_-]+$"))]
        | unique | join(",")' "$log")" || return 0
    # An empty string is a successful jq result when only the approval survives.
    [ -n "$lanes" ] || lanes='<lanes that returned>'
    head="$(jq -r '.review_head // empty' "$state")" || head=""
    [[ "$head" =~ ^([a-f0-9]{40}|[a-f0-9]{64})$ ]] || head='<reviewed commit>'
    printf '==> Review reports: round %s finished on a cap approval. Record its review note by hand (D-17, D-21): record-external-review %s --lanes %s --report %q\n' \
        "$round" "$head" "$lanes" "$dest"
}

copy_review_reports() {
    local escaped="${PHASE//./\\.}" candidate
    local matches=()
    for candidate in "$REPO_ROOT"/.devflow/reviews/phase-*; do
        [ -d "$candidate" ] && [[ "${candidate##*/}" =~ ^phase-0*${escaped}$ ]] || continue
        matches+=("$candidate")
    done
    if [ "${#matches[@]}" -eq 0 ]; then
        say "Review reports: none under .devflow/reviews for phase $PHASE; nothing to copy"
        return
    fi
    [ "${#matches[@]}" -eq 1 ] ||
        die "found more than one review directory for phase $PHASE"

    local review_dir="${matches[0]}" padded state
    padded="${review_dir##*/phase-}"
    state="$REPO_ROOT/.devflow/state-$padded.json"
    if [ ! -f "$state" ]; then
        say "Review reports: no run state for phase $PHASE; nothing to copy"
        return
    fi
    command -v jq >/dev/null 2>&1 || die "expected 'jq' on PATH to read the review report list"
    local finished entries
    finished="$(jq -r '.finished == true' "$state")" || die "cannot read run state for phase $PHASE"
    if [ "$finished" != true ]; then
        say "Review reports: the phase's run has not finished; nothing to copy"
        return
    fi
    entries="$(jq -r '(.review_reports // [])[] |
        if type == "string" and length > 0 and (test("[[:cntrl:]]") | not)
        then . else "<invalid report path>" end' "$state")" ||
        die "cannot read the review report list for phase $PHASE"
    if [ -z "$entries" ]; then
        say "Review reports: none accepted for phase $PHASE; nothing to copy"
        return
    fi

    local path dir prefix wt
    path="$(verification_path)"
    dir="${path%/*}"
    prefix="${dir##*/}"
    prefix="${prefix%%-*}"
    wt="$(phase_worktree)"
    [ "$(realpath -e -- "$wt/$dir")" = "$wt/$dir" ] ||
        die "expected a regular phase directory at $wt/$dir"
    local round=0 entry round_path src dest resolved last_dest="" last_report="" admissible=0
    local copied=() sources=()
    while IFS= read -r entry; do
        round=$((round + 1))
        last_dest=""
        round_path=".devflow/reviews/phase-$padded/round-$round"
        src="$REPO_ROOT/$entry"
        if [[ "$entry" != "$round_path/"* || "/$entry/" == */../* ]] ||
            [ ! -f "$src" ] || [ -L "$src" ] ||
            [ "$(realpath -e -- "$REPO_ROOT/$round_path")" != "$REPO_ROOT/$round_path" ] ||
            ! resolved="$(realpath -e -- "$src")" || [[ "$resolved" != "$REPO_ROOT/$round_path/"* ]]; then
            say "Review reports: round $round report $entry is outside its round directory or missing; skipped"
            continue
        fi
        dest="$dir/$prefix-REVIEW-R$round.md"
        last_dest="$dest"
        last_report="$entry"
        admissible=$((admissible + 1))
        [ ! -L "$wt/$dest" ] || die "review report destination is a symlink: $dest"
        if [ -e "$wt/$dest" ] && [ ! -f "$wt/$dest" ]; then
            die "review report destination is not a regular file: $dest"
        fi
        if [ -f "$wt/$dest" ]; then
            if cmp -s -- "$src" "$wt/$dest"; then
                if git -C "$wt" diff --quiet HEAD -- "$dest" &&
                    git -C "$wt" ls-files --error-unmatch -- "$dest" >/dev/null 2>&1; then
                    continue
                fi
            elif ! git -C "$wt" ls-files --error-unmatch -- "$dest" >/dev/null 2>&1 ||
                ! git -C "$wt" diff --quiet -- "$dest" ||
                ! git -C "$wt" diff --cached --quiet HEAD -- "$dest"; then
                die "review report destination has local edits: $dest"
            fi
        fi
        sources+=("$src")
        copied+=("$dest")
    done <<< "$entries"

    local i
    for i in "${!copied[@]}"; do
        cp -- "${sources[i]}" "$wt/${copied[i]}"
    done

    if [ "${#copied[@]}" -gt 0 ]; then
        for dest in "${copied[@]}"; do
            [ -f "$wt/$dest" ] && [ ! -L "$wt/$dest" ] ||
                die "review report destination is not a regular file: $dest"
        done
        git -C "$wt" add -- "${copied[@]}"
        git -C "$wt" commit -q -m "docs($PHASE): add external review round reports" -- "${copied[@]}"
        printf '==> Review reports: committed %s\n' "${copied[@]}"
        say "Review reports: these are the report paths the rounds' review notes name"
    elif [ "$admissible" -gt 0 ]; then
        say "Review reports: already committed on $PHASE_BRANCH"
    fi
    if [ -n "$last_dest" ]; then
        remind_cap_approval "$state" "$round" "$last_report" "$last_dest"
    fi
}

# Accepts no PR branch, or a local one whose tip is the one this script's last cut
# left (cut.made): the cutter resets it. One on the remote is refused, since cutting
# over it would need a force-push. The remote tip is read on its own line so an
# unreachable remote stops the script instead of reading as no branch.
reject_unapproved_pr_branch() {
    local local_tip remote
    local_tip="$(branch_tip "$PR_BRANCH")"
    remote="$(remote_tip "$PR_BRANCH")"
    [ -n "$local_tip" ] || [ -n "$remote" ] || return 0
    if [ -z "$remote" ] && [ -f "$STATE_DIR/cut.made" ] && [ "$(state_get cut.made pr_branch)" = "$local_tip" ]; then
        say "Cut: cutting again over $PR_BRANCH, which this script cut"
        return 0
    fi
    die "a PR branch $PR_BRANCH exists that this script did not approve; inspect it, delete it yourself, and re-run"
}

# Drops skipped-commit lines for commits the workspace branch already has: they never
# reach develop under their own ids and are not the phase's to replay. The test is against
# the branch, not a merge base: with develop merged into both branches there are several,
# and git merge-base prints one (#664). Keeps every other line, and any id git cannot resolve.
phase_problems() {
    local line sha
    while IFS= read -r line; do
        sha="$(sed -nE 's/^ *skipped ([0-9a-f]+) .*/\1/p' <<<"$line")"
        if [ -n "$sha" ] && git merge-base --is-ancestor "$sha" "$WORKSPACE_BRANCH" 2>/dev/null; then
            continue
        fi
        printf '%s\n' "$line"
    done
}

# write_state <name> <source> <PR branch tip>: replaces the file whole, so an interrupted
# run leaves the old one or the new one, never part of one.
write_state() {
    printf 'source=%s\npr_branch=%s\n' "$2" "$3" >"$STATE_DIR/$1.tmp"
    mv -f -- "$STATE_DIR/$1.tmp" "$STATE_DIR/$1"
}

# pr_branch_takes_fixes <remote tip>: succeeds when new phase commits can go on top of the
# PR branch. The remote must be exactly a cut this script recorded: the one it last pushed
# (cut.pushed), or cut.ok when a run was killed between its push and that record. The local
# branch must be that cut or a later replay that was not pushed (cut.made). Sets
# PUSHED_SOURCE and PUSHED_TIP to the cut on the remote and LOCAL_TIP to the local branch.
pr_branch_takes_fixes() {
    local remote="$1" file
    [ -n "$remote" ] || return 1
    for file in cut.pushed cut.ok; do
        [ -f "$STATE_DIR/$file" ] && [ "$(state_get "$file" pr_branch)" = "$remote" ] || continue
        PUSHED_SOURCE="$(state_get "$file" source)"
        PUSHED_TIP="$remote"
        LOCAL_TIP="$(branch_tip "$PR_BRANCH")"
        [ "$LOCAL_TIP" = "$remote" ] && return 0
        [ -n "$LOCAL_TIP" ] && [ -f "$STATE_DIR/cut.made" ] &&
            [ "$(state_get cut.made pr_branch)" = "$LOCAL_TIP" ]
        return
    done
    return 1
}

# read_never_upstream <phase tip>: sets NEVER_UPSTREAM to pathspecs excluding what
# cut-pr-branch.sh never replays: its FORBIDDEN_PATHS and that commit's `only` paths. The manifest is read with a
# here-string, as the cutter does, so a last line without a newline counts.
read_never_upstream() {
    local source="$1"
    local builtin listed manifest="" kind entry
    local paths=()
    builtin="$(sed -n 's/^FORBIDDEN_PATHS=(\(.*\))$/\1/p' "$REPO_ROOT/scripts/cut-pr-branch.sh")"
    read -r -a paths <<<"$builtin"
    [ "${#paths[@]}" -gt 0 ] || die "could not read FORBIDDEN_PATHS from scripts/cut-pr-branch.sh"
    listed="$(git ls-tree --name-only "$source" -- .workspace-divergence)"
    if [ -n "$listed" ]; then
        manifest="$(git show "$source:.workspace-divergence")"
    fi
    while read -r kind entry _; do
        [ "$kind" != only ] || [ -z "$entry" ] || paths+=("$entry")
    done <<<"$manifest"
    NEVER_UPSTREAM=()
    for entry in "${paths[@]}"; do
        NEVER_UPSTREAM+=(":(top,exclude,literal)${entry%/}")
    done
}

# replay_fixes <phase tip>: puts every commit the phase branch gained since the cut on the
# remote on top of that cut, minus its never-upstream paths (#666). An earlier replay that
# was not pushed is replaced. The commits are built on a detached HEAD, so the PR branch
# moves only when all of them applied. Each git answer is read on its own line: inside a
# test or before `||`, a git failure would read as an answer.
replay_fixes() {
    local source="$1" path="$REPO_ROOT/$PUSH_WORKTREE_REL" patch="$STATE_DIR/fix.patch"
    local merges worktrees holder commits commit new tree head_tree count=0
    git merge-base --is-ancestor "$PUSHED_SOURCE" "$source" ||
        die "$PHASE_BRANCH was rewritten since $PR_BRANCH was cut from $PUSHED_SOURCE, so its new commits cannot be told apart; put the fix on $PR_BRANCH yourself"
    merges="$(git rev-list --merges "$PUSHED_SOURCE..$source")"
    [ -z "$merges" ] ||
        die "$PHASE_BRANCH gained a merge commit since $PR_BRANCH was cut from $PUSHED_SOURCE; replay handles plain commits only, so put the fix on $PR_BRANCH yourself"
    [ "${#INCLUDE_ARGS[@]}" -eq 0 ] || say "Fixes: --include is not needed here; every new commit is replayed"
    read_never_upstream "$source"
    commits="$(git rev-list --reverse "$PUSHED_SOURCE..$source")"
    remove_push_worktree
    worktrees="$(git worktree list --porcelain)"
    holder="$(awk -v b="branch refs/heads/$PR_BRANCH" '
        index($0, "worktree ") == 1 { current = substr($0, 10) }
        $0 == b { print current }' <<<"$worktrees")"
    [ -z "$holder" ] ||
        die "$PR_BRANCH is checked out in $holder, which would be left out of step; switch that worktree to another branch and re-run"
    trap remove_push_worktree EXIT
    git worktree add --quiet --detach "$path" "$PUSHED_TIP"
    for commit in $commits; do
        git diff-tree -p --binary --full-index --no-renames --no-ext-diff --no-textconv \
            "$commit^" "$commit" -- ':(top)' "${NEVER_UPSTREAM[@]}" >"$patch"
        [ -s "$patch" ] || continue
        git -C "$path" apply --index --3way --whitespace=nowarn "$patch" ||
            die "$commit does not apply to $PR_BRANCH, which is unchanged; put the fix on it yourself"
        tree="$(git -C "$path" write-tree)"
        head_tree="$(git -C "$path" rev-parse 'HEAD^{tree}')"
        [ "$tree" != "$head_tree" ] || continue
        git -C "$path" -c core.hooksPath=/dev/null commit --quiet --no-verify -C "$commit"
        count=$((count + 1))
    done
    new="$(git -C "$path" rev-parse HEAD)"
    remove_push_worktree
    trap - EXIT
    # In this order a run killed at any point leaves the PR branch at the cut on the remote
    # or at the one cut.made records, and pr_branch_takes_fixes accepts both. cut.pushed is
    # written before cut.ok is replaced, since cut.ok may be its only record so far. The
    # branch moves only from the tip that was checked.
    write_state cut.pushed "$PUSHED_SOURCE" "$PUSHED_TIP"
    git update-ref "refs/heads/$PR_BRANCH" "$PUSHED_TIP" "$LOCAL_TIP"
    write_state cut.made "$source" "$new"
    git update-ref "refs/heads/$PR_BRANCH" "$new" "$PUSHED_TIP"
    write_state cut.ok "$source" "$new"
    say "Fixes: replayed $count commit(s) made since the cut onto $PR_BRANCH ($PUSHED_TIP..$new)"
    [ "$count" -eq 0 ] ||
        say "Fixes: an earlier review note still satisfies the note check below, so make sure these commits were reviewed too"
}

# Prints the step after which a re-run of pr goes on: a re-run cuts again over a local
# PR branch whose tip cut.made records (reject_unapproved_pr_branch) and refuses any
# other, so a PR branch the cutter left without a record must be deleted first.
rerun_step() {
    local tip rerun="re-run scripts/close-phase.sh pr $PHASE${INCLUDE_ARGS[*]+ ${INCLUDE_ARGS[*]}}"
    tip="$(branch_tip "$PR_BRANCH")"
    if [ -n "$tip" ] && ! { [ -f "$STATE_DIR/cut.made" ] && [ "$(state_get cut.made pr_branch)" = "$tip" ]; }; then
        printf 'delete %s, which this script has no record of cutting (git branch -D %s), then %s' \
            "$PR_BRANCH" "$PR_BRANCH" "$rerun"
    else
        printf 'then %s' "$rerun"
    fi
}

# cut.made records every cut this script made (it lets a re-run cut again over the
# PR branch); cut.ok records only a cut with no problems, and alone lets pr push.
# cut.made needs only the cutter's exit status, so it is written even when the log failed.
cut_step() {
    local source remote worktree rc=0 problems="" lines grc=0 pr_tip log="$STATE_DIR/cut.log" fix_log cutter_status
    source="$(git rev-parse "$PHASE_BRANCH")"
    if cut_approved "$source"; then
        say "Cut: skipped, $PR_BRANCH already cut from $source"
        return
    fi
    remote="$(remote_tip "$PR_BRANCH")"
    if pr_branch_takes_fixes "$remote"; then
        replay_fixes "$source"
        return
    fi
    reject_unapproved_pr_branch
    worktree="$(phase_worktree)"
    say "Cut: running $CUTTER --phase $PHASE${INCLUDE_ARGS[*]+ ${INCLUDE_ARGS[*]}} in $worktree"
    run_logged cut.log in_dir "$worktree" "$CUTTER" --phase "$PHASE" ${INCLUDE_ARGS[@]+"${INCLUDE_ARGS[@]}"} || rc=$?
    pr_tip="$(branch_tip "$PR_BRANCH")"
    if [ "$LOGGED_STATUS" = 0 ] && [ -n "$pr_tip" ]; then
        write_state cut.made "$source" "$pr_tip"
    fi
    fix_log="make $log a file this script can write and read (remove it if it is not one)"
    if [ "$LOG_WRITE_FAILED" -eq 1 ]; then
        cutter_status="did not run"
        [ -z "$LOGGED_STATUS" ] || cutter_status="exited $LOGGED_STATUS"
        die "could not write the cut log $log (the cutter $cutter_status), so the cut is unchecked; $fix_log, $(rerun_step)"
    fi
    [ "$rc" -eq 0 ] || die "the cut exited $rc; log: $log; fix what it reports, $(rerun_step)"
    lines="$(grep -E '^ *skipped [0-9a-f]+ |warning: these paths do not match' "$log")" || grc=$?
    # grep exits 1 on no match (a clean cut); anything above 1 means the log was not read.
    [ "$grc" -le 1 ] || die "could not read the cut log $log (grep exited $grc), so the cut is unchecked; $fix_log, $(rerun_step)"
    [ -z "$lines" ] || problems="$(phase_problems <<<"$lines" || true)"
    if [ -n "$problems" ]; then
        printf '%s\n' "$problems" >&2
        die "the cut left out commits or reported paths that differ; re-run with scripts/close-phase.sh pr $PHASE --include <sha> for each commit to replay, or resolve them yourself. Log: $STATE_DIR/cut.log"
    fi
    [ -n "$(branch_tip "$PR_BRANCH")" ] || die "the cut reported success but $PR_BRANCH does not exist"
    write_state cut.ok "$source" "$(branch_tip "$PR_BRANCH")"
}

# ---- pr: push ---------------------------------------------------------------

remove_push_worktree() {
    local path="$REPO_ROOT/$PUSH_WORKTREE_REL"
    if git worktree list --porcelain | grep -xF "worktree $path" >/dev/null; then
        git worktree remove --force "$path"
    fi
}

# push_branch <checkout dir> <branch> <log name>
push_branch() {
    local rc=0
    run_logged "$3" timeout "$PUSH_TIMEOUT" git -C "$1" push -u "$REMOTE" "$2" || rc=$?
    [ "$rc" -eq 0 ] || die "pushing $2 exited $rc; log: $STATE_DIR/$3; record it in .planning/user/CI-FAILURES.md"
}

# The org merge-guard refuses a PR in which no commit carries a recorded external
# review, so refuse before pushing one rather than after its checks have run. The
# guard reads the notes on $REMOTE, so this reads them there too, not the local ref.
# The cut replays commits under new ids, so a note on the phase branch never counts.
require_review_note() {
    local rc=0 commits commit
    local hint="review $PR_BRANCH, then run record-external-review <commit on $PR_BRANCH> --lanes <lanes> --report <path> (it publishes the note) and re-run"
    git fetch --quiet --no-tags "$REMOTE" "$BASE_BRANCH" || die "could not fetch $REMOTE/$BASE_BRANCH to find the PR's commits"
    git ls-remote --exit-code "$REMOTE" "$REVIEW_NOTES_REF" >/dev/null || rc=$?
    case "$rc" in
    0) git fetch --quiet --no-tags "$REMOTE" "+$REVIEW_NOTES_REF:$REMOTE_REVIEW_NOTES_REF" ||
        die "could not fetch $REVIEW_NOTES_REF from $REMOTE" ;;
    2) die "$REMOTE has no $REVIEW_NOTES_REF, so merge-guard would refuse the PR; $hint" ;;
    *) die "could not read $REVIEW_NOTES_REF on $REMOTE (git ls-remote exit $rc)" ;;
    esac
    commits="$(git rev-list "refs/remotes/$REMOTE/$BASE_BRANCH..$PR_BRANCH")" ||
        die "could not list the commits in $REMOTE/$BASE_BRANCH..$PR_BRANCH"
    for commit in $commits; do
        if git notes --ref="$REMOTE_REVIEW_NOTES_REF" show "$commit" >/dev/null 2>&1; then
            say "External review: recorded on $REMOTE for $commit"
            return
        fi
    done
    carry_review_note "$commits" && return
    die "no commit in $REMOTE/$BASE_BRANCH..$PR_BRANCH carries an external-review note on $REMOTE, so merge-guard would refuse the PR; $hint"
}

# The cut replays commits under new ids, so a note on a reviewed phase commit is left
# behind. Carries the newest such note to the PR commit whose tree matches the reviewed
# commit's outside .planning/ (the same code), and publishes it on $REMOTE. Returns 1
# when no reviewed phase commit has a code-identical replay.
carry_review_note() {
    local pr_commits="$1" reviewed replay note
    for reviewed in $(git rev-list "refs/remotes/$REMOTE/$BASE_BRANCH..$PHASE_BRANCH"); do
        note="$(git notes --ref="$REMOTE_REVIEW_NOTES_REF" show "$reviewed" 2>/dev/null)" || continue
        for replay in $pr_commits; do
            git diff --quiet "$reviewed" "$replay" -- . ':(exclude).planning' 2>/dev/null || continue
            git notes --ref="$REMOTE_REVIEW_NOTES_REF" add -f \
                -m "$note" -m "carried-from: $reviewed (code-identical replay, by close-phase.sh)" "$replay" ||
                die "could not write the carried review note on $replay"
            git push --quiet --no-verify "$REMOTE" "$REMOTE_REVIEW_NOTES_REF:$REVIEW_NOTES_REF" ||
                die "could not publish the carried review note to $REMOTE"
            say "External review: carried from $reviewed to its code-identical replay $replay on $REMOTE"
            return 0
        done
        return 1
    done
    return 1
}

# Pushes the approved cut, only over nothing or over the cut this script last pushed, and
# records it as cut.pushed, the base for later fixes.
push_pr_branch() {
    local path="$REPO_ROOT/$PUSH_WORKTREE_REL" source tip remote
    source="$(state_get cut.ok source)"
    tip="$(state_get cut.ok pr_branch)"
    remove_push_worktree
    remote="$(remote_tip "$PR_BRANCH")"
    if [ "$remote" = "$tip" ]; then
        say "Push: skipped, $REMOTE already has $PR_BRANCH at its tip"
        write_state cut.pushed "$source" "$tip"
        return
    fi
    if [ -n "$remote" ] && { [ ! -f "$STATE_DIR/cut.pushed" ] || [ "$(state_get cut.pushed pr_branch)" != "$remote" ]; }; then
        die "$REMOTE has $PR_BRANCH at $remote, a tip that this script did not push; find out who moved it before you re-run"
    fi
    trap remove_push_worktree EXIT
    git worktree add --quiet "$path" "$PR_BRANCH"
    say "Push: $PR_BRANCH from $path (pre-push hook runs here)"
    push_branch "$path" "$PR_BRANCH" push.log
    write_state cut.pushed "$source" "$tip"
    remove_push_worktree
    trap - EXIT
}

# ---- pr: pull request -------------------------------------------------------

roadmap_field() {
    git show "$PHASE_BRANCH:.planning/ROADMAP.md" | awk -v heading="### Phase $PHASE:" -v want="$1" '
        stop { next }
        index($0, heading) == 1 {
            found = 1
            if (want == "name") { sub(/^[^:]*:[[:space:]]*/, ""); print; stop = 1 }
            next
        }
        found && /^### / { stop = 1; next }
        found && want == "goal" && /^\*\*Goal(\*\*:|:\*\*)/ {
            sub(/^\*\*Goal(\*\*:|:\*\*)[[:space:]]*/, ""); print; stop = 1
        }'
}

find_open_pr() {
    gh pr list --head "$PR_BRANCH" --state open --json number --jq '.[0].number // empty'
}

create_pr() {
    local name goal
    name="$(roadmap_field name)"
    goal="$(roadmap_field goal)"
    [ -n "$name" ] || die "no '### Phase $PHASE:' heading in .planning/ROADMAP.md on $PHASE_BRANCH, so the PR has no title"
    gh pr create --base "$BASE_BRANCH" --head "$PR_BRANCH" --title "Phase $PHASE: $name" \
        --body "$(printf '%s\n\nVerification: passed\n\n%s\n' "$goal" "$ATTRIBUTION")"
}

ensure_pr() {
    local head tip
    PR_NUMBER="$(find_open_pr)"
    if [ -z "$PR_NUMBER" ]; then
        create_pr
        PR_NUMBER="$(find_open_pr)"
        [ -n "$PR_NUMBER" ] || die "created a PR for $PR_BRANCH but gh lists no open PR for it"
    fi
    head="$(gh pr view "$PR_NUMBER" --json headRefOid --jq .headRefOid)"
    tip="$(branch_tip "$PR_BRANCH")"
    [ "$head" = "$tip" ] || die "PR #$PR_NUMBER head $head does not match local $PR_BRANCH tip $tip; push or reset first"
    PR_HEAD="$head"
    say "PR #$PR_NUMBER at $PR_HEAD"
}

# ---- pr: checks, Graphify ---------------------------------------------------

wait_for_required_checks() {
    local rc=0 lines count failing head
    sleep "$CHECKS_SETTLE_SECONDS"
    run_logged checks.log timeout "$CHECKS_TIMEOUT" gh pr checks "$PR_NUMBER" --required --watch \
        --interval "$CHECKS_INTERVAL_SECONDS" || rc=$?
    lines="$(gh pr checks "$PR_NUMBER" --required --json name,bucket --jq '.[] | .name + "\t" + .bucket' || true)"
    count="$(printf '%s\n' "$lines" | grep -c . || true)"
    [ "$count" -ge 1 ] || die "gh reports no required checks for PR #$PR_NUMBER (watch exited $rc); a pass over zero checks proves nothing"
    failing="$(printf '%s\n' "$lines" | awk -F'\t' 'NF && $2 != "pass"')"
    [ -z "$failing" ] || die "required checks not passing on PR #$PR_NUMBER (watch exited $rc): $(printf '%s' "$failing" | tr '\t\n' ' ;')"
    head="$(gh pr view "$PR_NUMBER" --json headRefOid --jq .headRefOid)"
    [ "$head" = "$PR_HEAD" ] || die "PR #$PR_NUMBER head moved from $PR_HEAD to $head while checks ran; re-run"
    say "Checks: $count required check(s) passed at $PR_HEAD"
}

# Names the workflows an org ruleset requires on $BASE_BRANCH (merge-guard today),
# one per line. gh pr checks --required does not list these.
ruleset_workflow_names() {
    local rules id path ref repo name
    rules="$(gh api "repos/{owner}/{repo}/rules/branches/$BASE_BRANCH" \
        --jq '.[] | select(.type == "workflows") | .parameters.workflows[] | [.repository_id, .path, .ref] | @tsv')" ||
        die "could not read the rules on $BASE_BRANCH"
    while IFS=$'\t' read -r id path ref; do
        [ -n "$id" ] || continue
        repo="$(gh api "repositories/$id" --jq .full_name)" || die "could not resolve repository $id for $path"
        name="$(gh api "repos/$repo/contents/$path?ref=$ref" --jq .content | base64 -d |
            awk '!found && /^name:/ { sub(/^name:[[:space:]]*/, ""); print; found = 1 }')" ||
            die "could not read the name of $repo/$path"
        [ -n "$name" ] || die "$repo/$path has no top-level name:"
        printf '%s\n' "$name"
    done <<<"$rules"
}

# Waits for the checks of every ruleset-required workflow; each must report and pass.
wait_for_ruleset_workflows() {
    local names name attempt bucket
    names="$(ruleset_workflow_names)"
    if [ -z "$names" ]; then
        say "Ruleset workflows: none required on $BASE_BRANCH"
        return
    fi
    while IFS= read -r name; do
        for ((attempt = 1; ; attempt++)); do
            bucket="$(gh pr checks "$PR_NUMBER" --json workflow,bucket \
                --jq ".[] | select(.workflow == \"$name\") | .bucket" | awk 'NF' | sort -u | tr '\n' ' ')"
            case "$bucket" in
            *pending* | "") ;;
            "pass ") break ;;
            *) die "ruleset workflow '$name' is not passing on PR #$PR_NUMBER ($bucket), so the merge would be refused" ;;
            esac
            [ "$attempt" -lt "$RULESET_CHECK_ATTEMPTS" ] ||
                die "ruleset workflow '$name' reported ${bucket:-no check} on PR #$PR_NUMBER after $attempt reads"
            sleep "$CHECKS_INTERVAL_SECONDS"
        done
        say "Ruleset workflow '$name' passed at $PR_HEAD"
    done <<<"$names"
}

# Optional (operator, 2026-12-09): print a Graphify review if one is already
# posted; never wait for one. The free plan allows 10 reviews a month.
report_graphify_review() {
    local reviews
    reviews="$(gh api "repos/{owner}/{repo}/pulls/$PR_NUMBER/reviews" --paginate \
        --jq ".[] | select(.user.login == \"$GRAPHIFY_BOT\" and .commit_id == \"$PR_HEAD\") | .body" || true)"
    if [ -n "$reviews" ]; then
        echo "Graphify review of $PR_HEAD:"
        printf '%s\n' "$reviews"
    else
        echo "Graphify: no $GRAPHIFY_BOT review of $PR_HEAD (optional; not waited for)"
    fi
}

run_pr() {
    local source
    preflight_pr
    copy_review_reports
    cut_step
    require_review_note
    push_pr_branch
    ensure_pr
    wait_for_required_checks
    wait_for_ruleset_workflows
    report_graphify_review
    source="$(state_get cut.ok source)"
    printf 'number=%s\nhead=%s\nphase_tip=%s\n' "$PR_NUMBER" "$PR_HEAD" "$source" >"$STATE_DIR/pr.tmp"
    mv -f -- "$STATE_DIR/pr.tmp" "$STATE_DIR/pr"
    echo
    echo "Next: merge the PR yourself (read any Graphify review above first; it is optional):"
    echo "  gh pr merge $PR_NUMBER --merge --match-head-commit $PR_HEAD"
    echo "  scripts/close-phase.sh finish $PHASE"
}

# ---- finish -----------------------------------------------------------------

require_merged_pr() {
    local number head state recorded merge_commit
    [ -f "$STATE_DIR/pr" ] || die "no recorded PR in $STATE_DIR/pr; run 'scripts/close-phase.sh pr $PHASE' first"
    number="$(state_get pr number)"
    recorded="$(state_get pr head)"
    state="$(gh pr view "$number" --json state --jq .state)"
    [ "$state" = MERGED ] || die "PR #$number is $state, expected MERGED; merge it first"
    head="$(gh pr view "$number" --json headRefOid --jq .headRefOid)"
    [ "$head" = "$recorded" ] || die "PR #$number merged at head $head, but this script verified $recorded; review what changed"
    merge_commit="$(gh pr view "$number" --json mergeCommit --jq .mergeCommit.oid)"
    git fetch --quiet "$REMOTE" "$BASE_BRANCH"
    git merge-base --is-ancestor "$merge_commit" "refs/remotes/$REMOTE/$BASE_BRANCH" ||
        die "PR #$number merge commit '$merge_commit' is not in $REMOTE/$BASE_BRANCH"
    say "PR #$number merged as $merge_commit"
}

# require_clean_merge <commit> <what>: refuses, leaving HEAD alone, when merging would conflict.
require_clean_merge() {
    local out rc=0
    out="$(git merge-tree --write-tree --name-only HEAD "$1")" || rc=$?
    [ "$rc" -eq 0 ] && return
    echo "close-phase: error: merging $2 into $WORKSPACE_BRANCH conflicts in:" >&2
    printf '%s\n' "$out" | awk 'stop { next } NR > 1 && NF == 0 { stop = 1; next } NR > 1 { print "  " $0 }' >&2
    die "resolve the conflict yourself; HEAD is unchanged"
}

merge_phase_back() {
    local tip
    tip="$(state_get pr phase_tip)"
    if git merge-base --is-ancestor "$tip" HEAD; then
        say "Merge back: skipped, $tip is already in $WORKSPACE_BRANCH"
        return
    fi
    [ "$(branch_tip "$PHASE_BRANCH")" = "$tip" ] ||
        die "$PHASE_BRANCH moved since the PR was verified (expected $tip); review it before merging back"
    require_clean_merge "$tip" "$PHASE_BRANCH"
    git merge --no-ff "$tip" -m "chore: merge phase $PHASE into $WORKSPACE_BRANCH"
}

sync_develop() {
    local ref="refs/remotes/$REMOTE/$BASE_BRANCH"
    git fetch --quiet "$REMOTE" "$BASE_BRANCH"
    if git merge-base --is-ancestor "$ref" HEAD; then
        say "Sync: skipped, $REMOTE/$BASE_BRANCH is already in $WORKSPACE_BRANCH"
        return
    fi
    require_clean_merge "$ref" "$REMOTE/$BASE_BRANCH"
    "$REPO_ROOT/scripts/sync-workspace.sh"
}

push_workspace() {
    local remote
    remote="$(remote_tip "$WORKSPACE_BRANCH")"
    if [ "$(git rev-parse HEAD)" = "$remote" ]; then
        say "Push: skipped, $REMOTE already has $WORKSPACE_BRANCH at HEAD"
        return
    fi
    push_branch "$REPO_ROOT" "$WORKSPACE_BRANCH" workspace-push.log
}

version_names_head() {
    local version
    version="$(devflow --version)"
    [[ "$version" == *"$(git rev-parse HEAD)"* && "$version" == *clean* ]]
}

install_devflow() {
    local rc=0
    if version_names_head; then
        say "Install: skipped, devflow --version already names HEAD and clean"
        return
    fi
    say "Install: cargo install --path crates/devflow-cli --locked --force"
    run_logged install.log cargo install --path crates/devflow-cli --locked --force || rc=$?
    [ "$rc" -eq 0 ] || die "cargo install exited $rc; log: $STATE_DIR/install.log"
    version_names_head ||
        die "installed devflow reports '$(devflow --version)', expected HEAD $(git rev-parse HEAD) and clean"
}

run_finish() {
    require_merged_pr
    merge_phase_back
    sync_develop
    push_workspace
    install_devflow
    echo
    echo "Next: the remaining steps and their order are in the phase-close skill. This repo's commands for them:"
    echo "  devflow cleanup   (removes each finished, merged run with a clean worktree: its state, worktree and branch, here $PHASE_BRANCH; says why it keeps any other)"
    echo "  git branch -d $PR_BRANCH"
}

# Sets INCLUDE_ARGS from pr's arguments after <N>: --include and a value, per --include.
parse_pr_args() {
    local sha
    INCLUDE_ARGS=()
    while [ $# -gt 0 ]; do
        case "$1" in
        --include)
            [ $# -ge 2 ] || die "--include needs a commit id"
            sha="$2"
            shift 2
            ;;
        --include=*)
            sha="${1#--include=}"
            shift
            ;;
        *) usage ;;
        esac
        [[ "$sha" =~ $INCLUDE_PATTERN ]] || die "--include '$sha' is not a commit id (4 to 64 hex characters)"
        INCLUDE_ARGS+=(--include "$sha")
    done
}

main() {
    [ $# -ge 2 ] || usage
    local mode="$1"
    PHASE="$2"
    shift 2
    [[ "$PHASE" =~ $PHASE_PATTERN ]] || die "phase '$PHASE' is not a phase number (e.g. 54 or 54.2)"
    case "$mode" in
        pr) parse_pr_args "$@" ;;
        *) [ $# -eq 0 ] || usage ;;
    esac
    require_prerequisites
    case "$mode" in
        pr) init_context; run_pr ;;
        finish) init_context; run_finish ;;
        *) usage ;;
    esac
}

main "$@"
