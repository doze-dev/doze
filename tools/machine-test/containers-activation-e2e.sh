#!/bin/sh
# The real test of the containers engine's activation on a Mac: `doze containers install` as a person runs it, with
# launchd itself, under a throwaway Doze home.
#
# THIS TOUCHES THE MACHINE: it bootstraps one launchd job into the logged-in user's domain (gui/<uid>) and writes its
# plist to ~/Library/LaunchAgents. Both are the throwaway home's: the label is dev.doze.containers.<hash of the home>,
# never dev.doze.containers (the person's engine), which the script refuses to touch. No sudo, nothing in ~/.doze, no
# Docker socket of anyone else's. Everything is removed when it ends, however it ends, and the end is checked: the
# job unknown to launchd, the plist gone, no process of the test left.
#
#   tools/machine-test/containers-activation-e2e.sh --doze PATH --set DIR [--keep]
#
#   --doze PATH  the doze to test (a build of this tree: target/debug/doze)
#   --set DIR    an engine set: the pinned release's (`cargo xtask engine-pin` fetches it and prints its folder),
#                or a set built by doze-containers' `cargo xtask containers-assets`
#   --keep       leave the throwaway folder (the engine's log) for reading; the job is removed all the same
#
# What it checks, one line each (ok or FAIL), exit 1 if any failed:
#   1  install: the job is loaded, its plist is there, launchd holds the socket (0600) and no VM runs (launchd on
#      macOS 27 starts a socket job once at bootstrap, RunAtLoad or not: the daemon then exits idle)
#   2  a command connects: launchd starts the daemon, which answers
#   3  the Docker socket's name, a link to the engine's, is there
#   4  the daemon exits when idle; launchd keeps the socket
#   5  the next connection starts it again
#   6  a second install changes nothing
#   7  a newer set (the same files, a higher version in its manifest) is switched to, the one before kept
#   8  an older set does not replace it
#   9  install --previous goes back; install goes forward again
#  10  uninstall: launchd forgets the job, the plist and the docker link are gone, the data stays
#  11  after the end: nothing of the test is loaded, written or running
set -u

fail() { echo "containers-activation-e2e: $*" >&2; exit 2; }

DOZE=""; SET=""; KEEP=0
while [ $# -gt 0 ]; do
    case "$1" in
        --doze) [ $# -ge 2 ] || fail "--doze takes a path"; DOZE=$2; shift 2 ;;
        --set) [ $# -ge 2 ] || fail "--set takes a directory"; SET=$2; shift 2 ;;
        --keep) KEEP=1; shift ;;
        *) fail "unknown argument $1" ;;
    esac
done
[ "$(uname -s)" = Darwin ] || fail "this is the Mac's test"
[ -x "$DOZE" ] || fail "--doze must name a doze program"
[ -f "$SET/manifest.json" ] || fail "--set must name an engine set (a folder with manifest.json)"

UID_=$(id -u)
# A short folder: the engine's socket path must fit 103 bytes.
TOP=$(mktemp -d /tmp/dzc-e2e.XXXXXX) || fail "no temporary folder"
export DOZE_HOME="$TOP/home"
unset DOCKER_HOST DOZE_CONTAINERS_RUN DOZE_CONTAINERS_DATA
d() { "$DOZE" containers "$@"; }

# The job's label, from the plist the dry run shows.
LABEL=$(d install --dry-run --from "$SET" 2>/dev/null | sed -n 's|.*<string>\(dev\.doze\.containers[^<]*\)</string>.*|\1|p' | head -1)
case "$LABEL" in
    dev.doze.containers.????????????????) ;;
    *) rm -rf "$TOP"; fail "the throwaway home's label is not a hashed one ($LABEL): refusing to touch launchd" ;;
esac
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
TARGET="gui/$UID_/$LABEL"
[ -e "$PLIST" ] && { rm -rf "$TOP"; fail "$PLIST exists already: not this test's"; }

cleanup() {
    launchctl bootout "$TARGET" 2>/dev/null
    rm -f "$PLIST"
    # The test's daemon and helper, by the throwaway home in their command lines.
    for pid in $(pgrep -f "$DOZE_HOME" 2>/dev/null); do kill "$pid" 2>/dev/null; done
    if [ "$KEEP" = 1 ]; then echo "kept: $TOP"; else rm -rf "$TOP"; fi
}
trap cleanup EXIT INT TERM

