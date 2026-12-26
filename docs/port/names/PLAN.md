# Names: `.doze` in Rust

Owner, 2026-11-13: "Have we built the whole DNS system yet? We had to work pretty hard on the golang code to get the
right combination there." No: nothing in doze-rs claims, serves or resolves a `.doze` name. The Rust doze-aws and
doze-kafka, run standalone, have no `aws.doze` / `kafka.doze`, which the Go ones do. This is the plan to port it.

## The rule for this port

The Go package `doze-names` (v0.4.0: 5,611 lines in 31 files, 4,144 lines of tests, 97 tests) is not inspiration
here, it is the specification. Its comments record measured decisions (below); each one is kept, cited, and held by
a Rust test ported from the Go test that proves it. The Rust code is written Rust's way (rust-port-write-it-in-rust);
the behaviour is Go's, except where this plan says why not.

During the move the two live on one machine: Go doze beside Rust doze-aws, or the reverse. So the Rust crate reads
and writes **the same files the same way**: `names.json` (format 2) under the shared home, `flock` on the sidecar
`names.json.lock` (std `File::lock` is `flock` on Unix: compatible), atomic rename, the ports file, the routes
record, the CA folder. `format_test.go` and `zone_switch_test.go` become cross-language tests: the Go library and the
Rust crate read and write one file in turn.

## The decisions it keeps (from the Go comments)

