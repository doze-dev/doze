## A server on loopback only (2026-12-14, branch `loopback-only`), release-doze

A container's dev server on its default 127.0.0.1 used to show as listening on nothing. Now the page says the port is
reached only inside the container, with the switch that starts a well-known server on 0.0.0.0, and the row says
"listens on loopback only". No package is added.

| | main | this branch | change |
|---|---|---|---|
| file, darwin/arm64 (`cargo xtask weight doze-cli`) | 7,005,552 B (`module-health`) | 7,022,208 B | +16,656 B (one 16 KiB page) |
| `__text`, darwin/arm64 (`size -m`) | 5,164,516 B (`module-health`) | 5,170,084 B | +5,568 B |
| x86_64 Linux, CI `weight-doze` | 10,586,464 B (#368, run 49164944829) | 10,597,616 B (#370) | +11,152 B |
| packages | 226 / 240 | 226 / 240 | 0 |

Where it goes:
- `ContainerView::loopback_only` and its serde code (doze-containers-proto);
- the guest protocol's `listeners` op and its `Listeners` answer (serde code, linked through the protocol crate);
- doze-containers-view's `loopback` module, a table of fourteen well-known dev servers with their words and switches;
- the extra rows in `listening` and the row reason in `list`.

Idle it costs nothing: no thread, no timer, no I/O. The words are made only when a page or a list is drawn.

The line moves from 10,592,000 B to 10,603,000 B: CI's figure plus about 5,400 B. The darwin baseline is the
`module-health` branch's figure (its note). #369, which followed it on main, changed the app and doze-desk, not this
binary's code.
