"""The cases the oracle records. Each is a `docker run` line: flags, image, command.

kind "live" (the default) starts the container and looks at it from inside; "fail" expects the docker CLI to
fail and records its message and exit code; "restart" and "health" watch `docker events` for a while.
"""
A = "alpine:3.20"
D = "debian:12-slim"
P = "postgres:16"
N = "node:22-slim"
X = "gcr.io/distroless/static-debian12:nonroot"
W = "doze-rs-web"
S = "doze-rs-shell"
E = "doze-rs-entry"
Z = "doze-rs-empty"
H = "doze-rs-health"
IMAGES = [A, D, P, N, X, W, S, E, Z, H]
SLEEP = ["sleep", "300"]
BIND = "/tmp/doze-rs-bind"

BUILDS = {
    # Entrypoint and command, and one of everything else an image config can say.
    W: """FROM alpine:3.20
RUN adduser -D -u 1000 app && addgroup app wheel && mkdir -p /data/sub /srv/app \\
 && printf 'badid:x:notanumber:5::/bad:/bin/sh\\nnogid:x:1234\\n' >>/etc/passwd \\
 && echo hello >/data/file && echo x >/data/sub/y && chown -R app /data \\
 && printf '#!/bin/sh\\necho no\\n' >/usr/local/bin/notexec && chmod 644 /usr/local/bin/notexec
ENV NGINX_VERSION=1.27.0 TIER=web
WORKDIR /srv/app
EXPOSE 80
LABEL maintainer=NGINX tier=web
VOLUME /data
STOPSIGNAL SIGQUIT
HEALTHCHECK --interval=5s --retries=10 CMD true
ENTRYPOINT ["/bin/busybox"]
CMD ["sleep", "300"]
""",
    S: "FROM alpine:3.20\nCMD sleep 300\n",
    E: "FROM alpine:3.20\nENTRYPOINT [\"/bin/sleep\", \"300\"]\n",
    # What doze-oci's config type does not carry yet: a SHELL and a health check's start interval.
    H: "FROM alpine:3.20\nSHELL [\"/bin/ash\", \"-ec\"]\n"
       "HEALTHCHECK --start-interval=2s --start-period=9s --interval=4s CMD test -d /nope\nCMD [\"sleep\", \"300\"]\n",
    "doze-rs-static": "FROM alpine:3.20\nRUN apk add --no-cache busybox-static\n",
}

CASES = []


def case(name, image, args=(), cmd=(), **kw):
    CASES.append(dict(name=name, image=image, args=list(args), cmd=list(cmd), **kw))


def live(name, args=(), image=A, cmd=SLEEP, **kw):
    case(name, image, args, cmd, **kw)


def fail(name, args=(), image=A, cmd=("true",), **kw):
    case(name, image, args, cmd, kind="fail", **kw)


def distroless(name, args=(), **kw):
    case(name, X, ["-v", "doze-rs-bin:/b:ro", *args], ["/b/busybox", "sleep", "300"], sh=["/b/busybox", "sh"], **kw)


# --- the command line: every row of tests/merge.rs -------------------------------------------------------------
case("argv-default", A, ["-i"])
live("argv-cmd")
case("argv-entry-cmd", W)
case("argv-entry-newcmd", W, [], ["sleep", "301"])
case("argv-entry-override", W, ["-i", "--entrypoint", "/bin/sh"])
case("argv-entry-override-cmd", W, ["--entrypoint", "/bin/sh"], ["-c", "sleep 300"], pid1="differs")
case("argv-entry-empty-cmd", W, ["--entrypoint", ""], SLEEP)
case("argv-shellform", S, pid1="differs")
case("argv-shellform-cmd", S, [], SLEEP)
case("argv-entryonly", E)
case("argv-entryonly-arg", E, [], ["1"])
case("argv-entryonly-override", E, ["-i", "--entrypoint", "/bin/sh"])
case("argv-empty-cmd", Z, [], SLEEP)
case("argv-empty-entry", Z, ["-i", "--entrypoint", "/bin/sh"])
fail("err-no-command", image=Z, cmd=(), no_path_probe=True)
fail("err-entry-empty", ["--entrypoint", ""], image=W, cmd=(), no_path_probe=True)
fail("err-entry-empty-alpine", ["--entrypoint", ""], cmd=(), no_path_probe=True)

