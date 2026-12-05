"""Runs each case of cases.py against the local Docker engine and writes golden/<case>.json.

Nothing here needs more than the docker CLI: containers are looked at from inside with `docker exec`, so no
privileged helper and no access to the engine's host. Images without a shell get a static busybox from a volume.
"""
import json
import os
import subprocess
import sys
import time

from cases import CASES, IMAGES, BUILDS

HERE = os.path.dirname(os.path.abspath(__file__))
GOLDEN = os.path.join(HERE, "golden")
CLIENT_ENV = {"DOZE_RS_TOKEN": "from-client"}
MASKED = ["/proc/acpi", "/proc/asound", "/proc/interrupts", "/proc/kcore", "/proc/keys", "/proc/latency_stats",
          "/proc/sched_debug", "/proc/scsi", "/proc/timer_list", "/proc/timer_stats",
          "/sys/devices/virtual/powercap", "/sys/firmware"]
READ_ONLY = ["/proc/bus", "/proc/fs", "/proc/irq", "/proc/sys", "/proc/sysrq-trigger"]
CGROUP_FILES = ["memory.max", "memory.swap.max", "memory.low", "cpu.max", "cpu.weight", "cpuset.cpus",
                "cpuset.cpus.effective", "pids.max"]


def docker(*args, stdin=None, timeout=180):
    env = dict(os.environ)
    env.update(CLIENT_ENV)
    env.pop("DOZE_RS_MISSING", None)
    done = subprocess.run(["docker", *args], input=stdin, capture_output=True, timeout=timeout, env=env)
    return done.returncode, done.stdout.decode("utf-8", "replace"), done.stderr.decode("utf-8", "replace")


def must(*args, **kw):
    code, out, err = docker(*args, **kw)
    if code != 0:
        raise SystemExit(f"docker {' '.join(args)}: exit {code}: {err}")
    return out


def api(method, path, body=None):
    """One request to the engine's API over its unix socket, for what the docker CLI would refuse to send."""
    import http.client
    import socket
    host = os.environ.get("DOCKER_HOST") or must("context", "inspect", "-f", "{{.Endpoints.docker.Host}}").strip()

    class Unix(http.client.HTTPConnection):
        def connect(self):
            self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            self.sock.connect(host[len("unix://"):])

    conn = Unix("localhost", timeout=120)
    conn.request(method, path, body=json.dumps(body) if body is not None else None,
                 headers={"Content-Type": "application/json"})
    response = conn.getresponse()
    data = response.read().decode("utf-8", "replace")
    conn.close()
    return response.status, data


def run_through_api(case, name):
    """Creates and starts the container with the few flags the API cases use; returns what `docker run` would."""
    host_config, flags = {"Sysctls": {}}, iter(case["args"])
    for flag in flags:
        if flag == "--privileged":
            host_config["Privileged"] = True
        elif flag == "--network":
            host_config["NetworkMode"] = next(flags)
        elif flag == "--sysctl":
            key, value = next(flags).split("=", 1)
            host_config["Sysctls"][key] = value
        else:
            raise SystemExit("the API path does not know " + flag)
    status, data = api("POST", "/containers/create?name=" + name,
                       {"Image": case["image"], "Cmd": case["cmd"], "HostConfig": host_config})
    if status == 201:
        status, data = api("POST", "/containers/%s/start" % name)
    if status in (201, 204):
        return 0, "", ""
    return 125, "", json.loads(data).get("message", data)


