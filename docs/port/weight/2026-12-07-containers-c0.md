## `doze containers …` through doze-containers-cli (2026-12-07, branch `containers-c0`, track C0), release-doze, darwin/arm64

`doze` links the commands of Doze Containers as a library (`doze-containers-cli`), the same one the standalone `dzc`
is built from, with what they say (`doze-containers-view`) and the engine's light client (`doze-containers-client`,
with `doze-containers-proto`, `doze-oci` without `store`, and `doze-runspec`). It never links the engine. Measured
with `cargo xtask weight doze-cli` on this branch and on the commit it starts from (`origin/main` 67c8c2661), judged
by `size -m` (a Mach-O file's size moves in 16 KiB pages):

| | main | with the commands | |
|---|---|---|---|
| file | 5,938,368 B | 6,254,928 B | +316,560 B |
| `__TEXT,__text` | 4,226,400 B | 4,509,332 B | +282,932 B |
| `__TEXT,__const` | 1,014,088 B | 1,026,376 B | +12,288 B |
| packages | 184 | 190 | +6: the four above, `doze-containers-view`, `doze-containers-cli` |

Why it is this much: the control protocol's serde code for every view and operation a command reads (the container
view carries runspec's whole `ContainerRequest`, so its deserializer is linked as soon as one list is read), sixteen
commands with their clap arguments, and the words of every board of the CLI's storyboard. Nothing new from outside
the workspace: clap, serde_json, sha2 and hex were in `doze` already, and the view's RFC 3339 stamp is written by
hand instead of pulling a date crate's formatting into a library `dzc` also links.

**The line moves from 9,000,000 B to 9,800,000 B** (packages stay at 240). On x86_64 Linux, where CI weighs, `doze`
stood at 8,900,640 B and 183 packages before these commands (CI's `weight-doze` on pull request 232, which does not
change the binary): 99,360 B under the line, less than the commands add on any platform. 9.8 MB is the figure the
owner set for exactly these commands on 2026-12-04, on the archived containers branch (its `weight-limits.txt`:
"raised to 9.8 MB for the containers commands"), where the same addition measured 434 KB on Linux; that branch
never reached main, so the line here was still 9 MB. The Linux figure with the commands is CI's to record on this
pull request.
What the same two libraries cost `dzc` is weighed where `dzc` is built (doze-containers, track E2).
