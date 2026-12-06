# doze-runspec: notes

Pure logic that turns an image config and a request into what the guest agent must start. Nothing here does I/O.
This file says how the crate was checked, where it differs from Docker and why, and what no check covers.

## How it was checked

**Against a real engine.** `tests/oracle/run.sh` runs a table of `docker run` lines (`tests/oracle/cases.py`) against
a Docker engine and records what each container really got as JSON under `tests/oracle/golden/`. `tests/oracle.rs`
builds the same request and image config for every recording, runs the crate, and compares field by field.

- Engine recorded: Moby 29.5.2 (API 1.54), containerd 2.2.4, **runc 1.3.5**, docker-init 0.19.0, Linux 6.8.0 arm64,
  cgroup v2 with the cgroupfs driver, 4 CPUs, in Colima. Recorded 2026-11-28.
- 256 cases. 177 containers were looked at from inside while running. 68 were expected to be refused: 65 were, and
  3 ran (alpine has a group called `nogroup`; Docker 29 takes a one-letter volume name and a read-only anonymous
  volume). 4 were meant to run and were refused (alpine 3.20 has no `adm` user, twice; the docker CLI's sysctl
  list, twice). 5 restart policies and 2 health checks were watched through `docker events`.
- 10,654 fields compared. 13 differ and are left on purpose (5 reasons, under "Differences left" below). The test
  fails on any other difference, and on a reason that no longer matches anything.
- Images: `alpine:3.20`, `debian:12-slim`, `postgres:16`, `node:22-slim`,
  `gcr.io/distroless/static-debian12:nonroot` (looked at through a static busybox on a volume), and five small
  images built by the script for entrypoint, shell-form, empty-config, damaged-passwd and health-check cases.
- The containers are looked at with `docker exec` from inside, with no privileged helper. So the cgroup files are
  the container's own view, and the engine host's `/etc/resolv.conf` is what a `--network host` container is given.

**From source.** Before the oracle existed the crate was written from Moby's and runc's source, part read online
through a summarising fetch tool and part from memory. What the oracle has since confirmed is listed next; what it
does not reach is under "Not verified".

## Confirmed by the oracle

Each of these is compared in at least one recording and agrees (or was corrected to agree).

- **Command line**: every row of the `tests/merge.rs` table. Entrypoint and CMD merge, an entrypoint override
  dropping the image's CMD, `--entrypoint ""`, shell-form CMD, `no command specified`. What Docker stores as `Path`
  and `Args` and what `/proc/1/cmdline` shows. With `--init`, PID 1 is `/sbin/docker-init -- <argv>` and the binary
  is bind-mounted read-only at `/sbin/docker-init`.
- **Environment**, in order, from `/proc/1/environ`: `PATH`, `HOSTNAME`, `TERM=xterm` with a tty, then the
  request's, then the image's, then `HOME`. A later duplicate wins. A bare `NAME` is taken from the client, and with
  no client value the variable is gone, the image's value included. `-e HOME=` (empty) is replaced by the passwd home
  and moves to the end. `HOME` is the passwd home even when that is empty, and `/` for a uid with no entry.
- **Working directory**: default `/`, cleaned (`/tmp/../var/./log` is `/var/log`), created if missing, and the
  message for a relative one.
- **Users**, all six forms on each image: uid, gid and the group list from `/proc/1/status`. The primary group is in
  the list; the user's groups from `/etc/group` are added only without an explicit group; a number needs no entry;
  `--group-add` by name and number; the "unable to find user", "Unable to find group" and range messages.
- **Capabilities**, the five masks from `/proc/1/status`, as root and as uid 1000: the default 14
  (`00000000a80425fb`), add, drop, `ALL` on either side, the same capability added and dropped (kept), privileged
  (all 41). A non-root user has only the bounding set. `invalid CapAdd: unknown capability: "CAP_FOO"`.
- **Security options**: `NoNewPrivs`, `Seccomp` (2 by default, 0 with `seccomp=unconfined` and when privileged),
  `apparmor=unconfined` accepted, `systempaths=unconfined` leaving nothing masked or read-only.
