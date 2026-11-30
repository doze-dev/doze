# Client interop

Real Kafka clients against the broker: sarama, franz-go and kafka-go (Go libraries, in `go/`), and librdkafka
through `kcat` (a process of its own, which is also what lets one be killed without warning). Needs `go` and `kcat`.

    interop/run.sh                       # builds the release broker, starts it on a free port, runs everything
    interop/run.sh -only churn           # one scenario by name
    FRANZ_LOG=1 interop/run.sh -only franz-go    # franz-go's debug log (its join, balance and sync steps)
    INTEROP_PORT=39520 interop/run.sh    # the broker on that port (and the next one under -tls), not a random one

    interop/run.sh -sasl                 the SASL cells (below) against a broker started with SASL on
    interop/run.sh -tls                  the TLS cells (below): the broker built with --features tls, over SASL_SSL and SSL

    interop/run.sh -kafka-version 2      the broker stands for Kafka 2 (--kafka-version 2), the clients set up for it; with -only, -sasl, -tls
    interop/run.sh -versions             every major, 1 to 4, a broker and a fresh data directory each, then a summary per major
    interop/run.sh -sasl -versions       the SASL cells at every major

    interop/run.sh -java                 the official Java client (kafka-clients 4.4.0) instead of the Go clients; with -only,
                                         -sasl, -tls, -kafka-version

The Go clients alone run by default. `-sasl`, `-tls` and `-versions` run the Java client after them (see "The Java client").

Against a broker already running: `cd interop/go && go run . -broker 127.0.0.1:9092` (add `-kafka-major N` if it was started
with `--kafka-version N`); the Java client: `cd interop && java -cp "$(bun java/fetch.ts 4)" java/Interop.java -broker 127.0.0.1:9092`.

## Kafka majors (`-kafka-version`, `-versions`)

`--kafka-version N` makes the broker offer each API at the versions a real broker of Kafka N offered (`crates/kafka-wire/src/profile.rs`).
The suite runs against each major as a user of that major would: the Go program is told the major (`-kafka-major N`), and the
broker decides what runs. At the start it asks the broker for ApiVersions (franz-go, `interop/go/versions.go`) and prints the list;
a scenario that needs an API the broker does not advertise is printed as `skip <name> Kafka N does not offer <API>` and not run.
No table in the suite says which major has what.

What each library needs for an old broker:

- **sarama** does not negotiate request versions from ApiVersions for everything; it picks them from `cfg.Version`, which must
  not claim a newer broker than the one it talks to. One helper, `saramaVersion()` in `versions.go`, sets it from the major:
  1 → `V1_1_0_0`, 2 → `V2_8_0_0`, 3 → `V3_9_0_0`, 4 → `V4_0_0_0` (the last release of each major, which are the brokers the
  version table was recorded from). Every sarama client of the suite (consumers, producers, the admin, the transactional
  producer, the SASL and TLS cells) takes its configuration from `saramaConfig()`.
- **franz-go** negotiates every request from ApiVersions; nothing to set.
- **kafka-go** negotiates from ApiVersions on each connection; nothing to set.
- **librdkafka** (kcat and `txnprod`) negotiates too: `api.version.request` is on by default, and every broker from 0.10 on answers
  ApiVersions, so `broker.version.fallback` (which applies only when ApiVersions is off or fails) never matters here. Nothing to set.

Each major as run on 2026-11-14 (`interop/run.sh -versions` and `interop/run.sh -sasl -versions`). No broker defect was found. The one
failure was the harness's: the leader of `mixed` (see "What the clients taught"). A skip names the API the broker did not advertise:

