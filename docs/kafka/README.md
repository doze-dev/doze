# doze Kafka

A Kafka broker for local development: one binary, one node, data on disk. Real Kafka clients talk to it as they would
to Kafka, and it starts in tens of milliseconds and idles at a few megabytes.

```sh
./doze-kafka          # listening on 127.0.0.1:9092
```

| | doze Kafka (standalone) | Apache Kafka 4.4 |
|---|---|---|
| Ready, from start | 46 ms | 1.4 s |
| Memory, idle | 4.3 MB | 90 MB |
| Threads, idle | 3 | 122 |
| Download | 2.6 MB | 135 MB, plus a JDK |
| `acks=all` write, p50 | 43 µs | 119 µs |

Measured side by side on one machine: see [Benchmarks](benchmarks.md). The full build, with the console and the
schema registry, idles at about 8 MB.

It is not a mock. It speaks the Kafka protocol, versions 1.1 to 4.4, with topics, consumer groups (classic, the new
protocol, share groups and streams groups), idempotent and transactional producers, compaction, retention, SASL, ACLs
and TLS; it keeps its data on disk and loses nothing it acknowledged when it is killed. The full build adds a web
console that shows why things happen, a Lab that rehearses failures, and a Confluent-compatible schema registry.

## Get started

- [Install](install.md): the download for macOS, Linux and Windows, through doze, or from source
- [Run it](running.md): every flag
- [Connect clients](clients.md): any Kafka client, from your machine or a container

## Use it

- [The console](console.md): every topic, group, producer and request, and why
- [The Lab](lab.md): rehearse slow brokers, errors, dropped connections and rebalances
- [Schema registry](schema-registry.md): Avro, Protobuf and JSON Schema, Confluent's API
- [Security](security.md): SASL, ACLs, TLS, and keeping the console to yourself
- [Data and durability](data.md): what is on disk, what a crash can cost, giving the disk back
- [Using it with doze](with-doze.md): the `kafka` block in `doze.hcl`

## Reference

- [Compatibility](compatibility.md): the Kafka versions and APIs it serves, and where it differs from Apache Kafka
- [Benchmarks](benchmarks.md): the numbers, and how to measure them yourself
- [Development](development.md): the crates, the tests, and how it is held to real Kafka

## Licence

Apache License 2.0. Apache Kafka and Kafka are trademarks of the Apache Software Foundation; doze Kafka is not
affiliated with or endorsed by it.
