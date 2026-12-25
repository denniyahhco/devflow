set -u
WT=/var/home/denniyahh/Github/devflow/.worktrees/issue-643-close-out-review-signals
T=/tmp/claude-1000/s/119188945011/scratchpad/review-645/repro-r3f; rm -rf $T; mkdir -p $T/home
export GIT_CONFIG_GLOBAL=/dev/null HOME=$T/home
g() { git -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false "$@"; }
state() {
mkdir -p $1/.devflow; cat > $1/.devflow/state-05.json <<EOF
{"stage":"validate","phase":5,"agent":"codex","mode":"supervise","gate_pending":false,"consecutive_failures":0,"infra_failures":0,"preflight_retries":0,"last_validate_failure_commit_count":null,"phase_validate_failures":0,"verification_baseline_captured":true,"started_at":"1798122760","project_root":"$1","worktree_path":"$2","session_id":null,"stop_until":null,"stopped":true,"stop_reason":"finished: Validate passed; the worktree and branch are kept","finished":true,"base_branch":null,"canary":null,"fallback_agent":null,"fallback_consumed":false,"fallback_agents":[],"fallback_spent":[],"rate_limit_auto_relaunch_used":false,"auto_answer_off":false,"review_reviewers":[],"review_round_cap":null,"review_base":null,"review_reports":[],"review_head":null,"review_blocking":null,"review_findings":[]}
EOF
}
mk() { mkdir -p $(dirname $1); g init -q -b develop $1; (cd $1; echo a > a; echo .devflow > .gitignore; echo .worktrees >> .gitignore; g add -A; g commit -qm init); }
report() { echo "  -> exit=$2 state=$([ -f $1/.devflow/state-05.json ] && echo kept || echo GONE) branch=$(git -C $1 rev-parse -q --verify refs/heads/feature/phase-05 >/dev/null && echo kept || echo GONE) admin=$(ls $1/.git/worktrees 2>/dev/null | tr '\n' ' ') dir=$([ -d $3 ] && echo present || echo gone) stray=$([ -f $3/stray.txt ] && echo present || echo gone)"; }
BIN=$WT/target/debug/devflow
echo "$($BIN --version)"
for B in $BIN $HOME0/.cargo/bin/devflow; do echo "### $($B --version)"
echo "== 3.1 worktree moved to another name, detached, untracked file"
R=$T/m$(basename $(dirname $B)); mk $R
g -C $R worktree add -q $R/.worktrees/phase-05 -b feature/phase-05
state $R $R/.worktrees/phase-05
git -C $R worktree move $R/.worktrees/phase-05 $R-keep
(cd $R-keep; git checkout -q --detach; echo x > stray.txt)
ls $R/.git/worktrees; cat $R/.git/worktrees/*/gitdir
$B cleanup $R > $T/o 2>&1; rc=$?; sed 's/^/  | /' $T/o; report $R $rc $R-keep
done
echo "== 3.2 main checkout named phase-05, project is a linked worktree"
M=$T/x/phase-05; mk $M; g -C $M worktree add -q $T/x/dev -b dev; g -C $M checkout -q --detach; g -C $T/x/dev checkout -q develop
R=$T/x/dev; g -C $R worktree add -q $R/.worktrees/phase-05 -b feature/phase-05
state $R $R/.worktrees/phase-05; git -C $R worktree remove $R/.worktrees/phase-05
$BIN cleanup $R 2>&1 | sed 's/^/  | /'
