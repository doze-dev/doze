#!/usr/bin/env bash
# The netd-preferred machine check: the network daemon is the preferred holder of the zone's resolver.
#
#   just netd-prefer-check [--dry-run] [--part-a [--doze PATH]]
#
# Part A, no password, nothing outside a temp folder: a by-hand network daemon (this build, `doze __doze-netd`) and a
# throwaway stack, both in a private home on private ports. A stack daemon stands back for netd, takes over the moment
# netd stops, hands back when it starts again, and a kill -9 of either leaves no dark window. Darkness is measured by
# asking the resolver every ~10 ms (tools/machine-test/dns-probe.ts); lsof only names who holds the port.
# Part B, one password: installs this build as the real network daemon (doze dns-setup) and checks what only launchd
# shows: KeepAlive after a stop, the restart throttle, and kick-netd. It refuses to start while any stack daemon that
# is not this build is up (larder, shop): stop them first, or run after they restart on this build.
#
# --part-a runs Part A alone (no password, any checkout: nothing it does leaves the temp folder); --doze PATH uses
# that doze instead of a release build (Part A only).
# --dry-run prints every command (as root or not) and runs none of the stack, daemon or root steps. The proof log goes
# to /Users/srini/Code/doze-dev/proof/netd-prefer-check-<date>.log; everything made is removed at the end and listed.
set -u
shopt -s extglob

DRY=0
ONLY_A=0
GIVEN=""
while [ $# -gt 0 ]; do
  a=$1
  shift
  case "$a" in
    --doze) GIVEN=${1:-}; shift ;;
    --dry-run) DRY=1 ;;
    --part-a) ONLY_A=1 ;;
    -h | --help) sed -n '2,18p' "$0"; exit 0 ;;
    *) echo "unknown argument $a (--dry-run, --part-a, --doze PATH, --help)" >&2; exit 2 ;;
  esac
done

BRANCH=netd-preferred-resolver
JOB=system/dev.doze.netd
HELPER=/Library/PrivilegedHelperTools/dev.doze.netd
REPO=$(cd "$(dirname "$0")/../.." && pwd)
PROBE_TS="$REPO/tools/machine-test/dns-probe.ts"
TARGET="$REPO/target-netd-check"
D="$TARGET/release/doze"
BUILD=1
PROOF_DIR=/Users/srini/Code/doze-dev/proof
PROOF="$PROOF_DIR/netd-prefer-check-$(date +%Y-%m-%d-%H%M%S)$([ $DRY = 1 ] && echo -dry).log"
PASSES=0
FAILS=0
if [ -n "$GIVEN" ]; then
  [ "$ONLY_A" = 1 ] || { echo "--doze is for --part-a only (Part B installs a release build of this branch)" >&2; exit 2; }
  D=$(cd "$(dirname "$GIVEN")" && pwd)/$(basename "$GIVEN")
  BUILD=0
fi
# The quick retries after a change (standby.rs: SOON 100 ms x SOON_TRIES 5), and room for the machine.
SOON_MS=600
# Short on purpose: a daemon's socket path must fit in 104 bytes.
WORK=$(mktemp -d /tmp/npc.XXXXXX) || { echo "mktemp failed" >&2; exit 1; }
H="$WORK/h"
P="$WORK/p"
STACK="npc$(date +%s | tail -c 7)"
STACK_UP=0
NETD_PID=""
PROBE_PID=""
MADE=("$WORK (temp home $H, project $P)")

mkdir -p "$PROOF_DIR" "$H" "$P"
exec > >(tee -a "$PROOF") 2>&1
exec 3>&1

