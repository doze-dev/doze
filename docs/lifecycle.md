# Starting, sleeping and stopping

This page is what `crates/doze-engine` and `crates/doze-daemon` promise about a block of `doze.hcl` once a project is
running. Users read [Sleep](https://doze-dev.com/docs/idea/sleep/) and [Your
data](https://doze-dev.com/docs/idea/data/) on the website; read this before you change how something starts, sleeps
or ends. Containers have more rules, about their data: [containers.md](containers.md).

## States

A block is in one of seven states. The first word is the one on the wire (`crates/doze-engine/src/state.rs`), the
second is what people see.

| On the wire | Shown as | Meaning |
|---|---|---|
| `reaped` | asleep | nothing of it runs; doze still listens at its address |
| `booting` | waking | its needs are starting, or it is, or it is not ready yet |
| `active` | awake | something holds it, or it never sleeps |
| `idle` | dozing | it runs, nothing holds it, and its idle time is running. Awake, when it works by itself |
| `crashing` | crashing | it ended by itself and will be started again after a wait |
| `failed` | failed | it did not start, or doze gave up on it |
| `done` | done | a task that ran and succeeded |

All decisions are made by one state machine with no I/O (`machine.rs` and `lifecycle.rs`), which
`tests/machine_props.rs` feeds thousands of random sequences of events. The code around it only carries out what it
decides. Keep it so: a rule that lives in the shell around the machine is a rule those tests cannot see.

## Waking

A block wakes when a client connects, when another block needs it, or when a person asks. Many wakes at once share one
start.

1. What it needs is woken first, one after another in the order `doze.hcl` gives, each until it is ready. While the
   block runs it holds them, so none of them falls asleep under it. A `lazy` need is told its address and not woken.
2. `setup` runs, once for each data folder.
3. Its program starts. A program behind doze gets a free private port as `$PORT`, `$HOST=127.0.0.1`, and `$DATA`.
4. doze waits for `ready`: the check in the block, else its port, else that it still runs after 750 ms.
   `ready_timeout` is 60 seconds for a program. A start that fails quotes the last 200 lines the program printed.
5. `on_ready` runs. If it fails the program keeps running, the block is `failed`, and the next wake runs only
   `on_ready` again.

Commands are lists of words and never go through a shell. A string is split into words by doze itself; whoever wants a
shell writes `["sh", "-c", "…"]`.

A stop always wins over a start. `doze off` or `doze sleep` during a start cancels it wherever it is, and the block
ends asleep, not failed. A wake during a stop waits until the old run is gone: two copies on one data folder must
never exist.

## Sleeping

doze can put to sleep only what it stands in front of. A block with a port sleeps by default after two minutes
(`DEFAULT_IDLE` in `doze-config`); one without a port stays on, because no connection could wake it.

A block stays awake while anything holds it: a client's connection, another block that needs it, a pin (`doze pin`),
or, for a container, somebody's terminal in it. `doze why` lists them. When the last one lets go, its idle time
begins.

### One that works with nobody connected

An app can answer `202 accepted` and then work on for longer than its idle time. When that is up, doze looks at the CPU
time that the program and all it started have used since its last connection. From 5 % of one core on it works: it is
given another idle time and looked at again at the end of that, so it sleeps between one and two idle times after its
work is done. `doze why`, `doze status` and the app say `working (23% CPU) with nobody connected`. `doze sleep` stops it at
once all the same.

- No timer runs for this. The CPU time is read when the last connection ends, and when the idle time is up.
- What it needs stays awake with it, as always.
- Work that waits more than it computes (a slow answer from another service) uses next to nothing and is not seen.
  Such an app needs `sleep = "never"`, a longer `sleep`, or `doze pin`.
- There is no end to it: work that takes three hours must not be cut off in the third. After an hour the block carries a
  warning, on its row and in the app, that it has worked so long with nobody connected and may be stuck.
- Only an `app` or a `service` with a `run` is looked at, not a container or a module. On Windows doze does not read the
  CPU time, and there connections alone decide.

The 5 % is from idle programs, on an Apple M-series Mac in December 2026, in percent of one core over the two minutes after
their last request and over the next two:

| | First two minutes | After |
|---|---|---|
| Node, `node --watch`, nodemon, Bun, `bun --hot`, Java 21 | 0 to 0.04 | 0 to 0.03 |
| uvicorn, with `--reload` too | 0.07 to 0.09 | 0.06 to 0.09 |
| Node that makes 2,000 objects each second | 0.07 | 0.07 |
| `flask --debug` | 0.16 | 0.13 |
| `vite` | 0.31 | 0.27 |
| Django's `runserver` | 0.35 | 0.30 |
| `next dev`, with the compiling of its first page | 1.01 | 0.32 |

A tool that is told to look at thousands of files on a timer is above it (`nodemon --legacy-watch` over 3,000 files used
24 %), and then stays awake and says so.

### UDP

A UDP client has no connection, so doze keeps a session for each address it hears from. The session holds the block
until 60 seconds pass with no packet either way. While the block wakes, 64 packets and 256 KiB are kept for at most 30
seconds and handed over in order. A port has 1,024 sessions at most, and the quietest goes first.

## When it fails

- **A crash** is followed by another start, after a wait that doubles from one second to thirty (`restart`, `backoff`
  and `max_retries` in the block). A run of 60 seconds or more starts the count again.
- **Failed starts** are counted in the same way. After five in a row doze stops trying, says why, and refuses
  connections until a person asks for it, a watched file changes, or the block does. Otherwise clients that reconnect
  would start a broken program hundreds of times a minute.
- **Something outside doze is missing**, such as the container engine. The block is `failed` with what to do. This is
  not a failure of the block, so it is never counted.
- **Another program has the address.** The block fails naming who has it, and doze gives the address to nobody:
  `doze env`, `url`, `output`, `connect`, `console` and `run` refuse, for a client would reach the wrong program. The
  other blocks start. The daemon says it in `InstanceView.unreachable` and no client works it out for itself.
- **The program listens on another port** than it was given. After some seconds doze says which, and goes on waiting
  until the start's own time is over.

## Stopping

`sleep`, `down`, `restart` and `reset` stop a block in the same way. Its `stop` steps run, ten seconds at most.
Without them, or when they fail, the program is asked with SIGTERM (Ctrl-Break on Windows) and killed after
`stop_timeout`: ten seconds unless the block says otherwise, two minutes at most. A module says for itself how its
program is to be stopped. The whole process group goes, so what the program started goes too. A process that leaves
its group with `setsid` escapes this.

`doze down` stops blocks before what they need, so an app can write its last to the database. It says what it still
waits for, and it is safe to run twice: a second one only waits. Only `doze down --now` cuts the time short, to two
seconds each, and says what that may cost. A `doze.hcl` that no longer loads does not keep the project from stopping.

At the shutdown of a Mac the desktop app makes macOS wait for this: [restart.md](restart.md).

### When the daemon was killed

A program must not stay behind with nobody to stop it, and must never be killed by mistake for another's.

- Every process doze starts is written to `run/backend-<name>.pid` and `run/backend-<name>.pids/`, with its start time
  and how it wants to be stopped. A recorded number is signalled only while it is still the same process.
- On Linux the kernel ends a program when its daemon dies, on Windows a job object does. On a Mac it goes on running.
  The next `doze up` or `doze down` stops what was left in the usual order, each with its own time. It is stopped and
  never taken over: its output went with the old daemon, and so did the port it was told.
- If the container engine does not say within 3 seconds what runs, everything is asked to stop at once, so the wait is
  one stop time and not one for each level. The process beside a container gives the engine 10 seconds to say hello and
  no limit after that, so a database's own stop time is never cut short by it.
- `doze status` shows what still runs as `left running` or `stopping`, and says `unknown` where it cannot tell. `doze
  down` fails, with the reason, when it could not ask the engine.
- A container that may be another project's is left alone and named.

A module's program notices the closed channel and ends by itself.

## When `doze up` starts the daemon again

The daemon runs with the `doze.hcl` it read when it started. `doze up` compares the two and starts a new daemon when a
block, a setting of the whole project, a module's version in `doze.lock` or the names have changed. Until then
`doze sync` lists what differs, applies nothing and ends with exit code 1, and `doze status` ends with a line that
says it. That line leaves out what differs only because `--var` or this terminal gives a variable another value than where
the stack was started, for `doze up` would only take that value away. To tell the two apart the daemon also notes what the
files alone make, without any such value. A saved `*.auto.doze.vars` or `.env` is an edit like one of `doze.hcl`. When `doze.hcl` does not load as it is now, the line says that. A restart of
the daemon stops everything for a moment and wakes what was awake.

The `env_file` of a container belongs to this too, for a container gets its variables when it is made: `doze sync` names
the file and the variables, and `doze up` applies it.

An edit to a block's `url` alone is the exception. It only says how clients reach the block, so the daemon reads it
again and nothing stops.

`doze update` hands each running project to a daemon of the new version. The new version is first asked whether it can
start that `doze.hcl`; if not, the project stays on the old one and the reason is said. A project whose `data_dir` is
outside `~/.doze/projects` is not found by this and keeps its old daemon until you start it again.

## When the project's folder moved

A project's state folder is named after where the project is, so a moved or renamed folder would start empty beside
its old data. The state folder also keeps the project folder's own number on the disk, and by it `doze up` knows that
this is the same folder:

- It asks which data to start with. The old data is moved here, or the project starts without it and every later `up`
  says where the old data still is. The containers keep theirs under the stack's name, so when that name came from the
  folder, taking the data also writes a `stack` line in `doze.hcl`. `doze up --give-data-back` undoes both.
- The move is written down first. If it is cut short, only the same command goes on, from where it was. Another
  command on the stack waits meanwhile and says so. Of two at once one moves the data; the other one moves nothing.
- With no terminal, with `--json` or `-y` it refuses with exit code 9, and names `--take-data` and `--start-empty`.
- When only the names match and not the folder's number, a script starts without the old data and says where that is.
  A person is asked, and pressing Enter alone takes nothing.
- `doze up --give-data-back` undoes a take-over. What was here before was set aside and comes back.
- A copy of a project whose first folder is still there starts with data of its own.

Nothing is moved before the last question of `up` is answered.

## When another program has a block's port

The first connection to a database must not go to a stranger's, so an address that another program answers at is never
handed out. `doze up` names the program. `doze run`, `doze env`, `doze url` and a start that needs the block are refused
until the port is free, also when the need is `lazy` or the block is switched off in the file. An app with
`direct = true` is the exception: whoever has its port is taken to be the person running that very app by hand.

## Tasks

A task runs when something needs it, or at a `doze up` of everything, and it has never run, failed last time, or its
`inputs` changed. A `manual` task runs only when asked for. Its record is in the project's `.doze/state.json`, and is
removed just before the command starts: if the daemon dies in the middle, the task runs again. A migration stopped half way does not count as done.

With `watch`, a changed file runs the tasks the block waits for while the old program still runs, and only then
replaces it. A task that fails leaves the old program running.

## Watched files

The system tells doze when something happened under the folders that a `watch` or an `inputs` pattern can match in:
FSEvents on macOS, inotify on Linux (`doze_os::notice`). While nobody saves, nothing of this runs, and with no app awake
that watches there is no watcher at all.

- What is told is only a reason to look. Whether a file changed is decided by comparing the size and the time of each
  matching file with the last look, so something told twice or too late restarts nothing. When the system says that it
  lost some of it, everything is looked at.
- A change counts once nothing has happened to the files for 120 ms. Two writes, a new file renamed over the old one, or
  a branch switch over hundreds of files are one change.
- Where something is written all the time, each app's own files are asked: they have settled when two looks at least
  120 ms apart find them the same. A save beside a file that never settles is followed after five seconds at most. The file
  itself is not a save for as long as it goes on.
- A save made while the app is built, stopped or started counts too. When the app is ready it is restarted once more,
  unless its program was started after that save and so has read it. The last save is always the one that runs in the end.
- A file counts when it is written and closed. One that a program holds open and goes on writing is not noticed.
- A file or folder behind a link is watched where it is.

A pattern in `watch` that begins with `!` leaves files out: `watch = ["src/**/*", "!src/generated"]`, `"!**/app.log"`. When it
matches a folder, everything in that is left out. The order does not matter. A task's `inputs` have no such patterns.

A pattern does not go into folders that a tool filled, unless it names them. By name: `.git`, `.hg`, `.svn`, `.doze`,
`node_modules`, `site-packages`, `__pycache__`, `.next`, `.nuxt`, `.svelte-kit`, `.turbo`, `.gradle`, `.terraform`. By
what is in it: a folder with a `CACHEDIR.TAG` (Cargo's `target`, many caches). When such a folder has files that the
pattern asks for and is not called `target` or hidden, `doze lint` says that it is left alone. `dist`, `build`, `out`,
`vendor` and a `target` without the tag are watched, for people also give these names to folders of their own. The hash of a task's `inputs` leaves out only `.git`, `node_modules` and `.doze`: with other files it
would be another hash, and every task that is done would run again.

An app's or a service's `env_file` is watched in the same way, with or without `watch`. A save of it replaces the program
when a variable that the program got of it has another value, is new or is gone. A comment restarts nothing, and neither
does a variable that the block's `env` sets too. What sleeps, is off or was stopped stays so, and reads the file when it
next starts.

### Files that an app writes itself

An app may write a file that it is restarted for: a log or a database under its own `watch`, something generated at each
start, an address that it puts into its `env_file`. The system does not say who wrote a file. A save is followed unless
there is evidence that the app wrote that file: an app that is restarted too often costs less than code that does not run.
The evidence, for each file by itself (`crates/doze-engine/src/own_files.rs`):

- **It has the file open for writing.** On macOS and Linux doze asks this of the app's programs, its whole process group,
  when a watched file changed and never else. Such a file restarts nothing from its first change on, and neither does what a
  database makes beside it (`x.db-wal`, `x.db-shm`, `x.db-journal`). `doze why` names it once it changed; `doze status` does
  not, for with a log that is no news.
- **It writes the file at the same moment after each start.** This is for files that a program opens, writes and closes. After
  the second restart for the same file at the same moment, the next ones wait: 1.5, 2.2 and 3 seconds. What the app does moves
  along with its starts, and what somebody saves does not, however evenly they save. A change that came at its moment after
  six starts in a row is the app's and is not followed. One at any other moment is, at once.

A wait is never longer because the file is saved again meanwhile, and a save of another file ends it. A file that went on
changing during the waits, every two seconds or faster, may be one that somebody saves without a pause. So it is followed once
more when it was left alone for ten seconds. If it then changes at its moment again, it is the app's. No row counts what was
saved after the program ended, or while none of the app's programs wrote anything; macOS and Linux say how much they wrote.

While a restart waits, and when a change is not followed, `doze status` names the file and says that the app runs with older
files. The cure is to leave the file out of `watch` with a pattern such as `"!**/app.log"`. When the app failed, the words that
say why it failed add it.

What this gets wrong:

- An app that writes and closes a file at ever other moments after its start is restarted for it each time.
- A save of a file that the app has open for writing is not followed. `doze why` says so, and `doze restart` does it.
- A script that saves one file about once a second for a minute may be taken for the app. How often depends on how long the
  app takes to start and on whether it writes a log all the time: mostly less than once in a hundred times, and at worst, with
  a start of a second and such a log, once in five. Its last save then runs ten seconds after it.

An `env_file` is saved so seldom that each change of a variable may be the app's, whenever it comes. Three in a row are
followed at once, the next one when the file was left alone for ten seconds, one more after a minute, and every one after
that after two minutes. One change is not followed: a late one that comes as long after the start as the changes after the
six starts before it. The count begins anew when the file was left alone for two minutes, and when a person saved a watched
file. So an app that writes its `env_file` later than two minutes after each start is restarted each time.

`doze restart` and `doze up` begin every count anew. A start that writes again what was there is no change, unless the file was
seen to change more than once since the save that was followed: then the app may have read what was there between. Two saves
within 120 ms are seen as one. Logs whose names differ in a number or a date at the end (`run-123.log`, `app.log.1`) count as one file; every other file
counts by itself.

No value from an `env_file` is ever said, only the file and the names. A line may be no `NAME=value` and have an `=` all the
same, such as a bare address with a password in it, or the last line of a pasted key. So a name is said only when it is made
of letters, digits and `_`, and what follows the `=` has a letter or a digit and does not begin with a sign that ends a text
(a space, a quote, a comma, a colon, another `=`, `//`, `-----`). Every other line is said by its number, `LAST=` too (`doze_os::dotenv`). What nobody can
tell from a setting is taken for one: a secret of its own with an `=` and a word after it. An `env_file` that
is a pipe is opened by the start alone, so nothing notices a change in it.

Where the system does not tell, the matching files are looked at every second, and every three after a quiet minute:
on Windows, on a network's disk or a folder shared into a virtual machine, and on Linux when the limit
`fs.inotify.max_user_watches` is reached (one watch for each folder a pattern goes into). `run/doze.log` says so once, with
the reason. One such folder in a project is enough for all of that project.

## What is written down

| | Where | Kept |
|---|---|---|
| What each block printed | `logs/<name>/r000001.s000.log`, one file or more for each run | 5 runs, 10 MiB a block |
| What woke, slept, failed, and why | `run/journal.jsonl` | 1 MiB, and one older file |
| What the daemon itself did | `run/doze.log` | |

A secret is never written to them by doze. Where a text of a block contains the value of a `sensitive` variable, doze
shows the text as `doze.hcl` has it. What a program prints itself is not looked at.
