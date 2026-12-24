# doze: notes for agents and contributors

## What this repository is

doze runs local development infrastructure from one config file (`doze.hcl`) and puts what is not in use to sleep.
This repository is the platform: the `doze` CLI and its stack daemon, the desktop app, `.doze` names, the doctor, the
engine modules (postgres, valkey, kvrocks, mariadb, ferret, temporal), and the SDK that modules are built against.
It is a rewrite in Rust and not ready for use yet.

| Repository | What |
|---|---|
| doze-dev/doze | this one: the platform, and the SDK the others use by git tag `sdk-vX.Y.Z` |
| doze-dev/doze-broker | the kafka module, binary `doze-kafka`, module key `kafka` |
| doze-dev/doze-cloud | the aws module, binary `doze-aws`, module key `aws` |
| doze-dev/doze-containers | the container engine |
| doze-dev/doze-examples | the example stacks (Market, shop) |
| doze-dev/doze-registry | signs module releases |

In prose the products are doze, doze-cloud and doze-broker; AWS, Kafka and Docker are named only as what a product is
compatible with. Modules and containers are parts of the platform, not products. The container engine has two front
doors: inside doze it is "Containers"; on its own it ships as doze-containers (a CLI and a terminal UI).

## Layout

| Path | What |
|---|---|
| `crates/doze-cli`, `doze-daemon`, `doze-control` | the `doze` binary, the stack daemon inside it, their protocol |
| `crates/doze-hcl`, `doze-config`, `doze-detect`, `doze-fetch` | `doze.hcl`: syntax, meaning, scaffolding, downloads |
| `crates/doze-dial` | opening a connection by racing IPv6 and IPv4; the one pin of ureq (`doze_dial::ureq`). SDK: doze-fetch and the container engine dial with it |
| `crates/doze-names`, `doze-bind`, `doze-doctor` | `.doze` names; where each instance is reached; the doctor |
| `crates/doze-desk`, `apps/doze-app` | the app's logic (no UI); the desktop app (GPUI; macOS only in CI) |
| `crates/doze-module-{postgres,valkey,kvrocks,mariadb,ferret,temporal}` | the engine modules |
| `crates/doze-module*`, `doze-os`, `doze-runtime`, `doze-store`, `doze-fs`, … | the SDK (`SDK` in `guard.ts`) |
| `crates/doze-containers-{proto,client}`, `doze-oci`, `doze-runspec` | the containers protocol and client |
| `crates/doze-oci-registry` | the server side of the OCI Distribution API over doze-oci's store, as request handling. SDK: the engine's registry and doze-cloud's ECR |
| `crates/doze-containers-view` | what Doze Containers says, once: for `doze containers`, `dzc`, the terminal UI and the app |
| `crates/doze-containers-cli` | its commands as a library: behind `doze containers` here and `dzc` in doze-containers |
| `crates/doze-containers-tui` | its live view (`top`) as a library: a pure model, update and draw; the terminal at the edge |
| `crates/*/fuzz` | fuzz workspaces (nightly toolchain), with committed seeds |
| `xtask/` | `gates`, `mac-check`, `lint-size`, `fuzz-check`, `weight`, `themes`, `app-bundle`; `weight-limits.txt` |
| `tools/ci-plan` | what CI runs for a change, and the guard on the repository boundary (bun) |
| `tools/machine-test`, `tools/route-diag`, `scripts/` | checks run by hand on a real machine (some need root) |
| `tools/reach` | the reachability suite (`docs/port/names/reachability.md`): every path between doze's parts, TCP and UDP; its probe runs in check, its Mac and VM slices by hand (`just reach`) |
| `tools/*-oracle` | Go oracles: the behaviour the Rust code is held to; run by hand |
| `vendor/` | vendored third-party crates and their patches (`PATCHES.md`) |
| `.github/ci`, `.github/workflows` | CI's scripts; `ci.yml`, `release.yml`, `modules-release.yml` |
| `packaging/`, `docs/port/` | release packaging; plans, behaviour notes, the weight log |
| `tools/release-mac` | the macOS CLI of a release: built on the owner's Mac, checked and published by `release.yml` (bun). The same in doze-containers, doze-cloud and doze-broker, apart from `recipe.ts` and its test |