say() { printf '%s\n' "$*" >&3; }
pass() { PASSES=$((PASSES + 1)); say "PASS  $*"; }
fail() { FAILS=$((FAILS + 1)); say "FAIL  $*"; }
root() {
  say "  # as root: $*"
  [ $DRY = 1 ] && return 0
  sudo -n "$@"
}
me() {
  say "  \$ $*"
  [ $DRY = 1 ] && return 0
  "$@"
}
now_ms() { perl -MTime::HiRes=time -e 'printf "%d", time * 1000'; }
free_port() { bun -e 'const s=require("node:dgram").createSocket("udp4");s.bind(0,"127.0.0.1",()=>{const p=s.address().port;s.close();const t=require("node:net").createServer();t.listen(p,"127.0.0.1",()=>{t.close();console.log(p)})})'; }
# The pid bound to UDP port $1, as the person sees it (lsof -nP -iUDP:<port>).
holder() { lsof -nP -t -iUDP:"$1" 2>/dev/null | head -1; }
# Waits up to $3 ms for UDP port $1's holder to be pid $2 (or "-": nobody); prints the ms it took, or fails.
wait_holder() {
  local t0 t h
  t0=$(now_ms)
  while :; do
    h=$(holder "$1")
    t=$(now_ms)
    if [ "${h:--}" = "$2" ]; then echo "$((t - t0))"; return 0; fi
    if [ $((t - t0)) -gt "$3" ]; then echo "$((t - t0)) (holder ${h:-none})"; return 1; fi
    sleep 0.02
  done
}
probe_start() { # <port>: asks the resolver every ~10 ms until probe_stop
  rm -f "$WORK/probe.stop" "$WORK/probe.json"
  bun "$PROBE_TS" "$1" "$WORK/probe.stop" "$WORK/probe.json" &
  PROBE_PID=$!
  sleep 0.3
}
probe_stop() { # prints "<longest ms unanswered> <questions missed>"
  touch "$WORK/probe.stop"
  wait "$PROBE_PID" 2>/dev/null
  PROBE_PID=""
  bun -e 'const j=JSON.parse(require("node:fs").readFileSync(process.argv[1],"utf8"));console.log(j.longest_ms, j.missed)' "$WORK/probe.json"
}

# Part A's environment: the private home, and the zone moved to ports of its own.
A_ENV=()
a_env() { env "${A_ENV[@]}" "$@"; }

cleanup() {
  [ -n "$PROBE_PID" ] && { touch "$WORK/probe.stop"; wait "$PROBE_PID" 2>/dev/null; }
  if [ $STACK_UP = 1 ]; then
    say "==> the throwaway stack down"
    (cd "$P" && a_env "$D" down >/dev/null 2>&1)
  fi
  if [ -n "$NETD_PID" ] && kill -0 "$NETD_PID" 2>/dev/null; then
    say "==> the by-hand netd (pid $NETD_PID) stopped"
    kill -TERM "$NETD_PID" 2>/dev/null
  fi
  sleep 1
  left=$(ps -axo pid=,command= | awk -v w="$WORK" 'index($0, w) && !/awk/')
  if [ -n "$left" ]; then
    fail "still running from $WORK (stop these by pid):"
    say "$left"
  fi
  rm -rf "$WORK"
  [ $DRY = 1 ] || [ $BUILD = 0 ] || rm -rf "$TARGET"
  say ""
  say "── made by this check, and removed ──"
  for m in "${MADE[@]}"; do say "  $m"; done
  [ $BUILD = 1 ] && say "  $TARGET (the release build)$([ $DRY = 1 ] && echo ': not built in a dry run')"
  if [ "${B_RAN:-0}" = 1 ]; then
    say ""
    say "── ROLLBACK (back to main's network daemon) ──"
    say "doze dns-setup     # your normal doze, $(command -v doze 2>/dev/null || echo 'the app'\''s CLI'): main's netd (6) back"
    say "doze doctor"
  fi
  say ""
  say "result: $PASSES passed, $FAILS failed$([ $DRY = 1 ] && echo ' (dry run: nothing ran)')"
  say "proof log: $PROOF"
}
trap cleanup EXIT

say "doze netd-preferred machine check · $(sw_vers -productVersion 2>/dev/null) · $(date -u +%Y-%m-%dT%H:%M:%SZ)$([ $DRY = 1 ] && echo ' · DRY RUN')"

# ── 0. Only this build's stack daemons may be up (Part B stops the real netd; another build's daemon would take the
#       resolver and, before this change, keep it) ─────────────────────────────────────────────────────────────────
others=$(ps -axo pid=,command= | awk -v d="$D" '$0 ~ / __daemon( |$)/ && index($0, d) == 0 {print}')
if [ -n "$others" ] && [ $ONLY_A = 0 ]; then
  say "refusing: stack daemons from another doze build are up:"
  say "$others"
  say "stop larder and shop first (doze down in each), or run after they restart on this build"
  if [ $DRY = 0 ]; then
    trap - EXIT
    rm -rf "$WORK"
    exit 2
  fi
  say "(dry run: going on to print the rest)"
fi

