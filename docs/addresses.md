# Which address is shown

One container or block has one address, and every list, page and command shows the same. This page is the rule. The code is
`doze-containers-view`'s `address` module for containers and the daemon's snapshot for a project's blocks. How
names work is in [names.md](names.md).

## The address

It is what a person would type: the name, and a port where one is needed.

| | Shown as | Why |
|---|---|---|
| A web server | `web.containers.doze` | http and https by name go through the front door, which finds the port |
| Any other container | `db.containers.doze:5432` | the container's own port, the one its image is known for |
| A Compose service | `api.shop.containers.doze:8080` | the same rules |
| A block of a project | `mail.post.doze`, `db.post.doze:5432` | the project's name for it. The port that the engine published for it is private and never shown |
| A shared container | `db.shop.doze:5432` in the project, `postgres-18.shared.doze:5432` on its own page | two names of one server |
| No name | `localhost:15432` | the published port is the only way in |
| No name and nothing published | `-` | nothing on this computer reaches it |

Whether a container is a web server is not guessed from its port. It is one when the engine found or was told its web port,
when it serves 80 or 443, or when its image is a known web server. A known database never is.

With several ports the first published one is shown, else the lowest one exposed. The others are `+1` in a list and listed on the page.

Not an address: a **published port** (`localhost:18480 → 80`) has a heading of its own, and a port that the engine picked at random is shown nowhere,
for it changes with every start.

## Which ports on `127.0.0.1` a project takes

Only the ones its `doze.hcl` asks for. Which project started first must never decide who has a port.

| Block | With names | Without names |
|---|---|---|
| `app`, `service` with `port = 3000` | its name, and `127.0.0.1:3000` if that is free | `127.0.0.1:3000` |
| `container` with `port = 8025` | its name only: 8025 is the image's port, not one of this computer | `127.0.0.1:8025` |
| `container` with `host_port = 18025` | its name, and `127.0.0.1:18025` | `127.0.0.1:18025` |
| `module` | its name and port | `127.0.0.1` and its port |

Two projects can still both ask for one port. `doze doctor` lists such a pair. A start that fails for it names who has the
port, whether that is another project's block or another program.

## Ports beside the main one

A `port "web" { port = 15672 }` block is another listener at the same name, `rabbitmq.shop.doze:15672`. The main port decides when the
container is ready. A second port that nothing opens within 20 seconds is said and is no failure. The plain name leads to
the port called `web`, else to the first that speaks http.

A `service` with a `console = "http://127.0.0.1:8025"` has its web page at its plain name, and a visit wakes the service.

Ports 80 and 443 belong to the front door at every address. A web server on one of them is reached through it, by name. Anything that
is not http cannot have them.

## A port inside the container only

Many development servers listen on the container's own `127.0.0.1`, and then nothing outside reaches them. The page says so, with the
option that changes it for servers doze recognises (`--host` for Vite). It never offers to publish a port on a running container,
because the engine cannot.
