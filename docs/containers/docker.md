# What works with your docker CLI

doze's containers engine serves the Docker Engine API, version 1.54, on its socket. doze ships no docker CLI and no
Compose: you keep yours, and point it at the engine (`dzc shell-init`, or `doze containers shell-init`).

This table is the engine's own status notes, not a wish list. **Works** means checked with the real client. **Not
checked** means served, and nobody has yet compared it with a real client. **Refused** means the engine says so in
words, in one shape: `Doze Containers does not do … : …`, with the way round when there is one. Nothing pretends to
succeed. `dzc doctor --docker` prints the same table.

| What | Works | Checked |
|---|---|---|
| docker run, start, stop, restart, kill, rm, rename | ● works | checked with the real docker CLI |
| docker exec, attach, logs, top, stats, wait | ● works | checked; stats not compared byte for byte |
| docker pull, images, tag, rmi, save, load, history | ● works | pulls checked from Docker Hub, ghcr, quay, gcr, mcr, public.ecr.aws |
| docker build, with BuildKit and with the classic builder | ● works | 21 of 21 checks on a Mac, 19 of 19 on Linux, with buildx and Compose build |
| docker buildx with the docker-container driver | ● works | checked |
| docker compose up --wait, down -v, build, watch | ● works | checked with Compose 5.4; watch 17 of 17, as Docker |
| docker login, private registries, docker push | ● works | checked against a registry with a login, under TLS; no real account at a public registry tried |
| docker cp, both ways | ● works | 30 of 30 cases as Docker's, 100 MiB each way |
| Networks: bridge, user bridges, host, none, container: | ● works | names resolve between containers; host.docker.internal is the Mac |
| Volumes: named and unnamed, with copy-up | ● works | checked |
| -v /a/folder/on/the/Mac:/in/the/container | ● works | 81 of 81 checks; mount propagation is not carried |
| Published ports: TCP and UDP, IPv4 and IPv6, on localhost | ● works | 25 of 25 checks, a sleeping container woken by its first datagram |
| Testcontainers with Ryuk | ● works | Testcontainers for Go: 7 of 7 on a Mac and on Linux |
| docker pause, commit, export, update, events, system df | ◐ not checked | served; not each checked against a real client |
| Network drivers other than bridge (overlay, macvlan) | ✗ refused | only bridge networks are built |
| Custom seccomp profiles, host devices | ✗ refused | refused |
| Registries on plain HTTP, or with a certificate that does not check out | ● works | once named: `settings insecure host:port`; localhost needs no naming |
| certs.d, client certificates for a registry | ✗ refused | a private CA goes in this machine's trust store instead |
| Swarm, services, secrets, configs, plugins, image search | ✗ refused | not served: refused in words |

What was checked, and how, is in doze-containers' `docs/port/containers/STATUS.md`.
