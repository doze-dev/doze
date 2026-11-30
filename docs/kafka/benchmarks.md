# Benchmarks

doze Kafka 0.2.5 (the standalone download) against Apache Kafka 4.4.0 (its quickstart config: KRaft, one combined node,
on OpenJDK 21), on an Apple M5 Max (18 cores, 36 GB), with the same Go client (franz-go) for both, over loopback. Each
number is the median of three rounds, run alternately on a quiet machine. MB are 10⁶ bytes.

## At rest

| | doze Kafka | Apache Kafka |
|---|---|---|
| Ready to answer, from start | **46 ms** | 1,440 ms |
| Memory, idle | **4.3 MB** | 89.8 MB |
| Threads, idle | **3** | 122 |
| CPU while idle, per minute | **0 s** | 0.98 s |
| Download (the darwin_arm64 archive) | **2.6 MB** | 135 MB |
| Size on disk | **5.3 MB** | 492 MB, with a JDK |

## Moving data

| | doze Kafka | Apache Kafka |
|---|---|---|
| Write latency, `acks=all`, p50 / p99 | **43 / 85 µs** | 119 / 530 µs |
| End to end (produce to consume), p50 / p99 | **0.23 / 0.7 ms** | 0.28 / 1.2 ms |
| Produce, 1 KB records, `acks=1` | **1.08 M/s** | 932 k/s |
| Produce, 1 KB records, `acks=all` | **1.69 M/s** | 1.21 M/s |
| Consume, 1 KB records | **1.91 M/s** | 1.03 M/s |
| Produce, 100 B records, `acks=1` | **6.48 M/s** | 4.66 M/s |
| Consume, 100 B records | **10.5 M/s** | 6.75 M/s |

## Under a workload

| | doze Kafka | Apache Kafka |
|---|---|---|
| Three apps producing and consuming: broker CPU | **1.1 s** | 5.6 s |
| … broker memory at its peak | **9 MB** | 258 MB |
| … broker threads at most | **6** | 125 |
| A new consumer group's first record | **205 ms** | 3,012 ms |
| Restart with 3,000 partitions, to ready | **36 ms** | 12,981 ms |

A new group's first record is mostly the first rebalance's wait: Kafka's quickstart waits 3 s
(`group.initial.rebalance.delay.ms`), doze Kafka 0.2 s. Both brokers answer `acks=all` once the write is in the page
cache, as a single Kafka broker does.

Not everything favours doze Kafka: creating 3,000 partitions took 232 ms against Kafka's 80 ms.

## Run it yourself

The benchmark is in [`bench/kafka`](../../bench/kafka): `run.sh`, its Go client `kbench`, and the raw results of this
run (`results-0.2.5.tsv`). It needs macOS, Go, an Apache Kafka 4.4.0 download and a JDK, and takes under an hour.
