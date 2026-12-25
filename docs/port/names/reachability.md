# Reachability: every path between doze's parts, over TCP and UDP

Status: proposed 2026-12-12, research only (no code changed). Owner, 2026-12-12: "Make sure networking wise we cover
all cases which makes sure that different doze modules and doze containers and doze cloud etc... And both TCP and UDP
protocols."

("Engine module" below is a database module of that time: postgres, valkey and the others went on 2026-12-25, and those
programs are containers now. Their paths are the ones of a stack's container.)

This note lists every path a connection or a datagram can take between doze's parts, says for each whether it works
today, and gives the evidence. Where a path does not work it says why and what fixes it, in which repository. It
then designs UDP end to end, proposes one reachability suite that runs the whole matrix, and gives the build order.

Read from origin/main on 2026-12-12: doze 4af3904b9, doze-containers 3c7551c, doze-cloud 0e08dce4, doze-broker
4e411152, doze-examples 5e11297. Paths below are relative to each repository; `dc:` is doze-containers, `cloud:` is
doze-cloud, `broker:` is doze-broker, `ex:` is doze-examples, and a bare path is this repository.

## The rule this note holds everything to

"The name is the address." A client anywhere doze runs (a program on the Mac, a stack's process, a container, a
Lambda function) reaches an instance at `<instance>.<stack>.doze:<port>`, and every address a service hands back
(Kafka's advertised broker, an SQS queue URL, a Lambda's `AWS_ENDPOINT_URL`) is one that works from where it is
used. With names off, the address is `127.0.0.1:<port>`, and the same must hold.

## How each part is reached today, in short

- **macOS, names on and set up (`Addressing::Own`).** Each name has its own address in 198.19.0.0/17
  (`crates/doze-names/src/pool.rs:7-12`). The block is routed to a tunnel owned by the network daemon (netd).
  netd rewrites each packet to the private port the service registered (`crates/doze-names/src/nat.rs:1-10`).
  It translates **TCP and ICMP echo only**: UDP, IPv6 and IP fragments are dropped without an answer
  (`nat.rs:132-184`; test `other_packets_are_dropped`, `nat_tests.rs:203`).
  Behind netd, the stack daemon's front listens on each instance's private port (TCP only). It wakes the instance
  and splices the connection to the engine's backend (`crates/doze-daemon/src/front.rs:1-7`).
- **Names on, machine not set up (`Addressing::Shared`).** Names are still claimed and resolve to 127.0.0.1, and
  ports must differ (`crates/doze-bind/src/plan.rs:97-104`).
- **Names off (`Addressing::Off`).** Every listener is on 127.0.0.1 (`crates/doze-bind/src/lib.rs:21-23`).
- **Linux.** Pool addresses are 127.0.x.y, bound directly with no translation (`pool.rs:6`;
  `crates/doze-names/src/listen.rs:50-58`). The resolver is at 192.0.2.53:5323 on `doze0`.
- **Containers on the built-in engine (macOS).** The engine's VM resolves `.doze` through the Mac (dc decision 0017).
  The agent's nftables `dns` chain moves a container's **TCP** to 198.19.0.0/17 and to the VM's router (the
  `host.docker.internal` address) onto a listener of the agent
  (dc `crates/doze-guest/src/linux/net/dns/sockets.rs:36-66`).
  The agent relays that TCP over vsock 10244 to the Swift helper, which dials the address on the Mac:
  - host request v1 dials the Mac's loopback;
  - v2 dials an address in the block;
  - neither request carries a protocol (dc `crates/doze-containers/vmm/hostlooprequest.swift:45-52`).

  UDP matches none of the rules. It leaves through Virtualization.framework's NAT
  (dc `crates/doze-guest/src/nft/rules.rs:179-185`).
- **Container to container** on one network is a Linux bridge inside the VM, with names from the embedded DNS at
  127.0.0.11 (dc `crates/doze-guest/src/linux/net/dns.rs:1-10`).
  - A **stack's** containers share no network. They reach each other by `.doze` name, through the front door
    (`docs/port/containers/stack-block.md:98-99`).
  - Traffic between two networks is dropped unless it goes through a published port (dc `nft/rules.rs:174-185`,
    read from the code; no doc says it).

## The matrix

**How to read it.**

- **Status:**
  - **works** means proven, with the proof level given;
  - **gap** means it does not work today, with the reason and the fix;
  - **unknown** means nothing proves it either way, with how to prove it;
  - **n/a** means the path is not meant to exist.
- **Proof levels:**
  - **Mac** is a recorded run on a real Mac: a script's PASS lines, a STATUS record, or a probe on this Mac on
    2026-12-12, below;
  - **VM** is a root run in the Lima VM or CI's guest boot;
  - **unit** is unit or integration tests with no real network path;
  - **code** is read from the code only.
- **Defaults:** macOS, names on and the machine set up (`Own`), and TCP, unless the row says otherwise. Each source
  has a UDP row, and Linux, Windows and IPv6 have their own sections.

**Probes on this Mac, 2026-12-12** (bun scripts, run as the user; no doze state was touched):

- **From the Mac to the `.doze` block.**
  - `shop.doze` resolves to 198.19.81.192.
  - A connected UDP socket to `shop.doze:47999` got **silence for 2 s**. To `127.0.0.1:47999` it got
    `ECONNREFUSED` at once.
  - `nc -z shop.doze 47999` (TCP) was refused at once.
- **From a Colima container** (Colima 0.10.3, vz, Lima user-mode network; `alpine:3`, removed after):
  - `host.docker.internal` and `host.lima.internal` are 192.168.5.2. Both reached a listener on the Mac's
    **127.0.0.1** over TCP **and UDP**: echo answered both ways.
  - `shop.doze` and `db.shop.doze` resolved to their 198.19 addresses.
  - `wget http://shop.doze/` got the stack's index page from doze's front door: **TCP to a `.doze` address works
    from Colima**.
  - UDP to `shop.doze:47999`: silence.
  - DNS over UDP to 1.1.1.1 was answered.
