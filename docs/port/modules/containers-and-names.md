# Containers and names for modules

Status: accepted 2026-12-12. Steps 0 to 5 are done; 6 is not built yet.

doze-cloud is the first module that needs to run containers: container-image Lambda functions, ECS tasks, and images
pushed to ECR. Today an image function is stored and listed, and invoking it says "Container-image functions cannot
run on doze-cloud: it runs functions as host processes and pulls no images" (`aws-lambda/src/invoke.rs`). ECS and ECR
are not built. This note says how doze-cloud gets a container engine and the names that go with it, standalone and
inside doze, without the core learning about AWS or doze-cloud learning about doze's engine.

## Decided (owner, 2026-12-11)

1. **One doze-cloud, not packaged with doze-containers.** There is no build with the engine inside. A bundle would need
   a second release to build, sign and test on every platform. It would also break the 20 MB weight line, and it would
   make an AWS emulator install and update a VM engine.
2. **Standalone, doze-cloud works with the engine the developer already has**, doze-containers standalone included.
3. **Inside doze, doze-cloud uses the built-in engine automatically.**

## Which engines: Docker-compatible, not "any OCI"

OCI defines the image format, how registries serve images (distribution) and how a container is started on a
machine (runtime). It does not define an API to pull an image, run it, put it on a network and stream its logs, which
is what Lambda and ECS need. Each engine brings its own:

| Control API | Engines |
|---|---|
| Docker Engine API | Docker Desktop, Colima, OrbStack, Rancher Desktop (moby), Podman (its compatible socket), doze-containers (API 1.54, `RUN/docker.sock`) |
| containerd's API | Finch, nerdctl, Rancher Desktop (containerd) |
| Its own | Apple's `container` |

The Docker Engine API covers nearly every developer laptop, and doze's own engine is on that list
(`docs/containers/docker.md`). Images are OCI whatever runs them, and ECR stores OCI and Docker images alike.

doze-cloud's container code sits behind one small internal interface, and the Docker Engine API is its first and only
implementation. If containerd-only setups or Apple's tool turn out to matter, each is a second implementation behind
the same interface. Lambda and ECS do not change.

## doze-cloud: the engine interface

A new crate, `aws-containers`, used by Lambda now and by ECS later.

| Operation | Docker Engine API |
|---|---|
| Ping, version, which engine this is | `GET /_ping`, `GET /version` |
| Pull, with registry credentials | `POST /images/create`, `X-Registry-Auth` |
| Create, start, stop, remove | `/containers/create`, `/start`, `/stop`, `DELETE /containers/{id}` |
| Logs, wait for exit | `/containers/{id}/logs` (multiplexed stream), `/wait` |
| A network for a stack's tasks, with aliases | `/networks/create`, `/networks/{id}/connect` (`Aliases`) |
| Where the host is, seen from a container | engine-specific, below |

**Finding the engine.** Each path in this order is checked on a real install of that engine before it is listed:

1. doze.hcl's `aws { containers { socket = "..." } }`, or the `--containers-socket` flag;
2. `DOCKER_HOST`;
3. the socket the module protocol hands over (inside doze, below);
4. doze-containers' `docker.sock`;
5. Docker Desktop, OrbStack, Colima and Podman's usual sockets.

The engine is not contacted until a container feature is used, so doze-cloud's idle weight and start time do not
change. With no engine, everything that needs none keeps working. An image function's invoke says which sockets were
tried and gives the one command to install doze-containers. Each container doze-cloud starts carries the label
`dev.doze.owner=aws/<instance>`, so it can find and remove its own after a restart, and never touches anyone else's.

**Reaching doze-cloud from a container.** A Lambda image or an ECS task calls S3 or SQS, so it needs doze-cloud's
address. doze-cloud sets `AWS_ENDPOINT_URL` in the container's environment:

- Docker Desktop, OrbStack, Colima, and doze-containers standalone: `host.docker.internal`. doze-containers already
  serves this name as the Mac.
- Podman: `host.containers.internal`.
- Inside doze: doze-cloud's `.doze` name (`aws.shop.doze`). doze's engine carries a container's connection to any
  `.doze` name out to the Mac (`docs/containers/names.md`, "From another container").

**ECS service discovery** (Cloud Map, Service Connect) uses network aliases on a network per stack. `orders.local`
resolves between that stack's tasks on any Docker-compatible engine, with no core work.

## Core: two module capabilities

### 1. A container engine (new)

