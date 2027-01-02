#!/usr/bin/env bash
# The desktop app on this Mac: what CI's `macos-app` job did until 2026-12-24, when CI stopped using macOS runners.
# `cargo xtask mac-check` runs it whole; `just app-lint` runs its first part alone.
#
#   tools/mac-check/app.sh          lint and tests; the weight line; Doze.app bundled, signed ad hoc and its containers
#                                   engine started; every screen drawn offscreen; an idle window's frames counted
#   tools/mac-check/app.sh lint     the lint and tests only
#
# The screens are kept in <target>/mac-check/shots, to look at (CI kept them as the run's artifacts). The bundle is made
# in a temporary folder and deleted. It differs from CI's in its identity (its own id and no doze:// scheme, so that
# Launch Services never takes it for the installed app) and is always signed ad hoc: signing with a Developer ID and
# notarising are tools/release-mac's. The idle check opens a window three times, about 16 seconds each, the first time
# over the others; it never takes the focus, and clicks go through it.
set -euo pipefail
cd "$(dirname "$0")/../.."
[ "$(uname -s)" = Darwin ] || { echo "app.sh: this is not a Mac" >&2; exit 1; }
step() { echo; echo "== $*"; }
target=${CARGO_TARGET_DIR:-target}

# Everything below that asks for doze's home, the tests too, gets an empty one, never the person's ~/.doze.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export DOZE_HOME="$tmp/home"
mkdir "$DOZE_HOME"

step "the Metal toolchain"
xcrun metal --version > /dev/null 2>&1 || {
  echo "app.sh: no Metal toolchain (Xcode ships it apart): run \`xcodebuild -downloadComponent MetalToolchain\`" >&2
  exit 1
}

step "lint and tests"
cargo clippy -p doze-app --all-targets --features capture -- -D warnings
cargo clippy -p doze-app --all-targets -- -D warnings
cargo clippy -p doze-os --features ui --all-targets -- -D warnings
cargo test -p doze-app --features capture
if [ "${1:-}" = lint ]; then exit 0; fi

# The binary at most 23,500,000 B, and at most 760 packages with the CLI, its live view and the core inside. It may grow to
# 30 MB, for features (docs/size.md); raise the line here and say why. It is 23,435,808 B with the first start of a
# database that is waited for and asked about, saved files that the system tells of, who answers at an app's port, and shared
# containers that a newer doze takes over. No new library.
# The release-app build has no capture.
step "the app's weight line"
cargo build --profile release-app -p doze-app
size=$(stat -f %z "$target/release-app/doze-app")
crates=$(cargo tree -p doze-app --prefix none --edges normal --target aarch64-apple-darwin | sort -u | wc -l | tr -d ' ')
echo "doze-app: $size bytes, $crates packages"
[ "$size" -le 23500000 ] || { echo "doze-app over its line, 23,500,000 B (docs/size.md; ceiling 30 MB)"; exit 1; }
[ "$crates" -le 760 ] || { echo "doze-app over 760 packages (docs/size.md)"; exit 1; }

step "Doze.app, and the containers engine inside it"
# Never a maintainer's identity: this bundle is thrown away.
unset DOZE_SIGN_ID
cargo xtask app-bundle --no-build --id dev.doze.app.maccheck --no-scheme --version 0.0.1 --engine-pin --out "$tmp"
plutil -p "$tmp/Doze.app/Contents/Info.plist"
codesign -dv "$tmp/Doze.app"
codesign --verify --deep --strict "$tmp/Doze.app"
# The scheme the shipped bundle has and this one leaves out is still a property list.
plist=$(cat apps/doze-app/bundle/Info.plist)
scheme=$(cat apps/doze-app/bundle/scheme.plist)
printf '%s\n' "${plist/__SCHEME__/$scheme}" > "$tmp/scheme-check.plist"
plutil -lint "$tmp/scheme-check.plist"
# The pinned engine, started from the bundle's own files (the script starts no VM).
sh packaging/darwin/engine-smoke.sh "$tmp/Doze.app"
ditto -c -k --keepParent "$tmp/Doze.app" "$tmp/Doze.app.zip"

step "the screens, offscreen (fixture daemon → hub → page)"
cargo build -p doze-app --features capture
app=$target/debug/doze-app
shots=$target/mac-check/shots
rm -rf "$shots"
mkdir -p "$shots"
for mode in dark light; do
  "$app" shot --fixture market --screen map --mode $mode --size 1280x800 --out "$shots"/map-market-$mode.png
  "$app" shot --fixture market --screen palette --mode $mode --size 1280x800 --out "$shots"/palette-$mode.png
  "$app" shot --fixture market --screen help --mode $mode --size 1280x800 --out "$shots"/help-$mode.png
  for fx in shop crash market none; do
    "$app" shot --fixture $fx --screen library --mode $mode --out "$shots"/library-$fx-$mode.png
  done
  for sc in tiles list grid; do
    "$app" shot --fixture shop --screen $sc --mode $mode --out "$shots"/$sc-shop-$mode.png
    "$app" shot --fixture shop --stack acme --screen $sc --mode $mode --out "$shots"/$sc-stopped-$mode.png
  done
  "$app" shot --fixture market --screen grid --hover orders/catalog --mode $mode --out "$shots"/grid-market-tip-$mode.png
