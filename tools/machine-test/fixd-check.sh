#!/usr/bin/env bash
# The fixd machine check (PR #204): installs this branch's doze as the network daemon and its repair helper (doze
# dns-setup), then proves each piece of the helper on the real Mac, a PASS or FAIL line each, with one password.
#
#   just fixd-check [--dry-run]
#
# --dry-run prints every command it would run as root (and everything else it would do) and runs none of it.
# The proof log goes to /Users/srini/Code/doze-dev/proof/fixd-check-<date>.log. The rollback commands are printed at
# the end whatever happened.
set -u

DRY=0
for a in "$@"; do
  case "$a" in
    --dry-run) DRY=1 ;;
    -h | --help) sed -n '2,9p' "$0"; exit 0 ;;
    *) echo "unknown argument $a (--dry-run, --help)" >&2; exit 2 ;;
  esac
done

# The branch under test: the one checked out (its clean tip, as on origin, is required below).
BRANCH=$(git -C "$(dirname "$0")" rev-parse --abbrev-ref HEAD 2>/dev/null)
SOCK=/var/run/doze-fixd.sock
LOGF=/var/log/doze-fixd.log
REPO=$(cd "$(dirname "$0")/../.." && pwd)
TARGET="$REPO/target-fixd-check"
D="$TARGET/release/doze"
PROOF_DIR=/Users/srini/Code/doze-dev/proof
PROOF="$PROOF_DIR/fixd-check-$(date +%Y-%m-%d-%H%M%S)$([ $DRY = 1 ] && echo -dry).log"
PASSES=0
FAILS=0
# The check's own scratch files: a private folder, never fixed names in a shared /tmp.
WORK=$(mktemp -d "${TMPDIR:-/tmp}/fixd-check.XXXXXX") || { echo "mktemp failed" >&2; exit 1; }

mkdir -p "$PROOF_DIR"
exec > >(tee -a "$PROOF") 2>&1
# The script's own lines go to fd 3 (the terminal and the proof log), so a command's output sent to a file never
# swallows the line that shows the command.
exec 3>&1

say() { printf '%s\n' "$*" >&3; }
pass() { PASSES=$((PASSES + 1)); say "PASS  $*"; }
fail() { FAILS=$((FAILS + 1)); say "FAIL  $*"; }
# A command as root: printed always, run only for real (sudo's ticket from the one password).
root() {
  say "  # as root: $*"
  [ $DRY = 1 ] && return 0
  sudo -n "$@"
}
# A command as the person: printed, and run for real only.
me() {
  say "  \$ $*"
  [ $DRY = 1 ] && return 0
  "$@"
}
# Asks fixd the way doze does (its own client, doze __fixd-ask: one line out, the reply read back): the check proves the
# product path. /usr/bin/nc was dropped: it can write and close before a freshly started fixd reads (2026-11-29).
ask_fixd() { # <verb> | --line '<json>': fixd's reply line on stdout
  "$D" __fixd-ask "$@" 2>&1
}
now_ms() { perl -MTime::HiRes=time -e 'printf "%d", time * 1000'; }
# The pid bound to UDP port $1 (the zone resolver's), as the person sees it.
holder() { lsof -nP -t -iUDP:"$1" 2>/dev/null | head -1; }
# The zone resolver's port, as fixd was installed with (/etc/resolver/doze's).
ZPORT=5323
# The installed network daemon (and repair helper): netd runs it as `$HELPER __doze-netd …`.
HELPER=/Library/PrivilegedHelperTools/dev.doze.netd
# Whether pid $1 is the network daemon.
is_netd() { case "$(ps -o command= -p "$1" 2>/dev/null)" in "$HELPER __doze-netd"*) return 0 ;; esac; return 1; }
# The running network daemon's pid, if any.
netd_pid() { pgrep -n -f "^$HELPER __doze-netd" 2>/dev/null; }
# What pid $1 is, said plainly: the network daemon, a stack's daemon (by its doze.hcl), or its command.
who() {
  local c
  c=$(ps -o command= -p "$1" 2>/dev/null)
  case "$c" in
    "") echo "pid $1 (gone)" ;;
    "$HELPER __doze-netd"*) echo "netd (pid $1)" ;;
    *" __daemon --config "*) echo "the stack daemon for ${c##* --config } (pid $1)" ;;
    *) echo "pid $1 (${c:0:80})" ;;
  esac
}
# Whether netd holds $ZPORT within $1 seconds. A doze program holding it hands it back within seconds of netd's start
# (#217, netd 7); one from before #217 never does, and netd stands by for it for ever (the owner's Mac, 2026-12-05: a
# stack daemon from before #217 held it all day and doctor said all was well).
netd_holds_within() {
  local t0 h
  t0=$(now_ms)
  while :; do
    h=$(holder $ZPORT)
    [ -n "$h" ] && is_netd "$h" && return 0
    [ $(($(now_ms) - t0)) -gt $(($1 * 1000)) ] && return 1
    sleep 0.2
  done
}
# Why netd does not hold $ZPORT, for a FAIL line.
not_netd_why() {
  local h n
  h=$(holder $ZPORT)
  n=$(netd_pid)
  if [ -z "$n" ]; then
    echo "no netd runs"
  elif [ -z "$h" ]; then
    echo "netd (pid $n) runs but nobody holds $ZPORT"
  else
    echo "$(who "$h") holds it and netd (pid $n) stands by for it: that program is from a doze before #217 and never hands the resolver back; restart it on a current doze (for a stack: doze down, then doze up, from the app or CLI of main)"
  fi
}
# Whether scutil --dns lists `$1` within `$2` seconds (looked at every 0.1 s); prints how long it took.
listed_within() {
  local t=0 max=$(( $2 * 10 ))
  while [ $t -le $max ]; do
    if scutil --dns | grep -q "domain   : $1$"; then
      printf '%d.%ds' $((t / 10)) $((t % 10))
      return 0
    fi
    sleep 0.1
    t=$((t + 1))
  done
  return 1
}
# The route this check writes for itself (its own name under route-diag's unregistered parent), removed at the end.
TESTROUTE="fixdcheck$(date +%s).doze-routediag.dev"
POKE="printf 'notify State:/Network/PrivateDNS\\n' | /usr/sbin/scutil"
drop_testroute() {
  [ $DRY = 1 ] && return 0
  if [ -e "/etc/resolver/$TESTROUTE" ]; then
    sudo -n rm -f "/etc/resolver/$TESTROUTE" && sudo -n sh -c "$POKE"
  fi
}