| | Kafka 1 | Kafka 2 | Kafka 3 | Kafka 4 |
|---|---|---|---|---|
| sarama, franz-go, kafka-go, librdkafka: a group of two of each | pass | pass | pass | pass |
| franz-go-848, librdkafka-848 (two of each) | skip (a) | skip (a) | skip (a) | pass |
| franz-sarama, franz-kafka-go, sarama-franz, librdkafka-franz, franz-librdkafka, mixed, mixed-rr | pass | pass | pass | pass |
| upgrade-848, classic-joins-848, churn-848 | skip (a) | skip (a) | skip (a) | pass |
| churn | pass | pass | pass | pass |
| eos-franz-go, fence-franz-go, txn-franz-go, txn-sarama, txn-librdkafka | pass | pass | pass | pass |
| compaction | pass | pass | pass | pass |
| **plain: passed / skipped / failed** | **18 / 5 / 0** | **18 / 5 / 0** | **18 / 5 / 0** | **23 / 0 / 0** |
| SASL cells: 4 libraries × PLAIN, SCRAM-SHA-256, SCRAM-SHA-512 | 12 pass | 12 pass | 12 pass | 12 pass |
| SASL users made over the API (14 lines) | skip (b) | pass | pass | pass |
| **SASL: passed / skipped / failed** | **12 / 1 / 0** | **26 / 0 / 0** | **26 / 0 / 0** | **26 / 0 / 0** |

(a) `ConsumerGroupHeartbeat` is not offered. Kafka 1 and 2 have no such API. The Kafka 3.9.1 broker the table was recorded from
lists it (v0), but KIP-848 was early access in 3.x: `group.coordinator.rebalance.protocols` defaults to `classic`
(`GroupCoordinatorConfig` in 3.9.1), so a 3.9 broker as installed answers it UNSUPPORTED_VERSION.
`--kafka-version 3` lists it and answers it so too; the Go suite asks one heartbeat after ApiVersions and takes a refused API as
not offered (`askOffered`), and the Java client, told the major, leaves the two APIs out at Kafka 3.
(b) `DescribeUserScramCredentials` and `AlterUserScramCredentials` came with Kafka 2.7 (KIP-554); the 1.1 broker does not list them.
SCRAM itself is from 0.10.2, so the 12 SCRAM and PLAIN cells run at Kafka 1.

Transactions run at every major (they arrived in 0.11): at Kafka 1, every library negotiates InitProducerId, AddPartitionsToTxn,
AddOffsetsToTxn, EndTxn and TxnOffsetCommit at v0, and sarama (`V1_1_0_0`) uses its oldest transactional requests. The three ACL APIs
are not offered at Kafka 1 (the protocol crate dropped their only version there, KIP-896), but no scenario uses ACLs, so nothing is
skipped for that. TLS is transport: `-tls` accepts `-kafka-version` (both brokers start with it), and is run at the default, 4.

## Old clients (`tools/old-profiles-oracle/clients.sh`)

`--kafka-version` 1, 2 and 3 are Kafka 1.1, 2.8 and 3.9 and serve every version those releases did, the message formats of
Produce v0 to v2 and Fetch v0 to v3 included (converted). `tools/old-profiles-oracle/clients.sh <doze-kafka> <port>
<out dir>` runs, at each of the three: librdkafka (kcat) with `api.version.request=false` and `broker.version.fallback`
0.8.2.2 (Produce v0, Fetch v0 and ListOffsets v0, message format v0), 0.9.0.1 (Produce v1, Fetch v1, a balanced consumer with the
group APIs) and 0.10.0.1 (Produce v2, Fetch v2, format v1), each with no codec, gzip, snappy and lz4; and Kafka 1.1's own tools
from `confluentinc/cp-kafka:4.1.4` in Docker, the console producer and consumer (the Java client, which negotiates) and the
SimpleConsumerShell (the old Scala consumer), each codec. Each produces five messages and reads them back. Run 2026-11-19: 66 of
66 pass (22 at each version).

## The scenarios

Every one is on a fresh topic of four partitions made through sarama's admin client.

**Groups.** Two members of one library (four scenarios); two libraries with each as the first joiner, and so the
leader; all four together, with the `range` assignor and again with `round-robin`. Every member joins, and the test
waits until sarama's `DescribeConsumerGroups` says Stable with all of them; then 300 keyed records are produced and
read until all have been seen, and the members leave (which commits). Every member must have read something. Then
50 more are produced and a new consumer of the same group must read exactly those 50.

