# Compatibility

doze Kafka speaks the Kafka protocol itself. It is not a wrapper around Apache Kafka and shares no code with it. Clients
cannot tell the difference for what local development uses: the APIs, the versions, the error codes and their order.

## Which Kafka it stands for

`--kafka-version` picks the Kafka release the broker behaves as:

| `--kafka-version` | Stands for | Recorded against |
|---|---|---|
| `4` (default) | Kafka 4.4 | Apache Kafka 4.4.0 (KRaft, combined mode) |
| `3` | Kafka 3.9 | apache/kafka 3.9.1 |
| `2` | Kafka 2.8 | Confluent Platform 6.2.15 (Kafka 2.8) |
| `1` | Kafka 1.1 | Confluent Platform 4.1.4 (Kafka 1.1.1) |

At each version the broker offers the API versions the recorded broker of that release offers, and a test holds it to
that list. Two exceptions: the SASL APIs are offered only with SASL on, and at `4` the client telemetry APIs are offered
unless `--client-telemetry=false`. What the version changes:

- **Consumer groups of the new protocol (KIP-848)** run at `4` only. At `3` ConsumerGroupHeartbeat is listed and answered
  UNSUPPORTED_VERSION, as Kafka 3.9 does by default.
- **Transactions** use protocol v2 (KIP-890) at `4` and the classic protocol below it.
- **Share groups (KIP-932)** and **streams groups (KIP-1071)** exist at `4` only.
- **Feature levels (KIP-584)** are listed at `4` and `3`.

The log stores record batches of format v2. Older clients that write or read message formats v0 and v1 (Produce v0 to
v2, Fetch v0 to v3) are converted in and out. At `4`, Produce v0 to v2 are listed, as Kafka 4.4 lists them, but closed,
as Kafka 4.4 closes them.

## What it serves

At `--kafka-version 4`:

| Area | APIs (versions) |
|---|---|
| Produce and fetch | Produce 0–13 (read from 3), Fetch 4–18, ListOffsets 1–11, Metadata 0–13, OffsetForLeaderEpoch 2–4 |
| Classic groups | FindCoordinator 0–6, JoinGroup 0–9, SyncGroup 0–5, Heartbeat 0–4, LeaveGroup 0–5, OffsetCommit 2–10, OffsetFetch 1–10, OffsetDelete 0, DescribeGroups 0–6, ListGroups 0–5, DeleteGroups 0–3 |
| New-protocol groups | ConsumerGroupHeartbeat 0–1, ConsumerGroupDescribe 0–1 |
| Share groups | ShareGroupHeartbeat 1, ShareGroupDescribe 1, ShareFetch 1–2, ShareAcknowledge 1–2, DescribeShareGroupOffsets 0–1, AlterShareGroupOffsets 0, DeleteShareGroupOffsets 0 |
| Streams groups | StreamsGroupHeartbeat 0–1, StreamsGroupDescribe 0–1, StreamsGroupTopologyDescriptionUpdate 0 |
| Transactions | InitProducerId 0–5, AddPartitionsToTxn 0–5, AddOffsetsToTxn 0–4, EndTxn 0–5, TxnOffsetCommit 0–6, DescribeProducers 0, DescribeTransactions 0, ListTransactions 0–2 |
| Topics | CreateTopics 2–7, DeleteTopics 1–6, CreatePartitions 0–3, DeleteRecords 0–2, DescribeTopicPartitions 0 |
| Configs | DescribeConfigs 1–4, AlterConfigs 0–2, IncrementalAlterConfigs 0–1, ListConfigResources 0–1 |
| Cluster | ApiVersions 0–5, DescribeCluster 0–2, DescribeLogDirs 1–5, AlterReplicaLogDirs 1–2, ElectLeaders 0–2, AlterPartitionReassignments 0–1, ListPartitionReassignments 0, UpdateFeatures 0–2 |
| Security | SaslHandshake 0–1 and SaslAuthenticate 0–2 (with SASL on), DescribeAcls / CreateAcls / DeleteAcls 1–3, DescribeUserScramCredentials 0, AlterUserScramCredentials 0, CreateDelegationToken 1–3, RenewDelegationToken 1–2, ExpireDelegationToken 1–2, DescribeDelegationToken 1–3 |
| Quotas | DescribeClientQuotas 0–1, AlterClientQuotas 0–1 |
| Client telemetry (KIP-714) | GetTelemetrySubscriptions 0, PushTelemetry 0 (unless `--client-telemetry=false`) |

