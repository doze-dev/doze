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
   `ready_timeout` is 60 seconds for a program. At a port, the answer has to come from the
   program itself, as far as the system tells whose it is (macOS and Linux). When another program has taken the port in
   that moment, and the block's own then ends, or moves on to another port, or the other belongs to another block, the
   program is started again on another port; a block with `direct = true` has only its own, and fails with the other's
   name and pid. When the new port, too, has at once a program of the same name, or one that began with this start, it is
   the block's own server, which runs apart from it: the block is ready, and it is said as below. What a start that was
   given up left running is ended when two starts have left the same command; else doze's log names it. Without any of these the other may listen for the block, as a tunnel does: the block is ready, and
   `status`, `why` and the app say "port 24310 is answered by my-tunnel (pid 812), not by api". Of the programs that
   publish a container's port (`docker run -p`) nothing is said. A start that fails quotes the last 200 lines the program printed.
5. `on_ready` runs. If it fails the program keeps running, the block is `failed`, and the next wake runs only
   `on_ready` again.

A step has ten minutes, and so has an `env_file` that is a named pipe to be written to. A download has no limit on the
whole, only on silence: 60 seconds without a byte. While a start is at one of these, `up`, `status` and `why` say which,
by its command or its file, and for how long (`InstanceView.doing`). The time that a download takes does not count against
`--timeout`; that of a command does. `wake`, `restart`, `sleep` and `task` say it after five seconds, or that they still wait.

Each command in `doze.hcl` that doze runs on your computer is one line, given to `sh -c`: `run`, `setup`, `on_ready`, `stop`
and the command that a readiness check runs. So variables, pipes and `&&` work in it. What `doze run` is given is started
as it stands, without a shell.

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

## A first start that was not finished

A database image sets itself up only while its volume is empty. Cut off in the middle, by a stop, a crash or a mistake in
a script of your own, it leaves files there, takes them for a whole database the next time, and is ready without its user,
its tables or half of its scripts. So doze notes how far the first start of each volume came
(`container/unfinished.rs`), before the program can write to it, and starts nothing on one that was left half made:

| The first start | The next start |
|---|---|
| was ready once with its port open, or answered a client that came to doze's address | goes on, whatever happens later |
| still runs, also after Ctrl-C or a second `doze up` | is waited for, and is not put to sleep for being idle, however long it takes |
| ended before it wrote anything: no password, a wrong option | goes on as if it were the first |
| ended after it wrote something, and the image sets itself up only once | **is refused**, with the ways out |
| the same with any other image | goes on; when that was the image's own data, one line says what happened |
| was begun by an older doze, or the volume is not doze's, or doze's note of it does not read | goes on |

An image that sets itself up only once declares where its data is (`VOLUME`) and has the folder
`/docker-entrypoint-initdb.d`. doze asks the image before the container first starts, so scripts that you mount there count
for nothing, and it needs no list of databases. What it cannot ask, it does not refuse. What was written
is seen by comparing the volume with the image's own files; folders do not count. That look takes about a second and is
made once, after a first start that failed.

The refusal says what happened. When the program ended by itself, `doze logs db` says why: its lines are not repeated, for a
password can be in them. The ways out are `doze backup db` for a copy, `doze up --as-is db`, which uses what is there and is
remembered until the volume is reset (said of one that is awake, it is finished with that and may sleep; one that is still
starting has to be awake or late first), and last `doze reset db`, which deletes what is there and runs every script again. The
copy is named first, except where the program ended by itself with an error: there the log and the reset come first. Correcting the
`ready` line does not lift a refusal.

**The port decides, beside the check.** While such an image sets itself up it runs a server for its scripts, which listens on a
socket or on the loopback alone. A check like `exec("pg_isready -U app")` asks that one, and passes. So on the first start of a
container on a new volume the main port has to listen for others too, which the containers engine sees from inside
(`container/first_port.rs`). doze says that it waits for the port. When the check still passes at the end of the block's
`ready_timeout`, counted from when it first passed, the block is awake and a line says that nothing listens on its port. That is
for an image that listens on another port, on its loopback or on a socket on purpose. It is not noted as finished, and not put to
sleep, until the port opens; doze looks for that every half minute or sooner. What needs it is not started before then either, and
`doze up` and `doze status` say what that waits for. While something waits so, doze reads twice a second in the container which
ports listen (`container/fresh_look.rs`), so an app starts within about a second of the port; in an image without `cat` it can
be a quarter of a minute. That holds for a shared container too, in every project that uses it: the
daemon that runs it says so with `share.ready`, and a project's daemon asks again twice a second. A check `tcp()`, or none, asks for the port anyway.

