# Containers that projects share

A project names an image in a container block and says `shared = true` (`stack-block.md`). doze runs one container of that
image for every project that does, and each project gets a part of it that is its own: in Postgres a database and
a user, in Valkey a numbered database. Nobody declares the container, and there is no file to edit.

This page is about the side that has the containers. The project's side is in `stack-block.md`.

## Who runs them

One daemon, doze's own, the same program as a stack's. It is started with the path `<doze home>/shared/doze.hcl`
(`doze_projects::shared`), which is a name for it and not a file: nothing is read there and no message shows it. Its state
is where any stack's is, `<doze home>/projects/shared-*`. No project may be called `shared`.

It starts from its record, which may be empty, and adds and removes containers while it runs (`doze-daemon`,
`share/host.rs`). A newer doze takes its place when nobody is connected (`share.stop`, `../core/behaviours/daemon.md`).

## The record

`shares.json` in that state folder is the only list. For each container: its image, the port it has on 127.0.0.1, whether
it is off, and the parts: whose, from which folder, its number, its password, and how far it is made.

- Mode 0600; written whole, flushed and put in place before anything in it is given out. One that is there and cannot be
  read stops the sharing with a sentence and is never written over: an empty one would give every project another password,
  and Valkey's projects each other's databases. It is read again at the next ask. Containers run on without it.
- The container's name comes from the image: `postgres:18` is `postgres-18`, with a mark added when two images would get
  one name. Its address comes from the name, so neither is on the record.
- What the container was made from is not on the record either. It is a label on the container itself, as for every
  container of doze: another recipe or setting makes it again at its next start, with its volumes kept.

## Adding one, while others work

An ask for an image nobody has yet, one at a time for each image:

1. The project's part is written on the record, with the container.
2. The container is planned, and added to the engine and to what the daemon follows.
3. Its front opens. Nobody else's is closed or bound again.
4. The container is made and woken when a project wants to use it, and then the part is made.

A step that fails takes back what the steps before it did. A daemon that stops after step 1 finishes at its next start,
before it answers anybody. The last project to let go of a container takes it off the record, and the container is
deleted; its volume stays, and is used again if the image is asked for again.

With names off there is one 127.0.0.1 for all: the first container of a port has that port, the next gets a free one.

**A port that a project was told never changes** while any project has a part of the container, because an app that is
awake goes on asking there. doze's daemon listens on it whatever the container does: asleep, off, restarting, reset. If
the daemon was away and another program has the port when it comes back, the container stays out; an ask is answered with
the port and who holds it, and the container is back a moment after the port is free. With names on, a port that was told
before is held as well as the name, and with names off again it is the port once more.

**A name can come to lead to 127.0.0.1**, and that port is kept like the others. With addresses of their own (the network
daemon runs), `postgres-18.shared.doze:5432` is told, and the name resolves to an address of the pool. When the machine
has lost that, and doze's daemon starts again, all names resolve to 127.0.0.1: the app that was told the name asks at
127.0.0.1:5432, where another program may listen. So the port told with a name is on the record too (`named`), and the
container has to have it on 127.0.0.1 then. If it cannot, the container stays out as above and its name is not claimed, so
the name does not resolve. Two containers that were both told 5432 with a name cannot both have it on 127.0.0.1: the second
stays out until names have addresses again. `place` in `share/listed.rs` is the table.

What doze cannot prevent:

- While its daemon is not running nobody holds the ports on 127.0.0.1, so another program can take one, and an app that is
  awake and was told that port would talk to it. An app can tell by the password: its own is good for its own part alone. A
  name leads to no such program: one on 127.0.0.1 stops resolving with the daemon, and an address of the pool goes on
  resolving and nobody answers there.
- An app or a system cache that keeps the answer 127.0.0.1 for a name after the daemon stopped is the same case.
- When the network daemon goes away under a running container, its name goes on leading to the address of the pool, where
  nobody answers until one of the two is back.
- Without the machine's resolver setup, a question for `.doze` goes to the network's own DNS server. What that answers is
  not doze's; there is no such public domain.

