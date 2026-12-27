# Containers that projects share

A project writes `shared = true` in a container block, and `shared_name` when the container is to have a name of its own
(`stack-block.md`). doze runs one container of each name, for every project that says that name. It shares the container as
it is: what is inside belongs to the projects, and nothing in the code knows any image.

**Projects are not kept apart in one.** Two that use one database name have the same tables, and what empties the whole
server empties it for all. A project that wants to be apart leaves `shared` out, or gives it another name.

This page is about the side that has the containers. What a block may say is in `stack-block.md`.

## Who runs them

One daemon, doze's own, the same program as a stack's. It is started with the path `<doze home>/shared/doze.hcl`
(`doze_projects::shared`), which is a name for it and not a file: nothing is read there and no message shows it. Its state
is where any stack's is, `<doze home>/projects/shared-*`. No project may be called `shared`: `doze lint` and `doze up` refuse
one, whether doze.hcl or the folder gives the name (`doze_config::validate::stack_name`).

In the engine a shared container is `shared.<name>`, and a volume of it `shared.<name>.<volume>`
(`doze_containers_proto::shared`). A shared name and a stack's name hold no dot, so no two shared containers have one volume,
and nothing of a project's stack (`<stack>-<block>`) is ever called the same.

It starts from its record, which may be empty, and adds, changes and removes containers while it runs (`doze-daemon`,
`share/host.rs`). It ends by itself in two cases, both decided under the lock that lets connections and asks in, so that
nobody is cut off in the middle (`door.rs`). Whoever comes too late is told `leaving`, and asks the next one. Told to stop by
a signal, it shuts the same door first, whoever is inside: a client's connection ends with its container, and what was asked
before is answered, or told `leaving` when the stop made it fail and it can be asked twice. As its last word it says
`leaving` on every connection (`Frame::leaving`), after it answered all that it took there. So whoever got no answer knows
that nothing was begun, and asks the next one, also for a reset or a removal (`Error::not_begun`). A connection that ends
without that word is of a daemon that was killed: only what may be done twice is asked again.

- **A newer doze takes its place** when nobody is connected (`share.stop`, `../core/behaviours/daemon.md`).
- **Nobody used it for 10 minutes** without a break: no project is connected, no client is, and every container is asleep
  or off (`share/unused.rs`). The app and the CLI looking on are no use of it. A container that never sleeps keeps it. The
  next project that needs a container starts it again; until then nobody reaches one, as with a project after its `down`.

**Known limit.** When the daemon is killed or crashes while a container is awake and no project is connected, nobody puts that
container to sleep: it stays awake, with its memory, and is reached by nobody. The next daemon does it as it starts, when a
project needs a shared container again. With a project connected that is at once, as its daemon starts the next one.

**It may have been started before its user was let in to the engine.** On Linux the engine's socket is for a group, and a program
has the groups that its login had. When the daemon may not open the socket and the project that asks may, the daemon ends, and the
project starts the next one, which has the new groups (`share/login.rs`). When neither may, the refusal says to log in again.

**It is never left behind.** No project has its config, and Home does not list it, so whoever looks for daemons and folders
that belong to nobody has to ask `doze_projects::shared`: `is_config` for a daemon, `is_state` for a folder, both by any
spelling of the home. A folder with `shares.json` in it is never one to delete, whatever its name, and none named
`shared-…` is, unless it is known to be a project's: with the record lost, nothing else may be left to say whose it is.

What the app lists as left behind starts from this home's state folders, never from the system's processes
(`doze_daemon::state_folder`). A daemon writes its pid, its mark and its project's folder in the lock it holds for life
(`run/doze.daemon.lock`), so the lock alone says that a daemon runs there, which one, and whether its project was deleted. A
stop asks it and waits, as `doze down` does, and never kills it. A deletion takes that lock and `doze up`'s first, looks at
everything again, and gives the folder another name (`<slug>.deleted-1`) before it deletes it: a stack that starts meanwhile
has a new folder, and what a deletion that was cut short left is known by that name.

It has little of the environment of whoever started it: who and where the person is, the locale and doze's own variables, by
name (`share/surroundings.rs`). It runs on for every project, so nothing that one of them exported lives in it.