rollback() {
  drop_testroute
  say ""
  say "── ROLLBACK (back to main's network daemon, no repair helper): run these if you want to undo this check ──"
  say "sudo launchctl bootout system /Library/LaunchDaemons/dev.doze.fixd.plist"
  say "sudo rm -f /Library/LaunchDaemons/dev.doze.fixd.plist /var/run/doze-fixd.sock /var/run/doze-fixd.state /var/run/doze-fixd.tmp /var/log/doze-fixd.log /var/log/doze-fixd.log.1 /etc/.doze-resolver-*.tmp"
  say "doze dns-setup"
  say "doze doctor"
  say "rm -rf '$TARGET'"
  say "(doze is your normal one, $(command -v doze 2>/dev/null || echo 'the app'\''s CLI'): its dns-setup puts main's netd back;"
  say " doctor confirms; the last line frees the release build. ~/.doze/fixed.json is harmless and may stay.)"
  say ""
  rm -rf "$WORK"
  say "result: $PASSES passed, $FAILS failed$([ $DRY = 1 ] && echo ' (dry run: nothing ran)')"
  say "proof log: $PROOF"
}
trap rollback EXIT

say "doze fixd machine check · $(sw_vers -productVersion 2>/dev/null) · $(date -u +%Y-%m-%dT%H:%M:%SZ)$([ $DRY = 1 ] && echo ' · DRY RUN')"

# ── 1. The branch tip, and nothing else ───────────────────────────────────────────────────────────────────────────
head=$(git -C "$REPO" rev-parse HEAD)
name=$(git -C "$REPO" rev-parse --abbrev-ref HEAD)
tip=$(git -C "$REPO" ls-remote origin "refs/heads/$BRANCH" 2>/dev/null | cut -f1)
[ -n "$tip" ] || tip=$(git -C "$REPO" rev-parse "$BRANCH" 2>/dev/null)
say "repo   $REPO"
say "HEAD   $head ($name)"
say "tip    ${tip:-?} ($BRANCH)"
if [ "$head" != "$tip" ] || [ -n "$(git -C "$REPO" status --porcelain --untracked-files=no)" ]; then
  say "refusing: HEAD must be the clean tip of $BRANCH (git fetch && git checkout $BRANCH && git reset --hard origin/$BRANCH)"
  trap - EXIT
  exit 2