**A block without a `port` is judged by its image's** (`container/no_port.rs`). That holds only for an image that sets itself up once:
it declares the volume as its data and has a folder for scripts of the first start, and the volume is new. It has to run the
image's own program, too: with an `entrypoint` in the block that does not lead to the image's, or a `command` that begins with another
program, it sets nothing up. Such a job, a worker, a tool or any other image is ready with its check, or at once, and nothing is asked about it. The same goes for a `port` that carries UDP.
The image's own program may also be written out (`entrypoint = ["docker-entrypoint.sh"]` with `command = ["postgres"]`) or wrapped
(`sh -c "exec docker-entrypoint.sh postgres"`): it is no job then.

| The image | Its first start |
|---|---|
| exposes ports, and one of them listens for others | is finished when the check passes too. The official images of Postgres, MySQL, MariaDB and MongoDB run their set-up on a socket or the loopback |
| exposes ports, and none listens | is waited for, the block's `ready_timeout` at most (two minutes without one). Then it is awake, and the log names the ports and the ways out: `port = …` in the block, or `doze up --as-is db`. What needs it starts then |
| exposes none, or nobody can tell what listens | is awake with its check, and counts as finished once that run is ten minutes old |

Until it is finished no idle rule puts it to sleep, and `down`, `sleep` and `restart` warn. The ten minutes are a guess: doze sees nothing
of scripts that take longer there, and a stop after that cuts them without a warning. A block with such scripts should name its `port`.

**A wrong `port` is mended by correcting it.** Once the check has passed, or where the port is the check, doze notes which other
ports the program listens on for others (`container/port_meant.rs`), and names them: "nothing listens on its port 5433 yet; it
listens on 5432". What needs it does not wait then. When the block names one of those ports later, its first start counts as
finished, also when it was stopped or refused meanwhile.

