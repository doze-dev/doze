# Names

`db.shop.doze:5432` is the block `db` of the project `shop`. Each name has an address of its own, so two projects can
both have a database on 5432, and `http://web.shop.doze` needs no port. How a person sets names up and uses them is on
the website: [Names and addresses](https://doze-dev.com/docs/idea/names/). This page is how they work, for
`crates/doze-names` and `doze-bind`. What is printed as an address, and where: [addresses.md](addresses.md).

## The parts

- **The registry**, `names.json` in doze's home. Every program that has a name writes it there itself, under a lock,
  and takes it out when it stops. A stack name belongs to one project. The most specific name wins and owns what is
  below it, so `cloud.shop.doze` also answers for `x7a.execute-api.eu-west-1.cloud.shop.doze` with no further claim. A
  name marked exact answers only for itself: `shop.doze`, the index page, is one, so a typo stays unknown.
- **Addresses.** Each name gets one from a private block: `198.19.0.0/17` on a Mac, `127.0.x.y` elsewhere. It is
  worked out from the name, so it is the same after a restart.
- **The resolver** answers DNS questions for `.doze`, and only those. The first doze program to take it answers for
  all; when it stops, the next one takes over. It runs on no standard port, except on Windows.
- **The front door** listens on 80 and 443 and sends a request on by its host name. It makes certificates as they are
  asked for, from an authority on this machine whose key never leaves it.
- **The network helper** (`doze __doze-netd`), only on a Mac. It owns a network tunnel to which the whole block is
  routed, and rewrites each packet, TCP or UDP, to the private port where the service listens. An alias on the
  loopback interface for each address was tried instead: with 250 of them macOS's own resolver used a whole core and
  lookups took more than a second.

Linux and Windows need no translation, because all of `127.0.0.0/8` is local there. On Linux the resolver has the
address `192.0.2.53` on an interface called `doze0`, because systemd-resolved refuses a DNS server on loopback.

The zone is IPv4 only. A client that asks for IPv6 gets an empty answer and goes on with IPv4.

## Whether a project has names

A project has names unless `doze.hcl` says `names = false`. They also need the machine to be set up. Three things
decide, in this order, in one place (`doze_names::here`), so that no list shows a name where a project was told there
is none:

1. `names = false` in `defaults`.
2. `DOZE_ZONE` in the environment: `off` is no names; `on` takes the machine as set up without looking, for a resolver
   that doze does not know.
3. The machine: `.doze` lookups are sent to doze, and the helper serves this doze home.

Without names everything is at `127.0.0.1` and its port. `doze up` says so in one line and asks for nothing. When two
blocks then want one port, an app, a service and a `host_port` keep theirs and the others move to the next free one;
`run/ports.given` remembers who got which. With `names = false` written in the file, two blocks on one port are a
mistake instead.

Names set up or taken away while a project runs count from its next `doze up`, which restarts it.

## Set-up

`doze dns-setup`, `doze doctor --fix` and the app do one thing: they look at the machine, make one plan of all that is
missing or old, and run it as one script behind one password. `--dry-run` prints the script. Each part is a step with
a check, a text and a command, so the check, the words before the password and the script cannot differ
(`crates/doze-names/src/setup/`, `crates/doze-doctor`).

| | macOS | Linux |
|---|---|---|
| Lookups | `/etc/resolver/doze` | systemd-resolved or dnsmasq |
| Address | the network helper, `dev.doze.netd` | the interface `doze0`, a systemd unit |
| First to answer | the same helper, from boot | `doze-netd`, never as root; a marked block in `/etc/hosts` |
| Ports 80 and 443 | need nothing | a sysctl for unprivileged ports |
| Later repairs | the repair helper, `dev.doze.fixd` | |
| https | the authority in the System keychain | the distribution's certificate bundle |

Windows has the lookup part only: a rule in the Name Resolution Policy Table that sends `.doze` to `127.0.0.53`. It
was run on a CI machine and by nobody else yet.

Some rules that protect the machine and its owner:

- The network helper is root only while it opens the tunnel and adds the route. Then it becomes the user, for good.
- **A change in what a helper does must raise its version** (`VERSION_DARWIN`, `VERSION_LINUX` in `netd.rs`). An
  installed helper is replaced only by a newer version, never by an older one, and two builds with one number cannot
  be told apart.
- A script that ran is not believed. The machine is looked at again, and a part that is still missing is an error.
- Under `sudo` doze becomes the person first, so nothing in their home ends up root's.
- The authority is trusted for TLS only. doze removes a certificate only when it made it and no doze home known here
  uses it.
- `/etc/hosts` is written as a whole new copy and then swapped, and only between doze's own markers.
- `doze trust` does the same for a project's own domains (`domains` in an app) and records which project asked, so
  only routes nobody needs are removed. A wildcard over a suffix where others register names, such as `*.co.uk`, is
  refused.

`dzc` and the standalone programs of doze-cloud and doze-broker can use the same set-up. It is removed only when
nobody uses it.

## When something stops

- After `doze down` a project's names keep resolving to the same addresses for 24 hours, and connections are refused.
  "No such name" would be kept by the system's cache and would still be there after the next `up`. After a daemon was
  killed it is 10 seconds.
- A service that died without a word is noticed at the next connection: the helper checks that its process lives.
- macOS keeps a "not found" for about a minute, so look a new name up after the start and not before.
- If macOS stops noticing changes in `/etc/resolver`, `doze doctor` finds it, and the repair helper pokes the system's
  configuration service.

## From where a name works

A name works from programs on this computer. From a container on a Mac, TCP to a `.doze` name works too: the engine
carries the connection out to the Mac. On Linux a container cannot reach a project's names yet, because `127.0.x.y` in
a container is the container itself. `tools/reach` checks these paths on a real machine: [its
page](../tools/reach/README.md) has the table.

A Kafka client is told by the broker where to connect next. With names off that is `127.0.0.1`, which in a container
is wrong. A module says that its listener does this (`hands_back`), and `doze lint` and `up` warn when a container
reads such an address.

## Testing without this machine's names

`DOZE_ZONE=off` turns names off for a project. `DOZE_ZONE_RESOLVER`, `DOZE_ZONE_INGRESS` and `DOZE_ZONE_INGRESS_TLS`
move the resolver and the front door to other ports, and the registry follows `DOZE_HOME`. The daemon of shared
containers reads none of these: put an empty file `shared/names-off` in your doze home. The checks on a real machine
are in [development.md](development.md#on-a-real-machine).
