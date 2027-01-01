# Decisions

Choices that explain the code, where somebody could reasonably ask why it is not done another way. When one is
changed, change it here.

**A daemon for each project, none for the machine.** If one crashes or hangs, the other projects do not notice.
Projects can run on different versions of doze while an update goes through. The price is a process for each project,
so an idle one has to cost next to nothing. Things that belong to the machine (the resolver, the front door) are held
by whichever doze program has them, and the next takes over.

**Stop what a dead daemon left, never take it over.** A program whose daemon was killed has lost the pipe for its
output and the port it was given. Running on, it could not be shown, held or reached properly. It is stopped in order,
with its own time.

**A limit is on silence, not on the whole.** A slow download, a long migration and a database that takes minutes to set
itself up are not faults. What says nothing at all is. So doze says what it waits for and since when, gives up what is
silent, and leaves the rest to the person, who can press Ctrl-C.

**A half made database is never deleted by itself.** When the first start of a database was cut off, starting again from an
empty volume would nearly always be right. Nearly is not enough. A person's rows can be in there: a database that is
complete but listens on another port than `doze.hcl` says is never ready for doze, and can be in use for weeks. A client that
was answered at doze's own address counts as use, and settles it. Of any other use doze hears nothing: a program in another
container that writes to it by its network address, a client at the container's own published port, or a file put there with
`docker cp` leave no trace that doze could look for. So a start is refused and a person decides. The price is one more
command after a Ctrl-C at the wrong moment.

**A first start is never cut by the idle rule.** It has no limit, neither two minutes nor twenty: a long import has no clients,
and looks idle. The price is that a database on another port than its block says stays awake until that is corrected.

**A check that passes wins over a shut port, after the block's own time.** Some images serve nobody outside on purpose, and doze
does not know which. The time is the one that the block gives its start, so whoever has a long import has set it higher already.
Nobody reaches half made data before the port opens: what needs the block is started after that, however long it takes, and doze does
not note the first start as finished by the check alone.

**`doze up` waits for a first start sooner than cut it.** An edit of `doze.hcl` needs the daemon to start again, and that stops its
containers. For an hour's import that is an hour lost, and a question about its data. Waiting has no limit either, since doze cannot
know one: it says every ten seconds what it waits for, and names the commands that end the wait.

**Only an image that sets itself up once is refused.** Three things have to be true: something was written into the volume,
the image declares that path as its data (`VOLUME`), and the image has the folder `/docker-entrypoint-initdb.d`, where images
keep the scripts that run on the first start alone. All three are read from the image and the volume, so the daemon still
has no list of databases. The first two alone were tried and also refused a blog whose database was down. An image without
the folder starts on what is there, with one line that says so. Measured on 29 December 2026:

| Image | Declares its data | Has the folder | First start fails | First start cut off |
|---|---|---|---|---|
| `postgres:16`, `postgres:18` | yes | yes | no password: nothing written. A wrong value of an option: refused, the user's database is missing | refused; broken, or whole when it was cut late |
| `mysql:8.4` | yes | yes | no password: nothing written. A wrong option: refused, it never starts on that volume again | refused; broken |
| `mariadb:11.8` | yes | yes | no password, a wrong option: nothing written | refused; broken |
| `mongo:8.0` | yes | yes | no password, a wrong option: nothing written | refused; its user is missing |
| `clickhouse/clickhouse-server` (latest) | yes | yes | a wrong option: nothing written | refused; was whole, so asked without need |
| `rabbitmq:4`, `ghost:5`, `wordpress` (latest) | yes | no | starts, with the line when it wrote something | the same |
| `redis:8`, `valkey/valkey:9`, `elasticsearch:9.0.0` | no | no | starts | starts |
| `minio` | no | no | starts | starts |

MinIO was measured on another build of it (`cgr.dev/chainguard/minio`), for the official image could not be fetched. A
database whose image lacks the folder gets only the line, also when it is half made.

