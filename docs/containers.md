# Containers in a project

How a `container` block becomes a running container, and what doze promises about its data. What a person writes in
the block is on the website, in [Run a container](https://doze-dev.com/docs/reference/doze-hcl/) and the `doze.hcl`
reference; the words of the block are in `crates/doze-config/src/container.rs`. Containers that several projects use
together have a page of their own: [shared-containers.md](shared-containers.md). What the docker CLI can do with the
engine: [docker.md](docker.md). The commands `doze containers …`: [container-commands.md](container-commands.md).

The engine is another program, from [doze-containers](https://github.com/doze-dev/doze-containers). doze speaks to it
over its protocol (`doze-containers-client`) and never links it. There is one engine for a machine.

## From a block to a container

The container of the block `db` in the project `shop` is called `shop-db`, its volume `data` is `shop-db-data`. Both
carry labels with the project and the block, and a fingerprint of the settings.

`doze up` pulls the image if it is not here, makes the container and wakes it. The container publishes its port on
`127.0.0.1` at a private number. doze's front listens at the address people use and passes connections on, as for
every block.

For the state machine in `doze-engine` a container is a process like any other: `doze __container <socket> <id>`. That
small program starts the container, follows its log, puts it to sleep when it is told to stop, and ends with the
container's exit code. So restarts, sleep and "why is it awake" are the same code for all blocks. It costs about 2.3
MB for each container that is awake, and does not wake the processor.

- **Ready** is the engine's answer, never a look at the published port: that port accepts connections before the
  program in the container does. A database that is slow to set itself up on its first start is not stopped. It runs,
  says `not-ready` with what is missing, and does not fall asleep meanwhile. On that first start its port has to be open
  beside what its `ready` check says ([lifecycle.md](lifecycle.md#a-first-start-that-was-not-finished)).
- **A `ready` command is not repeated** in a log, a status or a bug report: a password can be in it.
- **Two clocks.** The project says when a container has been idle long enough. The engine says whether it is in use:
  it refuses to put to sleep one with somebody's terminal, command or connection in it. The engine's own idle rule is
  off for a project's containers.
- **Asleep or awake is the engine's fact.** The daemon keeps no copy of its own, it follows the engine's events. A
  `docker stop` from outside is a stop and not a crash. A container that somebody else woke is taken up by the
  project.
- **Off is the project's fact.** Only the daemon of the project knows it, and the app lays it over what the engine
  says.

**The app reads the engine anew on every connection**, since another engine may answer there after an update. Until it has
read, it shows the last word and does not say that the engine answers. It asks the engine for a container by its id, so a
click or an Undo bar from before never reaches another engine's container of the same name. The yes to a question that was
open meanwhile is not sent, and the app says so.

From inside a container, `127.0.0.1` is the container itself. So where a block's `env` reads another block's address,
doze writes `host.docker.internal` for a loopback address and leaves a `.doze` name as it is. On Linux neither leads
back to the project yet, and `doze lint` and `doze up` say so.

**An engine that does not answer** is named with its process and with how to end it, and holds up nothing that is no
container. The limits are in `doze-containers-client` (`patience.rs`), so every caller has them: 5 seconds for the hello
of an engine that runs, 30 for one that is just being started, 10 for a question that only looks. A request that acts has
no limit, since a stop or a pull takes what it takes. While it says nothing, the engine is greeted beside it every 15
seconds, and given up when two greetings in a row stay without an answer.

Who only looks may give up sooner, and decides nothing by that. The daemon gives the engine 10 seconds for every start and
stop, whoever waited in vain a moment ago. Its looks at one container after the other have 3 seconds, wait for a silence
once, and the first greeting that succeeds ends that too (`container/engine.rs`). A container that a look did not learn is
`unknown`, and is looked at again after 2, 4, 8 and at most 30 seconds until it is known (`container/look_again.rs`). When
all are known nothing polls.

The way out that is named is one that works for that engine: first to try again in a moment, then `kill -9` of its process.
The virtual machine is a process of its own, so the containers run on. On Linux it is the same with `sudo`, and systemd
starts the service again; `systemctl restart` would wait 90 seconds for a process that hangs.

What the block does not take: `build`, resource limits, networks and aliases. An image's `HEALTHCHECK` is not used.

## `url`, and values that are secret

Nobody can guess how to sign in to an image, so the block says it in `url`, with `$HOST` and `$PORT` in it. The daemon
fills them in where it chooses the address, and `status`, `env`, `url`, `connect` and the app all read it from there.

A value from a `sensitive` variable is shown as `doze.hcl` writes it: `postgres://shop:${var.password}@…`. Commands
that are asked for it give it whole: `doze url`, `doze env`, `doze run --env`, `doze connect` and Copy in the app. A
client gets a password in a variable, never in its arguments, where other programs could see it. Not hidden: what a
program prints, a password written out in `doze.hcl`, and the address of a `download` in `doze.lock`.

## Changing a block

A changed setting makes the container again on the volumes it has. What was written in the container outside a volume
is lost. The old one is removed only when the new image and the volumes are here. Unnamed volumes, which an image asks
for with `VOLUME`, are noted in `kept-volumes.json` beside the block's data first and mounted again at the same paths.

Some edits would start a database without its data: another name for the block or the project, or `shared` added or
taken out. `run/places.json` says where each block's data is. When `doze.hcl` says another place, `doze up` names what
stays behind and asks before it stops anything. Every other start is refused. `--data-agreed`, or `-y` typed by a
person, says yes; `-y` with `--json` does not. Another major version of a database on the data it has is asked about
in the same way.

A database image reads its user, password and name only while its volume is empty. doze keeps a hash of the variables
of that first start. When they change later, `doze up` and `doze lint` say which, and the ways out: the old value, the
same change inside the database, or `doze reset`.

## Whose container it is

Names can collide, so doze never decides by a name what it may change or delete.

- **Two folders with one project name**, such as two git worktrees, would have the same container. The first folder
  has it, noted in `held/<container>.json` under doze's home. The other is refused, and told to give itself a
  `stack = "…"` of its own. `-y` does not pass this. A folder that is not there any more has nothing. A folder on a
  disk that is not plugged in still counts.
- **Two blocks that spell one name** (`a` + `b-c`, `a-b` + `c`): the labels say who made it, and the other is refused.
- **A container without doze's labels** was made by a person. doze refuses to use, replace or reset it.

## `doze reset`

A reset removes the container and the volumes the block owns. Owned means proven by labels.

| What | |
|---|---|
| The block's container, a volume labelled with this project and block, an unnamed volume that no other container mounts | removed |
| A volume with both labels that `doze.hcl` does not name any more | removed, and said why |
| A `mount`, which is a folder of this machine; a volume that does not say doze made it; an unnamed one that another container mounts | stays, and said why |
| A container or volume made by another block or project; a volume another container mounts; no engine to ask; an unreadable `.doze/state.json` | refused before anything stops |

These rules hold for every reset, whoever asks for it:

- **The list a person saw is the permission.** The dry run, the question and the last line come from one plan (the
  `resetplan` operation), and the names go with the request (`agreed`). The daemon looks once more when the block has
  stopped. If it would delete anything that is not in the list, it deletes nothing.
- **What is to go is written down before anything goes**, in `resets/<container>.json` under doze's home, never in the
  project's folder: a project is copied, restored and committed, and this is a permission to delete.
- **A reset cut short is finished by the next daemon** before anything starts on what is left, and only for the
  project that asked. A copy of the project waits and says so. A record that does not read deletes nothing.
- **Tasks run again.** The ones that needed the block ran against the old data. They are marked before the data goes,
  and run when something next needs them. If something the container writes to stayed (a `mount`), its old data may
  still be there, so no task runs again by itself.
- **"Gone" is said** only when the engine no longer lists the volumes.

`crates/doze-daemon/src/reset_note.rs` holds two tables: every point where a daemon can die in a reset, and all that
can happen to a project meanwhile. `container/reset_steps_tests.rs` and `reset_travel_tests.rs` are those tables as
tests. Change them together.

## Blocks that `doze init` writes

`doze-detect` writes container blocks from a Compose file, from what the code imports, or for an image a person picks.
Its table of known images (`src/recipes.rs`) has each one's tag, port, data path, development login, probe and `url`.
Only `doze init`, detection and the first-start warning read it. The daemon and the app know no image. Keep it so: how
an image behaves belongs in the block, where a person can see it and change it.

Two things in that table look odd and are on purpose. A known database gets the table's probe, not its Compose
`healthcheck`, when that check passes while the image still sets itself up. The MySQL probe signs in as the block's
own user, because MySQL 8 and later let drivers without TLS sign in only after something else has done so once since
the server started.