**churn.** All four libraries in one group while 2000 records are produced over ten seconds. franz-go leaves; a
librdkafka member is killed with SIGKILL, so the broker is told nothing and its seat must go when its 6 s session runs
out (checked: between 4 s and 7.5 s later); a new sarama member joins. Every record must still be read (some twice:
what the killed member read and had not committed), and at the end every partition's committed offset must be its end.

## SASL (`-sasl`)

A mode of its own, so the scenarios above stay as they are (they run with no login). `run.sh -sasl` starts the broker with
`--sasl-mechanisms PLAIN,SCRAM-SHA-512,SCRAM-SHA-256 --sasl-user alice:alice-secret-pw` (`SASL_PASSWORD` changes the password) and
runs one cell for each library and mechanism: sarama, franz-go, kafka-go and librdkafka (kcat) with PLAIN, SCRAM-SHA-256 and
SCRAM-SHA-512, twelve in all (and the users step below). A cell makes a topic (franz-go over PLAIN), writes 20 keyed records and reads them back with the
library's own producer and consumer, then logs in with a wrong password, which must fail with an authentication error within
15 s (the output prints the words each library gave). sarama gets its SCRAM client from `xdg-go/scram`, as its documentation
says; the others have SCRAM built in or in their own `sasl` packages. `interop/go/sasl.go`.

**Users made over the API (`interop/go/users.go`, the second half of `-sasl`).** Fourteen more lines. franz-go's `kadm` makes a user, `dave`, with `AlterUserScramCredentials` (SCRAM-SHA-256 at 4096 iterations, SCRAM-SHA-512 at 8192; kadm
salts the password and runs PBKDF2 itself, in Go) through a login as `alice`, who is configured at start; `DescribeUserScramCredentials` lists both users; an attempt to take over `alice` is refused (93). Then the eight cells above run again, as
`dave` with SCRAM-SHA-256 and SCRAM-SHA-512 (a wrong password refused). Then: PLAIN with the right password is refused by every library (a stored SCRAM verifier cannot give a password back); `dave`'s SCRAM-SHA-512 credential is deleted and
every library is refused with it while SCRAM-SHA-256 still logs in; the SCRAM-SHA-256 one is deleted and every library is refused; a second deletion is `RESOURCE_NOT_FOUND` and `dave` is no longer described. The broker of `-sasl` has no ACL, so any
logged-in user may manage users (the open-broker posture). Needs `github.com/twmb/franz-go/pkg/kadm` (in `go.mod`).

## TLS (`-tls`)

Another mode of its own (needs `openssl`; LibreSSL, which macOS ships, works). `run.sh -tls` builds the broker with `--features tls` (a C compiler, for ring), makes a
throwaway CA and a server certificate for `localhost` and `127.0.0.1` (the two-step `ecparam` key and `-sha256`, because LibreSSL's one-line forms write a key
or a signature that rustls refuses), and starts two brokers: one with the certificate and `--sasl-mechanisms SCRAM-SHA-512` (SASL_SSL), one with the certificate alone (SSL).
Each of sarama, franz-go, kafka-go and librdkafka (kcat) trusts that CA and nothing else, and on each listener writes 20 keyed records and reads them back. Then the
refusal that listener allows: a wrong password on SASL_SSL (an authentication error, within 15 s), and on SSL a client that does not have the CA, which must fail as a
certificate failure. Eight cells. `interop/go/tls.go` (the cells are the ones of `sasl.go`, with `secure` set).

## The Java client (`-java`, and after the Go clients under `-sasl`, `-tls`, `-versions`)

