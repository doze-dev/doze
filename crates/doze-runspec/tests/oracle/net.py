"""Runs each scenario of net_cases.py against the local Docker engine and writes net-golden/<scenario>.json.

A scenario is a list of steps (create a network, run a container, connect, remove) followed by a look at every
running container from inside: its interfaces, routes, files, what names resolve to, and what it can reach.
"""
import json
import os
import re
import subprocess
import sys

from net_cases import SCENARIOS, IMAGE

HERE = os.path.dirname(os.path.abspath(__file__))
GOLDEN = os.path.join(HERE, "net-golden")
SERVE = ["sh", "-c", "nc -lk -p 8080 -e /bin/cat & exec sleep 600"]
HOSTVIEW = "doze-rs-hostview"
OUTSIDE_NAME = "example.com"
OUTSIDE_TCP = ("1.1.1.1", 53)


def docker(*args, stdin=None, timeout=240):
    done = subprocess.run(["docker", *args], input=stdin, capture_output=True, timeout=timeout)
    return done.returncode, done.stdout.decode("utf-8", "replace"), done.stderr.decode("utf-8", "replace")


def must(*args, **kw):
    code, out, err = docker(*args, **kw)
    if code != 0:
        raise SystemExit(f"docker {' '.join(args)}: exit {code}: {err}")
    return out


def ours(kind):
    flag = {"container": ["ps", "-aq", "--filter", "name=doze-rs-"],
            "network": ["network", "ls", "-q", "--filter", "name=doze-rs-"]}[kind]
    return must(*flag).split()


def cleanup(keep_hostview=True):
    names = [n for n in must("ps", "-a", "--filter", "name=doze-rs-", "--format", "{{.Names}}").split()
             if not (keep_hostview and n == HOSTVIEW)]
    if names:
        docker("rm", "-f", "-v", *names)
    nets = ours("network")
    if nets:
        docker("network", "rm", *nets)


def sh(container, script, timeout=240):
    return docker("exec", "-i", container, "sh", "-s", stdin=script.encode(), timeout=timeout)[1]


def network_view(name):
    code, out, _ = docker("network", "inspect", name)
    if code != 0:
        return None
    full = json.loads(out)[0]
    keys = ["Name", "Id", "Driver", "EnableIPv4", "EnableIPv6", "Internal", "Attachable", "Options", "Labels"]
    view = {k: full.get(k) for k in keys}
    view["IPAM"] = full["IPAM"]["Config"]
    view["Containers"] = sorted(
        ({"Name": c["Name"], "IPv4Address": c["IPv4Address"], "IPv6Address": c["IPv6Address"]}
         for c in (full.get("Containers") or {}).values()), key=lambda c: c["Name"])
    return view


def container_view(name):
    code, out, _ = docker("inspect", name)
    if code != 0:
        return None
    full = json.loads(out)[0]
    settings = full["NetworkSettings"]
    nets = {}
    for net, s in (settings.get("Networks") or {}).items():
        keys = ["IPAddress", "IPPrefixLen", "Gateway", "MacAddress", "Aliases", "DNSNames", "GlobalIPv6Address",
                "GlobalIPv6PrefixLen", "IPv6Gateway", "Links", "GwPriority"]
        nets[net] = {k: s.get(k) for k in keys}
        nets[net]["IPAMConfig"] = s.get("IPAMConfig")
    host = full["HostConfig"]
    return {
        "Id": full["Id"], "Name": full["Name"].lstrip("/"), "Running": full["State"]["Running"],
        "Hostname": full["Config"]["Hostname"], "Domainname": full["Config"]["Domainname"],
        "NetworkMode": host["NetworkMode"].replace(full["Id"], "<self>"), "Networks": nets,
        "Ports": settings.get("Ports"), "PortBindings": host.get("PortBindings"),
        "ExtraHosts": host.get("ExtraHosts"), "Dns": host.get("Dns"), "Links": host.get("Links"),
    }


def parse_addr(text):
    links, current = [], None
    for line in text.splitlines():
        head = re.match(r"^(\d+): ([^:@]+)(?:@\S+)?: <([^>]*)> mtu (\d+)", line)
        if head:
            current = {"index": int(head.group(1)), "name": head.group(2), "flags": head.group(3).split(","),
                       "mtu": int(head.group(4)), "mac": None, "addresses": []}
            links.append(current)
            continue
        words = line.split()
        if not current or not words:
            continue
        if words[0].startswith("link/") and len(words) > 1:
            current["mac"] = words[1]
        elif words[0] in ("inet", "inet6"):
            scope = words[words.index("scope") + 1] if "scope" in words else ""
            current["addresses"].append({"family": words[0], "address": words[1], "scope": scope})
    return links