fi

# ── 2. A release build of its own ─────────────────────────────────────────────────────────────────────────────────
say ""
say "==> release build into $TARGET"
me env CARGO_TARGET_DIR="$TARGET" CARGO_BUILD_JOBS=4 nice -n 10 cargo build -q --release -p doze-cli || {
  fail "the release build"
  exit 1
}

# The build must carry exactly one build-id marker (setup reads the installed copy's): with none, every check would
# call the helper "an older build".
say "==> the built doze carries one build id"
say "  \$ grep -a -o 'DOZE-NETD-BUILD=<16 hex>;' $D | wc -l"
if [ $DRY = 0 ]; then
  marks=$(grep -a -o 'DOZE-NETD-BUILD=[0-9a-f]\{16\};' "$D")
  count=$(printf '%s' "$marks" | grep -c .)
  if [ "$count" = 1 ]; then
    pass "the built doze carries one build id ($marks)"
  else
    fail "the built doze carries $count build-id markers, not one: stopping"
    exit 1
  fi
fi

# Before any change: a netd already running but standing by for another program that does not hand the resolver back
# would make every netd step below fail for a reason that is not fixd's. Stop now, with no password spent.
if [ $DRY = 0 ] && [ -n "$(netd_pid)" ]; then
  say "==> netd holds the zone's resolver (port $ZPORT)"
  if netd_holds_within 12; then
    pass "$(who "$(holder $ZPORT)") holds $ZPORT"
  else
    fail "netd does not hold $ZPORT: $(not_netd_why); stopping before any change"
    exit 1
  fi
fi

# ── 3. Warn, then the one password ────────────────────────────────────────────────────────────────────────────────
say ""
say "This installs this branch's doze as the network daemon and its repair helper (doze dns-setup)."
say ".doze names drop for a few seconds while the daemon restarts, and three more times below on purpose; each drop also"
say "resets open connections to your stacks through .doze (their clients reconnect). The Doze app may"
say "say the setup is not current: do NOT accept its prompt while this runs. Ctrl-C now to stop."
if [ $DRY = 0 ]; then
  read -r -p "Press Enter to go on: " _
  sudo -v || { fail "sudo"; exit 1; }
  ( while sleep 30; do sudo -n -v 2>/dev/null || exit; done ) &
  KEEP=$!
  disown "$KEEP" 2>/dev/null # so its end is not announced ("Terminated: 15")
  trap 'kill $KEEP 2>/dev/null; rollback' EXIT
fi
say "  # as root (doze's own one script, shown by: $D dns-setup --dry-run)"
# Without a working setup there is no helper to put the route back, so stop here: the steps below remove the route.
me "$D" dns-setup || { fail "doze dns-setup (stopping: nothing else was changed)"; exit 1; }

# What runs as netd and fixd must be this build: a dns-setup that found "nothing to do" once left yesterday's helper
# running (2026-11-30), and every step below then tested old code. Stop loudly if the installed copy is not this one.
say "==> the installed helper is this build"
me shasum -a 256 "$HELPER" "$D"
if [ $DRY = 0 ]; then
  inst=$(shasum -a 256 "$HELPER" 2>/dev/null | cut -d' ' -f1)
  built=$(shasum -a 256 "$D" | cut -d' ' -f1)
  if [ -n "$inst" ] && [ "$inst" = "$built" ]; then
    pass "the installed helper is this build (sha256 ${built:0:12})"
  else
    fail "THE INSTALLED HELPER IS NOT THIS BUILD (installed ${inst:0:12}, built ${built:0:12}): every step below would test other code; stopping"
    exit 1
  fi
fi

# The netd steps below judge netd by who holds the resolver, so netd must hold it now (setup restarted it). A doze
# program from before #217 holding it never hands it back; stop rather than blame fixd for it.
say "==> netd holds the zone's resolver (port $ZPORT) after setup"
if [ $DRY = 0 ]; then
  if netd_holds_within 15; then
    pass "$(who "$(holder $ZPORT)") holds $ZPORT"
  else
    fail "netd does not hold $ZPORT 15 s after setup: $(not_netd_why); stopping"
    exit 1
  fi
