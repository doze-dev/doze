# doze: rules for coding agents

The platform, in Rust: the `doze` command, the daemon of each project, the desktop app, `.doze` names, and the SDK for
modules. Read [docs/development.md](docs/development.md) for where things are and how they are tested,
[docs/architecture.md](docs/architecture.md) before changing how parts work together, and
[CONTRIBUTING.md](CONTRIBUTING.md) for how a change is sent. This file has only what those leave out.

## Somebody's projects are on this machine

- Never run a build against `~/.doze`, and never stop, restart or reset a daemon, an app or an engine that you did not
  start. Use [a `DOZE_HOME` of your own](docs/development.md#a-doze-home-of-your-own) under a new temporary folder.
- Make the empty file `$DOZE_HOME/shared/names-off` there before anything else. The daemon for shared containers has
  names on whatever `DOZE_ZONE` says, and would reach this machine's names service.
- Two development builds have no order, so after a rebuild the shared daemon has to be stopped by hand. Only in that
  home, and with this command, which refuses when the variable is unset:
  `kill "$(cat "${DOZE_HOME:?a throwaway one}"/projects/shared-*/run/doze.pid)"`.
- Stop programs by their exact process id, never by name.
- The scripts under [On a real machine](docs/development.md#on-a-real-machine) change the system and ask for a
  password. A person starts them.
- What deletes, moves or replaces a user's data works from proof, never from a name, and keeps what it cannot tell.
  [lifecycle.md](docs/lifecycle.md), [state.md](docs/state.md) and [uninstall.md](docs/uninstall.md) have the rules.

## Names

The products are doze, doze-cloud and doze-broker. Kafka, AWS and Docker are named only as what a product is
compatible with. Modules and containers are parts of the platform. The container engine is "Containers" inside doze
and ships alone as doze-containers. British spelling in docs and in what the app and the command say. Say what a thing
does not do.

## Checking

- Push only after `cargo xtask gates` exits 0. Then look at `git status --short`: the gates can rewrite `Cargo.lock`,
  and they fail when the tree changes while they run.
- Then `nice -n 10 cargo xtask mac-check` on the tree you push. A second run does only what has not passed yet.
- `DOZE_SKIP_GATES=1 git push` is for a push that changes only docs. `DOZE_SKIP_MAC=1` is for a machine that is not a
  Mac; then say in the pull request that nothing checked macOS.
- CI runs on Linux, for both processors, and on Windows. A test may not assume the machine's architecture, path
  separator or line endings. Run `cargo clippy --workspace --exclude doze-app --all-targets -- -D warnings` on Linux
  too when you can, and the same [for Windows](docs/development.md#for-windows) with `cargo xwin`.

## Where a change needs a second change

- A parser of bytes from outside: mark it `// fuzz:parser <target>` and add the target in the crate's `fuzz/`.
- A crate that reads a file outside its own folder, or a new top-level path: a line in `tools/ci-plan/rules.ts`. The
  guard names it.
- More size: raise the line in `xtask/weight-limits.txt` and write why beside it ([docs/size.md](docs/size.md)).
- `vendor/`: a line in the crate's `PATCHES.md`.
- `apps/doze-app/themes/tokens.css`: `cargo xtask themes`. Never edit `doze.json`, which that writes.
- The module protocol: a new minor version, and a recorded message in `crates/doze-module-proto/tests`
  ([docs/modules.md](docs/modules.md#the-protocol)).
- `tools/reach/checks.ts`: a row in its README.

## Boundaries

- No crate here depends on the broker, the AWS services or the container engine. The engine is spoken to over its
  protocol.
- Other repositories use only the crates in `SDK` in `tools/ci-plan/guard.ts`. Adding one is a decision for the
  maintainers, not a fix.
- The command and the app know nothing of a single module. What a module needs shown, it declares.

## Code that has one home

- Sort with `doze-order`, start tasks with `doze_os::task`, read JSON from bytes
  ([why](docs/size.md#what-keeps-it-small)).
- In the daemon, wait for another program, the container engine or a lock with `doze_os::task::apart`, never on the threads
  that serve commands. Take a lock file with `doze_os::fs::lock`, which does not wait for ever, and a program's output with
  `doze_os::process::output_within`.
- Make a program to start with `doze_os::start::program` (`async_program` for tokio's), never `Command::new`: it gets none of
  doze's open files ([why](crates/doze-start/src/lib.rs)). `cargo xtask lint-start` looks.
- Open connections with `doze-dial`, which has the one pin of ureq. Read a blocking Unix socket through `doze-local`:
  macOS now and then loses the end of one otherwise.
- `tools/release-mac` is the same, word for word, in doze's other repositories, apart from `recipe.ts` and its test.
  Change it everywhere or not at all.

## Files

- One idea in a file, and its name says which. Never split one because it is long. Names such as `more.rs`, `misc.rs`,
  `*_rest.rs`, `*_part2.rs` or `r4.rs` fail `cargo xtask lint-size`.
- Tools are bun and TypeScript. Go is only in `tools/*-oracle` and Python only in `crates/doze-runspec/tests/oracle`;
  both are run by hand.

## Git

- Never `git stash`: every worktree of a clone shares one stash. Commit work in progress instead.
- `main` changes only through the merge queue, and nothing red is merged. CI starts with the label `ci`; after another
  push, take it off and put it on again.
- Never push a `v*` tag. An agent does not tag, sign or upload a release ([docs/releasing.md](docs/releasing.md)).
