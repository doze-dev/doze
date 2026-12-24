# C2b: the CLI's commands that need no Rust daemon (behaviour catalogue)

Distilled from Go `cmd/doze/{add,init,modules,open}.go` and `internal/detect` at doze 23b73d6, and the CLI proposal
(`cli-design`: rules 1 to 8, "Beyond Go"). Each item names the Rust test or oracle that holds it.

**Goldens.** doze-detect: 121 projects (120 generated for Go's `detect.Scan`, and `examples/shop`) and the stacks of
`tests/fixtures/stacks`, each with the doze.hcl expected of it, which doze's own parser loads
(`crates/doze-detect/tests/projects.rs`). Go wrote `module` blocks and `docker run` services where these have
`container` blocks, so the files are doze's own and no longer Go's. `init` writes the same files through the CLI, and
`add` every known image (`crates/doze-cli/tests/add_init.rs`).

| # | Behaviour | Held by |
|---|---|---|
| 1 | A well-known image comes from doze-detect's table (`recipes.rs`), with no registry; a module of the same name is not chosen. Other module knowledge comes only from what modules declare (`meta.yaml` through doze-fetch: label, port, default version, category, `detect`); the signed index's newest engine stands in for a missing default version | `add_init.rs` (a registry that declares the engines too), `every_known_image_is_added_as_a_container_without_the_registry` |
| 2 | `add <what>` writes the block beside what is there (comments, order kept: doze-hcl's editor), a free name (`db2`) when taken, `stack = "<folder>"` and a blank line first in a new file; the result must read as a config or nothing is written (exit 1) | `add_init.rs`, transcripts `add`, `add-fresh`, `doze-hcl/tests/edit_sequence.rs` |
| 3 | `add <image>` (a name with `/`, `:` or `@`, or any with `--as container`) writes a container; a name nothing knows is a service with a download to fill in; `--as installed` runs a known program from the PATH and is refused when it can't; `--as` on a module is refused (exit 1) | `add_init.rs`, transcripts `add`, `add-offline` |
| 4 | `add` prints the block as built, the wiring line (`DATABASE_URL = container.db.url`), `✓ added to doze.hcl — doze lint · doze up` or `(dry run: nothing written)`; a usual port that is taken becomes the next free `host_port` | transcripts `add`, `add-ports`, `add-ports-names` |
| 5 | Better than Go: a name one letter from a module or image doze knows is "did you mean" (exit 4), not a silent service; a taken service name's block takes the free name (Go labelled it with the taken one); the registry unreachable with no copy is exit 10 with the way out (`--as`) | transcripts `add`, `add-offline` |
| 6 | `init` reads go.mod (block and one-line `require`: F6), Go main packages (imports, variables, a port literal), package.json, requirements files, pyproject.toml, Cargo.toml, a compose file (aliases and merge keys followed, never copied out), a Makefile, `.env`; each block says why. A Compose file it cannot read is named, and volumes that start empty are said once | `projects.rs`, transcripts `init`, `init-compose`, `init-not-yaml` |
| 7 | `init` never invents: nothing found writes a commented starter (Go wrote postgres); `--wizard` has no default pick; no module's declaration to be had (offline, nothing cached) is exit 11 with the reason | transcripts `init-empty`, `init-offline` |
| 8 | `init` asks before writing on a terminal (Enter is yes), not under `-y` or a pipe; `--dry-run` prints the file; an existing doze.hcl needs `--force` (exit 1) | transcript `init` |
| 9 | `modules upgrade [module…]`: the modules doze.hcl declares (its shape, offline) or the ones named, resolved again, the build downloaded and verified, pinned through doze-fetch's locked writer keyed by doze.lock's canonical path; Go's table and closing lines | transcripts `modules-upgrade`, `modules-upgrade-offline`, doze-fetch `one_file_reached_two_ways_keeps_both_pins` |
| 10 | `modules upgrade --check` exits 1 when a pin would move; `--dry-run` is the plan (pin from and to); neither writes doze.lock; an undeclared name is exit 4 with did-you-mean; a failure carries Go's words (`no release of postgres supports postgres 17; …`) | transcript `modules-upgrade` |
| 11 | `bug` writes a report in the doze home (version, platform, install; the stack's shape with no values; doze.lock's pins; the daemon log's last 40 lines) and says where; nothing is sent | `tests/bug.rs`, transcript `bug` |
| 12 | `open [dir\|doze://…] [--show]` hands the command to the app (`$DOZE_APP_BUNDLE`, Doze.app in the Applications folders, `doze-app` on the PATH), the folder made absolute; no app is exit 10; over SSH (or Linux without a display) it prints the status table, as Go; `--show` names a declared service or says the nearest | transcripts `open`, `open-no-app`, `open-ssh` |
| 13 | Bare `doze`: the app on a terminal with a display, the status table over SSH or when piped (O2) | transcript `open-ssh` |
| 14 | `update`: the newest doze from the signed release file through doze's one HTTP client; Homebrew runs `brew upgrade doze`; the app and a download get their exact way (exit 1); with a stack running the daemon hand-over is said as pending (D1) and exits 11, and `--dry-run` shows it as pending | transcripts `update`, `update-dry-run`, `update-handover` |
| 15 | Every error ends with a `fix:` line (a group of config diagnostics: one, after the group) | `tests/fixes.rs` over every transcript |
| 16 | Every new command's help ends with examples, each a line doze accepts | `tests/help_examples.rs` |

**Pending until the Rust daemon (core plan D1):** `up`, `down`, `env`, `url`, `run`, `connect`, `sync`, `migrate`,
`lint`'s module pass, `open --console`, and `update`'s hand-over. Each says what it waits for (DZ0001, exit 1, or 11 for
the hand-over).

**Reviewed differences from Go** (each in the test that holds it): `add`'s wiring line comes from the variables a module
declares (url first) rather than Go's per-engine table (kvrocks declares none, so it has none); init's module blocks
come in the modules' name order, and a module found in go.mod says "go.mod requires"; several migration targets make one
`after` list (Go wrote one `after` line per target, which does not read); `${` and `%{` in a written run line are escaped.

## Independent audit (2026-11-14)

A fresh agent audited the slice: 12 confirmed findings, 6 suspicions. Fixed, each with a test:

1. `add -c <folder>` wrote a second `stack` and a duplicate name into a folder project: a folder `-c` is now refused
   for `add` and `init` (transcript `add-refused`).
2. `-c ../doze.hcl` named the stack and a root app `""`: the folder's name is taken after `..` and links are resolved
   (`the_stack_is_named_after_the_real_folder`).
3. `--json init` on a terminal printed the table and the question before the envelope: never asked under `--json`
   (transcript `init-tty`).
4. `init` on a terminal with nothing found wrote the starter without asking: it asks the wizard's questions, as Go
   (transcript `init-tty-empty`).
5. `update` claimed the registry's version after `brew upgrade doze`: it now says brew finished and that `doze version`
   tells what is installed (brew exits 0 when its formula is behind).
6. Detection: a non-UTF-8 byte hid a Makefile or source (now read lossily, as Go reads bytes:
   `a_latin1_makefile_is_read`); folders that are links are not followed (Go's `DirEntry.IsDir`).
7. A symlinked doze.lock had two lock keys and was replaced by a file: the lock is keyed by, and written through,
   the real file.
8. A block name that is not an identifier was written (`9lives`, `x.y`): refused with a fix.
9. `modules upgrade` dropped a declared type it could not name silently: it is a failed row.
10. The wizard's "validate" claimed a lint it did not run: the file is read and its blocks counted.
12. The oracle tests compared too loosely: only module blocks may move in `init`, and only the wiring line (and its
    blank line) is set aside in `add`.

Kept as reviewed differences: a compose merge key (`<<: *base`) is not followed, since aliases are never expanded and so
an alias bomb costs nothing; Go followed it (11, inherited from Go): a compose service with no usable port gets
`-p $HOST:$PORT:0`. Suspicions noted, not changed:
- `bug` copies the daemon log's tail as it is, so the report asks to be read before it is attached.
- A `__fetch` child can write back an older pin of the same module, but only when racing an upgrade.
- `modules upgrade` holds the lock during its download.
- `open` passes no `--window`, because the Rust app has no such flag.
- `file://C:/` on Windows is not decoded.
- curl buffers a body up to the limit.
