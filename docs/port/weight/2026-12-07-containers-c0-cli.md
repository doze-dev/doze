## The containers commands inside the app's CLI (2026-12-07, branch `containers-c0-cli`, track C0), release-app, darwin/arm64

The app carries the doze CLI for its own `doze` (one binary), so it carries `doze containers …` with it. Measured by
CI's method (`cargo build --profile release-app -p doze-app`, the `macos-app` job): **17,425,120 B** and **659**
packages on main (pull request 232), **17,889,040 B** and **668** packages with the commands (pull request 233): about
+464 KB and +9 packages, the same code that `doze` gains above, at the app's profile. That is 83 KB over the line of
2026-11-21 (17,806,000 B) and 8 packages over 660.

The line moves by the rule used each time before, the measure plus 5%: **18,784,000 B**, under the owner's 20 MB
ceiling; packages to at most **670**. Nothing new is drawn by this: the app's own containers pages (track A1) are
weighed when they are built, and they read `doze-containers-view`, which is in this figure already.