# --- the environment ---------------------------------------------------------------------------------------------
live("env-tty", ["-t"])
live("env-hostname", ["-h", "web"])
live("env-net-host", ["--network", "host"])
case("env-add", W, ["-e", "A=1"])
case("env-override-image", W, ["-e", "NGINX_VERSION=9"])
live("env-path", ["-e", "PATH=/x"], cmd=["/bin/sleep", "300"])
live("env-dup", ["-e", "A=1", "-e", "A=2"])
live("env-bare-set", ["-e", "DOZE_RS_TOKEN"])
live("env-bare-unset", ["-e", "DOZE_RS_MISSING"])
case("env-bare-unset-image", W, ["-e", "NGINX_VERSION"])
live("env-bare-path-unset", ["-e", "DOZE_RS_MISSING", "-e", "TIER"], image=W, cmd=())
live("env-tty-term", ["-t", "-e", "TERM=dumb"])
live("env-odd", ["-e", "A=b=c", "-e", "EMPTY="])
live("env-home-set", ["-e", "HOME=/custom", "-u", "nobody"])
live("env-home-empty", ["-e", "HOME="])
live("env-home-empty-order", ["-e", "HOME=", "-e", "Z=1"])
fail("err-env-empty-name", ["-e", "=x"])

# --- host name, working directory, stop signal, labels, init ----------------------------------------------------
live("name-domain", ["-h", "web", "--domainname", "example.test"])
live("name-fqdn", ["-h", "db.example.test"])
live("workdir-set", ["-w", "/tmp/x/"])
live("workdir-missing", ["-w", "/does/not/exist"])
live("workdir-dotdot", ["-w", "/tmp/../var/./log"])
fail("err-workdir-relative", ["-w", "rel"])
live("stop-signal-name", ["--stop-signal", "SIGUSR1", "--stop-timeout", "3"])
live("stop-signal-number", ["--stop-signal", "9"])
live("stop-signal-rt", ["--stop-signal", "rtmin+3"])
fail("err-stop-signal", ["--stop-signal", "SIGNOPE"])
case("labels", W, ["-l", "tier=db", "-l", "mine=yes"])
live("init", ["--init"], pid1="differs")

# --- users: each form against each image -------------------------------------------------------------------------
for form in ["root", "0", "1000", "nobody", "adm", "nobody:wheel", "1000:1000", "adm:4242", "1000:wheel", "0:0"]:
    live("user-alpine-" + form.replace(":", "-"), ["-u", form])
case("user-web-app", W, ["-u", "app"])
case("user-web-app-group", W, ["-u", "app:app"])
# Damaged passwd lines: an id that is not a number, and a line that stops before the gid.
case("user-web-bad-id", W, ["-u", "badid"])
case("user-web-no-gid", W, ["-u", "nogid"])
for form in ["www-data", "33", "_apt", "65534:staff", "www-data:tty"]:
    live("user-debian-" + form.replace(":", "-"), ["-u", form], image=D)
live("user-debian-default", image=D)
for form in ["node", "1000", "node:node", "1000:0"]:
    live("user-node-" + form.replace(":", "-"), ["-u", form], image=N, pid1="differs")
live("user-node-default", image=N, pid1="differs")
for form in ["postgres", "999", "postgres:ssl-cert"]:
    live("user-postgres-" + form.replace(":", "-"), ["-u", form], image=P, pid1="differs")
live("user-postgres-default", image=P, pid1="differs")
distroless("user-distroless-default")
for form in ["0", "nonroot", "nobody", "1001", "65532:0", "nonroot:tty"]:
    distroless("user-distroless-" + form.replace(":", "-"), ["-u", form])
