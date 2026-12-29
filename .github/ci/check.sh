#!/usr/bin/env bash
# The workspace check (ci.yml `check` on Linux, `cargo xtask mac-check` on a Mac): format, lint, test, the
# generated and catalogued files, and the docs. Needs bun on PATH.
#
# With no settings it checks everything (a person's run, the nightly run). CI's plan narrows it (tools/ci-plan):
#   CI_CRATES     `-p a -p b …`: lint, test and document only these crates (every crate a change reaches); empty with
#                 CI_SCOPE=none: no Rust at all
#   CI_SCOPE      all (default) | crates | none
#   CI_THEMES CI_TOOLS   true/false: the steps of their own (default true)
#   CI_PLATFORM_ONLY  true on macOS: only what can differ by platform (lint, tests); the
#                 platform-free checks (fmt, generated files, themes, size, fuzz markers, trees, docs) are Linux's
set -euo pipefail
step() { echo "::endgroup::"; echo "::group::$*"; "$@"; }
on() { [ "${!1:-true}" = true ]; }
scope=${CI_SCOPE:-all}
read -r -a crates <<< "${CI_CRATES:-}"
platform_only=${CI_PLATFORM_ONLY:-false}
echo "::group::start"
echo "scope: $scope ${CI_CRATES:-}"

# The planner's own assumptions hold (every tests module #[cfg(test)], every path a crate reads outside itself tied to it),
# and its rules do what their tests say.
if [ "$platform_only" != true ]; then
  step bun tools/ci-plan/guard.ts
  step bun test tools/ci-plan
  # What the Mac refuses to build or upload, and what the release workflow refuses to publish.
  # (`./`: without it bun looks for tests in the whole checkout, a full target/ included, and runs out of files.)
  step bun test ./tools/release-mac ./tools/release
  step cargo fmt --check
fi

if [ "$scope" = all ]; then
  # The desktop app is left out here: `cargo xtask mac-check` lints and tests it (tools/mac-check/app.sh).
  step cargo clippy --workspace --exclude doze-app --all-targets -- -D warnings
  step cargo test --workspace --exclude doze-app
elif [ "$scope" = crates ]; then
  step cargo clippy ${crates[@]+"${crates[@]}"} --all-targets -- -D warnings
  step cargo test ${crates[@]+"${crates[@]}"}
fi

# doze-names alone with its `claim` feature, as the containers engine takes it: std, serde and doze-os, no async
# runtime of its own; and none of the serving half's crates in its tree (tokio comes through doze-os).
names_claim=(-p doze-names --no-default-features --features claim)
claim_tree() {
  ! cargo tree "${names_claim[@]}" -e normal --prefix none | grep -E '^(hyper|hyper-util|rustls|tokio-rustls|p256|x509-cert) '
}
if [ "$platform_only" != true ] && { [ "$scope" = all ] || [[ " ${CI_CRATES:-} " == *" doze-names "* ]]; }; then
  step cargo clippy "${names_claim[@]}" --all-targets -- -D warnings
  step cargo test "${names_claim[@]}" --lib
  step claim_tree
fi

if [ "$platform_only" != true ]; then
  # The desktop app's look (Graphite, dark and light) is what its own tokens.css gives (apps/doze-app/themes).
  if on CI_THEMES; then step cargo xtask themes --check; fi
  # No source file grows past the hard size limit (xtask lint-size), every program is started without doze's open files
  # (lint-start), and every parser has a fuzz target.
  step cargo xtask lint-size
  step cargo xtask lint-start
  step cargo xtask fuzz-check
  if on CI_TOOLS; then
    # The machine test's and the route diagnostic's pure parts; the tools themselves run by hand on a real machine.
    step bun test tools/machine-test
    step bun test tools/route-diag
    # The reachability suite's probe and catalogue (tools/reach); its Mac and VM slices run by hand.
    step bun test tools/reach
  fi
  # Public docs build without broken links.
  if [ "$scope" = all ]; then
    RUSTDOCFLAGS="-D warnings" step cargo doc --workspace --exclude doze-app --no-deps
  elif [ "$scope" = crates ]; then
    RUSTDOCFLAGS="-D warnings" step cargo doc ${crates[@]+"${crates[@]}"} --no-deps
  fi
fi
echo "::endgroup::"