def probe_script(case):
    sysctls = " ".join(case.get("sysctls", []))
    lines = [
        "sec() { printf '\\n@@%s\\n' \"$1\"; }",
        "hex() { od -An -v -tx1 \"$1\" 2>/dev/null; }",
        "sec cmdline; hex /proc/1/cmdline",
        "sec environ; hex /proc/1/environ",
        "sec cwd; readlink /proc/1/cwd",
        "sec status; grep -E '^(Uid|Gid|Groups|CapInh|CapPrm|CapEff|CapBnd|CapAmb|NoNewPrivs|Seccomp):' /proc/1/status",
        "sec id; id -u; id -g; id -G",
        "sec hosts; hex /etc/hosts",
        "sec hostname; hex /etc/hostname",
        "sec resolv; hex /etc/resolv.conf",
        "sec names; cat /proc/sys/kernel/hostname; cat /proc/sys/kernel/domainname",
        "sec mountinfo; cat /proc/1/mountinfo",
        "sec cgroup; for f in %s; do if [ -e /sys/fs/cgroup/$f ]; then printf '%%s=%%s\\n' $f \"$(cat /sys/fs/cgroup/$f)\"; "
        "else echo \"$f=!missing\"; fi; done" % " ".join(CGROUP_FILES),
        "sec limits; cat /proc/1/limits",
        "sec oom; cat /proc/1/oom_score_adj",
        "sec sysctl; for s in %s; do printf '%%s=%%s\\n' $s \"$(cat /proc/sys/$(echo $s | tr . /) 2>&1)\"; done" % sysctls,
        "sec dev; for f in /dev/*; do printf '%s|%s|%s\\n' \"$f\" \"$(stat -c '%F|%t:%T|%a|%u:%g' \"$f\")\" "
        "\"$(readlink \"$f\" 2>/dev/null)\"; done",
        "sec exists; for p in %s; do [ -e $p ] && echo $p; done; true" % " ".join(MASKED + READ_ONLY),
    ]
    for path in case.get("ls", []):
        lines.append("sec 'ls:%s'; stat -c '%%a %%u:%%g' '%s'; ls -A1 '%s'" % (path, path, path))
    return "\n".join(lines) + "\n"


def unhex(text):
    return bytes(int(b, 16) for b in text.split())


def parse_mountinfo(text):
    mounts = []
    for line in text.splitlines():
        if " - " not in line:
            continue
        left, right = line.split(" - ", 1)
        fields = left.split(" ")
        fstype, source, super_opts = (right.split(" ") + ["", ""])[:3]
        entry = {
            "mount_point": fields[4].replace("\\040", " "),
            "root": fields[3],
            "options": fields[5].split(","),
            "propagation": fields[6:],
            "fstype": fstype,
            "source": source,
            "super_options": [] if fstype == "overlay" else super_opts.split(","),
        }
        # Where a bind comes from on the engine's host names the container and the snapshot; keep the kind only.
        if "/docker/containers/" in entry["root"]:
            entry["root"] = "<engine>/" + entry["root"].rsplit("/", 1)[1]
        mounts.append(entry)
    return mounts


def parse_probe(out):
    sections, name = {}, None
    for line in out.split("\n"):
        if line.startswith("@@"):
            name = line[2:]
            sections[name] = []
        elif name is not None:
            sections[name].append(line)
    text = {k: "\n".join(v).strip("\n") for k, v in sections.items()}
    status = {}
    for line in text.get("status", "").splitlines():
        key, value = line.split(":", 1)
        status[key] = value.split()
    env = [e.decode("utf-8", "replace") for e in unhex(text.get("environ", "")).split(b"\0") if e]
    limits = {}
    for line in text.get("limits", "").splitlines()[1:]:
        limits[line[:26].strip()] = line[26:].split()[:2]
    dev = []
    for line in text.get("dev", "").splitlines():
        parts = line.split("|")
        if len(parts) < 6:
            continue
        major, minor = (int(x, 16) for x in parts[2].split(":"))
        dev.append({"path": parts[0], "kind": parts[1], "major": major, "minor": minor, "mode": parts[3],
                    "owner": parts[4], "target": parts[5]})
    probe = {
        "cmdline": [a.decode("utf-8", "replace") for a in unhex(text.get("cmdline", "")).split(b"\0")[:-1]],
        "environ": env,
        "environ_sorted": sorted(env),
        "cwd": text.get("cwd", ""),
        "uid": status.get("Uid", [None])[0],
        "gid": status.get("Gid", [None])[0],
        "groups": status.get("Groups", []),
        "id": text.get("id", "").splitlines(),
        "caps": {k: status.get(k, [None])[0] for k in ["CapInh", "CapPrm", "CapEff", "CapBnd", "CapAmb"]},
        "no_new_privs": status.get("NoNewPrivs", [None])[0],
        "seccomp": status.get("Seccomp", [None])[0],
        "etc_hosts": unhex(text.get("hosts", "")).decode("utf-8", "replace"),
        "etc_hostname": unhex(text.get("hostname", "")).decode("utf-8", "replace"),
        "etc_resolv_conf": unhex(text.get("resolv", "")).decode("utf-8", "replace"),
        "kernel_names": text.get("names", "").splitlines(),
        "mountinfo": parse_mountinfo(text.get("mountinfo", "")),
        "cgroup": dict(l.split("=", 1) for l in text.get("cgroup", "").splitlines() if "=" in l),
        "limits": limits,
        "oom_score_adj": text.get("oom", ""),
        "sysctls": dict(l.split("=", 1) for l in text.get("sysctl", "").splitlines() if "=" in l),
        "dev": dev,
        "paths_that_exist": text.get("exists", "").split(),
        "listings": {k[3:]: v.splitlines() for k, v in text.items() if k.startswith("ls:")},
    }
    return probe


