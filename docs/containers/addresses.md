# How a container is reached, as every surface says it

Every surface that shows a container says how to reach it the same way, from one place in the code
(`doze-containers-view`'s `address` module). This page is the rule; the code and its tests hold to it.

## The address

A container's address is its `.doze` name, with the port a person would type after it.

| The container | Its address | Why |
|---|---|---|
| A web server (nginx; the engine found its web port, or it serves 80 or 443) | `web.containers.doze` | http and https by name go through doze's front door, which finds the web port: no port to type |
| Anything else (postgres, redis, mysql, mongo, an API on 3000) | `db.containers.doze:5432` | the container's **own** port, the one its image is known by: 5432, 6379, 3306, 27017. Never 80 |
| A Compose service | `api.shop.containers.doze:8080` | the same rules |
| A stack's container | `mail.post.doze` | the stack fronts its block's port as http through the front door, by the stack's name (a known database, or a block whose `url` is not http, at its name and port: `db.post.doze:5432`). The port the engine publishes for it is the stack's plumbing on 127.0.0.1, picked at random: never shown, not even under Published. With the stack's names off, `localhost:28918`: the port the stack serves it on, as the stack's running doze says. `-` when no doze answers for it, and always in `dzc`, which knows no doze: the engine knows only the container's own port. The list then says that names are off |
| A container several stacks share (`shared = true`) | `db.shop.doze:5432` in the stack shop, `postgres-18.shared.doze:5432` on its own page | each stack has its own name for it, made of its block and the stack, as for a container of its own. All of them, and the one name every stack has (`postgres-18.shared.doze`), are names of the one container: the same server, the same data. Beside the stack's own name stands `shared as postgres-18` |
| No name (names are off for it, or not set up on this machine: [names.md](names.md)) | `localhost:15432` | the published host port, the only way in; said as "no .doze name" where there is room |
| No name and nothing published | `-` | nothing on this Mac reaches it |

Every port in the address answers at the name. The engine listens at the name on each TCP port the container
exposes (its image's `EXPOSE`, `--expose`) or publishes, except 80 and 443, which are the front door's (decision
0023 in doze-containers, amended 9 Dec). `nc -z db.containers.doze 5432` with no `-p` is the e2e's check 8d.

A container with several ports shows one, its primary: a published one first (the person asked for it), else the
lowest it exposes. The rest are listed where there is room (`+1` in a table, each on its own line on a page, all in
JSON).

Which container is a web server is not guessed from its port number (an API on 3000 is reached at `:3000` until the
front door has found it serves http). It is web when the engine found or was told its web port
(`names[].port`), when it serves 80 or 443, or when its image is a known web server (nginx, httpd, caddy, traefik). A
known database is never web, whatever port it has.

**When nothing holds the front door** (no Doze app open, no stack up, and a network helper from before version 9), http by name has nowhere to go. A web
container's address is then its name with its published host port (`web.containers.doze:18480`, which the network
still carries), else its name alone with that said beside it. Other containers are unchanged: their ports never
needed the front door.

## Which 127.0.0.1 ports a stack takes

A stack takes a port on 127.0.0.1 only when its doze.hcl fixes that port for 127.0.0.1. Which stack starts first
never decides who has a port.

| The block | With names on | With names off |
|---|---|---|
| `app`, `service` with `port = 3000` | its name, and also `127.0.0.1:3000` (from habit: `localhost:3000`) when nothing else holds it | `127.0.0.1:3000` |
| `container` with `port = 8025` | its name only (`mail.post.doze`): `8025` is the image's own port, not a port on this Mac | `127.0.0.1:8025`, its address |
| `container` with `host_port = 18025` | its name, and also `127.0.0.1:18025` | `127.0.0.1:18025` |
| `module` | its name and its port | `127.0.0.1` at its port |

"With names on" is a machine that was set up for names (`doze dns-setup`), and a stack that does not say `names = false`.
Where the machine was not set up, every block is at `127.0.0.1` at its port, as with names off, and `doze up` says so in one
line. All the cases: [port/names/default.md](../port/names/default.md).

### The names of a shared container

```hcl
stack = "shop"

container "db" {
  image  = "postgres:18"
  port   = 5432
  shared = true
}
```

- Shop's apps get `db.shop.doze:5432` from `container.db.address`, `.host`, `.url` and `$HOST`, and `doze status`,
  `doze env`, `doze connect` and the app say the same.
- `postgres-18.shared.doze:5432` leads to it as well, for every stack and program on this machine.
- A stack's own name is there while the stack is up. After `doze down` it leads nowhere; the common name stays.
- Take `shared` out, and at the next `doze up` `db.shop.doze` is shop's own container.
- When another program already has `db.shop.doze`, `doze status` says which, and shop uses the common name. The same goes for
  two blocks that make one name (`my_db` and `my-db`).
- With names off, or where they lead nowhere, it is `127.0.0.1` and a port, and there is no second name.
- A web server's page opens at both, `https` too.

### A service with a web page beside its port

```hcl
service "mailpit" {
  run     = "./mailpit --smtp $HOST:$PORT --listen 127.0.0.1:8025"
  port    = 2525
  console = "http://127.0.0.1:8025"
}
```

A `console` at `127.0.0.1`, `localhost` or `[::1]` with a port is the service's web page, and its plain name leads there:

- `http://mailpit.shop.doze` (and `https`, where doze's authority is trusted) is the page, which is what Open opens, with the
  path that `console` gives. `mailpit.shop.doze:2525` is the service's `port`, whatever it speaks.
- A visit wakes the service and keeps it awake, as a connection to its port does.
- Doze listens for the name on a port of its own. `127.0.0.1:8025` stays the program's.
- With names off, with `direct`, or without a `port`, there is no such name: Open opens the `console` as written, and a visit
  there does not wake the service.
- A `console` on another host is never fetched. The name leads to the `port`, as for a service without one; so it does for a
  `console` at port 80 or 443, where the front door itself listens.
- An `app`'s name is the app, also when it has a `console`.

### A container with more ports than one

```hcl
container "rabbitmq" {
  image = "rabbitmq:4-management"
  port  = 5672
  url   = "amqp://$HOST:$PORT"

  port "web" { port = 15672 }
}
```

Every port is at the container's one name: `rabbitmq.shop.doze:5672`, `rabbitmq.shop.doze:15672`. With names off they are
`127.0.0.1:5672` and `127.0.0.1:15672`.

- The plain name, `http://rabbitmq.shop.doze`, is the container's page, which is what Open opens: a port called `web`, else
  the main port when it speaks http, else the first `port` block that does. A block does unless it carries UDP or its `url` says
  something else. A port 80 is the page whatever it is called, as `http://<name>` is port 80.
- A connection to any of them wakes the container, and any open one keeps it awake.
- It is ready when its main port listens; with a `ready` of its own, when that says so. The others hold no start: a connection
  to one waits until it listens. When one still does not 20 seconds after the container is up, doze says so and names it:
  `doze status` beside its address, `doze why`, `doze url` of that port (beside the address, which it prints all the same) and
  the app's page of the container. Take it out of doze.hcl, or use an image that opens it. It is no failure, and it is not
  said any more once the port listens.
- `doze status` has a line for each, `doze url rabbitmq.web` prints one, and in doze.hcl it is
  `container.rabbitmq.ports.web.url` (`.address`, `.host`, `.port`).
- `host_port` in a `port` block means what it means on the container.
- Port 443 is refused on such a block where there are names, for the front door answers there; so is 80 beside a main port that
  has either, and for what is not http.

### A web server on port 80 or 443

An nginx with `port = 80` simply works, with names on: it is at `http://web.shop.doze`. doze's front door listens on 80 and
443 for every name, so where a name's address can be bound (Linux, or a Mac that was not set up) doze listens for the
container on a port that nobody sees, and the front door brings there what comes for its name.

- `web.shop.doze:80` is its address, in `doze status` and for an app that uses `container.web.address`. The front door answers
  there, so it carries http, not another protocol.
- `port = 443` is a server that speaks TLS. At `https://web.shop.doze` the front door answers with doze's certificate, and
  speaks TLS to the server, whose own certificate it does not check. On a Mac that is set up the address is the
  container's own, and so is the certificate.
- `127.0.0.1:80` is the front door too. It knows names only: `http://localhost` is no container's, whatever its block says.
  With `port = 80` in an app, or `host_port = 80` in a container, `doze status` says "by name only".
- What is not a web server (a database image, a `url` that is not http) cannot have these ports: it is refused, with
  the reason.
- On a Linux machine that was never set up, a user may not have port 80 at all. The refusal says so, and that
  `doze doctor --fix` changes it.
- When a program that is not doze has port 80, there is no front door, and the container is refused with that address.

Before the rule above a stack container also took `127.0.0.1` at its `port` whenever that was free. After a restart
the `post` stack came up before `market`, its `mail` container took `127.0.0.1:8025`, and market's `mailpit`
service (`--listen 127.0.0.1:8025`) then failed at every start. Now a container takes no `127.0.0.1` port unless
its block gives `host_port`.

Two stacks can still fix the same port: two apps with `port = 3000`, or a `host_port` and another stack's
`console = "http://127.0.0.1:8025"`. Then the stack that starts second cannot have it. This is not settled by start
order in silence:

- Two blocks of one doze.hcl: `doze lint` and `doze up` name both when a `host_port` is also another block's, with a
  port that no block has.
- `doze doctor` lists every port two stacks fix on this Mac (`ports: 127.0.0.1:8025`), with both blocks and how to
  move one.
- A start that fails on "address already in use" says who holds the port, first in its error:
  `127.0.0.1:8025 is held by post's mail`. That is another stack's instance (asked of that stack's daemon), this
  stack's own, or the process that listens there (`nginx (pid 77)`).
- The daemon's log says when an app could not also have `127.0.0.1` at its port, and status shows it as
  `by name only: 127.0.0.1 has this port taken`.

## What is not the address

- **A published port** is a door on this Mac, not the address. It is shown on its own, as `localhost:18480 → 80`
  (this Mac's port, then the container's), under **Published**, never under an address heading. Lists leave it out;
  the container's page, the live view's details and JSON have it.
- **A port the engine picked** (`-p 80` with no host side) is never shown: it changes at every start.
- **The front door's route port** (the high port a name's http route listens on) is the engine's plumbing: never
  shown, not even on the names index page.

