# Names for containers

Every container doze's engine runs on a Mac gets a name under `.doze`, and you can open it in a browser by that name.
You don't need `-p`.

```sh
docker run -d --name web nginx
open http://web.containers.doze          # https://web.containers.doze works too, trusted
psql -h db.containers.doze -U postgres   # any port the container exposes, by its name
```

## What it needs

macOS sends no `.doze` lookup anywhere until it is told to, so names are set up once per Mac:

| Part | Where | What it is for |
|---|---|---|
| A rule for `.doze` lookups | `/etc/resolver/doze` | macOS asks doze for `.doze` names, and for no others |
| The network helper | `/Library/LaunchDaemons/dev.doze.netd` | starts with the Mac, answers those lookups, carries `db.containers.doze:5432` to the engine, and answers `http://` and `https://` by name while no other doze program does. It runs as you, not as root, once its network is up |
| The repair helper | `/Library/LaunchDaemons/dev.doze.fixd` | puts the two above right later without asking for a password again |
| Doze's certificate | System keychain | `https://` names are trusted. It is made on your Mac and its key stays there |

- **With doze**, `doze doctor` or the app sets this up.
- **With the engine alone** (`brew install doze-dev/tap/doze-containers`), `dzc install` offers it: it says what it
  changes, who asks for the password, and asks. Your Mac password is asked once in the terminal, then macOS asks in its
  own window whether to trust the certificate. Say no and nothing is changed. If only the certificate cannot be trusted
  (over ssh, macOS has no window to ask in), names are on over `http://` and `dzc doctor` tries the rest again. `dzc doctor` offers it again whenever you like, and mends it.
  The first plain `dzc` never asks; it says in one line how to turn names on. Nothing is asked in a script or a pipe.
- **Both on one Mac** share one setup. Install doze later and it takes over the same helper; install `dzc` later and
  nothing changes. A newer helper is never replaced by an older one, and `dzc` leaves an older doze's helper to that doze
  while Doze.app or `doze` is on this Mac: update doze to update it. With doze gone, `dzc` updates the helper itself.
- **Under `sudo`** `dzc` goes on as you, so nothing of yours ends up root's; it needs no `sudo`, and asks for your password
  itself.
- **`dzc uninstall`** takes all of it away, unless something else uses it: doze, its AWS or Kafka program, a project, or a
  doze that set the names up and is still installed. Then it stays, and `dzc uninstall` says who uses it. `doze uninstall` ([its page](../uninstall.md)) keeps the names for
  `dzc` in the same way.
- **Without it**, containers work at their published ports. `dzc`, its live view and `dzc open` then show and use
  `localhost:PORT` in place of a name that would not answer. `dzc doctor` says why and what to do.

Containers already running when names are turned on have theirs the next time they are listed. None is restarted. An
engine from before 26 December 2026 cannot give a running container a new address: `dzc` then shows it at `localhost`
until it is started again.

## What you get