fi

# ── 4. Each piece ─────────────────────────────────────────────────────────────────────────────────────────────────
say ""
say "==> the socket: the person's, mode 0600, in root's /var/run"
me ls -l "$SOCK"
if [ $DRY = 0 ]; then
  l=$(ls -l "$SOCK" 2>&1)
  case "$l" in
    "srw-------"*" $(id -un) "*) pass "socket srw------- owned by $(id -un)" ;;
    *) fail "socket: $l" ;;
  esac
fi

say "==> launchd has the job"
if root launchctl print system/dev.doze.fixd >"$WORK"/job.txt 2>&1 && [ $DRY = 0 ]; then
  pass "launchctl print system/dev.doze.fixd ($(grep -m1 -E '^\s*state = ' "$WORK"/job.txt | xargs))"
elif [ $DRY = 0 ]; then
  fail "launchctl print system/dev.doze.fixd: $(head -2 "$WORK"/job.txt)"
fi

say "==> the zone route removed: doctor puts it back with no password"
root rm -f /etc/resolver/doze
me "$D" doctor >"$WORK"/doctor1.txt 2>&1
if [ $DRY = 0 ]; then
  cat "$WORK"/doctor1.txt
  grep -q "fixed: resolver route" "$WORK"/doctor1.txt && pass "doctor: fixed: resolver route" || fail "doctor did not say fixed: resolver route"
  [ -f /etc/resolver/doze ] && pass "/etc/resolver/doze is back: $(tr '\n' ' ' </etc/resolver/doze)" || fail "/etc/resolver/doze is still missing"
  if took=$(listed_within doze 2); then pass "scutil --dns lists doze within 2 s (${took})"; else fail "scutil --dns does not list doze within 2 s of the repair"; fi
fi

say "==> doctor again: nothing to repair, the repair shown from the record"
me "$D" doctor >"$WORK"/doctor2.txt 2>&1
if [ $DRY = 0 ]; then
  grep -q "fixed: resolver route" "$WORK"/doctor2.txt && fail "doctor repaired the route again" || pass "doctor: no repair this time"
  grep -q "ago: the zone's route /etc/resolver/doze was missing" "$WORK"/doctor2.txt && pass "doctor shows the repair: fixed … ago" || fail "doctor did not show the recorded repair"
fi

say "==> an unknown verb is refused"
say "  \$ $D __fixd-ask --line '{\"verb\":\"nope\"}'"
if [ $DRY = 0 ]; then
  r=$(ask_fixd --line '{"verb":"nope"}')
  say "  $r"
  case "$r" in *'"refused":"unknown-verb"'*) pass "unknown verb refused" ;; *) fail "unknown verb: $r" ;; esac
fi

say "==> a new route of the check's own, then fixd's reload: listed within 1 s"
root sh -c "printf 'nameserver 127.0.0.1\\nport 9\\n' > /etc/resolver/$TESTROUTE"
say "  \$ $D __fixd-ask reload"
if [ $DRY = 0 ]; then
  sleep 6
  r=$(ask_fixd reload)
  say "  $r"
  case "$r" in *'"ok":true'*) pass "fixd reload ok" ;; *) fail "fixd reload: $r" ;; esac
  if took=$(listed_within "$TESTROUTE" 1); then pass "scutil --dns lists $TESTROUTE within 1 s of the reload (${took})"; else fail "scutil --dns does not list $TESTROUTE within 1 s of the reload"; fi
fi
say "  # as root: rm -f /etc/resolver/$TESTROUTE, then $POKE"
drop_testroute

say "==> reload twice: done, then held off by the rate limit"
say "  \$ $D __fixd-ask reload   (twice)"
if [ $DRY = 0 ]; then
  sleep 6
  r1=$(ask_fixd reload)
  r2=$(ask_fixd reload)
  say "  $r1"
  say "  $r2"
  case "$r1" in *'"ok":true'*) pass "first reload ok" ;; *) fail "first reload: $r1" ;; esac
  case "$r2" in *'"refused":"rate"'*) pass "second reload held off: rate" ;; *) fail "second reload: $r2" ;; esac
fi