## The ports it listens on

An engine that learns which TCP ports a container listens on (`listening` in its view: those on every address or one
of its interfaces, not its loopback alone) has them said on the container's page and in the live view's details,
each with where it is reached (`doze-containers-view`'s `listening` module), under **Listening on**:

| The port | Said |
|---|---|
| one its name answers on (`names[].ports`, or exposed, or published) | `reach it at api.blog.containers.doze:3000` |
| the web port the front door found, or a web server's 80 or 443, while a doze program holds the front door | `reach it at http://web.containers.doze` |
| published with a fixed host port, no name | `reach it at localhost:15432` |
| a stack's container's port it serves | its stack's address; any other port is the stack's own business |
| the web port, or a web server's 80, while nothing holds the front door | `not reached now: http by name needs doze's front door (doze's network helper, the Doze app, or a stack that is up)` |
| anything else | `not reached from this machine`, and what would: `--expose 9229`, or `-p 9229` without a name |
| on its loopback alone (`loopback_only` in its view: a dev server on 127.0.0.1) | `inside the container only (127.0.0.1): nothing outside it reaches this. Start the server on 0.0.0.0 (for Vite, --host).` |

A sleeping container shows the list from before it slept (nothing is woken to ask), and says so. An engine that does
not send the list shows nothing: no port is guessed.

A port on its loopback alone is reached by nothing outside the container, by name, by a published port or by the
front door, so it is said as such with the switch that starts the server on every address. The switch for a
well-known server comes from a rule table (`doze-containers-view`'s `loopback` module): a word of the container's
own command (`vite`, `flask`, `runserver`), or else a default port no other common server uses (5173, 4200, 8888,
9229); a port everyone uses (3000, 5000, 8000, 8080) names none, and the sentence ends at "0.0.0.0". A running
container whose every port is on loopback says `listens on loopback only` beside its state word in the list. An
engine that does not send the loopback list says nothing of it: its page reads as before. Nothing offers to publish a port: the engine has no operation that
publishes one on a running container.

## Headings and words

- A column of addresses is headed **ADDRESS** (CLI, live view) or **Address** (pages). **PORTS** is not used: it held
  names.
- **Published** heads `localhost:18480 → 80` mappings and nothing else.
- **Connect** heads a command that connects (`psql -h db.containers.doze -p 5432 -U postgres`); the live view's key for it is `⏎ how to connect`.
- The list's last column is **PART OF** (`shop · compose`, `market · stack`): it held stacks as well as Compose projects under PROJECT.
- Home's "Also on this machine" lists other doze programs' names; the containers engine's are in the Containers section with their addresses, not repeated there.

## Every surface

| Surface | What it shows |
|---|---|
| `doze containers` / `dzc ps` | ADDRESS: the address, `+N` for its other ports |
| `--json` / `-o json` | `address` (as shown), `url` (web only, with its scheme), `addresses` (every port at the name), `published` (`{host, container, proto}`, fixed host ports only) |
| Live view (`top`) | ADDRESS column, sorted as words; a narrow window first gives up other columns, then cuts the zone (`db…:5432`; a container with no name keeps `:15432`), then drops MEM, so an address is never cut mid-port; ⏎ on a web server opens it, on anything else says how to connect |
| Live view, details | `address`, `also at` (each other port), `published`, `connect`, `listening on` rows; `c` and ⏎ say what they did on the second row |
| `c` (copy) in the live view, Copy in the app, ⌘K "Copy the address" | exactly what is shown; a web address with its scheme (`http://web.containers.doze`) so it pastes into a browser |
| `open` (CLI), ⏎ in the live view | web: the browser, at the URL. Anything else: no browser; prints the address and how to connect, fitting the image when known (`psql`, `redis-cli`, `valkey-cli`, `mysql`, `mongosh`), else `nc -vz host port` |
| The app's Containers list and Home | the address |
| The app's container page, Reach it | Address (copy), Also at, Published, Connect, Listening on, From containers, Volume |
| ⌘K | "Copy the address of db" copies the address; typing a port (`5432`) finds the container it belongs to |
| The names index (`http://containers.doze`) | each name with its ports as addresses (`db.containers.doze:5432`), its http and https links; the route port left out |

## Prior art

- OrbStack names every container `name.orb.local` (`service.project.orb.local` for Compose); "port numbers are not
  needed for web services", found at the first connection; "you can still use ports when referring to other
  services, e.g. `database.stack.orb.local:5432` for Postgres". Its `orb.local` page links what runs.
  (docs.orbstack.dev/docker/domains)
- Kiri names every container `name.kiri.local` with a reverse proxy for http, and opens `http://web.kiri.local` after
  `-p 8080:80`.
- Docker's `PORTS` column holds `0.0.0.0:8080->80/tcp`: mappings, which is what the word means. doze keeps that
  meaning for **Published** and does not use the word for names.

## Not done

- UDP by name (the network carries TCP): a UDP-only container shows its published host port.
- An engine older than the one that reports `names[].ports` says only the ports in the request (`-p`, `--expose`);
  an image's own `EXPOSE` (postgres's 5432 with no `-p`) is then unknown, and the address is the name alone.