The official client, Apache `kafka-clients`: the reference implementation, and what most users run. `interop/java/Interop.java`
is one file run by the JDK's source launcher (`java -cp <jars> Interop.java`, no Maven or Gradle), with the same contract as the
Go program: one `ok`, `skip` (with the reason) or `FAIL` line per scenario, titled `java-<version>/<scenario>`, so the per-major
summary of `-versions` counts it. `-only <scenario>` picks one.

- **JDK**: Temurin 21.0.13+9 (LTS), pinned in `interop/.prototools` (`java = "temurin-21.0.13+9"`); `cd interop && proto install`.
  `run.sh` runs `java` from `interop/`, so proto's shim picks that JDK (the macOS `/usr/bin/java` is only a stub).
- **Jars**: `bun interop/java/fetch.ts 4` (or `2.8`) downloads them from Maven Central into `~/.cache/doze-interop/java/`
  (`$DOZE_INTEROP_CACHE/java`), checks each against the SHA-256 pinned in the script, and prints the classpath. Two lines:
  kafka-clients **4.4.0** (latest stable) with zstd-jni 1.5.7-17, lz4-java 1.11.2 (`at.yawk.lz4`), snappy-java 1.1.10.7; and
  **2.8.2** (what users of Kafka 1 and 2 era brokers run) with zstd-jni 1.4.9-1 and lz4-java 1.7.1 (`org.lz4`), as its POM
  names, but snappy-java 1.1.10.7 instead of 1.1.8.1, which has no native library for Apple Silicon and no fallback. Both
  with slf4j-api and slf4j-simple 1.7.36 (`JAVA_LOG=debug` for the client's log; `JAVA_TRACE=1` for a failure's stack).
- **Which client where**: `JAVA_CLIENTS` names the lines (default `4`); `-versions` runs `4 2.8`. The 4.4 client runs at every
  major (it negotiates); 2.8 runs at Kafka 1 and 2 and prints one skip line at 3 and 4. The file compiles against both, so
  what one lacks is reached by name (describeTopics' answer, `OffsetSpec.maxTimestamp`, `SubscriptionPattern`, the KIP-664
  admin calls), and a scenario the 2.8 client cannot express is skipped with the client named.
- **What runs** is decided as in the Go program: ApiVersions v0 is asked over a bare socket at the start (it is answered before
  any login), and a scenario that needs an API the broker does not advertise, or advertises only below what the client speaks,
  is skipped with the API named.

