# The containers' commands

`doze containers …` and `dzc …` are the same commands (`crates/doze-containers-cli`), and each names itself in what it
says. They look like docker's where they do the same, and take docker's words for a name, a flag and an exit code. This
page is what a script may rely on, and what differs. What the docker CLI itself can do with the engine:
[docker.md](docker.md).

## What is not here

`build`, `cp`, `compose`, `network`, `push`, `login` and the like are for docker's own client: the refusal says so, with the
two lines to type. `stats`, `prune` and `system` name the command here that does it. `rmi` removes one image, `clean` all
that nothing uses. `logs` has `--since` and not `--until`. Ctrl-P Ctrl-Q leaves a `run -it`, not an `exec -it`.

## Exit codes

| | |
|---|---|
| `run`, attached, and `exec` | the program's own |
| 125 | `run` ended before the program began: no such image or network, a name or a port that is taken, a `-p` that cannot be read |
| 126, 127 | the program cannot be run, or is not there. 126 also, with a sentence that says so, when it is not known how it ended, or when it ended with 0 and not all of its output or input came through: never 0 |
| 129 | the terminal closed (SIGHUP) |
| 130 | the person left with Ctrl-C. Also `run` after a second SIGTERM, its container left running |
| 143 | `exec`, or `run -it`, ended by SIGTERM |
| 141 | nobody reads the output any more (`logs -f web \| head -1`). What `run` had started runs on, and that is said |
| 1 | refused, or `doctor` found something that does not work |
| 2 | a wrong command line |
| 4 | nothing by that name |
| 7 | it needs a doze stack that is not running |
| 9 | it needs a yes, and there is no terminal to ask on |
| 10 | the engine or the machine: also an engine that runs and does not answer, and `logs` whose engine went away or whose output broke off |
| 11 | done, but not all of it could be checked. `logs`: shown to its end, and the engine says in it that some is missing |

`-it` needs a terminal. With other input it is refused, as docker does; leave out `-t`.

## Ids

`ps -q` prints a short id for each container, `images -q` a short digest for each image, `volume ls -q` the names. `run -d`
prints the container's whole id on standard output when that is not a terminal, and its sentence on standard error. So
`rm -f $(dzc ps -aq)` and `ID=$(dzc run -d nginx)` do what they do with docker. With every other command `-q` prints
nothing.

## Ctrl-C

- Under `run` it goes to the program. When the program has not ended after a second, that is said. A second Ctrl-C
  leaves it running and names the command that ends it.
- With `-it` every key goes to the program, Ctrl-C too. When nothing at all is written for a second after one, the
  engine is asked whether it answers for this session. If it does, nothing is said. If it does not, that is said, and the
  next Ctrl-C leaves the session and puts the terminal right. An engine that was only slow, and answers again, has that
  said too, and the next Ctrl-C goes to the program.

## Signals

SIGTERM sent to `run` goes to the program as SIGTERM; a second one leaves it running. When the terminal closes (SIGHUP), the
program is told SIGHUP, with `-i` and `-t` too, as docker's client does. A program that ends for it is gone, with `--rm` its
container as well. One that does not (a shell with nobody at its terminal, `sleep`) runs on, as with docker, and the last
line on standard error names the command that ends it. `run` itself ends then; docker's client stays behind.

This holds for as long as the program runs, also when it writes to a file of its own (`exec >/log 2>&1`) and nothing comes
from it any more. A session with a terminal is left by Ctrl-P Ctrl-Q alone, never because its output is over.

A signal that was ignored when the command began stays ignored: `nohup dzc run … > log &` and `nohup dzc logs -f web > log &`
go on after the terminal closes. So does `dzc run … &` in a script, whose shell has it ignore Ctrl-C: SIGTERM ends it. A
session with `-t` needs its terminal, and ends with 129 when that has gone, with a SIGHUP or without.

`exec` ends for each of these and tells its program nothing. The terminal is put right first. `logs -f` ends with 0 for
Ctrl-C and for SIGTERM: both are how it is meant to end.

## An engine that does not answer

Every command says what it waits for. An engine that runs and says nothing for 5 s is an error (10); one that is only
starting has 30 s. `doctor` shows it as a line that failed, and goes on with the others. `kill` gives the machine that the
containers run in 15 s to take the signal, then names `engine stop --force`. When nothing comes of an `exec` or a `run`
without a terminal for 5 s, the engine is asked once whether it is there. A program that is merely quiet is never
ended for it.