## The record

`shares.json` in that state folder is the only list. For each name it has:

| | |
|---|---|
| `settings` | what the container is made with, resolved (`doze_config::SharedSettings`) |
| `port`, `named` | the ports that projects were told, on 127.0.0.1 and with the name |
| `ports`, `named_ports` | the same two of each of its `port` blocks, by name (`share/placed_ports.rs`) |
| `off` | it was turned off, and stays off for the next daemon |
| `projects` | who uses it: the name, for people, and the folder, which tells one from another |
| `data` | the id of the data in it |
| `shut` | that data is new and nobody is let in yet; and which projects have answered |

- **Going back to an older doze.** One from before `port` blocks does not know `ports` and `named_ports`, and refuses the
  whole file: it then gives out no shared container, not even those without such a block. The file has them once a shared
  container with a `port` block was used. Who may go back copies `shares.json` first, before the newer doze runs, and
  then, with every project down (`doze down`) and doze's own daemon for shared containers ended (10 minutes after the last use),
  puts the copy back before the older doze starts. The containers and their data stay as they are. What was shared or
  moved since the copy was made is not in it: a project says it again at its next start, and an app may be told another
  port on 127.0.0.1.
- It is written whole, flushed and put in place before anything in it is given out. One that is there and cannot be read
  stops the sharing with a sentence and is never written over: an empty one would move ports that apps were told. It is
  read again at the next ask. Containers run on without it.
- Settings of one name that this doze cannot read stop that container alone. They stay in the file as they are
  (`share/kept.rs`) until a project that may change them says its own.
- **It holds the values of `env`**, so its mode is 0600. They are nowhere else: not in an answer, a message, the journal or
  the log. What differs is said by the variable's name.
- **Who uses one**: a project from its first ask, until it says at a start that its doze.hcl has the name no more
  (`share.keep`, every name it has; an empty list is an answer), or its folder is gone. A folder that cannot be looked at,
  or is on a disk that is not plugged in (nothing there below `/Volumes`, `/media`, `/run/media` or `/mnt`), counts as
  there. A project that was moved is a new one, and the old one is gone.
- **A folder that is there and has no doze.hcl** counts too, because another git branch may bring it back. Every refusal
  because of it says so and names the folder. A person can let go of it, by answering `doze containers rm` at a terminal
  (`-y` does not) or in the app: `remove` then has that folder in `release`, and is refused all the same when the file is
  back by then.
- **Known limits.** An older doze does not read a record that a newer one wrote with something it does not know: nothing is
  shared then, and the sentence says why. And a project on a disk that is mounted anywhere but below the folders above counts as gone while
  the disk is not plugged in.
- **The record is lost, and the volumes are there**: each project that needs a container brings it back by itself, with its data,
  since a volume goes by its name. A project that runs says where it was told the container is (`share/recalled.rs`; one that was refused at
  its start was told nothing, and says nothing), so
  its apps find it at the same port, or at the name, whichever it was. That one was turned off, and who used one and has not
  asked since, is not known any more. **The first project to ask says what the container is**, as for a new one: when that
  project is the one with older settings, the container is made again with its image and its volumes, and the others are
  refused for other settings until one of them agrees to the change for all. A volume stays, whatever
  the settings name; what was only in the container itself goes, as at every change. What the container was made with before
  is not looked up: the engine has a print of the settings on it, which says that they are others and not which are newer.
- **A container that nobody uses stays**, with its data, until a person deletes it.

## What an ask gets

By name and settings, as one table (`share/judge.rs`):

| On the record | Settings | Another project uses it | Then |
|---|---|---|---|
| nothing | any | | it is made |
| the name | the same | | it is this project's too |
| the name | others | no | it is made again with these, at the same port unless that is what changed, its volumes kept |
| the name | others | yes | refused (`differs`): which projects, which settings, which data would not be used any more, and both ways out. Nothing is stopped |
| the name | others | yes, and a person agreed to all of that (`change`) | it is made again for all. The others run on; their next start is refused until their files match |
| the name | cannot be read | no, or a person agreed to whatever it is | it is made again with this project's, at the same port, its volumes kept |
| the name | cannot be read | yes, or none said | refused, with a sentence: it is not available |
| the name | none said | | as it is now, for a project that uses it; else refused (`not_a_user`) |