The Kafka 4 profile serves every version Kafka 4.4.0 lists, and the 4.4.0 client uses them: run with
`NetworkClient` at debug (`group-classic`, `group-848`, `txn-send-offsets`) it sent Produce 13, Fetch 18, ListOffsets 11,
Metadata 13, OffsetCommit and OffsetFetch 10 (by topic id; 9 as well, on the classic group's path), FindCoordinator 6,
TxnOffsetCommit 6 and ApiVersions 5, and `interop/run.sh -java-also` passed every scenario (72 ok: the Go clients, then 49 of
the Java client, share and streams groups included; none failed or skipped).

The scenarios (plain mode):

| Scenario | What it does |
|---|---|
| `roundtrip-{none,gzip,snappy,lz4,zstd}` | 200 keyed records with headers (one empty) and a null-key null-value record, over three partitions, read back exactly |
| `idempotent` | 2000 records with `enable.idempotence` and five in flight: once each, in order per key |
| `txn-commit-abort` | commit 10, abort 10, commit 5: `read_committed` sees 15, `read_uncommitted` 25 |
| `txn-send-offsets` | consume-transform-produce with `sendOffsetsToTransaction` (group metadata; the group id alone where TxnOffsetCommit is below v3), one transaction aborted and redone: output once each, input committed to its end |
| `txn-last-stable-offset` | an open transaction holds the `read_committed` end (listOffsets and `endOffsets`) at its first offset while the log goes on |
| `txn-v2-epochs` | `transaction.version` finalized at 2 (`describeFeatures`); commit, abort, commit raise the producer epoch by one each (`describeTransactions`); the partition's producer at the last end's epoch (`describeProducers`); `read_committed` 12 of 18 |
| `txn-v2-fence` | a second producer of the transactional id takes it over while the first has a transaction open: the first's commit is refused (InvalidProducerEpochException), the new owner's commits |
| `txn-v2-timeout` | a transaction that outlives its 1 s timeout is aborted by the broker (epoch raised); the next write is refused, the producer's abort is accepted (a retry of the broker's own) and it commits again at the new epoch |
| `txn-topic-ids` | one transaction of 10 records and offsets 4 and 6 committed, one aborted (a record, offset 99): the client negotiated Produce v13 and TxnOffsetCommit v6 (topics by id, KIP-516); 10 read once with `read_committed`, the group at 4 and 6. Needs Produce 13 and TxnOffsetCommit 6 (Kafka 4) |
| `txn-two-phase-commit-setting` | a producer with `transaction.two.phase.commit.enable=true` (KIP-939) commits 5 and aborts 1: the 4.4.0 client has no two-phase API, never sets `Enable2Pc` and sends InitProducerId v5 even where the broker offers v6 (`--unstable-api-versions`) |
| `group-classic`, `group-848` | two members split four partitions (a rebalance), read and commit; one leaves and the other takes over; a new member resumes with exactly the records after the commit |
| `rebalance-commits-classic`, `-848` | four members join and two leave while records flow; each commits asynchronously after every poll and synchronously in `onPartitionsRevoked`; no commit may be refused and no record read twice. Under KIP-848 a commit in flight when the member's epoch moves arrives at an older epoch (KIP-1251) |
| `group-848-regex` | `subscribe(SubscriptionPattern)`: the broker resolves the expression; a matching topic made later is picked up, one that does not match is left out |
| `admin-groups-classic`, `-848` | list and describe (Stable, the member and its assignment); delete and an offset change refused while a member is in (GroupNotEmpty, UnknownMemberId); the static member removed by the admin; offsets altered, one deleted; the group deleted |
| `admin-topics`, `admin-configs`, `admin-create-partitions`, `admin-delete-records`, `admin-list-offsets`, `admin-max-timestamp`, `admin-cluster`, `admin-acls`, `admin-scram-users`, `admin-transactions` | the Admin client's calls of each, with their refusals (exists, unknown, a decrease, past the end, an unknown config, two SCRAM alterations of one user in a request at Kafka 4, too few iterations) |
| `offsets-for-times-log-append`, `-compressed` | `offsetsForTimes` on a LogAppendTime topic and inside gzip batches: the first record at or after each target, record-exactly |
| `produce-fetch-limits` | a record over `max.message.bytes` refused (RecordTooLargeException); one under it read with fetch limits of 1 KB (KIP-74) |
| `admin-log-dirs` | `describeLogDirs`: one directory, both partitions of a new topic, the one written to with its bytes, lag 0, no future log |
| `admin-client-quotas` | `alterClientQuotas` sets a 20 KiB/s `producer_byte_rate` for a client id, `describeClientQuotas` finds it, a producer of that id sending 400 KB is throttled (its own `produce-throttle-time-max` metric), and the quota removed is gone |
| `consumer-validates-position` | `seek` to an offset with leader epoch 0 (KIP-320): the consumer validates it with OffsetForLeaderEpoch and reads on from there |

Under `-sasl`: PLAIN, SCRAM-SHA-256 and SCRAM-SHA-512 cells (a topic made, 20 records written and read, a wrong password refused
as `SaslAuthenticationException` within 15 s), and `sasl-users` (a user made with `alterUserScramCredentials` logs in with both
SCRAM mechanisms, cannot with PLAIN, and is refused once deleted). Under `-tls`: SASL_SSL with SCRAM-SHA-512 (and a wrong
password), SSL, and SSL without the CA (`SslAuthenticationException`), the CA given as a PEM truststore (KIP-651).

The three scenarios above the table's last rows were checked against real Kafka 4.4.0 too (2026-11-15, the same machine): the same
answers, and the producer throttled up to 4977 ms there and 4771 ms here, both runs taking 16 s.

