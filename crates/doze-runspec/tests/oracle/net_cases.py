"""The networking scenarios the oracle records. Each is a list of steps, then every running container is looked at.

Steps: ("net", name, flags...) creates a network; ("run", name, flags...) starts a container that serves an echo
on TCP 8080; ("connect", flags..., network, container); ("disconnect", network, container); ("rm", container);
("netrm", network). A step that the engine refuses is recorded with its message and the scenario goes on.
"""
IMAGE = "alpine:3.20"
NA, NB, NC = "doze-rs-neta", "doze-rs-netb", "doze-rs-netc"
C1, C2, C3, C4, C5 = ("doze-rs-c%d" % n for n in range(1, 6))
SUB = "10.77.0.0/24"

SCENARIOS = []


def scenario(name, *steps, lookups=(), outside=False):
    SCENARIOS.append(dict(name=name, steps=[list(s) for s in steps], lookups=list(lookups), outside=outside))


def net(name, *flags):
    return ("net", *flags, name)


def run(name, *flags):
    return ("run", name, *flags)


def on(network, name, *flags):
    return ("run", name, "--network", network, *flags)


# --- the default bridge --------------------------------------------------------------------------------------------
scenario("bridge-one", run(C1), outside=True)
scenario("bridge-two", run(C1), run(C2))
scenario("bridge-link", run(C1), run(C2, "--link", C1))
scenario("bridge-link-alias", run(C1), run(C2, "--link", C1 + ":db"), lookups=["db"])
scenario("bridge-hostname", run(C1, "-h", "web", "--domainname", "example.test"), run(C2),
         lookups=["web", "web.example.test"])
scenario("bridge-dns", run(C1, "--dns", "1.1.1.1", "--dns-search", "corp.test", "--dns-opt", "ndots:2"), outside=True)
scenario("bridge-add-host", run(C1, "--add-host", "db:10.0.0.5", "--add-host", "gw:host-gateway"), lookups=["db", "gw"])
scenario("bridge-static-ip-refused", run(C1, "--ip", "172.17.0.99"))
scenario("bridge-alias", run(C1, "--network-alias", "svc"), run(C2), lookups=["svc"])
scenario("bridge-mac", run(C1, "--mac-address", "02:42:ac:11:00:99"))
scenario("bridge-release-reuse", run(C1), run(C2), run(C3), ("rm", C2), run(C4), ("rm", C1), ("rm", C3), run(C5))

# --- one user-defined network --------------------------------------------------------------------------------------
scenario("user-one", net(NA), on(NA, C1), outside=True)
scenario("user-two", net(NA), on(NA, C1), on(NA, C2))
scenario("user-alias", net(NA), on(NA, C1, "--network-alias", "db", "--network-alias", "database"), on(NA, C2),
         lookups=["db", "database", "DB"])
scenario("user-shared-alias", net(NA), on(NA, C1, "--network-alias", "svc"), on(NA, C2, "--network-alias", "svc"),
         on(NA, C3), lookups=["svc"])
scenario("user-hostname", net(NA), on(NA, C1, "-h", "web", "--domainname", "example.test"), on(NA, C2),
         lookups=["web", "web.example.test"])
scenario("user-hostname-fqdn", net(NA), on(NA, C1, "-h", "db.example.test"), on(NA, C2),
         lookups=["db", "db.example.test"])
scenario("user-dns", net(NA), on(NA, C1, "--dns", "1.1.1.1", "--dns-search", "corp.test", "--dns-opt", "ndots:2"),
         on(NA, C2), outside=True)
scenario("user-dns-search-only", net(NA), on(NA, C1, "--dns-search", "corp.test"), on(NA, C2))
scenario("user-add-host", net(NA), on(NA, C1, "--add-host", "db:10.0.0.5", "--add-host",
                                    "host.docker.internal:host-gateway"), on(NA, C2),
         lookups=["db", "host.docker.internal"])
