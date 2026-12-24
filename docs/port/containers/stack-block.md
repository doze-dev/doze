# The `container` block: containers in a stack (track S1)

Status: **accepted** (coordinator, 2026-12-08); the names approved by the owner the same day, with `host_port` added
(all of the block's words live in `doze_config::container::words`, so a rename is one line each). Sources: briefs/containers-build.md (S1, container
names), doze-containers INTEGRATION-PLAN §3 (M2) and INTEGRATION-MAP §3.1-3.2, storyboard app1 board 6, app2 boards
10-11, edit boards 2-6.

## 1. The block

```hcl
container "search" {
  image   = "getmeili/meilisearch:v1.11"   # required: a reference or a digest
  port    = 7700                           # the container's port; doze fronts it as search.market.doze:7700
  sleep   = "5m"                           # or "never"; unset: the stack's idle time (a port) / stays on (no port)
  env     = { MEILI_ENV = "development", DATABASE_URL = module.db.url }
  command = ["meilisearch", "--no-analytics"]   # optional: replaces the image's CMD
  ready   = http("/health")                # optional: default tcp on `port`
  volume "data" { path = "/meili_data" }   # an engine volume, kept by `doze down`, removed by `doze reset`
  mount { source = "./seed", path = "/seed", read_only = true }   # a project folder (relative to the file)
  after   = [module.db]                    # as a service's: after, enabled, count, for_each
}

app "catalog" {
  run = ".doze/bin/catalog"
  env = { SEARCH_URL = "http://${container.search.address}" }
}
```

| Attribute | Type | Meaning |
|---|---|---|
| `image` | string, required | pulled on `doze up` if missing |
| `port` | number | the container's own port (the one the image listens on); doze fronts it on the host at the same number; none: nothing fronted |
| `host_port` | number | where doze fronts it on the host instead (names off, or a number that is taken or below 1024); needs `port` |
| `sleep` | `"never"` / duration | as every block (`model::Sleep`); the stack daemon owns it (§3) |
| `env`, `env_file` | map / path | as an app's; references are rendered as the container sees them (§4) |
| `command`, `entrypoint` | list of strings | replace the image's; no shell |
| `ready` | `tcp()` / `http()` / `exec()` | the probe functions apps use; `exec` runs inside the container |
| `volume "<name>" { path }` | nested block | engine volume `<stack>-<block>-<name>`, labelled with the stack |
| `mount { source, path, read_only }` | nested block | a folder of the project (engine share roots: `/Users`, `/Volumes`, `/tmp`, `/var/folders`) |
| `ready_timeout` | duration | as an app's |
| `platform`, `user`, `workdir` | string | `linux/amd64` or `linux/arm64`; the user; an absolute folder inside it |
| `init` | bool, default **true** | the engine's small init as its first process, so a stop (every sleep) ends it cleanly; a program run as PID 1 otherwise ignores SIGTERM and is killed after the grace (busybox httpd: "killed (137)" after 10 s) |
| `trust_doze_ca` | bool, default **true** | the doze root in the container's store and `SSL_CERT_FILE`, `NODE_EXTRA_CA_CERTS`, `REQUESTS_CA_BUNDLE` (engine label `dev.doze.ca=true`, `RunPlan::trusting`) |

