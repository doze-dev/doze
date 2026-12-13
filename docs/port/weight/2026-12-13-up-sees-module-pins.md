## A running stack restarts when doze.lock's module pins moved (2026-12-13, branch `up-sees-module-pins`), release-doze

`doze modules upgrade aws` moved shop's pin to 0.3.11 while the running daemon kept 0.3.10 and `doze up` said nothing had
changed. The daemon now records the module pins it starts with (`run/modules.pins`, doze-daemon's `started_pins`), and
`doze up`, `doze sync` and `doze modules upgrade` compare and say them. No package is added.

| | main (`one-machine`'s measured build) | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (CI `weight-doze`, the first version, with a JSON record) | 10,447,544 B (before #359) | 10,465,016 B | about +17,500 B |
| file, darwin/arm64 (`cargo xtask weight doze-cli`, the plain-text record) | 6,938,816 B | 6,955,424 B | +16,608 B (one 16 KiB page) |
| packages | 225 / 240 | 225 / 240 | 0 |

Where it goes: reading doze.lock's module pins in the daemon at start (the lock parser was already in the binary; its
module map is now walked there too), the record's write and read, the comparison (`started_pins::moved`), and the new
words in `doze sync` (a section), `doze up`'s restart reason and `doze modules upgrade`'s closing line. The first version
wrote the record as JSON; it is now one `source version` line each, so no serde code is instantiated for it. Idle it
costs nothing: the record is written once when a daemon starts and read only by a command.

On main after #359 (CI: about 10,463,832 B) that is about 10,481,300 B, so the line moves from 10,466,000 B to
10,484,000 B, kept tight above it.