scenario("user-link", net(NA), on(NA, C1), on(NA, C2, "--link", C1 + ":db"), lookups=["db"])
scenario("user-static-ip-refused", net(NA), on(NA, C1, "--ip", "172.30.0.50"))
# A fixed address inside a subnet the engine chose itself (the first free pool is 172.19.0.0/16 on a quiet engine).
scenario("user-static-ip-auto-subnet", net(NA), on(NA, C1, "--ip", "172.19.0.50"), on(NA, C2))
scenario("user-release-reuse", net(NA), on(NA, C1), on(NA, C2), on(NA, C3), ("rm", C2), ("rm", C1), on(NA, C4),
         on(NA, C5))
scenario("user-mac", net(NA), on(NA, C1, "--mac-address", "02:42:0a:4d:00:63"))
scenario("user-name-with-dots", net(NA), on(NA, "doze-rs-a.b"), on(NA, C2), lookups=["doze-rs-a.b"])

# --- subnets, gateways, ranges and fixed addresses -----------------------------------------------------------------
scenario("subnet-custom", net(NA, "--subnet", SUB), on(NA, C1), on(NA, C2))
scenario("subnet-gateway", net(NA, "--subnet", SUB, "--gateway", "10.77.0.254"), on(NA, C1), on(NA, C2))
scenario("subnet-gateway-middle", net(NA, "--subnet", SUB, "--gateway", "10.77.0.3"), on(NA, C1), on(NA, C2),
         on(NA, C3))
scenario("subnet-ip-range", net(NA, "--subnet", "10.77.0.0/16", "--ip-range", "10.77.5.0/24"), on(NA, C1), on(NA, C2))
scenario("subnet-ip-range-first", net(NA, "--subnet", SUB, "--ip-range", "10.77.0.0/28"), on(NA, C1), on(NA, C2))
scenario("subnet-ip-range-static-outside", net(NA, "--subnet", "10.77.0.0/16", "--ip-range", "10.77.5.0/24"),
         on(NA, C1, "--ip", "10.77.9.9"), on(NA, C2))
scenario("subnet-aux-address", net(NA, "--subnet", SUB, "--aux-address", "printer=10.77.0.2"), on(NA, C1),
         on(NA, C2), lookups=["printer"])
scenario("subnet-static-ip", net(NA, "--subnet", SUB), on(NA, C1, "--ip", "10.77.0.50"), on(NA, C2))
scenario("subnet-static-ip-low", net(NA, "--subnet", SUB), on(NA, C1, "--ip", "10.77.0.2"), on(NA, C2), on(NA, C3))
scenario("subnet-static-ip-in-use", net(NA, "--subnet", SUB), on(NA, C1, "--ip", "10.77.0.50"),
         on(NA, C2, "--ip", "10.77.0.50"))
scenario("subnet-static-ip-outside", net(NA, "--subnet", SUB), on(NA, C1, "--ip", "10.9.9.9"))
scenario("subnet-static-ip-gateway", net(NA, "--subnet", SUB), on(NA, C1, "--ip", "10.77.0.1"))
scenario("subnet-static-ip-network", net(NA, "--subnet", SUB), on(NA, C1, "--ip", "10.77.0.0"))
scenario("subnet-static-ip-broadcast", net(NA, "--subnet", SUB), on(NA, C1, "--ip", "10.77.0.255"))
scenario("subnet-exhausted", net(NA, "--subnet", "10.77.0.0/30"), on(NA, C1), on(NA, C2))
scenario("subnet-slash-29", net(NA, "--subnet", "10.77.0.0/29"), *[on(NA, "doze-rs-c%d" % n) for n in range(1, 8)])
scenario("subnet-overlap-refused", net(NA, "--subnet", SUB), net(NB, "--subnet", "10.77.0.128/25"))
scenario("subnet-contains-refused", net(NA, "--subnet", SUB), net(NB, "--subnet", "10.77.0.0/16"))
scenario("subnet-overlaps-default-bridge", net(NA, "--subnet", "172.17.0.0/16"))
scenario("subnet-overlaps-host-route", net(NA, "--subnet", "192.168.5.0/24"), on(NA, C1))
scenario("subnet-gateway-outside-refused", net(NA, "--subnet", SUB, "--gateway", "10.78.0.1"))
scenario("subnet-ip-range-outside-refused", net(NA, "--subnet", SUB, "--ip-range", "10.78.0.0/28"))
scenario("subnet-host-bits", net(NA, "--subnet", "10.77.0.9/24"), on(NA, C1))
scenario("subnet-not-a-subnet-refused", net(NA, "--subnet", "banana"))
scenario("subnet-gateway-without-subnet-refused", net(NA, "--gateway", "10.77.0.1"))
scenario("subnet-two-v4-refused", net(NA, "--subnet", SUB, "--subnet", "10.78.0.0/24"))
scenario("net-duplicate-name-refused", net(NA), net(NA))

