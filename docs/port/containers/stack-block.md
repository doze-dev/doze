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
  ready   = http("/health")                # optional: when it is ready (below)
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
| `port "web" { … }` | block | a port beside that one, with a name ([addresses.md](../../containers/addresses.md), "A container with more ports than one"); it takes `port`, `host_port`, `protocol` and `url` |
| `host_port` | number | where doze fronts it on the host instead (names off, or a number that is taken or below 1024); needs `port` |
| `sleep` | `"never"` / duration | as every block (`model::Sleep`); the stack daemon owns it (§3) |
| `url` | string | how a client reaches it, as a template: `"postgres://shop:shop@$HOST:$PORT/shop"` (below); needs `port` |
| `env`, `env_file` | map / path | as an app's; references are rendered as the container sees them (§4) |
| `command`, `entrypoint` | list of strings | replace the image's; no shell |
| `ready` | `tcp()` / `http()` / `log()` / `exec()` | the probe functions apps use, all asked from inside the container's VM by the containers engine; `exec` runs in the container with its `/bin/sh -c`, and needs no `port`. Unset: `port` listening. An image's `HEALTHCHECK` is not asked: one that is broken would stop a block that works. Postgres: `exec("pg_isready -h 127.0.0.1")`, since its port opens a moment before it takes a query |
| `volume "<name>" { path }` | nested block | engine volume `<stack>-<block>-<name>`, labelled with the stack |
| `mount { source, path, read_only, create }` | nested block | a folder or a file of the project; one that is not there when the block starts stops it, unless `create = true` makes the folder (engine share roots: `/Users`, `/Volumes`, `/tmp`, `/var/folders`) |
| `ready_timeout` | duration | how long it may take to be ready, from its process's start (unset: the containers engine's default, 120 s); connections are held that long, then closed. A container that is late is not stopped: its state and log say what was missing, and it is ready once a later look passes |
| `stop_timeout` | duration, at most `"2m"` | how long it gets to stop once it is asked, before it is killed (unset: what its image says, else 10 s). A database that needs longer to write its last wants more. The containers engine takes it when it makes the container, so an edit makes the container again; its volumes stay. An `app` and a `service` have the same word, and get 10 s without it |
| `platform`, `user`, `workdir` | string | `linux/amd64` or `linux/arm64`; the user; an absolute folder inside it |
| `shared` | bool, default false | one container for every project that uses the same name ("`shared`" below) |
| `shared_name` | string | that name; unset: made from the image, `postgres-18` for `postgres:18`. Needs `shared = true` |
| `init` | bool, default **true** | the engine's small init as its first process, so a stop (every sleep) ends it cleanly; a program run as PID 1 otherwise ignores SIGTERM and is killed after the grace (busybox httpd: "killed (137)" after 10 s) |
| `trust_doze_ca` | bool, default **true** | the doze root in the container's store and `SSL_CERT_FILE`, `NODE_EXTRA_CA_CERTS`, `REQUESTS_CA_BUNDLE` (engine label `dev.doze.ca=true`, `RunPlan::trusting`) |

References out: `container.<n>.address`, `.host`, `.port`, `.url` (the block's `url` filled in, else
`http://address`), as an app's: the host side (`host_port` when set). Names are unique
across kinds, as today. `override` files may set `port`, `enabled` and `sleep`, as on every block (not `image`: the
override rule's words are Go's and name the same four arguments for every kind). Refused with their own words: `run`,
`dir`, `domains`, `cert`, `key`, `depends_on` ("is now `after`", as a service's).

### `url`: a connection string of its own (also on a `service`)

A module answers its connection string itself. Nobody can answer for an image or a program, so its block says it:

```hcl
container "db" {
  image = "postgres:17"
  port  = 5432
  env   = { POSTGRES_USER = "shop", POSTGRES_PASSWORD = "shop", POSTGRES_DB = "shop" }
  url   = "postgres://shop:shop@$HOST:$PORT/shop"
  volume "data" { path = "/var/lib/postgresql/data" }
}

app "api" {
  run = "bin/api"
  env = { DATABASE_URL = container.db.url }
}
```

- **Variables.** `$HOST` is where a client reaches it (`db.shop.doze` with names on, `127.0.0.1` with names off) and
  `$PORT` the port it dials (`host_port` when set). They are the only two. Where a letter, a digit or `_` follows, end
  the name with braces: `$${HOST}`, which HCL hands over as `${HOST}`. `$$` writes a dollar, and a dollar no name
  follows is a dollar. A `var.` or a `local.` may make part of it; another block's attributes may not (the `url` is
  read before any block is).