`--unstable-api-versions` also offers InitProducerId v6, the two-phase commit of KIP-939, which needs
`--transaction-two-phase-commit` to be used.

## Where it differs from Apache Kafka

- **One node.** A topic asked for with a replication factor above 1 (Kafka Connect's internal topics ask for 3) is made
  with 1, where a single Apache Kafka broker would refuse it. ElectLeaders answers ELECTION_NOT_NEEDED; partition
  reassignments finish at once and none is ever listed. There is one log directory, the data directory.
- **No inter-broker or controller APIs.** Kafka lists WriteTxnMarkers, DescribeQuorum, UnregisterBroker,
  UnregisterController, AddRaftVoter, RemoveRaftVoter and the share-group state APIs on its client listener (and, at 1.1
  and 2.8, LeaderAndIsr, StopReplica, UpdateMetadata, ControlledShutdown and AlterPartition). Clients never send them
  and one node has no other broker to talk to, so they are not offered.
- **Internal state is not in topics.** Committed offsets, transactions, ACLs, users, quotas, tokens and schemas live in
  the metadata database (`meta.redb`), not in `__consumer_offsets`, `__transaction_state` or `_schemas` logs.
- **Feature levels never move.** UpdateFeatures checks a request as Kafka does, and refuses one that would change a
  level (INVALID_UPDATE_VERSION): the levels stay as the chosen `--kafka-version` sets them.
- **Faster to start a group.** A new classic group's first rebalance waits 200 ms (`--group-initial-rebalance-delay`),
  not Kafka's 3 s.
- **Open by default.** With no ACLs, everything is allowed (`--acl-default allow`); Kafka's own default is to deny.
  `--acl-default deny` behaves as Kafka does. See [Security](security.md).
- **Topics are created on first use** (`--auto-create-topics`, on by default, with 1 partition), as Kafka's broker
  default is.

## Topic configs

Every topic config Kafka has is accepted, with Kafka's checks and Kafka's words for a value it refuses. These are acted
on:

| Config | Takes effect |
|---|---|
| `cleanup.policy`, `compression.type`, `max.message.bytes`, `message.timestamp.type`, `message.timestamp.after.max.ms`, `message.timestamp.before.max.ms` | on the next request |
| `segment.bytes`, `segment.ms`, `index.interval.bytes` | on the next append |
| `min.cleanable.dirty.ratio`, `min.compaction.lag.ms`, `max.compaction.lag.ms`, `delete.retention.ms` | at the cleaner's next look |
| `retention.ms`, `retention.bytes` | at the next retention pass |

These are kept and shown, and do nothing:

- **About replicas, with one broker:** `min.insync.replicas`, `unclean.leader.election.enable`, and the replication
  throttles.
- **About tiered storage, which it does not have:** `local.retention.ms`, `local.retention.bytes`,
  `remote.storage.enable`, `remote.log.copy.disable`, `remote.log.delete.on.disable`.
- **Not acted on:** `compression.gzip.level`, `compression.lz4.level`, `compression.zstd.level`, `segment.jitter.ms`,
  `segment.index.bytes`, `file.delete.delay.ms`, `preallocate`, `flush.messages`, `flush.ms`. Flushing is the broker's
  own (`--fsync-interval`, `--fsync-on-ack`).

The console's Config tab says the same for each key.

## Not supported

- Client certificates and mutual TLS (`ssl.client.auth`): the listener never asks for a certificate.
- Re-authentication of a connection (KIP-368): a logged-in connection stays logged in, and a changed credential applies
  to new logins.
- More than one broker, replication, and rack-aware placement (members' rack ids are kept and shown, and place nothing).
- The broker-logger and client-metrics config resources (BROKER_LOGGER, CLIENT_METRICS).

## Clients it is tested with

These run against the broker at every `--kafka-version` they speak, with SASL; TLS is tried at `4`:

- **Java:** kafka-clients 4.4.0, kafka-clients 2.8.2 (at `1` and `2`), and Kafka Streams 4.4.0 (at `4`).
- **Go:** franz-go (with kadm), sarama, kafka-go.
- **C:** librdkafka, through kcat and a transactional producer.
- **Old clients:** librdkafka in its 0.8, 0.9 and 0.10 compatibility modes, and Kafka 1.1's console tools (at `1`, `2` and
  `3`).

Beyond the clients, the broker's answers are recorded from real Kafka brokers (Apache Kafka 4.4.0, 4.3.1 and 3.9, and
Confluent Platform's Kafka 2.8 and 1.1) and replayed against doze Kafka. See [Development](development.md).
