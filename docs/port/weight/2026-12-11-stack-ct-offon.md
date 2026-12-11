## A stack's container turns off and on through its stack (2026-12-11, branch `stack-ct-offon`), release-doze

`doze containers stop <name>` of a container a doze stack owns (post-mail in post) no longer sends the engine
`container.stop` behind the stack's back, which the stack read as a crash: it asks the stack's daemon `off` for the block,
as `doze off mail` does in the stack's folder, and `start` asks `on` and then `wake`. With doze not running the stack
nothing is sent (exit 7, `doze up`). It is #322's routing (`stack_verb` over doze-control) with two more verbs; no package
is added. Measured with the same x86_64 Linux cross build (zig as the linker) on both sides:

| | #322's head `a3e5834a4` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (zig cross build, `release-doze`) | 10,240,720 B | 10,245,328 B | +4,608 B |
| packages | 225 / 240 | 225 / 240 | 0 |

The rise is the two verbs' routing in `stop` and `start` (doze-containers-cli's `stacked`: the route, the ask, the
container read again, the lines said after), Off and On in doze-containers-view's words (the refusals, the notes, the
⌘K and page verbs the CLI carries with the view), and the `Did` it reports. It is 328 B over the line of 10,245,000 B on
this build, which has run about 0.1% above CI's own; the line moves to 10,250,000 B, kept tight. Nothing runs while
idle: it is a one-shot command.
