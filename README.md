# doze

[![ci](https://github.com/doze-dev/doze/actions/workflows/ci.yml/badge.svg?event=merge_group)](https://github.com/doze-dev/doze/actions/workflows/ci.yml)

doze runs a whole project on your laptop, with everything the project needs, from one file. Your own programs,
databases and other containers, a Kafka-compatible broker, AWS APIs: what you aren't using sleeps, and wakes when
something asks for it.

doze listens at the address of each of them, running or not. When a connection comes, it starts the program, waits
until it is ready and passes the connection on. After two quiet minutes it stops the program and goes on listening.
Your code connects as it always does.

![The app's map of a project: a shop's services, databases, broker and storage, and what depends on what](docs/images/map.webp)

*The app on a Mac, with the [example shop](https://doze-dev.com/docs/start/the-example-shop/).*

It is for development and tests on your own computer, not for running anything in production.

## Get it

The first public release isn't out yet. The [download page](https://doze-dev.com/download/) always says how to get
doze today. To try the command now, build it. You need [Rust](https://rustup.rs):

```sh
git clone https://github.com/doze-dev/doze && cd doze
cargo build --release -p doze-cli
./target/release/doze version
```

It runs on a Mac with Apple silicon and on Linux. Containers need macOS 26 or a Linux with systemd. On Windows some of
it builds and is tested, but there is nothing to use yet.

## First use

Put a `doze.hcl` in your project. This one has a web server and a task that runs once:

```hcl
stack = "hello"

app "web" {
  run  = "bun server.ts"
  port = 3000
}

task "seed" {
  run = "echo planted"
}
```

Any program does, as long as it listens on the port in `$PORT`. Here `server.ts` is one line for
[bun](https://bun.sh):

```ts
Bun.serve({ port: process.env.PORT, fetch: () => new Response("hello\n") });
```

Start it. The terminal is yours again as soon as everything is ready:

```console
$ doze up
→ web waking…
✓ web awake in 132ms
→ seed waking…
✓ seed done in 23ms
› .doze names aren't set up on this machine, so everything is at 127.0.0.1 and its port. To use names: doze dns-setup (one password), then doze up
› up — supervised in the background. doze status shows it · doze down stops it
```

Send it to sleep, and ask for the page all the same:

```console
$ doze sleep
✓ everything is asleep

$ curl http://127.0.0.1:3000
hello

$ doze why web
web is dozing
  sleeps in 2:00
  03:20:15 woke (a connection)
  03:20:15 ready in 50ms
  last stop: 03:20:15 went to sleep (asked for)
  no restarts
```

A database is a container with an image, a port and a volume. `doze init` reads your project and writes the first
`doze.hcl`, databases included, and [Recipes](https://doze-dev.com/recipes/) has blocks to copy.

## Read on

- [The guide](https://doze-dev.com/docs/): your own project, databases, tests and CI, coming from a Compose file,
  every setting and command
- [How it works](docs/architecture.md)
- [Every page in this repository](docs/README.md)

To change the code, start with [CONTRIBUTING.md](CONTRIBUTING.md).

Three parts are in repositories of their own and work without doze too:
[doze-containers](https://github.com/doze-dev/doze-containers), the container engine;
[doze-broker](https://github.com/doze-dev/doze-broker), the Kafka-compatible broker;
[doze-cloud](https://github.com/doze-dev/doze-cloud), the AWS APIs.

## Licence and trademarks

Apache License 2.0: see `LICENSE` and `NOTICE`. The code under `vendor/` keeps its own licences.

Apache Kafka is a trademark of the Apache Software Foundation, AWS of Amazon.com, Inc., and Docker of Docker, Inc.
doze is not affiliated with, endorsed by or sponsored by any of them.