- **cgroup v2 files**, each of `memory.max`, `memory.swap.max`, `memory.low`, `cpu.max`, `cpu.weight`,
  `cpuset.cpus`, `pids.max`, including the files the plan leaves alone (`max`, `0`, `max 100000`, `100`, empty,
  `max`). Swap is memory-plus-swap minus memory; with only `-m`, swap equals memory; `--memory-swap -1` is `max`;
  `--pids-limit 0` and `-1` are `max`; `--cpus 0.01` is `1000 100000`. Every validation message for memory, swap,
  reservation, CPU count, cpuset and oom-score-adj, and the `OomKillDisable` warning.
- **cpu.weight**: this engine (runc 1.3.5) uses the curve `ceil(10 ^ ((l*l + 125*l)/612 - 7/34))` with
  `l = log2(shares)`: 2 gives 1, 512 gives 59, 1024 gives 100, 2048 gives 174, 262144 gives 10000. That is the runc
  1.3 formula, not the straight line of runc 1.2 (which would give 39 for 1024). The crate now has the 1.3 curve.
  Shares of 1 and of 300000 are accepted and clamped (weights 1 and 10000).
- **Mounts** from `/proc/1/mountinfo`: the set of mount points, the file system type and `ro`, `nosuid`, `nodev`,
  `noexec`, size, mode, uid of every kernel mount, `ro` and propagation of every bind and volume, the order of user
  mounts, the root's `ro` and `shared`. Covers `--tmpfs` with and without options, `--mount type=tmpfs`, a tmpfs
  over `/dev/shm`, `--shm-size`, `--read-only` alone, with a tmpfs and with `--privileged`, binds read-write,
  read-only, `rshared`, `rslave`, `shared,ro`, nested and unclean paths, named and anonymous volumes, `--device`.
- **Volume copy-up**: a volume is filled from the image exactly when the plan says so. Named and anonymous volumes
  get the image's files and the directory's owner and mode; `nocopy` gets nothing; a read-only volume is still
  filled; an empty image directory still gives its owner and mode (postgres' data directory, 1777 999:999).
- **Devices**: the six nodes with their numbers and mode 666, the six symlinks, `/dev/console` with a tty, a
  `--device`. Privileged containers see the host's devices.
- **Masked and read-only paths**: which of Moby's lists are mounted over, for the paths this kernel has.
- **`/etc/hosts`** byte for byte (extra hosts before the container's own line; `name:ip`, `name=ip`, `[v6]`;
  `host-gateway`; `fqdn short` with a domain or a dotted host name; no own line on `--network none`),
  **`/etc/hostname`** byte for byte, **`/etc/resolv.conf`** less its comments (`--dns`, `--dns-search`, a lone `.`,
  `--dns-opt`, a loopback `--dns` kept as given). The kernel's host and domain names.
- **Ulimits** from `/proc/1/limits`; **sysctls** read back from `/proc/sys`; the engine's (runc's) sysctl messages,
  asked through the API.
- **Ports**: exposed ports as stored, and port bindings for every `-p` form recorded, with Docker's parse errors.
- **Stop signal and timeout, labels, tty, stdin, host name, domain name, user**, as `docker inspect` stores them.
- **Commands that cannot start**: not in `PATH` (127), a missing absolute or relative path (127), a file with no
  execute bit (126), a directory (126, `is a directory: permission denied`), a file in `PATH` with no execute bit
  (not found, 127), an empty `PATH` (127).
- **Health checks**: the stored config for each flag and for partial overrides of the image's; a probe of 1 ms
  minimum. Watched live: `exec_create: /bin/sh -c <cmd>`, `exec_start`, `exec_die` for every probe; `health_status`
  only on a change; unhealthy after `retries` failures; healthy again on a pass; the log of the last 5; the interval
  counted from the end of the previous probe. Failures inside the start period do not count. **An image's `SHELL` is
  not used for a `CMD-SHELL` probe**: the engine ran `/bin/sh -c` in an image whose `SHELL` is `/bin/ash -ec`.
