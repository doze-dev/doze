# doze's tasks. `just` lists them. Each recipe is a name for a command this repo already runs (cargo xtask, the CI
# scripts in .github/ci, the bun workspaces); the commands stay the source of truth, so CI and `just` cannot drift.

set shell := ["bash", "-euo", "pipefail", "-c"]

# List the recipes.
default:
    @just --list --unsorted

# ── Everyday ────────────────────────────────────────────────────────────────────────────────────────────────────────

# The pre-push checks (fmt, clippy, lint-size, fuzz-check, tests). Push only when this exits 0. A full pass stamps the
# tree it checked, which the pre-push hook looks for (`just hooks`).
gates *args:
    cargo xtask gates {{ args }}

# The gates without the slow steps.
quick:
    cargo xtask gates --quick

# Format everything.
fmt:
    cargo fmt

# Opt in to the committed git hooks (.githooks): pre-commit checks the format and the CI planner's guard; pre-push
# refuses a tree the gates have not passed (`DOZE_SKIP_GATES=1 git push` bypasses it), and one that could reach macOS
# and `just mac-check` has not passed (`DOZE_SKIP_MAC=1`).
# `git config --unset core.hooksPath` opts out.
hooks:
    git config core.hooksPath .githooks

# Clippy as CI runs it (the desktop app has its own recipe: `just app-lint`).
lint:
    cargo clippy --workspace --exclude doze-app --all-targets -- -D warnings

# Tests: the whole workspace (less the app), or one crate (`just test doze-fetch`), extra args passed to cargo.
test crate="" *args:
    if [ -z "{{ crate }}" ]; then cargo test --workspace --exclude doze-app {{ args }}; else cargo test -p {{ crate }} {{ args }}; fi

# Type-check a crate (or the workspace) without building it.
check crate="":
    if [ -z "{{ crate }}" ]; then cargo check --workspace --exclude doze-app --all-targets; else cargo check -p {{ crate }} --all-targets; fi

# ── CI, locally ─────────────────────────────────────────────────────────────────────────────────────────────────────

# CI's `check` job: fmt, clippy, tests, themes, sizes.
ci-check:
    .github/ci/check.sh

# CI's `os` job: doze-os and the module protocol.
ci-os:
    .github/ci/os.sh

# CI's `modules` job: each module boots its published engine on this machine's target (needs GH_TOKEN).
ci-modules target=`rustc -vV | sed -n 's/^host: //p'`:
    .github/ci/modules.sh {{ target }}

# CI has no macOS job. What passes is stamped beside the tree, which the pre-push hook looks for.
# What this branch needs checked on a Mac: the workspace, the os packages, the app, the modules (gh). `--all`: every part.
mac-check *args:
    cargo xtask mac-check {{ args }}

# Release size, package count and idle memory against xtask/weight-limits.txt (one package, or all).
weight *packages:
    cargo xtask weight {{ packages }}

# Regenerate what is generated: the app's themes.
generate:
    cargo xtask themes

# Fail if anything generated is stale (CI's check).
generate-check:
    cargo xtask themes --check

# ── Fuzzing (nightly, cargo-fuzz) ───────────────────────────────────────────────────────────────────────────────────

