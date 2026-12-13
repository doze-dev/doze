## Doctor owns every machine verdict and fix, for every stack (2026-12-13, branch `one-machine-doctor`), release-doze

`doze doctor` now reports every recorded stack's domains, each line naming the stacks it is about, and a `path: doze on
PATH` line; `doze doctor --fix` and `doze dns-setup --all-stacks` heal every stack; the table prints a failure's fix
under it when its words do not name it. The app reads those lines and words nothing of its own (its copies of the
resolver, keychain and PATH checks are deleted from doze-desk, which is not in this binary). No package is added.

| | #359's branch (CI's `weight-doze`) | this branch (CI's `weight-doze`) | change |
|---|---|---|---|
| file, x86_64 Linux | 10,434,984 B | 10,440,952 B | +5,968 B (+0.06%) |
| packages | 225 / 240 | 225 / 240 | 0 |

The rise is `doze_doctor::path` (the check and its fix), `domains::every` and `checks_for` (one line per route with
its stacks), `Check::stacks` in the JSON, `--all-stacks`, and `NetdState`. Idle it costs nothing: doctor runs only
when asked, and the app's per-stack domain check (a file read and `security verify-cert` a minute per stack) is gone.

On #359 rebased on main (about 10,463,832 B) that is about 10,469,800 B, so the line moves from 10,466,000 B to
10,472,000 B.