# --- the default pools -----------------------------------------------------------------------------------------
scenario("pool-sequence", *[net("doze-rs-p%02d" % n) for n in range(1, 30)])
scenario("pool-reuse", net("doze-rs-p01"), net("doze-rs-p02"), net("doze-rs-p03"), net("doze-rs-p04"),
         ("netrm", "doze-rs-p02"), ("netrm", "doze-rs-p03"), net("doze-rs-p05"), net("doze-rs-p06"),
         net("doze-rs-p07"))
scenario("pool-skips-user-subnet", net(NA, "--subnet", "172.20.0.0/16"), net("doze-rs-p01"), net("doze-rs-p02"),
         net("doze-rs-p03"))
scenario("pool-skips-part-overlap", net(NA, "--subnet", "172.21.5.0/24"), net("doze-rs-p01"), net("doze-rs-p02"),
         net("doze-rs-p03"), net("doze-rs-p04"))

# --- network options ---------------------------------------------------------------------------------------------
scenario("option-mtu", net(NA, "-o", "com.docker.network.driver.mtu=1400"), on(NA, C1))
scenario("option-bridge-name", net(NA, "-o", "com.docker.network.bridge.name=doze-rs-br0"), on(NA, C1))
scenario("option-icc-off", net(NA, "-o", "com.docker.network.bridge.enable_icc=false"), on(NA, C1), on(NA, C2))
scenario("option-masquerade-off", net(NA, "-o", "com.docker.network.bridge.enable_ip_masquerade=false"),
         on(NA, C1), outside=True)
scenario("option-labels", net(NA, "--label", "com.example.tier=db", "--attachable"), on(NA, C1))
scenario("internal", net(NA, "--internal"), on(NA, C1), on(NA, C2), outside=True)
scenario("internal-published", net(NA, "--internal"), on(NA, C1, "-p", "38050:8080"), on(NA, C2))
scenario("ipv6", net(NA, "--ipv6"), on(NA, C1), on(NA, C2))
scenario("ipv6-subnet", net(NA, "--ipv6", "--subnet", SUB, "--subnet", "fd00:77::/64"), on(NA, C1),
         on(NA, C2, "--ip6", "fd00:77::50"), on(NA, C3, "--ip", "10.77.0.60"))
scenario("ipv6-gateway", net(NA, "--ipv6", "--subnet", SUB, "--subnet", "fd00:77::/64", "--gateway",
                             "fd00:77::fffe"), on(NA, C1))

# --- two networks ------------------------------------------------------------------------------------------------
scenario("two-isolated", net(NA), net(NB), on(NA, C1), on(NB, C2))
scenario("two-joined", net(NA), net(NB), on(NA, C1), on(NB, C2), on(NA, C3), ("connect", NB, C3))
scenario("two-joined-reverse", net(NA), net(NB), on(NA, C1), on(NB, C2), on(NB, C3), ("connect", NA, C3))
scenario("two-at-create", net(NA), net(NB), on(NA, C1), on(NB, C2), ("run", C3, "--network", NB, "--network", NA))
scenario("two-gw-priority", net(NA), net(NB), on(NA, C3), ("connect", "--gw-priority", "100", NB, C3))
scenario("two-alias-per-network", net(NA), net(NB), on(NA, C1), on(NB, C2), on(NA, C3, "--network-alias", "front"),
         ("connect", "--alias", "back", NB, C3), lookups=["front", "back"])
