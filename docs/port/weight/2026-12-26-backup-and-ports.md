# Backup and several ports (2026-12-26)

`doze backup`, `doze restore` and containers with several ports brought `doze` on x86_64 Linux from 11,894,808 to
12,519,688 B, over the line of 11,900,000 B. 218,944 B were code compiled again, some of it older than this work, and are
gone. The line moves to 12,559,000 B: the 12,313,080 B that are left, and 2 %.

Measured with the zig cross build on a Mac, `release-doze`. CI's build of the same `main` was 11,868,760 B, 26,048 B less.

| | x86_64 Linux | change |
|---|---|---|
| `75bbd9e39` (`main`) | 11,894,808 B | |
| `99d4d07e4` (with backup and several ports) | 12,519,688 B | +624,880 B |
| the sorts, sets and maps through `doze-order`; one JSON reader and writer | 12,358,392 B | −161,296 B |
| one kind of task in the daemon's job sets | 12,300,408 B | −57,984 B |
| deflate at level 2 | 12,296,328 B | −4,080 B |
| SHA-256 at level 2 | 12,300,744 B | +4,416 B |
| a wake waits for the end of a restore that was killed | 12,313,080 B | +12,336 B |

On darwin/arm64 it is 8,121,424 B. Packages: 229 of 240.

## What was waste

- **The plain sort.** The trim of 2026-12-25 replaced `sort_by` and `collect()` into a map. `sort()`, `sort_unstable()`
  and `collect()` into a `BTreeSet` compile the same code for each element type, and the new work brought more of both
  kinds. All sorts together were 153,665 B on `main`, 174,777 B with this work, and are now 77,743 B, nearly all of it
  in other people's crates. `doze-order` has `order()` and `distinct()` for them.
- **The JSON.** The hidden `doze __daemon --lint` printed its answer with a second writer for the whole `Response`; it now
  uses the control protocol's own. Two calls of `from_str` had come back. A backup's manifest, and a task's record in a
  restore, were read into a `Value` and then a second time out of it.
- **The task.** A `JoinSet` compiles tokio's task for each future as `tokio::spawn` does, for each of the two schedulers.
  `doze_os::task::boxed` gives it one type for each kind of answer.

New code in the crates `doze` links uses `order()`, `distinct()` and `boxed()` for these.

## What a backup waits for

A folder of 1 GB (256 files, half text, half hard to pack) written as a backup on an M-series Mac, the median of five runs:

| built at | written | hash checked |
|---|---|---|
| `"z"`, as all of `doze` | 7.34 s | 0.41 s |
| deflate at 2 | 4.11 s | 0.39 s |
| deflate and SHA-256 at 2 (now) | 3.43 s | 0.18 s |
| these, tar, flate2 and doze-backup at 3 | 3.33 s | 0.18 s |

Unpacking took 2.5 to 2.7 s at each. So deflate and SHA-256 are built at 2, for 336 B together, and tar, flate2 and
doze-backup stay at `"z"`: 3 % slower than at 3.

## What is earned

418,272 B over `main`. By `.text`, before the last row: the CLI +98 KB (the two commands, their questions and what they
say), the daemon +97 KB (keeping a block still while it is copied, putting a stopped restore right, several ports),
doze-backup +85 KB, reading and writing the new JSON types +55 KB, deflate and tar +30 KB. The last row is 2 KB of its own;
the rest are functions of the standard library's maps that the build no longer took together. The sorts and tokio's tasks
gave 74 KB of it back. Unwind tables and relocations grew with the code, by 56 KB. No library is new: `doze` unpacked
`.tar.gz` before, and now packs it too.

## Looked at and left

- **flate2 and tar** are taken without their default features. What came with them is deflate itself (its fast path and
  the Huffman tables) and the tar entries a backup reads by hand to refuse what leads outside.
- **`InstanceView` has two readers**, alone and in a list, 36 KB together. serde makes both and `main` has them too.
- **The containers' `--json`** has a third writer, serde_json's pretty one, about 12 KB for `ContainerView`. It is older
  than this work.