INSPECT_CONFIG = ["Hostname", "Domainname", "User", "Env", "Cmd", "Entrypoint", "WorkingDir", "Labels", "StopSignal",
                  "StopTimeout", "ExposedPorts", "Healthcheck", "Tty", "OpenStdin", "Volumes"]
INSPECT_HOST = ["Binds", "Mounts", "Tmpfs", "NetworkMode", "PortBindings", "RestartPolicy", "CapAdd", "CapDrop",
                "Dns", "DnsOptions", "DnsSearch", "ExtraHosts", "GroupAdd", "Privileged", "ReadonlyRootfs",
                "SecurityOpt", "ShmSize", "Sysctls", "Ulimits", "Memory", "MemorySwap", "MemoryReservation",
                "NanoCpus", "CpuShares", "CpusetCpus", "PidsLimit", "OomScoreAdj", "Init", "MaskedPaths",
                "ReadonlyPaths"]


def inspect(name):
    code, out, _ = docker("inspect", name)
    if code != 0:
        return None
    full = json.loads(out)[0]
    networks = {}
    for net, settings in (full.get("NetworkSettings", {}).get("Networks") or {}).items():
        networks[net] = {k: settings.get(k) for k in ["IPAddress", "Gateway", "GlobalIPv6Address", "IPv6Gateway"]}
    return {
        "Id": full["Id"],
        "Path": full["Path"],
        "Args": full["Args"],
        "RestartCount": full.get("RestartCount"),
        "State": {k: full["State"].get(k) for k in ["Status", "ExitCode", "Error", "OOMKilled"]},
        "Config": {k: full["Config"].get(k) for k in INSPECT_CONFIG},
        "HostConfig": {k: full["HostConfig"].get(k) for k in INSPECT_HOST},
        "Mounts": [{k: m.get(k) for k in ["Type", "Name", "Destination", "Mode", "RW", "Propagation"]}
                   for m in full.get("Mounts", [])],
        "Networks": networks,
        "Ports": full.get("NetworkSettings", {}).get("Ports"),
    }


def cleanup(case, name):
    docker("rm", "-f", "-v", name)
    for volume in case.get("volumes", []):
        docker("volume", "rm", "-f", volume)


def events(name, since, until):
    _, out, _ = docker("events", "--filter", f"container={name}", "--since", str(since), "--until", str(until),
                       "--format", "{{json .}}", timeout=120)
    found = []
    for line in out.splitlines():
        event = json.loads(line)
        action = event.get("Action") or event.get("status")
        found.append({"action": action, "time_nano": event.get("timeNano"),
                      "exit_code": (event.get("Actor", {}).get("Attributes") or {}).get("exitCode")})
    return found