# Every fuzz target, by crate.
fuzz-list:
    for d in crates/*/fuzz; do c=${d#crates/}; echo "${c%/fuzz}: $(ls $d/fuzz_targets | sed 's/\.rs$//' | tr '\n' ' ')"; done

# Fuzz one target for a while, from its seeds (`just fuzz doze-module-proto fuzz_frame 60`).
fuzz crate target seconds="30":
    cd crates/{{ crate }}/fuzz && mkdir -p corpus/{{ target }} && \
      seeds=$([ -d seeds/{{ target }} ] && echo seeds/{{ target }} || true) && \
      cargo +nightly fuzz run {{ target }} corpus/{{ target }} $seeds -- -max_total_time={{ seconds }}

# Every marked parser has a fuzz target.
fuzz-check:
    cargo xtask fuzz-check

# ── Release builds ──────────────────────────────────────────────────────────────────────────────────────────────────

# doze, the CLI alone (the size-built `release-doze` profile CI weighs).
build-doze:
    cargo build --locked --profile release-doze -p doze-cli

# ── Desktop app (macOS) ─────────────────────────────────────────────────────────────────────────────────────────────

# Run the app from source.
app *args:
    cargo run -p doze-app -- {{ args }}

# Lint and test the app: the first part of `just mac-check`, which is what stamps the tree.
app-lint:
    tools/mac-check/app.sh lint

# Doze.app, signed ad hoc (or with DOZE_SIGN_ID), into target/bundle unless --out says otherwise.
app-bundle *args:
    cargo xtask app-bundle {{ args }}

# "Doze Preview.app" (its own identity, never the installed app's place), into target/bundle unless out says otherwise.
app-preview out="target/bundle":
    cargo xtask app-bundle --profile release-app --out {{ out }} --id dev.doze.preview --name "Doze Preview" --no-scheme

# First-frame time and idle memory (`just app-bench --real 6 --churn`); see apps/doze-app/src/cli.rs for the flags.
app-bench *args:
    cargo run --profile release-app -p doze-app -- bench {{ args }}

# ── This machine, for real ──────────────────────────────────────────────────────────────────────────────────────────

# Networking and trust on this machine (keychain, /etc/resolver, launchd; resolved and the CA bundle on Linux), in a
# private home it cleans up after: one sudo. --dry-run runs nothing as root; --help lists the rest (tools/machine-test).
machine-test *args:
    bun tools/machine-test/run.ts {{ args }}

# macOS: proves doze's repair helper (fixd) on this Mac, a PASS or FAIL line per piece; one password, and prints the
# rollback. --dry-run prints every root command and runs none (tools/machine-test/fixd-check.sh).
fixd-check *args:
    bash tools/machine-test/fixd-check.sh {{ args }}

# macOS: proves the network daemon is the preferred holder of the zone resolver: Part A in a temp home (a stack daemon
# stands back, takes over when netd stops, hands back when it starts), Part B on the real job (KeepAlive, throttle,
# kick-netd; one password). --part-a runs A alone; --dry-run runs nothing (tools/machine-test/netd-prefer-check.sh).
netd-prefer-check *args:
    bash tools/machine-test/netd-prefer-check.sh {{ args }}

# Projects that share one container lose nothing: real projects, one real Postgres, a throwaway engine and doze home, one
# failure after another, or in random order with a seed (tools/machine-test/shared.ts says the arguments). No sudo.
shared-proof *args:
    bun tools/machine-test/shared.ts {{ args }}

# The app's screens say of shared containers what `doze containers` and `doze status` say: the app's own hub on real daemons
# and a throwaway engine, compared after each act, with the times (tools/machine-test/shared-screens.ts). No window.
shared-screens *args:
    bun tools/machine-test/shared-screens.ts {{ args }}

# macOS: how long a new /etc/resolver route takes to be used, per trigger (HUP, flush, rename, ...), on test domains of
# its own: one sudo. --dry-run prints the root commands only (tools/route-diag).
route-diag *args:
    bun tools/route-diag/run.ts {{ args }}

# The reachability suite (docs/port/names/reachability.md): one slice of tools/reach/checks.ts, a proof file per run.
# `--where mac --stack ../doze-examples/shop` only connects to a stack that is up; --with-engine adds the container
# checks; --dry-run prints the commands.
reach *args:
    bun tools/reach/run.ts {{ args }}

# ── GitHub ──────────────────────────────────────────────────────────────────────────────────────────────────────────

# Start CI on a branch (CI is manual: main is protected and every job must be green).
ci-run branch=`git branch --show-current`:
    gh workflow run ci --ref {{ branch }}

# The newest CI runs of a branch.
ci-status branch=`git branch --show-current`:
    gh run list --workflow ci --branch {{ branch }} --limit 5

# What is in the merge queue.
queue:
    gh api graphql -f query='{repository(owner:"doze-dev",name:"doze"){mergeQueue(branch:"main"){entries(first:20){nodes{position state pullRequest{number title}}}}}}' \
      --jq '.data.repository.mergeQueue.entries.nodes[] | "\(.position)  #\(.pullRequest.number)  \(.state)  \(.pullRequest.title)"'

# Each module's newest published tag.
module-tags:
    git fetch -q --tags origin
    for m in $(git tag -l 'module/*' | cut -d/ -f2 | sort -u); do echo "$m $(git tag -l "module/$m/v*" --sort=-v:refname | head -1)"; done

# ── Cleanup ─────────────────────────────────────────────────────────────────────────────────────────────────────────
# These delete only what git ignores: a path is deleted when `git check-ignore` says it is ignored and no tracked file
# is inside it. Each lists what it would delete, with sizes, then asks; a last argument `yes` skips the question.

# What the cleanup recipes would free, biggest first (deletes nothing).
clean-sizes:
    @for p in target target-* spikes/*/target crates/*/fuzz/target crates/*/fuzz/corpus crates/*/fuzz/artifacts shots-*; do \
      if [ -e "$p" ]; then du -sh "$p" 2>/dev/null; fi; done | sort -rh | head -25

# The workspace's build output (target/).
clean yes="": (_clean yes "target")

# Test leftovers: screenshot folders.
clean-tests yes="": (_clean yes "shots-*")

# The fuzz targets' builds, grown corpora and crash artifacts (the committed seeds stay).
clean-fuzz yes="": (_clean yes "crates/*/fuzz/target" "crates/*/fuzz/corpus" "crates/*/fuzz/artifacts")