## One project's part

- **Whose it is.** The name and the folder of the project that asks. The same name from another folder is refused, with
  both named, unless the recorded folder is gone: then the project was moved, and its part goes with it. A folder that
  cannot be looked at, or on a disk that is not plugged in (nothing there below `/Volumes`, `/media`, `/run/media` or
  `/mnt`), counts as there. A project's name must be a DNS label of at most 63 letters.
- **When it is made.** Each time the container became ready, before the connection that woke it goes through, and when its
  project asks. The start waits at most 10 s, and not at all for a part whose last try failed; those go on beside it.
  Nothing is tried on a timer. A container that is late to be ready is left alone until it is ready.
- **What "made" means**: by the `setup` text of now, in the data the container has now. The data is known by the label
  `dev.doze.data`, a random word on each volume doze makes; so a volume deleted by any means and made again has every
  part made again, under a new `made` word, by which a project knows to run its migrations again.
- **How a command runs.** Through the engine's exec, as the container's own user, with `$STACK`, `$PASSWORD` and `$NUMBER`
  in its environment alone, one at a time for one part, any number of parts at once. It has 60 s. The engine cannot end an
  exec, so the command runs under a few lines of shell that kill it, and what it started, when the daemon's end of the
  stream closes: at the limit, or with the daemon. (What it started is killed too only where the image has `setsid`; the
  Debian and Alpine images have.) The image needs `/bin/sh`.
- **Stopped at any point**, by a crash or a power cut, the next daemon goes on from the record: `share/state.rs` is the
  table of what is due, and its tests stop it at each step.
- **A failure** is kept on the record with the command's last lines, and said to the project that asks, in `used_by` and in
  the journal, with the password replaced by `***`.
- **Deleting** one project's data runs `remove`, then `setup`; or, to let the project go, `remove` alone, and its number is
  free again. A number is free only once `remove` ended well.

## Acts on the whole container

`sleep`, `wake`, `restart`, `off`, `on` and `reset` of the control socket take the image, or the container's name. Off is
on the record, so it holds for the next daemon too. The question before one of them has its numbers from the status:
`conns`, the open connections, and `used_by`, the projects.

`reset`, which deletes every project's data, is refused by this doze: `share/whole.rs` is where it goes.

## Recipes

What doze can share is compiled in: `crates/doze-config/recipes/*.hcl`, one file for an image. Rust knows no engine by
name.

### Postgres

From 16 on. Before 16 a user who may create users could change everybody's.

A project may create users of its own (`create role reporting login password '…'`), and roles for them. What it cannot do
in a shared Postgres, and what to do then:

- A user name belongs to the whole server. A name that another project took is refused; choose another. A project whose own
  name was taken so is refused too, and is told what to do.
- An extension that only a superuser may install cannot be installed. Give the project a container of its own.
- Projects see the names of each other's users and databases, not what is in them.
- All of them share one server's memory and its limit on connections.

What keeps them apart:

- `CONNECT` on every project's database, on `postgres` and on `template1` is the owner's alone.
- The superuser has no password after the first setup, so it comes in from inside the container only. The one that the
  image wants for its first start is random and kept nowhere.
- The roles doze made are known by their oid, in a table in the `postgres` database. A role of a project's name that is not
  among them was made by another project, which may hold a way into it. It is never taken over, and never removed.
- `remove` deletes the project's database and every role that the project made, and that those made. What they made as
  guests in another project's database stays, and goes to a new role without rights. Given to that database's owner, a
  function or a view that runs with its owner's rights would have read that project's data for other guests.
- The superuser's sessions look names up in `pg_catalog` alone, whatever a project set or made.

Known and left: a project's user that made another user and was then deleted leaves that user without a maker. It opens
nobody's database, and it stays when its project goes, until all of the container's data is deleted.

**The proof** is `tools/shared-recipes/attack.ts`: the recipe's own texts on real servers, some 125 attempts for each
version, all through the published port. Run it after every change to the recipe, and for every new Postgres:

```sh
bun tools/shared-recipes/attack.ts <engine set> postgres:16 postgres:18
```

`<engine set>` is a folder with `doze-containerd` and what it needs, as a doze-containers build leaves under
`target/containers-assets/<version>`. It starts an engine of its own in a temporary folder and deletes it afterwards, needs
the `docker` command, and pulls the images. It ends with `every one held`, or lists what did not with exit code 1. With
`--no-users` the projects may not create users.

An attempt that reads, changes or deletes another project's data is a reason to take `CREATEROLE` out, not to patch round
it.

### Valkey

A numbered database for each project, from 1; 0 is left for you. The image has 16, so 15 projects fit. It keeps mistakes
apart and nothing more: there is no password between them, and messages (`PUBLISH`) reach every project.

## Not isolation

Parts separate projects from each other's mistakes. They share one server; any program of the same user of this machine can
ask for any project's password by saying its name and folder; and who may exec in the container sees the environment of a
running command.

## The project's side

What a project's own daemon does with a shared container (`share/using.rs`, `renewed.rs`, `moved.rs`, `again.rs`,
`told.rs`; `Outside` in doze-engine). It keeps no state, port, process or folder for one. In memory it has the address it
was told as it read doze.hcl, because its apps were wired with that.

- **Reading doze.hcl** joins each one, by name and settings. `doze up` asks the same before it stops the daemon that runs
  (`shares.rs`), changing nothing and starting nothing for it. When somebody else joins with other settings in between, the
  project starts all the same; that container is not available, with the reason, and is asked for again at each start of
  what needs it.
- **Settings are said once**, at that start. Afterwards the project asks for the container as it is, so it goes on when
  its settings were changed for all. When the daemon does not know the project any more, it joins as at a start.
- **A start** of what needs one asks `share.ready` first, each time.
- **`sleep`, `restart`, `off` and `reset`** of one are refused in a project, naming `doze containers …`: it is not the
  project's alone.
- **Its names** are told at each start (`share.keep`), so the ones a file has no longer are let go. What may still be on
  the record is in `run/shares-told.json` until it was told. A project that shares nothing any more says so when that
  daemon next runs, and does not start it for that.

### New data

Every project's tasks must run before its apps when a container starts with nothing in it: it was reset, or its volumes
were made again. Each project does this for itself:

1. It hears the id of the new data, on the stream it holds open. No connection goes through to the container yet.
2. It stops everything of its own that uses the container, and kills what does not end in its grace.
3. It says `share.quiet` for that data. What it cannot stop is said in its log and tried again, and it does not say so.
4. It wakes what was awake. That asks `share.ready`, which answers when all projects are quiet. The tasks see an id they
   did not run against, so they run, and then the apps.

A project that is down has nothing to stop. Its tasks run at its next start, by the same id. An id that did not change
stops nothing and runs nothing again, whatever else was restarted.

### When the daemon that runs it is gone

- After a crash (its pid file is left) every project's daemon starts it again at once, then after 1 s, doubling to 30 s.
  Its lock lets one do it. After an orderly stop nobody does until a start needs it.
- Meanwhile nobody holds the ports of its containers, and an app that is awake dials the one it was given, whoever listens
  there. So the apps that use one are stopped when it is not back after 10 s, cannot be started, crashed again so soon
  that its start waits, or says that another program has the port. They are woken when it is where it was. At another
  address they stay stopped, and a start says to run `doze down`, then `doze up`.

### What this does not cover

- **An app that outlived its killed daemon.** When a project's daemon is killed (SIGKILL) its apps run on, and nobody can
  stop them until it starts again. If the data becomes new meanwhile, such an app is let in before the project's tasks ran.
- **After 60 s the container opens anyway**, so that one stuck project does not keep all others out. An app that its
  project could not stop is let in to the new data. The journal names the project (`share.late`).
- **The first 10 s after a crash**, with names off: an app that connects before the daemon is back can reach another
  program that took the port in that time.
