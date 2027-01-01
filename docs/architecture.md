# How doze works

doze listens at the address of each thing in a project, whether that thing runs or not. When a client connects, doze
starts the program, waits until it is ready and passes the connection on. When nobody has used it for a while, doze
stops it and goes on listening. Everything here is about doing that without the client noticing and without losing
data.

## The processes

```text
 doze (the command)        Doze.app
        │                     │              control socket: JSON, one per line
        └────────┬────────────┘
                 ▼
     a daemon for each project ─────────▶ modules: doze-broker, doze-cloud
       │  listens for its blocks            (module protocol, on a private channel)
       │  starts and stops them
       ├───▶ your apps and services
       ├───▶ doze __container ──────────▶ the container engine (another program)
       └───▶ the daemon for shared containers ──▶ the same engine

 on a Mac, once for the machine: the network helper, which leads names to these daemons
```

**The command** does little itself. `up` reads `doze.hcl`, starts the daemon if none runs, and asks it to wake the
blocks. Every other command is a question or a request to the daemon. Without a daemon it reads the files.
`crates/doze-cli`.

**The app** is a window over the same daemons. It has the whole command inside it as a library, so a Mac with only the
app can run projects: `doze-app` answers to every word `doze` does, and the daemons that it starts are the same
program. Its logic, without any drawing, is `crates/doze-desk`; the drawing is `apps/doze-app`. Quitting the app
leaves the projects running.

The app's window, its menu-bar item and its part in a power-off all run on one thread, so that thread waits for no
disk, no socket and no program: a project on a network disk that hangs would freeze all of them. `Hub` has threads of
its own that read; a page takes the last answer from it. What a project's folder holds is `StackView::folder`, read
again every two seconds while the window shows and every thirty while it does not, each folder on its own when one is
slow (`hub/folders.rs`); a folder that has not answered for ten seconds says so on its card. What a click starts runs
with `aside`, on a thread of its own. Two things find a mistake: clippy refuses such calls in both crates, but where a
written reason says which thread it is (`clippy.toml` in each), and in a debug build the functions of `doze-desk` that
read, dial or run a program panic when the thread that draws calls them (`drawing.rs`). A lock can hold it up as well:
one that the window takes too is held for memory alone, and those same functions panic when they are called with it
(`apart::lock`); clippy refuses `Mutex::lock` itself, so that a new lock has to be argued for.

A daemon speaks when something happens, so silence does not tell one that hangs from one with nothing to say. While the
window shows, a daemon or an engine that has been silent for ten seconds is asked, and its answer counts for a minute, or
until the window shows again (`hub/quiet.rs`): one that freezes later is found by the next question. One that does not answer within ten seconds is said not to, with the time of
its last word, and is asked again after 10, 20, 40 and then every 60 seconds. What is asked of a daemon is something it
knows by itself, so a containers engine that hangs does not make its projects look dead. What is on the screen then is
the last word, and says so: "was awake", in no colour, with no countdown and no switch that would be sent to nobody. One
that speaks is never asked, a silent one with one short question a minute, and nobody while no window shows.

**A daemon** belongs to one project, runs as the user, and is started detached: closing the terminal does not end it.
It has one main thread and a pool for work that blocks. It keeps running when everything in the project sleeps,
because it has the addresses. Its parts:

| | |
|---|---|
| `doze-daemon` | the front that takes connections, the control socket, containers, the names it claims |
| `doze-engine` | when each block starts, sleeps, is started again, and in what order: [lifecycle.md](lifecycle.md) |
| `doze-config`, `doze-hcl` | what `doze.hcl` says: [doze-hcl.md](doze-hcl.md) |
| `doze-journal`, `doze-logstore` | what happened, and what each block printed |

**The daemon for shared containers** is the same program, for containers that belong to no single project:
[shared-containers.md](shared-containers.md).

**Modules** are programs that know one system from the inside. There are two, `kafka` and `aws`, each in a repository
of its own. A daemon starts one when it needs an answer and ends it after two idle minutes. The broker or the AWS
services themselves run as a process of the project, like an app: [modules.md](modules.md).

**The container engine** is one for the machine and comes from doze-containers. A daemon talks to it as any client
does: [containers.md](containers.md).

**The network helper** exists only on a Mac. It gives each name an address of its own and moves packets to the daemon
that has the name: [names.md](names.md).

## One `doze up`

1. The command finds `doze.hcl` and reads its shape. No module is asked and no network is used.
2. It works out where the project's state is. If the project's folder was moved, or blocks would start without the
   data they had, it asks now, before anything changes.
3. It takes the lock `run/doze.ctl.lock`, so that two `up`s do not fight, and compares what the running daemon started
   with to what the file says now. If they differ it stops that daemon and starts another.
4. The new daemon takes `run/doze.daemon.lock` for its whole life, stops anything that a killed daemon left, and
   finishes a reset that was cut short. Then it reads the file again in full. For that it fetches missing modules
   through a child process, `doze __fetch`, so that the daemon never carries an HTTPS client.
5. It claims the names, opens a listener for each block and answers on the control socket. From here on a client can
   connect, though nothing runs.
6. The command asks for each block to be woken and prints how long each took. Then it ends, and the daemon stays.

## One wake

```console
$ curl -s http://127.0.0.1:3000
hello
$ doze why web
web is dozing
  sleeps in 2:00
  03:20:15 woke (a connection)
  03:20:15 ready in 50ms
```

1. `curl` connects to the block's address. On a Mac with names the network helper passes the packets to the daemon's
   private port; otherwise the daemon listens at the address itself.
2. The front accepts and tells the engine that somebody is here. The state machine sees a sleeping block and begins a
   start. Others that connect meanwhile wait for the same start.
3. What the block needs is woken first and held. Then its planner says what to run: for an app the command in
   `doze.hcl`, for a module whatever the module answers, for a container `doze __container`.
4. When the block is ready the front connects to its private port and copies bytes both ways. While that connection is
   open the block is held awake.
5. When it closes, the idle time begins. When that is over the program is stopped, the listener stays, and the journal
   says so.

For `.doze` names over http there is one more step at the front: the front door on port 80 or 443, held by one of the
doze programs, picks the block by the name in the request.

## The control protocol

A client opens `run/doze.admin.sock`, says hello with its protocol number (2), and sends JSON objects, one on a line.
Each request has an id, so many can be open at once. A subscription goes on until it is cancelled: `instances`,
`journal`, `logs`, `stats`, `console`. On Windows it is a named pipe.

The daemon serves everybody with two async threads and four for blocking work. So whatever may not answer (the container
engine, another program, a lock) is waited for on a thread of its own, with `doze_os::task::apart`. In a debug build
`may_wait_for` stops a question to the engine that is asked anywhere else.

The first message of `instances` is everything, and then come changes with rising numbers. A reader folds them into
its own picture. So a fact about a running block has one owner, the daemon, and the command and the app show what it
says. Do not work it out a second time in a client: two answers will differ one day.

The protocol only grows. A field or an operation is added, and an older side ignores or refuses it with a sentence;
none is changed or taken away. A new doze can be asked to work with an old daemon for as long as a project was not
restarted.

`crates/doze-control` has the types, the client, and a scripted daemon for tests.

## What does not go through doze

A program that dials a private port directly, or that listens somewhere other than at `$PORT`, is not seen by doze, so
it neither wakes nor holds the block. With `direct = true` an app has its port itself; doze then cannot wake it by a
connection.
