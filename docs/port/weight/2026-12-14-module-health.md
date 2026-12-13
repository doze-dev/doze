## Module health after ready (2026-12-14, branch `module-health`), release-doze

A running instance's process can now say what is wrong with it. The daemon keeps those conditions beside the
instance's state, journals them and puts them in `status`. `doze doctor` says them in one read-only `services` line.
No package is added.

| | main `0bd1fcf70` (after #366) | this branch | change |
|---|---|---|---|
| file, darwin/arm64 (`cargo xtask weight doze-cli`) | 6,972,256 B | 7,005,552 B | +33,296 B (two 16 KiB pages) |
| `__text`, darwin/arm64 (`size -m`) | 5,134,800 B | 5,164,516 B | +29,716 B |
| packages | 226 / 240 | 226 / 240 | 0 |

Where it goes:
- the health messages and their size limits (`doze_module_proto::msg::health`);
- the reader of a process's channel, which waits 250 ms for a report to settle (`doze_engine::health`);
- the condition table beside State, with its merge, its clearing and its journal lines (`lifecycle_health`,
  `machine_health`);
- the channel attach in doze-os;
- the `CheckView` fields;
- the daemon's notices sink, which used to drop module log records (`notices: None`) and now routes them;
- the doctor's `services` line;
- the condition words in doze-display.

Idle it costs nothing. A process opts in with `Process.notify`, and none of the built-in engine modules does yet. For
an instance whose process does, one reader task waits on its channel while it runs.

CI measured main at 10,538,584 B (#366). The darwin rise has run about 1.2 times smaller than the x86_64 Linux one in
earlier notes, so this branch should be about 10,580,000 B. The line moves from 10,545,000 B to 10,585,000 B. If CI's
own measure differs, the line follows it.