**A yes covers what the person was shown.** The ask carries it (`agreed`: the `differs` of the refusal), and one more
project by its folder, one more setting or one more volume is refused again, with what there is now: `doze up` at a terminal
asks again. `--change-shared` in a script has shown nothing, and covers whatever it is.

**What others use is changed last.** The new image is fetched first, however long that takes, and nobody waits for it: the
name's turn is let go meanwhile, and what the ask gets is judged anew after it, for somebody may have come, or have changed
it. Then its volumes are made. Only then is the record written and the container stopped. When the image or a volume cannot be
had, the record, the container and the other projects are as they were, and who asked is told why. A daemon that is killed
before the record is written has changed nothing; one killed after it finds the image there. A container of one project
alone is changed at once, and its image is fetched as it starts: a mistake in it is that project's own.

**Data that a change leaves behind** (`container/unseen.rs`, the one place that works it out from the container there is and
the new settings): a volume with a name that the new settings do not name, and an unnamed one of the image where they mount
something now. Nothing is deleted. The refusal, the question, the dry run, `--json` (`unseen`) and the app all say that the
container "starts without what is in" it. A project that is the only one, and a stack for its own containers, is not asked:
`doze up` says it as a warning, with what to write to have the data back. With the old settings back it is: a named volume by its name, an
unnamed one by the note that doze keeps (`container/kept.rs`) until a reset deletes both.

`check` asks what would be said, and writes nothing. It is the same function, so the two answers cannot differ. With no
daemon running, `share::judge_on_disk` gives it from the record, under the lock a daemon would hold: asking starts nothing.
`share::list_on_disk` gives all of them the same way, as the daemon would list them: asleep, or `unknown` when the last daemon
did not get to stop (its pid file is there), because a container goes on running without its daemon.

A new one is added in this order, one at a time for each name:

1. The name is written on the record, with the settings and the project.
2. The container is planned, and added to the engine and to what the daemon follows.
3. Its front opens. Nobody else's is closed or bound again.
4. The container is made, and woken when a project wants to use it.

A step that fails takes back what the steps before it did. A
daemon that stops after step 1 finishes at its next start, before it answers anybody.

## Its port

The daemon has names on, whichever project starts it: it is every project's, so neither the starter's doze.hcl nor its
environment decides (`DOZE_ZONE`, `DOZE_ZONE_RESOLVER`, `DOZE_ZONE_INGRESS` and `DOZE_ZONE_INGRESS_TLS` are not read). An empty file
`$DOZE_HOME/shared/names-off` turns them off. **It is for tests and proofs only**, which must not reach the machine's own names
service: no command writes it, and it is no setting.

A project is told the name only when its apps can use it: it has names on, and this machine leads the name to the container.
Otherwise it is told a port on 127.0.0.1, and a container with an address of its own listens there too from then on. That is
decided when the project starts and is on the record (`by_port`), so a running project is never told another (`share/reached.rs`).

**Names can be set up, or taken away, while a project runs.** Its apps keep the address that they were started with, and nothing
is started again unasked. An app that was given a `.doze` name says so while this machine leads names nowhere: in `doze status`,
`doze why`, `--json` and the app, by one sentence (`doze_control::given`), and `doze dns-setup --uninstall` names each one too.
The next `doze up` asks again where each shared container is reached. When that is not what the running stack was told, **the
whole stack is started again**, as for a changed doze.hcl: every app and container of it is away for a moment, not only those that
use the shared one, and then what was awake wakes again. Other projects, and the shared container, are left alone. It goes both
ways: also after `doze doctor --fix`.
A stack's own names are there unless its doze.hcl says `names = false` or the machine was not set up for them
([default.md](../names/default.md)).