FAILED=0
check() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; FAILED=1; fi; }
loaded() { launchctl print "$TARGET" >/dev/null 2>&1; }
daemon_pid() { launchctl print "$TARGET" 2>/dev/null | sed -n 's/^[[:space:]]*pid = \([0-9]*\).*/\1/p'; }
running() { sed -n 's|.*<string>\(.*\)/doze-container[a-z]*d</string>.*|\1|p' "$PLIST" | xargs basename; }

d install --from "$SET" >"$TOP/install.out" 2>&1
RUN=$(sed -n 's|.*<string>\(.*\)/engine.sock</string>.*|\1|p' "$PLIST")
check "1 install: job loaded, plist written, socket 0600, no VM" \
    'loaded && [ -f "$PLIST" ] && [ -S "$RUN/engine.sock" ] && [ "$(stat -f %Lp "$RUN/engine.sock")" = 600 ] && ! pgrep -fl "$DOZE_HOME" | grep -q doze-vmm'
check "2 a command starts the daemon and it answers" 'd status >"$TOP/status.out" 2>&1 && [ -n "$(daemon_pid)" ]'
check "3 the docker socket is a link to the engine's" '[ "$(readlink "$RUN/docker.sock")" = engine.sock ]'
i=0; while [ -n "$(daemon_pid)" ] && [ $i -lt 90 ]; do sleep 1; i=$((i + 1)); done
check "4 the daemon exits when idle; launchd keeps the socket" '[ -z "$(daemon_pid)" ] && loaded && [ -S "$RUN/engine.sock" ]'
t0=$(date +%s)
check "5 the next connection starts it again (within 5 s)" 'd status >/dev/null 2>&1 && [ $(( $(date +%s) - t0 )) -le 5 ]'
before=$(cat "$PLIST")
check "6 a second install changes nothing" 'd install --from "$SET" >"$TOP/again.out" 2>&1 && [ "$(cat "$PLIST")" = "$before" ] && grep -q "is installed" "$TOP/again.out"'

# A newer set: the same files, a higher patch version in its manifest (the daemon warns and runs).
OLD_V=$(sed -n 's/.*"engine": "\([^"]*\)".*/\1/p' "$SET/manifest.json")
NEW_V=$(echo "$OLD_V" | awk -F. '{ printf "%d.%d.%d", $1, $2, $3 + 1 }')
NEWER="$TOP/newer"; mkdir -p "$NEWER"; cp "$SET"/* "$NEWER"/
sed "s/\"engine\": \"$OLD_V\"/\"engine\": \"$NEW_V\"/" "$SET/manifest.json" >"$NEWER/manifest.json"
first=$(running)
d install --from "$NEWER" >"$TOP/newer.out" 2>&1
check "7 a newer set is switched to, the one before kept" \
    'grep -q "switched the containers engine to $NEW_V" "$TOP/newer.out" && running | grep -q "^$NEW_V-" && [ -d "$DOZE_HOME/containers/engine/$first" ] && d status >/dev/null 2>&1'
check "8 an older set does not replace it" 'd install --from "$SET" >"$TOP/older.out" 2>&1 && grep -q "kept the containers engine $NEW_V" "$TOP/older.out" && running | grep -q "^$NEW_V-"'
check "9 install --previous goes back, install forward" \
    'd install --previous >"$TOP/back.out" 2>&1 && [ "$(running)" = "$first" ] && d status >/dev/null 2>&1 && d install --from "$NEWER" >/dev/null 2>&1 && running | grep -q "^$NEW_V-"'
mkdir -p "$DOZE_HOME/containers/data"
d uninstall --force >"$TOP/uninstall.out" 2>&1
check "10 uninstall: job, plist and docker link gone, data kept" \
    '! loaded && [ ! -e "$PLIST" ] && [ ! -e "$RUN/docker.sock" ] && [ -d "$DOZE_HOME/containers/data" ]'
trap - EXIT INT TERM
cleanup
check "11 nothing of the test is left" '! loaded && [ ! -e "$PLIST" ] && [ -z "$(pgrep -f "$DOZE_HOME")" ]'
exit $FAILED
