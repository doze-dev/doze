// What a changed file means for CI. A file inside a member's folder changes that member (and so every member that depends
// on it). Everything else is decided here, and a path no rule names runs everything: a new top-level folder is never
// silently skipped.

/** Paths that change how everything builds or is checked: any of them runs the whole CI. */
export const EVERYTHING: RegExp[] = [
  /^\.github\/workflows\/ci\.yml$/,
  /^\.github\/ci\/[^/]+$/, // a script with no rule in SCOPED below
  /^tools\/ci-plan\//, // the planner itself
  /^rust-toolchain\.toml$/,
  /^clippy\.toml$/,
  /^rustfmt\.toml$/,
  /^\.cargo\//,
  /^vendor\//, // [patch]ed third-party crates
  /^\.gitattributes$/,
];

/** Paths that change what some jobs do, whatever crate they look at: those jobs run over every crate, the others as the
 * crates decide. A `macos-*` name is a part of `cargo xtask mac-check` (decide.ts MAC_CHECKS), not a job of CI's. (xtask is a workspace member too, so a change there also retests it.) */
export const SCOPED: { path: RegExp; jobs: string[]; why: string }[] = [
  { path: /^\.github\/ci\/check\.sh$/, jobs: ["check", "macos-check"], why: "the workspace check's script" },
  { path: /^\.github\/ci\/uninstall-as-root\.sh$/, jobs: ["check"], why: "`doze uninstall` as root in a container, a step of check" },
  { path: /^\.github\/ci\/os\.sh$/, jobs: ["os", "macos-os"], why: "the os script" },
  { path: /^\.github\/ci\/fuzz\.sh$/, jobs: ["fuzz"], why: "the fuzz script" },
  { path: /^tools\/mac-check\//, jobs: ["macos-app"], why: "the desktop app's script in `cargo xtask mac-check`" },
  { path: /^xtask\/src\/mac_(check|parts)\.rs$/, jobs: ["macos-app", "macos-check", "macos-os"], why: "`cargo xtask mac-check` itself" },
  { path: /^xtask\/src\/weight[^/]*\.rs$/, jobs: ["weight-doze"], why: "`cargo xtask weight`" },
  { path: /^xtask\/src\/(app_bundle|app_containers|engine_pin|engine_manifest)\.rs$/, jobs: ["macos-app"], why: "`cargo xtask app-bundle` and the engine it bundles" },
  { path: /^packaging\/(containers-engine\.pin|darwin\/engine-smoke\.sh)$/, jobs: ["macos-app"], why: "the engine Doze.app bundles, and its smoke test" },
  // Every other xtask file: the commands check runs (themes, lint-size, fuzz-check) over everything.
  { path: /^xtask\/(?!src\/weight|src\/(app_bundle|app_containers|engine_pin|engine_manifest)\.rs|weight-limits)/, jobs: ["check"], why: "an xtask command check runs" },
];

/** Paths no build, test or check reads: docs, notes, other languages' tools CI does not run. */
export const INERT: RegExp[] = [
  /^docs\/(?!docker\.md$)/, // the Docker table is read by doze-containers-view's test
  /^[^/]+\.md$/, // README.md, LICENSE-like notes at the root
  /^LICENSE$/,
  /^NOTICE$/,
  /^packaging\/(?!containers-engine\.pin$|darwin\/engine-smoke\.sh$)/, // read by the release workflows only (the engine pin is read by doze-cli)
  /^\.gitignore$/,
  /^justfile$/, // a person's shortcuts; CI never runs `just`
  /^\.github\/ISSUE_TEMPLATE\//,
  /^tools\/release(-mac)?\//, // the release's scripts: check.sh runs their tests on every change
  // tools CI does not run (Go oracles and one-off generators); the ones crates read are in EXTRA below
  /^tools\/(display-oracle|map-oracle|tray-icons|engine-pin)\//,
  // Shell scripts a person runs on a real machine (the privileged and names end-to-end checks), and install.sh, which
  // release.yml publishes as is: no CI job runs any of them, and no crate reads them.
  /^scripts\/[^/]+\.sh$/,
];

/** Files outside a member's folder that members read (include_str!, or a test that opens them). `bun tools/ci-plan/guard.ts`
 * fails when a crate starts reading a path outside its folder that no line here covers. */
export const EXTRA: { path: RegExp; members: string[]; why: string }[] = [
  { path: /^tools\/names-oracle\//, members: ["doze-names"], why: "the names oracle" },
  { path: /^tools\/doze-oracle\//, members: ["doze-journal", "doze-projects"], why: "the Go doze oracle" },
  { path: /^\.github\/workflows\/release\.yml$/, members: ["doze-cli", "doze-desk"], why: "both include_str! the release workflow" },
  { path: /^docs\/docker\.md$/, members: ["doze-containers-view"], why: "its matrix test include_str!s the docs' Docker table, which must say the same rows" },
  { path: /^packaging\/containers-engine\.pin$/, members: ["doze-cli", "xtask"], why: "doze-cli include_str!s the engine release it is pinned to; xtask's engine-pin reads it" },
  { path: /^crates\/[^/]+\/testdata\//, members: ["doze-config"], why: "doze-config's no_local_paths reads every crate's testdata" },
  { path: /^apps\/doze-app\/fixtures\//, members: ["doze-desk"], why: "doze-desk's console tests read the app's fixtures" },
  { path: /^crates\/doze-control\/testdata\//, members: ["doze-desk", "doze-daemon", "doze-app"], why: "doze-control's Go scripts and live frames, replayed by doze-desk's and doze-daemon's tests and the app's fixture daemon" },
  { path: /^crates\/doze-desk\/testdata\//, members: ["doze-app"], why: "the app's fixture daemon copies doze-desk's market.hcl" },
  { path: /^crates\/doze-detect\/tests\/fixtures\//, members: ["doze-cli"], why: "doze-cli's init_projects replays doze-detect's fixtures" },
  { path: /^apps\/doze-app\/clippy\.toml$/, members: ["doze-desk"], why: "doze-desk's drawing test holds the lints of the two crates that draw together" },
  { path: /^apps\/doze-app\/src\//, members: ["doze-desk"], why: "doze-desk's states test scans the app's sources for hand-typed state words" },
  { path: /^Cargo\.lock$/, members: ["doze-names"], why: "doze-names's build script reads Cargo.lock" },
  { path: /^apps\/doze-app\/themes\//, members: ["xtask"], why: "`xtask themes --check` reads the app's tokens (the app itself is their crate)" },
  { path: /^tools\/(machine-test|route-diag|reach)\//, members: [], why: "their bun tests run in check" },
  { path: /^testdata\//, members: [], why: "root testdata (none today)" },
  { path: /^\.githooks\//, members: ["xtask"], why: "xtask's stamp test runs .githooks/test.sh against the pre-push hook" },
];

/** Root files with rules of their own (Cargo.toml and Cargo.lock are read, not matched: see plan.ts). */
export const WEIGHT_LIMITS = /^xtask\/weight-limits\.txt$/;
export const DENY = /^deny\.toml$/;
