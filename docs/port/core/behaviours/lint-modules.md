# `doze lint` and the arguments of a module block (behaviour note)

A module block's own arguments (`max_connections`, a `role` block) are the module's, so the file alone cannot say
whether they are right. They used to be caught when the module first woke, as a path with no file or line
(`role[0].connection_limit`). Now they are caught where they are written, with the module's schema in hand.

| # | Behaviour | Held by |
|---|---|---|
| 1 | doze-config checks a module block against `Modules::arguments(type, version)` when the catalog gives one: an argument or block the module does not take (with the nearest name it does), a value of the wrong type, a required argument left out, a label where the block takes none or none where it takes one. Each is positioned at the argument (the value, for a type). No schema, no check. What modules read anyway is not refused: numbers and bools in a map of strings, a label written as an argument, blocks written as a list of objects | `doze-config/tests/module_arguments.rs` |
| 2 | In the shape pass a value read from another block's attributes is a stand-in there and is never typed; blocks inside a block are never called unknown (the documentation does not list them) | `module_arguments.rs` |
| 3 | `since` and `until` (engine versions) are not read by the core; the module enforces them | |
| 4 | The daemon's catalog answers from the module's manifest, so `up` and a reload stop at the mistake with its position, not at the first wake | `doze-module/tests/daemon_catalog.rs` |
| 5 | `doze lint` answers from the module's documentation (`meta.yaml`) already on this machine, read without the network, a module process or a write: no fetch, no refresh, no doze.lock. The documentation describes the registry's newest release; when doze.lock pins a release the cached index does not list, the documentation is older than the pin and is not used | transcripts `lint-modules`, `lint`; `doze-cli/tests/lint_offline.rs` |
| 6 | A module type with no usable documentation is listed in one line, with `doze modules docs <module>` as what keeps it; lint still exits 0 | transcript `lint` |
| 7 | `doze lint --modules` is the old second pass: it runs the modules (the stack's daemon, or `doze __daemon --lint`), may download and pin them, and exits 11 when a build could not be had. `--offline` is gone: offline is what a plain lint is | `doze-module/tests/cli_migrate_lint.rs`, transcript `lint` |

| 8 | Fetching or first using a module keeps its documentation: the daemon's download child, warm cache or cold, starts a detached `__refresh` after it has answered when this machine has no documentation, or an index that does not list the release that runs; `modules upgrade` does the same. Nothing waits for it and its failure says nothing. `modules docs` asks the registry again when its copy does not list doze.lock's pin | `doze-fetch/src/child_tests.rs`, transcript `modules-docs-stale` |
| 9 | A plain lint still refuses what the whole stack gets wrong: two blocks on one port (`listen`, `port`, else the documented default), a version the pinned release (from doze.lock), or with no pin no release in the cached index, does not serve, a missing `version` where it has engine majors, and a certificate file that is not there | transcript `lint-modules` |

Not known without running a module, so only `doze lint --modules` and the daemon say it: the extra ports a module opens
(a console, a schema registry) and a module's own judgement of a block's values.

A cached index can be older than the registry: with no pin, an engine major released since is refused until the index
is refreshed (`doze lint --modules` asks the registry).

Not done here: `doze up` in the CLI does not read the cached documentation (a stale copy could refuse a file the pinned
module accepts); the daemon's check, from the manifest, is the one that stops `up`.