def parse_lookup(text):
    """What busybox nslookup printed: who answered, with what result code, and which addresses or names."""
    server = re.search(r"^Server:\s+(\S+)", text, re.M)
    failed = re.search(r"can't find \S+: (\w+)", text)
    answers = []
    body = text.split("\n\n", 1)[1] if "\n\n" in text else ""
    for line in body.splitlines():
        found = re.match(r"^Address(?: \d+)?:\s+(\S+)", line) or re.search(r"\sname = (\S+)", line)
        if found:
            answers.append(found.group(1).rstrip("."))
    status = failed.group(1) if failed else ("timeout" if "timed out" in text or not text.strip() else "NOERROR")
    return {"server": server.group(1) if server else None, "status": status, "answers": sorted(set(answers)),
            "in_order": answers}


def arpa(address):
    """The name a PTR question asks for (busybox nslookup does not build it)."""
    import ipaddress
    return ipaddress.ip_address(address).reverse_pointer


def probe(container, names, ptr, targets, sysctls, again=()):
    """One shell script run inside the container; each section is cut out of its output afterwards."""
    lines = ["sec() { printf '\\n@@%s\\n' \"$1\"; }",
             "sec addr; ip addr show", "sec route; ip route show", "sec route6; ip -6 route show",
             "sec hosts; cat /etc/hosts", "sec resolv; cat /etc/resolv.conf", "sec hostname; cat /etc/hostname",
             "sec names; hostname; hostname -f 2>&1; hostname -d 2>&1"]
    for key in sysctls:
        lines.append("sec 'sysctl:%s'; cat /proc/sys/%s 2>&1" % (key, key.replace(".", "/")))
    for name in names:
        for kind in ("a", "aaaa"):
            lines.append("sec 'dns:%s:%s'; timeout 6 nslookup -type=%s '%s' 2>&1" % (kind, name, kind, name))
        lines.append("sec 'getent:%s'; getent hosts '%s'; echo rc=$?" % (name, name))
    for name in again:
        for turn in (2, 3, 4):
            lines.append("sec 'dns:a#%d:%s'; timeout 6 nslookup -type=a '%s' 2>&1" % (turn, name, name))
    for address in ptr:
        lines.append("sec 'dns:ptr:%s'; timeout 6 nslookup -type=ptr '%s' 2>&1" % (address, arpa(address)))
    for label, address, port in targets:
        lines.append("sec 'ping:%s'; ping -c 1 -W 1 %s >/dev/null 2>&1; echo $?" % (label, address))
        if port:
            lines.append("sec 'tcp:%s'; nc -w 2 %s %d </dev/null >/dev/null 2>&1; echo $?" % (label, address, port))
    out = sh(container, "\n".join(lines) + "\n")
    sections, name = {}, None
    for line in out.split("\n"):
        if line.startswith("@@"):
            name = line[2:]
            sections[name] = []
        elif name is not None:
            sections[name].append(line)
    text = {k: "\n".join(v).strip("\n") for k, v in sections.items()}
    lookups, getent, reach = {}, {}, {}
    for key, value in text.items():
        kind = key.split(":", 1)[0]
        if kind == "dns":
            lookups[key[4:]] = parse_lookup(value)
        elif kind == "getent":
            rows = [l.split() for l in value.splitlines() if l and not l.startswith("rc=")]
            getent[key[7:]] = {"rc": int(value.rsplit("rc=", 1)[1]), "addresses": sorted({r[0] for r in rows}),
                               "names": sorted({n for r in rows for n in r[1:]})}
        elif kind == "ping":
            reach.setdefault(key[5:], {})["ping"] = value.strip() == "0"
        elif kind == "tcp":
            reach.setdefault(key[4:], {})["tcp"] = value.strip() == "0"
    return {
        "links": parse_addr(text.get("addr", "")),
        "routes": [l.strip() for l in text.get("route", "").splitlines() if l.strip()],
        "routes6": [l.strip() for l in text.get("route6", "").splitlines() if l.strip()],
        "etc_hosts": text.get("hosts", "") + "\n", "etc_resolv_conf": text.get("resolv", "") + "\n",
        "etc_hostname": text.get("hostname", "") + "\n", "names": text.get("names", "").splitlines(),
        "sysctls": {k[7:]: v.strip() for k, v in text.items() if k.startswith("sysctl:")},
        "lookups": lookups, "getent": getent, "reach": reach,
    }


