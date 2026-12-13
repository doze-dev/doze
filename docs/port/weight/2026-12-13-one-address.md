## The daemon owns an instance's address and URL (2026-12-13, branch `one-address`, #357), release-doze

Every view now carries `address` (`name:port`) and `open_url` (what Open opens), made once by the daemon. The URL comes
from doze-names' read-only `Peek` of the registry (the one URL builder, which `Registry::url_for` now calls). A change
to the registry re-sends the instances topic. `doze status` with the daemon down makes both by the daemon's own rules.
doze-control now always takes doze-display for the one address rule, which the CLI already linked through `words`.
No package is added.

| | main | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (CI's `weight-doze`) | 10,401,864 B on `4ae652a3d` (#356's note) | 10,410,872 B (before the Linux write count) | +9,008 B |
| file, darwin/arm64 (`release-doze`) | 6,905,504 B | 6,905,520 B | +16 B (same 16 KiB pages) |
| packages | 225 / 240 | 225 / 240 | 0 |

The rise comes from:
- the `Peek` reader and the address and URL code in the daemon
- the select on the registry's changes in the instances loop
- the Linux note of this process's own registry writes

Against that, the CLI's offline `forwarded()` copy and the desk's URL builders are gone.

Idle cost is unchanged. The re-send waits on the registry watcher that the front door's standby already keeps on
macOS. On Linux it waits on a process-local count that this process's own registry writes move. There is no timer
and no thread of its own.

Rebased on main after #354, #358 and #356 (the line at 10,438,000 B for about 10,436,568 B), the two together come to
about 10,445,600 B, so the line moves to 10,449,000 B, kept tight. CI's `weight-doze` on this branch gives the measured
figure.