**A wrong `ready` line is mended by correcting it, too, while the container runs.** `ready` is doze's own question and no part of the
container. So `doze up`, before it restarts the daemon for a block whose `ready`, `ready_timeout` or `port` alone changed, has the
running daemon ask the container what the block asks now (`container/judged_again.rs`). When the check passes and the port listens
for others (without a `port`, one of its image's), the first start is finished, and the restart is one like any other. When not, `up` says what is missing, stops nothing and
asks again; correct the line once more, and the next question is the new one. An edit that makes another container (its image,
`env`, a volume) can only be had by a restart, and where no port can show that the set-up is over the check alone finishes nothing: `up` waits while the first start is at work, and after that goes on with a warning.

doze can miss that a first start was finished. Then the refusal says that the volume may be whole, and names the reset last.
Where its check passed and nothing was seen to listen, or where nobody saw how it went, it may as well be half made: that is said, and
`doze logs db` is named, which shows whether the set-up was over.

- its `ready` check did not pass in its time, or not before it was stopped though its port was open, and no client came to
  doze's address meanwhile;
- its check passed, but its port was not seen open, nor another one that the block names by now;
- it was stopped in its first second and finished in the time that the stop left it. The engine calls it asleep, or exited,
  from the beginning of the stop. Where the port is the check, a port that was open when it fell asleep finishes it;
- it was started without doze, with `docker start` for example. Only the run of the container that began the first start
  finishes it: another one is ready at once, on whatever is there;
- doze's daemon was killed during it, and it ended before doze looked again.

After a killed daemon a first start that is still at work goes on: the next daemon serves at once and takes the container up as it is.
Only one that it would have to make again, because its block changed meanwhile, is stopped, after two minutes at most to finish, and
`doze up` says so. `doze down` waits for none, and says that it cuts it. One that is stopped while its check still has time was surely not finished, and is refused as
that (`container/first_run.rs`).

At a terminal `doze up` asks, also with `-y`, and Enter changes nothing. Everywhere else, in the app, with `--json`, for a
client's connection and for `wake` and `restart`, it is a failure with those words. `doze status`, `doze why` and `doze doctor --look` say it too, also when doze is
stopped. After a stop that cut one, `doze status` and `doze why` say that at once, and of one that was put to sleep alone that no connection wakes it; whether anything was written is looked at by the
next start. One that somebody else started on a half made volume is awake, and `doze status` says beside it what it runs on.

**Nothing that doze does by itself cuts a first start.** `down`, `sleep`, `off` and `restart` say it before they do, those of
`doze containers` too, and the app asks. Where a stop is only a step of something else, that waits or is left out (`cmd/first_start_waits.rs`):

| What | While a first start is at work |
|---|---|
| `doze up` after an edit of `doze.hcl`, which starts the daemon again | waits for it, and says for what. Ctrl-C leaves everything as it is; `doze sleep db` or `doze down --now` in another terminal cuts it; `doze up --as-is db` ends the wait |
| the same, and only its `ready`, `ready_timeout` or `port` changed | has the container asked that first: goes on when it is finished by it, and else waits |
| the same, and more of its own block changed | waits until its time is over, then goes on, with a line when that cuts it |
| `doze update`, which moves each stack to the new doze | leaves that stack on the old doze, and says so |
| `doze up --take-data` in another folder | is refused |
| other settings for a shared container | are refused; it runs on as it was |
| saving `doze.hcl` or an `env_file`, `doze sync` | stop nothing |

Only that block is held back. What does not need it starts, and what does is named with what it waits for.

doze deletes nothing here by itself, in no case. [decisions.md](decisions.md) says why.

## Stopping

`sleep`, `down`, `restart` and `reset` stop a block in the same way. Its `stop` steps run, ten seconds at most.
Without them, or when they fail, the program is asked with SIGTERM (Ctrl-Break on Windows) and killed after
`stop_timeout`: ten seconds unless the block says otherwise, two minutes at most. A module says for itself how its
program is to be stopped. The whole process group goes, so what the program started goes too. A process that leaves
its group with `setsid` escapes this.

A container that started less than two seconds ago is asked once its `ready` passes, or the two seconds are over
(`container/first_moments.rs`). Most images begin with a shell script that then becomes the program, and until then the
kernel throws the signal away: a database would run on without having heard it, and be killed at the end of its stop time.
`doze down --now` does not wait for that. `doze containers stop` of a container that is in no project keeps Docker's rule:
it asks once, at once.

`doze down` stops blocks before what they need, so an app can write its last to the database. It says what it still
waits for, and it is safe to run twice: a second one only waits. Only `doze down --now` cuts the time short, to two
seconds each, and says what that may cost. A container has its own stop time in the engine, so its daemon asks there for a
stop of two seconds before anything else (`settle::stop_soon`), and kills there what still runs after that
(`settle::cut_short`). A container that is being put to sleep already, by a `doze down` or a `doze sleep` before it, is
the exception: the engine cuts no sleep short, so it goes on there for its own stop time. While the engine answers that is
waited for, 13 seconds at most, a little more than the usual ten. One with a longer time goes on stopping by itself, and is
named, with exit code 1. The command always ends. A daemon that is not gone after 15 seconds is killed, but only the
process that is proven to hold the project's daemon lock at that moment (`state_folder::kill`), and what it left is
stopped as [below](#when-the-daemon-was-killed), still with two seconds each. It waits five seconds for another `doze up`
or `doze down` that has the project's lock, and then goes on without it. Before the kill the lock's second line is compared
too: a daemon that says it is another project's is left alone.

A stop goes on when the `doze down` that asked for it is gone (Ctrl-C, a closed terminal). `doze up`, and whatever else
starts the project's daemon, then waits for it as a second `doze down` does, says for what, and starts the project
(`down::until_stopped`). Ctrl-C ends that wait and not the stop. A `wake`, `restart`, `sleep`, `on`, `off`, `pin` or `task`
that had begun before the stop starts nothing behind it: it says that the project is being stopped, and that `doze up` starts
it again (`cmd/crossed.rs`).

A `doze.hcl` that no longer loads does not keep the project from stopping. Neither does a folder that is gone or does not
answer within five seconds: the project is found by its name in what doze wrote down (`cmd/folder_away.rs`), and its
containers are then not looked at. No data is deleted.

"Stopped" is said only of what was seen to be stopped. The daemon ends also when the containers engine hangs or refuses, so
`doze down` then looks at the containers itself. When one still runs, or nobody can say, it names them, says what to do and
ends with exit code 1. A project that never ran is not asked about. What the daemon could not stop it writes to `run/doze.not-stopped` (`not_stopped.rs`): a container by
its id, those of a module by their label. The next `doze down` stops them once the engine is back, also when `doze.hcl` does
not name them any more, and so does the next `doze up` with those of its blocks.

With `--json` a `down` that ends with exit code 1 for that reason says it of each block in `error.blocks`, for the app and
other programs (`crates/doze-daemon/src/after_stop.rs`):

```json
"blocks": [{"name": "db", "state": "not known"}, {"name": "web", "state": "stopped"}]
```

| `state` | |
|---|---|
| `stopped` | it was seen to be down, or doze's own daemon ended it |
| `still runs` | it was seen to run, and not to stop |
| `not known` | nobody can say: the containers engine does not answer, or the process or container may be another's |

The names are those of `doze.hcl`, and of a container that is not in it any more the container's. One that is shared with
other projects is not there, and neither is one that is off, unless a daemon wrote down that it did not stop. When the daemon itself has not ended in its time, only the blocks that it still
waits for are there. No `blocks` at all: doze cannot say it of any.

In the desktop app a start can be ended on the way: Stop starting, or the switch, ends the `doze up` that runs and then
runs `doze down`. A stop that has taken ten seconds offers Stop it now, which asks first and runs `doze down --now`. The
app never runs either in the project's folder, whose disk may be what hangs.

After a stop that does not end well the app asks `doze --json status`, for at most five seconds, how each block is. The
project is shown as not all stopped, with Stop it again, until the next action on it, and a block is "unknown" only when
doze could not say how it is.

For a daemon that does not answer, Stop it now is offered once that has lasted ten seconds: a pause is no reason to lose
what is not saved.

At the shutdown of a Mac the desktop app makes macOS wait for this: [restart.md](restart.md).

### When the daemon was killed

A program must not stay behind with nobody to stop it, and must never be killed by mistake for another's.

- Every process doze starts is written to `run/backend-<name>.pid` and `run/backend-<name>.pids/`, with its start time
  and how it wants to be stopped. A recorded number is signalled only while it is still the same process.
- On Linux the kernel ends a program when its daemon dies, on Windows a job object does. On a Mac it goes on running.
  The next `doze up` or `doze down` stops what was left in the usual order, each with its own time. It is stopped and
  never taken over: its output went with the old daemon, and so did the port it was told. The one exception is a container in
  its first start, which the engine keeps with its output and its port: there only the process beside it is ended.
- If the container engine does not say within 5 seconds what runs, everything is asked to stop at once, so the wait is
  one stop time and not one for each level. The process beside a container gives the engine 10 seconds to say hello and
  no limit after that, so a database's own stop time is never cut short by it.
- `doze sleep` cannot reach what was left. It names it, puts nothing to sleep and ends with exit code 1 (`cmd/runs_on.rs`).
- `doze status` shows what still runs as `left running` or `stopping`, and says `unknown` where it cannot tell. `doze
  down` fails, with the reason, when it could not ask the engine.
- The app says of such a project that it is not all stopped, and how each service is. It looks again after 2 seconds, then
  ever less often, up to every 30, and when its window shows. It forgets it once nothing is left or the project runs again.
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

After an update the record is an older doze's, and lacks the line of a setting that doze learned about since. That is no
edit (`doze_config::changed_settings`).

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
  120 ms apart find them the same. A save beside a file that never settles is followed all the same, but later: after 1.7 to
  7.9 seconds when it was measured. The file itself is not a save for as long as it goes on.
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

An app may make a file with another name at each start: `out-1798580376.json`, `build-19f3a.js`. Files that come or go are
therefore counted together, for each folder and ending, until the next start: the first after a start, the others, and those
that go. An ending with a digit in it (`core.4711`) is left out of that. From then on such a file is there and counts by itself. A file that somebody adds or deletes at another moment than the app does
is followed at once.

**No app is restarted for ever without a pause**, whatever it does with its files. After ten restarts in a row, each for a
change within two seconds of a start, the next one waits five seconds. What changes meanwhile goes into that start, which then
comes as soon as nothing was saved for five seconds; what changes at the same moment as in the wait before is not taken for a
save. After sixteen such waits each one is twice as long, up to a minute.
`doze status` says how many restarts there were, names the last file and says how long the next one waits. A start that is
left alone for more than two seconds before the next change ends the row (`crates/doze-engine/src/own_files/storm.rs`).

A wait is never longer because the file is saved again meanwhile, and a save of another file ends it. A file that went on
changing during the waits, every two seconds or faster, may be one that somebody saves without a pause. So it is followed once
more when it was left alone for ten seconds. If it then changes at its moment again, it is the app's. No row counts what was
saved after the program ended, or while none of the app's programs wrote anything; macOS and Linux say how much they wrote.

While a restart waits, and when a change is not followed, `doze status` names the file and says that the app runs with older
files. The cure is to leave the file out of `watch` with a pattern such as `"!**/app.log"`. When the app failed, the words that
say why it failed add it.

What this gets wrong:

- A file that is deleted between the start of an app and the first look at its folder, a moment later, restarts nothing.
- An app that writes and closes a file at ever other moments, always later than two seconds after its start, is restarted for
  it each time. The pause after ten restarts in a row is only for changes that come sooner than that.
- Beside an app that writes files with random names, a save can wait up to a minute: when the app writes them all the time or
  over its first seconds, or when the save comes within two seconds of a start. doze cannot tell it from what the app writes.
  `doze status` says that the next start waits, and `doze restart` does it at once.
- Somebody whose editor saves every second or two without a pause gets the pause between restarts too. The last save then
  often runs some seconds later than it would.
- Where files are looked at on a timer, as on Windows, a save that is undone before the next look is not seen. An app that was
  started just between the two runs with what was undone, until the next save.
- Windows does not say how much an app wrote. Somebody who saves one file at the same moment after six starts in a row is
  taken for the app there, though it wrote nothing.
- On Windows a save of the `env_file` of an app that failed less than a second and a half before counts as one that the
  app may have made. The fourth of these in a row waits ten seconds, and the next ones longer.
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
tell from a setting is taken for one: a secret of its own with an `=` and a word after it.

An `env_file` can be a named pipe, as some password managers offer one. Each start of an app, a service or a task reads it
once, and nothing else opens it, so nothing notices a change in it (`crates/doze-engine/src/env_at_start.rs`). A container refuses one, shared or not, for its
variables are compared each time it is looked at. It is not started either with a file that is there and cannot be read: a
database would set itself up without its password, and keep that. A file that is not there gives it no variables, which
`doze lint` says. `/dev/null` is an empty file.

Where the system does not tell, the matching files are looked at every second, and every three after a quiet minute:
on Windows, on a network's disk or a folder shared into a virtual machine, and on Linux when the limit
`fs.inotify.max_user_watches` is reached (one watch for each folder a pattern goes into). `run/doze.log` says so once, with
the reason. One such folder in a project is enough for all of that project.
The restart for a save then begins one to two seconds after it, and up to four after a quiet minute.

## What is written down

| | Where | Kept |
|---|---|---|
| What each block printed | `logs/<name>/r000001.s000.log`, one file or more for each run | 5 runs, 10 MiB a block |
| What woke, slept, failed, and why | `run/journal.jsonl` | 1 MiB, and one older file |
| What the daemon itself did | `run/doze.log` | |

A secret is never written to them by doze. Where a text of a block contains the value of a `sensitive` variable, doze
shows the text as `doze.hcl` has it. What a program prints itself is not looked at.