The Java client at each major, as run on 2026-11-15 (`-versions`, `-sasl -versions`, `-tls`), after the Go clients. No failure.
`4.4` is kafka-clients 4.4.0, `2.8` is 2.8.2:

| | Kafka 1 | Kafka 2 | Kafka 3 | Kafka 4 |
|---|---|---|---|---|
| roundtrip none, gzip, snappy, lz4; idempotent; txn-commit-abort, txn-send-offsets (a), txn-last-stable-offset | 4.4, 2.8 pass | 4.4, 2.8 pass | 4.4 pass | 4.4 pass |
| roundtrip-zstd | skip (b) | 4.4, 2.8 pass | 4.4 pass | 4.4 pass |
| group-classic, rebalance-commits-classic, admin-groups-classic (c) | 4.4, 2.8 pass | 4.4, 2.8 pass | 4.4 pass | 4.4 pass |
| group-848, rebalance-commits-848, admin-groups-848, group-848-regex | skip (d) | skip (d) | skip (d) | 4.4 pass |
| admin-topics, -create-partitions, -delete-records, -list-offsets, -cluster; offsets-for-times-log-append, -compressed; produce-fetch-limits | 4.4, 2.8 pass | 4.4, 2.8 pass | 4.4 pass | 4.4 pass |
| admin-configs | skip (e) | 4.4, 2.8 pass | 4.4 pass | 4.4 pass |
| admin-max-timestamp | skip (f) | skip (f) | 4.4 pass | 4.4 pass |
| admin-acls | skip (g) | 4.4, 2.8 pass | 4.4 pass | 4.4 pass |
| admin-scram-users, sasl-users | skip (h) | 4.4, 2.8 pass | 4.4 pass | 4.4 pass |
| admin-transactions | skip (i) | skip (i) | 4.4 pass | 4.4 pass |
| SASL cells: PLAIN, SCRAM-SHA-256, SCRAM-SHA-512 | 4.4, 2.8 pass | 4.4, 2.8 pass | 4.4 pass | 4.4 pass |
| TLS cells: SASL_SSL, SSL, SSL without the CA | | | | 4.4 pass |
| **plain, 4.4: passed / skipped** | **19 / 10** | **23 / 6** | **25 / 4** | **29 / 0** |
| **plain, 2.8: passed / skipped** | **19 / 10** | **23 / 6** | one skip line | one skip line |

The 2.8 client is not run at Kafka 3 and 4 (one skip line each). (a) At Kafka 1, `sendOffsetsToTransaction` gets the group id alone
(TxnOffsetCommit v0; generation fencing needs v3, KIP-447). (b) Produce up to v5; zstd needs v7 (KIP-110). (c) At Kafka 1 the member is
dynamic (JoinGroup v2; static members need v5) and the OffsetDelete step is left out (Kafka 2.4, KIP-496). (d) No ConsumerGroupHeartbeat
(see (a) of the Go table). (e) No IncrementalAlterConfigs (Kafka 2.3). (f) ListOffsets below v7 (KIP-734, Kafka 3.0). (g) No ACL APIs at
Kafka 1. (h) No SCRAM credential APIs (Kafka 2.7, KIP-554). (i) No ListTransactions, DescribeTransactions, DescribeProducers (Kafka 3.0,
KIP-664), and the 2.8 client has no such calls.

**What the Java client found.** One broker defect, fixed: Metadata v12 by topic id. The
Java consumer asks for the topics a KIP-848 regular expression assigned it by id, with the name left at `""`; doze read `""` as a
name and answered INVALID_TOPIC_EXCEPTION, so the member never consumed (`group-848-regex`). Kafka 4.3.1 answers by id whenever an id
is given. One mistake was the test's: two SCRAM alterations of one user in one request are DUPLICATE_RESOURCE in KRaft (doze is
right; `admin-scram-users` now checks that refusal at Kafka 4 and makes the two credentials one request each).

## What the clients taught

