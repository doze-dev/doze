# one-machine-watch: one update check, machine constants once, watchers instead of timers (2026-12-13)

CI's x86_64 Linux build (#364's first run) measured doze-cli at 10,495,064 B over main after #361 (10,494,616 B):
+448 B, no package added. The rise is the machine watcher (one kqueue over the machine's folders) and the update
state's `failed`/`due` helpers, less the four deleted version comparators and the GitHub release parser.

The line is the shared batch line for the fused one-owner PR (xtask/weight-limits.txt, 10,527,000 B).