live("group-add", ["-u", "nobody", "--group-add", "wheel", "--group-add", "4242", "--group-add", "10"])
live("group-add-root", ["--group-add", "4242"])
fail("err-user-unknown", ["-u", "bob"], no_path_probe=True)
# These three were expected to fail and do not: alpine has a group called nogroup, and Docker 29 takes a
# one-letter volume name and a read-only anonymous volume. Kept as cases that must be accepted.
fail("user-alpine-root-nogroup", ["-u", "root:nogroup"], no_path_probe=True)
fail("err-user-negative", ["-u", "-1"], no_path_probe=True)
fail("err-user-too-large", ["-u", "2147483648"], no_path_probe=True)
fail("err-group-add-unknown", ["--group-add", "nope"], no_path_probe=True)
fail("err-user-unknown-distroless", ["-v", "doze-rs-bin:/b:ro", "-u", "bob"], image=X, cmd=["/b/busybox", "true"],
     no_path_probe=True)

# --- capabilities, as root and as another user -------------------------------------------------------------------
CAPS = {
    "add": ["--cap-add", "NET_ADMIN", "--cap-add", "cap_sys_time"],
    "drop": ["--cap-drop", "MKNOD", "--cap-drop", "chown"],
    "drop-all-add": ["--cap-drop", "ALL", "--cap-add", "NET_BIND_SERVICE"],
    "drop-all": ["--cap-drop", "all"],
    "add-all-drop": ["--cap-add", "ALL", "--cap-drop", "SYS_ADMIN"],
    "add-all": ["--cap-add", "ALL"],
    "same": ["--cap-add", "CHOWN", "--cap-drop", "CHOWN"],
    "add-default": ["--cap-add", "CHOWN"],
    "privileged": ["--privileged"],
}
for label, flags in CAPS.items():
    live("caps-root-" + label, flags)
    live("caps-user-" + label, ["-u", "1000", *flags])
fail("err-cap-unknown", ["--cap-add", "FOO"])
fail("err-cap-drop-unknown", ["--cap-drop", "cap_nope"])

# --- memory, CPU and process limits ------------------------------------------------------------------------------
live("mem", ["-m", "64m"])
live("mem-swap", ["-m", "64m", "--memory-swap", "96m"])
live("mem-swap-equal", ["-m", "64m", "--memory-swap", "64m"])
live("mem-swap-unlimited", ["-m", "64m", "--memory-swap", "-1"])
live("mem-swap-unlimited-alone", ["--memory-swap", "-1"])
live("mem-reservation", ["--memory-reservation", "32m"])
live("mem-and-reservation", ["-m", "64m", "--memory-reservation", "32m"])
live("cpus", ["--cpus", "1.5"])
live("cpus-smallest", ["--cpus", "0.01"])
live("cpus-all", ["--cpus", "4"])
for shares in ["2", "512", "1024", "2048", "262144"]:
    live("cpu-shares-" + shares, ["--cpu-shares", shares])
live("cpu-shares-1", ["--cpu-shares", "1"])
live("cpu-shares-over", ["--cpu-shares", "300000"])
live("cpuset", ["--cpuset-cpus", "0-1"])
live("cpuset-list", ["--cpuset-cpus", "0,2"])
live("pids", ["--pids-limit", "100"])
live("pids-unlimited", ["--pids-limit", "-1"])
live("pids-zero", ["--pids-limit", "0"])
live("shm-size", ["--shm-size", "128m"])
live("oom-score-adj", ["--oom-score-adj", "500"])
live("oom-kill-disable", ["--oom-kill-disable", "-m", "64m"])
fail("err-mem-min", ["-m", "5m"])
fail("err-swap-less", ["-m", "100m", "--memory-swap", "50m"])
fail("err-swap-no-mem", ["--memory-swap", "100m"])
fail("err-reservation-min", ["--memory-reservation", "1m"])
fail("err-reservation-over", ["-m", "10m", "--memory-reservation", "20m"])
fail("err-cpus-many", ["--cpus", "9"])
fail("err-cpus-tiny", ["--cpus", "0.001"])
fail("err-cpuset-range", ["--cpuset-cpus", "0-8"])
fail("err-cpuset-bad", ["--cpuset-cpus", "a"])
fail("err-oom-score-adj", ["--oom-score-adj", "1001"])