- Records are keyed, because franz-go's producer puts a whole unkeyed batch in one partition, which leaves the other
  members nothing to read.
- The first member of a group is seated before the others start, so the first in the list leads (the first to join
  leads, as in Kafka). Which library leads matters: kafka-go writes its subscription as version 1 without the owned
  partitions that version 1 carries (`0001`, the topics, null user data, and nothing more), and librdkafka as leader
  cannot read it and assigns kafka-go nothing. `-members librdkafka,kafka-go` shows it at every major; the broker passes
  the bytes through as Kafka does. Before the wait, `mixed` failed with "kafka-go read nothing" in about one run in five
  at Kafka 1 and 2, whenever kcat happened to join first (found by `-versions`).
- `kcat -o beginning` starts at offset 0 on every run whatever is committed; the resume needs
  `-X auto.offset.reset=earliest`. kcat reads no option after the first topic.
- kafka-go does not retry a first Metadata answer for a topic that does not exist yet (a recorded Kafka answers it
  the same way); franz-go asks for auto-creation only when told to. The topic is therefore made first.

## The new group protocol (KIP-848)

franz-go (`kgo.ServerSideBalancer()`; its `GroupProtocol` option is only the classic protocol's name) and librdkafka
(`-X group.protocol=consumer`) also run as consumer-protocol members (`franz-go-848`, `librdkafka-848`). Scenarios:
the same two libraries in a group of their own; `upgrade-848` (classic members first, then new-protocol ones join: an
upgrade) and `classic-joins-848` (the reverse); `churn-848`. A graceful shutdown of a group of both stops the
new-protocol members last, as the last of them gone turns the group classic again and a classic member's final commit
would be under a generation that is gone. kafka-go and sarama stay classic: kafka-go writes subscription version 1
without the owned partitions, which a coordinator that reads subscriptions cannot read, so it is left out of groups
with the new protocol. `-members franz-go-848,sarama` runs a group of the named clients, in join order.

## Transactions

Run with `-only eos-franz-go`, `-only txn-franz-go`, `-only txn-sarama`, `-only txn-librdkafka`, `-only fence-franz-go`.

**txn-franz-go, txn-sarama, txn-librdkafka.** A transactional producer of that library (librdkafka's is a small C program, `interop/c/txnprod.c`, which `run.sh` builds against the librdkafka that kcat uses, since kcat has no transactions) writes three transactions (commit, abort,
commit): one of ten records, one of ten that is aborted, and one of five, to a topic of three partitions. Three readers then read the
topic from the start: franz-go, sarama and kcat, each reading committed records only and again reading everything.
The committed readers must see exactly the records of the two commits (15, each once); the others all 25. Each takes
about 9 s: the readers wait two seconds without a record before they say nothing more is coming.

**fence-franz-go.** A zombie: a transactional producer has written five records when another with the same transactional id
starts and commits five of its own. The broker aborts the first's transaction and fences it, so the first's commit fails; a
committed reader sees only the second's records, and one reading everything sees both.

**eos-franz-go.** Consume-transform-produce: franz-go's `GroupTransactSession` reads 200 input records in batches of
25 and writes them to an output topic, committing the input offsets inside each transaction. One transaction is
deliberately aborted and redone. The output must hold every record exactly once for a `read_committed` reader, and
every input offset must be committed.

kafka-go is left out of the readers: its `ReadCommitted` ignores the aborted list and hands the control batches
(markers) up as messages, so it cannot tell a transaction from its markers. sarama has no new-protocol consumer, and
its transactional producer is the classic protocol.

**Which transaction protocol each speaks (KIP-890).** At Kafka 4 the broker finalizes `transaction.version` 2 and offers Produce v12,
EndTxn v5 and TxnOffsetCommit v5. franz-go (1.22) and the Java client (4.4) then
speak the second version: no AddPartitionsToTxn or AddOffsetsToTxn, the writes add their partitions, every end raises the
epoch. sarama and librdkafka stay on the classic protocol, so `txn-*`, `eos-franz-go` and `fence-franz-go` run both at once
at Kafka 4 and the classic one alone at Kafka 1 to 3. The Java client's `txn-v2-*` (in its table above) check that the second version is the one in use; all three passed against a real Apache
Kafka 4.4.0 as well (2026-11-15), and skip below Kafka 4 (no EndTxn v5) and with the 2.8 client.

## Share groups (KIP-932)

`interop/java/Share.java` runs the official client's share consumer (`KafkaShareConsumer`) and the share-group Admin calls, which
kafka-clients 4.1 made generally available. `Interop.java` compiles against 2.8 as well, which has none of this, so the share
scenarios are a program of their own with the same one-line contract; `run.sh -java` runs it after `Interop.java` with the 4.4
client, on plain connections (not under `-sasl` or `-tls`). Share groups are offered at Kafka 4 alone, so below it every scenario
is one skip line. By hand: `cd interop && java -cp "$(bun java/fetch.ts 4)" java/Share.java -broker 127.0.0.1:9092 [-only NAME]`.

| Scenario | What it does |
|---|---|
| `share-implicit` | two members read 200 records of three partitions, accepting each by polling again: every record read exactly once |
| `share-explicit` | accept, release and reject: a released record comes back with delivery count 2, a rejected one never; the lag is 0 |
| `share-lock-timeout` | `share.record.lock.duration.ms` 15000 (a group config): a member that holds five records and goes quiet loses them when the lock runs out, and another member gets them at delivery count 2 |
| `share-delivery-limit` | `share.delivery.count.limit` 2: a record released at each delivery is archived after the second |
| `share-one-partition` | three members share one partition: at least two read some of 300 records, none is read twice |
| `share-read-committed` | `share.isolation.level` read_committed: an aborted transaction's records are never delivered |
| `share-admin` | list (type SHARE) and describe; a reset refused while a member is in (GroupNotEmpty); latest left the ten records unread; a reset to 0 while empty delivers them; offsets deleted; the group deleted |

## Streams groups (KIP-1071)

`interop/java/Streams.java` runs Apache Kafka Streams 4.4.0 itself with `group.protocol=streams`: a word count that re-keys
its words (a repartition topic) and counts them in a store (a changelog topic), and the streams-group Admin calls. Like
`Share.java` it is a program of its own, run by `run.sh -java` with the 4.4 client on plain connections; its classpath adds
`kafka-streams` (`bun java/fetch.ts streams`). The stores are in memory, so RocksDB is not needed. Every scenario passed
against a real Apache Kafka 4.4.0 as well (2026-11-18). By hand:
`cd interop && java -cp "$(bun java/fetch.ts streams)" java/Streams.java -broker 127.0.0.1:9092 [-only NAME]`.

| Scenario | What it does |
|---|---|
| `streams-wordcount` | counts words through a repartition topic and a changelog; the group is Stable with two subtopologies and six tasks; the internal topics were made by the broker with three partitions, the changelog compacted; the member's endpoint is described |
| `streams-scale` | `streams.num.standby.replicas` 1 (a group config); one, two, then three instances, each stable, with a standby of each stateful task; one closes (leaves), one dies (stays in the group) and is fenced when its 45 s session runs out; the survivor runs every task and the counts go on |
| `streams-restart` | the application stops, the group empties, more is produced, and a new instance picks the count up from its changelog |
| `streams-missing-source` | started before its source topic exists: the group is NotReady and nothing runs; once the topic is made the words are counted |
| `streams-admin` | listed by type STREAMS; described (process, client, the sticky assignor); offsets reset while empty, deleted, and the group deleted |

All seven passed against doze and against a real Apache Kafka 4.4.0 (KRaft, one combined node) on 2026-11-15. One difference is the
test's, not the broker's: Kafka applies a group config a moment after IncrementalAlterConfigs answers, so the scenarios that set one
wait until DescribeConfigs shows it before they start a member.