| | doze | OrbStack | Kiri |
|---|---|---|---|
| Container name | `web.containers.doze` | `web.orb.local` | `web.kiri.local` |
| Compose service | `api.shop.containers.doze` | `api.shop.orb.local` | `api.shop.kiri.local` |
| Without `-p` | yes: the ports it exposes, through the engine | yes: by the container's own IP (the "direct IP access" setting) | the README says every container; it does not say how |
| Port-less `http://` | yes; the web port is found on the first connection | yes; the web port is found on the first connection | yes |
| `https://` | yes, from doze's own certificate authority | yes, from its own | yes, from its own |
| HTTPS-only containers | found, then reached over TLS | needs `:https` in its label | not documented |
| Extra names | `dev.doze.domains=api.containers.doze,docs.containers.doze@8080` | `dev.orbstack.domains=foo.local,bar.local@80` | not documented |
| Names under a name | always: `v2.web.containers.doze` reaches `web` | always (`*.web.orb.local`) | not documented |
| Fix the web port | `dev.doze.http-port=8080` (or `8443:https`) | `dev.orbstack.http-port` | not documented |
| Index of what runs | `http://containers.doze` | `http://orb.local` | not documented |
| Turn names off for one container | `dev.doze.names=off` | not documented | not documented |
| A sleeping container | woken by the first connection (and started early by the name's lookup) | containers don't sleep | the VM sleeps after 60 s and wakes in about 0.15 s |

Kiri's column is taken from its README alone (github.com/libracoder/kiri). OrbStack's is from
docs.orbstack.dev/docker/domains.

## How it works

- **Names.** The engine adds each container's name to doze's names and removes it when the container stops. A name
  that no container holds is unknown, as any misspelt name is. The exception is `containers.doze` itself, which is
  the index.
- **Ports without `-p`.** Each port the container exposes (the image's `EXPOSE`, or `--expose`) gets a listener of the
  engine on doze's network. `db.containers.doze:5432` reaches that listener, and the engine carries the connection
  into the VM. Only this Mac reaches it: never your LAN.
- **The web port.** On the first browser connection, the engine lists the ports the container listens on and asks
  each, in turn, whether it speaks TLS and then whether it speaks HTTP. The first that answers HTTP is used; failing
  that, the first that answers TLS. The asks carry the user agent `doze-port-detection`, so you'll see them in the
  container's log. The answer is kept until the container starts again. If nothing answers, the page says which
  ports listen and how to name one.
- **Sleep.** A container that sleeps keeps its name. The lookup starts its VM early, and the connection wakes it.
  `doze containers sleep web` (`dzc sleep web`) puts one to sleep now instead of when it is next idle. Sleep is not
  stop: a stopped container loses its name and stays off until it is started again. Only a container something can
  wake is put to sleep: one with a name or a published port. One a doze stack runs is put to sleep by its stack's
  daemon, as `doze sleep <block>` in the stack's folder does, never by the engine behind the stack's back; with doze not
  running that stack it is refused (exit 7, `doze up` there). `dzc` on its own reaches no stack and says what to
  type. With no name, `sleep` puts the whole engine to sleep.
- **Stop and start a stack's.** A container a doze stack runs is not stopped behind its stack's back: the stack would
  read the exit as a crash, start it again at the next connection (or mark it failed without a published port). Its
  page offers Turn off and Turn on where a container of your own has Stop and Start, and `doze containers stop` and
  `start` ask the stack's daemon, as `doze off <block>` and `doze on <block>` (then `doze wake <block>`) do in its
  folder. Off, it stays off until it is turned on. With doze not running that stack nothing is sent (exit 7, `doze up`
  there); `dzc` on its own reaches no stack and says what to type.
- **Remove a stack's.** Removing does not keep it gone: the stack makes it again at its next `doze up`. Its Remove…
  (and ⌘K's "Remove post-mail…") says so and offers Turn off, the way to keep it gone for the stack's run; Remove
  stays as the second answer, behind the Undo bar. `doze containers rm` and `dzc rm` still remove it, asked by name,
  and say the same, with `doze off <block>   (in <stack>)` to keep it gone.
- **From another container.** A container reaches any `.doze` name (another container's, a stack's service, the front
  door's `https://`) as a program on this Mac does: the engine carries the connection out to the Mac. Add the label
  `dev.doze.ca=true` to trust `https://`.

## Labels

| Label | Example | What it does |
|---|---|---|
| `dev.doze.domains` | `api.containers.doze,docs.containers.doze@8080` | Adds names. Each must be under `containers.doze` or under the container's own name. It can't be a stack's name (`api.shop.doze`), a doze service's (`aws.doze`), `containers.doze` itself, or a name under another container's. At most 16 are read. A refused name is said in `docker inspect`'s view of it and in the engine's log. |
| `dev.doze.http-port` | `8080`, `8443:https` | Fixes the web port, so nothing is probed. |
| `dev.doze.names` | `off` | No name. Ports are then reached only where the container publishes them. |
| `dev.doze.ca` | `true` | The container trusts doze's certificate authority, so it can call `https://*.doze`. |

## What it does not do

- **UDP by name.** The name carries TCP only. Publish UDP ports with `-p`.
- **Unlisted ports.** Ports a container neither exposes nor was found listening on, when the first browser came, are
  not reachable by name. Add `--expose`.
- **Ports bound to the container's own loopback.** These are not reached. The same is true under Docker.
- **Without a front door.** Port-less names need a doze program answering `http://` by name: the network helper, the
  Doze app, or a stack that is up. A helper from before version 9 does not, so there `web.containers.doze:<port>` is
  shown until the app opens, a stack runs, or the helper is brought up to date (`doze doctor`; `dzc doctor` where there
  is no doze).
- **Linux.** Containers have no `.doze` names there, with doze or with the engine alone: the names belong to one person,
  and the Linux engine is a system service. Published ports (`-p 8080:80`, then `localhost:8080`) work as they always
  do, and containers on one network reach each other by name. A doze stack's own names (`web.shop.doze`) work on Linux.
- **Two people on one Mac.** The names are one person's at a time. For another person's, or another `DOZE_HOME`'s,
  `dzc doctor` says whose they are and changes nothing.
- **Speed limit.** Names travel through the engine, at about 1.2 GB/s over all connections. For bulk transfers, a
  published port's NAT road is faster.

## Measured

On this Mac (macOS 27), with a throwaway engine and zone, 9 December 2026, load 4 to 5.

From the name's lookup to the first byte of the page, after the container slept and its VM stopped (`first-byte.sh` in
doze-containers, five rounds each):

| A published port (`-p`) | No `-p`, first connection (the web port is found) | No `-p`, later connections |
|---|---|---|
| 215 to 317 ms, median 220 | 316 ms | 212 to 235 ms, median 216 |

Finding the web port costs about 100 ms, once per start. After that a name without `-p` is as quick as a published port.

From inside a container, to nginx in another container, 300 requests each, median time to first byte:

| By `host.docker.internal:<port>` | By its name and port | `https://` by its name, through the front door |
|---|---|---|
| 0.54 ms | 1.86 ms | 48 ms (a new TLS handshake each time) |

macOS's own cache:

- A removed container's name stops resolving on this Mac 14 to 16 s after it goes. The zone says so at once; macOS
  keeps the last answer for its 10 s lifetime and a little more.
- A name looked up before its container existed stays unknown for about 75 s after it starts. The zone answers at
  once, and its "no such name" may be kept for only 1 s, but macOS keeps it longer. Look the name up after
  `docker run`, not before.
