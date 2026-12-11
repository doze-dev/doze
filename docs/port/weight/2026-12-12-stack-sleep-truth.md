## A stack's daemon holds its picture of its containers to the engine's (2026-12-12, branch `stack-sleep-truth`), release-doze

Post's daemon had `mail` reaped while the containers engine ran post-mail, so the stack's sleep changed nothing and
every front door said it went to sleep (#332). The daemon now follows the engine's `events` for its stack's containers
(a thread blocked in a read, dialling only while the engine's daemon runs), adopts or sleeps a container that diverged
(`doze-daemon`'s `container/truth.rs` and `truth_run.rs`), checks each `sleep` and `off` of a container block in the
engine afterwards, and `doze __container` waits for an engine that restarts. `doze containers sleep|stop` read the
engine again after the routed verb (DZ0715, doze-containers-view's words). No package is added.

| | main `b8bfcfed6` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (CI's `weight-doze`) | 10,231,016 B | 10,265,384 B | +34,368 B (+0.34%) |
| file, darwin/arm64 (`release-doze`) | 6,788,864 B | 6,805,616 B | +16,752 B (one more 16 KiB page) |
| `__text`, darwin/arm64 | 4,970,004 B | 4,989,408 B | +19,404 B |
| packages | 225 / 240 | 225 / 240 | 0 |

The rise is the follower (its thread, the events stream's callback, the task that looks at each container and its
async wake, sleep and stop), the check after a verb, the patient connect in `doze __container`, and the CLI's look
again with its new refusal; the tables themselves are a few small matches. Idle, it costs one thread blocked in a read
on the engine's socket while the engine runs, and while it does not, one lock file looked at every 30 s at most; no
timer runs otherwise.

Main has since taken a container engine for modules (#331, the line at 10,275,000 B), which CI weighs at 10,255,160 B
on main `4af3904b9`. With this branch's +34,368 B that is about 10,289,500 B; the line moves to 10,295,000 B, kept
tight, and CI's `weight-doze` on this branch gives the measured figure.