- **From a container on the built-in engine** (engine 0.1.4, the owner's Mac, names on and set up):
  - `db.shop.doze` resolved to 198.19.114.116.
  - `SELECT 1` to it over TCP succeeded: 175 ms the first time, which includes Postgres waking from sleep, then 6 ms.
    This is row 2.1 by a real client, not only `nc -z`.
  - `docker build` of a Dockerfile whose `FROM` is a remote image failed: BuildKit's lookups to the embedded DNS at
    127.0.0.11 timed out, so the base image could not be pulled (row 7.5). A doze-containers agent is fixing it.

### 1. A program on the Mac (also a stack's `app`, `task`, `service`)

A stack's process is a Mac process. It differs only in what its references render to. It listens on
`127.0.0.1:$PORT` (`crates/doze-engine/src/process.rs:16,177-180`), and the daemon's front fronts that port.

| # | To | Status | Evidence / reason / fix |
|---|---|---|---|
| 1.1 | engine module by name (`db.shop.doze:5432`) | works, Mac | `e2e_darwin.rs` (`hundreds_of_services_on_one_port_each_answer_as_themselves`, `an_unregistered_port_is_refused_at_once`); network audit 2026-11-26, valkey through a name (`PLAN.md`, "Stronger and lighter"); the owner's `shop` and `market` stacks |
| 1.2 | engine module by `127.0.0.1:<port>` (names off) | works, unit | `Addressing::Off` binds 127.0.0.1 (`doze-bind/src/lib.rs:21`); ex `shop/doze.hcl:7` documents `--var names=false`. No recorded run |
| 1.3 | engine module by name, `Shared` (names on, netd not serving) | unknown | Names render as `db.shop.doze:5432` resolving to 127.0.0.1 (`doze-bind/src/plan_tests.rs:243`). That holds only where `/etc/resolver/doze` exists and a doze program holds the resolver. On a Mac never set up, the name does not resolve, so a process given `DATABASE_URL` by name fails. Prove: reach check R-1.3 on a throwaway home with no resolver route |
| 1.4 | doze-cloud gateway by name (`cloud.shop.doze:4566`) | works, unit + in use | cloud `doze-aws/src/module/mod.rs:151-164,192-231` (backend on 127.0.0.1, advertised by name); cloud `doze-aws/tests/names_front_door.rs:233` (throwaway zone); shop's `worker` uses `module.cloud.url` daily |
| 1.5 | doze-cloud console (`http://cloud.shop.doze` through the front door) | works, unit | the console listener has route `@` (cloud `module/mod.rs:146-149`); test `the_server_under_doze_listens_and_serves_its_console_only_where_doze_granted` (cloud `module/tests.rs:219`) |
| 1.6 | a Lambda Runtime API | n/a | per function on 127.0.0.1, for the function only (cloud `aws-lambda/src/worker/boxed.rs:34-41`) |
| 1.7 | Kafka broker and its advertised address | works, unit + in use | listen on the granted 127.0.0.1 backend, advertise `events.shop.doze:9092` (broker `doze-kafka/src/module/mod.rs:239-268`; `the_broker_listens_where_doze_grants_and_advertises_the_address_clients_dial`, broker `module/tests.rs:135`); shop's `api` and `worker` use it |
| 1.8 | a container by `<name>.containers.doze:<port>` | works, Mac | dc `spikes/e0-containers/names/names-e2e-darwin.sh` checks 1-8; owner's run of 9 Dec (dc `docs/port/containers/STATUS.md:203-225`) |
| 1.9 | a container by network alias | n/a | aliases exist only in the VM's embedded DNS; the Mac uses the `.containers.doze` name |
| 1.10 | a stack's container by name (`search.shop.doze:7700`) | works, unit + in use | the stack's front fronts `port` (`stack-block.md:95-97`); `doze-daemon/src/container/tests.rs`. The `post` stack's `mail` runs this way |
| 1.11 | a stack app by name (`api.shop.doze:8080`, `http://api.shop.doze`) | works, Mac | probe above: the index lists `http://api.shop.doze -> 198.19.27.154:8080` |
| 1.12 | front door `https://*.doze` | works, Mac | `tools/machine-test` scenario 2 (declared domain, trusted https); `doze-names/tests/front_door.rs` (SecTrust on macOS) |
| 1.13 | `https://<name>.localhost` | n/a (not offered) | the front door refuses `localhost` names as domains (`doze-names/src/domains.rs:28-32`); browsers send `*.localhost` to loopback, where no route matches. Recorded as a choice, not a gap |
| 1.14 | the Mac's own loopback services | works | the system's own |
| 1.15 | the internet; names outside the zone a route sent here | works, Mac | netd forwards non-zone names to the machine's upstreams (`PLAN.md` decisions table) |
| 1.16 | **UDP** to any `.doze` address (1.1, 1.4, 1.7, 1.8, 1.10, 1.11) | **gap** | netd drops protocol 17 with no answer (`nat.rs:184`); probe above: silence, not refused. Clients hang until their own timeout. Fix: the UDP design below (netd, registry, front). Step 6 built: netd 8 translates UDP and refuses an unregistered port at once (`nat_udp.rs`; the owner proves it on a real Mac with `scripts/names-e2e-darwin.sh` before it is queued); step 7 built: the stack daemon relays it with wake (`front_udp.rs`), so a stack's UDP port answers by name once netd 8 is installed |
| 1.17 | UDP to a container's published port (`localhost:5353/udp`) | works, Mac | dc decision 0019; STATUS.md:559-573 (25/25 on the Mac, 23/23 Linux, datagrams up to 65,507 B) |
| 1.18 | UDP with names off (`127.0.0.1:<port>`) to a stack instance | gap | the daemon's front is TCP only (`front.rs:20`, `TcpListener`). A UDP server in an `app` binds `127.0.0.1:$PORT`, but `$PORT` is a private, changing port. Fix: the front's UDP relay below |

### 2. A stack `container` on the built-in engine (macOS)

| # | To | Status | Evidence / reason / fix |
|---|---|---|---|
| 2.1 | engine module by name | works, Mac | probe of 12 Dec: `SELECT 1` to `db.shop.doze` (198.19.114.116) from a container, 175 ms with the wake, then 6 ms; dc decision 0024; names-e2e check 5 reached `postgres.market.doze:5432` by connection (STATUS.md:203-225); root test `a_connection_to_the_doze_zone_is_moved_with_its_address_and_one_outside_it_is_not` (dc `crates/doze-guest/src/linux/net/hostloop_tests.rs:129`, VM) |
| 2.2 | engine module, names off (reference rendered `host.docker.internal:5432`) | works, Mac (by 0022's run; not yet against a stack) | A refusal was measured on 2026-12-08 on engine 0.1.0 (`stack-block.md`, section 4). dc decision 0022 (engine 0.1.1 onwards; doze pins 0.1.4) carries TCP for `host.docker.internal` on to the Mac's loopback when nothing answers at the router, and its Mac run of 8 Dec reached a server on 127.0.0.1 (dc STATUS.md:229-251), which is where the front door listens with names off. So the core's warning was stale on a Mac and is gone there; on Linux it stays and covers names on too (9.3, 9.4) (`container_vm::warnings_on`, step 3). R-2.2 (`tools/reach`) runs it against a stack |
| 2.3 | engine module by name, `Shared` | **gap** (from code) | `container_vm::from_vm` leaves `.doze` names alone (`container_vm.rs:1-4`). Under `Shared` the name resolves to 127.0.0.1, which inside a container is the container. Fix (doze-containers, the DNS of decision 0017): answer a `.doze` name the Mac resolves to loopback with the router address, so 0022 carries it. This one change covers every container, not only a stack's. Then R-2.3 |
| 2.4 | doze-cloud gateway by name | works, code (same path as 2.1) | the gateway is a granted 127.0.0.1 backend behind the front, like 2.1. No recorded run from a container |
| 2.5 | Kafka by name, and its advertised address | works, code | told `events.shop.doze:9092`, which 0024 carries. No test with a client in a container (broker agent search: none) |
| 2.6 | Kafka, names off or `Shared` | **gap** | it bootstraps through `host.docker.internal:9092` (rewritten) but is told `127.0.0.1:9092` in Metadata (broker `kafka-server/src/config.rs:100-116`), which in a container is itself: the classic Kafka-in-Docker failure. Fix (core, generic): a module declares that a listener hands its address back to clients (protocol minor 2.5, beside the transport, step 5), and `doze lint`/`up` warn when a container reads such an instance while names are off; doze-broker sets it at its next SDK move. Naming Kafka in core is not done: modules declare, the app stays generic. With 2.3's DNS fix `Shared` is covered too. A container-facing listener in doze-broker is the larger fix and is not proposed |
| 2.7 | another container by `.containers.doze` name | works, Mac | names-e2e check 5 |
| 2.8 | another container by network alias, same network | works, Mac | embedded DNS; Testcontainers alias run, 8 Dec (dc STATUS.md:531). Stack containers have no shared network (`stack-block.md:98`), so this is for `docker run` and Compose |
| 2.9 | a container on another network | n/a (dropped, as Docker) | dc `nft/rules.rs:174-185`, from code |
| 2.10 | a stack app by name | works, Mac | names-e2e check 5 (a stack's name by connection) |
| 2.11 | front door `https://*.doze` | works, Mac | names-e2e check 5, with `dev.doze.ca=true` / `trust_doze_ca` |
| 2.12 | the Mac's loopback through `host.docker.internal` | works, Mac | decision 0022, 8 Dec run (dc STATUS.md:229-251) |
| 2.13 | the internet | works, Mac | VZ NAT; 148/154 boots with immediate egress (dc STATUS.md:180-196) |
| 2.14 | **UDP** to any `.doze` address | **gap** | no `dns`-chain rule for UDP; the datagram leaves by NAT with the VM's source, which netd drops (`nat.rs:148`: `src != gw`). STATUS.md:227 says so. Fix: UDP design, container path |
| 2.15 | **UDP** to the Mac's loopback (`host.docker.internal`) | **gap** | UDP goes by NAT to the bridge address (192.168.64.1), never to loopback (dc decision 0022:78). A server on `0.0.0.0` answers; one on `127.0.0.1` does not. Fix: the same v3 host request |
| 2.16 | UDP container to container, same network | works, code | layer-2 bridge (dc `nft/mod.rs:46-50`). No UDP test between containers found. Prove with R-2.16 |
| 2.17 | UDP to the internet | works, Mac | UDP DNS to 8.8.8.8 after a wake, 0.04-0.11 s (dc decision 0017:13-14) |

### 3. A doze-cloud process (zip) Lambda

The function is a child process on the Mac (cloud `aws-lambda/src/worker.rs:79-87`).

| # | To | Status | Evidence / reason / fix |
|---|---|---|---|
| 3.1 | its Runtime API | works, unit | `AWS_LAMBDA_RUNTIME_API=127.0.0.1:<port>` (cloud `aws-lambda/src/rt/spec.rs:190-222`) |
| 3.2 | doze-cloud's services through `AWS_ENDPOINT_URL` | works, but **gap** for the rule | It is the gateway's **bound** address, `http://127.0.0.1:<private backend port>` (cloud `doze-aws/src/run.rs:131-132` sets it, `resume.rs:26` passes it on). That port changes every run, and calls skip the front. Every URL the function is handed back (QueueUrl, Location, SNS links; section "Addresses handed back") carries that private port. Fix (doze-cloud): give functions the advertised URL (`--advertise`, `http://cloud.shop.doze:4566`, or `127.0.0.1:4566` with names off) when one is set; the bound address only standalone |
| 3.3 | engine modules, Kafka, apps, the front door | works as 1.x | it is a Mac process; it uses whatever its function variables name |
| 3.4 | UDP anywhere `.doze` | gap as 1.16 | |

### 4. A doze-cloud container-image Lambda inside doze (the built-in engine, handed)

| # | To | Status | Evidence / reason / fix |
|---|---|---|---|
| 4.1 | its Runtime API at `host.docker.internal:<port>` (127.0.0.1 on the Mac) | unknown, likely works | the path is 2.12 (0022). `containers-and-names.md` "Not yet checked on a real doze" lists this; the tests use a fake engine that rewrites the host to 127.0.0.1 (cloud `aws-lambda/src/fake/run.rs:109-110`). Prove: the steps in doze-cloud #31, as R-4.1 |
| 4.2 | doze-cloud by `AWS_ENDPOINT_URL` | unknown | By name (`http://cloud.shop.doze:4566`) when the handed `host_name` equals `--advertise` and resolves to an address that is not loopback (cloud `aws-containers/.../handed.rs:32-56`, `lazy.rs:186-217`). Otherwise `host.docker.internal:<private port>` (cloud `rt/image.rs:210-230`), which works by 0022 but breaks the rule as 3.2 does. Prove: R-4.2 |
| 4.3 | engine modules, Kafka, apps by name | works, code (as 2.x) | only if the function's variables name them |
| 4.4 | UDP | gap as 2.14/2.15 | |

### 5. An ECS task (planned, not built)

`containers-and-names.md` step 5. No code: cloud has no ECS, awsvpc or Fargate (cloud agent search). What the plan
needs from this note:

- the `AWS_ENDPOINT_URL` rule of 4.2, with 3.2's fix;
- discovery by aliases on a per-stack network (row 2.8, works);
- the same UDP path as 2.14 when a task speaks UDP (a DogStatsD sidecar).

Status: n/a until built. Its rows join the suite with step 5.

### 6. A container on the developer's own engine (Colima, Docker Desktop, OrbStack, Podman), doze-cloud standalone

| # | To | Status | Evidence / reason / fix |
|---|---|---|---|
| 6.1 | doze-cloud's gateway and Runtime API through `host.docker.internal` / `host.containers.internal` (Mac 127.0.0.1) | works on Colima, Mac (probe); unknown on Docker Desktop, OrbStack, Podman | route choice: cloud `aws-containers/src/docker/who.rs:63-86`, test `the_route_to_this_machine_depends_on_where_the_engine_runs`. Docker Desktop and OrbStack document `host.docker.internal` reaching the host. Podman's pasta maps `host.containers.internal` but not the host's loopback without `--map-host-loopback` (podman issue 28718). Prove: R-6.1 per engine |
| 6.2 | a `.doze` name (a stack's module, an app, Kafka's advertised address) | works on Colima, Mac (probe: resolved, TCP to the front door answered); unknown elsewhere | Lima's user-mode network opens the connection as a process on the Mac, so netd sees the Mac's own source. Docker Desktop (gVisor stack) and OrbStack likely do the same; unproven. Prove: R-6.2 per engine |
| 6.3 | UDP to the Mac's loopback | works on Colima, Mac (probe); unknown elsewhere | gvisor-tap-vsock's UDP proxy (90 s idle, 65,507 B buffer). Docker Desktop has one forum report of failure |
| 6.4 | UDP to a `.doze` address | gap | netd (1.16); probe: silence |
| 6.5 | doze-cloud inside doze with the user's own socket (`aws { containers { socket } }`) | as 6.1/6.2 | the handed engine is not used (`containers-and-names.md`, step 3) |
| 6.6 | Linux, native engine | works, unit | `HostConfig.NetworkMode="host"`, host 127.0.0.1 (cloud `who.rs`, `docker/body.rs:48-50`); rootless Docker refused as unreachable |

### 7. BuildKit `RUN` steps and `--network host` containers (built-in engine)

| # | To | Status | Evidence / reason / fix |
|---|---|---|---|
| 7.1 | `RUN` to a `.doze` name, or to the Mac's loopback | **gap** | no `dns` chain in `RUN`'s namespace; it reaches only the bridge address (dc STATUS.md:253-262; decision 0024:49-50). Fix (doze-containers): install the agent's host rules and the 0017 resolver in the builder's `RUN` namespace (the builder is a container on `doze-builder`, dc `src/build/kit/builder.rs:202`) |
| 7.2 | `RUN` to the internet (packages) | works, in use | every image build pulls through it; no isolated record. Engine 0.1.4 fails earlier, at the pull of a remote `FROM` (7.5) |
| 7.3 | `--network host` to a `.doze` name or the Mac's loopback | **gap** | the VM's own namespace has no DNS server and no host rules (decision 0022:79; STATUS.md:255). Fix (doze-containers): the same rules in the VM's root namespace, for host-network containers only |
| 7.4 | UDP from either | gap | as 2.14/2.15 |
| 7.5 | BuildKit pulling a remote `FROM` image | **gap**, Mac (engine 0.1.4) | probe of 12 Dec: `docker build` with a remote `FROM` fails because BuildKit's lookups to the embedded DNS at 127.0.0.11 time out. Fix (doze-containers): in progress by its agent; it lands as an engine release. Prove: R-7.5, `docker build` of `FROM alpine:3` with no local copy |

### 8. A module process itself, calling out

| # | From → to | Status | Evidence / reason / fix |
|---|---|---|---|
| 8.1 | doze-cloud → an SNS http(s) subscriber, an EventBridge API destination, a Step Functions HTTP task, an API Gateway HTTP integration at a `.doze` name | works, code | `aws-webhook` resolves through the system `getaddrinfo`, so `.doze` resolves on the Mac, and `localhost` goes to 127.0.0.1 then ::1 (cloud `aws-webhook/src/lib.rs:15-16,197-213`). `https://` needs doze's CA in the OS store, which the one-password setup trusts. No recorded run. Prove: R-8.1 |
| 8.2 | doze-cloud → AWS targets (SQS, Lambda destinations, EventBridge to SNS) | n/a | in process over `aws_peers`, no network (cloud `eventbridge/deliver.rs:144-160`) |
| 8.3 | doze-cloud → Kafka (event-source mapping) | n/a (not built) | returns 501 (cloud `aws-lambda/src/mappings.rs:427-434`) |
| 8.4 | doze-cloud → SES relay | works, unit | its own SMTP client; outside the zone |
| 8.5 | doze-broker → anything | n/a | the module's own client uses the backend directly (broker `module/client.rs:1-4`) |
| 8.6 | any module → UDP | n/a | no module sends or serves UDP (`UdpSocket` appears in none of their crates) |

### 9. Linux (names on, set up; the Lima VM)

| # | Path | Status | Evidence / reason / fix |
|---|---|---|---|
| 9.1 | process → a name (127.0.x.y, bound directly) | works, VM | `scripts/names-e2e-linux.sh`, 2026-11-13: `resolvectl query web.n5e2e.doze` answered by netd (`PLAN.md`, N5) |
| 9.2 | process → a name, UDP | gap | the front binds TCP only; the kernel answers port-unreachable, so a client fails at once rather than hanging. Fix: the front's UDP relay (no netd work on Linux) |
| 9.3 | a container on the doze engine → a `.doze` name | gap | no names for containers on Linux (`docs/containers/names.md`, "What it does not do"). 127.0.x.y in a container's namespace is its own; the engine is a system service and the registry is one person's. Out of scope for this round; said so |
| 9.4 | a container → the host | works, code | the names are the bridge gateway (dc `ARCHITECTURE.md:466-468`); doze-cloud uses host networking (6.6) |
| 9.5 | names off | as macOS 1.2 / 1.18 | |

### 10. Windows (note only)

- There is no network daemon. 127.0.0.0/8 is local, so names bind their addresses directly, as on Linux.
- `.doze` goes through an NRPT rule to 127.0.0.53:53, proven on the elevated CI runner (`PLAN.md`, N5).
- There is no container engine: the container modules are `*_off.rs`.
- UDP to a name would work as soon as the front binds UDP, with no translation.
- Not tested beyond the CI run.

### 11. IPv6

- The zone is IPv4 only:
  - addresses come from 198.19.0.0/17 or 127.0.x.y;
  - the resolver answers A, and gives an empty NOERROR to AAAA (`PLAN.md`, libraries table);
  - netd drops IPv6 (`nat.rs:136`);
  - the front door binds the IPv4 wildcard on purpose (`PLAN.md` decisions: `:80` would take IPv6 and lose IPv4).
- A dual-stack client asks AAAA, gets nothing, and uses A. An IPv6-only client cannot reach a name. On a laptop
  that is no case we know of, so it is recorded, not planned.
- In containers there are no IPv6 networks (dc STATUS.md:586). Published ports bind `::` and work (STATUS.md:568).
- Status: works for dual-stack (code); gap, accepted, for IPv6-only.

## Addresses a service hands back

| What | What it says | From where it works | Status |
|---|---|---|---|
| Kafka advertised listener | `--advertised-host/port` from the grant: `events.shop.doze:9092` (`Own`, `Shared`), `127.0.0.1:9092` (off) (broker `doze-kafka/src/module/mod.rs:239-268`) | the Mac (all modes); built-in containers by name (`Own`); Colima by name (probe 6.2) | works `Own`; **gap** for containers with names off or `Shared` (2.6) |
| SQS `QueueUrl`, S3 `Location`, SNS `SubscribeURL`/`UnsubscribeURL`, CloudFormation `ResponseURL`, IAM OIDC issuer, API Gateway v2 `ApiEndpoint` | `http://` + the request's `Host` header (cloud `aws-gateway/src/head.rs:71-83`) | wherever the caller's host works. A URL made through `cloud.shop.doze` works from the Mac and from built-in containers. One made through `host.docker.internal:<port>` works only in containers. One made by a process Lambda carries the private port (3.2) | works when callers use the name; **gap** through 3.2 and 4.2's fallback. A URL stored by one client and used by another breaks across those boundaries. SDKs that send the queue URL but dial their configured endpoint (the JSON protocol) are not hurt; a URL printed, stored or followed is |
| S3 presigned URL | made by the client SDK from its own endpoint; the gateway only verifies (cloud `aws-gateway/src/presign.rs`) | wherever the presigner's endpoint works. The signature covers `Host`, so it cannot be rewritten | works by name; a URL presigned through `host.docker.internal` does not open in the Mac's browser (inherent; the name avoids it) |
| S3 virtual-hosted bucket | needs an `s3` label: `b.s3.<region>.cloud.shop.doze` (cloud `s3host.rs:23-44`) | everywhere the name works; https through the front door's minted leaf | works, unit (`names_front_door.rs`) |
| Lambda function URL | `http://<id>.lambda-url.<region>.<host>:<port>/`; an IP or `localhost` host becomes `localhost` (cloud `aws-lambda/src/urls.rs:13-31`) | by name: everywhere names work. Names off: `localhost` in a container is the container | works by name; gap with names off from containers (minor; the doc says use names) |
| Lambda `AWS_ENDPOINT_URL` | process: the private bound port (3.2); container: by name or `host.docker.internal:<private port>` (4.2) | inside the function | **gap** for the rule (3.2); the fix is one place in doze-cloud |
| Runtime API | `host.docker.internal:<port>` or 127.0.0.1 | inside the function only, by design | n/a |
| A stack reference (`module.db.url`) in a container | loopback hosts become `host.docker.internal`, names kept (`container_vm.rs`) | see 2.2, 2.3 | as those rows |

## Count

Every row above that has a status, and the hand-back table, counted once. Rows that point to another row ("as
1.x") are counted.

| Status | Rows |
|---|---|
| works, Mac (a recorded run or today's probe) | 20 |
| works, VM, unit or code only | 21 |
| gap | 21 |
| unknown | 3 |
| n/a | 10 |

Rows 6.1 to 6.3 are counted as works on Colima. On Docker Desktop, OrbStack and Podman they are unknown: three more
unknowns per engine.

Of the gaps:

- 9 are UDP: 1.16, 1.18, 2.14, 2.15, 3.4, 4.4, 6.4, 7.4 and 9.2. UDP by name from the Mac to a container's own port
  (decision 0023:49) is in 1.16.
- 6 break today's TCP use: 2.3, 2.6, 3.2, 7.1, 7.3 and 7.5 (7.5 found on the owner's Mac on 12 Dec; a
  doze-containers agent is on it).
- 4 are in the hand-back table: Kafka, the URLs built from `Host`, function URLs and `AWS_ENDPOINT_URL`. They come
  from 2.6, 3.2 and 4.2.
- 2 are accepted: IPv6-only clients, and Linux containers (9.3) for this round.

## Top gaps, in priority order

1. **3.2 + hand-backs: process Lambdas get the gateway's private port** (doze-cloud). Every function a stack runs
   hands out URLs with a port that changes each run. Fix: `set_endpoint` takes the advertised URL when doze gives
   one (cloud `doze-aws/src/run.rs:131-133`, `resume.rs:26`). It is one call; 4.2's fallback takes the same value
   rewritten for the container's host.
2. **2.3: `Shared` names resolve to loopback inside containers** (doze-containers, the 0017 DNS). A `.doze` answer
   that is loopback becomes the router address, so 0022 carries it to the Mac. This fixes stack containers, a
   developer's `docker run` and container Lambdas at once.
3. **2.2: the core's names-off warning was stale on a Mac** (core, done in step 3). Decision 0022 carries the
   address; the warning now speaks on Linux only, where it is true whatever the names. R-2.2 runs it against a stack.
4. **2.6: Kafka from a container with names off** (core, step 5). A generic declaration (a listener that hands its
   address back) and a lint and `up` warning in words, with the fix (names on); doze-broker sets the declaration.
5. **7.5, then 7.1, 7.3: BuildKit cannot pull a remote `FROM` on engine 0.1.4** (doze-containers, in progress). Then
   **7.1, 7.3: `RUN` steps and `--network host` reach no `.doze` name and not the Mac's loopback** (doze-containers).
   Install the host rules and resolver in those namespaces.
6. **4.1, 4.2: container Lambdas inside doze have never run on a real doze.** Run doze-cloud #31's steps as R-4.x.
7. **UDP** everywhere a name is involved: the design below. No user is blocked today (no module speaks UDP and no
   example stack has a UDP server), but statsd, syslog and a DNS server in a stack are ordinary, and a container
   that speaks UDP to a name hangs where it should fail.
8. **1.3: `Shared` on a Mac that has never been set up.** Prove; if names do not resolve there, render
   `127.0.0.1` instead of the name in `Shared` when no resolver route exists (core, `doze-bind`).

## UDP, end to end

### Who uses UDP (checked)

| Use | UDP? | Port | What doze must carry |
|---|---|---|---|
| statsd | yes, the default | 8125 | datagrams to a stack's sink; keep under 1,432 B by convention (statsd `docs/metric_types.md`) |
| DogStatsD (Datadog agent) | yes, the default since Agent 6; a Unix socket is the alternative | 8125 | the same |
| syslog | yes, RFC 5426 | 514 | at least 2,048 B |
| a DNS server in a stack (CoreDNS, dnsmasq, Consul's 8600) | UDP and TCP | 53, 8600 | both protocols on one port: the declaration must allow it |
| HTTP/3 / QUIC | yes (RFC 9000/9114) | any, usually 443 | full-MTU datagrams; source port changes (QUIC migration) |
| WireGuard, SIP/RTP, game servers | yes | various | long-lived flows; idle timeouts matter |
| memcached UDP | off by default since 1.5.6 | 11211 | rarely |
| Jaeger agent (compact Thrift) | yes, deprecated | 6831/6832 | rarely |
| OpenTelemetry OTLP, Zipkin, etcd | **no**: gRPC/HTTP on TCP | 4317/4318, 9411, 2379 | nothing new |
| mDNS | multicast | 5353 | **never** carried by a relay; not a goal |

So a stack needs UDP for metrics and logs sinks, a DNS server and QUIC. Only the first two are common in local
development.

### How others carry it

| Tool | Published UDP ports | Container → host loopback, UDP | UDP by name |
|---|---|---|---|
| Docker Desktop (gVisor stack since 4.19; vpnkit before) | yes; old bugs with IPv6 and conntrack | documented name, UDP undocumented; one failure report | no names |
| OrbStack | yes; many fixes (reply packets, IPv6, idle flows, >1,472-byte datagrams dropped until 2.2.3) | unconfirmed | `.orb.local` over UDP unconfirmed |
| Colima / Lima | gRPC forwarder carries UDP; Lima 2.0 forwards UDP by default | **works** (probe; gvisor-tap-vsock `UDPProxy`, 90 s idle, 65,507 B) | no names |
| Podman (pasta, gvproxy on a Mac) | yes; `-p 53/udp` | `host.containers.internal`, but not the host's loopback without `--map-host-loopback` | no names |
| Linux docker-proxy | yes, userland proxy per client, 90 s idle; the container sees the proxy's source | n/a | no names |

Sources:

- docker.com, "How Docker Desktop networking works under the hood", and the 4.19 release notes;
- docs.orbstack.dev/release-notes;
- lima-vm.io/docs/config/port and the Lima v2.0.0 release notes;
- containers/gvisor-tap-vsock `pkg/services/forwarder/udp_proxy.go`;
- docs.podman.io `podman-run`, and podman issue 28718;
- moby `cmd/docker-proxy/udp_proxy.go`.

Common shape: a relay keeps state per client address, has an idle timeout of about 90 s, and relays datagrams of up to
65,507 B. Every relay loses the client's source address, except one that rewrites packets (vmnet, pasta with its
own forwarder). doze can do better on the Mac's side, because netd already rewrites packets with no state.

### 1. Declaring a UDP port

- **Module protocol** (`doze-module-proto`, minor 2.5): `msg::instance::Listener` gains `#[n(5)] #[cbor(default)]
  transport: Transport`, with values `Tcp` (the default, what an older module means), `Udp` and `Both`. `Both` is for
  DNS: one port, both protocols. `Granted` is unchanged: the address is `host:port` for either. An older host ignores
  the field, so a module that needs UDP checks the host's minor and says so.
- **doze.hcl** (`doze-config`): `app`, `service` and `container` take `protocol = "udp" | "tcp" | "both"` beside
  `port`, default `"tcp"`. The planned nested `listener "<name>" { port = …, protocol = … }`
  (`stack-block.md:119-121`) takes it too. References (`.address`, `.port`) are unchanged. `.url` is empty for a UDP
  port, as for any port that is not HTTP, unless a `service` or a `container` writes a `url` of its own
  (`docs/port/containers/stack-block.md`). Example, a metrics sink in a stack:

  ```hcl
  service "statsd" {
    run      = "./statsd-sink --udp $HOST:$PORT"
    port     = 8125
    protocol = "udp"
  }
  ```

  The process gets `$HOST`/`$PORT` as today: a private 127.0.0.1 port that the front relays to (section 4).
- **doze-bind** (`plan.rs`): `ListenerPlan` carries the transport. Two listeners may share a port number if their
  transports differ. A UDP listener has no front-door routes and no http.

### 2. The registry and the ports file

- `names.ports.json` (`crates/doze-names/src/ports.rs`) and `Entry::ports` keep TCP keys as they are (`"5432"`). UDP
  keys are `"8125/udp"`. A netd from before this skips them: it reads keys with `parse::<u16>()` and ignores any that
  fail (`table.rs:64`). So an old netd and a new stack live together, and UDP simply does not reach until setup
  installs the new netd. That is the "one password heals everything" path: a new `VERSION_DARWIN`.
- `PortTable` (`nat.rs`): the key gains the protocol in bits 48-55. The maps and the hash are otherwise as now.
- `Lease::forward_udp(public, private)` and `Lease::listen_udp(port)`, beside the TCP calls (`listen.rs`). On Linux
  and Windows they bind the name's own address (`UdpSocket::bind(public)`); on macOS they bind the gateway at port 0
  and register it.

### 3. netd: stateless UDP translation (`crates/doze-names/src/nat.rs`)

- **The same trick as TCP.** A client's datagram `G:sport → V:public` becomes `V:sport → G:private`. The service's
  answer `G:private → V:sport` becomes `V:public → G:sport`. It is looked up in the table by (V, port, udp), the
  service's side first, as TCP does. No state per flow, so a restarted netd loses nothing.
- **Checksum.** In IPv4 a zero UDP checksum means "none", and stays zero. Otherwise it is computed whole, with the
  pseudo-header for protocol 17 and the UDP length, for the reason `nat.rs:124-130` gives for TCP. A result of zero is
  sent as 0xFFFF (RFC 768).
- **An unregistered port gets ICMP port unreachable** (type 3, code 3, from V to G, carrying the IP header and the
  first 8 bytes, at most 576 bytes in all). This is what 127.0.0.1 does. A connected socket gets `ECONNREFUSED` at once
  instead of the silence the probe saw. It is rate-limited to 100 a second, as kernels do.
- **ICMP errors from the service side** are translated too. Example: a service on the private port died, and the
  kernel answers `G → V` with an unreachable that embeds `V:sport → G:private`. The outer addresses are swapped, and
  the embedded header's addresses and port are mapped back. The embedded header's checksum is left alone (RFC 5508's
  practice) and the ICMP checksum is recomputed. This also gives TCP's errors a meaning today's netd drops.
- **Fragments.**
  - The tunnel's MTU is 16,384 (`netd.rs:44`). The Mac's own stack fragments a datagram larger than about 16,356 B
    before netd sees it.
  - Today netd drops every fragment (`nat.rs:143-145`). That is right for TCP, where nothing local sends one. For UDP
    it would lose every large datagram, and DNS answers with EDNS and syslog bursts can be large.
  - The design: a non-first fragment carries no ports, so it is translated by its addresses alone (swap V and G). That
    is the same for every fragment of a flow, so it is stateless and is accepted if V has any UDP port registered.
  - The first fragment carries the UDP header. Its port is rewritten, and its checksum, which covers the whole
    datagram, is **adjusted** per RFC 1624.
  - The adjustment is right here, where it was refused for TCP: a fragmented datagram's checksum is always complete,
    because the stack must compute it in software before it fragments (the hardware cannot finish it across
    fragments).
  - The receiving kernel reassembles. Tested by fuzz (`fuzz_packet` gains UDP and fragment seeds) and by a round-trip
    test that fragments a 60,000-byte datagram.
- **The largest datagram** is 65,507 B (IPv4). netd's read buffer is already 65,535 (`netd.rs:107`).
- **Checking the process.** TCP checks the service's pid on each SYN (`first_packet`, `TableCache::check_connection`).
  UDP has no first packet, so the check runs when the table is rebuilt (on each registry write, and every 60 s), as
  for the rest of the table. A datagram to a dead service gets the kernel's unreachable, translated as above.
- **Weight and speed.** About 150 lines and no new dependency. The packet loop is unchanged, so the benchmark
  (`cargo bench -p doze-names --bench translate`) adds a UDP case and must not slow the TCP ones.

### 4. The stack daemon's front: a UDP relay with wake (`crates/doze-daemon/src/front_udp.rs`, new)

doze sits in front of every instance so that a connection wakes it and holds it awake (`front.rs:1-7`). UDP gets the
same.

- **Sockets.** One `tokio::net::UdpSocket` per UDP listener:
  - on macOS, on the private port netd translates to;
  - on Linux and Windows, on the name's own address;
  - with names off, on `127.0.0.1:<port>`.
- **Sessions.** One session per client address. Each has a connected socket to the instance's backend (the private
  127.0.0.1 port the process or engine listens on).
  - The first datagram of a new session wakes the instance (`Cause` as for TCP) and is held until it is ready: at most
    64 datagrams or 256 KiB, for at most 30 s, the bound of dc decision 0019. Later ones are passed straight through.
  - A session counts as a holder while it lives. A statsd client that sends every second keeps its sink awake, which
    is right.
  - A session ends after 60 s with no datagram either way (0019's engine side; docker-proxy and gvisor-tap-vsock use
    90 s).
  - At most 1,024 sessions per listener (0022's bound). Past that the oldest idle one goes.
- **Source address.** The instance sees the relay's address, not the client's, as with every relay in the table above.
  The Mac's packet rewrite would let the front pass the client's address through, but only with the instance bound to
  a translated address of its own. That is the "direct" alternative below, not this step.
- **Engines and modules.** A module's UDP listener gets a UDP backend granted as TCP ones are (D13: a loopback port).
  No engine module needs one today.

### 5. The container path (built-in engine, doze-containers)

- **The rule.** The agent's `dns` chain gains UDP twins of decision 0024's and 0022's rules:
  - `ip daddr 198.19.0.0/17 udp` → the agent's UDP host listener at 127.0.0.11;
  - `ip daddr <router> udp dport != 53` → the same listener.

  Both are in the container's namespace, at the same hook (dc `crates/doze-guest/src/linux/net/dns/sockets.rs:36-66`).
- **The original destination.** For redirected UDP, `IP_RECVORIGDSTADDR` on the listener gives it per datagram. The
  kernel fills it from conntrack's original tuple for nat-redirected flows as for TPROXY. That is to be proven first,
  by a root test in the Lima VM beside `hostloop_tests.rs:129`. If it does not hold, the fallback is a TPROXY rule in
  the mangle table.
- **Sessions in the agent.** One per (container source, original destination). Each opens a vsock stream to the helper
  on 10244 with a new **host request v3**: `[3, proto, a, b, c, d, port_hi, port_lo]`, 8 bytes.
  - `proto` is 17. An address of 0.0.0.0 means "the Mac's loopback", 127.0.0.1 then ::1, as v1.
  - Anything else must be inside the block, as v2.
  - The answer codes are as now.

  v1 and v2 stay as they are, and an older helper refuses v3 with "failed", so the agent can tell.
- **Framing.** After the answer, each datagram is carried with a two-byte big-endian length, both ways. That is the
  framing the containers protocol already uses for a published UDP port's `dial`
  (`crates/doze-containers-proto/src/guest.rs:233-248`; `lib.rs:73`). The same limits apply: 65,507 B, and the stream
  ends after 90 s idle.
- **The helper** (dc `vmm/hostloop.swift`). For v3 it opens a UDP socket on the Mac connected to the address (a block
  address, or 127.0.0.1) and relays.
  - A datagram the helper sends to 198.19.x.y leaves through netd's tunnel with the Mac's own source, so netd's
    `src == gw` rule holds, as for TCP today.
  - An `ECONNREFUSED` on the Mac's socket (the ICMP from step 3) is passed back as a frame of length 0. The agent turns
    that into an ICMP port unreachable to the container, so a container's client fails at once too.
- **By name to a container's own UDP port** (decision 0023:49, "UDP by name", from the Mac). The engine listens on the
  doze network gateway for each exposed or published `/udp` port, as it does for TCP. It registers `<port>/udp`
  (step 2) and carries datagrams with `dial` `"protocol":"udp"`, which exists.
- **Not here.**
  - Source addresses are not kept: the container sees the helper's socket, the Mac's service sees the helper.
  - Multicast (mDNS) is not carried.
  - Containers on Linux get no names (9.3).

**Rejected alternative: let UDP go by the VM's NAT and have netd accept the bridge's sources.** A datagram from a
container to 198.19.x.y already reaches the tunnel with source 192.168.64.x. netd could swap addresses and write the
answer back to the bridge, and it would keep the container's source address. It depends on the Mac forwarding between
`bridge100` and the tunnel, which vmnet's private NAT rules decide and nothing documents. It also widens netd from "the
Mac's own packets" to "any VM's". The helper path matches TCP's (0024) and needs neither.

### 6. Published UDP ports and Linux

- Published UDP ports (decision 0019) are unchanged. They already work (1.17).
- On Linux, the front binds UDP on 127.0.x.y directly (step 4), with no netd work. Containers on Linux reach the host
  through the bridge gateway (9.4); `.doze` from them is 9.3.

### Weight

- netd and `doze-names`: about +5 KB.
- The front's relay: about +20-40 KB. tokio's UDP is already linked, since the resolver uses it.
- The config words and the protocol field: about 1 KB.
- The agent and the helper: a few KB each, in the engine's set, which has its own line.
- Each step measures against its line (`cargo xtask weight doze-cli`) and records it in `docs/port/weight/`.

## The reachability suite

One list of checks, one runner, three places to run it. It lives in core at `tools/reach/` (bun):

Built in step 3 (2026-12-12): the Mac, VM and CI slices below that exist today; the UDP rows join as steps 6 and 7
land.

- `checks.ts` is the matrix as data. Each check has `id` (the row number above), `from`, `to`, `proto`, `mode`
  (`own`/`shared`/`off`), `where` (`ci`/`vm`/`mac`), `cmd` and `expect`.
- `run.ts` runs a slice: `just reach --where mac --stack <dir>`.
- `udp.ts` is the probe used today: echo, ask, and refused-or-silent.

The runner writes one proof file per run in the `tools/machine-test` style. The rows in this note get their status
from the last proof file, not from memory.

### Where each part runs

| Where | What | Privilege |
|---|---|---|
| CI (Linux x86_64) | unit: `nat_tests` UDP cases, fragments, ICMP; `fuzz_packet` seeds; `doze-bind` transports; config words; `front_udp` against the scripted engine (wake on the first datagram, held datagrams, idle end, 1,024 bound). End to end, unprivileged: a throwaway stack on 127.0.x.y with a bun UDP echo `service`, Off and Own (Linux binds those addresses with no root): R-9.1, R-9.2, R-1.2, R-1.18 | none |
| Lima `doze-ubuntu` | `scripts/names-e2e-linux.sh` extended with UDP through the resolver's names (R-9.x); the containers agent's root tests: UDP redirect and `IP_RECVORIGDSTADDR` (dc `hostloop_tests.rs`, new UDP twins), run by dc's guest-boot CI | sudo in the VM |
| A real Mac, throwaway zone | `scripts/names-e2e-darwin.sh` (netd for a throwaway home, root) gains: UDP echo through a name; an unregistered UDP port refused at once; a 60,000-byte datagram through fragments; an old ports file with `/udp` keys read by the new netd; ICMP from a dead service | owner, one sudo |
| A real Mac, the engine | dc `spikes/e0-containers/names/names-e2e-darwin.sh` gains checks 9a-9e: a container's UDP to a stack's name; to the Mac's loopback; to another container's `.containers.doze` UDP port; from the Mac to a container's UDP port by name; refused at once for an unregistered port | owner, no sudo |
| A real Mac, the owner's stacks (read-only) | `just reach --where mac --stack ../doze-examples/shop`: connects only; changes no file; wakes what it touches, as any client does | owner, no sudo |

The machine-state rule (`privileged-p1.md` and the "no quirks" rule) applies to setup's new netd job version, not to
the packet path. `setup_darwin` and the doctor's state table gain the row "netd 7 installed, stack has a UDP port →
repair offers the update", run twice to show idempotence. The real-Mac machine test (`tools/machine-test`, with
`--with-zone`) runs before the netd change is queued.

### The checks on the owner's Mac with `shop`

`shop` has postgres `db`, valkey `cache`, kafka `events`, aws `cloud`, container `search`, `mailpit` and the apps.
It has nothing that speaks UDP. The UDP checks need one, which means a change to `shop`: a small bun UDP echo
`service "echo"` with `protocol = "both"`, in doze-examples. That changes a running stack, so it needs the owner's
go-ahead. Until then, the UDP checks run on the throwaway zone only.

| Check | Command (from `ex:shop`) | Expect |
|---|---|---|
| R-1.1 | `nc -z -G 2 db.shop.doze 5432; nc -z -G 2 cache.shop.doze 6379` | 0 |
| R-1.4 | `aws --endpoint-url http://cloud.shop.doze:4566 sqs get-queue-url --queue-name orders` | URL host `cloud.shop.doze:4566` |
| R-1.7 | `kcat -L -b events.shop.doze:9092` | broker `events.shop.doze:9092` |
| R-1.10 | `curl -sf http://search.shop.doze:7700/health` | 200 |
| R-1.11 | `curl -sf http://api.shop.doze/healthz` | 200 |
| R-1.12 | `curl -sf https://api.shop.doze/healthz` | 200, trusted |
| R-1.16 | `bun tools/reach/udp.ts ask echo.shop.doze 9000` | today: silence; after: echo; unregistered port: refused within 100 ms |
| R-2.1 | `doze containers run --rm alpine sh -c 'nc -z db.shop.doze 5432'` | 0 |
| R-2.2 | the same with names off, against a throwaway copy of shop on other ports | 0 (then drop the warning) |
| R-2.3 | a throwaway home in `Shared`, a container reading `module.db.address` | 0 after the DNS fix |
| R-2.5 | `doze containers run --rm edenhill/kcat:1.7.1 -L -b events.shop.doze:9092` | broker `events.shop.doze:9092`, and a produce succeeds |
| R-2.12, R-2.15 | `bun tools/reach/udp.ts echo 127.0.0.1 47811` on the Mac; a container asks `host.docker.internal:47811` over TCP and UDP | TCP echo; UDP echo after the v3 request |
| R-2.16 | two containers on one user network, UDP echo by alias | echo |
| R-3.2 | invoke a zip function in shop's `cloud` that returns `AWS_ENDPOINT_URL` and `CreateQueue`'s URL | `http://cloud.shop.doze:4566`, after the fix |
| R-4.1, R-4.2 | doze-cloud #31's image function on the built-in engine, returning its variables and calling SQS | answers; endpoint by name |
| R-6.1, R-6.2, R-6.3 | the probe of this note (`in-container.sh`) against each installed engine's socket (Colima, Docker Desktop, OrbStack, Podman) | TCP and UDP echo to the loopback; `.doze` by TCP |
| R-7.5 | `docker build` of `FROM alpine:3` with no local copy | the build succeeds |
| R-7.1, R-7.3 | `docker build` with `RUN nc -z db.shop.doze 5432`; `docker run --network host alpine nc -z db.shop.doze 5432` | 0 after the engine fix |
| R-8.1 | an SNS https subscription to `https://api.shop.doze/hook` | delivered |

## Build order

Each step is its own pull request, gated as its repository says.

| Step | Repo | What | Files | Weight | The owner runs |
|---|---|---|---|---|---|
| 1 | doze-cloud | Functions get the advertised URL (3.2); a container function's fallback keeps the advertised port | `crates/doze-aws/src/run.rs`, `resume.rs`, `crates/aws-lambda/src/lib.rs` (`set_endpoint` takes both), `rt/image.rs`, tests in `aws-lambda/src/tests/` | ~0 | nothing; next module tag |
| 2 | doze-containers | `.doze` answers on loopback become the router address (2.3) | `vmm/` DNS answer (decision 0017's helper side) or the agent's `dns.rs`; a new decision 0025 | ~0 | engine release; R-2.3 |
| 3 | core | `tools/reach/` (checks, runner, `udp.ts`); the R-2.2 verdict; drop or keep the names-off warning; the Kafka warning (2.6) | `tools/reach/*`, `tools/ci-plan/rules.ts`, `crates/doze-config/src/container_vm.rs`, `docs/port/containers/stack-block.md`, this note's statuses | ~0 | `just reach --where mac --stack …/shop` once |
| 4 | doze-containers | Host rules and the resolver in `RUN` steps and `--network host` (7.1, 7.3) | `crates/doze-guest/src/linux/net/dns/sockets.rs`, `src/build/kit/builder.rs`, STATUS.md | small (agent) | engine release; R-7.x |
| 5 | core | UDP in the declaration: protocol minor 2.5 `Listener.transport`; doze.hcl `protocol`; doze-bind; `/udp` keys; `PortTable` keyed by protocol; `Lease::listen_udp`. SDK tag | `crates/doze-module-proto/src/msg/instance.rs`, `version.rs`, `crates/doze-config/src/{container,command,model}.rs`, `crates/doze-bind/src/plan.rs`, `crates/doze-names/src/{ports,table,listen}.rs` | ~1 KB | nothing |
| 6 | core | netd UDP: translation, ICMP unreachable, fragments, ICMP errors; `VERSION_DARWIN` 8 | `crates/doze-names/src/nat.rs`, `nat_tests.rs`, `netd.rs`, `fuzz/fuzz_targets/fuzz_packet.rs` and seeds, `benches/translate.rs`, `scripts/names-e2e-darwin.sh`, `docs/port/weight/` | ~+5 KB | `scripts/names-e2e-darwin.sh` (one sudo), then `doze doctor --fix` (one password) to install netd 8 |
| 7 | core | The front's UDP relay with wake and holders; Linux binds directly | `crates/doze-daemon/src/front_udp.rs` (+ tests), `front.rs` (spawn), `crates/doze-engine/src/process.rs` (`$PORT` for UDP), `docs/port/core/behaviours/daemon.md` | +20-40 KB | `just reach --where mac` on a throwaway stack |
| 8 | doze-containers | UDP to the block and the loopback: nft rules, the agent's UDP host listener, host request v3, the helper's UDP relay; UDP by name to a container's port; decision 0026 | `crates/doze-guest/src/linux/net/dns/sockets.rs`, `hostloop.rs` (+ a `hostloop_udp.rs`), `hostloop_tests.rs`, `vmm/hostlooprequest.swift`, `vmm/hostloop.swift`, `src/engine/names.rs`, `udp.rs`, fuzz `fuzz_host_loopback` seeds, STATUS.md | a few KB per part | engine release; dc names-e2e 9a-9e |
| 9 | doze-examples | `service "echo"` (UDP and TCP) in shop, so the suite runs against a real stack | `shop/doze.hcl`, `shop/cmd/echo` | n/a | **approve first**: it changes a running stack |
| 10 | core | The suite's Mac slice in `tools/machine-test`'s pre-queue run for any change to netd, the front or the agent's rules | `tools/machine-test/run.ts`, `docs/port/ci-health.md` | 0 | at each such change |

Steps 1 to 4 fix TCP paths people use today and come first. Steps 5 to 8 are UDP, in order: each depends on the one
before. ECS (`containers-and-names.md` step 5) adds its rows to the suite when it is built.

## What this note does not do

- **Linux containers.** No names for containers on Linux (9.3), TCP or UDP. The registry is one person's and the
  Linux engine is a system service, which is a design of its own.
- **IPv6-only clients** (section 11).
- **Multicast**, mDNS included.
- **Keeping a client's source address through a relay.** No relay in this design keeps it; the netd path could.
- **Rows marked unknown are not claimed.** Each names the check that settles it.