# --- mounts ------------------------------------------------------------------------------------------------------
live("tmpfs-default", ["--tmpfs", "/run"])
live("tmpfs-options", ["--tmpfs", "/run:rw,exec,size=64m,mode=1770,uid=1000"])
live("tmpfs-mount", ["--mount", "type=tmpfs,target=/scratch,tmpfs-size=1048576,tmpfs-mode=1770"])
live("tmpfs-mount-ro", ["--mount", "type=tmpfs,target=/scratch,readonly"])
live("tmpfs-over-shm", ["--tmpfs", "/dev/shm:size=1m"])
fail("err-tmpfs-option", ["--tmpfs", "/run:bogus"])
live("read-only", ["--read-only"])
live("read-only-tmpfs", ["--read-only", "--tmpfs", "/tmp"])
live("read-only-privileged", ["--read-only", "--privileged"])
live("bind-rw", ["-v", BIND + "/a:/a"])
live("bind-ro", ["-v", BIND + "/a:/a:ro"])
live("bind-rshared", ["-v", BIND + "/a:/s:rshared"])
live("bind-rslave", ["-v", BIND + "/a:/s:rslave"])
live("bind-shared-ro", ["-v", BIND + "/a:/s:ro,shared"])
live("bind-mount-form", ["--mount", "type=bind,source=" + BIND + "/a,target=/m,readonly"])
live("bind-nested", ["-v", BIND + "/a:/app/deep/er", "-v", BIND + "/a:/app", "--tmpfs", "/app/deep"])
live("bind-unclean", ["-v", BIND + "/a/../a:/x/./y/"])
case("volume-over-image-volume", W, ["-v", "doze-rs-vol1:/data"], ls=["/data", "/data/sub"], volumes=["doze-rs-vol1"])
case("volume-nocopy", W, ["-v", "doze-rs-vol2:/data:nocopy"], ls=["/data"], volumes=["doze-rs-vol2"])
case("volume-image-anonymous", W, ls=["/data"])
live("volume-over-plain-path", ["-v", "doze-rs-vol3:/etc/apk"], ls=["/etc/apk"], volumes=["doze-rs-vol3"])
live("volume-read-only", ["-v", "doze-rs-vol4:/etc/apk:ro"], ls=["/etc/apk"], volumes=["doze-rs-vol4"])
live("volume-anonymous", ["-v", "/etc/apk"], ls=["/etc/apk"])
live("volume-mount-form", ["--mount", "type=volume,source=doze-rs-vol6,target=/etc/apk,volume-nocopy"],
     ls=["/etc/apk"], volumes=["doze-rs-vol6"])
live("volume-postgres", ["-v", "doze-rs-vol5:/var/lib/postgresql/data"], image=P, ls=["/var/lib/postgresql/data"],
     volumes=["doze-rs-vol5"], pid1="differs")
live("device", ["--device", "/dev/null:/dev/doze-null:r"])
fail("err-mount-duplicate", ["-v", BIND + "/a:/x", "-v", "doze-rs-vol7:/x"], volumes=["doze-rs-vol7"])
fail("err-mount-duplicate-tmpfs", ["--tmpfs", "/x", "-v", "doze-rs-vol8:/x"], volumes=["doze-rs-vol8"])
fail("err-mount-duplicate-mounts", ["--mount", "type=tmpfs,target=/x", "--mount", "type=tmpfs,target=/x/"])
fail("err-mount-relative", ["-v", BIND + "/a:rel"])
fail("err-mount-root", ["-v", BIND + "/a:/"])
fail("err-mount-form-relative", ["--mount", "type=bind,source=" + BIND + "/a,target=rel"])
fail("err-mount-form-root", ["--mount", "type=tmpfs,target=/"])
fail("volume-one-letter-name", ["-v", "x:/v"])
fail("volume-anonymous-read-only", ["--mount", "type=volume,target=/v,readonly"])