- A module that wants one sets a new capability bit and `containers: true` in its manifest (`msg/hello.rs`).
- The host answers in each `Instance` (`msg/instance.rs`) with `containers: Option<Engine>`, which holds:
  - `socket: Address`: the built-in engine's socket;
  - `api: "docker"`;
  - `host_name`: the name containers use to reach the host.
- The host wakes the engine through `doze-containers-client` the first time the module connects, not when the stack
  starts.
- This is a protocol 2 minor addition. An older host sends nothing, and the module falls back to finding an engine
  itself. An older module never sets the bit.
- It is generic: any module can ask, the core never knows what the module runs, and doze-cloud never knows which engine
  it got.
- **Lifecycle.** When an instance stops, the host stops the containers carrying its `dev.doze.owner` label, so nothing
  outlives its stack. A stack's `down -v` removes them with the instance's data.
- **Opt-out.** If the user gave a socket in doze.hcl, that one is used: the user's choice wins.

**As built (step 2, protocol 2.4).** Where the build differs from the points above, and why:

- **The bit alone.** The manifest gains no `containers: true` field: `caps::CONTAINERS` (bit 15) is the declaration,
  set by `serve(m).containers()`. A second field saying the same thing could disagree with the bit.
- **The type is `ContainerEngine`** (`Instance.containers`, field 11), not `Engine`: doze-engine's `Engine` is the
  stack's engine and `Instance.engine` the module's type. It holds `socket`, `api` (`"docker"`), `host_name`, and one
  field more: `owner`.
- **`owner`, and its value `<module>/<instance>.<stack>`** (`aws/aws.shop`). The host says what the label
  `dev.doze.owner` carries rather than each module deciding: with `aws/<instance>` two stacks that each have an
  instance `aws` would stop each other's containers. doze-cloud takes the value from `owner` inside doze and keeps
  `aws/<instance>` standalone.
- **Found when an instance first starts**, not when the module process connects: a module can run for `decode` or a
  console read without any instance running, and nothing needs the engine before a start. Finding it is a connection
  to the engine's control socket and `engine.status`, which starts the engine's daemon if need be and wakes no VM. It is
  kept for the daemon's life once found; with none it is looked for again at the next start, and the daemon's log says
  why once.
- **`host_name`** is the instance's own `.doze` name; with names off, `host.docker.internal`, which the built-in engine
  serves as the Mac.
