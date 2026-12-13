## A running stack restarts when doze.lock's module pins moved (2026-12-13, branch `up-sees-module-pins`), release-doze

`doze modules upgrade aws` moved shop's pin to 0.3.11 while the running daemon kept 0.3.10 and `doze up` said nothing had
changed. The daemon now records the module pins it starts with (`run/modules.pins`, doze-daemon's `started_pins`), and
`doze up`, `doze sync` and `doze modules upgrade` compare and say them. No package is added.

| | main (`one-machine`'s measured build) | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (CI `weight-doze`, this branch on main after #359) | 10,465,560 B | 10,486,232 B | +20,672 B (+0.20%) |
| file, x86_64 Linux (the first version, with a JSON record, on main before #359) | 10,447,544 B | 10,465,016 B | +17,472 B |
| file, darwin/arm64 (`cargo xtask weight doze-cli`, the plain-text record) | 6,938,816 B | 6,955,424 B | +16,608 B (one 16 KiB page) |
| packages | 225 / 240 | 225 / 240 | 0 |

Where it goes: reading doze.lock's module pins in the daemon at start (the lock parser was already in the binary; its
module map is now walked there too), the record's write and read, the comparison (`started_pins::moved`), and the new
words in `doze sync` (a section), `doze up`'s restart reason and `doze modules upgrade`'s closing line. The first version
wrote the record as JSON; it is now one `source version` line each, so no serde code is instantiated for it. Idle it
costs nothing: the record is written once when a daemon starts and read only by a command.

Measured over #359 (CI: 10,465,560 B, this branch 10,486,232 B). #360 merged first (+5,968 B); on main after it (CI:
10,469,464 B) this is about 10,490,100 B, so the line moves from #360's 10,472,000 B to 10,495,000 B. The two Linux rises differ by 3 KB though the code grew by none: how much the same
code costs moves with where the linker places it, by a few KB either way.
