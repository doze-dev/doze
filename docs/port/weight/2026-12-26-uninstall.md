# Uninstall (2026-12-26)

`doze uninstall` brings `doze` on x86_64 Linux from 12,318,760 to 12,542,280 B, +223,520 B. That is 16,720 B under the line
of 12,559,000 B, so the line stays. No library is new.

Both measured with the zig cross build on a Mac, `release-doze`; `main` is `94c84e6e6`.

By symbols it is 172 KB: the look, the steps and the run in `doze-cli` 106 KB, the engine's side 13 KB, the names' 10 KB, and
4 KB for the new JSON types. The rest is unwind tables and relocations. Compared symbol by symbol, nothing is compiled a second
time for it: its sorts go through `doze-order`, its JSON through `from_slice`, and certificates through the one PEM reader.
