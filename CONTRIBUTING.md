# Contributing

Bug reports are welcome as [issues](https://github.com/doze-dev/doze/issues). The most useful ones have the output of
`doze version`, your system, the smallest `doze.hcl` that shows the problem, and what `doze why <name>` says. Security
problems go through [SECURITY.md](SECURITY.md).

For a larger change, open an issue first, so nobody builds something we would have to turn down.

## Build

You need Rust, which `rustup` fetches at the version in `rust-toolchain.toml`, and [bun](https://bun.sh) 1.4 for the
checks.

```sh
git clone https://github.com/doze-dev/doze && cd doze
cargo build
```

If you use doze yourself, do not try your build on the same data: [give it a home of its
own](docs/development.md#a-doze-home-of-your-own). [docs/development.md](docs/development.md) also says what lives
where and how it is tested. [`just`](https://just.systems) is optional and lists shortcuts for the commands here.

## Check

```sh
cargo xtask gates
```

This runs the formatter's check, clippy, a few checks of our own and all the tests, without the app. It takes some
minutes; `--quick` leaves out the tests.

CI has no Mac. On one, run this as well, after the gates. It checks what your change can reach there, the app
included:

```sh
cargo xtask mac-check
```

`just hooks` turns on the git hooks, which refuse a push that has not passed. If you have no Mac, push with
`DOZE_SKIP_MAC=1` and say so in the pull request.

A few rules the checks enforce:

- No `unwrap`, `expect` or indexing outside tests, and `unsafe` only in `doze-os`. A daemon that panics takes a
  project down.
- Functions stay under 70 lines and files under 1,000. Split a file where it holds two ideas, and name each part for
  its idea.
- The program's size has a limit ([docs/size.md](docs/size.md)).
- Scripts are TypeScript, run with bun. There is no Python for tooling.

A change to names or to networking also needs [a run on a real machine](docs/development.md#on-a-real-machine).

## Send it

Open a pull request against `main`. A maintainer adds the label `ci`, which starts [the checks your change can
affect](tools/ci-plan/README.md). Once it is approved it goes through a merge queue that runs them again on top of
what else is merging.

Write the commit's subject as an instruction ("Keep the volume when a block is renamed") and give the reason in the
body. If you change a crate of [the SDK](docs/modules.md#the-sdk) in a way that breaks others, say so.