- **Restart policies**, watched for 20 s: gaps of about 100, 200, 400, 800, 1600, 3200, 6400 ms between exit and
  start; `on-failure:3` stopping after 3; `on-failure` not restarting a clean exit; `no`; the restart count; the
  parse errors.
- **Network-mode conflicts** (hostname, dns, extra hosts and published ports with `container:`), and the warning for
  published ports on the host network. On the host network the container gets the host's own `/etc/hosts`.

## Differences left

What the oracle shows and the crate does not follow. The first five are the entries of `LEFT` in `tests/oracle.rs`.

1. **A passwd uid that is not a number** (`badid:x:notanumber:5::...`): Docker 29 runs the container as uid 0. The
   crate finds no such user, so a damaged line never becomes root. (A line that stops before the gid is read as
   Docker reads it: gid 0, empty home.)
2. **`--cpus` under 0.01**: Docker starts runc, which fails writing `cpu.max` with the kernel's "invalid argument".
   The crate refuses at create with Docker's own range message.
3. **Sysctls the docker CLI refuses** (`vm.max_map_count`, `kernel.hostname`): the CLI has its own list and says
   `sysctl 'x=y' is not allowed` before the engine is asked. The crate words the refusal as the engine (runc) does,
   which is what Compose and SDK clients see; the `api-err-sysctl-*` recordings confirm that wording.
4. **`kernel.domainname` and `net/core/somaxconn` (slash spelling)**: refused by the docker CLI's list, accepted by
   the engine through the API (the `api-sysctl-*` recordings) and by the crate.
5. **An image's health-check `StartInterval`** is lost, because `doze_oci::HealthCheck` does not carry it. The
   request's `--health-start-interval` works.
6. **`/etc/resolv.conf` comments**: Moby writes a three-line header and a trailer (`# Based on host file: ...`,
   `# Overrides: [...]`). The crate writes the directives only, and the comparison ignores comment and blank lines.
7. **Docker's message prefixes** are not reproduced: `docker: Error response from daemon:`, runc's
   `failed to create task for container: ... error during container init:`, and for `-v` the
   `invalid volume specification: '<spec>':` in front of the mount error. The comparison asks that Docker's text
   contain the crate's message whole.
8. **`Duplicate mount point: /x/`**: for `--mount`, Docker prints the target as written; the crate prints it cleaned
   (`/x`), as Docker does for `-v`.
9. **Environment of an image whose entrypoint is a script**: `PWD`, `SHLVL` and the order are the shell's doing by
   the time PID 1 is looked at; for those cases (marked `pid1: differs`) the environment is compared as a set
   without them. Groups are compared as a set, since the kernel keeps them sorted.
10. **Restart delays** are compared with a tolerance (a fifth under to 400 ms over), since events are stamped after
    the fact and a start takes time.

## What the plan cannot say, for the agent

Seen in the recordings; these need a look at the file system or the machine, so they are not in the plans.

- **A tmpfs with no `mode=` takes the mode of the directory it is mounted over** (`--tmpfs /run` on alpine came out
  `mode=755`); over a directory that did not exist it is the kernel's 1777.
- **Volumes and the init binary end up as slave mounts** (`master:N` in mountinfo). Moby names no propagation for
  them; the plan says `rslave` outright. Binds and the generated `/etc` files are private.
- **A slave bind (`rslave`) does not change the root mount as seen from inside**; a shared one makes it `shared`.
- **Masked paths that do not exist are skipped**; directories get an empty read-only tmpfs, files get `/dev/null`.
  None of Moby's per-CPU `thermal_throttle` paths was mounted over on this machine.
- **`/dev/console`** is the container's pty bound over a node (136:N, mode 620) when there is a tty.
- **A working directory that does not exist is created.**
- **Privileged**: every host device appears in `/dev`; `/sys` and the cgroup tree are writable, with `--read-only` too.
- **`--device ... :r`** still gives a node of mode 666; the permission letters reach only the device cgroup rule.

## Departures from Docker, on purpose

