## A stack's `container` blocks (2026-12-08, branch `s1-container-daemon`, track S1), release-doze, darwin/arm64

The stack daemon now drives the containers engine for `container` blocks, and `doze __container` is the process the
stack runs for each awake one. The engine is spoken to through `doze-containers-client`, already in `doze` through
`doze containers`, so no package is added (signal-hook, sha2, hex, regex-lite and the client were all in the tree).

| | main `77bc87c89` | this branch | change |
|---|---|---|---|
| file | 6,488,208 B | 6,521,680 B | +33,472 B |
| `__TEXT,__text` | 4,692,328 B | 4,737,576 B | +45,248 B |
| packages | 226 | 226 | 0 |

On x86_64 Linux (CI's `weight-doze`, the whole S1 stack through #272): 9,868,608 B against main's 9,768,592 B,
+100,016 B (+1.0%), 225 packages (unchanged): over the line of 9,800,000 B by 68,608 B. Work that ships (the block's
decoder, the daemon driving the engine, names and the sleep chain across kinds, the Containers group), no package
added. The line moves to 9,950,000 B (240 packages), about 1.5% over the measured size, kept tight on purpose; the
coordinator approved it 2026-12-08.

What a container costs while it is awake, measured against a real engine (the 0.1.0 dry-run release set, a throwaway
home) with a busybox httpd container: the `doze __container` process is **2,288 KB** phys footprint (`footprint -p`;
RSS 7.0 MB) and makes **0 idle wakeups** (`top -l 3 -s 30`: 0, 0, 0 over 60 s, CPU 0.0). The same binary doing nothing
(`doze __fetch` waiting on stdin) is 2,224 KB, so the process adds 64 KB over the floor of any `doze` process. It has no
async runtime: dropping tokio for a signal-hook pipe saved about 110 KB. It exists only while its container is awake;
asleep, nothing of the container's runs on the Mac. Accepted by the coordinator 2026-12-08. Later weight item: a
container kind inside the stack daemon (no process at all), est. 4-6 days in doze-engine's supervision code.
