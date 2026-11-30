# The doze Kafka benchmark

`run.sh` measures doze Kafka against Apache Kafka on one machine, with the same client and the same loads. The results
are in [docs/kafka/benchmarks.md](../../docs/kafka/benchmarks.md); `results-0.2.5.tsv` is the raw run behind them.

## What is compared

- **doze Kafka**: the standalone download, as it ships (`doze-kafka_<version>_darwin_arm64.tar.gz`).
- **Apache Kafka 4.4.0**: `kafka_2.13-4.4.0.tgz` from [kafka.apache.org](https://kafka.apache.org/downloads), started from
  its own quickstart config (`config/server.properties`: KRaft, one combined node) with only its ports and data
  directory changed, and formatted with `--standalone` as the quickstart says. We used Temurin 21.
- **One client for both**: `kbench/`, a small Go program on [franz-go](https://github.com/twmb/franz-go). It starts at
  once, so the timings are the brokers', not a JVM client's.

Each broker runs fresh, three rounds, alternating, and only when the machine is quiet (1-minute load under 6). The
results are the median of the rounds.

Two settings differ between them, and the results say so: Kafka's quickstart waits 3 s before a new group's first
rebalance (`group.initial.rebalance.delay.ms`), doze Kafka 0.2 s. Both answer `acks=all` once the write is in the page
cache, as one Kafka broker does; doze Kafka's `--fsync-on-ack` flushes first.

## Run it

```sh
(cd kbench && go build -o kbench .)
export KAFKA=/path/to/kafka_2.13-4.4.0 KAFKA_TGZ=/path/to/kafka_2.13-4.4.0.tgz JAVA_HOME=/path/to/jdk
./run.sh /path/to/doze-kafka            # under an hour; writes kafka-bench-work/results.tsv
```

Settings, all optional: `ROUNDS` (3), `LOAD_UNDER` (6), `WORK` (`./kafka-bench-work`), `OUT` (`$WORK/results.tsv`).
The script measures with macOS's `ps`, `top`, `sysctl` and `du`, so it runs on macOS.

After a header line, each line of the results is `kind`, `round`, `metric`, `value`: `kind` is `doze`, `apache` or `setup` (the machine,
the versions and the download sizes).

## kbench

`kbench -brokers HOST:PORT -mode MODE` runs one load and prints one result. `run.sh` uses `create`, `produce`, `consume`,
`steady`, `latency`, `e2e`, `group` and `topics`; `count`, `app` and `dups` are there for trying things by hand, and
`larder` runs a small shop's traffic (orders, payments, notifications) for looking at the console. `kbench -h` lists its
flags.
