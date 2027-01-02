# Size and memory

doze stands beside everything else a developer runs, so it has to be small and do nothing while nothing happens.
Limits keep it so.

## The limits

| What | Limit | Checked by |
|---|---|---|
| `doze`, for Linux on x86-64 | 14,210,000 bytes, 240 packages | CI, `cargo xtask weight doze-cli` |
| the app's program, on a Mac | 23,500,000 bytes, 760 packages | `cargo xtask mac-check`, in `tools/mac-check/app.sh` |
| the app's idle window | two frames a minute; none when hidden | the same |
| the app's memory, its window still | 81 MB, one window-sized picture held | the same |
| hidden after use | 85 MB, one picture | the same |
| closed | 59 MB, no picture | the same |

The first line is in `xtask/weight-limits.txt`. A change that needs more raises the limit in the same commit and
writes the reason beside it: what it pays for, and that nothing in it is compiled twice. The app may grow to 30 MB,
for features and not for a library that could be avoided.

A memory limit is what was measured, plus 20 MB and 10 %. One that is passed is read again 15 seconds later before the
check fails, and none is judged while the display sleeps. The time to the first frame and the CPU time of an idle window
have no limit: `bench` prints both, and both move with what else the Mac does.

Look for waste before you raise a limit. The same code compiled again was the largest single cost found so far, more
than any library.

## How to measure

- `cargo xtask weight doze-cli` builds the `release-doze` profile. On a Mac it measures a Mac's program; the limit is
  for Linux.
- `cargo bloat --profile release-doze -p doze-cli --bin doze -n 50` shows which functions take the room.
- A Mac's program grows in steps of 16 KiB, so a small change can seem to cost a lot or nothing. Compare `size -m`,
  the `__text` line.
- For memory use `footprint <pid>` on a Mac, not `ps`, which leaves out compressed memory. Start three times and take
  the middle one.
- For an idle program count its wakes too. A timer that fires every second costs battery and shows in no size.
- `just app-bench` measures the app's first frame, frames drawn while idle, and memory.

## What keeps it small

These are the reasons for lines in `Cargo.toml` and for habits in the code.

**One compiled copy.** Generic code from the standard library and tokio is compiled again for each type. In the crates
that `doze` links:

- sort with `doze-order` (`order`, `order_by`, `keyed`, `distinct`), not with `sort_by` or `collect()` into a
  `BTreeMap` or `BTreeSet`;
- start tasks with `doze_os::task`, not `tokio::spawn` or `spawn_blocking`;
- read JSON with `serde_json::from_slice`, not `from_str`;
- print no whole protocol type with `{:?}` in a message.

The first two saved 840 KB together.

**`release-doze` is built for size, `"z"`, everywhere.** With mixed levels the program for one system shrank and the
one for the other grew. A profile inherits its parent's package settings, which is why the HCL crates are named in it
again. Two packages stand out: deflate and SHA-256 are at level 2, because a backup waits for them. One gigabyte took
7.3 seconds at `"z"` and takes 3.4 now.

**`release-app`** has `"s"` for what draws (GPUI, the app, the map) and `"z"` for the rest. All at `"z"` was 4 MB
smaller and filled a log view two and a half times slower. Level 3 for GPUI cost 2.8 MB and gained nothing one could
measure.

**The regular expressions** are built without the `perf` engines and with few Unicode tables. The matches are the
same, only slower.

**The app has no HTTPS client.** It asks the system's `curl`, which every desktop has, and saves 0.86 MB. The command
keeps its own client, because it also runs in containers without curl.

**The public suffix list** is packed by a tool of ours (`crates/doze-config/data`) to 78 KB. The usual crate costs 0.8
MB.

**GPUI is patched** (`vendor/*/PATCHES.md`): PNG as its only picture format, SVG without text.

**A frame is expensive.** Each one the app draws keeps about 150 MB of graphics memory for a while. So a window that
nobody touches takes in new figures and times every 30 seconds, all together, and a change of state at most once a
second. A page redraws when what it shows has changed, not because a message arrived.

**A window's pictures are large.** Each is every pixel of the window, 16 MB at 1280 × 800 on a 2× display, and a window
that draws uses two or three in turn. One that has drawn nothing for two seconds, or is hidden, keeps the one on show and
gives the others back ([vendor/gpui-pre/PATCHES.md](../vendor/gpui-pre/PATCHES.md) §7).
