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
 * crates decide. (xtask and codegen are workspace members too, so a change there also retests them.) */
export const SCOPED: { path: RegExp; jobs: string[]; why: string }[] = [
  { path: /^\.github\/ci\/check\.sh$/, jobs: ["check", "macos-check"], why: "the workspace check's script" },
  { path: /^\.github\/ci\/os\.sh$/, jobs: ["os", "macos-os"], why: "the os script" },
  { path: /^\.github\/ci\/modules\.sh$/, jobs: ["modules", "macos-modules"], why: "the module acceptance script" },
  { path: /^\.github\/ci\/fuzz\.sh$/, jobs: ["fuzz"], why: "the fuzz script" },
  { path: /^\.github\/ci\/app\.sh$/, jobs: ["macos-app"], why: "the app script" },
  { path: /^xtask\/src\/weight[^/]*\.rs$/, jobs: ["weight-kafka", "weight-aws", "weight-doze"], why: "`cargo xtask weight`" },
  { path: /^xtask\/src\/app_bundle\.rs$/, jobs: ["macos-app"], why: "`cargo xtask app-bundle`" },
  // Every other xtask file: the commands check runs (codegen, themes, lint-size, fuzz-check) over everything.
  { path: /^xtask\/(?!src\/weight|src\/app_bundle|weight-limits)/, jobs: ["check"], why: "an xtask command check runs" },
  { path: /^codegen\//, jobs: ["check"], why: "the aws model generator (check's `xtask codegen --check`)" },
];

/** Paths no build, test or check reads: docs, notes, other languages' tools CI does not run. */
export const INERT: RegExp[] = [
  /^docs\//,
  /^[^/]+\.md$/, // README.md, LICENSE-like notes at the root
  /^LICENSE$/,
  /^NOTICE$/,
  /^spikes\//,
  /^bench\//,
  /^interop\//, // the client interop suite runs by hand (interop/README.md)
  /^packaging\//, // read by the release workflows only
  /^conformance\//, // `cargo xtask conformance`, by hand
  /^\.gitignore$/,
  /^justfile$/, // a person's shortcuts; CI never runs `just`
  /^\.github\/ISSUE_TEMPLATE\//,
  // tools CI does not run (Go oracles and one-off generators); the ones crates read are in EXTRA below
  /^tools\/(aws-parity|aws-rec|compat|conformance|display-oracle|kafka-oracle|kafka-replay|kip890-oracle|map-oracle|module-release|old-profiles-oracle|registry-diff|tray-icons|wire-tail-oracle)\//,
  /^tools\/(gen-crypto-vectors|gen-tz-rules|loop-probe|scram-vector)\.ts$/,
];

/** Files outside a member's folder that members read (include_str!, or a test that opens them). `bun tools/ci-plan/guard.ts`
 * fails when a crate starts reading a path outside its folder that no line here covers. */
export const EXTRA: { path: RegExp; members: string[]; why: string }[] = [
  { path: /^tools\/module-oracle\//, members: ["doze-module-valkey", "doze-module-kvrocks", "doze-module-temporal", "doze-module-mariadb", "doze-module-ferret", "doze-module-postgres", "doze-kafka"], why: "the module oracle's corpus and goldens" },
  { path: /^tools\/names-oracle\//, members: ["doze-names"], why: "the names oracle" },
  { path: /^tools\/doze-oracle\//, members: ["doze-journal", "doze-projects"], why: "the Go doze oracle" },
  { path: /^\.github\/workflows\/release\.yml$/, members: ["doze-cli", "doze-desk"], why: "both include_str! the release workflow" },
  { path: /^\.github\/workflows\/modules-release\.yml$/, members: [], why: "the module release workflow; no crate reads it" },
  { path: /^crates\/[^/]+\/testdata\//, members: ["doze-config"], why: "doze-config's no_local_paths reads every crate's testdata" },
  { path: /^apps\/doze-app\/fixtures\//, members: ["doze-desk"], why: "doze-desk's console tests read the app's fixtures" },
  { path: /^crates\/doze-control\/testdata\//, members: ["doze-desk", "doze-daemon", "doze-app"], why: "doze-control's Go scripts and live frames, replayed by doze-desk's and doze-daemon's tests and the app's fixture daemon" },
  { path: /^crates\/doze-desk\/testdata\//, members: ["doze-app"], why: "the app's fixture daemon copies doze-desk's larder.hcl" },
  { path: /^crates\/doze-detect\/tests\/fixtures\//, members: ["doze-cli"], why: "doze-cli's go_add_init replays doze-detect's oracle fixtures" },
  { path: /^apps\/doze-app\/src\//, members: ["doze-desk"], why: "doze-desk's states test scans the app's sources for hand-typed state words" },
  { path: /^Cargo\.lock$/, members: ["doze-names"], why: "doze-names's build script reads Cargo.lock" },
  { path: /^crates\/kafka-server\/tests\/tls-fixtures\//, members: ["doze-kafka", "kafka-console"], why: "the TLS fixtures" },
  { path: /^web\//, members: ["kafka-console"], why: "kafka-console's bundle is built from web/ (its source-hash test)" },
  { path: /^console\//, members: ["aws-console"], why: "aws-console's bundle is built from console/ (its source-hash test)" },
  { path: /^models\//, members: ["aws-apigateway", "aws-model-api-gateway", "aws-model-apigatewayv2", "aws-modelcheck"], why: "the AWS models" },
  { path: /^apps\/doze-app\/themes\//, members: ["xtask"], why: "`xtask themes --check` reads the app's tokens (the app itself is their crate)" },
  { path: /^tools\/(machine-test|route-diag)\//, members: [], why: "their bun tests run in check" },
  { path: /^tools\/check-kafka-trees\.ts$/, members: ["doze-kafka"], why: "run by check" },
  { path: /^testdata\//, members: [], why: "root testdata (none today)" },
];

/** Root files with rules of their own (Cargo.toml and Cargo.lock are read, not matched: see plan.ts). */
export const WEIGHT_LIMITS = /^xtask\/weight-limits\.txt$/;
export const DENY = /^deny\.toml$/;
