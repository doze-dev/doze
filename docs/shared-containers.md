# Containers that projects share

With `shared = true` in a container block, every project that writes the same name uses one container. The name is
`shared_name`, or is made from the image: `postgres:18` gives `postgres-18`. doze shares the container and knows
nothing of what is in it. Projects are not kept apart: two that use one database have the same tables.

```hcl
container "db" {
  image  = "postgres:18"
  port   = 5432
  shared = true
  env    = { POSTGRES_PASSWORD = "dev" }
  url    = "postgres://postgres:dev@$HOST:$PORT/shop"
  volume "data" { path = "/var/lib/postgresql" }
}
```

Users read about it on the website. This page is for work on `crates/doze-daemon/src/share/`.

## One daemon for all of them

Shared containers belong to no project, so a daemon of doze's own runs them. It is the same program as a project's,
started with the path `<doze home>/shared/doze.hcl`, which is only a name and not a file. Its state is in
`projects/shared-*`. In the engine a container is `shared.<name>` and its volume `shared.<name>.<volume>`.

It starts when a project first needs it and ends by itself after ten minutes with nobody connected and every container
asleep. Before it ends it shuts its door: whoever comes too late is told `leaving` and asks the next daemon. A
connection that ends without that word belongs to a daemon that was killed, and then only what may be done twice is
asked again.

A newer release of doze replaces the running one when nobody is connected, no first start of a container is unfinished (the
replacement would cut it) and a project asks for a container. A beta is
newer than the releases before its number and older than the final one (`doze_module_proto::version`). The dozes from
before the first beta take `0.4.0-beta.1` for no release and would refuse it, so they are told `0.4.0`
(`doze_control::skew::asks_as`). Until it is replaced, `doze status` and `doze doctor` say that it is older, and what
ends it; while a first start is unfinished they name the container it stays for instead, for ending it would cut that. A development build has no order against any other doze, so nothing replaces the older one. See [development.md](development.md#a-doze-home-of-your-own) for how to stop it
safely.

A sentence that is easy to forget in a clean-up: `projects/shared-*` belongs to no project, and is not left behind.
Ask `doze_projects::shared`. A folder with `shares.json` in it is never deleted, whatever its name.

## The record

`shares.json` in that folder is the only list. It has each container's settings, the ports projects were told, who
uses it, whether it is off, and the id of its data. It holds the values of `env`, so only its owner can read it
(0600), and those values are in no message, log or journal. It is written whole and flushed before anything in it is
given out. A record that does not read stops the sharing with a sentence and is never written over.

A project uses a container from the first time it asks until it says at a start that its `doze.hcl` does not name it
any more, or its folder is gone. A folder on a disk that is not plugged in, and a folder whose git branch has no
`doze.hcl`, still count. A container that nobody uses stays, with its data, until a person deletes it.

An older doze refuses a record with something in it that it does not know. Nothing is shared then, and nothing is
lost.

## Everybody must agree on the settings

Image, port, `env`, command, volumes and the rest are settings and must be the same in every project. `url` is not:
each project may use another database of the server. When a project asks:

| The name is | Its settings are | Then |
|---|---|---|
| new | | it is made |
| known | the same | the project uses it too |
| known | others, and no other project uses it | it is made again with these; its volumes stay |
| known | others, and another project uses it | refused, naming the projects and settings; nothing stops |
| known | others, and a person agreed to change it for all | it is made again for all; the others must change their files too |

A refusal names settings and never their values. A yes covers what was shown: one more project, setting or volume by
then is asked again. `doze up --change-shared` is the yes of a script. The new image is fetched first, however long
that takes, and only then is the record written and the container stopped, so a daemon killed before that has changed
nothing.

A reset waits up to 20 seconds while doze itself looks into the volumes, which it does by itself after a first start that
was cut short. It is refused while a `doze backup` or a `doze restore` is at work.

`sleep`, `restart`, `off` and `reset` of a shared container are refused inside a project and name the command that
does it for everybody: `doze containers … <name>`. `remove` is refused while a project uses it, and leaves the volumes
unless `-v` is given.

## Its address

It is reached at `postgres-18.shared.doze:5432`, and in each project also at the project's own name,
`db.shop.doze:5432`. Both lead to one address. The project's daemon claims its own name and says only which name it
stands for (`doze_names::also`), so a changed address is never copied anywhere. No project may be called `shared`.

Where names are off, a project is told a port on `127.0.0.1`. **A port that a project was told does not change** while
others use the container, for an app that is awake keeps dialling it. The daemon listens there also while the
container sleeps, is off or is made again. If another program has the port when the daemon comes back, the container
stays out and says who has it.

A container without `port` has no address, with names on or off. It starts all the same, for what runs inside it.

This daemon has names on, whatever `DOZE_ZONE` says, for it serves every project. Only the empty file
`$DOZE_HOME/shared/names-off` turns them off. It exists for tests, which must not reach this machine's names.

## New data

When a container was reset, or its volumes were made again, an app that is awake must not write into it before the
project's tasks have run. Each volume doze makes has a random id. When the id is another than the record's:

1. The container's gate is shut: open connections end and new ones are closed.
2. Every connected project stops what uses the container, and says so.
3. When all have, or after 60 seconds, the gate opens. The journal names a project that did not answer.
4. Each project's tasks see an id they did not run against. They run, and then the apps.

A daemon stopped in the middle goes on from the record, with the gate shut first.

## When its daemon dies

A first start that was at work goes on: the next daemon finds the container by its record, takes it up as it is and stops
only what else was left. It answers at once, so other shared containers start meanwhile. See [lifecycle.md](lifecycle.md).

After a crash the projects' daemons start it again, at once and then with growing waits. If it is not back after ten
seconds, each project stops its own apps that use a shared container, because meanwhile anybody could take the port.
They wake when the container is back at the same address. A start that fails for want of a shared container is not
counted as a failure of the app.

What this does not cover:

- With names off, an app that connects in the first ten seconds after a crash can reach another program that took the
  port.
- An app that outlived its own killed daemon is stopped by nobody until that project starts, or the desktop app sees
  it.
- After the 60 seconds, an app that its project could not stop can write to the new data.
- When this daemon is killed while a container is awake and no project is connected, the container stays awake until a
  project next needs one.
