# Schema registry

The full build serves a schema registry beside the broker that speaks Confluent's Schema Registry API, so Confluent's
serializers and tools work against it unchanged. Point them at `http://127.0.0.1:8081`.

## Formats and rules

- **Formats:** Avro (also what a schema with no `schemaType` is), Protobuf, and JSON Schema.
- **Compatibility:** `NONE`, `BACKWARD` (the default), `BACKWARD_TRANSITIVE`, `FORWARD`, `FORWARD_TRANSITIVE`, `FULL`,
  `FULL_TRANSITIVE`; set globally or per subject.
- **Modes:** `READWRITE` (the default), `READONLY`, `READONLY_OVERRIDE`, `IMPORT`.
- Schemas can reference other schemas.

## Endpoints

| Path | |
|---|---|
| `GET /` | |
| `/subjects` | list; a subject's versions, a version's schema, metadata, `referencedby`; register; delete |
| `/schemas`, `/schemas/types`, `/schemas/ids/{id}` | a schema by id, and the subjects and versions that use it |
| `/compatibility/subjects/{subject}/versions[/{version}]` | test a schema against a subject |
| `/config`, `/config/{subject}` | read, set and delete the compatibility level |
| `/mode`, `/mode/{subject}` | read, set and delete the mode |
| `GET /contexts` | the default context only |

Paths it does not serve, such as Confluent's `/exporters`, answer 404.

## Where schemas live

In the broker's metadata database, not in a `_schemas` topic: they survive restarts, and
[`doze-kafka data erase`](data.md#giving-the-disk-back) removes them with everything else.

## In the console

The console reads the registry in the broker's process. A record whose key or value is in Confluent's wire format
(a magic byte and a schema id) is decoded on the Messages tab, with its subject, version and schema; producing to a
topic can encode the value with a subject's schema, `<topic>-value` suggested when it exists. The Schemas page lists
subjects, diffs versions and checks compatibility.

## Flags

| Flag | Default | |
|---|---|---|
| `--schema-registry BOOL` | `true` | |
| `--schema-registry-addr HOST:PORT` | `127.0.0.1:8081` | Confluent's port. If the default is busy the broker runs without a registry and says so |
| `--schema-registry-tls BOOL` | `true` | serve it over TLS with the broker's certificate, when it has one |

With SASL on, the registry asks for HTTP Basic authentication, checked against the users given at start
(`--sasl-user`, `--sasl-users-file`, `DOZE_KAFKA_SASL_USERS`); users made over the Kafka API cannot log in to it.
