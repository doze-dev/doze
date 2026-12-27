# 2026-12-27: uninstall, everyday and the shared databases, joined

`doze` for x86_64 Linux, profile `release-doze`, cross-built on a Mac. CI's build of `main` was 12,425,120 B, 25,296 B less
than this one.

| | bytes | packages |
|---|---|---|
| `main` (a371282fc) | 12,450,416 B | 229 |
| joined (db60fa3a4) | 12,649,568 B | |

The rise is 199,152 B, for about 7,000 lines: `doze uninstall`, the volume commands, a Compose file's draft, and shared
databases that come back by themselves. No library is new. `everyday` took one out: `regex-lite`, beside `regex`. By itself the
uninstall with `main` merged in was 12,746,784 B, for it did not have that.

**The lines.** `doze-cli` moves from 12,605,000 to **12,720,000 B**: CI's likely size, 12,624,000 B, and a little under 1 %.
The app was 21,921,872 B before `main` came in and 22,021,696 B after, 21,696 B over its line of 22,000,000 B. That line moves
to **22,200,000 B**. The owner's ceiling for it is 30 MB.
