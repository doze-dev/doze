# Run it

```sh
./doze-kafka
```

That is the whole setup. The broker listens on `127.0.0.1:9092`, keeps its data in `./data`, and is ready in tens of
milliseconds. Point any Kafka client at `127.0.0.1:9092` ([Connect clients](clients.md)). The full build also serves
the [console](console.md) on `127.0.0.1:9093` and a [schema registry](schema-registry.md) on `127.0.0.1:8081`.

Ctrl-C (or SIGTERM) stops it cleanly: every partition is flushed and closed, and the next start trusts the logs as they
are. On Windows, Ctrl-C and Ctrl-Break both stop it. A broker that is killed instead loses nothing it acknowledged; its
next start checks the logs it cannot vouch for ([Data and durability](data.md)).

`doze-kafka --help` lists every flag; `doze-kafka --version` says which release this is. Durations take a unit:
`500ms`, `15s`, `5m`, `168h`.

## Where it listens

| Flag | Default | |
|---|---|---|
| `--listen HOST:PORT` | `127.0.0.1:9092` | where clients connect. Port `0` takes a free one |
| `--advertised-host HOST` | the listen address, or `localhost` for a wildcard | the host clients are told to reconnect to, in Metadata |
| `--advertised-port PORT` | the port actually bound | the port clients are told to reconnect to |

Set the advertised address when clients reach the broker by another address than it listens on: from a container, or
through a proxy. A client connects to the bootstrap address once, then to whatever the broker advertises.

## Data

| Flag | Default | |
|---|---|---|
| `--data-dir DIR` | `./data` | the metadata database and the partition logs |
| `--segment-bytes N` | `134217728` (128 MiB) | a partition's active segment rolls past this size |
| `--retention-bytes N` | `0` (unbounded) | a topic's default size limit per partition; older segments go first |
| `--retention-ms N` | `0` (unbounded) | a topic's default age limit, in milliseconds |
| `--log-retention-check-interval D` | `5m` | how often retention is applied |
| `--log-cleaner-enable BOOL` | `true` | clean topics whose `cleanup.policy` says `compact` |
| `--log-cleaner-interval D` | `15s` | how often compacted topics are looked at |
| `--fsync-interval D` | `500ms` | how soon after a write it is flushed to disk (`0` = at once) |
| `--fsync-on-ack BOOL` | `false` | answer an `acks=all` produce only once it is flushed |
| `--index-interval-bytes N` | `4096` | one sparse index entry per this many bytes of log |
| `--max-open-partitions N` | `512` | partitions kept open at once; past it the least recently used close, and open again when asked for (`0` = never closed). Lowered at start, with a note in the log, to fit the system's limit on open files |

Only one broker may use a data directory at a time: a second start on the same one stops with an error.
`doze-kafka data` frees disk without the console ([Data and durability](data.md#giving-the-disk-back)).

## Topics and groups

| Flag | Default | |
|---|---|---|
| `--auto-create-topics BOOL` | `true` | make an unknown topic when a client asks about it |
| `--default-partitions N` | `1` | partitions of an auto-created topic |
| `--max-partitions N` | `1000` | the most partitions one topic may have |
| `--message-max-bytes N` | `1048588` | the largest record batch a topic takes unless it sets `max.message.bytes` |
| `--group-initial-rebalance-delay D` | `200ms` | how long a new classic group's first rebalance waits for more members (Kafka's default is 3 s) |
| `--consumer-session-timeout D` | `45s` | how long a member of a new-protocol (KIP-848) group may be silent |
| `--offsets-retention D` | `168h` | how long committed offsets stay once their group is empty (`0` = for ever) |

## Which Kafka it stands for

| Flag | Default | |
|---|---|---|
| `--kafka-version 1-4` | `4` | the Kafka release to behave as: `1` is 1.1, `2` is 2.8, `3` is 3.9, `4` is 4.4 |
| `--client-telemetry BOOL` | `true` | accept the metrics clients push about themselves (KIP-714) |
| `--unstable-api-versions BOOL` | `false` | also offer the versions Kafka marks unstable (in 4.4: InitProducerId v6) |
| `--transaction-two-phase-commit BOOL` | `false` | let producers take part in a two-phase commit (KIP-939); needs the flag above |

See [Compatibility](compatibility.md) for what each version serves.

## Security

`--sasl-mechanisms`, `--sasl-user`, `--sasl-users-file`, `--sasl-failed-login-delay`, `--acl-default`,
`--acl-super-user`, the `--delegation-token-*` flags, `--tls-cert` and `--tls-key`: see [Security](security.md).

## The console, the Lab and the registry (full build)

| Flag | Default | |
|---|---|---|
| `--console BOOL` | `true` | the web console, beside the broker in the same process |
| `--console-addr HOST:PORT` | `127.0.0.1:9093` | where it listens. If the default port is busy the broker runs without a console and says so |
| `--console-prefix PATH` | `/` | the path it is served under, for a proxy that forwards it as it is |
| `--console-allow-host HOST` | none | host names it answers to besides `localhost` and IP addresses (repeatable or comma separated; `*` turns the check off) |
| `--console-unprotected` | off | accept serving it beyond loopback in front of a protected broker |
| `--lab BOOL` | `true` | the [Lab](lab.md) |
| `--schema-registry BOOL` | `true` | the [schema registry](schema-registry.md) |
| `--schema-registry-addr HOST:PORT` | `127.0.0.1:8081` | where it listens |
| `--schema-registry-tls BOOL` | `true` | serve it over TLS when the broker has a certificate |

## Logs and threads

| Flag | Default | |
|---|---|---|
| `--log-level LEVEL` | `info` | `error`, `warn`, `info`, `debug` or `trace`, or per target as in `warn,kafka_broker=debug`. `RUST_LOG`, if set, wins |
| `--log-format text\|json` | `text` | |
| `--worker-threads N` | `2` | threads running the broker's work; each idle one costs memory |

Logs go to standard error. A start that cannot be honoured (a bad flag, a console or registry address you gave that
cannot be bound) stops before anything is opened, with exit code 2; any other failure to start, such as a data
directory another broker holds, exits 1.