**A name outlives the daemon.** One with an address of its own goes on resolving for 24 hours after the daemon stopped by itself,
and nobody answers there: a client is refused, and tries again, where "no such name" would be kept by its cache. The next daemon
has the same address. After a daemon was killed, which had no time to say that it would be back, it is 10 seconds
(`KEPT_AFTER_A_KILL`), counted from the first question after it.

**Ports 80 and 443** are the front door's, at every address, and a container with `port = 80` is reached there like any
other web server ([addresses.md](../../containers/addresses.md), "A web server on port 80 or 443"). A project without names is told
another port on 127.0.0.1, for that one is taken there.

**Its `port` blocks** are settings like `image`. Each is reached at its own number with the name, and where a project is told
127.0.0.1, at that number or a free one, which stays like the main one. A change to one that everybody agreed to counts at
once, so a project that was told another is told to run `doze down`, then `doze up`.

With names off there is one 127.0.0.1 for all: the first container of a port has that port, the next gets a free one.

**A port that a project was told never changes** while another project uses the container, because an app that is
awake goes on asking there. Its only project can move it with `port`; for several, `doze up --change-shared` says that it stays. doze's daemon listens on it whatever the container does: asleep, off, restarting, made again. If
the daemon was away and another program has the port when it comes back, the container stays out; an ask is answered with
the port and who holds it, and the container is back at the next ask after the port is free, or by itself ("One that is not
available"). With names on, a port that was told
before is held as well as the name, and with names off again it is the port once more.

**A name can come to lead to 127.0.0.1**, and that port is kept like the others. With addresses of their own (the network
daemon runs), `postgres-18.shared.doze:5432` is told, and the name resolves to an address of the pool. When the machine
has lost that, and doze's daemon starts again, all names resolve to 127.0.0.1: the app that was told the name asks at
127.0.0.1:5432, where another program may listen. So the port told with a name is on the record too (`named`), and the
container has to have it on 127.0.0.1 then. If it cannot, the container stays out as above and its name is not claimed, so
the name does not resolve. Two containers that were both told 5432 with a name cannot both have it on 127.0.0.1: the second
stays out until names have addresses again. `table` in `share/listed.rs` is the table, for its `port` blocks too.

What doze cannot prevent:

- While its daemon is not running nobody holds the ports on 127.0.0.1, so another program can take one, and an app that is
  awake and was told that port would talk to it. A name leads to no such program: one on 127.0.0.1 stops resolving with
  the daemon, and an address of the pool goes on resolving and nobody answers there.
- **A program that listens at every address** (`0.0.0.0:5432`) has the port at the container's name too, as soon as doze's daemon
  does not: an address of its own is an address of this machine, and the name goes on resolving for a day. An app that is awake,
  or a person's `psql`, then sends its sign-in to that program. doze's daemon ends only when no project is connected, so this
  takes an app that doze does not run, or a daemon that was killed. doze does not look for such a program while it is stopped.
- An app or a system cache that keeps the answer 127.0.0.1 for a name after the daemon stopped is the same case.
- When the network daemon goes away under a running container, its name goes on leading to the address of the pool, where
  nobody answers until one of the two is back.
- Without the machine's resolver setup, a question for `.doze` goes to the network's own DNS server. What that answers is
  not doze's; there is no such public domain.

## Its name in each stack

`container "db" { shared = true }` in the stack shop is reached at `db.shop.doze:5432`, and in market
`container "postgres"` at `postgres.market.doze:5432`. Both, and `postgres-18.shared.doze`, are names of the one address of
the one container: nothing more listens, and nothing is passed on.

| The fact | Its one owner |
|---|---|
| where the container is reached | the daemon that runs it, at the common name (`postgres-18.shared.doze`) |
| that `db.shop.doze` is a name of it | the daemon of the project shop, for as long as it lives |

**The project's daemon claims its own name**, and says only which name it stands for (`same_as`, `doze_names::also`). The daemon
that runs the container could not: the name would be there after the project let go, or when the stack's own `db` comes back
without `shared`, and a stack whose name is held does not start. **The address is never copied by the project**: every reader
of the registry goes from the second name to the first, so a changed address, a route (ports 80 and 443), the 24 hours and
the 10 seconds are the first name's, with nothing to keep in step. A certificate is made for the name that was asked for.
The entry has the address and route written in it as well, for a network daemon or a front door of an older doze. Each write of the file
takes those from the first name again, under the file's lock; no doze that knows second names believes them.

| What happens | `postgres-18.shared.doze` | `db.shop.doze` |
|---|---|---|
| the project starts, with names on, and was told the common name | as it is | leads there; the project's apps are given it |
| the project was told a port, or has names off | as it is | is not claimed; the apps have the port |
| another program has `db.shop.doze` | as it is | stays that program's; the log and the status say whose, and the apps are given the common name |
| `db` or the stack's name makes no host part (nothing left of it, or more than 63 letters), or another block of the stack has the same one (`my_db`, `my-db`) | as it is | is not claimed; the common name |
| a stack called `shared` | as it is | there is no such stack: refused |
| two blocks of one stack with one shared name | as it is | each has its own name, and both lead there |
| two projects in two folders, both called shop | as it is | the first one's; the second does not start, as ever |
| the container sleeps, is reset, or is made again | stays, at the same address | the same |
| the container gets another address | the new one | the new one, with it |
| its daemon ends unused | leads there for 24 hours, and nobody answers | the same, while the project runs |
| its daemon is killed | 10 seconds, then no such name | the same |
| its daemon is back | at the same address | the same |
| the project goes down, is killed or deleted | as it is | gone with the project's daemon |
| `shared` is taken out of the block | as it is | the stack's own container's at the next `doze up` |
| the block goes, or it, the stack or the shared one is renamed | as it is | gone with that `doze up`; the new names are claimed by it |
| names are set up or taken away while the project runs | "Its port" above | follows it; the next `doze up` starts the stack with a name or a port |
| the project's doze is older | as it is | is not claimed; the common name |
| the daemon that runs the container is older | as it is | is not claimed (`second` is not in its answer): it would think the address taken by a stranger, and move |

A project that could not have the container when it started claims its name all the same: it leads there as soon as there
is one. Only the project's start decides: a name that another program held then is asked for again at the next one.

Looking at a name asks the registry, and wakes nothing. An app that looks one up does what it does for the common name.

What this does not do: `db.shop.doze` does not go on resolving while the project is down, as a name of the stack's own
does. A network daemon from before second names may, for up to a minute after the container's daemon was killed, go on passing
connections to the port on 127.0.0.1 that it had.

## New data

An app that is awake must not write into an empty container before its project's tasks have run. So the daemon looks at
the data each time a start of a container is over, before any connection goes through (`share/fresh.rs`). It is over when the
container is ready, and also when it is not ready in its time: it runs on then, and connections are tried there. The id is a random word
on each volume that doze makes (the label `dev.doze.volume`), so a volume deleted by any means and made again is seen. A
volume without that word counts by its name: an unnamed one of the image, which goes with the container when that is made
again for a changed setting (`container/kept.rs`). A container without any volume keeps its data for as long as it is not
made again, and its own id counts.

When the id is another than the record's:

0. Before another container starts, every connection to the one before is ended (`gate.rs`). One let through a moment before
   that was deleted by hand is still on its way to the port that the new one has too, and would reach it before its data was
   looked at. A client sees that the server closed the connection. The same container that starts again ends none.
1. The container's gate is shut (`gate.rs`): connections from before are ended, and new ones closed. The new id is
   written to the disk with nobody's answer, and then sent on the `instances` streams, with whom it waits for.
2. Each project stops what uses the container, and says `share.quiet` with that id. One with another id says nothing.
3. The gate opens when every project that uses the name and has a stream open has said so. After 60 s it opens in any
   case, and the journal says who did not answer (`share.late`).
4. `share.ready` answers only once the gate is open.

A stream says which project it is of; one that says none (the app, the CLI) is not waited for. In the daemon's first 5 s
the projects on the record that are not connected yet are waited for too. A project that joins while the gate is shut never
knew the old data, and is not waited for. The first data of a container is new to nobody.

**Stopped anywhere**, the next daemon goes on from the record: the gate is shut again before the front opens, and the
answers that were given count. While the id cannot be told (the engine does not answer), the gate stays shut and it is
tried again each second.

What this does not cover:

- After the 60 s, an app whose project did not stop it can write to the new data.
- A project whose stream breaks while the gate is shut is not waited for until it is back.
- A connection that is let through at the very moment when a person deletes the container and makes it again by hand: it may
  reach the new one before its data was looked at.

## One that is not available

Its port is another program's, or its settings on the record cannot be read (`share/absent.rs`). It is in the status and in
the stream of instances all the same: `state` is `failed`, `last_error` has the sentence, and its image, `used_by`, `data`,
`disabled` and the address that projects were told are there. `up`, `wake` and `restart` of it try again at once, and answer
with that sentence if it still cannot be; `off` is kept for when it can; `remove` works as on any other, also on what the
containers engine still has of it. One that waiting may help is tried by itself after 2 seconds, then less often, down to
once in 30, and is an ordinary one from then on. Such a try only looks whether the port is free. Who holds it is looked up
once for each holder, and again when somebody asks. Each ask is a try too, so nobody waits for the next one.

## Acts on one

`sleep`, `wake`, `restart`, `off`, `on`, `reset` and `remove` of the control socket take its name. The question before one
of them has its numbers from the status: `conns`, the open connections, and `used_by`, the projects.

- **`remove`** is refused while a project uses it (`in_use`, with who). The container goes, and its volumes stay: the next
  one of the name has them again, the unnamed ones of its image too, which are written down before the container goes. The
  answer names them all. A container that had none is gone with all that was in it, and the answer says so. A project whose folder has no doze.hcl is no reason when a person let go of it (`release`).
- **`reset`** deletes everything in it and keeps its name, settings, port and projects. It is the reset of any container
  (`crate::reset_note`, `crate::wipe`): `resetplan` says what goes, and nothing goes that the person did not agree to by
  name; what is to go is written down first, and a daemon that starts finishes one that was cut short before anything can
  start on what is left. An ask waits until it is done. The projects need nothing more: the container's next start has
  data that nobody knows, and "New data" above is what happens then. One turned off stays off.
- **`remove` with `wipe`** is that reset and then the deletion, so it needs `agreed` too. It is refused for one that is not
  available: nobody can be asked about what cannot be looked at.

## The project's side

What a project's own daemon does with a shared container (`share/using.rs`, `renewed.rs`, `moved.rs`, `again.rs`,
`told.rs`; `Outside` in doze-engine). It keeps no state, port, process or folder for one. In memory it has the address it
was told as it read doze.hcl, because its apps were wired with that.

