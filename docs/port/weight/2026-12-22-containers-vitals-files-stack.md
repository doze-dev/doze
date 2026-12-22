# The live view's vitals, one search, files and a stack's screen (2026-12-22)

`doze` on x86_64 Linux: about 11,016,000 B, 116,000 B over the line of 10,900,000 B. Packages unchanged (226).

Measured by cross-compiling both sides for x86_64 Linux on an arm64 Linux machine: the settings work (now `main`)
10,845,152 B, this change 10,992,608 B, a rise of 147,456 B. CI's own build has been about 23,360 B larger than this
cross-build (2026-12-20), so the figure above is the cross-build plus that; CI's job is the check. On darwin/arm64 the
same change is 7,188,592 → 7,271,984 B.

What grew is the live view of `doze containers`: graphs of a container's CPU, network and processes beside its memory;
`^k` finding any container, stack, image, volume or screen by name; a container's files browsed, previewed and saved
(the engine already answered `container.files` and `container.read` for the app); and a screen for a Compose project or
a doze stack with its services, its file and its containers' logs merged. Also `ls` and `list` as names for the list.
No new crate and no new engine call. Idle cost: none outside the live view; inside it the graphs are drawn from the
samples the view already received, and a stack's screen holds one log connection per member only while it is open.
The line moves to 11,100,000 B.
