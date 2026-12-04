# Connect clients

Any Kafka client works unchanged. Give it the broker's address as its bootstrap servers:

```properties
bootstrap.servers=127.0.0.1:9092
```

```sh
kcat -b 127.0.0.1:9092 -L                                  # list topics and partitions
kafka-console-producer.sh --bootstrap-server 127.0.0.1:9092 --topic orders
kafka-topics.sh --bootstrap-server 127.0.0.1:9092 --create --topic orders --partitions 3
```

Topics are made on first use with one partition (`--auto-create-topics`, `--default-partitions`), so a producer can
write to a topic nobody created. Turn that off to make your app's topics part of its setup, as a real cluster would.
The console's **Connect an app** page has snippets for common clients, filled in with this broker's address.

## Settings worth knowing

Nothing needs changing for local development. A few defaults matter more on one node:

- **Replication factor:** ask for any; the topic is made with 1. Kafka Connect, whose internal topics ask for 3, works
  as it is.
- **A new consumer group** gets its first assignment after 200 ms, not Kafka's 3 s.
- **`acks=all`** is answered once the write is in the operating system's hands; see
  [Data and durability](data.md#when-a-write-is-answered).

## From a container, a VM, or another machine

A client connects to the bootstrap address once, then to the address the broker advertises. When the client reaches
the broker by another name than the one it listens on, say so:

```sh
# a client in Docker on the same Mac or Windows machine
doze-kafka --listen 0.0.0.0:9092 --advertised-host host.docker.internal
```

The broker advertises one address to every client: with the line above, clients on the machine itself are also told
to reconnect to `host.docker.internal`, which may not resolve there. Run such a broker for the containers, or give the
host the name too.

`--listen 0.0.0.0:9092` accepts connections from other machines too; the console stays on `127.0.0.1` unless you move
it. Before listening beyond loopback, read [Security](security.md).

## An older client, or an older Kafka

`--kafka-version 1`, `2` or `3` makes the broker answer as Kafka 1.1, 2.8 or 3.9, including the message formats very
old clients write. See [Compatibility](compatibility.md).

## Logging in

With SASL on, configure the client as for any Kafka broker:

```properties
security.protocol=SASL_PLAINTEXT
sasl.mechanism=SCRAM-SHA-256
sasl.jaas.config=org.apache.kafka.common.security.scram.ScramLoginModule required username="app" password="secret";
```

With TLS, use `SASL_SSL` or `SSL` and trust the broker's certificate. See [Security](security.md).
