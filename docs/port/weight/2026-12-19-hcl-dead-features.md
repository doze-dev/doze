## Arguments of doze.hcl that did nothing (2026-12-19, branch `hcl-dead-features`), release-doze

`defaults.log_runs` and `log_size` are applied, containers take `defaults.env` and `ready_timeout`, and
`doze output` prints a stack's `output` blocks, with sensitive values hidden. No package is added.

| | before | with this branch | change |
|---|---|---|---|
| x86_64 Linux, CI `weight-doze`, against main without the path model | 10,602,352 B (#379, run 49302407592) | 10,609,456 B (#384) | +7,104 B |
| expected on top of the path model (#382) | 10,605,440 B | about 10,612,544 B | about +7,104 B |
| packages | 225 / 240 | 225 / 240 | 0 |

The line moves from 10,611,000 B to 10,618,000 B: the expected figure plus about 5,500 B.
