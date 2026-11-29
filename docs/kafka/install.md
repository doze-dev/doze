# Install

doze Kafka comes in two builds of the same broker:

| Build | What it has | How you get it |
|---|---|---|
| **Standalone** | the whole broker: topics, groups, transactions, compaction, retention, SASL, ACLs | a download, one binary |
| **Full** | the broker plus the [web console](console.md), the [Lab](lab.md), a [schema registry](schema-registry.md), TLS, and the doze module face | through [doze](with-doze.md), or built from source |

The standalone build accepts the console, Lab and schema registry flags and ignores them with a warning, so one
command line works with either. It has no TLS: `--tls-cert` and `--tls-key` stop its start.

## The standalone download

Each kafka release puts one archive per system on its GitHub release (`module/kafka/v<version>` in
[doze-dev/doze-rs](https://github.com/doze-dev/doze-rs/releases)), with `checksums.txt` beside them:

| System | Archive |
|---|---|
| macOS, Apple silicon | `doze-kafka_<version>_darwin_arm64.tar.gz` |
| Linux, x86_64 | `doze-kafka_<version>_linux_amd64.tar.gz` |
| Linux, arm64 | `doze-kafka_<version>_linux_arm64.tar.gz` |
| Windows, x86_64 | `doze-kafka_<version>_windows_amd64.zip` |

Each holds the binary, `README.md`, `LICENSE` and `NOTICE`.

**macOS and Linux:**

```sh
curl -LO https://github.com/doze-dev/doze-rs/releases/download/module/kafka/v<version>/doze-kafka_<version>_darwin_arm64.tar.gz
tar -xzf doze-kafka_<version>_darwin_arm64.tar.gz
cd doze-kafka_<version>_darwin_arm64
./doze-kafka
```

The macOS binary is not notarised. An archive downloaded with a browser carries the quarantine flag, and macOS refuses
to open the binary until it is cleared once: `xattr -d com.apple.quarantine ./doze-kafka`. One fetched with `curl` has
no such flag.

**Windows:** unzip the archive, then in PowerShell or a Command Prompt in that folder run `.\doze-kafka.exe`. The binary
is not code-signed, so SmartScreen may warn the first time: **More info**, then **Run anyway**.

**Checking a download:** `shasum -a 256 -c checksums.txt --ignore-missing` on macOS and Linux;
`Get-FileHash <archive>` in PowerShell, compared with its line in `checksums.txt`.

## Through doze

doze fetches and runs the full build when a `doze.hcl` names a `kafka` block. See [Using it with doze](with-doze.md).

## From source

You need Rust (the version in `rust-toolchain.toml`; `rustup` picks it up) and, for the full build's TLS, a C compiler
and assembler.

```sh
git clone https://github.com/doze-dev/doze-rs && cd doze-rs
cargo build --release -p doze-kafka                         # the full build
cargo build --release -p doze-kafka --no-default-features   # the standalone build
./target/release/doze-kafka
```

The full build's parts are Cargo features of `crates/doze-kafka`, all on by default: `console`, `registry`, `tls` and
`module`. `--no-default-features` leaves out all four; name any of them back with `--features`.

Next: [Run it](running.md).
