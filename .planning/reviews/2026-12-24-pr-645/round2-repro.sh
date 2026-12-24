set -u
BIN=/var/home/denniyahh/Github/devflow/.worktrees/issue-643-close-out-review-signals/target/debug/devflow
T=/tmp/claude-1000/s/119188945011/scratchpad/review-645/repro-r2; rm -rf $T; mkdir -p $T/home
export GIT_CONFIG_GLOBAL=/dev/null HOME=$T/home
g() { git -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false "$@"; }
state() { # root worktree_path
mkdir -p $1/.devflow; cat > $1/.devflow/state-05.json <<EOF
{"stage":"validate","phase":5,"agent":"codex","mode":"supervise","gate_pending":false,"consecutive_failures":0,"infra_failures":0,"preflight_retries":0,"last_validate_failure_commit_count":null,"phase_validate_failures":0,"verification_baseline_captured":true,"started_at":"1798122760","project_root":"$1","worktree_path":"$2","session_id":null,"stop_until":null,"stopped":true,"stop_reason":"finished: Validate passed; the worktree and branch are kept","finished":true,"base_branch":null,"canary":null,"fallback_agent":null,"fallback_consumed":false,"fallback_agents":[],"fallback_spent":[],"rate_limit_auto_relaunch_used":false,"auto_answer_off":false,"review_reviewers":[],"review_round_cap":null,"review_base":null,"review_reports":[],"review_head":null,"review_blocking":null,"review_findings":[]}
EOF
}
mk() { g init -q -b develop $1; (cd $1; echo a > a; echo .devflow > .gitignore; echo .worktrees >> .gitignore; g add -A; g commit -qm init); }
report() { echo "  -> exit=$2 state=$([ -f $1/.devflow/state-05.json ] && echo kept || echo GONE) branch=$(git -C $1 rev-parse -q --verify refs/heads/feature/phase-05 >/dev/null && echo kept || echo GONE) worktree-dir=$([ -d $3 ] && echo present || echo gone) stray=$([ -f $3/stray.txt ] && echo present || echo gone)"; }

echo "== A1: .worktrees is a symlink, recorded worktree detached with an untracked file"
R=$T/a; mk $R; mkdir $T/scratch; ln -s $T/scratch $R/.worktrees
g -C $R worktree add -q $R/.worktrees/phase-05 -b feature/phase-05
state $R $R/.worktrees/phase-05
(cd $T/scratch/phase-05; git checkout -q --detach; echo x > stray.txt)
git -C $R worktree list
$BIN cleanup $R 2>&1 | sed 's/^/  | /'; report $R ${PIPESTATUS[0]} $T/scratch/phase-05

echo "== A1 control: real .worktrees dir, same shape"
R=$T/b; mk $R
g -C $R worktree add -q $R/.worktrees/phase-05 -b feature/phase-05
state $R $R/.worktrees/phase-05
(cd $R/.worktrees/phase-05; git checkout -q --detach; echo x > stray.txt)
$BIN cleanup $R 2>&1 | sed 's/^/  | /'; report $R ${PIPESTATUS[0]} $R/.worktrees/phase-05

echo "== D1: worktree directory removed with rm -rf, merged and clean"
R=$T/c; mk $R
g -C $R worktree add -q $R/.worktrees/phase-05 -b feature/phase-05
state $R $R/.worktrees/phase-05
rm -rf $R/.worktrees/phase-05
echo " first cleanup:"; $BIN cleanup $R 2>&1 | sed 's/^/  | /'; report $R ${PIPESTATUS[0]} $R/.worktrees/phase-05
echo " second cleanup:"; $BIN cleanup $R 2>&1 | sed 's/^/  | /'; report $R ${PIPESTATUS[0]} $R/.worktrees/phase-05

echo "== A7: corrupt notes ref"
R=$T/d; mk $R; mkdir -p $R/.git/refs/notes; echo corrupt > $R/.git/refs/notes/external-review
echo "  for-each-ref: [$(git -C $R for-each-ref --format='%(refname)' refs/notes/external-review 2>/dev/null)] exit $?"
git -C $R rev-parse --verify --quiet refs/notes/external-review >/dev/null 2>&1; echo "  rev-parse --verify: exit $?"
git -C $R show-ref --verify --quiet refs/notes/external-review; echo "  show-ref --verify: exit $?"
rm $R/.git/refs/notes/external-review
git -C $R show-ref --verify --quiet refs/notes/external-review; echo "  show-ref --verify, absent: exit $?"
g -C $R notes --ref=refs/notes/external-review/codex add -m r HEAD
git -C $R show-ref --verify --quiet refs/notes/external-review; echo "  show-ref --verify, only child ref: exit $?"
g -C $R notes --ref=refs/notes/external-review add -m r HEAD
git -C $R show-ref --verify --quiet refs/notes/external-review; echo "  show-ref --verify, present: exit $?"
