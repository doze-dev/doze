# Development

doze Kafka is written in Rust, from the Kafka protocol up. It is part of the [doze-rs](../../README.md) workspace.

## The crates

| Crate | |
|---|---|
| `kafka-wire` | the wire format: framing, every API's versions, record batches (no I/O) |
| `kafka-auth` | principals, SASL PLAIN and SCRAM, the ACL authorizer (no I/O) |
| `kafka-storage` | partition logs on disk: segments, index, recovery, retention, compaction |
| `kafka-meta` | the metadata store (`meta.redb`): topics, offsets, producer ids, transactions, ACLs |
| `kafka-broker` | the request handlers and their state machines: groups, transactions, idempotence, ACLs, quotas |
| `kafka-server` | the listener, TLS, connections, sessions, the Lab's fault rules, shutdown |
| `kafka-console` | the web console: its JSON API, the embedded React app, the request recorder |
| `kafka-registry` | the schema registry |
| `doze-kafka` | the binary: flags, the doze module face, `doze-kafka data` |
| `doze-fs` | the file-system seam: the real disk and a simulated one that fails and loses power on demand |
| `kafka-testkit` | shared test support |

The console's React app is in [`web/`](../../web/README.md); its built bundle is committed in
`crates/kafka-console/web-dist`, so building the broker needs no JavaScript toolchain.

## Build and test

```sh
cargo build -p doze-kafka                                  # the full build
cargo build -p doze-kafka --no-default-features            # the standalone build
cargo test -p kafka-wire -p kafka-auth -p kafka-storage -p kafka-meta -p kafka-broker -p kafka-server \
  -p kafka-console -p kafka-registry -p doze-kafka
SIM_SEEDS=200 cargo test -p kafka-storage -p kafka-meta --features kafka-storage/sim --release
```

The last line runs the storage simulation: random workloads on a simulated disk that fails, and loses power, at every
file operation, checking that what was acknowledged and flushed survives and nothing else is invented.

CI runs these on Linux, macOS and Windows, with `cargo fmt --check`, `cargo clippy -D warnings`, the size and idle-memory
limits of every build (`cargo xtask weight`), and fuzzing of every parser. The console's browser tests (`web/e2e`,
Firefox, WebKit and Chromium) run locally before a change to it lands.

## Held to real Kafka

Behaviour is checked against Apache Kafka itself, not against a description of it:

| Where | What |
|---|---|
| [`interop/`](../../interop/README.md) | real clients (franz-go, sarama, kafka-go, librdkafka, kafka-clients, Kafka Streams) against the broker, at every `--kafka-version` they speak, with SASL, and TLS at `4` |
| `tools/kafka-replay` | conversations recorded from Apache Kafka, replayed against doze Kafka and compared |
| `tools/kafka-oracle`, `tools/wire-tail-oracle`, `tools/kip890-oracle`, `tools/old-profiles-oracle` | the same requests sent to Apache Kafka 4.4.0, 3.9, 2.8 and 1.1 and to doze Kafka, answers compared |
| `crates/kafka-wire/tests/data/api-versions.json` | the API versions each recorded Kafka release offers, which each `--kafka-version` must match |
| `tools/registry-diff` | the schema registry against Confluent's |

## Benchmarks

[`bench/kafka`](../../bench/kafka/README.md) measures doze Kafka against Apache Kafka; the results are in
[Benchmarks](benchmarks.md).
