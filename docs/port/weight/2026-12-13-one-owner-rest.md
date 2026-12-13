# one-owner-rest: the fused one-owner PR, measured whole (2026-12-13)

CI's x86_64 Linux build of #366 (run 49123300780) measured doze-cli at 10,538,584 B against main's 10,499,496 B after
#363 and #365: +39,088 B. The package count is unchanged at 225.

The batch line first set, 10,527,000 B, summed only the rises that had notes: one-machine-watch (+448 B), one-start and
one-ports, about +22,300 B in all. The parts without a note were not counted:
- one-fold, the engine model shared by the app and the terminal UI, which `doze top` now builds in `doze-containers-view`;
- tui-keys, the key reader's poll on the terminal and a wake socket, with its SIGWINCH handler through signal-hook;
- one-flakes, tests only.

The remaining +16,800 B or so is put down to one-fold and tui-keys. They were not measured one by one.

The rise is 0.37% of the binary, with no package added, for six one-owner changes. The line moves to 10,545,000 B.
Measuring the parts one by one (`cargo bloat` on main and on this tree) is the follow-up if the next trim pass needs it.