- **Reading doze.hcl** joins each one, by name and settings. `doze up` asks the same before it stops the daemon that runs
  (`shares.rs`), changing nothing and starting nothing for it. A join that has to wait, for a container that stops or an
  image that is fetched, is said in the log every 3 s: `doze up` gives up a daemon that says nothing for 10. When somebody else joins with other settings in between, the
  project starts all the same; that container is not available, with the reason, and is asked for again at each start of
  what needs it.
- **Settings are said once**, at that start. Afterwards the project asks for the container as it is, so it goes on when
  its settings were changed for all. When the daemon does not know the project any more, it joins as at a start.
- **Its front takes connections last**: after its stream to that daemon is open, or 5 s. A connection wakes an app, and new
  data waits for the projects that are connected. Who connects sooner waits in the listener and is not refused.
- **A start** of what needs one asks `share.ready` first, each time.
- **`sleep`, `restart`, `off` and `reset`** of one are refused in a project, naming `doze containers …`: it is not the
  project's alone.
- **Its names** are told at each start (`share.keep`), so the ones a file has no longer are let go. What may still be on
  the record is in `run/shares-told.json` until it was told. One that is let go of is told before `doze up` or `doze down` is
  back, and that daemon is started for it when it does not run: the next project that asks is not refused for this one.

