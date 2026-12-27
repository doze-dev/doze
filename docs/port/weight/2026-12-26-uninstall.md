# Uninstall (2026-12-26)

`doze uninstall` brings `doze` on x86_64 Linux from 12,318,760 to 12,542,536 B, +223,776 B. With what its two reviews
added it is 12,564,920 B, and the line moved from 12,559,000 to 12,575,000 B; the third review's is at the end. No library is new.

Both measured with the zig cross build on a Mac, `release-doze`; `main` is `94c84e6e6`.

By symbols it is 172 KB: the look, the steps and the run in `doze-cli` 106 KB, the engine's side 13 KB, the names' 10 KB, and
4 KB for the new JSON types. The rest is unwind tables and relocations. Compared symbol by symbol, nothing is compiled a second
time for it: its sorts go through `doze-order`, its JSON through `from_slice`, and certificates through the one PEM reader.

**After the review of what it may delete:** 12,567,160 B, +24,624 B, which is 8,160 B over the old line.
It is the look for mounted disks, the locks between a copy and an uninstall, the engine's side of both, the second look before
the engine goes, and root's look in its script. Compared symbol by symbol it is some twenty new functions of 0.4 to 2 KB, none
compiled a second time and no library new.

**After the second review:** 12,564,920 B on `main` at `ac8b801ad`, 5,920 B over the old line. New are the
look at whose volumes the engine has, the person's files in a project's folder, and a project's own folder in the home.

**After the third review:** 12,595,064 B on `main` at `e99089e06` (12,297,640 B by itself). 14,464 B of the rise came with that
`main` and what uninstall has to know of its new files. 15,680 B is the review's: the look at whether root's part began, in the one
place that runs it, the names of the volumes that no project made, the second look compared with the first, and what is gone when it
stops. A sort of pairs of words that only the volumes' labels needed was taken out again (3,968 B).

On `main` at `193d484e8` it is 12,597,752 B.

**After the fourth review, and `first-faults` merged in:** 12,746,784 B, which is over the line. The review's part is 1,104 B. The
rest came with the merge: `first-faults` at `1daebba0a` is 12,447,632 B by itself, 147,944 B more than the `main` it is on
(59,408 B of it from `beta-polish`). That rise is explained, or trimmed, there; the line has not moved for it.

**The line:** 12,605,000 B, which left 7,248 B before that merge. It is close on purpose: the rise is this one command, it is explained above, and
the next one has to explain itself.
