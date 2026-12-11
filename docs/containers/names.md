# Names for containers

Every container doze's engine runs on a Mac gets a name under `.doze`, and you can open it in a browser by that name.
You don't need `-p`.

```sh
docker run -d --name web nginx
open http://web.containers.doze          # https://web.containers.doze works too, trusted
psql -h db.containers.doze -U postgres   # any port the container exposes, by its name
```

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
- **Without a front door.** Port-less names need a doze program holding the front door: the Doze app, or a stack that
  is up. A CLI-only install with no stack up gets `web.containers.doze:<port>` until one runs. `dzc` shows the port in
  that case.
- **Linux.** There are no names for containers yet: the registry is one person's, and the Linux engine is a system
  service.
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

## Open questions (for the owner)

### Should a stack's names be on when doze.hcl does not say?

Today a stack gets `.doze` names only with `defaults { names = true }`. Without it, every instance listens on
`127.0.0.1` at its own port. Two stacks up at once then share one address. Found 9 Dec: the `post` example stack (no
`names` setting) clashed with shop's Mailpit on 8025, and could not take port 80. A container block that reads another
instance's address only reaches it by name, so `doze lint` and `doze up` warn about it with names off. Containers in
the engine are named whatever the stack says.

What the others do by default:

- **OrbStack:** every container has `<name>.orb.local` with no setting and no published port; its own CA serves
  https. Domains can be switched off in its settings, but on is the default.
- **Kiri:** every container has `<name>.kiri.local`, and a Compose service `<svc>.<project>.kiri.local`, with no
  setting (its README; it documents no way to turn them off).
- **Docker Desktop and Colima:** no names; published ports on `localhost` only, so two projects clash on a port
  exactly as two doze stacks do today.

Recommendation: **names on by default where doze's network is set up** (`doze dns-setup` has run), and `127.0.0.1`
with ports only where it is not, or with `names = false`.

- Each stack's instances get addresses of their own, so two stacks never clash on a port, and `:80`/`:443` are the
  front door's.
- It matches OrbStack and Kiri, and what a container in the stack already needs to reach the others.
- Costs:
  - A stack whose code or notes use `localhost:<port>` may need its addresses changed: with names on, an instance is
    reached at its name. Whether `localhost:<port>` also keeps answering was not checked for this note.
  - A machine without the network setup behaves as today.
  - Who decides: the owner. It changes what `doze init` writes and what a stack with no setting does.