Beyond the differences above, none of which the recordings contradict:

- **`resolve` takes a third argument**, `Host` (container id, the client's environment, the host's name).
- **A group record whose gid is not a number is skipped** (Docker reads it as gid 0).
- **`--group-add`** results are sorted and each appears once; Moby's order comes from a Go map.
- **Capabilities are listed once each**; Moby can list one twice.
- **Signals as numbers must be 1 to 64.** Moby accepts any non-zero number at create and fails at kill.
- **tmpfs option values are checked** (`size=`, `nr_inodes=`, `nr_blocks=`, `mode=`, `uid=`, `gid=`). Moby checks
  only the names and lets `mount(2)` fail at start.
- **A negative tmpfs size and negative CPU shares** are refused with this crate's own wording.
- **Duplicate mount points** are an error across mounts and the `--tmpfs` map together.
- **Custom seccomp profiles** (`seccomp=<json>`) are `Error::Unsupported`. AppArmor and SELinux options are accepted
  with a note in `ProcessSpec::notes`.
- **sysctls**: runc's rule is applied to privileged containers too, as the engine does (recorded). `vm.max_map_count`
  and the like (S1 G33) are therefore refused per container; the engine has to set those guest-wide.
- **`/etc/hosts`**: `host.docker.internal` and `gateway.docker.internal` are an option (`desktop_names`), because
  Docker Desktop answers them from DNS and this engine wrote nothing for them.
- **Standard mount order**: `/proc`, `/sys`, `/dev`, `/dev/pts`, `/dev/shm`, `/dev/mqueue`, `/sys/fs/cgroup`. The
  engine mounts `/dev` and `/dev/pts` before `/sys`; no mount depends on the difference.
- **Options are strings in `mount(8)` style**, as in an OCI runtime spec; the agent maps them to flags and data.
- **cgroup v2 has no `oom_kill_disable`**: the plan carries Moby's warning and writes nothing.

## Not verified

Not reached by any recording; from source or from memory.

