# Data and durability

## What is on disk

Everything lives in the data directory (`--data-dir`, default `./data`):

| Path | What it holds |
|---|---|
| `meta.redb` | the metadata: topics and their configs, committed offsets, groups, transactions, producer state, ACLs, users, quotas, delegation tokens and the schema registry's subjects |
| `<topic>-<partition>/` | one directory per partition |
| `<topic>-<partition>/<offset>.log` | a segment of records, named for its first offset (20 digits) |
| `<topic>-<partition>/<offset>.index` | that segment's sparse index |
| `<topic>-<partition>/log-start`, `transactional`, `cleaner-checkpoint` | where the log starts after DeleteRecords, its transaction markers, and how far the cleaner got, when there are any |
| `lock` | held while a broker uses the directory; a second broker on it refuses to start |
| `clean-shutdown` | written as the last act of a clean stop, removed as the first act of the next start |

Unlike Apache Kafka, committed offsets, transactions and schemas are not kept in internal topics
(`__consumer_offsets`, `__transaction_state`, `_schemas`): they are in `meta.redb`, so there are no internal topics to
list, empty or protect. The broker keeps `meta.redb` readable by its owner only, and warns if it cannot.

## When a write is answered

| `acks` | Answered |
|---|---|
| `0` | never (a refused write closes the connection, so the client notices) |
| `1` | once the batch is written |
| `all` (`-1`) | once the batch is written, as a single Apache Kafka broker answers it; with `--fsync-on-ack`, once it is flushed to disk |

Written data is flushed to disk on a timer, `--fsync-interval` (500 ms by default; `0` flushes at once).

So:

- **The broker crashes or is killed:** nothing it acknowledged is lost. The operating system still has every write.
- **The machine loses power or crashes:** up to `--fsync-interval` of acknowledged writes can be lost, unless
  `--fsync-on-ack` is on.

On macOS a flush is `fsync(2)`, which keeps a write through a crash of the broker or of macOS; it does not also empty the
drive's own write cache (`F_FULLFSYNC`), which would stall every program on the machine once per flush. On Windows the
data directory itself is flushed too, so a file made, renamed or removed stays so after a power cut.

A flush that fails is not retried: that partition goes offline, and answers with an error until the broker restarts.

## Starting again

A clean stop (Ctrl-C, SIGTERM, or doze stopping it) flushes and closes every partition and leaves the `clean-shutdown`
marker, which vouches for the partitions it closed. The next start trusts those as they are and reads only the end of
each active segment.

After a crash there is no marker, and every partition is checked when it is first opened: its active segment is read
through, every batch's checksum checked, and the log cut at the first batch that is not whole. A write the broker never
acknowledged can be cut; one it acknowledged is never lost to a crash of the broker. The index is rebuilt to agree with
the log.

Partitions open on first use, and at most `--max-open-partitions` (512) stay open at once, so a broker with thousands of
partitions starts in milliseconds and holds few files open.

## Retention and compaction

- **Retention** deletes a partition's oldest whole segments once the partition is over its size limit
  (`retention.bytes`) or a segment is older than its age limit (`retention.ms`). Each topic can set both; the broker's
  defaults are `--retention-bytes` and `--retention-ms`, both unbounded. Retention is applied every
  `--log-retention-check-interval` (5 minutes). When the active segment itself is due, a new one is started first.
- **Compaction** keeps the latest record of each key in topics whose `cleanup.policy` includes `compact`, looked at every
  `--log-cleaner-interval` (15 s). `--log-cleaner-enable=false` turns it off.
- **Committed offsets** of a group with no members are dropped after `--offsets-retention` (7 days).

## Giving the disk back

From the [console's Data page](console.md#data), or with the broker stopped:

```sh
doze-kafka data                                  # what is using the disk (works while the broker runs)
doze-kafka data empty --topic orders             # remove every record of one topic, and free the disk now
doze-kafka data empty --all-topics --yes         # the same for every topic
doze-kafka data erase --everything --yes         # delete every topic, group, transactional id and schema
```

- **Empty** keeps the topics, their partitions, configs and committed offsets; each partition carries on from where it
  ended.
- **Erase** leaves the broker as new, but keeps its ACLs, users and settings.
- Without `--yes`, `--all-topics` and `--everything` only say what they would do, and exit 1.
- `empty` and `erase` need the broker stopped: they take the data directory's lock.

Exit codes: `0` done, `1` refused or failed, `2` a command line that does not parse.