# --- /etc/hosts, /etc/resolv.conf, networks, ports -----------------------------------------------------------------
live("hosts-extra", ["--add-host", "db:10.0.0.5", "--add-host", "gw:host-gateway", "--add-host", "six:::1",
                     "--add-host", "eq=10.0.0.6", "--add-host", "brackets:[fd00::1]"])
live("hosts-desktop-name", ["--add-host", "host.docker.internal:host-gateway"])
fail("err-add-host", ["--add-host", "nocolon"])
fail("err-add-host-address", ["--add-host", "a:b"])
live("dns", ["--dns", "1.1.1.1", "--dns", "8.8.8.8"])
live("dns-search", ["--dns-search", "example.test", "--dns-search", "lan"])
live("dns-search-dot", ["--dns-search", "."])
live("dns-options", ["--dns-opt", "ndots:2", "--dns-opt", "timeout:3"])
live("dns-all", ["--dns", "9.9.9.9", "--dns-search", "corp.test", "--dns-opt", "rotate"])
live("dns-loopback", ["--dns", "127.0.0.1"])
fail("err-dns", ["--dns", "dns.google"])
live("net-none", ["--network", "none"])
live("net-host-hostname", ["--network", "host", "-h", "mine"])
fail("err-net-container-hostname", ["--network", "container:doze-rs-nope", "-h", "x"])
fail("err-net-container-publish", ["--network", "container:doze-rs-nope", "-p", "80"])
fail("err-net-container-dns", ["--network", "container:doze-rs-nope", "--dns", "1.1.1.1"])
fail("err-net-container-add-host", ["--network", "container:doze-rs-nope", "--add-host", "a:1.2.3.4"])
case("ports-expose", W, ["--expose", "9000", "--expose", "53/udp", "--expose", "7000-7002"])
live("ports-publish", ["-p", "127.0.0.1::80", "-p", "8125/udp", "-p", "[::1]::443"])
live("ports-range-one", ["-p", "127.0.0.1:39080-39082:80"])
live("ports-range-pair", ["-p", "127.0.0.1:39090-39091:8000-8001/udp"])
live("ports-host-network", ["--network", "host", "-p", "39099:80"])
fail("err-port", ["-p", "abc"])
fail("err-port-ranges", ["-p", "1-3:1-2"])
fail("err-port-proto", ["-p", "80/icmp"])

# --- security options, sysctls, ulimits -------------------------------------------------------------------------
live("security-nnp", ["--security-opt", "no-new-privileges"])
live("security-nnp-true", ["--security-opt", "no-new-privileges:true"])
live("security-nnp-false", ["--security-opt", "no-new-privileges=false"])
live("security-seccomp-unconfined", ["--security-opt", "seccomp=unconfined"])
live("security-apparmor-unconfined", ["--security-opt", "apparmor=unconfined"])
live("security-systempaths", ["--security-opt", "systempaths=unconfined"])
fail("err-security-opt", ["--security-opt", "bogus"])
fail("err-security-opt-value", ["--security-opt", "bogus=1"])
NET = ["net.core.somaxconn", "net.ipv4.ip_unprivileged_port_start"]
IPC = ["kernel.shmmax", "kernel.msgmax", "fs.mqueue.msg_max", "kernel.sem"]
live("sysctl-defaults", sysctls=NET + IPC + ["vm.max_map_count", "fs.file-max", "fs.inotify.max_user_watches"])
live("sysctl-net", ["--sysctl", "net.core.somaxconn=1024", "--sysctl", "net.ipv4.ip_unprivileged_port_start=80"],
     sysctls=NET)
live("sysctl-ipc", ["--sysctl", "kernel.shmmax=1000000", "--sysctl", "kernel.msgmax=9000",
                    "--sysctl", "fs.mqueue.msg_max=20", "--sysctl", "kernel.sem=250 32000 32 128"], sysctls=IPC)