## What needs you

`status` and `doctor` say what the engine says needs a person: a container that keeps exiting, a port that is taken, a pull
that failed. Each says what it is and the way on, with a command where there is one. In `doctor` it is a warning and changes
no exit code. One of a kind that this program does not know, from a newer engine, is said in the engine's words. With
`-o json` they are `needsYou`: `message`, `fix` and `since`. The live view shows them on its engine page.

## Another version of the engine

While containers run, `install` only puts the new engine beside the one in use. To switch now: `dzc sleep --force`, then
`dzc install`, then `dzc start NAME` for each container that ran. The first one started starts the virtual machine; without
that nothing begins, also not what has `--restart always`. Containers of a doze project are started by doze when they are
used.

`sleep` comes first because the virtual machine belongs to the engine that started it. An engine that finds one at work
takes it over with its containers, and what the new version repaired inside it does not hold there. `status`, `doctor` and
the app say so until that machine ends.

An engine that somebody started by hand has to be stopped (`dzc engine stop`): asleep it still answers at its socket.

## Output

A reader that is slow slows the program in the container; what waits is at most a quarter of a megabyte here. No other
program is started to learn the terminal's size, and there is no size when no stream is a terminal.

A stream that breaks is not one that ends: what came is shown, one line on standard error says why the rest did not, and the
exit code is not 0. The engine says so itself where it can: in a frame of kind 3, as Docker has it, or in a last
sentence on standard error or in a terminal's output, which is shown too. Only its exact words count. A line of a program's
own that begins with `doze-containers: ` is output like any other. The same holds for standard input that cannot be read to
its end, and for output that cannot be written (a full disk). When macOS is short of memory for sockets and refuses a read,
it is made again. A write that it refuses is never made again, for some of it may have gone: that connection ends, and it is
an error. An output that is only full is waited for.

`logs --since` works on whole lines, however long they are.

## Between two tries

A container that its restart policy is about to start again is `restarting (1)`, with the code it last ended with, and is
listed without `-a`. From its third failure within a minute the list also says how often it failed.

`stop` ends that. The engine (as of 0.1.13) answers there that the container is already stopped, and starts it again all the
same, so `stop` starts the container and stops it at once: its program runs once more for a moment.

With `--restart on-failure:3` it is started three times more. Until its third failure the list shows it as `exited (1)`
between two tries, because the engine does not yet say that it keeps failing, and `stop` ends the tries there too. Once the
last try has failed it is `exited (1)` for good, and `stop` says that it was already stopped.

## Volumes without a name

An image with `VOLUME`, or `-v /data`, makes a volume with no name, and `rm` keeps it: it may be a database. `rm` says which
one stays, with its size and the command that removes it. `clean --volumes` says of each which container and image it was
made for. The engine forgets that with the container, so `rm` notes it in `containers/left-volumes.json` in doze's home.
What the app, the live view or docker removed is not noted, and is listed without.

## `-o json`

One document of the `doze/v2` format on standard output, or one a line for a stream. This is the output to read from a
program; the tables are for people and change.

- Names are camelCase and carry their unit: `memoryBytes`, `intervalMs`. Times are RFC 3339 in UTC.
- What is not known or was not asked for is absent, never `null`.
- `schema` and `kind` are in every document. A list is `{"kind": "List", "items": […]}`.
- An error is a document on standard error, with `code`, `message`, `exit` and `fix`, also for a wrong command line.
  `-o json` with `-q` is refused in words.
- `state` is doze's word (`awake`, `waking`, `dozing`, `asleep`, `restarting`, `exited`, `created`, …), `dockerState` docker's.
  A program that has to know them all goes by `dockerState`.
- `inspect` adds `request`, what the container was made with, in docker's words: `"network": "bridge"`,
  `"restart": "on-failure:3"`, `"mounts": [{"type": "bind", "source": …, "target": …}]`,
  `"ports": [{"host": 8080, "container": 80, "proto": "tcp"}]`. A field that was not asked for is absent, and so is one that is
  0, empty or false.
  `crates/doze-containers-cli/src/render/asked_document.json` has every field.
