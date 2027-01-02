# Development

How the code is laid out, how to run what you build without touching the doze you use, and how it is tested. For what
a pull request goes through, see [CONTRIBUTING.md](../CONTRIBUTING.md); for how the parts work together,
[architecture.md](architecture.md).

## Where things are

**The command and the daemon**

| Crate | |
|---|---|
| `doze-cli` | the `doze` command; also a library, which the app has inside it |
| `doze-daemon`, `doze-engine` | the daemon of a project; when things start, sleep and stop |
| `doze-control` | the protocol between them and the command or the app, its client, and a scripted daemon for tests |
| `doze-hcl`, `doze-config` | the language of `doze.hcl`, and its meaning |
| `doze-detect` | what `doze init` finds in a folder, and the table of known images |
| `doze-fetch` | the registry, `doze.lock`, downloads |
| `doze-projects` | which projects there are, and where their state is |
| `doze-journal`, `doze-logstore`, `doze-backup` | what happened, what was printed, backups |
| `doze-names`, `doze-bind`, `doze-doctor` | names, where each block is reached, checking and repairing the machine |

**The app**

| Crate | |
|---|---|
| `apps/doze-app` | the window, with [GPUI](https://www.gpui.rs) |
| `doze-desk` | everything the app knows and does, without drawing |
| `doze-map`, `doze-display`, `doze-term` | the map's layout; the words for states, times and sizes, for the command too; the terminal in a container's page |

**The SDK**, which other repositories use by tag ([modules.md](modules.md#the-sdk))

| Crate | |
|---|---|
| `doze-module`, `-derive`, `-proto`, `-host`, `-test` | writing, speaking to and testing a module. `doze-module-release` packages one |
| `doze-os`, `doze-runtime`, `doze-local`, `doze-dial`, `doze-start` | what differs between systems, processes, local sockets, connecting, starting a program with none of this one's open files. `unsafe` is in `doze-os` and `doze-start`, and for one Windows call in `doze-fs-space` |
| `doze-fs`, `doze-fs-space`, `doze-store`, `doze-bolt` | files with a disk that tests can cut the power of; a small database on it; reading an older format |
| `doze-containers-proto`, `-client`, `-view`, `-cli`, `-tui` | the engine's protocol, and all that `doze containers` and `dzc` show |
| `doze-oci`, `doze-oci-registry`, `doze-runspec`, `doze-volume-copy` | images, a registry's server side, from an image to a process, volumes as tar |
| `doze-order`, `doze-hostguard` | one compiled sort; which host names a local page answers to |

**Beside the crates**

| | |
|---|---|
| `xtask/` | the checks and builds behind `cargo xtask` |
| `tools/ci-plan` | [what CI runs for a change](../tools/ci-plan/README.md), and the guard on what may depend on what |
| `tools/mac-check`, `machine-test`, `reach`, `route-diag` | checks for a real Mac or Linux machine |
| `tools/*-oracle` | programs that recorded the answers some tests compare with. Run by hand, in Go |
| `tools/release-mac`, `packaging/`, `.github/` | releases, packages, CI |
| `vendor/` | crates from others with our patches. Each has a `PATCHES.md` |

`doze-runspec` and `doze-oci-registry` have a `NOTES.md` with what they cover and how that was checked.

## Build

You need Rust (`rustup` reads the version from `rust-toolchain.toml`) and, for the checks, [bun](https://bun.sh) 1.4.

```sh
cargo build                          # everything but the app
./target/debug/doze version
cargo run -p doze-app                # the app: needs a Mac with Xcode's Metal toolchain
```

`just` lists shortcuts for the commands on this page. The desktop app also starts on Linux, unfinished:
[linux-app.md](linux-app.md).

## A doze home of your own

Never try a build on `~/.doze`: somebody's projects are in there, perhaps yours. Give it a home of its own, with a
short path, since the path of a socket may not be long:

```sh
export DOZE_HOME=$(mktemp -d /tmp/dz.XXXX)
export DOZE_ZONE=off                                                      # no .doze names
mkdir -p "$DOZE_HOME/shared" && touch "$DOZE_HOME/shared/names-off"      # nor for shared containers

cd /some/project && /path/to/target/debug/doze up
```

A daemon goes on with the program it was started with. After a build run `doze down` and `doze up`. The daemon for
shared containers does not end with `down`, and two development builds have no order, so a new one does not take its
place. Stop it by hand, and only in a home of your own:

```sh
kill "$(cat "${DOZE_HOME:?a throwaway one}"/projects/shared-*/run/doze.pid)"
```

A container needs an engine, and that is found in the doze home too. On a Mac a new home has none until
`doze containers install` or the app puts one there. When you are done: `doze down`, stop the shared daemon, and only
then remove the folder.

## Tests

`cargo test --workspace --exclude doze-app` needs nothing but Rust.

| Kind | Where |
|---|---|
| **State tables.** Each rule about data or about the machine is a table in a doc comment, and a test goes through its rows | `reset_note.rs`, `note.rs` in doze-backup, `standing.rs` in doze-names |
| **Random sequences** through the state machine | `crates/doze-engine/tests/machine_props.rs` |
| **Recorded answers** of HashiCorp's libraries and of the first doze | `testdata` in `doze-hcl` and `doze-config`, `tests/oracle*.rs` |
| **Transcripts**: a command, what it printed and its exit code, in one text file | `crates/doze-cli/tests/transcripts`. `DOZE_BLESS=1` writes them again |
| **Real processes**: a real daemon in a throwaway home | `crates/doze-cli/tests/*daemon*.rs`, `crates/doze-module/tests` |
| **The container engine** is a stand-in that speaks the protocol | `FakeEngine` in `doze-containers-client` |
| **Fuzzing** of every parser of bytes from outside | `crates/*/fuzz`; `just fuzz doze-hcl fuzz_eval 60` |
| **Screens** of the app, drawn without a window server's help and looked at by a person | `tools/mac-check/app.sh` |

A test may not reach the real machine: no `~/.doze`, no `/etc`, no names service. `doze_os::guard` stops a test
program that tries to use the real home.

## The checks

```sh
cargo xtask gates                 # format, clippy, our own lints, all tests
cargo xtask mac-check             # on a Mac: what this branch needs that CI cannot check
.github/ci/check.sh               # CI's main job: the gates, the planner's guard, the tools' tests, the API docs
bun tools/ci-plan/plan.ts         # which jobs CI will run for this branch
```

A full run of `gates` that passes writes the tree's hash into the git folder, and `mac-check` does the same for its
parts. The `pre-push` hook (`just hooks`) looks for both. On a Mac in use, put `nice -n 10` in front.

CI runs on Linux and, for some jobs, on Windows. No job runs on a Mac. `mac-check` has three parts and runs those that
a change can reach:

| Part | |
|---|---|
| `macos-check` | lint and tests of the workspace |
| `macos-os` | the crates that talk to the system |
| `macos-app` | the app: lint, tests, size, the bundle with its engine, the screens, that an idle window does not draw, and the memory it holds ([size.md](size.md)) |

Nothing looks at `main` on a Mac by itself. Run `cargo xtask mac-check --all` on it before a release, and after a day
with many merges.

CI's own nightly run, on `main`, runs every job, fuzzes every target for a minute, and opens an issue "Nightly CI is
red" when it fails.

### For Windows

CI lints every target for Windows and runs the tests of the crates in `.github/ci/os.sh` there. The lint can be done on a
Mac or on Linux with [cargo-xwin](https://github.com/rust-cross/cargo-xwin), the tests cannot:

```sh
cargo xwin clippy --workspace --exclude doze-app --all-targets --target x86_64-pc-windows-msvc -- -D warnings
```

and the same with `-p doze-names --features netd` and with `-p doze-names --features setup` in place of the workspace.
`--all-targets` matters: a helper that only Unix tests use is an error on Windows.

### On Linux

Much code is compiled on one system only. Before you push something that touches `doze-os`, names or processes, run
this on Linux too, in a virtual machine if you have a Mac:

```sh
cargo clippy --workspace --exclude doze-app --all-targets -- -D warnings
```

### On a real machine

These ask for your password, and most use a zone of their own and put back what they change. Read the top of each
script first.

| | |
|---|---|
| `scripts/names-e2e-darwin.sh`, `names-e2e-linux.sh` | the network helper and names, end to end, TCP and UDP |
| `just machine-test --with-zone` | set-up, trust and repair |
| `just reach --where mac --stack <project>` | whether every path between programs, containers and modules works, against a project that runs |
| `just shared-proof` | that projects with a shared container lose nothing, one failure after another. No password |

A change to `doze-names`, or to the daemon's front (`front.rs`, `front_udp.rs`), needs the first and the third on a
Mac before it is merged. CI cannot check either. The machine test does not get through on a Mac at the moment:
`doze trust` now repairs names as well, and the test rightly refuses a script that would replace the machine's own. On
Linux it works.
