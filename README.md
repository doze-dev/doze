# doze

> [!WARNING]
> **Work in progress.** This is doze, rewritten in Rust, and it is not ready for use yet. Expect breaking
> changes, missing pieces and plans that move.

doze runs local development infrastructure (your apps, any container, a Kafka-compatible broker, local cloud APIs) from
one config file, and puts what you are not using to sleep. A database is a container: `container "db" { image = "postgres:18" }`, and whole blocks to copy are at [https://doze-dev.com/recipes/](https://doze-dev.com/recipes/). One Cargo workspace, each part its own crate.

## What is here

| Part | Where |
|---|---|
| The doze CLI, its stack daemon, `.doze` names and the doctor | `crates/doze-*` |
| The desktop app | `apps/doze-app` |
| The module SDK (what every module builds against) | `crates/doze-module*`, `doze-os`, `doze-runtime`, `doze-store`, `doze-fs`, `doze-hostguard`, … (`tools/ci-plan/guard.ts`, `SDK`) |

Elsewhere, each in its own repository and using this one's SDK by git (2026-12, the repository split):

- [doze-broker](https://github.com/doze-dev/doze-broker): a Kafka-compatible broker, the `kafka` module and a standalone
  download;
- [doze-cloud](https://github.com/doze-dev/doze-cloud): local cloud APIs, the `aws` module;
- [doze-containers](https://github.com/doze-dev/doze-containers): the container engine. This repository holds only its
  protocol and client crates (`doze-containers-proto`, `doze-containers-client`, `doze-oci`, `doze-runspec`).

Targets: macOS (Apple Silicon), Linux (x86-64 and Arm) and Windows (x86-64 and Arm).

## Build

```sh
cargo build
cargo run -p doze-cli -- --help
```

`just` lists the repo's common tasks (the gates, CI's jobs run locally, fuzzing, release builds, the desktop app).
Each recipe is a name for a command the repo already runs, so the justfile and CI cannot drift.

`cargo xtask gates` is what to run before pushing. `just hooks` opts in to the committed git hooks
(`git config core.hooksPath .githooks`): `pre-commit` checks the format and the CI planner's guard, and `pre-push`
refuses a tree the gates have not passed (`DOZE_SKIP_GATES=1 git push` bypasses it). Pull requests run CI when they get
the `ci` label, only the jobs their changes can reach ([tools/ci-plan](tools/ci-plan/README.md)), and merge through the
merge queue, which runs every job. [AGENTS.md](AGENTS.md) has the rules a change is held to.

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). Vendored third-party code under
`vendor/` keeps its own license.
