## A container engine for modules (2026-12-12, branch `module-containers`), release-doze

Module protocol 2.4: a module that sets `caps::CONTAINERS` is handed the built-in engine in each instance
(`Instance.containers`), and the stack's daemon stops the containers labelled with the instance's owner when it stops and
removes them with its data (docs/port/modules/containers-and-names.md, "As built"). The daemon already linked
`doze-containers-client` for a stack's `container` blocks, so no package is added. Measured with the same x86_64 Linux
cross build (zig 0.15.2 as the linker, glibc 2.28) on both sides, and natively on darwin/arm64:

| | main `3cf652b76` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (zig cross build, `release-doze`) | 10,245,328 B | 10,273,440 B | +28,112 B |
| file, darwin/arm64 (`cargo xtask weight doze-cli`) | 6,788,864 B | 6,805,584 B | +16,720 B (one 16 KiB page; `__text` +12,888 B) |
| packages | 226 / 240 | 226 / 240 | 0 |

The rise is the new field in every instance's encoding and decoding (`ContainerEngine`, with its `Address`), the
`ContainerHost` seam and its futures in doze-engine, and the daemon's side (`container/for_modules.rs`): finding the
engine with `engine.status`, listing, stopping and removing by label through the client already linked, the watcher on
the engine's events, and the lines it says. It is 23,440 B over the line of 10,250,000 B on this build, which has run
about 0.1% above CI's own; the line moves to 10,275,000 B. Nothing runs while idle: the watcher waits on the engine's
event channel, and the engine is contacted only when an instance of a module that asked for it starts or stops, or its
data is removed. The six engine modules never set the bit, so a stack without such a module never contacts the engine.