References out: `container.<n>.address`, `.host`, `.port`, `.url` (`http://address`), as an app's: the host side
(`host_port` when set). Names are unique
across kinds, as today. `override` files may set `port`, `enabled` and `sleep`, as on every block (not `image`: the
override rule's words are Go's and name the same four arguments for every kind). Refused with their own words: `run`,
`dir`, `domains`, `cert`, `key`, `depends_on` ("is now `after`", as a service's).

## 2. How it maps to the engine

One engine per machine, owned by the engine (the VM, its sleep, its activation). The stack daemon is a client over
`doze-containers-client`; core never links the engine.

- `doze up`: the daemon connects (`connect_run`, client name `doze <stack>`), pulls the image if `image.list` lacks
  it, removes a stale container whose spec fingerprint label differs, and `container.create`s
  `<stack>-<name>` (what `docker ps` shows) with `stack = <stack>`, `Sleep::Never`, labels `dev.doze.stack`,
  `dev.doze.block`, `dev.doze.spec` (fingerprint), `dev.doze.ca`, and its port published on `127.0.0.1:<private>`
  (picked once at create, read back from the view after). `doze up` then wakes it as it wakes every block it starts
  (the CLI's rule, the same for apps), and it sleeps after its idle time.
- Wake: a `Planner` (`ContainerPlanner`) whose plan is one process, `doze __container <socket> <id>`: it
  `container.start`s (which also wakes one asleep), follows `container.logs` into the stack's log for that instance,
  and on the engine's stop signal calls `container.sleep` and exits 0; an engine older than that op gets
  `container.stop` (grace 10 s). When the container ends by itself it exits with the container's code. The engine's
  machine (readiness, restart, reaper, journal, "why awake") applies unchanged, because to it this is a process.
- Sleep: the reaper stops that process, which puts the container to sleep in the engine (2026-12-09, the owner: a
  stack's container must not vanish from the Containers lists when it sleeps). It reads `asleep` in every list
  (`running` with `dev.doze.state=sleeping` to Docker clients) and keeps its ports; the next start wakes it. With no
  container running the engine sleeps its VM on its own warm window. A container whose instance is taken out of the
  run (`off`, a disabled block) is stopped instead, and so is every one left up at the stack daemon's end
  (`container/settle.rs` has the table).
- The daemon's picture is held to the engine's (`container/truth.rs` has the tables). The daemon owns a stack
  container's wake and sleep, but the engine can change it on its own: a connection to the published private port
  wakes a sleeper (the engine keeps listening while it sleeps, `Sleep::Never` notwithstanding), another client may
  start it, an engine restart keeps the VM's containers running while `doze __container` lost its connection, and a
  process killed outright puts nothing to sleep. Each left the instance `reaped` while the engine ran the container,
  and the stack's `sleep` then did nothing (post-mail, 2026-12-12). So the daemon follows the engine's `events` for its
  containers (dialling only while the engine's daemon runs, never starting it) and looks at each one when it
  connects: one awake behind an instance that is not running is adopted (woken in the stack: its process attaches,
  the start is `unchanged`, and it sleeps after the stack's idle time), or put to sleep there when it cannot be; one
  asleep behind a running instance stops the instance; one up while its block is off is stopped. `sleep` and `off`
  of a container block are checked in the engine afterwards and fail, saying so, when it is still awake; `doze
  containers sleep|stop` and the app read the engine again after the routed verb too (DZ0715), so an older daemon's
  wrong "done" is never shown as done. `doze __container` waits up to 120 s for an engine that went away to come back
  before it gives up on its container.
- One state (2026-12-13, the owner's "multiple commands, multiple states"): a container block's awake or asleep is the
  engine's phase, and the daemon keeps none of its own. It keeps only intent (off, the sleep rule, a wake under way).
  What it says of the block (`state`, and the additive `container` field: `awake`, `asleep`, `stopped`, `gone`,
  `unknown`) is the phase it follows (`truth::shown`): unknown while the engine runs and it is not connected, asleep
  while no engine runs (nothing of it runs). So `doze status`, the app's stack page and its switch say what `doze
  containers`, the Containers page and `dzc` say. Every decision reads that phase: a verb aligns the instance on a
  fresh look first, a connection at the front on the phase last heard, a sleep or an off on the engine's answer after
  it. A stop from outside (`docker stop`: the engine's `stopped_by`) is a stop, not a crash: `doze __container` waits,
  and the follower stops the instance cleanly. Off is intent: the daemon is its only owner, and the app lays it over
  the engine's phase (`Hub::stack_off`), never keeping a copy of either. A daemon from before this says no
  `container` for its blocks: the app and `doze containers` name it as the cause (DZ0715: bring the stack down and
  up). The app's Shell wakes a stack's asleep container through its stack and only then sends the exec; a container
  that goes to sleep under a shell ends it.
- `doze down`: stops (the daemon's end); the container and its volumes stay.
- `doze reset <n>` asks, then removes the container and the volumes the block owns, and the next wake makes them new.
  Owned is proven by labels, never by a name (doze labels each volume it makes with the stack and the block;
  `container/reset.rs` holds the table, tested row by row):
  - removed: the block's container; a volume labelled with this stack and this block (one made before volumes said
    their block carries the stack alone, and goes unless another block of the stack spells the same name); an unnamed
    volume of the container (an image's `VOLUME`) no other container mounts;
  - removed too, and said with why ("doze.hcl no longer names it"): a volume with both labels the block has stopped
    naming. It is the block's data, and would come back with its old rows when the name did;
  - left, and said with why: a `mount` (a folder of this machine), a volume not made by doze, another stack's or
    another block's, an unnamed one another container mounts, and one named like the block's that carries the stack
    alone and that doze.hcl names nowhere (its name is no proof);
  - refused before anything stops: a container of its name this block did not make, its volume mounted by another
    container, no engine to ask, or a `.doze/state.json` that does not read (it says which tasks have to run again).
    The answer names what is in the way.
  - refused too while another project folder gives the same `stack` name and has a container of this name: the engine's
    names and labels say no folder, so the two share the container and its volumes, and one's reset would delete the
    other's data. The answer names the other folder, and the way out is a `stack` of its own for one of them; `-y` does
    not pass it. The other folder is found in the records doze keeps of the projects it started
    (`<home>/projects/*/project.json`), so one never started through the CLI or the app, or started under another
    doze home, may not be known, and is not named. A record whose doze.hcl is gone counts for nothing: a folder that
    was moved or renamed keeps what it made.
- The dry run, the question (the CLI's and the app's) and the line after name each volume and folder, from one rule:
  the `resetplan` op, which wakes and changes nothing, or doze.hcl and the engine while no daemon runs. A daemon
  without `resetplan` is an older doze whose reset leaves the volumes: it is not asked to reset a container.
- The names listed go with the reset (`agreed`; `-y` sends those of the plan it has just read). A request with no list
  is an older client's, which showed a person none: refused for a container, with the words to update doze.
- What was made and never ran is no one's data, and needs no yes: the block's container while the engine says it never
  started, its unnamed volumes, and the volumes this daemon made for it. `doze reset` with the stack down needs this:
  the plan is made with no daemon, and the daemon it starts makes the container before the reset reaches it. A volume
  that was there before that daemon is asked about, whatever container mounts it now.
- The daemon looks again once the block is stopped, and when it would delete anything else that is not in the list it
  deletes nothing, says what it is, and asks to be asked again. An unnamed volume is known by its container, and doze
  makes that again by itself when the block changes: one agreed to still goes, and is in the next list when the reset
  was refused.
- A reset cut short (the daemon killed, the engine gone, a volume that will not go) leaves the note
  `.doze/<n>.resetting`, as a module's does, beside the record of which tasks ran: a project folder that is moved takes
  both. It says what is still to be deleted and nothing else: the folder or not, the containers and volumes by name, and
  the stack names they were made under. The module doc of `doze-daemon/src/reset_note.rs` holds the table of where a
  daemon can die, what is on disk then and what the next start does; `container/reset_steps_tests.rs` is that table as
  a test. What the note names is judged by the labels of the stack names it holds, so a stack renamed meanwhile still
  finishes its reset; once another project has the old name, those things are left and said. While the note is there the
  block is off and nothing starts on what is left. The next daemon finishes it before its fronts open, deleting nothing
  the note does not name (that is what was agreed to), or says what is in the way. It says so as it goes, and the
  rest of the stack waits 30 s for it at most: after that the block stays off, and its name held, until the deleting
  ends. The engine may say nothing to one request for 60 s (one that never answers fails the reset, it does not hold
  it). `doze reset <n>` again does the same. Gone is said only after the engine no longer lists the volumes.
- Tasks that need the block, directly or through another task (never through an app), ran against the old data: each
  runs again when something that needs it next starts, `db's data is new` its reason (a `manual` one still only when
  asked for). One still running is stopped first, while the block still answers. What is awake and needs one of them
  goes on without it: the question and the line after name it, with the `doze restart` that runs the task. When
  anything the block writes to is left (a `mount` that is not `read_only`, a volume that is not its own), its old
  data may be there: it is not said to start empty, no task runs again by itself, and `doze task <name>` is named
  for those that ran. A module's reset does none of this.
- A block that has become a module or an app while a reset of it was owed: its folder is finished with and it may
  start, and its container's volumes are said to be left, by name. The note keeps them, and they go when it is a
  container again.
- A reset that failed leaves the block off, and the one that then succeeds puts it back as it was before the first. The
  daemon remembers which that was, in memory: off is of one run of a daemon.
- No engine: the container's start fails with doze-containers-view's `engine_down` words and fix (one home); modules
  and apps come up as usual. `doze up` exits 10 only when the person named the container.

Why a small process and not a new engine kind: `doze-engine` supervises pids (`supervise::Handle`, `Unit.pids`); a
pid-less kind touches the machine, reaper, stop and restart paths (est. +4-6 days and the riskiest code). The cost is
one `doze` process per awake container; measured in PR 2 (phys footprint and idle wakeups), and if it is not small
the in-daemon kind replaces it behind the same `Planner`. **Measured** (2026-12-08, release, real engine): 2,288 KB
phys footprint and 0 idle wakeups over 60 s, 64 KB over the 2,224 KB floor of any `doze` process; no async runtime
(signal-hook writes to a socket pair). Accepted by the coordinator; the in-daemon kind is a later weight item
(docs/port/weight/).

## 3. Sleep chain across kinds

A container is an ordinary `Service` in the engine's graph, so `depends_on` / references give `Need`s both ways:
an app needing `container.search` wakes it (and the engine's VM) first; a container needing `module.db` wakes the
database first; "sleep catalog's needs" puts to sleep a container only a sleeping app used. The engine is told
`Sleep::Never` so two owners never fight; it keeps sleeping plain `docker run` containers by its own rule.

## 4. Names and addresses

- From the host: the front door fronts `port` like an app's, so with `defaults { names = true }` the container is
  `search.market.doze:7700` (its own address, the stack's certificate), otherwise `127.0.0.1:7700`. This is the
  stack's claim path (`doze-bind`, `names.rs`, `front.rs`), the one every instance uses; nothing new in doze-names.
- Every connection goes through the front door (wakes, counts as a holder), so there is no per-stack network:
  container-to-container traffic also goes by the `.doze` name or the host port.
- Every surface shows a stack container's name first (`search.market.doze`), with copy and open, as for any instance;
  with names off the same words fall back to `127.0.0.1:<host_port or port>` (owner, 2026-12-08).
- From inside a container (X1): a reference renders as the container reaches it: each loopback host (`127.0.0.1`,
  `[::1]`, `localhost`) becomes `host.docker.internal`, the engine's name for this machine; a `.doze` name stays as
  it is (`doze_config::container_vm`).
  - Measured on a real engine with names off (2026-12-08, engine 0.1.0): a container reading `app.api.url` got
    `http://host.docker.internal:47781` and was refused: the engine's `host.docker.internal` was the VM's router
    (192.168.64.1), and doze's front door listens on 127.0.0.1. Since engine 0.1.1 (doze-containers decision 0022,
    9 Dec; pinned today: 0.1.4) the engine carries TCP to `host.docker.internal` on to this machine's loopback when
    nothing answers on the router's address, as Docker Desktop and OrbStack do; its Mac run reached a server on
    127.0.0.1 by `host.docker.internal` from the default bridge and a user network. So on a Mac `doze lint` and
    `doze up` no longer warn (`container_vm::warnings_on`, 2026-12-12). The reachability suite's R-2.2 runs it
    against a stack. It does not carry UDP (reachability.md, row 2.15).
  - On Linux the engine runs containers directly: `host.docker.internal` is the bridge's gateway, and with names on
    a `.doze` name is a 127.0.x.y address, which in a container is its own. Neither reaches doze, so there `doze lint`
    and `doze up` say it whatever the names (reachability.md, rows 9.3, 9.4). Never a second listener of doze's on
    the engine's network.
  - With names on, the owner's names-e2e-darwin.sh run showed a container reaching a stack's `.doze` name; a
    throwaway home cannot (the resolver and netd are the machine's).
  - The sleep chain across kinds, on the same engine: an app reading a container's address holds it awake ("held by
    caller"), a container reading an app's holds the app ("held by client"), and `doze up` wakes them in order.
- The engine also names any published container `<name>.containers.doze`. For a stack's container that is a second,
  wrong name: a small doze-containers PR beside PR 3 gives no `containers.doze` name to a container labelled
  `dev.doze.stack` (until then harmless).

A second fronted port (MinIO's 9000 and 9001) is the likely next addition, not built: a nested
`listener "console" { port = 9001 }` beside `port`, which becomes a doze-bind extra listener with its route name
(`console.search.market.doze`), the shape a module's extra listeners already have. The model keeps `port` as the
main one, so the addition is a list beside it, not a change to it.

## 5. What people see

- `doze status`: container rows in the stack's table with the image in the "what" column; `logs`, `why`, `wake`,
  `sleep`, `pin`, `url`, `open` take a container's name. Control protocol: `kind = "container"` (additive, protocol
  stays 2).
- The app (doze-desk): the stack page's Containers group ("any image · run by the containers engine"), the tile as
  built (mark, state and reason, image, memory, `search.market.doze`); Home's "Made of" counts containers; the
  Containers tab lists the stack's group (already grouped by stack from the engine's view).

## 6. Oracle and compatibility

Go's loader had no container block: it refused `container "x" {}` with "a module block starts with `module`". No
oracle source holds one, so the oracle run is unchanged; the block is difference 15 in `tests/differences.rs`, with
its own tests (decode, refusals with positions, references, overrides, shape pass). A doze.hcl with a container block
needs a doze that reads it: older doze refuses it with that message.

## 7. Left out on purpose

Builds (`build = "./Dockerfile"`), several fronted ports (`ports`), healthchecks from the image, resource limits,
networks and aliases, Compose import (E4c), editing from the app (H1: `doze add --as container` keeps writing a
`service` with `docker run` until H1's edit library writes this block), freezing in place of stopping on sleep (a
follow-up: it needs an engine operation to freeze and thaw a container the stack owns; wakes would then be the
engine's thaw, not a container start), Linux names, and adding a container to `market` or `shop` (a separate
doze-examples PR, approved first).

## 8. Pull requests

1. **Config** (doze-config, doze-hcl untouched): `Kind::Container`, the decl and spec, validation with positions,
   references, overrides, lint, shape pass, difference 15. About 3 days.
2. **The daemon drives the engine** (doze-daemon, doze-cli `__container`): prepare on up, the planner and its
   process, down and reset, no-engine words; tests against the client's `FakeEngine`, then a real engine in a
   throwaway home with a stack under /tmp. About 5-6 days.
3. **Names, addresses, sleep chain** (doze-config rendering, doze-daemon): VM-side references, the CA default, the
   chain both ways; real-engine proof. About 3-4 days.
4. **CLI and app**: status rows and verbs, doze-desk's Containers group, Home counts; transcripts and an app shot
   against a real daemon. About 3-4 days.