live("sysctl-slash", ["--sysctl", "net/core/somaxconn=512"], sysctls=NET)
live("sysctl-domainname", ["--sysctl", "kernel.domainname=x.test"])
fail("err-sysctl-not-namespaced", ["--sysctl", "vm.max_map_count=262144"])
fail("err-sysctl-hostname", ["--sysctl", "kernel.hostname=x"])
fail("err-sysctl-host-network", ["--network", "host", "--sysctl", "net.core.somaxconn=1"])
fail("err-sysctl-privileged", ["--privileged", "--sysctl", "vm.max_map_count=262144"])
# The docker CLI has its own, narrower list of sysctls; these ask the engine directly, as Compose and SDKs do.
api = dict(via="api")
live("api-sysctl-slash", ["--sysctl", "net/core/somaxconn=512"], sysctls=NET, **api)
live("api-sysctl-domainname", ["--sysctl", "kernel.domainname=x.test"], **api)
fail("api-err-sysctl-not-namespaced", ["--sysctl", "vm.max_map_count=262144"], no_path_probe=True, **api)
fail("api-err-sysctl-hostname", ["--sysctl", "kernel.hostname=x"], no_path_probe=True, **api)
fail("api-err-sysctl-host-network", ["--network", "host", "--sysctl", "net.core.somaxconn=1"], no_path_probe=True, **api)
fail("api-err-sysctl-privileged", ["--privileged", "--sysctl", "vm.max_map_count=262144"], no_path_probe=True, **api)
fail("api-err-sysctl-shm-like", ["--sysctl", "kernel.shmfoo=1"], no_path_probe=True, **api)
live("ulimits", ["--ulimit", "nofile=1024:2048", "--ulimit", "nproc=512", "--ulimit", "core=-1",
                 "--ulimit", "memlock=65536"])
fail("err-ulimit-order", ["--ulimit", "nofile=10:5"])
fail("err-ulimit-type", ["--ulimit", "files=10"])

# --- commands that cannot start ---------------------------------------------------------------------------------
fail("err-exec-not-found", cmd=["doze-rs-nope"])
fail("err-exec-missing-absolute", cmd=["/bin/doze-rs-nope"])
fail("err-exec-not-executable", cmd=["/etc/passwd"])
fail("err-exec-directory", cmd=["/etc"])
fail("err-exec-not-executable-in-path", ["--entrypoint", "notexec"], image=W, cmd=())
fail("err-exec-relative-missing", ["-w", "/bin"], cmd=["./doze-rs-nope"])
fail("err-exec-empty-path", ["-e", "PATH="], cmd=["sleep", "0"])
live("exec-relative", ["-w", "/bin"], cmd=["./sleep", "300"])

# --- health checks ----------------------------------------------------------------------------------------------
live("health-flags", ["--health-cmd", "true", "--health-interval", "7s", "--health-timeout", "3s",
                      "--health-start-period", "2s", "--health-start-interval", "1s", "--health-retries", "4"])
case("health-none", W, ["--no-healthcheck"])
case("health-override-part", W, ["--health-retries", "2", "--health-timeout", "9s"])
case("health-override-cmd", W, ["--health-cmd", "test -d /data"])
fail("err-health-interval", ["--health-cmd", "true", "--health-interval", "500us"])
case("health-run", A, ["--health-cmd", "test -f /ok", "--health-interval", "1s", "--health-retries", "2"],
     ["sh", "-c", "sleep 4; touch /ok; sleep 300"], kind="health", watch=9)

case("health-image-shell", H, [], [], kind="health", watch=14)
case("health-image-shell-config", H)

# --- restart policies: a container that fails at once, watched for 20 seconds --------------------------------------
EXIT3 = ["sh", "-c", "exit 3"]
case("restart-always", A, ["--restart", "always"], EXIT3, kind="restart", watch=20)
case("restart-unless-stopped", A, ["--restart", "unless-stopped"], EXIT3, kind="restart", watch=20)
case("restart-on-failure-3", A, ["--restart", "on-failure:3"], EXIT3, kind="restart", watch=8)
case("restart-on-failure-success", A, ["--restart", "on-failure"], ["true"], kind="restart", watch=4)
case("restart-no", A, ["--restart", "no"], EXIT3, kind="restart", watch=4)
fail("err-restart-count", ["--restart", "always:3"])
fail("err-restart-unknown", ["--restart", "sometimes"])
fail("err-restart-negative", ["--restart", "on-failure:-2"])
