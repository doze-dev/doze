## The live view, `doze containers top` (2026-12-07, branch `containers-c1`, track C1), release-doze, darwin/arm64

`doze-containers-cli` calls the terminal UI's library (`doze-containers-tui`) for `top`, so `doze` carries it, and
`dzc` will. It draws with ratatui through crossterm and nothing else: no async runtime, no effects, spinner or input
crate (the spike in `briefs/containers-build.md`, "Measured: the terminal UI's stack", set that and a line for it: at
most +500 KB of file and +400 KB of `__text` on the binary that carries it). Its core and its crossterm backend are
taken directly (`ratatui-core`, `ratatui-crossterm`): the view writes its own lines and uses no widget, so the
`ratatui` crate over them, with `ratatui-widgets`, was three packages for nothing (the bytes were the same under
LTO). Measured with `cargo xtask weight doze-cli` on this branch and on the commit it starts from (`origin/main`
e74a9260f), judged by `size -m`:

| | main | with the live view (screens 1 to 4) | |
|---|---|---|---|
| file | 6,254,928 B | 6,371,776 B | +116,848 B |
| `__TEXT,__text` | 4,509,332 B | 4,604,060 B | +94,728 B |
| `__TEXT,__const` | 1,026,376 B | 1,038,664 B | +12,288 B |
| packages | 190 | 225 | +35: `doze-containers-tui`, `ratatui-core`, `ratatui-crossterm`, `crossterm` and what they bring |

Both figures are under the live view's own line, and `doze`'s line holds (9,800,000 B and 240 packages; the Linux
figure is CI's `weight-doze` to record on this pull request). The packages are the stack the spike counted (41 at run
time with the whole `ratatui`); about a third are build-time only (derive and attribute macros: `darling`, `strum`'s,
`derive_more`'s, `instability`, `indoc`), which the count includes. What is left of this track adds screens over the
same stack, not packages; the run-time figures (idle memory, idle CPU, first frame) are measured when the last screens
land.

**The app's package line moves from 670 to 700** (`.github/workflows/ci.yml`, the `macos-app` job). The app carries
the doze CLI for its own `doze` (one binary), so it carries `doze containers top` too: 668 packages before, **696**
with it, by CI's own count (`cargo tree -p doze-app --prefix none --edges normal --target aarch64-apple-darwin`).
The line is the measure and a little room, as it was at 670 over 668. The app's byte line does not move: 18,784,000 B
has 894,960 B of room over the 17,889,040 B measured, several times what the live view adds at any profile.

### The whole live view, and what it costs while it runs (2026-12-07, branch `containers-c1-keys`)

All fourteen screens, against the main it will land on (`origin/main` a85bd453c), release-doze, darwin/arm64,
`size -m`:

| | main | with the whole live view | |
|---|---|---|---|
| file | 6,271,504 B | 6,471,632 B | +200,128 B |
| `__TEXT,__text` | 4,516,280 B | 4,683,680 B | +167,400 B |

Under the live view's line (+500 KB of file, +400 KB of `__text`), with no package added since its first part
(`serde_json` and `rustix`, which later parts name, were in the tree already).

At run time, the release `doze` on a pseudo-terminal of 100 by 14 against a real `doze-containersd` (asleep, a
throwaway home), measured from outside with `ps` by `weight_by_hand` in `crates/doze-cli/tests/support/top_by_hand.rs`,
beside the same binary idle in `doze containers status -w` and the same binary's `doze version`.

The spike's lines (5 MB resident, 5 ms first frame) were set on a bare program that only drew; they do not apply to
`doze`, whose own floor is several times that. The lines that hold are against **the same binary**, the live view
over its `status -w`:

| | the line | measured on `doze` | |
|---|---|---|---|
| file | the view adds at most 500 KB | +116,848 B for screens 1 to 4; +200,128 B for all fourteen (both above) | holds |
| resident, idle | the view adds at most 1 MB | 10,048 KiB against `status -w`'s 9,904 KiB: +144 KiB (10,112 KiB a minute later) | holds |
| first frame | the view adds at most 10 ms | 11.0 ms from the program's start to the first whole screen, of which starting `doze` at all (`doze version`) is 3.9 ms: +7.1 ms | holds |
| CPU, idle | at most 10 ms per 10 s | 0 ms in 60 s (`ps` counts in hundredths of a second); an idle view redraws once a minute | holds |

The method, to repeat it: start a `doze-containersd` under a throwaway home; `DOZE_TOP_REAL_HOME=<home>
DOZE_TOP_BIN=<a release doze> cargo test -p doze-cli --test containers_top weight -- --ignored --nocapture` prints
the first frame's time beside `version`'s, then the resident memory and the CPU used over a minute idle; `ps -o rss=`
of the same binary in `containers status -w` gives the floor. The four lines are to be measured again on `dzc` in
doze-containers, with the same run, when the view ships there.
