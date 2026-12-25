#!/bin/sh
# engine-smoke.sh <Doze.app>
#
# The Doze Containers engine as Doze.app carries it, started from the bundle's own files with a home of its own
# (doze-containers' docs/port/containers/PACKAGING.md): the daemon in Contents/Helpers, its assets in Contents/Resources/containers
# (the manifest check passes through the links there). It must answer the Docker API's ping and version without a
# VM, say its resident memory, and exit by itself when idle. No VM is started: GitHub's macOS runners
# (release.yml) cannot run one, so booting it stays a test on a real Mac (`docker run --rm alpine echo ok` against the same files).
set -eu
APP=$1
assets="$APP/Contents/Resources/containers"
# doze-containerd; doze-containersd in an engine up to 0.1.10.
daemon=$(ls "$APP"/Contents/Helpers/doze-container*d 2>/dev/null | head -1)
[ -x "$daemon" ] || { echo "engine-smoke: no doze-containerd in $APP/Contents/Helpers (app-bundle --engine-pin)" >&2; exit 1; }
# A run directory short enough for a Unix socket's path (at most 103 bytes on macOS).
run=$(mktemp -d /tmp/dzs.XXXXXX)
data=$(mktemp -d)
pid=
cleanup() {
  [ -z "$pid" ] || kill "$pid" 2>/dev/null || true
  rm -rf "$run" "$data"
}
trap cleanup EXIT
"$daemon" --data "$data" --run "$run" --assets "$assets" --registry-port off --idle-exit-secs 3 2> "$run/daemon.log" &
pid=$!
n=0
until curl -fsS --unix-socket "$run/docker.sock" http://d/_ping > /dev/null 2>&1; do
  n=$((n + 1))
  if [ $n -ge 100 ] || ! kill -0 "$pid" 2>/dev/null; then
    echo "engine-smoke: the daemon did not answer within 10 s" >&2
    cat "$run/daemon.log" >&2
    exit 1
  fi
  sleep 0.1
done
echo "ping: $(curl -fsS --unix-socket "$run/docker.sock" http://d/_ping)"
curl -fsS --unix-socket "$run/docker.sock" http://d/version | grep -q '"ApiVersion"' || {
  echo "engine-smoke: /version did not answer" >&2
  exit 1
}
echo "daemon idle, VM asleep: $(ps -o rss= -p "$pid" | tr -d ' ') KB resident"
if pgrep -f "doze-vm[m] --run $run" > /dev/null; then
  echo "engine-smoke: a ping or a version started the VM" >&2
  exit 1
fi
# Idle exit (3 s here, 30 s by default): nothing runs while the engine is unused.
n=0
while kill -0 "$pid" 2>/dev/null; do
  n=$((n + 1))
  [ $n -lt 200 ] || { echo "engine-smoke: the daemon did not exit within 20 s of idle" >&2; exit 1; }
  sleep 0.1
done
pid=
echo "engine-smoke: ok (idle exit after $((n / 10)) s)"