1. **`Some([])` as an entrypoint** (an empty list over the API) keeping the image's CMD. The CLI cannot send it.
2. **Platform mismatch**: the check and its wording (Moby's names the image reference).
3. **Stop timeout**: a negative value meaning "wait for ever".
4. **Health**: an unknown probe kind, `["CMD"]` with nothing after it, a probe that times out and its message, output
   cut at 4096 bytes, a start period that ends while the container is still `starting` (the interval switch was seen
   only as "2 s inside the period").
5. **Restart**: that a user's stop keeps a container stopped under every policy; `starts_with_engine`; the back-off
   reset after a run of 10 s; the cap at one minute (the recordings end near 13 s).
6. **Users**: a numeric argument read with Go's `Atoi` (`+5`); a group file with damaged lines; ids near the range
   end other than the two recorded.
7. **`PATH` lookup**: a match through a relative `PATH` element ("cannot run executable found relative to current
   directory"); quoting of odd characters in the name (Rust's `{:?}` against Go's `%q`).
8. **cgroup**: a negative swap other than -1; a cpuset that is valid but outside the engine's effective set; the
   float arithmetic of the weight curve on values other than the five recorded (Rust's `powf` against Go's `Pow`).
9. **Mounts**: subpath rules and messages; `filepath.IsLocal` is approximated; `rro` (recursive read-only) is not
   used; copy-up with a subpath (off here); a volume name with characters outside `[a-zA-Z0-9_.-]`; bind
   propagation `private`, `slave`, `shared` without the `r`; a user mount over `/dev`, `/proc` or a generated file.
10. **`/etc/hosts`**: a container with an IPv6 address; more than one `host-gateway` address.
11. **`/etc/resolv.conf`**: dropping the host's loopback servers and falling back to Google's (this host's resolver
    is `192.168.5.1`, so neither happened); IPv6 servers; user-defined networks, where Moby writes `127.0.0.11`.
12. **Ports**: SCTP, IPv6 host addresses other than `[::1]`, malformed brackets.
13. **Ulimits** other than `nofile`, `nproc`, `core`, `memlock`; **signals** other than the four recorded.
14. **Security options**: `seccomp=builtin`; `label=`.
15. **Devices**: block devices; device permission errors.
16. **Engines other than the one recorded.** Moby 27 and 28, runc 1.2, cgroup v1 and the systemd cgroup driver may
    differ; the cpu.weight curve is the known case.

## doze-oci fields

What the comparison needed from the image config that `doze_oci::RuntimeConfig` and `HealthCheck` lack:

- **`HealthCheck.StartInterval`** (nanoseconds). Needed: the `health-image-shell` recordings differ only by it.

Looked for and not needed by this engine:

- `Shell`: not used for `CMD-SHELL` health probes (recorded). It matters only to a builder.
- `StopTimeout`: no Dockerfile instruction sets it; none of the images had it. Moby reads it from the image config
  if present, so it is worth carrying, but nothing here could test it.
- `ArgsEscaped`, `OnBuild`, `MacAddress`, `NetworkDisabled`: not needed for Linux containers.

## Not done

- The request has no IPC, PID, UTS, cgroup or user namespace modes, no `--cgroup-parent`, no device cgroup rules,
  no GPU or device requests, no `--volumes-from`, no links, no log configuration, no `--mac-address`, no `--rm`.
- Bind options `bind-nonrecursive`, `bind-recursive`, `bind-create-src`; volume driver options; tmpfs `Options` of
  API 1.46; image mounts.
- Whether a bind source exists is I/O and left to the engine.
- The default seccomp profile itself.
- `cpu.max` from `--cpu-period` and `--cpu-quota`, `cpuset.mems`, `memory.swappiness`, block I/O weights.
- Hostname and domain-name syntax checks.
- Ulimits are parsed and compared but no plan carries them to the agent beyond the request itself.

## Networking

`src/net/` is the pure half of container networking: everything that can be decided without a kernel. The guest
agent gets a `NetPlan` per container, a `DnsView` per container for its DNS socket loop, and a `Policy` for the
whole machine; it creates bridges, veth pairs, routes, NAT and port forwarding from them and decides nothing.

### How it was checked

`tests/oracle/net.sh` runs the scenarios of `tests/oracle/net_cases.py` against a Docker engine and records each
under `tests/oracle/net-golden/`. `tests/net_oracle.rs` replays every scenario's steps through `NetState` from the
same starting state and compares.

- Engine: Moby 29.5.2, containerd 2.2.4, runc 1.3.5, Linux 6.8.0 arm64 in Colima; image `alpine:3.20` only (nothing
  was pulled). Recorded 2026-11-28.
- 102 scenarios: 320 steps of which the engine refused 29, and 146 containers looked at from inside.
- 11,320 fields compared, among them 3,408 name lookups and 1,172 reachability verdicts. 2 differ and are left
  (one reason, below).
- Looked at from inside with busybox: `ip addr`, `ip route`, `ip -6 route`, `/etc/hosts`, `/etc/resolv.conf`,
  sysctls, `nslookup` for A, AAAA and PTR of every name and address in the scenario, `getent hosts`, and a ping and
  a TCP connection to every other container, to the gateways, to the engine host, to each published port by three
  roads, and (in 6 scenarios) to the outside. A container on the host network stands in for "the engine host".
- What only the engine knows is taken from the recording and fed in, not skipped: container and network ids, the
  containers of other people on the default bridge, the host's routes and resolvers, what `host-gateway` is, the
  engine's /48 for IPv6 networks, where its port counter stood, its random Ethernet addresses (fed in as the
  randomness, so the model must produce the same address), and the order it attached several networks given at once.
- Not recorded as a contract: the engine's nftables or iptables rules. `allowed` was written from the reachability
  the containers saw.

### What the recordings showed (for whoever writes the agent)

**Subnets**

- A network with no subnet gets the lowest free slice of the pools: 172.17.0.0/16 to 172.31.0.0/16 as /16s, then
  192.168.0.0/16 in /20s. A slice is passed over if it overlaps any existing network's subnet, even in part, or any
  route of the engine host: this engine's host is 192.168.5.1/24, so 192.168.0.0/20 is never used. With the default
  bridge at 172.17 that leaves 29 networks; the next create fails with
  `all predefined address pools have been fully subnetted`. (On this machine another network sat at 172.18, so the
  recorded sequence starts at 172.19 and stops after 28. "The first 40 creates" cannot be recorded: there are 29.)
- A freed slice is the next one used if it is the lowest free: the pools are searched from the start every time.
- A subnet the user gives may overlap a HOST route. Docker makes the network without a word, gives the bridge the
  host's own address, and from inside it neither the host nor the gateway answers (`subnet-overlaps-host-route`).
  `route_collisions` reports exactly this case; the engine should refuse or warn (S1 G30).
- A subnet that overlaps another network's is refused; so are host bits in the subnet, two IPv4 subnets on one
  bridge network, and a gateway, range or auxiliary address outside the subnet.
- The gateway defaults to the lowest address that can be handed out: `.1` normally, but with
  `--subnet 10.77.0.0/16 --ip-range 10.77.5.0/24` it is `10.77.5.0`.
- An internal network has a subnet and Docker reports a gateway for the network, but its containers get no
  gateway and no default route.

**Addresses**

- A container gets the lowest free address of the IP range (or subnet). Never the subnet's first address, its last
  (IPv4), the gateway or an auxiliary address. An address is free the moment its container is gone, and is the
  next one handed out if it is the lowest. This is not the "next after the last one" order older engines had.
- `--ip` works on any user-defined network, including one whose subnet the engine chose. It may lie outside the IP
  range. In use, the gateway, the network address or the broadcast address all give `Address already in use`.
- IPv6: the engine cuts /64s from a /48 of its own (here `fdb5:e05c:fa01::/48`); gateway `::1`, containers from
  `::2`, same lowest-free rule. The link-local address is the kernel's.
- Ethernet addresses are RANDOM in Moby 29, locally administered and unicast (first byte `x2`, `x6`, `xa` or `xe`).
  They are not derived from the IPv4 address as `02:42:ac:11:00:02` was. `Mac::from_ipv4` keeps the old rule for
  anyone who wants it; `Mac::from_random` is what the engine does.

**Interfaces and routes**

- Interfaces are `eth0`, `eth1`, ... in the order the container joined its networks. A name is never changed
  while the attachment lasts; after a disconnect the lowest free number is used again, so `ip addr` can list
  `eth1` before `eth0`.
- **Given several `--network` flags at once, Docker attaches them in an order that changes from run to run**
  (four recordings of one command line gave both orders). Whoever needs a fixed order must connect one at a time.
- The default route goes through the network with the highest `--gw-priority`, and among equals the one whose
  NAME sorts first, not the one joined first. `bridge` sorts before most names.
- The MTU is 1500 unless `com.docker.network.driver.mtu` says otherwise.
- Sysctls Docker sets in a container's own namespace: `net.ipv4.ip_unprivileged_port_start=0`,
  `net.ipv4.ping_group_range=0 2147483647`, and `net.ipv6.conf.<if>.disable_ipv6=1` on every interface whose
  network has no IPv6 (`lo` keeps `::1`). `--network none` has loopback only and the same two IPv4 settings.

**Files**

- `/etc/hosts`: the six localhost lines (IPv6 ones always), `--add-host` lines, legacy link lines (default bridge
  only: `address<TAB>alias shortid name`), then one line per own address in the order of joining. `--network none`
  has no own line. The relative order of `--add-host` and link lines was not recorded together.
- `/etc/resolv.conf` with any user-defined network: `nameserver 127.0.0.11`, the search list (`--dns-search`, else
  the host's), and `options` with `ndots:0` added unless an `ndots` is already there. `--dns` does not appear in
  the file: it becomes where the embedded server forwards.
- On the default bridge alone, and with `--network none`: the host's resolvers as before, no embedded server.
- `--network host`: the host's own files. `--network container:X`: X's files, host name and interfaces.

**Names (the embedded DNS server at 127.0.0.11)**

- Names on a user-defined network: the container's name, its 12-character id, its `-h` host name if one was given
  (as given: `-h db.example.test` makes `db.example.test` a name and `db` not), every `--network-alias`, and for
  the container that declared it a `--link` alias. Case does not matter. `--domainname` adds no name.
- Every name also answers with the network's name after it: `web.mynet`.
- A reverse lookup of a container's address gives `<container name>.<network>`. The gateway's address is passed on.
- AAAA for a container name on a network without IPv6: no error, no records. It is not passed on.
- A container on several networks is answered by the FIRST of its networks that has the name, in the same order
  as the default route (priority, then network name), and only with that network's addresses.
- Nothing resolves across networks. Nothing resolves on the default bridge: its containers ask the host's
  resolvers directly, and only `--link` puts a name in `/etc/hosts`.
- A shared alias answers with every address, in an order that changes from one query to the next (it is shuffled,
  not rotated). `answer` takes a `turn` and rotates, which spreads clients as well; pass a counter or a random number.
- Everything else is passed on: to the `--dns` servers if given, otherwise to the HOST's resolvers, asked from the
  host's side (the file says `ExtServers: [host(192.168.5.1)]`), so a loopback resolver on the host works and is
  not filtered out here as it is on the default bridge.
- **A container whose networks are all internal gets SERVFAIL for every name that is not a container's**: nothing
  is passed on.
- `host.docker.internal` is not Docker's: on this machine Lima's resolver answers it (192.168.5.2), and
  `gateway.docker.internal` does not exist. `--add-host x:host-gateway` only writes `/etc/hosts`. If Doze wants
  these names it must add them itself.
- Clients differ: busybox `nslookup` appends the first search domain to a name with no dot and does not try the
  bare name, and with no search list takes the domain of the container's own host name. So in a container started
  with `--dns-search corp.test`, `nslookup web` asks for `web.corp.test` and fails while `getent hosts web`
  works. The test does the same to the question before asking the model.

**Published ports**

- With no host address a port is bound on `0.0.0.0` and on `::`, with one number.
- With no host port the number comes from `ip_local_port_range` (32768 to 60999 here), counting up: 32768, 32769,
  32770. Each protocol has its own counter, and the counter does not go back for a port that was freed. Several
  ports of one container are taken in the order of the container ports.
- A host range (`-p 38090-38092:8080`) gives its first free port, and `all ports are allocated` when none is.
- A fixed port that is taken: `Bind for <ip>:<port> failed: port is already allocated`, where `<ip>` is the
  address of the binding in the way, not the one asked for. `0.0.0.0:P` and `127.0.0.1:P` clash; TCP and UDP on
  one number do not. A freed port can be bound again at once.
- If a process that is not a container holds the port, the message is another one:
  `failed to bind host port 0.0.0.0:38150/tcp: address already in use` (seen once, by accident).
- `-p` on an internal network is accepted and binds nothing. `-p` with `--network host` is discarded with a
  warning. `-P` publishes every exposed port on automatic numbers.
- A published port is reached at the engine host's address AND at every bridge's gateway address: from the
  publishing container itself, from other containers on its network, and from containers on OTHER networks. So
  two networks that cannot talk directly can talk through a published port.
- A port bound to 127.0.0.1 is reached from the engine host only.

**Reachability**

- Same network: yes, unless `com.docker.network.bridge.enable_icc=false`, which stops container-to-container
  traffic but not traffic to the gateway or out.
- Different networks: no, by address, in either direction. The default bridge counts as a network like any other.
- Internal network: its containers reach each other and nothing else, not even the engine host's address. The
  engine host reaches them.
- `com.docker.network.bridge.enable_ip_masquerade=false`: the outside is not reached (packets leave with the
  container's address and nothing comes back), the host and gateway are.
- The engine host reaches every container by its address.

### Differences left

1. **`subnet-overlaps-host-route`, 2 verdicts**: in a network that was given the host's own subnet, the recording
   shows the host and the gateway unreachable; `allowed` says a container reaches its gateway. The rules do allow
   it; the addresses collide. `route_collisions` is the model's answer to this case.

And the comparison is loose in these places:

- Ids inside error messages are not compared (Docker names an endpoint id that only it knows).
- `/etc/resolv.conf` is compared without Moby's comments.
- Ethernet addresses are compared by feeding the recorded one in as the randomness.
- A lookup the model passes on is only checked not to have been answered with a container's address: what the
  next server says is not the model's.
- `getent hosts` results are recorded and not compared.
- The source address of a packet is chosen by the test (the container's address on the network that holds the
  target, else the one its default route leaves by).

### Not verified

- From outside the engine host: nothing was recorded (there is no outside vantage). `allowed` drops direct traffic
  from outside to a container's address and lets it reach published ports on the host's addresses; from Moby's
  documentation, not seen.
- IPv6 published ports to a container with an IPv6 address; `--ip6` errors; IPv6 on the default bridge;
  IPv6-only networks; reachability over IPv6 between networks.
- `--aux-address` names: not resolvable (recorded as passed on), never handed out (recorded).
- `docker network rm` of a network in use, and `docker network connect` to a missing network: wording from memory.
- Subnet parse errors other than "no slash": Go's `netip` wording is not reproduced.
- More than one upstream resolver; a host resolv.conf with options; `--dns-opt` together with host options.
- Links to a container on another network; `--link` on the default bridge to a container started later.
- SCTP; UDP reachability (only the bindings were recorded); port counter wrap-around at the end of the range.
- `--network container:X` with `-p`, `--dns` and the like (the conflict errors are in `resolve`, from the first
  oracle).
- Drivers other than `bridge`, `host` and `null`; `macvlan`, `ipvlan`, `overlay` are not modelled.
- The DNS codec against a real resolver library: it is tested against a reader written apart from it, by
  property tests and by hand, and not against `dig` or the engine.
- Other engines and other hosts: the pool that is skipped depends on the host's routes.

### The API the agent and the engine use

All under `doze_runspec::net`.

- State and steps: `NetState` (`new`, `create_network`, `remove_network`, `connect`, `disconnect`,
  `remove_container`, `network`, `endpoints_of`, `in_use`), `NetworkRequest`, `ConnectRequest`
  (`for_container` builds them from a `ContainerRequest`), `IpamState`, `Pool`, `default_pools`,
  `create_network`, `allocate_address`, `publish` with `PortCursor` and `EPHEMERAL`.
- Model: `Network`, `Subnet`, `Driver`, `Endpoint`, `Link`, `Mac`, `Cidr`, `Published`, the `OPT_*` option names.
- Host routes: `parse_route_table`, `route_collisions`, `Collision`.
- Per container: `net_plan(NetInputs) -> NetPlan` (`Namespace`, `Interface`, `Route`, sysctls, `hosts`,
  `resolv_conf`, `dns`, `published`); `RunPlan::with_net` puts it in the run plan (`RunPlan::net`).
- Names: `dns_view`, `DnsView`, `Zone`, `NameRecord`, `answer(view, question, turn) -> Answer`, `Question`,
  `ranked`, `EMBEDDED_DNS`, `TTL`.
- DNS on the wire: `parse_query -> Query` (`Query::question`), `reply_for`, `build_response`, `error_response`,
  `Rcode`, `Record`, `RecordData`, `Malformed`, `MAX_UDP`, `MAX_TCP`, `to_arpa`, `from_arpa`, `encode_query`.
  The server loop is: read a packet; `parse_query` (on error send `error_response`); `answer`; if `Forward`, relay
  the packet to `DnsView::upstream` and the reply back; otherwise `reply_for` and `build_response` with `MAX_UDP`
  (or `MAX_TCP`).
- Firewall intent: `policy(state, host_addresses) -> Policy` (`NetworkPolicy`), and
  `allowed(policy, Packet) -> Verdict` with `Origin` and `Transport`, the reference any rule set is tested against.