SYSCTLS = ["net.ipv4.ip_forward", "net.ipv4.ip_unprivileged_port_start", "net.ipv4.ping_group_range",
           "net.ipv6.conf.all.disable_ipv6", "net.ipv6.conf.eth0.disable_ipv6", "net.ipv6.conf.lo.disable_ipv6",
           "net.ipv4.conf.all.rp_filter", "net.ipv4.conf.eth0.accept_local"]


def step(kind, *args):
    if kind == "net":
        return docker("network", "create", *args)
    if kind == "run":
        name, flags = args[0], list(args[1:])
        return docker("run", "-d", "--name", name, *flags, IMAGE, *SERVE)
    if kind == "connect":
        return docker("network", "connect", *args)
    if kind == "disconnect":
        return docker("network", "disconnect", *args)
    if kind == "rm":
        return docker("rm", "-f", *args)
    if kind == "netrm":
        return docker("network", "rm", *args)
    raise SystemExit("unknown step " + kind)


def targets_for(name, views, engine, scenario):
    """Everything this container tries to reach: every address of every other container, its own gateways, the
    engine host, each published port by three roads, and (where the scenario asks) the outside world."""
    targets = []
    for other, view in views.items():
        for net, settings in view["Networks"].items():
            for family, key in (("4", "IPAddress"), ("6", "GlobalIPv6Address")):
                if settings.get(key) and other != name:
                    targets.append(("%s/%s/v%s" % (other, net, family), settings[key], 8080))
        for binding in published(view):
            road = "%s:%s/%s" % (other, binding["container"], binding["proto"])
            for net, settings in views[name]["Networks"].items():
                if settings.get("Gateway"):
                    targets.append(("published-via-own-gateway/%s/%s" % (net, road), settings["Gateway"], binding["host"]))
            targets.append(("published-via-engine-host/" + road, engine["host_address"], binding["host"]))
    for net, settings in views[name]["Networks"].items():
        if settings.get("Gateway"):
            targets.append(("gateway/" + net, settings["Gateway"], 0))
    targets.append(("engine-host", engine["host_address"], 0))
    if scenario.get("outside"):
        targets.append(("outside", OUTSIDE_TCP[0], OUTSIDE_TCP[1]))
    return targets


def published(view):
    found = []
    for key, bindings in (view.get("Ports") or {}).items():
        port, proto = key.split("/")
        for binding in bindings or []:
            if proto == "tcp" and port == "8080" and ":" not in binding["HostIp"]:
                found.append({"container": int(port), "proto": proto, "host": int(binding["HostPort"]),
                              "host_ip": binding["HostIp"]})
    return found