- **A password from a variable** goes in through `urlencode`, which escapes what a URL would read as its own
  (`@ / : ? # %`) and a dollar. The block's `env` takes it as it is:

  ```hcl
  variable "db_password" {
    sensitive = true
  }

  container "db" {
    image = "postgres:17"
    port  = 5432
    env   = { POSTGRES_USER = "shop", POSTGRES_PASSWORD = var.db_password, POSTGRES_DB = "shop" }
    url   = "postgres://shop:${urlencode(var.db_password)}@$HOST:$PORT/shop"
  }
  ```

  Without it a value that has a dollar is refused (`a$PORT` would be read as the port), but an `@` or a `/` cannot be
  told from the URL's own: the address is then wrong. `$HOST` and `$PORT` are written in the `url` itself, not in a
  local put into part of it; a `url` that is all one variable or local (`url = local.db_url`) is the template.
- **Refused at the argument** (`doze lint`, and every command that reads doze.hcl): nothing written, no
  `scheme://` first, a variable that is not one of the two, a block with no `port`. A value with a dollar put into it. An
  unknown name is quoted only from a `url` written out as plain text: anything else (a variable, `env(…)`) may hold a
  password.
- **Who says it.** The daemon fills it in where it chooses an instance's address, and every reader takes it from there, as
  it takes a module's: the stack page and its copy, the page's Connect rows, `doze status --json` (`url`), `doze url`,
  `doze env`. A running stack's app gets it by reference: `container.db.url`, `service.cache.url`. Another container is
  given it as it reaches the instance (section 4).
