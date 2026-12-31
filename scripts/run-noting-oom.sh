#!/usr/bin/env bash
# Runs a command inside the gate's container and, when it fails after the
# kernel killed one of the container's processes for memory, says so on stderr.
# cargo reports such a kill as a bare "signal: 9", which reads as a broken test
# or compiler. The command's exit code is kept either way.
#
#   scripts/run-noting-oom.sh <command> [args...]
#
# The command runs as a child, not through exec, because the count can only be
# read after it ends. TERM, INT and HUP are passed on to it: a flake loop
# (check-in-container.sh exec) writes its result on TERM.
set -uo pipefail

# The container's own count of killed processes: cgroup v2, then v1. Tests set
# NOTE_OOM_CGROUP to a directory of planted files.
CGROUP="${NOTE_OOM_CGROUP:-/sys/fs/cgroup}"
oom_kills() {
    cat "$CGROUP/memory.events" "$CGROUP/memory/memory.oom_control" 2>/dev/null \
        | awk '$1 == "oom_kill" && $2 + 0 > n { n = $2 + 0 } END { print n + 0 }'
}

child=
signal=
# shellcheck disable=SC2329  # invoked by the traps
pass_on() {
    signal=$1
    [ -z "$child" ] || kill "-$signal" "$child" 2>/dev/null
}
trap 'pass_on TERM' TERM
trap 'pass_on INT' INT
trap 'pass_on HUP' HUP
# bash starts background commands with INT and QUIT ignored and stdin on
# /dev/null; undo both.
env --default-signal=INT,QUIT "$@" <&0 &
child=$!
# A signal that came before the child was known.
[ -z "$signal" ] || pass_on "$signal"
# A trapped signal ends `wait` early, with a status over 128: wait again for
# the child's own status.
while :; do
    signal=
    wait "$child"
    rc=$?
    [ -n "$signal" ] && [ "$rc" -gt 128 ] || break
done

kills="$(oom_kills)"
[ "$kills" -gt 0 ] || exit "$rc"

memory="${DEVFLOW_CI_MEMORY:-none}"
if [ "$memory" = none ]; then
    advice="The container has no memory cap of its own (DEVFLOW_CI_MEMORY=none)."
else
    advice="Its memory cap is $memory; set DEVFLOW_CI_MEMORY to a higher value to raise it."
fi
note="OUT OF MEMORY: the kernel killed $kills process(es) in this container. $advice"
if [ -n "${FLAKE_CONTAINER_NAME:-}" ]; then
    # A flake row in which the load or a test run was killed measured nothing:
    # report a harness failure, not a reproduced flake or a clean pass.
    echo "error: $note" >&2
    if [ -n "${FLAKE_RUN_DIR:-}" ] && [ -f "$FLAKE_RUN_DIR/result" ]; then
        echo "harness failure 3" >"$FLAKE_RUN_DIR/result"
    fi
    exit 3
fi
if [ "$rc" -ne 0 ]; then
    echo "error: $note" >&2
    echo "Failures reported as signal 9 (SIGKILL) may come from that, not from the code." >&2
fi
exit "$rc"