scenario("two-disconnect", net(NA), net(NB), on(NA, C1), on(NA, C3), ("connect", NB, C3), ("disconnect", NA, C3))
scenario("two-disconnect-reconnect", net(NA), net(NB), on(NA, C3), ("connect", NB, C3), ("disconnect", NA, C3),
         ("connect", NA, C3))
scenario("two-default-plus-user", net(NA), on(NA, C1), run(C2), run(C3), ("connect", NA, C3))
scenario("two-connect-static-ip", net(NA, "--subnet", SUB), net(NB), on(NB, C3), ("connect", "--ip", "10.77.0.9", NA, C3))
scenario("two-same-name-both", net(NA), net(NB), on(NA, C1), ("connect", NB, C1), on(NA, C2), ("connect", NB, C2))
scenario("three-networks", net(NA), net(NB), net(NC), on(NC, C3), ("connect", NA, C3), ("connect", NB, C3))

# --- host, none, another container's namespace ---------------------------------------------------------------------
scenario("mode-host", run(C1, "--network", "host"))
scenario("mode-host-hostname", run(C1, "--network", "host", "-h", "mine"))
scenario("mode-none", run(C1, "--network", "none"))
scenario("mode-container", net(NA), on(NA, C1), run(C2, "--network", "container:" + C1), on(NA, C3))
scenario("mode-container-default", run(C1), run(C2, "--network", "container:" + C1))
scenario("mode-container-missing-refused", run(C2, "--network", "container:doze-rs-nobody"))
scenario("mode-missing-network-refused", run(C1, "--network", "doze-rs-nonet"))

# --- published ports -----------------------------------------------------------------------------------------------
scenario("ports-fixed", run(C1, "-p", "38080:8080"), run(C2))
scenario("ports-ephemeral", run(C1, "-p", "8080"), run(C2, "-p", "8080"), run(C3, "-p", "8080"))
scenario("ports-ephemeral-several", run(C1, "-p", "8080", "-p", "8081", "-p", "8082/udp", "-p", "8080/udp"))
scenario("ports-publish-all", run(C1, "--expose", "8080", "--expose", "9000/udp", "-P"))
scenario("ports-loopback-only", run(C1, "-p", "127.0.0.1:38081:8080"), run(C2))
scenario("ports-conflict-refused", run(C1, "-p", "38082:8080"), run(C2, "-p", "38082:8080"))
scenario("ports-conflict-loopback-then-all", run(C1, "-p", "127.0.0.1:38083:8080"), run(C2, "-p", "38083:8080"))
scenario("ports-conflict-all-then-loopback", run(C1, "-p", "38084:8080"), run(C2, "-p", "127.0.0.1:38084:8080"))
scenario("ports-conflict-udp-tcp", run(C1, "-p", "38085:8080/tcp"), run(C2, "-p", "38085:8080/udp"))
scenario("ports-host-range", run(C1, "-p", "38090-38092:8080"), run(C2, "-p", "38090-38092:8080"),
         run(C3, "-p", "38090-38092:8080"), run(C4, "-p", "38090-38092:8080"))
scenario("ports-range-pair", run(C1, "-p", "38100-38101:8080-8081"))
scenario("ports-two-to-one", run(C1, "-p", "38110:8080", "-p", "38111:8080"), run(C2))
scenario("ports-user-network", net(NA), net(NB), on(NA, C1, "-p", "38120:8080"), on(NA, C2), on(NB, C3))
scenario("ports-ipv6-loopback", run(C1, "-p", "[::1]:38130:8080"))
scenario("ports-host-mode", run(C1, "--network", "host", "-p", "38140:8080"))
scenario("ports-released", run(C1, "-p", "38150:8080"), ("rm", C1), run(C2, "-p", "38150:8080"))
