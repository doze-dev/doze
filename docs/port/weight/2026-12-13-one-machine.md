## The daemon says its doze in its hello (2026-12-13, branch `one-machine`), release-doze

The app's "older doze" banner and `doze status` now judge one field: the stack daemon puts its compiled version,
module protocol and commit in its hello (`Hello::doze`), and `doze_control::skew` gives the one verdict. Before, the
app read the daemon's program path with `ps` and ran the file on disk, which missed the case the banner is for (an app
replaced in place: the old daemon runs from the same path). No package is added: `doze-control` now depends on
`doze-module-proto` (already in the binary) for the one release comparator.

| | main (`ct-shell-stack`'s measured build) | this branch (CI's `weight-doze`) | change |
|---|---|---|---|
| file, x86_64 Linux | 10,418,696 B | 10,434,984 B | +16,288 B (+0.16%) |
| packages | 225 / 240 | 225 / 240 | 0 |

The rise is the `Build` type and its serde in every hello, the verdict and the version-envelope reader moved into
`doze-control` (one copy, where `doze update`'s hand-over and the app's stand-in both read it), the release comparator
(`doze_module_proto::version::{released, compare, older}`), and `doze status`'s skew line in the table and the JSON.
Idle it costs nothing: no thread, timer or process is added, and the app no longer runs `ps` or the program file to
find a daemon's version.

On main after #356 and #357 (CI: about 10,447,544 B) that is about 10,463,832 B, so the line moves from 10,449,000 B
to 10,466,000 B, kept tight above it.
