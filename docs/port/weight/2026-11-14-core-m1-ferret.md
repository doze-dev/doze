## Core M1: the ferret module, and the OP_MSG client (D6), measured 2026-11-14, release, darwin/arm64

**D6, the client converge talks to FerretDB with.** Three small programs, each sending one command over a unix socket
and reading the reply (opt "s", fat LTO, stripped, current-thread tokio and serde_json in all three, as a module has
them): a hand-written BSON document and OP_MSG frame, 353,840 B and 12 packages; the same frame with the `bson` crate
(2.x) for the documents and the JSON seed conversion, 801,120 B (+447 KB) and 54 packages; the official `mongodb` driver
(3.x, rustls, its smallest feature set), 2,790,000 B (+2.4 MB) and 144 packages. The module writes its own: BSON is
seven element types to write and a length rule to step over the rest, about 400 lines with tests, fuzzed
(`fuzz_bson`, `fuzz_reply`). The plan named the `bson` crate; the measurement made it a module's half again for no
behaviour the module uses.

`doze-module-ferret` **1,006,976 B**, 49 packages (mariadb 922,288 B and 44 on the same build): +85 KB over mariadb for
the BSON, the OP_MSG client and serde_json, which reads the seed files. Under the 1 MiB (1,048,576 B) line a module of
this kind has until the modules plan sets per-module lines.