def run_case(case):
    name = "doze-rs-" + case["name"]
    kind = case.get("kind", "live")
    cleanup(case, name)
    for volume in case.get("volumes", []):
        must("volume", "create", volume)
    result = {"name": case["name"], "kind": kind, "image": case["image"], "args": case["args"],
              "cmd": case["cmd"], "client_env": CLIENT_ENV, "pid1": case.get("pid1", "same")}
    detach = ["-d"] if kind != "fail" else []
    started = int(time.time())
    if case.get("via") == "api":
        result["via"] = "api"
        code, out, err = run_through_api(case, name)
    else:
        code, out, err = docker("run", *detach, "--name", name, *case["args"], case["image"], *case["cmd"])
    result["run"] = {"exit_code": code, "stderr": err.strip(), "stdout": "" if detach else out}
    result["inspect"] = inspect(name)
    if kind == "live" and code == 0:
        # The probe's own shell and PATH, whatever the container's are; PID 1 is not touched by it.
        shell = case.get("sh", ["/bin/sh"])
        path = "/b/links" if "sh" in case else "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
        extra = ["-e", "PATH=" + path]
        pcode, pout, perr = docker("exec", "-i", *extra, name, *shell, "-s", stdin=probe_script(case).encode())
        result["probe"] = parse_probe(pout)
        if pcode != 0 or not result["probe"]["mountinfo"]:
            result["probe_error"] = perr.strip()
    elif kind in ("restart", "health") and code == 0:
        time.sleep(case.get("watch", 20))
        result["events"] = events(name, started, int(time.time()) + 1)
        result["inspect"] = inspect(name)
        _, health, _ = docker("inspect", "-f", "{{json .State.Health}}", name)
        state = json.loads(health) if health.strip() not in ("", "null") else None
        if state:
            result["health"] = {"Status": state["Status"], "FailingStreak": state["FailingStreak"],
                                "Log": [{"ExitCode": l["ExitCode"], "Output": l["Output"]} for l in state["Log"]]}
    if kind == "fail":
        result["path_probe"] = path_probe(case, result["inspect"])
    if case.get("ls"):
        # The same listing in the bare image, to tell what a volume was filled with from what it hides.
        script = "".join("echo '@@ls:%s'; stat -c '%%a %%u:%%g' '%s'; ls -A1 '%s'\n" % (p, p, p) for p in case["ls"])
        _, listed, _ = docker("run", "--rm", "--entrypoint", "sh", case["image"], "-c", script)
        result["image_listings"] = parse_probe(listed)["listings"]
    cleanup(case, name)
    return result


def path_probe(case, inspected):
    """For a command that did not start: what is at each place the engine would have looked for it."""
    if not inspected or case.get("no_path_probe"):
        return None
    argv0 = inspected["Path"]
    path = next((e[5:] for e in inspected["Config"]["Env"] or [] if e.startswith("PATH=")), "")
    workdir = inspected["Config"]["WorkingDir"] or "/"
    candidates = [argv0] if "/" in argv0 else [d.rstrip("/") + "/" + argv0 for d in path.split(":") if d]
    script = "cd '%s' 2>/dev/null; for p in %s; do if [ -d \"$p\" ]; then k=directory; elif [ -x \"$p\" ]; then k=executable; " \
             "elif [ -e \"$p\" ]; then k=not-executable; else k=missing; fi; echo \"$p=$k\"; done" % (
                 workdir, " ".join("'%s'" % c for c in candidates))
    _, out, _ = docker("run", "--rm", "--entrypoint", "/bin/sh", case["image"], "-c", script)
    return dict(l.split("=", 1) for l in out.splitlines() if "=" in l)


def prepare():
    for tag, dockerfile in BUILDS.items():
        must("build", "-q", "-t", tag, "-", stdin=dockerfile.encode(), timeout=600)
    # An image with no config at all: alpine's files and nothing else.
    docker("rm", "-f", "doze-rs-export")
    must("create", "--name", "doze-rs-export", "alpine:3.20")
    tar = subprocess.run(["docker", "export", "doze-rs-export"], capture_output=True, check=True).stdout
    subprocess.run(["docker", "import", "-", "doze-rs-empty"], input=tar, capture_output=True, check=True)
    docker("rm", "-f", "doze-rs-export")
    # A static busybox on a volume, so that an image with no shell can be looked at from inside.
    docker("volume", "rm", "-f", "doze-rs-bin")
    must("volume", "create", "doze-rs-bin")
    must("run", "--rm", "-v", "doze-rs-bin:/b", "doze-rs-static", "sh", "-c",
         "cp /bin/busybox.static /b/busybox && mkdir /b/links && /b/busybox --install -s /b/links")


