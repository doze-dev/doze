# Protocol 2: how doze talks to a module

Status: built 2026-11-12 (step 1 of PLAN.md): `crates/doze-module-proto`, 16 tests and a fuzzed frame decoder (1.8 M runs, no crash). Owner: "if the golang one had limitations, you can make it better".
Evidence: the three audits of 2026-11-12 (what the Go core calls, the SDK, the modules), S0 and W0 (transport numbers on
five targets). Encoding (minicbor, numbered fields) and transport (`doze-os::channel`) are settled; this note is about
what goes over them.

## What was wrong with protocol 1, and what protocol 2 does instead

| # | protocol 1 (go-plugin + gRPC + gob) | protocol 2 |
|---|---|---|
| 1 | **Lockstep versions.** The core selects only modules whose `protocol` equals its own; any change to the contract is a flag day for every published module | **Ranges.** `hello` carries the major the side speaks and the minor it knows. Same major is required; within it, fields and calls are added, never changed or removed, and old builds ignore what they do not know (minicbor rules proven in S0). The registry index records the major and the minimum minor a module needs |
| 2 | **Static facts asked per call.** `Type`, `Capabilities`, `DescribeConsole`, `Actions` are RPCs; `BackendSocket` is called on every status and boot | **One manifest in `hello`**: type, category, versions and the exactness rule, default port, boot budget, backend address template, supervised or lazy, versionless, schema, example, console layout, admin actions, capabilities. Cached per module version |
| 3 | **Capabilities are strings** re-mapped to Go interfaces; an accident of the adapter makes Console unreachable without Admin; Inventory and Prune ride on Converger | **A typed capability set** derived from the traits the module implements, each independent |
| 4 | **Config is shipped as source.** The whole file goes to the module, which re-parses it with its own HCL and cty, re-evaluates variables (no functions), and returns an opaque gob blob the core stores and sends back on every call | **Schema-declared, core-evaluated config** (PLAN.md D1): the core sends a typed `Value` tree with source spans; modules never link HCL. Nothing opaque crosses the wire |
| 5 | **Errors are strings**, except decode diagnostics smuggled as a gRPC status detail | **Structured errors on every call**: kind (invalid, unsupported, not found, unavailable, timed out, cancelled, internal), message, diagnostics pointing at value paths, retryable |
| 6 | **Callbacks need a second server.** The host's `Fetcher` is served over go-plugin's broker on a separate connection, valid only during `Resolve`; an old host gets a special "upgrade doze" stub | **Callbacks ride the same connection**, scoped to the call that may make them: a module call to `fetch.*` names the host call it serves, and the host refuses it once that call has ended |
| 7 | **Client hand-off is a side channel**: a second unix socket, a JSON header, then a line protocol (`boot`, `handled`, `splice`, `backend`, `bootfail`) | **The handle travels on the control channel** (SCM_RIGHTS / WSADuplicateSocketW, `doze-os`), and boot, acquire and release are ordinary calls |
| 8 | **Logs are scraped**: hclog JSON on stderr, and the host must drain go-plugin's stdio stream or the module blocks (spike: 4,000 lines) | **Log frames**: level, message, fields, the instance they concern; rate-limited by the module SDK. stderr is only for a crash |
| 9 | **No deadlines.** A hung `Resolve` or `Converge` hangs the wake | **Every call carries a deadline**; the host enforces it and sends `cancel`; the module sees cancellation as a future that resolves |
| 10 | Streams (`Tail`) rely on gRPC's window; the host gets rows as fast as the module makes them | **Credit-based streams**: the host grants N items, the module waits for more credit. A slow console never grows memory |
| 11 | **The module cannot speak first.** It can only answer | **Module events** (opt-in): an instance's health changed, it needs a restart, a long call's progress (e.g. "downloading postgres 17, 40 %") for the CLI and the app |
| 12 | **Shutdown is a kill** (go-plugin `Kill`), and a killed host leaves modules running (spike) | **`shutdown{deadline}`**, then the channel closes; a module also exits on its own when the channel ends (host death: 1 to 3 ms, S0/W0) |
| 13 | **One warm process per type for the daemon's life**, 8 to 15 MB each in Go | Rust modules idle at 1 to 6 MB and start in 0.1 to 4 ms (S0, W0), so the host may stop an idle module and start it on demand |
| 14 | AutoMTLS ceremony available, never used, P-521 only (plugin spike) | None: an OS channel only the two processes hold; on Windows the host verifies the client's pid |
| 15 | `Object.Hash` is SHA-256 of a Go struct's JSON: language- and field-order-dependent | Hash over canonical CBOR of the object's declared fields, defined in the protocol, so a Rust module and a future one agree |
| 16 | Modules power their own blocks in the app (`Extend` after the overview's cards, `Front`, table/stat/detail/stream/actions/note/chart blocks) and name their listeners (routes `@`, `label`, `prefix-@`); core guessed aws's extra variables from an `AWS_ENDPOINT_URL` prefix | **Kept whole, one gap closed**: `ConsoleSpec` carries `front`, `extend` and the Go layout node with its kind as a string (an older app draws a placeholder for a kind it does not know); the route and listener rules are ported with the Go test cases (`network.rs`), checked by the SDK on the module's answer and available to the core; `Connection.env` lets a module name every variable a client needs, so the core's aws guess goes away |

## Frame

`[len u32][id u32][kind u8][flags u8][method u16][body][handle trailer]`, little-endian, body ≤ 16 MiB (a bigger
one is refused before it is read). Kinds: `call`, `reply`, `error`, `item`, `end`, `cancel`, `credit`, `event`, `log`.
Flag bit 0: a handle rides with the frame. The decoder is sans-IO (bytes in, frames out) and fuzzed.

## Calls

| call | direction | notes |
|---|---|---|
| `hello` | module → host, first frame | versions, manifest; the host answers with its versions and the module's limits (max concurrent calls, log rate) |
| `decode`, `network`, `connection`, `attributes`, `backend_url` | host → module | pure functions of the instance; cacheable by the host |
| `resolve` | host → module | may call `fetch.resolve_major` and `fetch.ensure` while it runs |
| `provision`, `plan`, `template.ensure`, `template.clone` | host → module | A plan's `Process` may say how long it gets to exit once asked (`stop_grace_ms`, minor 3): a data store that writes its data on the way out declares more than the host's 8 s (valkey, kvrocks, postgres, mariadb and ferret's PostgreSQL declare 30 s). The host holds it to 120 s; a hurried stop gives its own 2 s whatever is declared; a module without the field, or an older host, gets 8 s. With `StopHow::Interrupt` the grace past 8 s goes to SIGINT (all but SIGQUIT's 3 s) |
| `converge`, `objects`, `prune` | host → module | separate capabilities |
| `restart_policy`, `health` | host → module | supervised modules |
| `resources`, `run_action` | host → module | admin |
| `tail` | host → module, stream | credit-based |
| `migrate` (minor 1, capability `MIGRATE`) | host → module | the instance's data moved to the version its block declares, with the instance stopped by the host; may call `fetch.resolve_major` and `fetch.ensure` while it runs (the old major's build). Postgres: Go's dump with the old server, the set-aside, and the restore into a fresh cluster (`doze-module-postgres/src/migrate.rs`), proven 16 → 17 on 2026-11-15 under a private DOZE_HOME with a local signed registry and the D1 daemon |
| `value`, `children` (minor 2, capabilities `VALUE`, `TREE`) | host → module | the console's value viewer and tree (`msg/blocks.rs`; proposal console-blocks-2026-11-24). A value comes in parts of at most 1 MiB with its true size; its key–value pairs come with the first part only; a tree folder's children come a page at a time (at most `CHILDREN_PAGE`, 500, nodes: the SDK cuts a longer page and continues it with a cursor of its own), filtered by the module, and a leaf opens in the value viewer. A form's refusal of one field is an `Invalid` error with `Error::field` set, its message said once; `RunAction::form` says the caller knows forms, so a form left blank is told which field is required rather than to update. The other three blocks are declarations on 2.0 types, so an older host shows what it always did: an `Action`'s typed `fields` (with `RunAction::values`; the SDK refuses a form with required fields that arrives with no values: "This action needs a newer doze app."), a `series` node (`Node::keys`, `Node::by`; a following column of role `of` is a line's limit), and resources of kind `check` (status `ok`/`warn`/`bad`, info `detail` and `fix`; only `bad` ones also show on the map and in Needs you). Node kinds stay strings: an older app draws a placeholder for one it does not know |
| `Instance.containers` (minor 4, capability `CONTAINERS`) | host → module, in every instance | No call: a module that wants a container engine sets the bit (SDK: `serve(m).containers()`), and the host fills `containers` (`msg/instance.rs`, field 11) in every instance once it has found its built-in engine, the first time an instance of that module starts (never when the stack starts): `socket` (the engine's Docker API socket), `api` (`"docker"`), `host_name` (the instance's `.doze` name, else `host.docker.internal`) and `owner`, the value of the label `dev.doze.owner` each container it starts carries (`<module>/<instance>.<stack>`, unique on the machine). With no engine (uninstalled on purpose, not installed, not answering, Windows) the field is empty, the daemon's log says why once, and the module finds an engine itself; an older host never sends it and an older module never sets the bit (`tests/compat_containers.rs`). The host stops the containers carrying the owner's label when the instance stops (sleeps or is given up on, is removed, or the daemon ends) and removes them, with their anonymous volumes, when its data is removed (`doze reset`, a remove with its data); through the engine's API, by that label only, and on the built-in engine only. A socket the user gives in the module's own block wins: the module uses it, and the host touches nothing on that engine. Host: `doze-engine` `modules/containers.rs` (the `ContainerHost` seam), `doze-daemon` `container/for_modules.rs` (the built-in engine over `doze-containers-client`) |
| `Listener.transport`, `Listener.hands_back` (minor 5) | module → host, in `network` | No call. `transport` is `Tcp` (the default, and what an older module means), `Udp` or `Both` (one port number, both protocols: a DNS server); two listeners may share a port number only when their transports do not overlap, and a UDP listener has no http and so no routes (`network::validate`). The grant is unchanged: `host:port` for either. An older host reads every listener as TCP and serves it so, so a module that needs UDP checks the agreed minor (`Version::has(5)`) and says it needs a newer doze otherwise. `hands_back` says clients are handed this listener's address and dial it again themselves (a Kafka-compatible broker's advertised listener): with names off that address is 127.0.0.1, and the host warns when a stack's container reads such an instance (`container_vm::warnings_on`). Older sides ignore both (`tests/compat_udp.rs`). docs/port/names/reachability.md, "UDP, end to end" |
| `Process.notify`, `msg/health.rs` (minor 6) | instance process → host, on its own channel | No call. A plan process with `notify` (field 10) is started with a doze-os channel of its own, as a module process is (its stdin on Unix; on Windows a named pipe named in `DOZE_MODULE_PIPE`, stdin null): `doze_os::channel::attach` before the engine spawns its tree. Whenever what is wrong with the instance changes, the process writes the whole set, a `Report` of `Condition`s (`id`, `level` `warn` or `bad`, `title`, `detail`, `fix`: a module action or `Restart`, `doc`), as one frame of kind `Event`; an empty report is nothing wrong. The host reads it on a task parked on the channel (no timer), records the latest within 250 ms of a change, keeps at most 16 conditions (ids `[a-z0-9_.]{1,48}`, title 120 and detail 400 characters; the daemon log says once what it cut), and only for the unit running now. Conditions are not a state and never restart, wake, hold or put to sleep; they go when the process does. The daemon carries them as `InstanceView.checks` and journals each raise and clear (`health`, `bad: <title>`, `warn: <title>`, `cleared: <title>`). An older host ignores `notify` and gives a null stdin (the SDK's reporter then does nothing); an older module never sets it (`tests/compat_health.rs`). This supersedes `Event::Health`, which nothing sends and which stays decodable until the next major; the `health` call keeps its `Unit` answer (a pull for engines that cannot report, postgres first, comes later). Host: `doze-engine` `health.rs`, `lifecycle_health.rs`, `machine_health.rs`; SDK: `doze_module::health::Reporter` |
| `wire.accept` | host → module, with a handle | the module may call `wire.boot`, `wire.acquire`, `wire.release` while it runs. The host keeps the counts: a second release, or one without an acquire, is refused, and what the module still holds when the call ends (however it ends: answered, failed, the module gone) is given back. The module is busy while a hand-off runs |
| `shutdown` | host → module | |
| `event`, `log` | module → host, one-way | |

## Done when (step 1)

The `doze-module-proto` crate: frame codec (fuzzed), all messages with their field numbers frozen in one place, version
negotiation, credit accounting, and the async peer on `doze-os::channel`; tests: a compatibility test in which a
"2.0" and a "2.1" build talk in both directions, deadlines and cancellation, credit back-pressure, callbacks scoped to
their call; green on five targets.

## Found while building it (keep)

- **`#[cbor(index_only)]` enums break evolution.** An unknown variant of an `index_only` enum fails to decode even inside
  `Option` (EndOfInput); only the default one-item-array form reads as `None`. S0 had proven the rule for the default
  form only. `tests/compat.rs` caught it; no enum in the protocol uses `index_only`.
- **A handler that keeps only `call.cancel` drops the responder at once** (edition 2021+ closures and async blocks
  capture fields precisely), and the peer then answers "dropped without an answer" for it. That safeguard is the
  point, but the SDK should hand handlers a context that keeps the call alive.
- **A cancelled stream is cut; a cancelled unary call is not.** When the receiver gives a stream up (it drops it, the
  deadline passes, the connection ends) the peer drops the handler's future at its next wait and `Responder::item`
  answers `Cancelled`, so a handler waiting on its own source with nothing to send lets that source go. No answer
  is sent for it: nobody is waiting. A unary handler is left to finish, because it may be half-way through a change
  (a migration, a provision); it reads `cancel` itself if it can stop early.
- An unknown capability bit from a newer module is kept, not refused; an unknown callback is refused with a structured
  `Unsupported` and the channel stays usable (`tests/compat.rs`).
- **A handle must not travel alone** (2026-11-15, PR #42's flaky cancel test). macOS's collector of descriptors in
  flight (`unp_gc`, run on any Unix-socket close while descriptors are in flight) can count a socket unreachable in
  the moment the receiver's `recvmsg` has taken the message off the channel but not yet installed the descriptor, and
  `sorflush`es it (the window is read from XNU's `uipc_usrreq.c`; the rates are measured). The module holds the
  right connection, but its first read returns 0 and the client's bytes are gone. About 1 in 60 hand-overs under
  churn, none once the sender keeps a copy. The peer keeps one (`Passable::hold`) until the module answers the call
  or makes a callback inside it; `tests/handoff.rs`. The cost: one descriptor in the host per handed-over connection
  until then, and for a module that makes no callback the client sees the connection end only once the module has
  answered (one hop after the module drops it). A cancelled call keeps the copy until its answer: the frame may
  still be on its way.