head=$(git -C "$REPO" rev-parse HEAD)
name=$(git -C "$REPO" rev-parse --abbrev-ref HEAD)
tip=$(git -C "$REPO" ls-remote origin "refs/heads/$BRANCH" 2>/dev/null | cut -f1)
say "repo   $REPO"
say "HEAD   $head ($name)"
say "tip    ${tip:-?} ($BRANCH)"
if [ $DRY = 0 ] && [ $ONLY_A = 0 ] && { [ "$head" != "$tip" ] || [ -n "$(git -C "$REPO" status --porcelain --untracked-files=no)" ]; }; then
  say "refusing: HEAD must be the clean tip of $BRANCH (git fetch && git checkout $BRANCH && git reset --hard origin/$BRANCH)"
  trap - EXIT
  rm -rf "$WORK"
  exit 2
fi

say ""
say "==> release build into $TARGET (removed at the end)"
if [ $BUILD = 1 ]; then
  me env CARGO_TARGET_DIR="$TARGET" CARGO_BUILD_JOBS=4 nice -n 10 cargo build -q --release -p doze-cli || { fail "the release build"; exit 1; }
else
  say "  (using $D)"
fi
# macOS assesses a newly built program at its first launch (about 3 s on 2026-12-05). Run it once here, so the first
# timed netd start measures netd, not that scan (the owner's run: first start 3026 ms; every later one about 170 ms).
if [ $DRY = 0 ]; then
  t0=$(date +%s)
  "$D" version >/dev/null 2>&1 || { fail "$D does not run"; exit 1; }
  say "  (first launch of $D took $(($(date +%s) - t0)) s)"
fi
BUN=$(command -v bun || true)
[ -n "$BUN" ] || { fail "bun is not on PATH (the probe and the throwaway app run on it)"; exit 1; }

# ── Part A: a private home ────────────────────────────────────────────────────────────────────────────────────────
RP=$(free_port)
A_ENV=(DOZE_HOME="$H" DOZE_ZONE_RESOLVER="127.0.0.1:$RP" DOZE_ZONE_INGRESS="127.0.0.1:$(free_port)"
  DOZE_ZONE_INGRESS_TLS="127.0.0.1:$(free_port)" DOZE_NO_UPDATE_NOTIFIER=1 NO_COLOR=1)
say ""
say "== Part A: private home $H, resolver 127.0.0.1:$RP =="
start_netd() {
  say "  \$ ${A_ENV[*]} $D __doze-netd $H/names.json &"
  [ $DRY = 1 ] && return 0
  # Not through a function: \$! must be the daemon itself (env execs it), or a stop would reach only a subshell.
  env "${A_ENV[@]}" "$D" __doze-netd "$H/names.json" >>"$WORK/netd.log" 2>&1 &
  NETD_PID=$!
}

say "==> netd starts and holds the resolver"
start_netd
if [ $DRY = 0 ]; then
  r=$(wait_holder "$RP" "$NETD_PID" 3000) && pass "netd (pid $NETD_PID) holds 127.0.0.1:$RP (${r} ms)" || fail "netd did not bind: $r"
  [ -s "$H/netd.resolver" ] && pass "netd recorded itself: $(cat "$H/netd.resolver")" || fail "no $H/netd.resolver"
fi

say "==> a throwaway stack ($STACK) comes up: its daemon stands back"
cat >"$P/doze.hcl" <<EOF
# The netd-preferred machine check's throwaway stack (tools/machine-test/netd-prefer-check.sh). Safe to delete.
stack = "$STACK"

defaults {
  names = true
}