def record_images():
    images = {}
    for image in IMAGES:
        full = json.loads(must("image", "inspect", image))[0]
        files = {}
        for path in ["/etc/passwd", "/etc/group"]:
            docker("rm", "-f", "doze-rs-files")
            must("create", "--name", "doze-rs-files", image, "x")
            done = subprocess.run(["docker", "cp", "doze-rs-files:" + path, "-"], capture_output=True)
            files[path] = extract_one(done.stdout) if done.returncode == 0 else None
            docker("rm", "-f", "doze-rs-files")
        images[image] = {"architecture": full["Architecture"], "os": full["Os"], "variant": full.get("Variant"),
                         "config": full["Config"], "passwd": files["/etc/passwd"], "group": files["/etc/group"]}
    return images


def extract_one(tar_bytes):
    import io
    import tarfile
    with tarfile.open(fileobj=io.BytesIO(tar_bytes)) as tar:
        member = tar.getmembers()[0]
        return tar.extractfile(member).read().decode("utf-8", "replace")


def record_engine():
    info = json.loads(must("info", "--format", "{{json .}}"))
    version = json.loads(must("version", "--format", "{{json .Server}}"))
    bridge = json.loads(must("network", "inspect", "bridge"))[0]
    _, host_resolv, _ = docker("run", "--rm", "--network", "host", "alpine:3.20", "cat", "/etc/resolv.conf")
    _, host_hosts, _ = docker("run", "--rm", "--network", "host", "alpine:3.20", "cat", "/etc/hosts")
    _, host_name, _ = docker("run", "--rm", "--network", "host", "alpine:3.20", "hostname")
    # What `host-gateway` stands for is the engine's setting; ask it by using the word once.
    _, gateway_hosts, _ = docker("run", "--rm", "--add-host", "doze-rs-gateway:host-gateway", "alpine:3.20",
                                 "cat", "/etc/hosts")
    gateways = [l.split()[0] for l in gateway_hosts.splitlines() if l.endswith("\tdoze-rs-gateway")]
    return {
        "server_version": info["ServerVersion"],
        "components": {c["Name"]: c["Version"] for c in version.get("Components", [])},
        "kernel": info["KernelVersion"], "architecture": info["Architecture"], "ncpu": info["NCPU"],
        "mem_total": info["MemTotal"], "cgroup_version": info["CgroupVersion"], "cgroup_driver": info["CgroupDriver"],
        "security_options": info["SecurityOptions"], "default_runtime": info["DefaultRuntime"],
        "bridge": [{"Subnet": c.get("Subnet"), "Gateway": c.get("Gateway")} for c in bridge["IPAM"]["Config"]],
        # What a container on the host network is given, which is the engine host's own file.
        "host_resolv_conf": host_resolv, "host_etc_hosts": host_hosts, "host_hostname": host_name.strip(),
        "host_gateway": gateways,
    }


def write(name, value):
    with open(os.path.join(GOLDEN, name + ".json"), "w") as out:
        json.dump(value, out, indent=1, sort_keys=True, ensure_ascii=False)
        out.write("\n")


def main():
    wanted = sys.argv[1:]
    names = [c["name"] for c in CASES]
    assert len(names) == len(set(names)), "case names must be unique"
    os.makedirs(GOLDEN, exist_ok=True)
    prepare()
    try:
        write("_engine", record_engine())
        write("_images", record_images())
        for case in CASES:
            if wanted and not any(case["name"].startswith(w) for w in wanted):
                continue
            result = run_case(case)
            write(case["name"], result)
            note = "" if result["run"]["exit_code"] == 0 else " exit %d" % result["run"]["exit_code"]
            print("%-34s %s%s" % (case["name"], result["kind"], note), flush=True)
    finally:
        docker("volume", "rm", "-f", "doze-rs-bin")
        for tag in list(BUILDS) + ["doze-rs-empty"]:
            docker("rmi", "-f", tag)
        docker("run", "--rm", "-v", "/tmp/doze-rs-bind:/t", "alpine:3.20", "sh", "-c", "rm -rf /t/*")


if __name__ == "__main__":
    main()