# Other build folders: the spikes' own targets and any target-<name> beside target/.
clean-extra yes="": (_clean yes "spikes/*/target" "target-*")

# Everything git ignores in this checkout, all of the above at once (`git clean -X`).
clean-all yes="":
    #!/usr/bin/env bash
    set -euo pipefail
    list=$(git clean -ndX | sed 's/^Would remove //')
    if [ -z "$list" ]; then echo "nothing to clean"; exit 0; fi
    echo "$list" | sed 's/^/  /'
    if [ "{{ yes }}" != "yes" ]; then
      read -r -p "Delete these $(echo "$list" | wc -l | tr -d ' ')? [y/N] " a
      if [ "$a" != "y" ] && [ "$a" != "Y" ]; then echo "kept"; exit 0; fi
    fi
    git clean -fdX

# Worktrees of this repository, each with its branch, marked when that branch is already in origin/main.
worktrees:
    #!/usr/bin/env bash
    set -euo pipefail
    git fetch -q origin
    git worktree list --porcelain | awk '/^worktree /{w=$2} /^branch /{b=$2; sub("refs/heads/","",b); print w" "b} /^detached/{print w" (detached)"}' |
      while read -r w b; do
        m=""
        if [ "$b" != "(detached)" ] && git merge-base --is-ancestor "$b" origin/main 2>/dev/null; then m="  (in main)"; fi
        echo "$w  $b$m"
      done

# Forget worktrees whose folder is already gone (removes nothing on disk).
worktrees-prune:
    git worktree prune -v

# Finds what matches the patterns (find's -path: `*` also spans folders), keeps what git ignores and holds no tracked
# file, lists it with sizes, asks (unless `yes`), then deletes it. A search starts at the pattern's first folder, so
# `crates/*/fuzz/target` never walks target/.
[positional-arguments]
[private]
_clean yes +patterns:
    #!/usr/bin/env bash
    set -euo pipefail
    shift # $1 is `yes`; the rest are the patterns, one argument each
    found=()
    for pat in "$@"; do
      top=${pat%%/*}
      case "$top" in
        *'*'*) start=. depth=(-maxdepth 1) ;;
        *) start=$top depth=() ;;
      esac
      [ -e "$start" ] || continue
      # A search never walks into node_modules or target unless the pattern names them.
      skip=()
      case "$pat" in *node_modules*) ;; *) skip+=(-name node_modules -o) ;; esac
      case "$pat" in *target*) ;; *) skip+=(-name target -o) ;; esac
      skip+=(-false)
      while IFS= read -r m; do
        m=${m#./}
        git check-ignore -q -- "$m" || continue
        [ -z "$(git ls-files -- "$m" | head -1)" ] || continue
        found+=("$m")
      done < <(find "$start" ${depth[@]+"${depth[@]}"} \( -path "./$pat" -o -path "$pat" \) -prune -print -o \( "${skip[@]}" \) -prune 2>/dev/null)
    done
    if [ ${#found[@]} -eq 0 ]; then echo "nothing to clean"; exit 0; fi
    # What sits inside something already found goes with it.
    kept=()
    for m in "${found[@]}"; do
      inside=0
      for o in "${found[@]}"; do case "$m" in "$o"/*) inside=1 ;; esac; done
      if [ $inside -eq 0 ]; then kept+=("$m"); fi
    done
    found=("${kept[@]}")
    du -sh "${found[@]}" 2>/dev/null | sed 's/^/  /'
    if [ "{{ yes }}" != "yes" ]; then
      read -r -p "Delete these ${#found[@]}? [y/N] " a
      if [ "$a" != "y" ] && [ "$a" != "Y" ]; then echo "kept"; exit 0; fi
    fi
    rm -rf -- "${found[@]}"
    echo "deleted ${#found[@]}"

# A release's macOS command line, built and checked on this Mac: `just release-mac vX.Y.Z [--upload]`, or `--dry-run`.
release-mac *args:
    bun tools/release-mac/release-mac.ts {{ args }}
