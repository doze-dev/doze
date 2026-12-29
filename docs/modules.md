# Modules and the SDK

A module teaches doze about one system: what its block may contain, how to start it, how to make a topic or a bucket,
what its console shows. It is a program that the daemon starts and asks. doze has two, `kafka` from
[doze-broker](https://github.com/doze-dev/doze-broker) and `aws` from
[doze-cloud](https://github.com/doze-dev/doze-cloud). A database is not a module: it is a [container](containers.md).

**doze holds no knowledge of a module.** There is no list of modules or their settings in the command or the app. What
doze shows of one it reads from what the module declares, and where that says nothing a plain default applies.

## Writing one

A module implements the trait `Module` from `crates/doze-module` and says which further abilities it has:

```rust
#[derive(Spec)]
struct EchoSpec {
    #[spec(default = 10, doc = "Buffer size in kilobytes.")]
    buffer: u32,
    #[spec(block, doc = "A named channel.")]
    channel: Vec<Channel>,
}

fn main() -> std::process::ExitCode {
    doze_module::serve(Echo).run()          // .converge() .admin() .console() … for more abilities
}
```

`#[derive(Spec)]` is the one source for the block's arguments: doze checks `doze.hcl` with it, the registry shows it,
and the module gets a filled-in struct. The smallest complete module is the test one,
`crates/doze-module/src/bin/echo.rs`.

| The daemon asks | The module answers |
|---|---|
| `hello` | what it is: name, versions, arguments, console, abilities. Once |
| `decode`, `network`, `connection`, `attributes` | whether the block is right, its listeners, its connection string, what other blocks can read of it |
| `resolve`, `provision`, `plan` | what to run, after preparing the data folder |
| `converge`, `prune` | the topics, queues or buckets that `doze.hcl` asks for |
| `resources`, `run_action`, `tail`, `value` | what the app's page of the module shows and does |

Two rules shape all of it. **Calls carry everything.** A module keeps nothing between calls, so the daemon can end it
when it is idle and start it at the next question. **Blocking work stays off the runtime's thread**, or cancelling and
deadlines stop working.

`doze-module-test` runs a module's program as the daemon does, for its acceptance tests.

The process that a module's plan starts can report on itself while it runs: `doze_module::health::Reporter` raises and
clears conditions ("the disk is nearly full"), which doze shows with their fix. A condition never restarts or wakes
anything.

## The protocol

Protocol 2 (`crates/doze-module-proto`) runs over a private channel between the two processes: a socket pair on Unix,
a named pipe on Windows. There is no port and no login. A frame has a length, a call number, a kind and a body of at
most 16 MiB in CBOR with numbered fields. When the daemon dies the channel closes, and the module ends.

- Every call has a deadline: 10 seconds for a quick one, 30 minutes for one that may do long work. A call that nobody
  waits for any more is cancelled.
- A stream sends only as many items as were asked for, so a slow screen never fills memory.
- An open connection can be handed over with a frame. The sender keeps its copy until the module has answered: macOS
  can otherwise lose the first bytes of it.

**It has to keep working between versions.** People update doze and modules at different times. The major number, 2,
must be equal. Within it the two agree on the smaller minor number, and:

- a field gets a new number and never another meaning. A new field that is not an `Option` needs `#[cbor(default)]`;
- an enum that may grow is read as an `Option`, so an unknown value reads as none. Never use `index_only`: it breaks
  this;
- something new is offered only when the other side is new enough (`Version::has`).

`tests/compat*.rs` in that crate hold messages recorded from older versions. Add one with every minor.

## What a module may ask for

**A container engine.** With `serve(m).containers()` each instance gets the socket of doze's engine, the name by which
a container reaches this computer, and an owner label. Each container the module starts carries that label. doze stops
them when the instance sleeps and removes them with its data, by the label alone and only on its own engine. If the
user names another engine in the block, the module looks after its containers itself. doze-cloud runs Lambda images
and ECS tasks this way.

**Names.** A module says which listeners it has and under which names (`@`, `console`, …), and the daemon claims them.
Every name below the instance's own is the module's without asking, with https.

**A place in the app.** Only a module's page can be shaped, by its console description. Apps, tasks and services have
the same page everywhere.

New things that a module can declare are added when more than one module needs them. What fits one tool belongs in
that module.

## How doze gets a module

`module kafka "events" { … }` is resolved against the registry at `registry.doze-dev.com`:

1. The index of the module is signed as a whole, and its serial number only grows. doze refuses an unsigned index, a
   changed one, and one older than it has seen from that address (`registry-seen`).
2. It takes the newest release that this doze can run and writes its version and checksums into `doze.lock`. From then
   on that version is used, without asking anybody, until `doze modules upgrade`.
3. The archive is checked against its checksum and unpacked. Nothing in it can land outside its folder or be writable
   by others.

When the registry cannot be reached, a pinned module that is here needs nothing. With no pin the newest cached one is
used, and doze says so. A refused index is an error and never a reason to fall back. `DOZE_REGISTRY` names another
address or a folder; the key stays the built-in one.

A release states the oldest doze it runs with. It comes from `MIN_DOZE` in `crates/doze-module-release`, the tool with
which both modules package a release. Raise it when a module needs something newer. Published versions are never
deleted, because lock files name them.

## The SDK

The other repositories build on crates from this one: the module crates, `doze-os` (everything that differs between
systems, and the only `unsafe` code), `doze-fs` (files, with a simulated disk that loses power), `doze-store`, the
containers' protocol and client, and more. They take them by git tag:

```toml
doze-module = { git = "https://github.com/doze-dev/doze", tag = "sdk-v0.22.0" }
```

All crates of one repository use one tag. The list of what counts as SDK is `SDK` in `tools/ci-plan/guard.ts`, and the
guard fails when another crate is used. Adding one is a promise to keep it working, so it is a decision and not a fix
for a red check. A change that breaks an SDK crate reaches the others only when they move their tag; say it in the
pull request.

To try a change in another repository before a tag, use a `[patch]` there with a path to your checkout.

In the other direction nothing is allowed: no crate here depends on the broker, the AWS services or the container
engine.