### New data

Every project's tasks must run before its apps when a container starts with nothing in it: it was reset, or its volumes
were made again. Each project does this for itself:

1. It hears the id of the new data, on the stream it holds open. No connection goes through to the container yet.
2. It stops everything of its own that uses the container, through any block of its doze.hcl that names it, and kills what does not end in its grace.
3. It says `share.quiet` for that data. What it cannot stop is said in its log and tried again, and it does not say so.
   When that daemon runs and cannot be told, it is told again every 2 seconds. Only one that is gone or leaves is not: the
   next one asks by itself.
4. It wakes what was awake, once the container is ready: one that is late with its new data is asked for after 2 seconds,
   then less often, down to once in 30. That start asks `share.ready`, which answers when all projects are quiet. The tasks see an id they
   did not run against, so they run, and then the apps. A task that needs the container only through other tasks is one
   of them: it is the rule of a reset (`doze_engine::tasks::needing`).

A project that is down has nothing to stop. Its tasks run at its next start, by the same id. An id that did not change
stops nothing and runs nothing again, whatever else was restarted.

### When the daemon that runs it is gone

- After a crash (its pid file is left) every project's daemon starts it again at once, then after 1 s, doubling to 30 s.
  Its lock lets one do it. After an orderly stop a project does the same while an app of it that uses one is awake, or was
  stopped until it is back: nothing else would start it. With none of these nobody does until a start needs it. The daemons
  of the other projects see that within a second, or within 30 when it was away for more than a minute, and wake what they had stopped.
