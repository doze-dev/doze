## A stack container's state is the engine's phase, one state (2026-12-13, branch `ct-shell-stack`), release-doze

The owner's post daemon said `mail` asleep while the containers engine ran post-mail (a shell had woken it behind the
stack). For container blocks the daemon now keeps no awake or asleep of its own: what it says (`state`, and the
additive `InstanceView.container`) is the engine's phase as it follows it (`container/truth.rs`'s `shown`), every
decision reads that phase (a verb aligns on a fresh look, the front's wake on the phase last heard), and a direct
`docker stop` reads as a stop, not a crash (`Seen::Halted`; `doze __container` waits for the stack's stop). No package
is added.

| | main `729b4b7f9` (#342's queue run) | this branch (CI's `weight-doze`) | change |
|---|---|---|---|
| file, x86_64 Linux | 10,403,464 B | 10,418,696 B | +15,232 B (+0.15%) |
| packages | 225 / 240 | 225 / 240 | 0 |

The rise is the phase each planner keeps and says, the align before a verb and before a connection's wake (one async
function each, and a trait method on the front's targets), the view's followed state word, the stopped-by-someone wait
in `doze __container`, and `Engine::nudge`. Idle it costs nothing new: no thread, timer or loop is added; the
follower's existing events, its look on connecting and its existing redial carry it.

The line moves from 10,409,000 B to 10,425,000 B, kept tight above the measured build.