**`doze down --now` may kill the daemon.** There has to be a way out that needs no `ps` and no `kill`. Plain `doze down`
never does it: databases keep their whole time.

**`doze update` stops things for a moment.** Keeping programs running through an update would need the old daemon to
hand its listeners and connections to the new one. That is not built. Until it is, doze says that they restart.

**Blocks sleep after two minutes.** One minute was tried: things fell asleep while somebody read a page.

**CPU time says whether an app works.** Connections do not show what an app does after it answered. An app could tell
doze itself, but none does. The CPU time needs nothing from the app and is read only when a sleep is due. It misses work
that only waits, and it takes a busy loop for work; both are said in [lifecycle.md](lifecycle.md) instead of guessed at.

**Databases are containers.** doze once built Postgres, Valkey and others for each system and had a module for each.
An image exists for every version of every database, and people already know its settings. So there are no engine
builds and no list of databases in the daemon, only a table of examples for `doze init`.

**The system says when a file changed.** doze looked at the watched files every second, on the belief that a
notification needs an open file for each on macOS. That is so for kqueue and not for FSEvents. Looking cost 5 % of a core
beside a folder of 30,000 files and up to two seconds for each save. Both systems are called directly; a library for it
would bring the other systems' ways too. On Windows it still looks, which is one code path that is needed anyway.

**An app that writes what it watches is known by its timing.** Counting restarts alone would also stop a person who saves
every few seconds. Who wrote a file is told only to root. A program's writes come at the same moment after each start and a
person's do not, and an app that wrote nothing cannot have written the file. A wrong guess costs one save ten seconds.

**A shared container is shared whole.** Sharing a database server between projects shares the container and nothing
more. Making a database or a user for each project would mean knowing each image.

**Only two modules.** What is worth a module is a system that doze itself provides and shows inside: the broker and
the AWS services. New abilities for modules are added when more than one needs them.

**The container engine is spoken to, never linked.** On Linux it is a system service with other rights than doze, it
has users without doze, and it is updated on its own. A protocol lets each side be older than the other.

**A container is a process to the engine room.** `doze __container` stands for it, so the state machine has one kind
of thing. It costs 2.3 MB for each container that is awake, and saves a second set of rules for restart, sleep and
"why".

**Downloads happen in a child process.** The daemon stays up for days. It should not hold an HTTPS client,
certificates and their memory for a download that comes once a month.

**A connection that is handed to a module is not counted until the module wakes.** doze counts who is inside before it lets
a daemon that came back after a restart end for a `doze up`. A module that speaks its own protocol gets the connection
itself, and does not say when it is done looking at it. So if `doze up` runs in the same instant as the first connection
to such a module, that connection may be closed, and the client has to connect again. Nothing is awake then, so nothing is
lost.

**The set-up of names is our own code.** Libraries for it were tried. One could not give a DNS server's port, which
macOS and Linux both need here. One took a certificate that is present for one that is trusted. Both changed the
machine from inside the program, where nobody can read first what will be done. doze makes one script that you can
read before you give your password.

**The front door listens on IPv4 only.** On a Mac, a listener on `:80` without an address takes IPv6 and silently
loses IPv4.

**The app is native, with GPUI.** Its library is young and is pinned to an exact version with patches in `vendor/`. An
update of it is a task of its own: the patches, the size, the idle window and every screen are looked at again.

**The app has the command inside.** One program for the app, the command and the daemons means that a Mac with only
the app can run projects, and that they never differ in version.

**HCL, held to HashiCorp's own behaviour.** People bring what they know from Terraform. Where the two could differ,
recorded answers decide and not the reading of a specification.

**No CI on a Mac.** GitHub rarely has one free. The check runs on the Mac of whoever changes something, and the push
is refused without it. What nobody checks by this is two changes that are each right and wrong together, so `main` is
checked whole before a release.
