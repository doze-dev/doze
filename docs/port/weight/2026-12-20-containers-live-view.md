# The containers live view's two panes, search box and history (2026-12-20)

`doze` on x86_64 Linux: about 10,774,000 B, 74,000 B over the line of 10,700,000 B. Packages unchanged.

Measured by cross-compiling both sides for x86_64 Linux on an arm64 Linux machine: `main` 10,648,544 B, this change
10,750,944 B, a rise of 102,400 B. CI's own build of the same `main` was 10,671,904 B, so the figure above is that
plus the rise; CI's job is the check.

What grew is `doze containers`: a two-pane home screen with what sleeping gave back and the selected container's last
lines, a box that searches every action, notices when something wakes, each container's history, the next-step cards
after `run`, restart and next-match keys, and copying through the machine's clipboard. No new crate. The line moves
to 10,800,000 B.