done
"$app" shot --fixture market --screen map --select gateway --size 1280x800 --out "$shots"/map-market-selected.png
"$app" shot --fixture market --screen map --size 900x620 --out "$shots"/map-market-small.png
"$app" shot --synth 2000 --screen map --size 2560x1440 --out "$shots"/map-2k-fit.png
"$app" shot --synth 2000 --screen map --size 2560x1440 --zoom 1 --at 3000,3000 --out "$shots"/map-2k-100.png
"$app" shot --synth 2000 --screen map --size 2560x1440 --zoom 1 --select data0-session-48 --out "$shots"/map-2k-selected.png
"$app" shot --fixture crash --screen list --select api --out "$shots"/list-crash-api.png
"$app" shot --fixture shop --screen list --density compact --out "$shots"/list-shop-compact.png
"$app" shot --synth 2000 --screen list --out "$shots"/list-2k.png
"$app" shot --synth 2000 --screen grid --out "$shots"/grid-2k.png
# M2: the dialogs, the sheets, a failed start, the empty folder (each done through the same calls a key makes)
for act in sleep restart reset-typed; do "$app" shot --fixture shop --screen list --select db --act $act --out "$shots"/act-$act.png; done
for act in stops-long stop-now; do "$app" shot --fixture shop --screen list --act $act --out "$shots"/act-$act.png; done
for act in busy start preflight failed recent; do "$app" shot --fixture shop --stack acme --screen tiles --act $act --out "$shots"/act-$act.png; done
for mode in dark light; do "$app" shot --fixture shop --screen tiles --act restart-refused --mode $mode --out "$shots"/act-restart-refused-$mode.png; done
for act in remove empty-found empty; do "$app" shot --fixture shop --screen library --act $act --out "$shots"/act-$act.png; done
"$app" shot --fixture modules --screen instance --select events --tab console:_ --act action-typed --out "$shots"/act-action.png
# M2: ⌘K and Needs you (the bell, the alerts, the away strip), and a failed start in Needs you
"$app" shot --fixture shop --screen palette --query "sleep ca" --out "$shots"/palette-sleep-ca.png
"$app" shot --fixture shop --screen palette --scope shop/db --out "$shots"/palette-scope.png
"$app" shot --fixture crash --screen palette --query api --out "$shots"/palette-crash-api.png
for over in bell alerts away; do "$app" shot --fixture crash --screen tiles --over $over --out "$shots"/attn-$over.png; done
"$app" shot --fixture shop --stack acme --screen tiles --act failed --over bell --out "$shots"/attn-failed.png
# M3: a notification said in the app (no bundle)
"$app" shot --fixture crash --screen library --over note --out "$shots"/notify-in-app.png
"$app" shot --synth 2000 --screen grid --at 3000,20000 --out "$shots"/grid-2k-scrolled.png

# A window left alone draws only when a word to the minute changes (at most 2 frames a minute), a hidden one nothing
# (each frame keeps ~150 MB of GPU memory; docs/size.md), and every run here keeps
# its hands off the person's input (crate::handsoff: exit 3 if the window took the focus).
step "an idle window draws (almost) nothing"
# The first one's memory too, still, hidden after use and closed: what the release-app build measured (55, 59 and 35 MB,
# 2027-01-02) plus 20 MB and 10 %. That margin would hide a drawable too many (71 MB), so those are counted. It is on top
# of the other windows: one covered from the start holds one drawable whatever the code does.
"$app" bench --fixture market --on-top --idle 15 --closed 3 --check --per-minute 2 \
  --drawables 1 --settled 81 --hidden-after 85 --closed-budget 59
"$app" bench --fixture market --idle 15 --closed 1 --check --hidden
# A console tab left open with a busy stream: its lines are measured once, then it draws no more than any page.
"$app" bench --fixture consoles --screen service --select store --tab console:_ --idle 15 --closed 1 --check --per-minute 2

step "the screens inside a stack (instance, logs, consoles)"
for mode in dark light; do
  "$app" shot --fixture shop --screen instance --select api --mode $mode --out "$shots"/instance-api-$mode.png
  "$app" shot --fixture crash --screen instance --select api --mode $mode --out "$shots"/instance-crash-$mode.png
  "$app" shot --fixture shop --screen logs --mode $mode --out "$shots"/logs-all-$mode.png
  "$app" shot --fixture modules --screen instance --select events --tab console:_ --mode $mode --out "$shots"/console-events-$mode.png
done
"$app" shot --fixture shop --screen instance --select db --out "$shots"/instance-db.png
"$app" shot --fixture shop --screen instance --select migrate --out "$shots"/instance-task.png
"$app" shot --fixture shop --screen instance --select api --tab logs --filter "/GET|slow/" --out "$shots"/logs-api-pattern.png
"$app" shot --fixture shop --screen logs --filter orders --find-mode --out "$shots"/logs-all-find.png
"$app" shot --fixture modules --screen instance --select db --tab console:activity --out "$shots"/console-db.png
# The consoles fixture: every real module's console (from their pinned snapshots), made-up ones and one newer than the app.
for c in store cache db events; do
  "$app" shot --fixture consoles --screen instance --select $c --tab console:_ --out "$shots"/console-$c-fixture.png
done
for t in overview requests errors; do
  "$app" shot --fixture consoles --screen instance --select gauge --tab console:$t --out "$shots"/console-gauge-$t.png
done
"$app" shot --fixture consoles --screen instance --select gauge --tab console:overview --sort 2:down --filter profile:with --out "$shots"/console-gauge-sorted.png
"$app" shot --fixture market-portclash --screen instance --select gateway --hold 8000 --out "$shots"/instance-portclash.png

echo
echo "app.sh: ok; $(find "$shots" -name '*.png' | wc -l | tr -d ' ') screens in $shots"
