## A container's listening ports, each with how it is reached (2026-12-12, branch `ct-listening`, #343), release-doze

`ContainerView.listening` (the engine's `listening` look, told to clients) and doze-containers-view's `listening`
module: each port with where it is reached (its name, `http://` by name, `localhost`, or why nothing does and what
would), on the container page's Reach it card and in the live view's details. The bytes are the words and the small
decision table that picks them; no package is added, and nothing runs while idle (it is drawn from the view the
client already holds).

| | main | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (CI's `weight-doze`), before #338 | `d21777904`: 10,293,256 B | 10,303,384 B | +10,128 B (+0.10%) |
| file, x86_64 Linux, on main `ce3468784` (after #338 and #339) | about 10,349,000 B (#339's note) | about 10,359,100 B | estimate: the same +10,128 B |
| `__text`, macOS arm64 (`size -m`), on main `cb40959e9` | 5,008,968 B (#338's note) | 5,013,188 B | +4,220 B |
| file, macOS arm64, on main `cb40959e9` | 6,838,880 B | 6,838,896 B | +16 B (same 16 KiB pages) |
| packages | 225 / 240 | 225 / 240 | 0 |

The x86_64 Linux build is measured only by CI, so the figure on today's main adds this branch's measured rise to
main's figure from #339's note. The line moves from 10,355,000 B to 10,365,000 B: the rise and about 5,900 B of room,
since main's own figure is itself an estimate. The macOS rows were measured before #339 landed. CI's `weight-doze`
on this branch gives the measured figure.