app "web" {
  run  = "$BUN run $P/server.ts"
  port = 3000
}
EOF
cat >"$P/server.ts" <<'EOF'
Bun.serve({ hostname: process.env.HOST ?? "127.0.0.1", port: Number(process.env.PORT), fetch: () => new Response("ok\n") });
EOF
say "  \$ (cd $P && ${A_ENV[*]} $D -y up --all)"
DPID=""
if [ $DRY = 0 ]; then
  STACK_UP=1 # set before up: a half-started stack is brought down too
  (cd "$P" && a_env "$D" -y up --all) || { fail "doze up (stopping)"; exit 1; }
  slugdir=$(grep -l "\"config\":\"$P/doze.hcl\"" "$H"/projects/*/project.json 2>/dev/null | head -1)
  slugdir=${slugdir%/project.json}
  DPID=$(cat "$slugdir/run/doze.pid" 2>/dev/null | tr -d '[:space:]')
  [ -n "$DPID" ] && kill -0 "$DPID" 2>/dev/null && pass "the stack's daemon is pid $DPID ($slugdir/run/doze.pid)" || { fail "no live stack daemon pid in ${slugdir:-?}"; exit 1; }
  sleep 1
  [ "$(holder "$RP")" = "$NETD_PID" ] && pass "netd still holds the resolver with the stack up" || fail "holder is $(holder "$RP"), not netd $NETD_PID"
fi

say "==> netd stopped (SIGTERM): the stack's daemon takes over within ${SOON_MS} ms"
say "  \$ kill -TERM <netd pid>"
if [ $DRY = 0 ]; then
  probe_start "$RP"
  kill -TERM "$NETD_PID"
  r=$(wait_holder "$RP" "$DPID" 3000) && took=$r || { fail "the stack's daemon did not take over: $r"; took=""; }
  read -r dark missed <<<"$(probe_stop)"
  [ -n "$took" ] && [ "$dark" -le $SOON_MS ] && pass "the stack's daemon took over in ${took} ms; longest unanswered ${dark} ms ($missed missed)" || fail "unanswered for ${dark} ms (took ${took:-never})"
fi

say "==> netd starts again: the stack's daemon hands back within ${SOON_MS} ms"
if [ $DRY = 0 ]; then
  probe_start "$RP"
  start_netd
  r=$(wait_holder "$RP" "$NETD_PID" 3000) && took=$r || { fail "netd did not get it back: $r"; took=""; }
  read -r dark missed <<<"$(probe_stop)"
  [ -n "$took" ] && [ "$dark" -le $SOON_MS ] && pass "netd (pid $NETD_PID) holds again in ${took} ms; longest unanswered ${dark} ms" || fail "unanswered for ${dark} ms (took ${took:-never})"
else
  start_netd
fi

say "==> netd killed with -9 and started again at once (launchd's KeepAlive): netd ends holding"
say "  \$ kill -KILL <netd pid>; then netd again"
if [ $DRY = 0 ]; then
  probe_start "$RP"
  kill -KILL "$NETD_PID"
  start_netd
  r=$(wait_holder "$RP" "$NETD_PID" 3000) && took=$r || { fail "the new netd did not end holding: $r"; took=""; }
  sleep 0.5
  read -r dark missed <<<"$(probe_stop)"
  [ -n "$took" ] && [ "$dark" -le $SOON_MS ] && pass "the new netd (pid $NETD_PID) holds; longest unanswered ${dark} ms" || fail "unanswered for ${dark} ms (took ${took:-never})"
fi

say "==> the stack's daemon killed with -9 while netd holds: no question goes unanswered"
say "  \$ kill -KILL <stack daemon pid>"
if [ $DRY = 0 ]; then
  # What it runs (its app), by pid: a daemon killed with -9 leaves them, and they are stopped below by these pids.
  kids=""
  next=$DPID
  while [ -n "$next" ]; do
    next=$(for k in $next; do pgrep -P "$k"; done | tr '\n' ' ')
    kids="$kids $next"
  done
  probe_start "$RP"
  kill -KILL "$DPID"
  sleep 1
  read -r dark missed <<<"$(probe_stop)"
  [ "$missed" = 0 ] && [ "$(holder "$RP")" = "$NETD_PID" ] && pass "none missed (longest gap ${dark} ms), netd holds" || fail "$missed missed, longest ${dark} ms, holder $(holder "$RP")"
  for k in $kids; do kill -TERM "$k" 2>/dev/null; done
  STACK_UP=0
  (cd "$P" && a_env "$D" down >/dev/null 2>&1)
fi

[ $ONLY_A = 1 ] && { [ $FAILS = 0 ]; exit; }

# ── Part B: the real job (one password) ───────────────────────────────────────────────────────────────────────────
say ""
say "== Part B: the real network daemon (launchd's KeepAlive, throttle, kick-netd) =="
say "This installs this build as the network daemon (doze dns-setup) and stops it twice. .doze names drop while it"
say "restarts (under a second after the first stop; up to ~10 s after the second, by design: no stack is up). The Doze"
say "app may say the setup is not current: do NOT accept its prompt while this runs. Ctrl-C now to stop."
netd_pid() { ps -axo pid=,command= | awk -v h="$HELPER" 'index($0, h) && $0 ~ /__doze-netd/ {print $1; exit}'; }
weigh() { # <pid>: "<rss KB> KB, <threads> threads"
  printf '%s KB, %s threads' "$(ps -o rss= -p "$1" | tr -d ' ')" "$(($(ps -M -p "$1" | wc -l) - 1))"
}
if [ $DRY = 0 ]; then
  read -r -p "Press Enter to go on: " _
  sudo -v || { fail "sudo"; exit 1; }
  ( while sleep 30; do sudo -n -v 2>/dev/null || exit; done ) &
  KEEP=$!
  disown "$KEEP" 2>/dev/null
  trap 'kill $KEEP 2>/dev/null; cleanup' EXIT
  old=$(netd_pid)
  [ -n "$old" ] && say "  the installed netd before (pid $old): $(weigh "$old")"
fi
B_RAN=1
say "  # as root (doze's own one script, shown by: $D dns-setup --dry-run)"
me "$D" dns-setup || { fail "doze dns-setup (stopping)"; exit 1; }
me shasum -a 256 "$HELPER" "$D"
if [ $DRY = 0 ]; then
  inst=$(shasum -a 256 "$HELPER" 2>/dev/null | cut -d' ' -f1)
  built=$(shasum -a 256 "$D" | cut -d' ' -f1)
  [ -n "$inst" ] && [ "$inst" = "$built" ] && pass "the installed helper is this build (sha256 ${built:0:12})" || { fail "THE INSTALLED HELPER IS NOT THIS BUILD: stopping"; exit 1; }
  n=$(netd_pid)
  r=$(wait_holder 5323 "$n" 3000) && pass "netd (pid $n) holds 5323" || fail "netd does not hold 5323: $r"
  [ -s "$HOME/.doze/netd.resolver" ] && pass "netd recorded itself: $(cat "$HOME/.doze/netd.resolver")" || fail "no ~/.doze/netd.resolver"
  sleep 11 # idle, and past launchd's ThrottleInterval (10 s), so KeepAlive starts it again at once below
  say "  this build's netd, idle (pid $n): $(weigh "$n")"
fi

say "==> netd stopped (launchctl kill TERM): launchd starts it again at once (KeepAlive), and it holds 5323"
root launchctl kill TERM "$JOB"
if [ $DRY = 0 ]; then
  probe_start 5323
  t0=$(now_ms)
  while :; do n2=$(netd_pid); [ -n "$n2" ] && [ "$n2" != "$n" ] && [ "$(holder 5323)" = "$n2" ] && break; [ $(($(now_ms) - t0)) -gt 5000 ] && break; sleep 0.02; done
  read -r dark missed <<<"$(probe_stop)"
  [ "$(holder 5323)" = "${n2:-x}" ] && pass "the new netd (pid $n2) holds 5323 after $(($(now_ms) - t0)) ms; longest unanswered ${dark} ms" || fail "netd not back within 5 s (holder $(holder 5323))"
fi

say "==> stopped again at once: launchd holds the restart back (ThrottleInterval); then kick-netd"
root launchctl kill TERM "$JOB"
say "  \$ $D __fixd-ask kick-netd"
if [ $DRY = 0 ]; then
  sleep 0.5
  t0=$(now_ms)
  # fixd answers within about 1 s even inside the throttle (it no longer waits out launchctl kickstart, #220).
  kick=$("$D" __fixd-ask kick-netd 2>&1); kec=$?; asked=$(($(now_ms) - t0))
  say "  $kick"
  [ $kec = 0 ] && [ $asked -le 2000 ] && pass "kick-netd answered in ${asked} ms" || fail "kick-netd: exit $kec after ${asked} ms"
  while :; do n3=$(netd_pid); [ -n "$n3" ] && [ "$n3" != "$n2" ] && [ "$(holder 5323)" = "$n3" ] && break; [ $(($(now_ms) - t0)) -gt 12000 ] && break; sleep 0.05; done
  took=$(($(now_ms) - t0))
  if [ "$(holder 5323)" = "${n3:-x}" ]; then
    [ $took -le 1000 ] && pass "netd (pid $n3) holds 5323 ${took} ms after the kick" || pass "netd (pid $n3) holds 5323 ${took} ms after the kick: launchd started it when its throttle ran out"
  else
    fail "netd not back within 12 s of the kick (holder $(holder 5323))"
  fi
fi

[ $FAILS = 0 ]
