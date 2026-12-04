# The Lab

The Lab rehearses failures before production has them: a slow broker, an error, a dropped connection, a member that
goes silent, a rebalance. You start a rehearsal in the console, use your app as usual, and watch what it does on the
Live page. Every rehearsal says what it stands for in production, what you will see, what a well-behaved client does,
and the client settings that decide it, with Kafka's defaults.

The Lab is a page of the [console](console.md), in the full build.

## Rules

A rule changes how the broker answers some requests until it ends:

| Kind | What it does |
|---|---|
| **Slow** | answers after a delay (1 ms to 60 s, with optional jitter) |
| **Fail** | answers, without asking the broker, with REQUEST_TIMED_OUT, NOT_LEADER_OR_FOLLOWER or UNKNOWN_TOPIC_OR_PARTITION |

Each rule picks the requests it applies to: by API, topic, partition, client id (`*` and `?` patterns) or group; and how
many of them: every one, 1 in 2 to 1 in 20, or a random 10, 50 or 90 %. It ends after 1 minute to 1 hour, or once it has
hit a set number of requests. A new rule that picks the same requests as one in force, with the same kind, replaces it.

## One-off actions

- **Drop** an app's connections now: once (only the connections open at that moment), or for 1 or 5 minutes.
- **Expire** a group member's session, as if it had gone silent.
- **Force a rebalance** of a group.
- **Compact now:** run the cleaner on one compacted partition.

## Recipes

Ready-made rehearsals to start from, each answering a question about your app: slow produce (800 ms), slow fetch
(2–3 s), a partition leader that moves (NOT_LEADER_OR_FOLLOWER, 1 in 5), request timeouts (1 in 10), a connection
dropped once, a connection that flaps for a minute, a member whose session expires, a forced rebalance, and compaction
run now.

## What it never does

- Nothing is saved: rules live in memory, and a restart clears them. **Stop all** ends every rule at once.
- Slow, Fail and Drop act at the protocol's edge and never change a record on disk.
- Logins and the console's own requests are never touched.
- At most 50 rules at once; every rule ends by itself.

## Turning it off

`--lab=false`. It is off when the console is off, and off by default when the console is served beyond loopback
(`--lab=true` turns it on there): anyone who can reach the console can inject faults.
