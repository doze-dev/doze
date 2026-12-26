# Uninstall (2026-12-26)

`doze uninstall` brings `doze` on x86_64 Linux from 12,318,760 to 12,542,536 B, +223,776 B. With what its two reviews
added it is 12,564,920 B, and the line moves from 12,559,000 to 12,575,000 B. No library is new.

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

**The line:** 12,575,000 B, which leaves 10,080 B. It is close on purpose: the rise is this one command, it is explained above, and
the next one has to explain itself.