## Build and check

The toolchain is pinned: Rust in `rust-toolchain.toml`, `just` in `.prototools`, bun 1.4.0 in `ci.yml`. Fuzzing needs
a nightly toolchain and `cargo-fuzz`. `just` lists every task; each is a name for a command below.

```sh
cargo xtask gates              # fmt --check, clippy -D warnings, lint-size, fuzz-check, tests (all less doze-app)
cargo xtask gates --quick      # the same without the tests (stamps nothing)
.github/ci/check.sh            # CI's check job: the gates plus the planner's guard, themes, the bun tools, docs
bun tools/ci-plan/guard.ts && bun test tools/ci-plan        # the CI planner's guard and its tests
bun tools/ci-plan/plan.ts      # what CI will run for this branch
just app-lint                  # the desktop app, as CI's macos-app job checks it; on macOS stamps the tree for pre-push
cargo xtask weight doze-cli    # release size and package count against xtask/weight-limits.txt
just fuzz doze-hcl fuzz_eval 60                             # one fuzz target, 60 seconds (`just fuzz-list`)
just hooks                     # opt in to .githooks (git config core.hooksPath .githooks)
```

The hooks: `pre-commit` runs `cargo fmt --all --check` and, when bun is on PATH, `bun tools/ci-plan/guard.ts`; it
rewrites nothing. `pre-push` refuses a push whose tree has not passed the gates: a full `cargo xtask gates` that passes
writes the tree's hash to `<git-dir>/doze-gates-ok`, and the hook compares each pushed commit's tree with it.
`DOZE_SKIP_GATES=1 git push` bypasses it (a docs-only push; CI still runs).

The macOS checks are local. Pull requests and the merge queue skip CI's four macOS jobs (owner 2026-12-11; the switch
is `MACOS_ON_PRS` in `tools/ci-plan/decide.ts`), and `pre-push` stands in: when the planner says the change would
have run one (`bun tools/ci-plan/plan.ts --mac-jobs`), the pushed tree must be in `<git-dir>/doze-mac-ok`, which
`just app-lint` writes when it passes on macOS. Run it after the gates, on the tree you push. On a machine that is not
a Mac, `DOZE_SKIP_MAC=1 git push` bypasses it, and the nightly run is the first to check the change on macOS.

## Rules that will fail a review or CI

- Push only after `cargo xtask gates` exits 0. Afterwards `git status --short` must show only what you meant to change:
  the gates can rewrite `Cargo.lock`, and they fail, stamping nothing, when the tree changed while they ran.
- Linux differs from macOS. CI runs on x86_64 Linux, and on Linux arm64, macOS and Windows for some jobs: run
  `cargo clippy --workspace --exclude doze-app --all-targets -- -D warnings` on Linux too when you can, and never let
  a test assume the host's architecture, path separator or line endings.
- No `.rs` file under `crates/`, `apps/` or `xtask/` passes 1000 lines (`cargo xtask lint-size`; it lists files over
  700). A file holds one concept and is named for it, never split for its size: `more`, `extras`, `other`, `misc`,
  `*_more`, `*_rest`, `*_a`/`*_b` halves, `*_part<n>`, `*_second` and `r<n>`/`*_r<n>` fail the same lint (a bare
  `rest`, a REST protocol, does not); merge a size split back, and split only at a concept boundary.
- Production code does not panic: `unwrap`, `expect`, indexing, `panic!`, `todo!` and `dbg!` are denied by clippy
  outside tests, `unsafe` is forbidden, and functions stay under 70 lines (`Cargo.toml` lints, `clippy.toml`).
