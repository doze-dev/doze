# The console

The full build serves a web console beside the broker, in the same process: open
[http://127.0.0.1:9093](http://127.0.0.1:9093) while the broker runs. It asks the broker as a Kafka client would, but in
the same process rather than over the network, and it also reads what the broker keeps for itself, so it sees what no
client can: why a group rebalanced, what a producer was given, which log segment holds what, and every
request on the wire.

Kafka tells you what happened. The console tells you why.

## Pages

| Page | What it shows and does |
|---|---|
| **Home** | the broker at a glance, and what needs someone now: a transaction near its timeout, a partition offline, a disk running out of room |
| **Live** | every request on the wire as it happens: which client, which API, how long it took, what it answered |
| **Live tail** | the records written to one or more topics, as they arrive (up to 32 topics in one stream) |
| **Topics** | every topic, and a three-step page to create one |
| a topic | **Messages** (read from an offset or a time, search by key, produce one), **Log** (its segments, and what retention and the cleaner will do), **Config** (edit or reset each setting, with what it does), **Consumers**, **Producers** (the idempotent and transactional producers that wrote to it, and their transactions), **Schema**; and its partitions, from the command palette |
| **Groups** | every consumer, share and streams group; a group's **Members**, **Lag**, **Story** (its rebalances, newest first, and why each began) and **Wire** (its own requests) |
| **Schemas** | the [schema registry](schema-registry.md)'s subjects: versions, a diff between two, compatibility checks, registering |
| **Data** | what is using the disk, and giving it back |
| **Access** | ACLs (create, delete), users and their mechanisms, client quotas (set, remove), and how clients log in |
| **Lab** | [rehearse failures](lab.md) |
| **Settings** | the broker's flags and dynamic settings, editable where Kafka allows |

The command palette (⌘K or Ctrl-K) jumps to any page, topic or group, and to **Connect an app**: the snippets that point
a client in each language at this broker.

## Writing from the console

Every change goes through the broker as a Kafka client's would, answered in Kafka's words, and the ones that cannot be
undone ask first:

- **Topics:** create, produce a record (key, value, headers, acks; encoded with a schema when the topic has one), add
  partitions, delete records up to an offset, empty, delete; edit or reset a config.
- **Groups:** reset offsets (with a preview of where each partition moves), delete committed offsets, delete a group.
- **Access:** create and delete ACLs, set and remove client quotas.
- **Settings:** change a dynamic broker setting.

## Data

The Data page lists what uses the disk, largest first, and three actions: **Empty topic**, **Empty all topics** and
**Erase everything** (the last two ask you to type what they do). Emptying keeps the topics, their configs and committed
offsets; erasing deletes every topic, group, transactional id and schema, and keeps ACLs, users and settings. The same
actions work from the command line with the broker stopped: see [Data and durability](data.md#giving-the-disk-back).

## Live

The Live page keeps the last 2,000 requests (within 1 MiB), folding repeats into one row: heartbeats and fetches that
find nothing within ten minutes; produces, fetches, offset commits and fetches, metadata and the other everyday reads
within two seconds. A request that failed, or that a Lab rule touched, is never folded. It keeps a short summary of each request and its answer, never record
contents, config values, passwords, SASL tokens or SCRAM salts.

## Reaching it

| Flag | Default | |
|---|---|---|
| `--console BOOL` | `true` | |
| `--console-addr HOST:PORT` | `127.0.0.1:9093` | it does not follow `--listen`: give it for a second broker on the same machine. If the default is busy the broker runs without a console and says so |
| `--console-prefix PATH` | `/` | for a proxy that forwards a path as it is |
| `--console-allow-host HOST` | none | host names it answers to besides `localhost` and IP addresses (repeatable or comma separated; `*` turns the check off) |
| `--console-unprotected` | off | serve it beyond loopback in front of a protected broker |

The console has no login and acts as a super user. Read [Security](security.md#the-console) before serving it beyond
this machine.