| Decision | Why (measured, in Go's comments) |
|---|---|
| No binary owns the zone: first to bind the resolver answers for all; the next takes over | install order must not matter (doze, doze-aws, doze-kafka) |
| Two tiers: apex (`aws.doze`, first-come, the loser is told who holds it) and qualified (`svc.stack.doze`, never contested) | a standalone engine needs a name with no stack |
| Every name gets its own address; apex addresses fixed at offsets 2 to 9, the rest hashed from 10 | every Kafka on 9092, every AWS on 80; Linux writes apex names into /etc/hosts once |
| Base 127.0 on Linux and Windows; 198.19 (lower half) on macOS | macOS needs an alias per loopback address; 250 aliases took mDNSResponder to a full core and lookups from 10 ms to over 1 s, 4,000 to 150 s, configd killed |
| macOS: one daemon (`netd`) owns a tunnel with the whole block routed to it and translates each packet to the service's private port | the alternative above; nothing kept per connection |
| Resolver not on port 53; on Linux at 192.0.2.53 (TEST-NET-1) on interface `doze0` | systemd-resolved holds :53 on the wildcard and refuses loopback DNS servers |
| macOS routes the zone with `/etc/resolver/doze` (unicast) | getaddrinfo drops non-127.0.0.1 loopback answers learned over mDNS |
| Linux: who owns resolv.conf is read from its marker comment, not the process table | Tailscale's lesson; plain resolv.conf cannot split DNS, so those machines get apex names from /etc/hosts only, said plainly |
| The /etc/hosts block is bounded by markers and replaced idempotently | DDEV once grew users' hosts files without end |
| One HTTP front door on the IPv4 wildcard :80/:443, routing by Host/SNI, first-come like the resolver | macOS binds a privileged port only on the wildcard; `:80` takes IPv6 and silently loses IPv4 |
| Names outside the zone that a route sent here are forwarded to the machine's own upstreams; zone typos are NXDOMAIN | a routed `dev.acme.com` must work with doze down; netd answers when no program does |
| The ports file beside the registry, and heal | an older program dropped `Entry.Ports` when it rewrote the file |
| The daemon's table re-read on each connection when the file changed (inode + time) | ext4's clock ticks let two writes look like none |
| One machine CA under `<home>/ca`, leaf certificates minted per domain on first TLS handshake, rotation | mkcert's and OrbStack's trade |
| Everything privileged in one script under one prompt; each step reported separately by Check | a half-finished install says which half |
| Routes record which project asked for each domain; only listed routes are ever removed | a machine-wide route must know who still wants it |

## Where Rust can do better (D16)

- **Windows.** Go has stubs (24 + 17 lines): no names there. Windows sends a domain to a server through the NRPT
  (`Add-DnsClientNrptRule -Namespace .doze -NameServers <ip>`), one privileged command, and 127.0.0.0/8 is all local
  as on Linux. Microsoft documents `-NameServers` as addresses only (the `host:port` form is documented for the
  DirectAccess proxy, not for it), so on Windows the resolver listens on port 53 at an address of its own
  (127.0.0.53), unlike the other systems. A spike in the elevated Windows CI runners proves it before N5 builds on
  it (learn.microsoft.com/powershell/module/dnsclient/add-dnsclientnrptrule).
- **One copy of every rule.** Go's setup scripts are strings assembled per OS; Rust builds each step as data
  (`Step { check, apply, undo, says }`) so Check, the prompt text and the script come from the same list.
- **Parsers fuzzed**: the DNS wire, the packet translation, resolv.conf, scutil output, the hosts block.

## Libraries (asked: tiny ones)

| Need | Choice | Why |
|---|---|---|
| DNS messages | hand-written, as Go's (crate `wire.rs`, about 100 lines); `simple-dns` 0.13 (MIT, no dependencies) is the fallback if more record types are ever needed | the zone answers one question with A, empty NOERROR or NXDOMAIN, and caps relayed TTLs: no dependency earns its place for that. `hickory-proto` brings rand, url, ipnet, tracing; `domain` is larger. Fuzzed (`fuzz_wire`). |
| CA and leaf certificates | `x509-cert` 0.3 (RustCrypto) on the workspace's `p256` and `sha2` | parses and builds certificates on the crypto family already in doze-rs; rcgen would have added x509-parser and a second parsing stack. Keys are SEC1 ("EC PRIVATE KEY"), what Go reads. |
| TLS at the front door | `tokio-rustls` (already in the workspace) | SNI picks the leaf |
| macOS tunnel | `tun-rs` (see "Cross-platform libraries") | revised 2026-11-13 at the owner's suggestion: a maintained cross-platform crate instead of our own utun code |
| Packet translation | hand-written IPv4/TCP rewrite with checksum update | a dozen lines of arithmetic the Go version also writes by hand; fuzzed |
| HTTP routing at the front door | hyper 1 (already in the workspace: aws-gateway) | Host header, streaming |

## Who uses names, and how modules plug in (owner, 2026-11-13)

"doze-aws plugs into the DNS for all of its services, which means other modules should be able to do it too."

- **Subtree ownership is how.** A registered name owns every name beneath it (most specific wins; the walk stops
  before `.doze`). doze-aws holds `aws.harbour.doze` and so answers `sqs.ap-south-1.aws.harbour.doze` and API Gateway
  ids minted at runtime, with no claim per service. The rule is the registry's, not doze-aws's: every name has it
  (ported and tested in N1, `a_registered_name_owns_its_subtree`).
- **Exact names (2026-12-08, containers track N2).** A name marked exact (`Lease::exact`, the entry's `exact`) answers
  for itself and never for the names under it; the walk goes on past it. The containers engine's index
  `containers.doze` and a stack's index `<stack>.doze` are exact, so a typo (`dbb.containers.doze`) stays unknown
  to psql and friends while each container's own name still owns its subtree. A build from before the field walks up
  to it as to any name (the network daemon takes the new rule when setup installs it again).
- **The index page and TLS routes (2026-12-08, N2).** A name with no route answers a browser with a page of what is
  fronted (`index.rs`; 200 at an exact index's own name, with the names under it; 404 elsewhere, with everything);
  other clients get the same list as text. A route spelt `https+insecure://` is reached over TLS, the backend's
  certificate not checked (its handshake signatures are): a container whose only web port speaks TLS. The desktop
  app serves the resolver and the front door as a standing-by peer (`doze_daemon::zone_peer`) where the zone is set
  up, so `http://web.containers.doze` works with no stack up; a CLI-only install gets the name with its port until a
  stack or the app runs.
- **Modules (protocol 2).** A module declares listeners with routes (`@`, a label, `prefix-@`); the core claims a
  qualified name per granted host (`Granted.hosts`, already in the protocol), routes it at the listener's backend for
  the front door, and twins the extra hosts (Go's `Lease.Twin`, e.g. `sync-aws.shop.doze`, and declared domains).
  So any module gets what doze-aws has: its names, everything under them, and `http://<name>` through the front
  door. A module never touches the registry itself: the core does, so the zone has one writer per stack.
- **Standalone engines** (doze-aws, doze-kafka run on their own) claim apex names (`aws.doze`, `kafka.doze`) through
  this crate directly, as the Go ones do (N6).
- **The core** (doze CLI and app daemon), as Go doze does today: a lease per instance and its twins, routes, the
  stack claim (`claim_stack`, refusing a stack name another project holds), its own live resolver consulted before
  the registry (Go `ServeResolveIn`: a name answers the moment a service is added), the front door, recorded domains
  for `trust`, the CA, and `pool_usable` to decide addresses or 127.0.0.1.
- **The containers engine** (doze-containers, 2026-12-08; its INTEGRATION-PLAN W10, D1) claims
  `<container>.containers.doze` for each container with a published port, itself: its daemon lives exactly as long
  as a port is published, so pid liveness fits it with no new process. It has no async runtime (its decision 0002),
  so it takes this crate with `default-features = false, features = ["claim"]`: registry, claims, routes, ports and
  listeners on std, serde and doze-os. The default feature `serve` adds the resolver, the front door, the CA and the
  trust store (tokio, hyper, rustls, p256). CI's check builds, lints and tests `claim` alone and checks its tree
  (`.github/ci/check.sh`).
- **Pre-wake on lookup** (2026-12-08, W10's D20 point 3): an entry may carry `wake`, a unix socket. Whoever answers a
  lookup of the name (the network daemon, or the program holding the resolver: both go through
  `ResolverConfig::from_registry`) sends it one line from a thread of its own, the containers control protocol's
  hello as client `dns`, at most once per socket every 2 s (`prewake.rs`, std only, in `claim`). The engine takes it
  as "start the VM now"; the connection that follows wakes the container, as any connection does. The answer never
  waits for it. Older builds keep the field (unknown fields are written back) and do not poke.

## Root: what needs it, and when (owner, 2026-11-13)

The networking needs root once per machine, never per run, as in Go:

- **One prompt for setup**: `doze dns-setup` (also `doze doctor --fix`, and the app's Repair) runs one privileged
  script whose steps are reported one by one (`Check`): on macOS the network daemon (launchd, root only to open the
  tunnel and add the route, then it drops to the user for good) and `/etc/resolver/doze`; on Linux the `doze0`
  interface with 192.0.2.53, the resolved or dnsmasq route, the daemon's systemd unit, the marked `/etc/hosts` block;
  on Windows the NRPT rule. The app shows what the script will do before the password (Go's `RepairPlan`).
- **One prompt for trust**: `doze trust` routes a project's own domains to the resolver and trusts the doze CA
  (keychain, ca-certificates, certutil), and removes stale routes in the same prompt.
- **Nothing else**: the resolver is on a high port, services listen on their own addresses (Linux, Windows) or
  behind the daemon (macOS), and the front door's :80/:443 needs no root on macOS (the wildcard) and needs the
  privileged-port sysctl on Linux, which setup sets. Every program runs as the user afterwards.
- **Tests**: N1 to N3 need none. N4/N5 run with root on the owner's Mac (the netd end-to-end tests, as Go's
  `e2e_darwin_test.go`), in the Lima VM (Linux setup), and on the elevated Windows runners.

## TLS and proxying (owner, 2026-11-13)

- **Here**: the front door's TLS. One CA per machine under `<home>/ca` (made under a lock, key readable by its owner
  only, rotation), a short-lived leaf minted per domain on the first handshake that asks and kept beside it, a
  person's own certificate served instead when they bring one (`Lease::certificate`), plain http to a declared
  domain redirected to https, and no certificate for a peer that is not this machine. N3, on rustls (already in the
  workspace) with rcgen.
- **Names in the zone and under a name (2026-11-24)**: https answers every name the front door fronts, not only
  declared domains: a routed name in the zone gets its own leaf, and a name under a registered one (doze-aws's
  `<api id>.execute-api.<region>.<instance>.<stack>.doze`, a function URL, a bucket website; a domain two labels under
  a wildcard) gets a leaf for exactly that name, since the owner's would fail the hostname check. Those are minted at
  run time without limit, so they are kept apart (`certs/under/`) and bounded: 256 in memory (least recently served
  goes) and on disk (oldest file goes). Unregistered or unrouted names still get no handshake; a rotation drops them
  all. The certificate is chosen after the client's hello, on a blocking thread, with a lock per name (one mint per
  name, other names in parallel); files are named by a prefix and a hash of the host, and the leaves carry no common
  name (X.520 caps it at 64). A wildcard over a suffix other people register under (`*.co.uk`, `*.github.io`) is
  refused: a short built-in list and a ccTLD second-level rule, under 1 KB, instead of the ~230 KB Public Suffix List.
  Proved end to end with doze-aws in `crates/doze-aws/tests/names_front_door.rs` (rustls, curl, and SecTrust on
  macOS).
- **Reaching it for the common case (2026-11-27)**: a stack with only `.doze` names had no path to https: the authority
  was made only for a declared domain, `doze trust` needs one, and every `https://<name>.doze` got a bare "access
  denied" alert. Now the first handshake for a fronted name makes the authority (files, no privilege; a person's own
  files still make none), so an untrusted machine's client reads "unknown issuer" rather than an alert; the front door
  logs each refused name once with why; `doze doctor` has a `names: https` line (made? trusted?); and the zone's
  one-password setup (`doze doctor --fix`, `doze dns-setup`) trusts the authority beside the network daemon and the
  resolver route, making it first when there is none (a dry run shows the script and makes nothing). `doze trust`
  stays the domains' command and points there when a stack has none. `up` and `status` say one line while https for a
  stack's web names is not trusted.
- **Not here, recorded so it is not lost**: the core's client-facing proxy (Go `internal/proxy`: one listener per
  instance, boot on first connection, splice) and its TLS termination for engines that need it (`tls.go`: a cached
  self-signed certificate, enough for postgres `sslmode=require`). In protocol 2 that is the core's proxy plus the
  module's wire filter (`Wire` capability; postgres in step 11). See docs/port/modules/PLAN.md.

## Cross-platform libraries for the OS layers (owner, 2026-11-13)

"If there's a lib that already manages stuff like this cross platform, that could be great too. Go was not written
for Windows: only mac and Linux, and Linux tested on a local VM." So N4 and N5 lean on libraries where a good one
exists, and Go's tested rules become the tests the library must pass on mac and Linux. Checked 2026-11-13:

| Layer | Crate | State then | Use |
|---|---|---|---|
| the macOS daemon's tunnel | `tun-rs` 2.8 (Apache-2.0) | 237 stars, two years, pushed this month; macOS, Linux, Windows (Wintun), BSDs | **use**: replaces the hand-written utun planned for doze-os (no `unsafe` of ours) |
| installing the daemon at boot | `service-manager` 0.11 (MIT/Apache) | 247 stars, four years; launchd, systemd, OpenRC, Windows (sc.exe, WinSW) | **use**, with its per-backend escape hatch for what Go's plist needed (bootout before bootstrap) |
| routing `.doze` (and declared domains) to the resolver | `osdns` 0.3 (MIT/Apache) | two months old, 10 stars; `/etc/resolver`, resolved routing domains, NRPT; watches for DHCP/VPN changes | **spike in N5** against Go's rules (resolver port, the resolv.conf marker rule, dnsmasq, the hosts block); adopt if it passes, else ours |
| the one administrator prompt | `privesc` 1.2 (MIT) | one year, 39 stars; osascript GUI prompt, sudo/pkexec, UAC | **spike**: fits "one script under one prompt" |
| trusting the doze CA | `fastcert` 0.3 (BSD-3) | one year, 35 stars; keychain, Linux stores, Windows store, NSS (Firefox), Java | **evaluate**: NSS and Java are more than Go did; Go's trust code is ~365 lines, so ours stays cheap if it falls short |
| `splitdns` | | archived | no |

Windows is where these pay most: NRPT, UAC, the Windows service, the certificate store and Wintun are exactly what
Go never had.

### Library spikes (N5, 2026-11-13): verdicts

Each crate was fetched, read, built into a spike binary (macOS arm64, release, `opt-level = "s"`, stripped, beside an
empty binary of 323,312 B) and held against Go's tested rules. Licences are all permissive (MIT, MIT/Apache-2.0,
BSD-3-Clause); none is a licence problem.

| Crate | Weight | Against Go's rules | Verdict |
|---|---|---|---|
| `osdns` 0.3.0 (MIT/Apache, Rust 1.95+) | +420 KB; 91 crates on macOS, 156 on Linux (zbus, notify, uuid, idna, tempfile, private-fs, system-configuration) | **Fails the first rule.** A nameserver is an `IpAddr` (`config.rs`, `DnsConfigBuilder::nameserver(ip: IpAddr)`): no port anywhere, so it cannot write `port 5323` into `/etc/resolver/doze` or give systemd-resolved `192.0.2.53:5323` (`resolved.rs` calls `SetLinkDNS`, not the port-carrying `SetLinkDNSEx`), and the resolver cannot be on 53 on macOS or Linux (measured: resolved holds 53 on the wildcard). It is a **lease** model: a change is restored when the lease drops, and resolved's per-link settings are runtime state, so a one-shot `dns-setup` would leave nothing behind at the next boot (Go's lesson: a unit re-applies it each boot). It **acts in-process** ("osdns never attempts privilege escalation"; `Error::RequiresPrivilege`), so the whole program would have to run as root and there is no script to print or to show before the password. It does not make the `doze0` interface, does not write dnsmasq's drop-in or the hosts block, and decides the manager by "live DNS ownership" probing, where Go's rule is resolv.conf's marker. | **Not adopted.** Ours: `resolvconf.rs`, `setup/linux.rs`, `setup/mac.rs`. Taken from it: the NRPT's registry home and its owner-comment idea (doze's rules carry `doze zone` / `doze route` comments and only those are ever removed). |
| `privesc` 1.2.0 (MIT) | +38 KB; `thiserror` (+`which` on Linux, `windows` 0.62 on Windows) | The GUI half passes: one prompt with our words (osascript `do shell script … with administrator privileges with prompt`, pkexec, UAC through `ShellExecuteExW` "runas"), the one script as the command. The terminal half does not: its sudo path pipes stdout and stderr (no live progress, which Go streams), and **always** calls sudo, also as root (Go's container rule: sudo is absent from alpine and debian-slim, and root must run the script directly). Print mode and the paste-able fallback are not its business. | **Adopted for `How::Prompt` only** (feature `setup`), the program-with-no-terminal case Go left to its callers (`Options.Run`), and for Windows from a terminal (no sudo there). Root runs directly, a terminal gets our `sudo sh -c` with inherited stdio, Print and the fallback are ours (`setup/run.rs`). |
| `fastcert` 0.3.1 (BSD-3) | +281 KB for one function; 163 crates (clap, colored, anyhow, rcgen, x509-parser, ring, security-framework, p12, regex): a CLI tool published as a library | **Fails.** macOS "installed" is "a certificate whose name contains `fastcert` is in the System keychain" (`find-certificate -c fastcert`): presence, not trust (Go's rule: `verify-cert`, since a root can be present and untrusted), and a hard-coded name. It trusts with `add-trusted-cert -d` for every policy (Go: `-r trustRoot -p ssl -p basic`, never code signing or mail), removes by file only (Go also deletes by SHA-256, for roots whose files are gone). It runs `sudo` itself, per command (several prompts, no script, no print), and prints from the library. A second X.509 stack beside RustCrypto. | **Not adopted.** Ours: `trust_store/` (questions, no privilege) and `setup/trust.rs`, `setup/trust_scripts.rs` (one script). Taken from it, for later: NSS (Firefox, Chromium's `~/.pki/nssdb`, `certutil -A -t C,,`) and Java (`keytool`) stores, which need no root and are the next step past Go. |
| `service-manager` 0.11 (planned **use** in N4) | n/a | Writes the job and calls launchctl/systemctl in-process, so it needs the program to be root, and cannot put the job into the one printed script; Go's measured details (bootout before bootstrap, the version stamp, `User=`/`Group=`, `After=` the zone unit) are a few lines of text in the script either way. | **Not used for N5**: the jobs are text in the script (`setup/mac.rs`, `setup/linux_units.rs`). Still the candidate for a Windows service when the Windows daemon is built. |

## The crate

`crates/doze-names` (library; used by the doze core, doze-aws and doze-kafka), platform code in `doze-os`:

```
crates/doze-names/src/
  lib.rs        Name, Tier, InZone, the zone constants and their reasons
  pool.rs       addresses: base per OS, apex offsets, hashed offsets
  registry.rs   names.json: open, claim, release, leases, liveness, format 2, the lock
  ports.rs      the ports file; heal.rs
  routes.rs     which project asked for each domain
  domains.rs    declared domains, wildcards
  resolver.rs   UDP+TCP server: first-come bind, take-over, answer from the registry
  upstream.rs   the machine's upstreams (scutil, resolv.conf); forward
  ingress.rs    the front door: first-come :80/:443, Host and SNI routing
  ca.rs         the CA: load or create under a lock, rotate, mint leaves
  listen.rs     Lease::listen / bind_addr / forward: hides bind-vs-translate
  resolvconf.rs who owns resolv.conf (the marker rule); routes.rs  which project asked for each domain
  trust_store/  what the machine trusts and routes, asked without privilege (mac.rs, linux.rs, windows.rs)
  bundle.rs     the CA bundle with the system roots, for SSL_CERT_FILE
  setup/        (feature `setup`) mod.rs: Step, Status, Plan, Paths (injectable), Setup::check/install/uninstall;
                run.rs: one script under one prompt, or printed; hosts.rs: the marked block; mac.rs (netd job,
                /etc/resolver), linux.rs + linux_units.rs (resolved, dnsmasq, doze0, hosts, sysctl, netd unit),
                windows.rs (NRPT); trust.rs + trust_scripts.rs (keychain, ca-certificates, certutil + Root store)
                by.rs who sets up (doze, or the engine alone); standing.rs whose the parts are and how old
  here.rs       whether names work on this machine, and how far: the one answer every surface reads
  netd/         the daemon: tunnel loop, translate (nat.rs), table cache, resolver when no program holds it
crates/doze-os/src/tun/       utun on macOS
```

## Steps

| # | What | Tests (ported Go tests) | Days |
|---|---|---|---|
| N0 ✓ | This plan; cross-language format test harness (Go library vs Rust crate, one home) | format, zone_switch | 1 |
| N1 ✓ | Names, pool, registry, leases, liveness, ports file, routes, domains | registry, allocator, domains, subtree, stack, peers, private_zone, heal, format | 4 |
| N2 ✓ | Resolver and upstream: first-come bind and take-over between processes, zone answers, forwarding | resolver, peers, private_zone | 3 |
| N3 ✓ | CA and front door: Host/SNI routing, leaf minting, first-come :80/:443 | ca, ingress | 3 |
| N4 ✓ (root run pending) | Listen/forward; macOS netd: tunnel, translation, table cache (privileged parts tested on the owner's Mac) | listen, nat, netd, e2e_darwin | 5 |
| N5 ✓ (macOS root run pending) | Setup and trust per OS as data: macOS, Linux (in the Lima VM with sudo), Windows (NRPT, in CI) | setup, setup_linux, setup_netd_linux, setup_darwin, resolvconf, trust | 5 |
| N6 ✓ (core side) | Names for modules, as doze `docs/design/next/module-names.md` (agreed 2026-11-07) has it: the core claims, modules declare listeners and routes. Not inside doze-aws/doze-kafka: the standalone binaries left the zone on 2026-11-07 (doze-aws 5c1caad) | doze-bind plan + bind | 2 |

About 23 days. N0 to N3 need no privilege and run unattended; N4 and N5 need root (the owner's Mac, the Lima VM, the
elevated Windows runners). Tests never touch the real zone: a private home with `DOZE_ZONE_RESOLVER` and
`DOZE_ZONE_INGRESS` pointed at test ports, as the Go tests do.

## Progress

- **N0 to N3 built 2026-11-13** (PR #4, crate `doze-names`, 48 tests): registry, addresses, domains, stacks,
  holders and routes; the resolver with take-over and forwarding; the CA (shared with Go: Go verifies leaves Rust
  mints, Rust uses Go's authority); the front door on :80/:443 with take-over, Host and SNI routing, https from the CA
  or the person's own files, the redirect, rotation followed, WebSocket upgrades carried; separate processes sharing
  one zone and surviving the holder's death (tests/peers.rs). Cross-language oracle: `tools/names-oracle`.
- **Deferred, said here**: HTTP/2 on the https port (Go offers h2; browsers fall back to HTTP/1.1, and hyper's h2 adds
  weight to every program that links this crate); the CA bundle with the system roots (`Bundle`, for
  `SSL_CERT_FILE`) and `RotateCA`'s list of roots the machine trusts, both of which read platform trust stores: N5.
- **N4 built 2026-11-13** (branch names-n4): `Lease::listen` / `bind_addr` / `forward` / `unforward` and
  `Registry::listen` (listen.rs; a dropped listener takes its registration with it), the ports file in Go's format
  (ports.rs), the daemon's table and its stamp-checked cache (table.rs: inode, time and size, so a same-size rewrite is
  seen), and the daemon (netd.rs, feature `netd`: tun-rs tunnel, `/sbin/route`, `doze_os::privilege::drop_root`, the
  packet loop, the zone resolver as `doze-netd`; Linux: the resolver alone, never root). Binary `doze-netd` for tests
  and by-hand runs. Better than Go: https to a routed name on macOS (the table forwards 443 to the front door too, job
  version 4); no heal thread in every program (ports.rs says why). Root end-to-end: `scripts/names-e2e-darwin.sh`
  (owner runs it once: stops Go's launchd daemon for the run, runs ours for a throwaway home, restores Go's).
- **N5 built 2026-11-13** (branch names-n5, stacked on names-n4): machine setup and trust per system, feature
  `setup` (implies `netd`: the program that installs the daemon is the daemon; adds `privesc`, +38 KB). Steps as
  data: each system's module turns what it found (`Facts`) into the check's steps and the script's lines, so the
  check, the prompt's words and the script come from one place, and every system's script is a plain function tested
  on every system (Go's Linux script tests only ran on Linux). `Paths` holds every system file (`Paths::under(root)`
  for tests), so no test touches /etc. One script under one prompt: printed (`How::Print`), run directly when already
  privileged (the container rule), `sudo sh -c` on a terminal with live output and the paste-able fallback, the
  system's own prompt through `privesc` where there is no terminal (`How::Prompt`), or the caller's runner
  (`How::With`, Go's `Options.Run`). macOS: the launchd job (version 4, bootout before bootstrap, a copy of the program
  run with `__doze-netd`) and /etc/resolver/doze; Linux: doze0 with 192.0.2.53, the resolved or dnsmasq route, the
  netd unit (version 2, `User=`/`Group=` of the person), the hosts block, the sysctl; **Windows (new, Go
  had a stub): an NRPT rule for `.doze` to 127.0.0.53, the resolver on port 53 there** (the NRPT takes addresses
  only). Trust: routes per domain (resolver files; resolved's link list restated now and in the zone unit's drop-in;
  an NRPT rule per domain on Windows) and the CA (System keychain checked with verify-cert; the distribution's
  bundle; the machine's Root store via certutil), stale routes pruned in the same prompt, rotated-out roots untrusted.
  The deferred N3 items: `Ca::bundle`/`ensure_bundle` (system roots + inherited `SSL_CERT_FILE` + the current doze
  root, never an old one, under the CA lock) and `Ca::rotate` remembering the doze roots the store holds when the old
  root cannot be read; `routes.rs` (Go's routes.json: record, stale, claimants) was not ported in N1 after all and is
  now. Binary `doze-names` (check, install, uninstall, trust, untrust, claim, and the daemon under `__doze-netd`).
  Better than Go: the hosts and unit text go through `printf '%s'` (Go used the text as printf's format, so a `%` or
  `\` in /etc/hosts would have been mangled); `update-ca-certificates --fresh` (found in the VM: without it a rotated
  root kept the old root's hash link, so `-CApath` clients did not find it); Linux scripts tested on every system.
  Tests: 19 Go tests ported one for one (setup 8, setup_linux 3, setup_netd_linux 2, setup_darwin 1, resolvconf 3,
  trust 2) plus the bundle test from ca_test; new: the Windows rule, the macOS script order, Linux and Windows trust
  lines, sudo's user, base64. Fuzz: `fuzz_setup` (resolv.conf, hosts block idempotence, unit ExecStart, resolvectl,
  `find-certificate -Z`, NRPT listing, PEM blocks).
  **Root, Linux (Lima VM doze-ubuntu, 2026-11-13): passed** (`scripts/names-e2e-linux.sh`, which keeps the VM's Go
  setup and puts it back): install as the user with sudo, all four steps ✓, `resolvectl query web.n5e2e.doze` →
  `127.0.20.73 -- link: doze0` answered by our netd unit (the claiming process stood by: "doze-netd is serving"),
  the declared domain routed and the CA in the bundle (`openssl verify -CApath` OK), untrust and uninstall leave
  nothing ✓. **Windows (CI run 43326745604, windows-latest, elevated): passed**: the NRPT rule ("✓ resolver route ·
  an NRPT rule sends .doze to 127.0.0.53"), the claiming process serving 127.0.0.53:53 and `web.n5e2e.doze` answered
  through getaddrinfo (the DNS client following the rule to a loopback server on 53: the open question of the
  Windows design, now settled), the domain routed by its own rule, the CA added by certutil and found in the Root
  store by SHA-256, untrust and uninstall leaving none. Not proven there: a non-administrator's read of the rules
  and the store (the runner is elevated), and UAC through privesc (no prompt is ever shown on a runner). **macOS**: needs the
  owner once, `scripts/names-setup-e2e-darwin.sh` (keeps Go's job, daemon copy and resolver file and restores them).
- **N6 built 2026-11-13** (branch names-n6, crate `doze-bind`): the core side of module names. `plan` is pure (the
  stack's declarations to names, public ports, routes and URLs, with every collision found before anything runs and
  both parties named: a sibling route that is another instance's name, two services on one port without names, the
  person's port on another listener's). `bind` claims each instance's name, twins child and sibling routes, opens
  each public port with `Lease::listen`, publishes the routes to the front door, and returns protocol 2's
  `Granted` per listener; dropping it gives everything back. The four cases of the design (postgres, kafka, aws,
  mailpit-like) are its tests. It plugs into the Rust core's daemon when that exists (the proxy accepts on the bound
  sockets). Note: the standalone doze-aws and doze-kafka binaries do not join the zone (owner, 2026-11-07); doze-aws
  and every other module reach names by declaring routes.
- **Stronger and lighter, 2026-11-26** (branch names-lighter), from the network audit of that day
  (`proof/network-audit-2026-11-26.txt`: pipelined valkey through a name at 0.78M GET/s against 2.09M over plain TCP,
  netd waking every second, NXDOMAIN with no SOA and an ENOTFOUND for `kafka.larder.doze` after a `down`/`up`):
  - DNS (wire.rs): what the machine answers for is answered with `aa`, and NXDOMAIN and NODATA carry the zone's SOA
    (owner `doze.`, TTL and MINIMUM 1 s: RFC 2308's negative TTL), so no cache may keep a "not found" longer. A
    forwarded name's fallback NXDOMAIN claims nothing, as before. Whether mDNSResponder honours it is for the owner's
    Mac to confirm (the resolver file is root's; the wire format is tested).
  - Parked names (registry.rs, `Registry::park`; doze-daemon calls it as it stops): `doze down` used to release every
    name, so it was NXDOMAIN until the next `up`. Now a stopping daemon parks its names that have an address of their
    own (pid 0, `parked` time, no route, ports or certificate): they keep resolving to the same hashed address for 24
    h, connections to them are refused (netd sees no ports; the front door no route), any claim takes them, an address
    asked for takes it from a parked name, and the hash counts parked addresses as taken. Not parked: names on a shared
    127.0.0.1 (another stack may take the port while this one is down), domains outside the zone (the real one's while
    no stack serves it), the stack's own record. A build from before parking prunes them as dead (pid 0), which is the
    old behaviour. `snapshot()` (front door, doctor, CLI) never shows them; doctor does not call them leftovers.
    A daemon that was killed parked nothing: the first read after it parks its names for 10 s (`KEPT_AFTER_A_KILL`), so
    a client is refused while whoever starts it again does, and the name goes when nobody does.
  - Reads stopped writing (registry.rs): every `snapshot`/`resolve` took the lock and rewrote names.json, so each DNS
    question, front-door request and TLS handshake replaced the file (and told netd the table might have changed). A
    read is now a plain read of the renamed-into-place file; only one that finds something to prune (or no stamp, or
    another format) goes through the locked write.
  - netd idle (table.rs `TableCache::follow`, doze-os `fs::Watch`): the 1 s ticker became a kqueue `EVFILT_VNODE` watch
    on the registry's folder (both files are replaced by rename, a write to the folder), a stat check on each event,
    and a forced rebuild every 60 s for a process that died without writing (the next registry read prunes it and
    writes, which is an event too). Zero wakeups while nothing is written. Where nothing can be watched: the 1 s poll.
  - Standing by (standby.rs): the resolver's and front door's 2 s retry ran in every standing-by program (netd and each
    daemon, three loops apiece). They now wait for the registry's folder to change (the holder's record goes when it
    lets go: take-over is immediate, then five tries 100 ms apart), with 10 s for a holder killed without writing; 2 s
    where nothing can be watched (Linux, Windows).
    A returning stack gets its parked address back, and its twins (parked at the same address) do not count against
    it. A new connection is checked against its service's process too (`TableCache::check_connection`, one
    `kill(pid, 0)` per SYN), so one that died without writing is refused at once rather than for up to the minute
    until the forced rebuild.
  - netd per packet (nat.rs): both checksums are still worked out whole on every packet. An RFC 1624 adjustment for the
    port was tried and dropped in review: it is only right when the sum arrived complete, and an interface that hands
    over partial sums for some packets only (large segments) cannot be ruled out by sampling earlier ones. The whole
    sum now adds 8 bytes at a time; the port table is one map each way keyed by address and port with a one-multiply
    hash; the loop keeps its table and looks at a generation counter instead of taking the lock and the reference
    count per packet. `cargo bench -p doze-names --bench translate` (copy of the packet included; M packets/s, Apple
    silicon): 64 B 33.6 → 96, 1500 B 13.9 → 20.3, 16 KB 1.70 → 2.18. The translation was never most of a packet's
    cost (one `recv` and one `send` per packet are, and tun-rs has no batch read on macOS's utun), so the valkey
    ceiling is to be measured again on the owner's Mac after the helper reinstall.
  - Job versions: VERSION_DARWIN 5, VERSION_LINUX 3, so `doze setup` installs the new daemon (it holds the resolver
    from boot, so the SOA reaches clients only once it is reinstalled).
- **2026-12-26, names with the engine alone** (`dzc`, no doze; user page: docs/containers/names.md):
  - One owner: `dzc install`, `dzc doctor` and `dzc uninstall` run `setup` and doze-doctor's checks. `setup/by.rs` says
    who asks (its command's words, its fix lines); `setup/standing.rs` says what stands (nothing, partly, ours, older,
    newer, another home's), and `standing_tests.rs` holds the whole table.
  - The helper is whichever program installed it: `dzc` answers `__doze-netd` and `--doze-fixd` as `doze` does, so
    there is no second program to ship. A newer helper is never replaced. Of the same version, doze's replaces dzc's
    (its program is the one that stays up to date) and dzc leaves doze's. Two builds of one version cannot be put in
    order, so **a change in what the helper does must raise its version**.
  - netd 9 has a front door of its own, on private ports at the gateway that its tunnel carries 80 and 443 to. It
    never binds the Mac's own port 80, so `-p 80:80` still works. It stands behind any doze program that holds the door.
  - `Here` (`Off`, `Ports`, `Fronted`) is whether names work here, read from files and the helper's record: nothing
    is asked over the network and nothing is woken. It starts from `Lead`, which decides whether a stack has names
    ([default.md](default.md)): `here.rs` is the one place that says whose names this machine leads where. Whether one name has an address of its own is `Peek::at_localhost`.
  - The door holds a bounded number of connections (`room.rs`: a quarter of the files the process may open, which the
    job sets to 4096), so the resolver and the registry on the same thread always have files. Full, it lets idle
    connections go and leaves new ones in the system's queue. A registry that cannot be read is never an empty one.
  - A connection open through netd's door outlives a program taking port 80 (`door_conns.rs`): its packets go to netd
    both ways until it ends. Keeping only the reverse port would not do, for the client's own packets would go to the
    program.
  - The job records who set the names up and with which program (`DOZE_NAMES_BY`, `DOZE_NAMES_PROGRAM`; not compared, so
    changing hands costs no password), and `<home>/names-users/` each program that claimed a name. `dzc uninstall`
    reads both. `dzc` leaves an older helper alone while Doze.app or a program named doze is on the Mac
    (`others::doze_here`, `NetdState::Left`): nothing else could update it. An uninstall asks the wider `others::using`.
  - Under sudo, `doze dns-setup`, `doze trust`, `doze doctor`, and on a Mac all of `dzc` and `doze containers`, become the
    person first (`doze_os::privilege::as_person`: their uid, gid and groups, then the same program again), so root
    writes nothing under a person's home, where a link would lead it anywhere. The script that needs root asks sudo as
    in any run. Root tests: `crates/doze-names/tests/under_sudo.rs`, `crates/doze-os/tests/privilege.rs`.