- **Stopping**: when the instance sleeps or is given up on (the engine's `sleep` and `give_up` events), when it is
  removed, and at the daemon's end; only containers on the engine the host handed it this run. **Removing**, with
  their anonymous volumes: when its data is removed. doze has no `down -v`; the data is removed by `doze reset` and by
  removing an instance with its data, and both remove its containers, whether or not this run handed it the engine.
- **The user's socket** is the module's business: the host cannot read a module's block, so it always hands the
  built-in engine, and only ever stops or removes containers there. A module on the user's engine finds nothing of its
  own on the built-in one.
- No engine on Windows: the field stays empty there.

**As built (step 3, doze-cloud #31).** What doze-cloud does with the handed engine:

- **Order inside doze**: the user's `aws { containers { socket } }`, then the handed socket, and only that one: if it
  does not answer, the error says so and points to `doze containers status`. `DOCKER_HOST` and the other engines are
  not tried, because doze stops and removes containers only on the engine it handed; a container on Colima would
  outlive its stack. With nothing handed (an older host, no engine, Windows), step 1's order is unchanged.
- **`dev.doze.owner`** takes the handed `owner` on whichever engine is used, and the start-up sweep uses it too.
- **The Runtime API** stays at `host.docker.internal:<port>`. It listens on 127.0.0.1 at a port per function, and
  doze's network daemon forwards only registered ports to a `.doze` address, so the name would not reach it.
- **`AWS_ENDPOINT_URL`** given to the function is the instance's own address (`http://aws.shop.doze:4566`) when the
  engine is the handed one, the gateway's host is the handed `host_name`, and that name resolves on the Mac to an
  address that is not loopback; otherwise `host.docker.internal:<port>`, as standalone. With names off, or the
  machine not set up, the name is 127.0.0.1, which inside a container is the container.
- Not yet checked on a real doze: an image function on the built-in engine, its endpoint by name, and stopping it on
  `doze sleep`. The steps are in doze-cloud #31.

### 2. Names: already built for names under the module, one gap left

**Names under the module's own name** need no new work. The core's name registry lets a name own its subtree
(`doze-names/src/registry.rs`, `lookup`): the most specific claim wins, and a name nobody claimed is still NXDOMAIN.
The front door serves such a name over https with a certificate minted for exactly that name. At most a capped number
are kept (`ca_under.rs`). doze-cloud already relies on this for addresses it mints while running:

- `x70an6eshc.execute-api.ap-south-1.aws.harbour.doze` (API Gateway);
- `abc.lambda-url.eu-west-1.aws.harbour.doze` (function URLs, `aws-lambda/src/urls.rs`).

Virtual-hosted S3 buckets, ECR registry hosts and ECS load-balancer names fit the same pattern. Containers a module
starts get `<name>.containers.doze` from the engine as any container does.

**Names outside the module's subtree** are the gap: API Gateway custom domain names (`api.example.com`), and
Route 53 records a developer expects to resolve on the Mac. Such a domain needs a machine-wide route, which needs the
admin password. Proposal, in two steps:

1. **Now.** doze-cloud stores the custom domain (accept and store) and serves it by Host header. Its console shows the
   `domains` line to add to doze.hcl, which goes through doze's existing trust and routes path.
2. **Later, if wanted.** A module call `names.request(domain)` that adds the domain to the pending machine fixes, so the
   next admin prompt applies it with everything else ("one password heals everything"). The module never routes a
   name itself.

## Build order

| Step | Repository | What | Needs |
|---|---|---|---|
| 0 | doze-cloud | Move the SDK pin from `sdk-v0.1.0` to the latest tag (doze-containers is on `sdk-v0.11.0`) | done: doze-cloud #28, `sdk-v0.12.0` |
| 1 | doze-cloud | `aws-containers` (Docker API client, finding the engine, labels, host address) and image Lambda functions (Runtime API inside the container) | done: doze-cloud #29 |
| 2 | doze | The container capability: manifest bit, `Instance.containers`, waking the engine, stopping labelled containers, SDK release | done: #331, `sdk-v0.13.0` |
| 3 | doze-cloud | Adopt the capability (the SDK tag), drop finding the socket inside doze | done: doze-cloud #31 |
| 4 | doze | Move `doze-oci-registry` into the SDK, then an SDK tag | done: #326, `sdk-v0.12.0` |
| 4a | doze-containers | Use the SDK's copy and delete its own; its Mac-side registry listener (`--registry-port`) is removed | done: doze-containers #81, #82 |
| 4b | doze-cloud | ECR's registry, on the SDK crate (below) | done: doze-cloud #30, after the owner moved doze-aws's byte line to 30 MB |
| 5 | doze-cloud | ECS: task definitions, RunTask, services, discovery by aliases | done: doze-cloud #33 to #36 (clusters and task definitions, tasks on the engine, services, console), landed together through #36 |
| 6 | doze | `names.request`, if step 1 of custom domains is not enough | owner |

Each step has its own weight measurement against doze-aws's byte line (20 MB when this was written; 30 MB since 2026-12-12). The Docker client reuses doze-cloud's own JSON codec
and HTTP stack, so the binary gains no new dependency for it.

## ECR: proposed

**What was checked (2026-12-11, on the owner's Mac).** A listener on the Mac logged each `docker pull` from Colima
(Docker 29.5, containerd image store):

| Reference | What happened |
|---|---|
| `localhost:<port>/…`, `127.0.0.1:<port>/…` | connection refused: the daemon's localhost is its VM, not the Mac |
| `<acct>.dkr.ecr.us-east-1.localhost:<port>/…` | HTTPS only, and not the Mac either |
| `host.docker.internal:<port>/…` (listener on 127.0.0.1 or 0.0.0.0) | reached the Mac, as a TLS ClientHello: plain HTTP is not tried |

So a registry inside doze-cloud, a process on the Mac, is reached by an engine in a VM only over HTTPS, with a CA
that VM trusts. doze-containers is different: its daemon runs on the Mac, pulls with `rustls` from the Mac's trust
store (which holds doze's CA), and allows plain HTTP to localhost (`docs/containers/docker.md`).

How others do it:

- **Floci** proxies its ECR data plane to a `registry:2` container it pulls from Docker Hub. That works because Floci
  itself runs in the engine.
- **Floci** also runs a locally built image under the declared URI without a push ("locally built images win", on by
  default).
- **LocalStack's** ECR page does not say how its registry works.

**The proposal.**

1. **Running needs no registry.**
   - An image already in the engine under the function's or task's URI runs as it is: `docker build -t <uri>` and
     `CreateFunction` work on every engine without a push.
   - An image that was pushed to doze-cloud but is not in the engine is handed to it over the engine's API
     (`POST /images/load`), never over the network, so the reachability above does not apply.
2. **The registry is in the binary**, not a `registry:2` container: no Docker Hub pull, and no second process. Blobs
   live under doze-cloud's data directory. Lifecycle rules, tags and `DescribeImages` work on them directly, and
   `aws ecr get-login-password | docker login` works.
3. **Where `docker push` works:**

   | Setup | Address | Setup needed |
   |---|---|---|
   | Inside doze | `https://<acct>.dkr.ecr.<region>.aws.<stack>.doze`, with doze's CA | none |
   | doze-containers standalone | plain HTTP to localhost | none |
   | An engine in a VM (Docker Desktop, Colima, OrbStack, Podman) | — | one step to trust the registry. doze-cloud names the step for the engine it found, and a failed push says so |

4. **One registry library for every cloud.**
   - `doze-oci-registry` (doze-containers: "the server side of the OCI Distribution API … as pure request handling
     over a content store. No sockets") moves into core's SDK, beside `doze-oci`.
   - doze-containers, doze-cloud, and later modules for other clouds (their own container registries) all use it.
   - Each serves it under its own name, with its own cloud's login, listing and lifecycle on top. One shared registry
     server is not proposed: each cloud's API has to own its images.
   - doze-containers keeps serving the crate inside the engine: every `docker build` goes through it. BuildKit pushes
     each finished build to `127.0.0.1:15000` in the VM, relayed by the agent; nothing listens on the Mac for that.
     Only the engine's Mac-side listener (`--registry-port`) goes. It was off by default and kept only for ECR
     (`INTEGRATION-PLAN.md`).

## What can go wrong

| Case | What happens | Answer |
|---|---|---|
| Docker Desktop, Colima, OrbStack or Podman, image built locally, `CreateFunction` with its URI | the image is in the engine | runs; no registry involved |
| The same engines, `cdk deploy` or `sam deploy` (they `docker push`) | the engine's VM cannot reach doze-cloud's registry over plain HTTP (checked on Colima) | the one-time trust step; a failed push names it. The same limit holds for any emulator that runs natively on the Mac. Floci avoids it only by running inside the engine |
| Pushed image, engine does not have it (after `docker rmi`, or a fresh engine) | — | doze-cloud loads it over the engine's API from its own store, picking the engine's platform from a pushed index. `docker load` of an OCI archive is checked on each engine in step 4b |
| A real AWS URI in the template (`123.dkr.ecr.us-east-1.amazonaws.com/app`) | — | mapped to doze-cloud's repository of that name, as Floci does |
| Inside doze with names off (no machine setup) | `.doze` names do not resolve on the Mac | the repository URI falls back to `localhost:<port>/<acct>/<region>/<repo>` over plain HTTP, which doze-containers allows to localhost |
| Inside doze, the user pointed the stack at another engine | as standalone with that engine | the same trust step |
| Large images inside doze | stored twice: in doze-cloud's registry and in the engine | accepted; ECR lifecycle rules and removing the repository free doze-cloud's copy |
| `amazon-ecr-credential-helper` configured | it matches `*.amazonaws.com` only | doze-cloud's host does not match it, so `docker login`'s credentials are used |
| A registry fix after the move | it needs a core PR and an SDK tag | as `doze-oci` already does; the store format and the server now change in one PR instead of two repositories |
| Between the move and doze-containers' switch | two copies of the crate | doze-containers' copy is frozen; the switch follows the tag |
| doze-cloud's weight | gains the registry and `doze-oci` | measured at step 4b: on CI's x86_64 Linux build doze-aws goes from 19,891,504 B to 20,430,192 B, over the 20 MB line (macOS: 12.6 MB, +300 KB). Nearly all of it is the registry and ECR's control plane; ECR does nothing at start. The owner moved the line to 30 MB on 2026-12-12 and #30 merged; ECS added 17,312 B on macOS (doze-cloud #36) |
| Something passes `--registry-port` | an unknown flag | only spike scripts did; they are updated in the same change |

## Decided

- Windows (Docker Desktop's named pipe) comes after macOS and Linux (owner, 2026-12-11).
- `doze-oci-registry` moves into the SDK, and doze-containers' Mac-side registry listener is removed (owner,
  2026-12-11, after the table above).