def run_scenario(scenario, engine):
    cleanup()
    result = {"name": scenario["name"], "steps": [], "before": state()}
    for kind, *args in scenario["steps"]:
        code, out, err = step(kind, *args)
        result["steps"].append({"kind": kind, "args": list(args), "exit_code": code,
                                "error": err.strip().split("\n\nRun 'docker")[0] if code else "",
                                "warning": err.strip() if code == 0 and "WARNING" in err else ""})
    names = [n for n in must("ps", "-a", "--filter", "name=doze-rs-", "--format", "{{.Names}}").split() if n != HOSTVIEW]
    views = {n: container_view(n) for n in sorted(names)}
    result["containers"] = views
    result["networks"] = {n: network_view(n) for n in sorted(set(must("network", "ls", "--filter", "name=doze-rs-",
                                                                  "--format", "{{.Name}}").split()))}
    result["bridge"] = network_view("bridge")
    lookups = sorted(set(scenario.get("lookups", [])) | set(views) | {v["Hostname"] for v in views.values()}
                     | {v["Id"][:12] for v in views.values()} | {"doze-rs-nope", "localhost"}
                     | {"%s.%s" % (n, net) for n, v in views.items() for net in v["Networks"]}
                     | ({OUTSIDE_NAME, "host.docker.internal", "gateway.docker.internal"} if scenario.get("outside") else set()))
    addresses = sorted({s[k] for v in views.values() for s in v["Networks"].values()
                        for k in ("IPAddress", "GlobalIPv6Address") if s.get(k)}
                       | {s["Gateway"] for v in views.values() for s in v["Networks"].values() if s.get("Gateway")})
    result["probes"] = {}
    for name, view in views.items():
        if view["Running"]:
            result["probes"][name] = probe(name, lookups, addresses + (["1.1.1.1"] if scenario.get("outside") else []),
                                           targets_for(name, views, engine, scenario), SYSCTLS,
                                           again=scenario.get("lookups", []))
    # The engine's host looks too: every container address, and every published port on its loopback.
    host_targets = []
    for other, view in views.items():
        for net, settings in view["Networks"].items():
            if settings.get("IPAddress"):
                host_targets.append(("%s/%s/v4" % (other, net), settings["IPAddress"], 8080))
        for binding in published(view):
            host_targets.append(("published-on-loopback/%s:%d" % (other, binding["container"]), "127.0.0.1", binding["host"]))
    result["from_engine_host"] = probe(HOSTVIEW, [], [], host_targets, [])["reach"] if host_targets else {}
    cleanup()
    return result


def state():
    """What the engine holds before a scenario starts, which decides what it will hand out next."""
    nets = [network_view(n) for n in must("network", "ls", "--filter", "driver=bridge", "--format", "{{.Name}}").split()]
    return {"networks": [{"Name": n["Name"], "IPAM": n["IPAM"], "Containers": n["Containers"]} for n in nets]}


def record_engine():
    info = json.loads(must("info", "--format", "{{json .}}"))
    version = json.loads(must("version", "--format", "{{json .Server}}"))
    out = sh(HOSTVIEW, "ip route show; echo @@; cat /proc/sys/net/ipv4/ip_local_port_range; echo @@; "
                       "cat /etc/resolv.conf; echo @@; ip -4 -o addr show eth0 | awk '{print $4}'; echo @@; hostname; echo @@; "
                       "cat /proc/sys/net/ipv4/ip_forward")
    routes, ports, resolv, address, hostname, forward = [p.strip("\n") for p in out.split("@@")]
    _, gateway_hosts, _ = docker("run", "--rm", "--add-host", "doze-rs-gateway:host-gateway", IMAGE, "cat", "/etc/hosts")
    return {
        "server_version": info["ServerVersion"],
        "components": {c["Name"]: c["Version"] for c in version.get("Components", [])},
        "kernel": info["KernelVersion"], "architecture": info["Architecture"],
        "default_address_pools": info.get("DefaultAddressPools"),
        "host_routes": [l.strip() for l in routes.splitlines() if "br-" not in l and "docker0" not in l],
        "ip_local_port_range": [int(p) for p in ports.split()],
        "host_resolv_conf": resolv + "\n", "host_address": address.split("/")[0], "host_hostname": hostname.strip(),
        "host_gateway": [l.split()[0] for l in gateway_hosts.splitlines() if l.endswith("\tdoze-rs-gateway")],
    }


def write(name, value):
    with open(os.path.join(GOLDEN, name + ".json"), "w") as out:
        json.dump(value, out, indent=1, sort_keys=True, ensure_ascii=False)
        out.write("\n")


def main():
    wanted = sys.argv[1:]
    names = [s["name"] for s in SCENARIOS]
    assert len(names) == len(set(names)), "scenario names must be unique"
    os.makedirs(GOLDEN, exist_ok=True)
    cleanup(keep_hostview=False)
    must("run", "-d", "--name", HOSTVIEW, "--network", "host", IMAGE, "sleep", "7200")
    try:
        engine = record_engine()
        write("_engine", engine)
        for scenario in SCENARIOS:
            if wanted and not any(scenario["name"].startswith(w) for w in wanted):
                continue
            result = run_scenario(scenario, engine)
            write(scenario["name"], result)
            failed = sum(1 for s in result["steps"] if s["exit_code"])
            print("%-36s %d steps, %d refused, %d containers" % (scenario["name"], len(result["steps"]), failed,
                                                               len(result["probes"])), flush=True)
    finally:
        cleanup(keep_hostview=False)


if __name__ == "__main__":
    main()
