# The engine's settings, the names listing and the live view's settings screen (2026-12-22)

`doze` on x86_64 Linux: about 10,868,500 B, 68,500 B over the line of 10,800,000 B. Packages unchanged.

Measured by cross-compiling both sides for x86_64 Linux on an arm64 Linux machine: `main` 10,759,136 B, this change
10,845,152 B, a rise of 86,016 B. CI's own build has been about 23,360 B larger than this cross-build (2026-12-20), so
the figure above is the cross-build plus that; CI's job is the check.

What grew is `doze containers`: `settings` (the VM's memory and CPUs, the proxy, mirrors, insecure registries and the
address range, read and changed over the engine's protocol), `names`, a settings screen in the live view with its
typed values and choices, the live view finding the engine again by itself, a key that puts one container to sleep,
and the argument parser's refusals in doze's own words. No new crate. The line moves to 10,900,000 B.