- Meanwhile nobody holds the ports of its containers, and an app that is awake dials the one it was given, whoever listens
  there. So the apps that use one are stopped when it is not back after 10 s, cannot be started, crashed again so soon
  that its start waits, or says that another program has the port. They are woken when it is where it was. At another
  address they stay stopped, and a start says to run `doze down`, then `doze up`. A project asks again after 2 seconds, then
  less often, down to once in 30, and at once when that daemon says that it has the container.
- An app that was stopped that way is on a list (`share/brought_back.rs`) until it ran, whoever started it, or a person puts
  it to sleep (`doze sleep`, `doze down`, of it or of all) or turns it off. It is started when every shared container it uses is where it was. A start that fails for want of one, or while one
  daemon follows another, is tried again: at once when another daemon is there, else after 2 seconds, then less often, down
  to once in 5 minutes. **That does not end by itself**: for a container that can never start it goes on every 5 minutes for
  as long as the project runs. Such a try asks first where each container is, which wakes nothing, and then for the one that
  was missing last; it wakes nothing else, and starts no daemon. What nothing but a person changes is said once, and not
  tried again: other settings, another address, or a shared container that a person turned off. The app then starts when
  something needs it, or by hand. Then doze also says that it stays stopped, since it was said to be stopped until the
  container is back.
- A start that fails for want of a shared container is not one more failure in a row, for the app, for a task it needs, and
  for whatever needs those: nothing of this stack failed. So nothing is braked, however often a client asks meanwhile, and
  the first connection more than 5 seconds after the last try starts the app once the container is back.

### What each reads as then

Whoever looks says once how that daemon stands (`doze_control::shared::Stands`), and `shared::said` makes the word of it, for
the app and the CLI alike:

| It | In a project that runs | In one that does not |
|---|---|---|
| answers | what it says | what it says |
| crashed: its pid file is left | restarting | what its record says |
| was stopped, or never ran | stopped, "starts with the app that needs it" | what its record says |
| starts, stops or does not answer | restarting | what its record says |
| has a record that cannot be read | unknown, with why | unknown, with why |

A project that runs stays connected, which keeps that daemon up: one that was stopped all the same was stopped by somebody.
The page of a stopped one in the app has **Start**, which starts the daemon and wakes the container.

### What this does not cover

- **An app that outlived its killed daemon.** When a project's daemon is killed (SIGKILL) its apps run on, and nobody can
  stop them until it starts again, or doze's app is open: that stops them once two looks in a row found no daemon
  (`facts/strays.rs`). If the data becomes new meanwhile, such an app is let in before the project's tasks ran.
- **After 60 s the container opens anyway**, so that one stuck project does not keep all others out. An app that its
  project could not stop is let in to the new data. The journal names the project (`share.late`).
- **The first 10 s after a crash**, with names off: an app that connects before the daemon is back can reach another
  program that took the port in that time.
