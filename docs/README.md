# doze's documentation

How to use doze is on its site: [doze-dev.com/docs](https://doze-dev.com/docs/). The pages here say how it works
inside and how to change it.

How it behaves:

| Page | |
|---|---|
| [Architecture](architecture.md) | the parts, one `doze up`, one wake, the control protocol |
| [Lifecycle](lifecycle.md) | when a block wakes, sleeps, fails and restarts, and what happens after a crash or when a folder moves |
| [State](state.md) | every file doze keeps, and which may be deleted |
| [`doze.hcl`](doze-hcl.md) | how the file is read and evaluated |
| [Containers](containers.md) | from a block to a running container, and whose data is whose |
| [The containers' commands](container-commands.md) | what a script may rely on, and what differs from docker's |
| [Shared containers](shared-containers.md) | one database for several projects |
| [Docker compatibility](docker.md) | what works like the `docker` command, and what does not |
| [Names](names.md) | `.doze`, https and the network helper |
| [Addresses](addresses.md) | which address to use from where |
| [Restart](restart.md) | when the computer restarts or shuts down |
| [Uninstall](uninstall.md) | the rules it keeps, and the unusual cases |

Changing it:

| Page | |
|---|---|
| [Development](development.md) | the crates, running what you build, the tests |
| [Modules and the SDK](modules.md) | the module protocol, and what other repositories build on |
| [Size and memory](size.md) | the limits, how to measure, and what keeps it small |
| [The app on Linux](linux-app.md) | what is different, and what is missing |
| [Releasing](releasing.md) | how a version is built, signed and published |
| [Decisions](decisions.md) | why some of it is built the way it is |

With the code: [what CI runs](../tools/ci-plan/README.md), [the reachability checks](../tools/reach/README.md).