- Weight is a feature. The line in `xtask/weight-limits.txt` moves only with a new entry in
  `docs/port/weight/`.
- A parser marked `// fuzz:parser <target>` needs `crates/<crate>/fuzz/fuzz_targets/<target>.rs`
  (`cargo xtask fuzz-check`).
- `bun tools/ci-plan/guard.ts` and `bun test tools/ci-plan` must pass. A crate that reads a file outside its own
  folder needs a line in `tools/ci-plan/rules.ts` (the guard says which); a new top-level path with no rule makes CI
  run everything.
- The repository boundary: no crate here may depend on a kafka, aws or container-engine crate. This repository holds
  only the containers protocol and client crates; the engine is spoken to over its protocol, never linked. Other
  repositories may use only the SDK crates, so adding a crate to `SDK` in `guard.ts` is a decision, not a fix.
- Tooling is bun and TypeScript; no Python. Go appears only as the oracles under `tools/`, and python3 only inside
  `crates/doze-runspec/tests/oracle`, both run by hand.
- A vendored crate changes only with a line in its `PATCHES.md`. The app's `themes/doze.json` is generated from
  `tokens.css` (`cargo xtask themes`); never edit it.
- Never `git stash` in a shared checkout (the stash is shared by every worktree); use a WIP commit. Commit subjects
  are imperative and say what changed; the body says why.
- British spelling in docs and UI text (licence, behaviour, notarised). Say what a thing does not do.

## How a change lands

Open a pull request. Nothing runs until it has the `ci` label; after each push take the label off and put it back
(`gh pr edit <n> --remove-label ci && gh pr edit <n> --add-label ci`). A pull request runs the jobs its changes can
reach, less the macOS jobs, which are checked locally before the push (`just app-lint`, enforced by `pre-push`); the
merge queue runs the same plan for main plus the queued changes, without fuzzing (the pull request fuzzed them); the
nightly run runs every job, the macOS ones included, as the releases do. `docs/port/ci-health.md`, "macOS on pull
requests", says how to turn them back on for pull requests before a release. `main` changes only through the merge
queue, and `all-green` is the one required check. Never merge red.

## Releases

- The CLI and the app: a `v*` tag runs `release.yml`. That is the maintainers' decision; never push one. A dry run
  (`gh workflow run release --ref <branch> -f dry_run=true`, or the label `release-dry-run`) publishes nothing.
  A real release's macOS CLI is built on the owner's Mac (`just release-mac vX.Y.Z --upload`), and must be signed by a
  key `tools/release-mac/allowed-signers` on main lists; an agent never signs or uploads it. `docs/port/core/RELEASE.md`.
- A module: a tag `module/<name>/v<version>` runs `modules-release.yml`, which tests and builds per target and
  publishes to that module's rolling release here. Dry run: `-f module=<name> -f version=<v> -f dry_run=true`, or
  the label `modules-release-dry-run`.
- The SDK: tags `sdk-vX.Y.Z` (today `sdk-v0.1.0`, `sdk-v0.2.0`), cut by the maintainers. The other repositories pin
  one; a breaking change to an SDK crate reaches them at their next tag move, so say so in the pull request.

## Where to read more

- `docs/port/core/PLAN.md`, `docs/port/core/behaviours/`: the CLI and daemon, and the behaviours they are held to.
- `docs/port/modules/PLAN.md`, `protocol.md`, `sdk.md`: the module protocol and the SDK.
- `docs/port/app/PLAN.md`, `docs/port/names/PLAN.md`, `docs/port/cli/proposal.md`: the app, names, the CLI's design.
- `docs/port/core/RELEASE.md`: releases; `docs/port/weight.md`: how weight is measured; `docs/port/weight/`: every
  weight number and why it moved, one file per change.
- `tools/ci-plan/README.md`: CI's plan and its rules; `docs/port/ci-health.md`: each job and what it guards.
