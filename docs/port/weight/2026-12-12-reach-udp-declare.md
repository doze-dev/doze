## A port may carry UDP (2026-12-12, branch `reach-udp-declare`, #338), release-doze

Step 5 of the reachability note (docs/port/names/reachability.md): `protocol = "tcp" | "udp" | "both"` on an app, a
service and a container; module protocol 2.5's `Listener.transport` and `Listener.hands_back` with their checks (a
port number shared across protocols only, no UDP on an `http` listener); doze-bind placing, colliding and binding by
transport (a UDP socket beside or instead of the TCP one, its own `N/udp` key in the ports file); doze-names'
`Lease::listen_udp`, `forward_udp`, `unforward_udp`; and doze-config's warning for a container reading an instance
that hands its address back while names are off. No package is added: doze-config's new dependency,
doze-module-proto, was already beneath doze-engine.

| | main `ac61a591b` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (CI's `weight-doze`, queue run 48964942812) | | 10,304,328 B | 9,328 B over the line |
| `__text`, macOS arm64 (`size -m`, release-doze) | 5,001,592 B | 5,008,968 B | +7,376 B |
| file, macOS arm64 | 6,822,336 B | 6,838,880 B | +16,544 B (one 16 KiB page) |
| packages | 225 / 240 | 225 / 240 | 0 |

On CI's build the step was +11,024 B before #332 (10,255,160 to 10,266,184 B on main `4af3904b9`), the same code.
The line moves from 10,295,000 B to 10,307,000 B: the rise and about 2,700 B of room. Nothing runs while idle: a UDP
socket is bound only for a block that declares UDP.