say "==> another user (nobody) cannot connect"
say "  # as root: sudo -u nobody nc -U $SOCK"
if [ $DRY = 0 ]; then
  r=$(printf '{"verb":"reload"}\n' | sudo -n -u nobody /usr/bin/nc -U -w 3 "$SOCK" 2>&1)
  case "$r" in
    *'"ok":true'* | *'"ok":false'*) fail "nobody reached fixd: $r" ;;
    "" | *[Pp]ermission\ denied* | *"Connection refused"*) pass "nobody denied (${r:-no connection})" ;;
    *) fail "nobody: unexpected reply: $r" ;;
  esac
fi

say "==> the network daemon stopped: doctor starts it again"
root launchctl kill TERM system/dev.doze.netd
me "$D" doctor >"$WORK"/doctor3.txt 2>&1
if [ $DRY = 0 ]; then
  if grep -q "fixed: network" "$WORK"/doctor3.txt; then
    pass "doctor: fixed: network (kick-netd)"
  elif grep -qE "names: network +.*served by the doze network daemon|✓ names: network" "$WORK"/doctor3.txt; then
    pass "the network daemon is back (launchd restarted it before doctor looked; KeepAlive)"
  else
    grep "network" "$WORK"/doctor3.txt
    fail "the network daemon did not come back"
  fi
fi

say "==> netd stopped twice: launchd holds the second restart back (ThrottleInterval 10 s); kick-netd answers in 1-2 s"
say "  (fixd waits at most 1 s for launchctl kickstart, which blocks until the throttle runs out; it used to wait it"
say "   out, 10 s, and the ask gave up at 5 s: \"fixd did not answer within 5.0 s\", the owner's Mac, 2026-12-05)"
root launchctl kill TERM system/dev.doze.netd
if [ $DRY = 0 ]; then
  sleep 11 # the kick's own rate limit (10 s), from the doctor step's kick
  n1=
  if netd_holds_within 5; then
    n1=$(holder $ZPORT)
    say "  $(who "$n1") holds $ZPORT"
  else
    say "  (netd does not hold $ZPORT yet: $(not_netd_why); the step goes on)"
  fi
fi
root launchctl kill TERM system/dev.doze.netd
say "  \$ $D __fixd-ask kick-netd   (at once, timed)"
if [ $DRY = 0 ]; then
  t0=$(now_ms)
  r=$(ask_fixd kick-netd)
  code=$?
  took=$(($(now_ms) - t0))
  say "  $r"
  say "  (exit $code, answered in $took ms)"
  if [ $code = 0 ] && [ $took -le 2000 ]; then
    pass "kick-netd answered ok in $took ms, inside the throttle"
  else
    fail "kick-netd inside the throttle: exit $code after $took ms (wanted 0 within 2000 ms): $r"
  fi
  case "$r" in
    *"holding its restart back"*) pass "fixd said launchd is holding netd's restart back (the kickstart was still waiting at 1 s)" ;;
    *) fail "fixd did not say launchd is holding the restart back: the kick was not inside the throttle, so this step proved nothing" ;;
  esac
  # The new netd, not just anyone: a stack's daemon takes the resolver the moment netd's file goes (#217), and hands it
  # back when the new netd starts.
  while :; do
    n2=$(holder $ZPORT)
    [ -n "$n2" ] && [ "$n2" != "${n1:-x}" ] && is_netd "$n2" && break
    [ $(($(now_ms) - t0)) -gt 11000 ] && break
    sleep 0.05
  done
  took=$(($(now_ms) - t0))
  if [ -n "${n2:-}" ] && [ "$n2" != "${n1:-x}" ] && is_netd "$n2"; then
    pass "a new netd (pid $n2) holds $ZPORT $took ms after the kick (launchd's throttle, 10 s at most)"
  else
    fail "no new netd holds $ZPORT within 11 s of the kick: $(not_netd_why)"
  fi
fi

say "==> what fixd logged"
me tail -n 15 "$LOGF"
if [ $DRY = 0 ]; then
  t=$(tail -n 40 "$LOGF" 2>/dev/null)
  for want in "verb=zone-route ok" "verb=reload ok" "refused=rate" "refused=unknown-verb"; do
    case "$t" in *"$want"*) pass "log: $want" ;; *) fail "log lacks $want" ;; esac
  done
  case "$t" in *"verb=kick-netd ok"*) pass "log: verb=kick-netd ok" ;; *) fail "log lacks verb=kick-netd ok" ;; esac
fi

[ $FAILS = 0 ]