- **`doze env`** gives it as the block's name in capitals and `_URL`: `DB_URL`, `APP_CACHE_URL` for `app-cache`.
- **`doze connect db`** runs the client known for the scheme (`doze_runspec::known`), signed in with the URL's user,
  password and path: psql for `postgres` and `postgresql`, mysql for `mysql` and `mariadb`, redis-cli for `redis`,
  valkey-cli for `valkey`, mongosh for `mongodb` (which asks for the password: it has no variable for one). A client
  installed here is used. With none here, a container's is run in the container itself: its image most often has the
  client in the version that fits. It then dials 127.0.0.1 and the container's own `port`, and one line says that it is
  the container's own. A shared container is no different. `doze connect db < file.sql` works both ways. When the image
  has no client either, the message says what to install, and how to get a shell in the container. A sleeping container
  is woken for it, and stays awake until the client has ended. Of the query it is given what says how to sign in: `authSource` for mongosh
  (`mongodb://root:pw@$HOST:$PORT/shop?authSource=admin` is the official image's root user), `sslmode` and `options` for
  psql. Any other option of the query, and mysql's, redis-cli's and valkey-cli's, is not passed on: the client runs
  without it, while every other reader has the `url` whole. For any other scheme it says the address, and that it knows no client.
- **The password** is shown in full where doze.hcl has it in full: these are databases on this machine, and the string is
  there to be copied. One that comes from a `sensitive` variable is shown as doze.hcl writes it (below), and given whole
  by `doze url`, `doze env`, `doze run --env`, `doze connect` and the app's Copy, which are asked for it. An `output` that reads a `url` made from a `sensitive` variable is sensitive too, as one
  that reads the variable is. It is given to a client in the client's own variable, never in its arguments.
  `run/blocks.json` holds a print of the `url`, not the `url`, and the daemon's log does not say it.
- **http or not.** With a `url`, the port is http when the `url` starts with `http://` or `https://`; any other scheme,
  `ws://` and `wss://` too, counts as not http. Only then does the front door route the name and Open
  open it, at the `url` as written. Without one nothing changed: `http://` unless the image is a known database.
- **An edit to `url` alone restarts nothing.** `doze up` has the running daemon read it again ("read db's url again from
  doze.hcl; nothing restarted for it"), and every reader and every open page of the app says the new one. An app that
  refers to it has changed too, and takes the usual restart. Whether the front door routes the name follows at the next
  start.
- **A host written out** (`postgres://localhost:5432/shop`) is taken as written, and `doze lint` warns: the readers and the
  apps are given that address, while `doze connect` dials where doze listens for it.
- A `service` that writes no `url` has none to refer to (`service.mail.url` is refused, saying so): doze does not guess
  what a program speaks.

### What is shown of a secret

A secret is the value of a `sensitive` variable, a local that reads one, and the `url` of a block that reads one.
Wherever doze shows a text of a block that holds one, it shows it as doze.hcl writes it:

```hcl
app "api" {
  run   = "bin/api --db ${container.db.url}"    # status shows: bin/api --db ${container.db.url}
  setup = ["redis-cli -a ${var.password} ping"] # a failure names: redis-cli -a ${var.password} ping
}
```

- It holds for `run`, `setup`, `on_ready`, `stop`, `ready`, `download`, `url`, `image` and `command`; in `doze
  status` and its JSON, `why`, the app, a start's failure, the journal, the daemon's log, and a load's errors and
  warnings. What runs has the value.
- The loader notes the texts (`Instance::shown`, `doze-config/src/shown.rs`), and whoever shows one asks it. A value
  shorter than four characters is found only as a whole text or in quotes.
- **Not hidden:** what a program prints itself (its log, and the last lines of it that a failure quotes), a password
  written out in doze.hcl, and the address of a `download` in doze.lock, which is the file's key: do not put a secret in
  one.

### `shared`: one container for several projects

```hcl
container "db" {
  image  = "postgres:18"
  port   = 5432
  shared = true                 # the shared container postgres-18
  env    = { POSTGRES_PASSWORD = "dev" }
  url    = "postgres://postgres:dev@$HOST:$PORT/shop"
  volume "data" { path = "/var/lib/postgresql" }
}

container "reports" {
  image       = "postgres:18"
  port        = 5432
  shared      = true
  shared_name = "analytics"     # another one, with a name of its own
  env         = { POSTGRES_PASSWORD = "dev" }
}
```

Projects whose blocks have the same name use one running container. doze shares the container and knows no image: what is
in it is yours. **Projects are not kept apart in it**: two that use one database share its tables, and `FLUSHALL` empties a
Valkey for all of them. A project makes its own database with a task. One that wants to be apart leaves `shared` out, or
gives the container another name.

- **The name says which container it is**, and nothing else does. It is `shared_name`, or is made from the image: the last
  part of its name, and its tag (`valkey/valkey:9` is `valkey-9`, `postgres` is `postgres`). A name is a–z, 0–9 and `-`,
  at most 63, not starting or ending with `-`. An image that makes none, such as a digest alone, asks for one.
- **`shared` is true or false, and `shared_name` a text.** `shared = false` is as if it were left out, and `shared_name`
  without `shared = true` is refused.
- **The rest of the block is an ordinary container's**, and is its settings: `image`, `port`, `env`, `command`, `ready`,
  `sleep`, volumes and so on, with what the stack's `defaults` add to a container. Every project that uses the name must have
  the same ones. One that does not is refused, and told which projects use it and which settings differ, by name:
  "POSTGRES_PASSWORD differs". No value is said. Two blocks of one file with one name must agree as well.
- **To change a setting that others have too**, answer yes to `doze up`'s question, or give it `--change-shared` from a
  script: the container is made again with this project's settings, for all of them, and each of the others is to write
  them too. The question says which data the container then starts without, if any. A yes to it covers the projects, settings
  and volumes that it showed; more than that is asked again. `-y` does not say it. Nothing is stopped, started or changed before. `doze lint --to-start` refuses in the same
  words, and with `--change-shared` judges the file as if it was said. `--json` has who and what in `error.differs`,
  and the hidden `--change-shared-as <that list>` is the yes of a program that showed it to a person.
- **Data does not move.** Another `shared` or `shared_name`, another `stack = "…"` and another name for a block each
  give the block another container, which starts empty the first time. `doze up` says where the data stays and asks; every
  other start is refused. `doze up --data-agreed`, or a `-y` that a person types, is the yes. `-y` with `--json` is
  not: `error.data_asks` has what to ask about, and the hidden `--data-agreed-as <that list>` is the yes of a program that
  showed it to a person. Another major version of a database's image on the data it has is asked about in the same way.
  What a start says of data it does without is in `warnings` and again in `data_warnings`.
- **In a project**, `doze status`, `why` and `logs` show it as any other block: its state and its lines are read from the
  daemon that runs it. `sleep`, `restart`, `off`, `on`, `reset` and `pin` of it are refused before anything is done, with
  the command that does it for every project. `doze sleep` and `doze down` leave it as it is, and say so.
- **For every project**: `doze containers sleep|restart|off|on|reset|rm <name>`, by the shared name (`shared.<name>` when
  another container has that one too). Each says which projects it touches. `off` (while projects use it), `reset` and
  `rm` ask first, and want `-y` with no terminal. `rm` leaves its volumes for the next one of the name, `rm -v` deletes
  them, and neither goes while a project uses it. `reset` and `rm -v` name what they delete, and what they leave because
  it is not the container's (a folder of this machine): the names go with the act (`agreed`; `-y` sends those of the plan
  just read), and nothing else is deleted. Their daemon is started for that list, as only it can look.
- **While their daemon does not run** (it ends when nobody used them for a while), a question is answered from its record
  and starts nothing; an act starts it. `sleep` has nothing to do then, unless it crashed: a container may be awake after
  that, so its state is said to be unknown, and `sleep` starts the daemon, which looks. When that daemon is killed during
  an act, `restart`, `off`, `on` and `sleep` are asked once more; of `reset` and `rm` it is said that nobody knows
  whether they were done.
- **`url` is no setting**: it is how this project's clients reach the container, and in which database, so each project
  writes its own. The variables of an `env_file` are settings and where the file is, is not. Two spellings of one image
  (`docker.io/library/postgres:18`) are one, and the order of volumes says nothing.
- **Refused in the block**, as another project would mean something else by it: `count`, `for_each`, `enabled`, `after`,
  `build`, a value read from another block, and a `mount` of a folder given relative to the project (write the whole path, or
  use a volume). `env("X")`, variables and locals are allowed: where they differ, the settings do.
- **References** are an ordinary container's. `.address` is `postgres-18.shared.doze:5432`, or 127.0.0.1 and a port with
  names off, which is another than the block's when a second shared container has the same one. There is no `.data`: it is in no
  folder of this stack. Reading one makes the block that reads it need the container, as `after = [container.db]` does.
- **Who is asked.** The full load asks for each one through `doze_config::Shares`, by name and settings, after every block
  of the file was found right. The shape pass and `doze lint` ask nobody, and take the address the block says.
- **An edit** to its name or a setting is one `doze up` sees, as an edit to any block is.
- No stack may be called `shared`: the addresses of shared containers are `<name>.shared.doze`.

In the code: `doze-config/src/shared.rs` reads the block, `shared_settings.rs` has the name, the settings and the one
comparison of two (`SharedSettings::differs`), which the daemon, the CLI and the app use. Who runs the shared containers,
and their record: `shared.md`.

What a project's daemon does with one, and what is lost when things break: `shared.md`, "The project's side".

- **Where a block's data is** is written down (`run/places.json`): its own container, or the shared one of a name. When
  doze.hcl says another place, `doze up` says what is kept and asks, before it stops anything; without a terminal it
  wants `-y` (exit 9). Every other start of the daemon refuses. Nothing is deleted.

## 2. How it maps to the engine

One engine per machine, owned by the engine (the VM, its sleep, its activation). The stack daemon is a client over
`doze-containers-client`; core never links the engine.

- `doze up`: the daemon connects (`connect_run`, client name `doze <stack>`), pulls the image if `image.list` lacks
  it, removes a stale container whose spec fingerprint label differs, and `container.create`s
  `<stack>-<name>` (what `docker ps` shows) with `stack = <stack>`, `Sleep::Never`, labels `dev.doze.stack`,
  `dev.doze.block`, `dev.doze.spec` (fingerprint), `dev.doze.ca` (its volumes: `dev.doze.stack`, `dev.doze.block` and
  `dev.doze.volume`, a random id of the data in it), and its port published on `127.0.0.1:<private>`
  (picked once at create, read back from the view after). `doze up` then wakes it as it wakes every block it starts
  (the CLI's rule, the same for apps), and it sleeps after its idle time. A pull has a thread of its own, eight at most at
  once in a daemon, and so has the wait for a container to be ready: neither keeps another project waiting
  (`container/pulling.rs`).
- Wake: a `Planner` (`ContainerPlanner`) whose plan is one process, `doze __container <socket> <id>`: it
  `container.start`s (which also wakes one asleep), follows `container.logs` into the stack's log for that instance,
  and on the engine's stop signal calls `container.sleep` and exits 0; an engine older than that op gets
  `container.stop` (grace 10 s). When the container ends by itself it exits with the container's code. The engine's
  machine (restart, reaper, journal, "why awake") applies unchanged, because to it this is a process.
- Ready: the containers engine's fact (its decision 0027). The daemon waits with `container.ready` (`container/ready.rs`)
  where an app's own check would run, and says the block's `ready` and `ready_timeout` in it. Neither is a label nor in
  the block's fingerprint, so an edit of one is heard at the next wake and makes no container again. It never probes the published port itself: that listener accepts before the
  program does. A container that is late (a database with a long seed on its first start) runs on: the start answers its
  waiters with what was missing, the instance runs and says `not-ready` with what was missing (`doze status`, `doze why`,
  the app's row), and it is ready when the engine's look passes. The idle rule leaves it alone for as long as the engine
  says it may be setting itself up (`ready.setting_up`: its first hour, then while it is at work), and its idle time
  begins when the engine says otherwise. The rule is the engine's alone. An engine from before the op leaves it to the old check, and refuses `exec` with what to do. While the
  engine has it starting the stack says `waking`, whoever started it.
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
  asleep behind a running instance stops the instance; one up while its block is off is stopped. A phase heard is
  always a moment old, so a stop decided from one looks again first and names the run it stops
  (`Engine::stop_run`): a connection that came while the container was on its way to sleep has begun the next run, and
  that one is left. A `sleep` of everything leaves such a start too (`Machine::stop_begun_by`). `sleep` and `off`
  of a container block are checked in the engine afterwards and fail, saying so, when it is still awake; `doze
  containers sleep|stop` and the app read the engine again after the routed verb too (DZ0715), so an older daemon's
  wrong "done" is never shown as done. `doze __container` waits up to 120 s for an engine that went away to come back
  before it gives up on its container.
- Idle is the stack's to say, unused is the engine's: when a container's idle time is up, the daemon asks the engine to
  sleep it only if it is unused (`container.sleep` with `if_unused`). The engine refuses with `in-use` while a terminal,
  a command or a connection of somebody's is open in it, by the rule of its own idle policy; a health check is no use. The
  container then stays awake, `doze why` says what holds it, and the idle time starts again when that use has ended.
  `doze sleep`, `down`, `stop` and `reset` do not ask. An engine before 0.1.11 does not know the field and puts it to
  sleep.
- Its output is passed on from a place in the engine's log, never from "now" (`container/output.rs`, `follow.rs`): a
  start's first lines, its ready line among them, are printed before anything can follow them. Each line of a start is
  passed on once, over an engine that restarts too, and none of an earlier start. The engine is asked for the newest
  256 lines with their times, and further back only when the start printed more; the times and `started_ms` are one
  clock, this machine's. Of a container that ran already when its process came to it, the newest 1024 of that start.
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
- A changed setting makes the container again, on the volumes it has. The old one goes only when the image is there and so
  are the volumes. Its unnamed volumes (an image's `VOLUME` that the block names none for) are mounted in the new one at the
  same paths, but for a path where the block mounts something itself now. They are written down first, in
  `kept-volumes.json` beside the block's data, so a daemon killed between the two finds them (`container/kept.rs`). One whose
  path the block has taken stays on that note, and is mounted again once the block mounts nothing there. When the new
  container starts without what is in a volume that the old one has (that one, or a volume the block does not name any
  more), `doze up` says so, that the volume stays, and what to write to have it back (`container/unseen.rs`). What was
  written in the container outside its volumes goes.
- A volume that somebody deletes in the moment before the container is created is made by the engine, with no word on whose
  it is. doze looks once more before anything starts: it then removes that container, starts nothing, names the volume, and
  deletes no volume, for it may be one that somebody put back by hand (`container/create.rs`). A daemon killed between the
  create and that look leaves such a container to be used as it is.
- Two folders, one stack name (a second git worktree, most often): the engine's names and labels say no folder, so the
  two would have one container and one set of volumes. The container is one folder's (`container/namesake.rs` holds the
  rule and its table, for a start and a reset alike):
  - doze notes the folder in `<home>/held/<container>.json` when it first makes or starts the container. While that
    folder is there and has the container still, a start in another is refused before anything is stopped, made or
    removed, and so is a reset. That folder's own start and reset never are. The other's daemon does not stop the
    container, put it to sleep or take it up either.
  - A folder has the container when its doze.hcl gives the same names, or when it last ran under that stack name (it is
    on another branch, or was renamed and has not been started since). One that is there without a doze.hcl (a git branch
    that has none) keeps it. One that is not there has nothing, nor has one with only what doze writes in it, so a folder
    that was moved starts as before, and the note follows it. On a disk that is not plugged in, a folder is not gone.
  - For a folder without a doze.hcl, `doze up` and `doze reset` in the other ask at a terminal whether to let it go and
    take the container and its data (`container/let_go.rs`). `-y` does not answer that, and with nobody to ask they refuse.
  - A name nobody has a container or a volume under is free, whatever the note says.
  - From before there were notes: the folder that alone has started the block has it. When both have, nothing says who
    was first: both may start, as they could, and neither may reset.
  - The answer names the other folder, and says to give this one its own `stack = "…"`; it then starts beside the other,
    empty. It is a start that was blocked: said once in the journal, never counted as a failure in a row.
- Two blocks, one name: a container is `<stack>-<block>` and a volume `<stack>-<block>-<volume>`, so the stack `a` with
  the block `b-c` and the stack `a-b` with the block `c` both spell `a-b-c`, and in one file `db` with the volume
  `x-data` and `db-x` with `data` spell one volume. The names stay, for people have data under them. When the labels of
  the container or of a volume the block names say that another stack or block made it, a start and a reset are refused
  before anything is stopped, made or removed (`container/made_for.rs`, one rule for both), saying whose it is and to give this
  stack its own `stack = "…"`, or the block (or its volume) another name.
- A container with the block's name and none of doze's labels was made by a person: every container that doze ever made for a block
  has them. A start and a reset refuse, name it, and say to rename or remove it, or to give the block another name
  (`shared_name` for a shared one). A volume without labels works as before, for one may have been put back by hand.
- `doze reset <n>` asks, then removes the container and the volumes the block owns, and the next wake makes them new.
  Owned is proven by labels, never by a name (doze labels each volume it makes with the stack and the block;
  `container/reset.rs` holds the table, tested row by row):
  - removed: the block's container; a volume labelled with this stack and this block (one made before volumes said
    their block carries the stack alone, and goes unless another block of the stack spells the same name); an unnamed
    volume of the container (an image's `VOLUME`) no other container mounts;
  - removed too, and said with why ("doze.hcl no longer names it"): a volume with both labels the block has stopped
    naming. It is the block's data, and would come back with its old rows when the name did;
  - left, and said with why: what is in the block's folder under doze's home (`clusters/<n>`) but doze's own notes on
    the volumes, for a module or an app of that name filled it; a `mount` (a folder of this machine), a volume that does not say that doze made it, an
    unnamed one another container mounts, and one named like the block's that carries the stack alone and that doze.hcl
    names nowhere (its name is no proof);
  - refused before anything stops: a container of its name this block did not make, its volume mounted by another
    container, a volume it names that another stack or block made, no engine to ask, or a
    `.doze/state.json` that does not read (it says which tasks have to run again). The answer names what is in the way.
  - refused too when another project folder has the container, or may have it ("Two folders, one stack name", above);
    `-y` does not pass it.
- The dry run, the question (the CLI's and the app's) and the line after name each volume and folder, from one rule:
  the `resetplan` op, which wakes and changes nothing, or doze.hcl and the engine while no daemon runs. A daemon
  without `resetplan` is an older doze whose reset leaves the volumes: it is not asked to reset a container.
- With something left that the container writes to, its old data may be there still. The line after says "not emptied"
  without a tick, and `--json` has the state `partly-reset`; `left` names what stayed.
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
- A reset cut short (the daemon killed, the engine gone, a volume that will not go) stays written down where the data is,
  never in the project's folder, for it is a permission to delete and a project is copied, restored and committed: the
  record `<home>/resets/<container>.json` for a container (who asked, and by name the folders, containers and volumes
  still to go and the stack names they were made under), and for a module or an app the empty mark
  `clusters/<n>.resetting` beside its data folder. The module doc of `doze-daemon/src/reset_note.rs` holds two tables:
  where a daemon can die, and what can happen to the project meanwhile (moved, copied, restored from a backup, cloned,
  on another branch), each with what the next start does; `container/reset_steps_tests.rs` and
  `container/reset_travel_tests.rs` are those tables as tests. The daemon finishes by itself only what was asked for in
  its own project, or in one whose folder is gone and whose container it now has. A copy of a project that is still there
  waits, and says for which folder. A record that does not read, or that lies in the project's own folder (`home` in
  doze.hcl), deletes nothing until a person asks for the reset again. What the record names is judged by the labels of
  the stack name it holds. When the stack has another name by now (another branch), the daemon deletes what the record
  names and nothing else: what the block has under its name now is whole, so it is in the way of nothing and starts.
  What the block's state folder notes of a first start stays then, for it speaks of the volumes under both names.
- While anything of it is owed nothing starts on what is left, whatever its kind and whatever asks: `doze on`, a
  connection, a task's run (`doze_engine::bar`, one place for every start). The next daemon finishes it before its
  fronts open, one after another on one thread, deleting nothing that is not written down (that is what was agreed to),
  or says what is in the way. It says so as it goes, and the rest of the stack waits 30 s for it at most: after that the block stays off, and its name held, until the deleting
  ends. The engine may say nothing to one request for 60 s (one that never answers fails the reset, it does not hold
  it). `doze reset <n>` again does the same. Gone is said only after the engine no longer lists the volumes.
- Tasks that need the block, directly or through another task (never through an app), ran against the old data: they are
  told once the reset is written down and before anything goes (when they cannot be, nothing goes), and each runs again
  when something that needs it next starts, `db's data is new` its reason (a `manual` one still only when
  asked for). One still running is stopped first, while the block still answers. What is awake and needs one of them
  goes on without it: the question and the line after name it, with the `doze restart` that runs the task. When
  anything the block writes to is left (a `mount` that is not `read_only`, a volume that is not its own), its old
  data may be there: it is not said to start empty, no task runs again by itself, and `doze task <name>` is named
  for those that ran. A task that is done and needs the block only through an app may have filled it through that app,
  which nothing records: it stays done, and the question, the dry run and the line after name it with the `doze task`
  that runs it. A module's reset does none of this.
- A block that has become a module or an app while a reset of it was owed: it may start, on its folder as it is
  but for doze's own notes, and its container's volumes are said to be left, by name. The record keeps them, and they go when it is a
  container again.
- A reset that failed leaves the block off, and the one that then succeeds puts it back as it was before the first. The
  daemon remembers which that was, in memory: off is of one run of a daemon.
- What a volume was first filled with (`container/first_start.rs`): a database image reads its user, password and name
  only while its volume is empty. Each volume the stack makes gets a random id (label `dev.doze.volume`), and the block's
  state folder keeps, under that id, a hash of each variable the container had when it first became ready. `doze up` and
  `doze lint` compare, and name what has changed (never a value), with the ways out: the old value back, the same change
  inside the database, or `doze reset <name>`. Nothing is said on a first start, after one that failed, after a reset
  (another volume, another id), of a volume from before this, of data in a mounted folder, while the engine does not
  answer, or of a block that reads a module (`up` and `lint` read doze.hcl without its modules).
- Memory and CPU (`container/usage.rs`): the container's own, from the engine's `stats`, not those of `doze
  __container`. The engine is asked when somebody asks the daemon (a status, a screen that watches, the reading every
  30 s for the ring) and only while a container of the stack is awake; an answer up to 35 s old is given at once and a
  new one begun, so only the first after a wake waits (a quarter of a second). The app's totals leave a stack's
  containers to the engine's part, whose VM holds them.
- A mount whose folder comes from a variable nothing sets (`./X-is-not-set`, what `doze init` writes) is left out and no
  folder of that name is made; `env("X")` with no default and nothing set is empty. `up` and `lint` say both
  (`doze_config::unset`).
- `doze down`: stops (the daemon's end); the container and its volumes stay. `doze reset <n>` asks, then removes the container and its
  volumes.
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

- From the host: the front door fronts `port` like an app's, so with names the container is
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

A port beside `port` is a block with a name, `port "web" { port = 9001 }`: a listener of its own under that name, at the
container's one address ([addresses.md](../../containers/addresses.md), "A container with more ports than one"). The model keeps `port` as the main one
(`doze-config/src/container_ports.rs`), and that one decides when the container is ready (`doze-daemon/src/container/main_port.rs`):
the engine is asked as for any container, and its answer says which ports listen. One beside it that nothing opens is a remark
(`container/unopened.rs`): the daemon alone keeps it, sends it as `ports[].unopened` in the snapshot, and takes it back when
the engine says that the port listens. The order of the blocks makes nothing again.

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

Builds (`build = "./Dockerfile"`), healthchecks from the image, resource limits,
networks and aliases, editing from the app (H1), freezing in place of stopping on sleep (a
follow-up: it needs an engine operation to freeze and thaw a container the stack owns; wakes would then be the
engine's thaw, not a container start), Linux names, and adding a container to `market` or `shop` (a separate
doze-examples PR, approved first).

## 8. What `doze init` writes

It writes this block (`crates/doze-detect`) from a Compose file, from what the code uses, or for an image picked in
`--wizard`. The website's recipes (https://doze-dev.com/recipes/) are blocks to copy for more tools.
A table of well-known images there (`src/recipes.rs`) gives each its tag, port, data path, development login, probe
and `url`; only `init`, detection and the warning of a changed first-start variable (§2) read it, and the daemon and the
app know no image.

| In a Compose service | In the block |
|---|---|
| `image`, `environment`, `command`, `entrypoint`, `user`, `working_dir`, `platform` | the attribute of the same meaning |
| `ports` | `port`, and `host_port` where it differs. Of a well-known image it is the port its program listens on (the table's, or the one the command gives it), whatever is published; of another, the first. Each other one is a `port` block: `web` where the table knows it as the page, else `port-9000` |
| a named or unnamed volume | `volume`, new and empty: said once for the file, as Compose's own is neither touched nor copied. `driver`, `driver_opts`, `name` and `subpath` are said. A well-known image with nothing at its data path gets one |
| a volume whose `driver_opts` bind a folder | `mount` of that folder |
| a bind mount | `mount`, with `create = true` for a folder of the project that the container writes to (Docker makes it), its source as written: `$PWD` is `.`, `$HOME` is `env("HOME")`, and a variable nothing in the project sets is said, with a default that names it (`./X-is-not-set`): no empty volume takes the folder's place, and nothing is mounted until it is set (§2) |
| `healthcheck` | `ready` and `ready_timeout`; of a well-known database, the table's own probe when the check would pass while the image sets itself up |
| `depends_on` | `after` |
| `env_file` | `env_file`, when there is one |
| another service's name where a host stands | a reference to its block (`container.db.address`), the port beside it too (`DB_PORT`); a port that would be wrong here, and a name that has no block, are said |
| `${VAR}` in a value | `env("VAR", default)`, never the value `.env` has |
| `profiles` | `enabled = false` |
| secrets and configs that are files of the project | a read-only `mount` where Compose puts them |
| `tmpfs`, networks, limits, `restart` and the rest | a comment above the block, and a line of the output |
| `build` | doze builds no image: an `app` block in comments at the foot of the file, with the service's variables, port, folder, command and what it waits for, and a line in the output that says so |

An OpenSearch block is ready when the cluster can serve (`/_cluster/health`), and by its port alone when its security
plugin is on, as the engine's probe speaks no TLS and signs in nowhere.

A MySQL block's probe signs in as the block's own user. From 8.0 an account's password is checked with
`caching_sha2_password`, which the first time after each start of the server takes TLS or the server's public key, and
from then on neither; mysql2, mariadb (npm) and Bun use no TLS unless told to and do not ask for the key, so the plain
`url` failed in all three until something else had signed in. The probe runs at every start, so it is that something. It
holds for 8.0, 8.4 and 9, and for accounts a volume already has, but not for Bun before 1.5 (1.4.0 to 1.4.2 were tried),
which asks for the key all the same and needs `?sslmode=require`. Another account, or this one after `FLUSH PRIVILEGES`,
needs `?allowPublicKeyRetrieval=true` (mysql2, mariadb) or `?sslmode=require` (Bun) in its url. `mysql_native_password`
was tried too, and does help the older Bun: 8.4 has it off by default (`--mysql-native-password=ON`) and uses it only for
accounts made with it (`--authentication-policy=mysql_native_password`). It is not used, as 9 has none: an account made
with it in 8 is refused there (`Plugin 'mysql_native_password' is not loaded`), and its volume with it.

An image nobody can pull any more (MinIO's: Docker Hub and Quay refuse it, 2026-12-24) gets a block that is off, and
the wizard does not offer it.

The path of a Postgres volume is moved only when the image's name says its version. A `url` is written only when the
whole login is in the block. A Compose file that is not YAML, or is larger than 1 MiB, is named in the file and in the
output. An image's name is read in one place (`src/image.rs`), which also knows where the official images are mirrored.
The app's table for an empty folder is the same reading (`doze_detect::scan`). A JavaScript app is wired by the variables
its code reads, however it reads them: `process.env.X`, `Bun.env.X`, `import.meta.env.X`, `env["X"]`, `Deno.env.get`, or
taken apart from `process.env`.

`env()` reads the environment doze runs in, then the project's `.env` (docs/port/core/behaviours/dotenv.md), so a variable
is said beside the block when neither sets it, or when its value in `.env` is made of others (`${BASE}-alpine`), which
Compose fills in and `env()` does not.

## 9. Pull requests

1. **Config** (doze-config, doze-hcl untouched): `Kind::Container`, the decl and spec, validation with positions,
   references, overrides, lint, shape pass, difference 15. About 3 days.
2. **The daemon drives the engine** (doze-daemon, doze-cli `__container`): prepare on up, the planner and its
   process, down and reset, no-engine words; tests against the client's `FakeEngine`, then a real engine in a
   throwaway home with a stack under /tmp. About 5-6 days.
3. **Names, addresses, sleep chain** (doze-config rendering, doze-daemon): VM-side references, the CA default, the
   chain both ways; real-engine proof. About 3-4 days.
4. **CLI and app**: status rows and verbs, doze-desk's Containers group, Home counts; transcripts and an app shot
   against a real daemon. About 3-4 days.
