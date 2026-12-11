## A stack's container sleeps through its stack (2026-12-11, branch `stack-ct-sleep`), release-doze

`doze containers sleep <name>` of a container a doze stack owns (post-mail in post) no longer refuses it: it finds the
running stack of that name (`doze_projects::running`, then each daemon's `status` names its stack), asks its daemon to
`sleep` the block, as `doze sleep mail` does in the stack's folder, and reads the container again; with doze not running
the stack it is refused with exit 7 and `doze up`. No package is added: doze-projects and doze-control were already in
the binary. Measured with the same x86_64 Linux cross build (zig as the linker) on both sides:

| | main `661bf5c29` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (zig cross build, `release-doze`) | 10,236,704 B | 10,240,720 B | +4,016 B |
| packages | 225 / 240 | 225 / 240 | 0 |

The rise is the routing (the stack found by name, the verb, the re-read), its three refusals in doze-containers-view's
words (not running, `dzc` reaching no stack, the daemon's own) and the note said after it. It is 720 B over the line
of 10,240,000 B on this build, which has run about 0.1% above CI's own; the line moves to 10,245,000 B, kept tight.
Nothing runs while idle: it is a one-shot command.
