# The containers' commands

`doze containers …` and `dzc …` are the same commands (`crates/doze-containers-cli`), and each names itself in what it
says. They look like docker's where they do the same, and take docker's words for a name, a flag and an exit code. This
page is what a script may rely on, and what differs. What the docker CLI itself can do with the engine:
[docker.md](docker.md).

## What is not here

`build`, `cp`, `compose`, `network`, `push`, `login` and the like are for docker's own client: the refusal says so, with the
two lines to type. `stats`, `prune` and `system` name the command here that does it. `rmi` removes one image, `clean` all
that nothing uses. `logs` has `--since` and not `--until`.

## Exit codes

| | |
|---|---|
| `run`, attached, and `exec` | the program's own |
| 125 | `run` ended before the program began: no such image, a name or a port that is taken, a folder that is not shared |
| 126, 127 | the program cannot be run, or is not there. 126 also when the engine does not say how it ended, with that sentence |
| 130 | the person left with Ctrl-C |
| 141 | nobody reads the output any more (`logs -f web \| head -1`). What `run` had started runs on, and that is said |
| 1, 2, 4, 9, 10 | refused; a wrong command line; nothing by that name; it needs a yes; the engine or the machine |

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
  next Ctrl-C leaves the session and puts the terminal right.

## Between two tries

A container that its restart policy is about to start again is `restarting (1)`, with the code it last ended with. It is
listed without `-a`, and the list says how often it failed in the last minute. `stop` ends that. The engine (0.1.11)
answers there that nothing runs, and starts it again all the same, so `stop` starts the container and stops it at once.

`--restart on-failure:3` reads as restarting only while the engine says that it keeps failing: whether its tries are used
up is not known.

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
- An error is a document on standard error, with `code`, `message`, `exit` and `fix`.
- `state` is doze's word (`awake`, `asleep`, `restarting`, `exited`), `dockerState` docker's.
- `inspect` adds `request`, what the container was made with, in docker's words: `"network": "bridge"`,
  `"restart": "on-failure:3"`, `"mounts": [{"type": "bind", "source": …, "target": …}]`,
  `"ports": [{"host": 8080, "container": 80, "proto": "tcp"}]`. A field that was not asked for is absent.
  `crates/doze-containers-cli/src/render/asked_document.json` has every field.
