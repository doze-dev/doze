## Lint checks module arguments (2026-12-19, branch `hcl-lint-modules`), release-doze

`doze lint` checks each module block against the module's cached description (arguments, types, required ones,
labels) with file, line and column, offline and writing nothing; the daemon makes the same check at up and reload;
`doze add` gives a new block a port no other block has. No package is added.

| | before | with this branch | change |
|---|---|---|---|
| x86_64 Linux, CI `weight-doze`, against main without the two branches below it | 10,602,352 B (#379, run 49302407592) | 10,632,544 B (#383, without `doze add`'s change) | +30,192 B |
| expected on top of #382 and #384 | about 10,612,544 B | about 10,646,000 B | about +33,000 B |
| packages | 225 / 240 | 225 / 240 | 0 |

The growth is the argument checker (`doze-config/src/module_args.rs`), the reading of the module description
(`doze-fetch/src/registry/meta_schema.rs`) and lint's new messages. The line moves from 10,618,000 B to 10,651,000 B.
