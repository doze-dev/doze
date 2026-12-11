# Weight

At the repository split (2026-12), kafka's and aws's measurements and their history moved to doze-dev/doze-broker and
doze-dev/doze-cloud (docs/port/weight.md in each). The sections about kafka alone or aws alone were taken out of this
file; the sections that mix them with each other or with the core stay. This file's history before the split is in git.

Weight is a feature. Numbers may only rise with a written reason below. They are measured on
darwin/arm64 with `cargo build --release` and compared with the Go build.

| | Go doze-kafka (4081fa6) | Rust (Phase 3, f7fcf18 and after) |
|---|---|---|
| Binary (release, stripped) | 28,415,122 B | 3,386,544 B (3,099,968 B before classic groups) |
| Crates / modules linked | 422 Go modules | 106 unique packages in `cargo tree` (7 ours; many are macro and build-time only; `rlimit` and `getrandom` added since Phase 3) |
| Idle RSS, empty broker | 26.8 MB, 12 threads | 4.4 MB, 3 threads |
| Ready, fresh data directory | 25 ms | 55 ms (the first start makes and flushes the metadata database) |
| Restart with 3,000 partitions | 33 ms, 25 MB | 32 ms, 4.3 MB |
| 300 topics x 10 partitions: create | 4.8 s | 2.7 s (both are flush-bound) |
| ... then ListOffsets for all 3,000 | 174 ms | 58 ms |
| ... resident, descriptors | 33.6 MB, 17 | 7.7 MB, 16 |
| 200k x 1000 B random records, 3 partitions, acks=1, produce / consume | 1.26M / 1.88M records/s | 1.81M / 2.07M records/s |
| same, acks=all (flush per group) | 130k records/s | 176k records/s |
| Resident after that load | 47 MB | 23 MB with the frame pool (200 MB before it; see below) |

Measured 2026-11-08 on an M5 Max, darwin/arm64, release builds, the broker and a franz-go client on loopback (so the
client shares the machine and the rates are a comparison, not a benchmark). Scripts were throwaway; the method is in
the PLAN log. Rust: `--worker-threads 2` (the default), `--max-open-partitions 512` (the default).

**Resident memory after a heavy produce, and the frame pool (2026-11-09).** Before the pool, producing 200 MB in
requests of about 1 MiB left the Rust broker at 200 MB resident on macOS and then it stopped growing. `vmmap` showed
freed memory the allocator keeps ("Malloc Large (empty)"); the live heap was 253 KB. Each request was read into a
buffer of its own and macOS's allocator caches freed large blocks instead of returning them. Linux (glibc) returned them
at once: 43 MB.

What was tried, on the same 200k x 1000 B load:

| | macOS after load | Linux after load | Cost |
|---|---|---|---|
| system allocator, no pool | 200 MB | 43 MB | none |
| jemalloc / mimalloc as `#[global_allocator]` | 43 MB | not needed | a C dependency, a build step |
| **pool of kept frame buffers (kafka-server/src/pool.rs)** | **22 to 24 MB** (acks=1 and acks=all) | 38 MB (peak 48) | 119 lines, no dependency, no unsafe |

Throughput is unchanged (acks=1 1.66M to 1.83M records/s against 1.62M to 1.72M; acks=all 172k either way). The pool
is the `Bytes::from_owner` shape: a frame of 64 KiB to 16 MiB is read straight into a `Vec` taken from a shelf for its
size class (powers of two), travels as `Bytes`, and goes back to the shelf when the last copy is dropped. The shelves
hold at most 16 buffers per class and 64 MiB in all, so the broker's worst resident cost is that plus what is in flight.
Frames over 16 MiB are read in chunks as before, so a peer's claimed length is not allocated before it sends the bytes.
No published crate fit: zeropool's buffer borrows its pool and cannot be `'static` (needed for `from_owner`), and
buffer-pool pulls in a heavy dependency (survey in the PLAN log).

What the numbers are not: a durability comparison. The Rust broker flushes metadata once per commit; the Go broker's
metadata store flushes twice. Both flush partitions per group of acks=all producers.

## Phase 9, slice 9a (the console in the default build), measured 2026-11-12, release

The owner decided (D1, 2026-11-12) that the console is in the default build and that the size gate rises by about 1 MB with headroom. The measured cost is larger
than the estimate in `phase9.md` (0.8 to 0.95 MB on Linux), so the gate rises by more than the owner's 1 MB, and the reason is here.

| Build | darwin arm64 (this Mac) | Linux aarch64 glibc (the `doze-ubuntu` Lima VM, native build) |
|---|---|---|
| lean (`--no-default-features`, what Phase 8 closed on) | 4,301,232 B, 122 packages, idle 5,008 KB | 4,660,632 B, 122 packages, idle 5,236 KB, 3 threads |
| default (the console) | 5,521,456 B, 150 packages, idle 5,936 KB (7,184 KB after two page loads) | 5,971,376 B, 150 packages, idle 6,532 KB, 3 threads |
| the console's step | +1,220,224 B (+28%), +28 packages | +1,310,744 B (+28%), +28 packages |

Where the megabyte goes is only partly measured: the embedded assets (CSS, two fonts, the script) are about 140 KB (the agent's count); the HTTP stack was measured by the research at +309 KB and 25 packages (darwin); the rest, about 0.7 MB, is the pages' markup built in code, the backend, the probe, the stream and `ConsoleView`, and was not split further (a `cargo bloat` pass is a task for the first slice that adds a lot of pages). The estimate had the pages and recorder as 100 to 200 KB and 80 KB; the pages are larger than that, and nine more slices of pages follow.

There is no x86_64 machine here and no CI has run, so the ubuntu x86_64 figure is an **estimate from two measurements that agree**: the darwin figure times the
ratio measured at the close of Phase 7 (4,899,328 B on ubuntu x86_64 over 4,029,504 B on darwin, 1.216) gives 6.71 MB for the default build and 5.23 MB for the lean
one; the Linux VM figure times about 1.12 (x86_64 code against aarch64: the lean build gives 4.66 x 1.12 = 5.22 MB, which agrees with the first) gives 6.69 MB. So the
Phase 8 close, which was thought to be at the edge of the old 5.15 MB gate, was already over it by these numbers (5.23 MB); that gate was never exercised.

**Limits set in `ci.yml`** (the measured estimate plus about 5%; the first CI run replaces the estimate with a measurement and this paragraph is then rewritten):

| Job | Binary | Packages | Idle RSS |
|---|---|---|---|
| `weight` (default, with the console) | **9 MB** (was 5.15; see below) | **154** (was 126) | 8 MB (unchanged; 6.5 MB measured in the VM) |
| `weight-lean` (new; `--no-default-features`, and the console must not appear in its tree) | 5.5 MB | 126 | 8 MB |
| `weight-tls` (default plus `tls`) | 10 MB (was 6.1; see below) | 165 (was 137) | 8 MB |

So the rise is about **+1.55 MB on the default gate** (5.15 to 7.1 MB, of which about 0.08 MB is the old gate having been under the Phase 8 close and 1.3 to 1.5 MB is
the console), not the 1 MB the owner allowed; the owner is told. If that is too much, the levers are: drop the two fonts for a system stack (-100 KB, D12: the pixel
check then differs everywhere), compile the page code smaller (`opt-level = "s"` for `kafka-console` only: not measured), or split a slice. The idle memory limit
holds with room (6.5 MB with the console on Linux, 7.2 MB on macOS after two page loads).

**The owner's decision on the size (2026-11-12, after the numbers above):** 1.55 MB is fine, "even 2 MB is fine", and "anything less than 10 MB is fine". So the limits above were raised before any CI run: the default build to **9 MB** (the estimate of 6.7 MB plus 2 MB, 2.3 MB of room for the eight slices of pages still to come) and the TLS build to **10 MB**, the owner's ceiling. The lean build (5.5 MB), the package limits (154, 126, 165) and the idle memory limit (8 MB) are unchanged: the owner spoke about size, not about packages or memory. The rule stands: a slice that moves a number writes the reason here, and the 9 MB is for the pages, not for a dependency that could be avoided. The first CI run still replaces the estimate with a measurement.

**After A1, the shared kit extracted (2026-11-12, darwin/arm64, release, branch `aws`):** binary 4,030,448 B (+944 B over the Phase 7
close above), 112 lines in the CI count (107 plus `doze-fs`, `doze-store` and `doze-runtime`, and two `(*)` repeat lines for `redb` and
`postcard`, which the `sort -u` count includes; the real new packages are our three), idle RSS 4,816 to 4,880 KB over three runs (4,816 at
Phase 7). Under the CI limits (115, 5.15 MB, 8 MB). Kafka now links `doze-store` and the lock from `doze-runtime`; it does not link
`Lazy` or `Expiring`. `cargo xtask weight` now measures this.

**The model layer (2026-11-12, A2, darwin/arm64, release, thin LTO):** a binary that links all 18 generated models and the JSON decoder and uses each (`cargo build --release -p aws-modelcheck --example everything`) is 1,186,144 B (1.13 MiB); an empty Rust binary of the same settings is 0.33 MiB. The ceiling for the model layer is 1.25 MiB; the whole-binary budget (PLAN.md "Targets") is re-based at A5.

**doze-aws, first measurement (2026-11-12, darwin/arm64, release, thin LTO):** the binary with the gateway, the wire layer, SigV4, the JSON protocol and SQS is 1,713,536 B (1.63 MiB), 104 lines in the CI package count, idle 3,056 KB resident on one thread. The Go edition: about 22 to 24 MB stripped and 31.4 MB idle. S6 predicted idle under 6 MiB. The Linux limits (2.6 MB, 110, 6 MB) are macOS times the 1.45 the Kafka binary shows between the two, plus 5%, and are re-based from the first Linux CI run.

**doze-aws with all of SQS (2026-11-12, darwin/arm64, release, thin LTO):** 1,914,240 B (1.83 MiB), 109 lines in the CI package count, idle 3,072 KB. Over the tracer bullet: +200 KB, mostly `serde_json` for the policy documents, which the IAM evaluator needs too.

**doze-aws with SQS on disk (2026-11-12, darwin/arm64, release, thin LTO): 2,687,088 B (2.56 MiB), 118 packages, idle 3,120 KB.** Before SQS kept its state on disk the binary was 1,914,240 B and 109 packages, so the database costs 0.74 MiB and 9 packages (`redb` is 507 KiB of the text; `serde_derive` and its macro crates are most of the packages and are not in the binary). Every service after SQS shares this cost, which is why it is paid once here and not per service. The Linux limits became 3,700,000 B and 120 packages (macOS size times 1.3 plus 5%, re-based from the first Linux run); the idle limit stays 6 MiB, and the idle figure did not move (3.0 to 3.1 MB). The idle reap (`--idle-secs`, 300 by default) closes the database after five quiet minutes; resident memory did not fall in a short test because the allocator keeps its pages, and 4.7 MB busy is the whole process.

**doze-aws with SQS and SSM Parameter Store (2026-11-12, darwin/arm64, release, thin LTO): 3,086,160 B (2.94 MiB), 139 packages, idle 3,232 KB.** Over SQS alone (2,687,088 B, 118 packages): +399 KB and +21 packages. The packages are AES-GCM and the RustCrypto trait crates under it (`SecureString` is sealed with AES-256-GCM; KMS needs the same set, so it is paid once), `regex-lite` (`AllowedPattern`; the model validation already used it, but only in the generated crates that were linked) and the SSM model's packed tables (SSM has 146 operations; the refused fleet half is in the tables because the gateway needs them to route and to name the operation it refuses). The 399 KB was not split between those three. The Linux limits became 4,250,000 B and 142 packages (macOS size times 1.3 plus 5%); idle stays 6 MiB (3,232 KB measured). The idle limit is unaffected: the parameter store opens nothing until its first request.

**doze-aws with Secrets Manager too (2026-11-12, darwin/arm64, release, thin LTO): 3,320,864 B (3.17 MiB), 143 packages, idle 3,152 KB.** Over SSM: +234 KB and +4 packages (`aws-secrets`, `aws-seal`, the model crate, and the lines `sort -u` counts twice). It adds no dependency of its own: sealing is the AES-GCM already paid for in SSM. The Linux limits became 4,550,000 B and 147 packages (macOS size times 1.3 plus 5%).

**doze-aws with KMS too (2026-11-12, darwin/arm64, release, thin LTO): 3,858,704 B (3.68 MiB), 183 packages, idle about 3.2 MB.** Over Secrets Manager: +538 KB and +40 packages. The packages are the RustCrypto elliptic-curve stack for ECDSA on four curves (`p256`, `p384`, `p521`, `k256`, with `elliptic-curve`, `ecdsa`, `primeorder`, `primefield`, `crypto-bigint`-class crates under them), `ed25519-dalek`, `hmac`, and the KMS model's tables. The 538 KB was not split between those. **Not yet in it: RSA** (`rsa` is a release candidate and big, and RSA key specs are refused by name until it is added and measured). The Linux limits became 5,300,000 B and 188 packages (macOS size times 1.3 plus 5%). The whole of A6 so far (SSM, Secrets Manager, KMS) takes the binary from 2.69 MB (SQS alone) to 3.86 MB.

**KMS grants and data key pairs (2026-11-12): 3,910,144 B (+51 KB), 183 packages (none added).** The Linux byte limit became 5,400,000 B (macOS size times 1.3 plus 5%).

**After merging `aws` into `main` (2026-11-12, darwin/arm64, release):** doze-kafka default build 5,522,560 B, 155 lines in the package count, idle 6,192 KB. The main branch's own limit was 154 (150 for the console build plus 4); the shared kit from A1 (`doze-fs`, `doze-store`, `doze-runtime`, and the lines `sort -u` counts twice for `redb` and `postcard`) is the one line over. The package limit became 159 (the measured 155 plus 4); the byte limit stays the owner's 9 MB ceiling. The lean and TLS CI jobs keep their inline limits and were not re-measured here.

**KMS RSA keys and key import (2026-11-12, darwin/arm64, release, thin LTO): 4,378,880 B (4.18 MiB), 192 packages, idle 3.3 MB.** Over grants and key pairs (3,910,144 B, 183): +469 KB and +9 packages (`rsa` 0.10.0-rc.22 and the `crypto-bigint` stack it uses, `sha1`, `aes-kw`, `getrandom`'s system RNG adapter). Linux limits 6,000,000 B and 197 packages (macOS size times 1.3 plus 5%). All of A6 together: SQS alone was 2.69 MB; SQS, SSM, Secrets Manager and KMS with RSA and import are 4.38 MB.

**doze-aws with the peer bus and KMS-backed sealing (2026-11-12, darwin/arm64, release, thin LTO): 4,447,712 B (4.24 MiB), 194 packages, idle 3.3 MB.** Over RSA and import (4,378,880 B, 192): +69 KB and +2 packages (`aws-peers`, and base64 in `aws-core`); SSM and Secrets Manager lost their own sealing key and took `aws-peers` instead. Linux limits 6,100,000 B and 199 packages. `ring` is a dev-dependency of `aws-kms` only (the cross-check tests) and is not in the binary.
**Phase 9, slice 9i (DescribeCluster and client telemetry, 2026-11-12, darwin/arm64, release, thin LTO):** the default build is 6,127,920 B against 6,111,040 B for the same tree without the slice (measured side by side, `git checkout` of the commit before it): **+16,880 B (+0.28%)**, 155 lines in the package count both ways (`crc32c` was already in the tree through `kafka-wire`; `kafka-broker` now names it), idle RSS 6,112 to 6,144 KB over three runs against 6,112 to 6,176 KB (3 threads both): no change within noise, as the store allocates nothing until a client first asks. The 9b figures quoted in the slice briefs (5,773,712 B and 5,841,520 B) are of the two branches before they were merged; the merged tree at the start of 9i was already 6,111,040 B. The step is the three handlers, the gate, and the bounded-inflation reader that already existed for Produce (`inflates_within` adds a loop over it).
**Phase 9, slice 9h (Settings and Access, 2026-11-12, darwin/arm64, release, thin LTO):** the default build is 6,965,712 B against 6,681,184 B for the tree it was cut from (main at f991059d, built side by side in a second worktree): **+284,528 B (+4.3%)**, 156 lines in the package count both ways (no dependency added), idle RSS 6,256 to 6,448 KB over three runs against 6,080 to 6,192 KB (3 threads both): about +0.2 MB, the pages' own text and tables being touched at start. The step is eight boards (two pages of many sections and three dialogs), their view-models, `ConsoleView::{access, intervals, data_size}`, the flags table made from clap's own list in the binary (38 flags with their groups), the ACL words and a second set of fixtures behind the `examples` feature (not in the release build). Weight on the Settings page itself is read where the platform lets the process read it (Linux for resident memory); the limits it names (9 MB, 8 MB) are the ones above, held by a test.

**Phase 9, integration of 9g and 9h with main (p9x, 2026-11-13, darwin/arm64, release, thin LTO):** the default build is 7,755,392 B (`cargo xtask weight`: 157 packages, idle 6,736 KB), against 6,983,504 B for main at 0b10acdb (before 9f, the UX pages and these two): **+771,888 B (+11%)** for 15 boards (Log, Producers and its transaction pages, Settings, Access), the survey and producers view in `kafka-broker`, the flags table in the binary, the wire dock and the recorder's names under the Log and Producers pages, and the three Settings sentences (9f and the UX pass are in the number too, so the step of this slice alone is smaller; it was not measured apart). No dependency was added (157 lines in the package count, as 9h alone). The owner's rule of 2026-11-13: weight is not a constraint for a couple of MB.

**UX foundation: the client stack (2026-11-12, darwin/arm64, release, thin LTO):** the default build is 7,198,672 B against 6,983,504 B before the pass: **+215,168 B**, 157 lines in the package count (no package added: htmx, idiomorph and Alpine are files of `assets/`, embedded with `include_bytes!`). The step is the asset bytes: the vendored script is 151,125 B (htmx 52,182, idiomorph 11,037, Alpine CSP 72,242, anchor 15,664), our two scripts are about 40 KB (`console.js` 511 lines, `components.js` 355), the stylesheet grew by the components and the drawer geometry; the console's whole served asset set is about 330 KB with the fonts (it was 140 KB), and the rest of the step is the `ui/components`, the region layer and the gallery-free page code. The gate is 9 MB and the owner's ceiling 10 MB; the owner lifted the 150 KB script budget the same day ("let's not cheap out for a couple of MBs"), so nothing here was trimmed for bytes except what had a quality reason (client-stack.md). Idle RSS was not re-measured (the assets are served from the binary's read-only data and not touched until requested).

## Phase 9, weight pass (2026-11-13), release, darwin/arm64 and the Linux aarch64 VM

**Why.** The default build had grown to 8,055,312 B on darwin (4.30 MB at the Phase 8 close, 5.5 then 7.2 MB with the console). By the two ratios used before
that is 9.8 MB (darwin times 1.216) or 9.6 MB (the VM times 1.12) on ubuntu x86_64, over the 9 MB gate and near the owner's ceiling of 10 MB. The pass found the waste
and took the free wins; no feature, font, board or library was dropped, and the security headers are as they were.

**Before and after** (same machine, `cargo build --release -p doze-kafka`, `-j 3`; the VM is `doze-ubuntu`, native aarch64 glibc build from a `git archive` of each tree):

| Build | darwin before | darwin after | VM before | VM after | Packages (VM) | Idle RSS (VM) |
|---|---|---|---|---|---|---|
| default (console) | 8,055,312 B | **5,797,328 B** (-2,257,984, -28%) | 8,592,928 B | **6,626,840 B** (-1,966,088, -23%) | 157 to 158 (the `flate2` line, see below) | 7,712 to 7,104 KB |
| lean (`--no-default-features`) | not taken | 3,917,008 B | 4,726,200 B | 4,398,512 B (-327,688) | 127 both | 5,440 to 5,236 KB |
| `tls` (default plus) | not taken | 6,592,016 B (+794,688 over default; 838,928 at 8e) | not taken | not taken | 169 on darwin (+11) | not taken |

**Estimate for ubuntu x86_64** (no machine here; both ratios as before): default 5,797,328 x 1.216 = **7.05 MB**, and 6,626,840 x 1.12 = **7.42 MB**; before the pass 9.80 and 9.62 MB.
Lean: 3,917,008 x 1.216 = 4.76 MB and 4,398,512 x 1.12 = 4.93 MB. `tls`: the default plus 0.9 MB (ring's x86_64 code, as in 8e) = 8.3 MB.

**Where the bytes were** (`cargo bloat --release --crates`, the build before the pass, `.text` 6.3 MiB of a 9.3 MiB unstripped file): `kafka_console` 1.5 MiB (23%), `std` 1.2 MiB (20%), `kafka_broker` 850 KiB,
`redb` 566 KiB, `axum` 287 KiB, `tokio` 217 KiB, `clap_builder` 192 KiB, `kafka_wire` 189 KiB, `regex_syntax` 122 KiB and `regex_automata` 90 KiB (the log filter), `doze_kafka` 112 KiB, `kafka_meta` 111 KiB,
`kafka_protocol` 103 KiB, `ruzstd` 82 KiB, `tracing_subscriber` 79 KiB, `hyper` 66 KiB. Outside `.text`: `__const` 826 KB, of which the embedded assets were 403 KB (the stylesheet 75, our scripts 86, vendored scripts 151, three fonts 91, the favicon).
After the pass: `kafka_console` 892 KiB, `std` 790 KiB, `kafka_broker` 687 KiB, `redb` 465 KiB, `axum` 189 KiB. The console's functions are about 940 of them, none above 30 KB (`settings_page` is the largest): the cost is spread, not one waste.
Checked and clean: no fixture or larder symbol is in the release binary (`nm`: none; everything under `cfg(any(test, feature = "examples"))` is out); `cargo tree -d` shows only build-time duplicates (`syn` 2 and 3 for the proc macros);
no dependency feature is on without a user (`serde_json` and `tracing-serde` are the `--log-format json` flag, `regex` is `EnvFilter`). `cargo llvm-lines` found no monomorphization hot spot (nothing above 0.3% of the lines).
`--gc-sections` is rustc's default on Linux and `-dead_strip` on macOS; unreferenced functions, derived `Debug` impls included, are removed by LTO, so a `Debug` gate would save nothing measurable and the workspace lint `missing_debug_implementations` asks for them anyway.

**The steps, darwin, each measured on its own** (the VM was built for the base and the final tree only):

| Step | Binary | Delta | Kept |
|---|---|---|---|
| base (main at f14d65ac: thin LTO, opt-level 3 everywhere) | 8,055,312 B | | |
| `lto = "fat"` alone | 7,521,232 B | -534,080 | yes |
| thin LTO plus `kafka-console` at opt-level "z" | 7,831,696 B | -223,616 | (shown for comparison) |
| fat LTO plus `kafka-console` at "z" | 6,241,072 B | -1,280,160 more | yes |
| ... plus the cold crates at "z": axum, axum-core, hyper, hyper-util, http, httparse, tower, matchit, clap, clap_builder, clap_lex, tracing-subscriber, regex-automata, regex-syntax | 6,011,920 B | -229,152 | yes |
| text assets embedded as gzip (`tools/assets-compress.ts`; 311 KB of text is 96 KB) | **5,797,328 B** | -214,592 | yes |

Settings tried and not kept: `kafka-console` at "s" (7,109,904 B under fat LTO, 8,575,344 B under thin: bigger than "z" by 0.9 MB and, under thin, bigger than 3), at 1 (8,998,032 B) and 2 (8,038,912 B); the `doze-kafka` crate itself at "z"
(+1.5 MB: the binary crate is where the generics of everything get instantiated; do not set it); `kafka-registry`, `serde_json`, `regex-lite`, `nu-ansi-term`, `tracing-serde` and `anyhow` at "z" (-16 KB together: not worth the lines).
The hot path stays at opt-level 3: `kafka-broker`, `kafka-wire`, `kafka-storage`, `kafka-meta`, `kafka-server`, `redb`, `tokio`, the codecs. `produce_bench` (one connection, 20,000 one-record Produce requests, in-memory broker, 7 rounds, best of the rounds) before and after:
no observer 28.9 us to 28.4 us per request, recorder installed 33.1 us to 29.1 us, recorder and a page open 29.5 us to 29.1 us (the machine was loaded both times, load 6 to 9; the figures say "no slowdown", not "faster").
`interop/run.sh` (sarama, franz-go, kafka-go, librdkafka, transactions, compaction, churn) passes on the final build.

**The assets.** The stylesheet and the nine scripts are `include_bytes!` of their `.gz` files (`assets/<name>.gz`, made by `bun tools/assets-compress.ts`, which also takes `--check`). gzip, not brotli: a browser offers `br` only over https and the
console is http on loopback (brotli at level 11 would be 11 to 13% smaller again, about 11 KB). The stylesheet is compressed with its `@asset:<font>` placeholders already replaced by the fonts' hashed names (the tool has the same FNV-1a
`fingerprint` as `assets.rs`), so nothing is rewritten or copied to the heap at start (the old code made a `Vec` copy of every asset: about 400 KB of heap, the reason idle fell too). A served file's hashed name is the fingerprint of the embedded bytes.
`static_file` answers `Content-Encoding: gzip` with those bytes to a client whose `Accept-Encoding` lists gzip (or `*`) with a quality above zero, and inflates them (flate2, which the broker links already) for any other, with its own ETag
(`"name.identity"`) and `Vary: Accept-Encoding`. Fonts (woff2) and the favicon are untouched. Tests: every `.gz` must inflate to exactly its source (so a stale one fails `cargo test -p kafka-console`, with the command to run in the message),
the manifest test maps `x.gz` to `x`, and `tests/headers.rs` covers accepted, refused (`gzip;q=0`), absent and `*`. The `shell.html` golden holds the hashed names and was regenerated (`DOZE_UPDATE_DESIGN=1`). After a change to a script or to the stylesheet:
`DOZE_UPDATE_DESIGN=1 cargo test -p kafka-console` (the stylesheet join), then `bun tools/assets-compress.ts`. The vendored scripts are the official minified builds (`dist/htmx.min.js`, `dist/idiomorph-ext.min.js`, `@alpinejs/csp` and `anchor` `dist/cdn.min.js`).
The CSS has 14 class selectors that nothing in `src/` or the scripts names (`tgl chk spark toast toast-wrap dbar d-compute d-observe d-infra svc-card tlmap lane recv address-row`): under gzip that is under 1 KB, and the files are the kit's, shared with boards the pixel gate reads, so they were left.

**The package count.** 158 lines on both darwin and the VM against 157 before: `kafka-console` now names `flate2` itself (it was a dev-dependency), which makes one more `(*)` repeat line in `cargo tree`; no package was added.
The `weight-lean` job's 126 was already one under the real count (127 in the VM, before and after) and is now 130; `weight-tls` was 165 for a default of 150 and is now 173 (158 + 11 + 4).

**The limits chosen** (the larger estimate plus about 5%, in `xtask/weight-limits.txt` and `ci.yml`; the first CI run replaces the estimates with measurements):

| Job | Was | Now | Estimate (x86_64) | Reason |
|---|---|---|---|---|
| `weight` default | 9,000,000 B, 159 packages, 8,192 KB | **7,800,000 B**, 161, 8,192 KB | 7.05 to 7.42 MB | 7.42 x 1.05 = 7.79; the old limit was the 6.7 MB estimate plus the owner's 2 MB, which the build had since spent |
| `weight-lean` | 5,500,000 B, 126 | **5,200,000 B**, 130 | 4.76 to 4.93 MB | 4.93 x 1.05; the package line was one short already |
| `weight-tls` | 10,000,000 B, 165 | **8,750,000 B**, 173 | about 8.3 MB | default estimate plus 0.9 MB, plus 5% |

The owner's ceiling of 10 MB stands: the default estimate is 2.6 MB under it, the tls one 1.7 MB.

**Levers not pulled, and what each costs.** (1) `EnvFilter` to `tracing_subscriber::filter::Targets` (no `env-filter` feature, so no regex): -233,008 B on darwin (5,797,328 to 5,564,320 B) and several packages
(`matchers`, `regex-automata`, `regex-syntax`), at the price of the span and field directives of `RUST_LOG` (`target[span{field=value}]=level`, regexes on values); plain `target=level,...` lists and `--log-level` keep working. Not applied: it narrows a documented input.
**Applied 2026-11-15** (owner's approval): -216,448 B on darwin (8,001,440 to 7,784,992 B on the one build) and 184 to 180 packages; span and field directives are refused at start with exit 2. See "The log filter without regex" below.
(2) `kafka-broker` at "z": -180,288 B (5,617,040 B), but it is the request handlers of the hot path. Not applied. (3) Brotli for the assets: about -11 KB, and only over https. (4) Dropping the two JetBrains Mono weights (-43 KB) or all three fonts for a system stack (-91 KB): a visible change (D12). None is needed to meet 9.0 MB.

**A side effect in the same profile.** `[profile.release]` is the workspace's, so `doze-aws` is also built with fat LTO: 3,897,792 B (4,447,712 B when last recorded), 194 packages, 3,232 KB idle. Its limit (6,100,000 B) is not touched here; it can be lowered by whoever owns that job.

## The React console, slice R5: the classic console removed (2026-11-13, branch `react-r5`)

The server-rendered console (maud pages, the route table, htmx, idiomorph, Alpine, the kit's stylesheet, its own copy of the fonts) is gone
from the crate; the React bundle is the only page layer. `maud` and `maud_macros` (and `proc-macro2-diagnostics` under them) left the tree,
and `tower` is no longer a direct dependency of the console (it stays in the tree through axum).

| darwin arm64, fat LTO | main before R5 | R5 |
|---|---|---|
| doze-kafka binary | 6,593,728 B | **5,945,008 B** (-648,720 B) |
| packages (`cargo xtask weight`) | 160 (R4's measurement) | **155** |
| idle | | 6,800 KB |

No limit moved (7,800,000 B, 161 packages): a person lowers them, with the first CI measurement.

**doze-aws with IAM, STS, the Query protocol and policy enforcement (2026-11-12, darwin/arm64, release, thin LTO): 5,097,200 B (4.86 MiB), 198 packages, idle 3,312 KB.** Over the peer bus (4,447,712 B, 194): +649 KB and +4 packages, in two steps. IAM and STS with the Query codec (4,963,664 B) cost +516 KB: the IAM model (180 operations) and the STS model, the form and XML codec, session signing (`hmac` was already in). Then the policy evaluator, the simulator, the authorizer and the per-service request descriptions cost +133 KB and no package (`aws-iam-policy`, `aws-peers` authz, and a small `authz.rs` in each service). The Linux byte limit became 7,000,000 B (macOS size times 1.3 plus 5% is 6,957,678); the package limit stays 203 and the idle limit 6 MiB. Idle did not move because nothing opens the IAM database until a request carries a key IAM could have issued: a caller with `test` or any other key IAM did not issue is the account root and is never looked up.

**Regions kept apart (2026-11-12, darwin/arm64, release): 5,114,720 B, 198 packages, idle unchanged.** +17 KB and no package over policy enforcement (`doze_runtime::Keyed`, the region check in `aws-auth`). The limits do not move.

**doze-aws with SNS (A8) (2026-11-12, darwin/arm64, release, thin LTO): 5,550,688 B (5.29 MiB), 201 packages, idle 3,328 KB.** +436 KB and +2 packages over regions kept apart (5,114,720 B, 198; the package count by `cargo tree` was 199 before SNS, so SNS adds the two, `aws-sns` and `aws-model-sns`). `sha2`, `tracing` and `aws-iam-policy` were already linked. Idle memory did not move: the SNS actor and its tables are made on the first request in a region. The limits stand (7,000,000 B, 203 packages): two packages of room.

**doze-aws with SNS and DynamoDB (2026-11-12, darwin/arm64, release, thin LTO): 6,253,904 B (5.96 MiB), 205 packages, idle 3,488 KB.** Measured alone over regions kept apart (5,114,720 B, 198): SNS +436 KB and +2 packages; DynamoDB +737 KB and +3 packages (`aws-dynamodb`, `aws-expr`, `aws-model-dynamodb`; no new third-party crate). The Linux limits became 8,600,000 B (macOS size times 1.3 plus 5% is 8,536,000) and 209 packages (205 plus 4). This is the first stage that moves the byte limit by more than a few hundred KB: at this rate the owner's 10 MB ceiling (9 MB CI default) is reached within two or three more services, so every later stage is measured against it before it is given room.

**doze-aws with SNS, DynamoDB and S3 (2026-11-12, darwin/arm64, release, thin LTO): 6,974,576 B (6.65 MiB), 209 packages, idle 3,632 KB.** S3 alone, measured by its stage: +722 KB and +4 packages (the REST-XML codec, the streaming path in the gateway, the S3 model tables; `bytes` is the only new dependency). The Linux limits became 8,800,000 B (macOS size times 1.2 plus 5%, the ratio doze-kafka's Linux build showed; the earlier times 1.3 would give 9.5 MB) and 213 packages. **This is 88% of the owner's 10 MB ceiling on the Linux scale, with Logs, Kinesis and CloudWatch (+1.2 MB measured alone), EventBridge, Lambda, Step Functions, API Gateway and CloudFormation still to come.** A size plan is needed before the next merge, not after.

**doze-aws on its own size-optimised profile (2026-11-13, darwin/arm64): 4,660,320 B (4.44 MiB), 209 packages, idle 3,520 KB.** The same code as the SNS, DynamoDB and S3 build (6,974,576 B under `release`) built with a new `[profile.release-aws]` (`opt-level = "s"`, fat LTO), which `cargo xtask weight` now uses for doze-aws; doze-kafka keeps `release`. That is 33% smaller (`opt-level = "z"` was 3,600,768 B, 48% smaller; not chosen, because only S3 transfer and one RSA key generation were timed). Measured speed: the 1 GiB S3 upload and download took 3.3 s and 0.4 s on all three builds, and the server's memory was the same or lower (peak 7.6 MiB against 8.6 MiB); RSA_4096 key generation is dominated by random prime search (0.17 to 0.67 s across runs of the same binary). The Linux limits became 5,900,000 B (macOS size times 1.2 plus 5%) and stay 213 packages and 6,144 KB. Chosen by the owner on 2026-11-13 so that the remaining stages (Logs, Kinesis and CloudWatch measured +1.2 MB under `release`, then EventBridge, Lambda, Step Functions, API Gateway and CloudFormation) fit under the 10 MB ceiling.

**doze-aws with Logs, Kinesis and CloudWatch (2026-11-13, darwin/arm64, release-aws profile): 5,371,872 B (5.12 MiB), 220 packages, idle 3,600 KB.** Over the 4,660,320 B / 209 packages of SNS, DynamoDB and S3 on the same profile: +711 KB and +11 packages (the three models’ tables, the three services, the CBOR codec and `flate2` with its pure-Rust backend: `flate2`, `miniz_oxide`, `adler2`, `crc32fast`, `simd-adler32`). The stage measured +1.2 MB alone under the `release` profile. Nothing runs until a request; the alarm timer is one task per region with a pending deadline. The Linux limits became 6,800,000 B (macOS size times 1.2 plus 5%) and 224 packages. The package count rose from 198 to 220 in one round of four stages: it is now the number that moves fastest, and each new third-party package must be named in its stage note.

**doze-aws after the Go-parity round (2026-11-13, darwin/arm64, release-aws): 5,438,064 B (5.19 MiB), 220 packages, idle 3,632 KB.** Over the 5,371,872 B of Logs, Kinesis and CloudWatch: +66 KB and no package. IAM `GetAccountAuthorizationDetails` and `AssumeRoot`, Kinesis resharding and account settings, and S3 Object Lock and policy status together cost 66 KB. The limits stand (6,800,000 B, 224 packages).

**doze-aws with EventBridge (2026-11-13, darwin/arm64, release-aws): 5,785,936 B (5.52 MiB), 224 packages, idle 3,728 KB.** Over the 5,438,064 B / 220 packages of the Go-parity round: +348 KB and +4 packages, all first party (`aws-eventbridge`, `aws-cron`, `aws-model-eventbridge`; the tool counts one more). Nothing runs until a request; the schedule timer is one task per region with a pending deadline. The Linux limits became 7,300,000 B (macOS size times 1.2 plus 5%) and 232 packages (the old limit of 224 was met exactly). Next come Lambda (with the REST-JSON codec) and Step Functions; every new third-party package must be named in its stage note.

**doze-aws with Lambda (2026-11-13, release-aws): 6,500,256 B (6.20 MiB) on darwin/arm64, 233 packages, idle 3,920 KB; 8,206,736 B on x86_64 Linux (musl).** Over EventBridge (5,785,936 B / 224): +714 KB and +9 packages, all first party (`aws-lambda`, and the REST-JSON codec in `aws-wire`). **The first real Linux measurement:** the same commit cross-built with `cargo build --profile release-aws -p doze-aws --target x86_64-unknown-linux-musl` is 1.26 times the macOS size; the 1.2 used since the first size limits was doze-kafka’s ratio, and a stage agent’s 1.45 was an estimate. The CI job builds glibc (dynamic), which is a little smaller than musl, so the musl figure is the safe side. The Linux limits became 8,600,000 B (the musl size plus 5%) and 240 packages. That is 86% of the owner’s 10 MB ceiling and well past his 9 MB CI default, with Step Functions, API Gateway and CloudFormation still to come. The next lever is `opt-level = "z"` on the `release-aws` profile, which measured 77% of the `"s"` size on 2026-11-13 (3.60 MB against 4.66 MB at that time); it is to be taken before the limit moves again. Candidates to trim after that: the embedded Node and Ruby runtime clients and the model tables of the refused operations.

**doze-aws at `opt-level = "z"` (2026-11-13, release-aws): 4,867,344 B (4.64 MiB) on darwin/arm64, 233 packages, idle 4,400 KB; 7,481,552 B on x86_64 Linux (musl).** The same code at `"s"` was 6,500,256 B, 233 packages and 3,920 KB idle on macOS and 8,206,736 B on Linux. `"z"` took 25% off macOS and only 9% off Linux: of the Linux binary, `.text` is 5.1 MB, `.rodata` 1.0 MB, `.eh_frame` 0.8 MB (plus 0.1 MB of index), `.rela.dyn` 0.17 MB. The Linux limits are 7,900,000 B (the musl size plus 5%) and 240 packages. Cost of `"z"`: server CPU 30 to 60% higher per request (0.2 to 0.7 ms), idle memory +0.4 MB, wall time unchanged; see the PLAN entry for the benchmark. Linux is now 1.54 times the macOS size, which is the ratio to plan with.

**doze-aws with every Go service (2026-11-13, release-aws): 7,444,224 B (7.10 MiB) on darwin/arm64, 258 packages, idle 5,344 KB; 11,764,560 B on x86_64 Linux (musl), 10,561,264 B with JSONata off.** Over the "z" base (4,867,344 B / 233 on macOS, 7,481,552 B on Linux): Step Functions, API Gateway and CloudFormation together add 2.58 MB on macOS and 4.28 MB on Linux (1.66 times). The owner raised doze-aws's ceiling to 20 MB the same day; the CI line is 12,400,000 B (musl plus 5%) and 264 packages. Cross-building now needs a C compiler and an ELF archiver for the target (JSONata's `psm`): a `clang --target=x86_64-unknown-linux-musl` wrapper as `CC_x86_64_unknown_linux_musl` and `llvm-ar` as `AR_x86_64_unknown_linux_musl`.


## Limits raised to the measured values (2026-11-14, owner decision)

Main's CI had been red on the weight jobs since the React console and the doze-aws A14 to A16 merges. The owner decided on 2026-11-14 to raise
the budgets to what CI measures on the ubuntu x86_64 runners. Byte and package limits are the measurement exactly (they are the same in every
run of one commit). Idle memory is not: one sample two or three seconds after start moved by up to 870 KB between runs of the same commit
(doze-aws: 8,612 and 9,484 KB). So the method changed with this entry:

- **Idle memory is the median of three fresh starts**, each with an empty data directory, read two (`cargo xtask weight`) or three (the
  `weight-lean` and `weight-tls` jobs) seconds after the server listens. All three samples are printed.
- **An idle limit is that median plus 5%**, rounded up to the KB, for the noise that is left. Byte and package limits get no headroom.

Measured in run 43572452563 (main plus PR #7's build fixes):

| job | measured | old limit | new limit |
|---|---|---|---|
| `weight`, doze-kafka binary | 8,174,048 B | 7,800,000 B | **8,174,048 B** |
| `weight`, doze-kafka idle | 9,428 / 9,296 / 9,280 KB, median 9,296 | 8,192 KB | **9,761 KB** |
| `weight`, doze-aws idle | 8,964 / 8,952 / 9,088 KB, median 8,964 | 6,144 KB | **9,413 KB** |
| `weight-lean` binary | 5,263,296 B | 5,200,000 B | **5,263,296 B** |
| `weight-lean` idle | 6,972 / 6,884 / 6,876 KB, median 6,884 | 8,192 KB | **7,229 KB** (lowered: same rule) |
| `weight-tls` binary | 9,279,000 B | 8,750,000 B | **9,279,000 B** |
| `weight-tls` idle | 10,080 / 10,104 / 10,280 KB, median 10,104 | 8,192 KB | **10,610 KB** |

Packages did not move (doze-kafka 155 of 161, doze-aws 259 of 264, lean 127 of 130, tls 166 of 173), nor did doze-aws bytes (11,641,952 of
12,400,000). The two byte limits the weight pass of 2026-11-13 had lowered (doze-kafka 7.8 MB, tls 8.75 MB) were crossed by later merges and
raised under the same decision; both stay under the owner's hard ceilings (kafka 10 MB, doze-aws 20 MB).

**Why idle grew** (issue #36, from the `weight` job of every main push since 2026-11-12): doze-aws went from about 5.2 MB to about 9 MB in two
steps. 128eab40 (doze-aws at `opt-level = "z"`) cost about 1.4 MB: a deliberate trade for a smaller binary, accepted. The A14 to A16 merges
(`04c500b4..e1ab82d4`: Step Functions, API Gateway, CloudFormation) cost about 1.5 MB more with no request made, which points at something
built at start; it stays open in #36 as a regression to fix. doze-kafka's default and TLS builds rose about 0.3 to 0.5 MB with the React
console merge (bc4db1ac); the lean build stayed flat.

## One build: CI's measurements (2026-11-14)

Main's first CI run with the one build (TLS in the default, the registry with Avro, JSON Schema and Protobuf), run 43588988185 on PR #45,
replaces the estimates above, by the rule of "Limits raised to the measured values": bytes and packages exact, idle the median of three
plus 5%. Small, justified rises under the owner's delegation of 2026-11-14.

| job | measured | old limit | new limit |
|---|---|---|---|
| `weight`, doze-kafka binary | 10,634,592 B, 183 packages | 10,951,617 B, 186 (estimates) | **10,634,592 B, 183** |
| `weight`, doze-kafka idle | 10,488 / 10,048 / 10,576 KB, median 10,488 | 9,996 KB (estimate) | **11,013 KB** |
| `weight-lean` binary | 5,274,120 B | 5,263,296 B | **5,274,120 B** (+10,824 B: the module face's and registry's shared code reached the lean build) |
| `weight-tls-idle` | 10,932 / 10,916 / 10,936 KB, median 10,932 | 10,610 KB | **11,479 KB** |

doze-aws held (median 8,728 KB of 9,413) and the lean build's idle held (6,920 KB of 7,229). doze-kafka's idle has risen about 1.2 MB since
2026-11-12 (the console, then the registry on by default); that is in issue #36.

doze-aws, from the same PR's next run (43592223803, main with the aws-tls, aws-gaps and aws-correctness merges): 13,128,520 B and 274
packages, inside the 13,900,000 B / 280 lines its stage set; idle 9,964 / 10,036 / 10,024 KB, median 10,024 KB, so its idle line is
**10,526 KB** (was 9,413). That is +1.06 MB over the median of 8,964 KB measured before those merges; added to issue #36 beside the A14 to
A16 step. In the same run doze-kafka's idle median was 10,648 KB, inside its new 11,013 KB.


## The desktop app (`apps/doze-app`), measured 2026-11-13, darwin/arm64

The app has a weight line of its own, apart from the engines' (docs/port/app/PLAN.md §6): GPUI is a few hundred crates
and a 15 MB binary, and none of it reaches doze-kafka or doze-aws (the app is not a default workspace member, and the
`weight` jobs build only the engines). CI's `app` job (macOS) enforces the line.

| | Budget (PLAN.md §6) | Measured |
|---|---|---|
| Binary, release, stripped, fonts included, no capture | ≤ 16 MB | **12,484,800 B with M2 (verbs, dialogs, toasts, preflight, empty folder), `release-app` profile**; 15,575,872 B with the instance, logs and console pages (M1 steps 1.5–1.7; 14,871,584 B before them) |
| Packages (`cargo tree -p doze-app --edges normal`, unique lines) | limit 560 | 535 with M2 (534 before) |
| Menu bar ready after launch | ≤ 100 ms | 71–84 ms |
| Menu bar only, footprint | ≤ 18 MB | 18 MB on an empty doze home; 22 MB with the fixture daemon running in the process |
| First frame of the stack page after a tray click | ≤ 100 ms | 38–47 ms with M2 (`release-app`, shop and larder); 35–66 ms |
| Window open and idle, footprint | ≤ 85 MB | 55 MB at 14 s and 26 s with M2 (larder, `release-app`); 82 MB at 10 s, 74 MB at 25 s (larder) |
| After the window closes, footprint | ≤ 35 MB | 35 MB at 8 s (larder), 28 MB on an empty home |
| CPU, window open and static; menu bar only | ≤ 0.3 %; ≤ 0.05 % | 0.0 % (ps, sampled) |
| Frames over 16 ms while scrolling 100k log lines | 0 | 0 of 300: a full offscreen draw per worst-case scroll step (about a thousand rows a jump, the whole list) is median 4.4 ms, p99 8.8 ms, max 13.7 ms, including the GPU readback a screen frame does not do |
| 100k log lines held | ≤ 25 MB | 6.5 MB (the ring's heap: 100,000 lines of 40–70 bytes) |
| Window while logs follow at 200 lines/s | ≤ 160 MB sustained; under 100 MB within 10 s of stopping | **not met**: 235–250 MB while following; 88–103 MB 10 s after the lines stop |

Measured with `doze-app bench` (it opens the window two seconds after launch as a tray click would, prints its
timings, idles 30 s, closes the window) and macOS `footprint` (Activity Monitor's Memory figure), on a quiet machine
(HID idle time over an hour). The memory budgets hold only with two choices made here:

- **The component library loads after the menu-bar item is up.** `gpui_component::init` takes about 140 ms (most of
  it resolving the system's fonts); done first, menu-bar ready was 233–263 ms. It now runs on the next turn of the
  loop, before any click can open the window.
- **No MSAA for paths** (vendor/gpui-pre-apple/PATCHES.md): upstream's 4 samples measured 87 MB / 79 MB at 10 s / 25 s,
  over the 85 MB budget.

The binary is 3 MB over the spike's 12 MB: doze-desk's hub and the control client, doze-display's words, doze-map's
layout, the ten themes, the tray icons, and the release profile's `opt-level = 3` (the spike used `"s"`). A
size-optimised profile for the app is the first lever if the line is approached.

### After M1 steps 1.1, 1.2 and 1.4 (the Library, a stack's page, the Grid), measured 2026-11-13

Same machine and method; the window now opens on a stack's page in its remembered view (Tiles when none is), or on the
Library when no stack is named.

| | Budget | Measured |
|---|---|---|
| Binary, release, no capture | ≤ 16 MB | 15,707,840 B (+836 KB; 15,992,144 B with `fixtures`): **292 KB under the line** |
| Packages | limit 560 | 535 |
| Menu bar ready after launch | ≤ 100 ms | 70–78 ms |
| First frame after the tray click | ≤ 100 ms | 59–71 ms (larder's page; the empty Library) |
| Window open and idle | ≤ 85 MB | larder's page (Tiles): 59 MB at 10 s, 55 MB at 25 s; the empty Library: 76 MB, 72 MB |
| After the window closes | ≤ 35 MB | 35 MB 3 s after (larder) |
| CPU, window open and static | ≤ 0.3 % | 0.0 % (ps, sampled at 10 s and 25 s) |

The page watches its stack's meters while it shows (one frame a second from a real daemon) and redraws only when what
it shows changed; the fixture daemon sends no meters after its script, so the static readings above are the floor.
The binary is close to its line: the size-optimised profile above is the next step if M1's remaining pages need room.
### After M1 combined (the Library, a stack's page, the Grid, the instance page, logs and consoles), measured 2026-11-13

Same machine and method (`doze-app bench --fixture larder --idle 30`, footprint sampled at 10 s and 25 s after the
first frame, two runs each). With the instance page, the logs and the consoles in, the release build passed the line,
so the app now has its own profile, `release-app` (`opt-level = "s"`, fat LTO, on top of the release profile's
codegen-units 1, strip and panic = abort), and CI's weight line builds that.

| | Budget | release (opt-level 3, thin LTO) | release-app ("s", fat LTO) |
|---|---|---|---|
| Binary, no capture | ≤ 16 MB | 16,378,592 B: **379 KB over** | 12,136,112 B: 3.9 MB under |
| Binary with `fixtures` (what bench runs) | | 16,728,992 B | 12,385,072 B |
| Packages | limit 560 | 535 | 535 |
| Menu bar ready | ≤ 100 ms | 62–80 ms | 58–75 ms |
| First frame after the tray click | ≤ 100 ms | 66–70 ms | 67–73 ms |
| Window open and idle (larder's page) | ≤ 85 MB | 59 MB at 10 s, 55 MB at 25 s | 59 MB, 55 MB |

The size-optimised build costs nothing measurable in the first frame or in idle memory here; what it costs while
drawing hard (the Map at 2,000 cards, the logs following) is not measured yet.

**The logs viewer** (`doze-app bench --fixture shop --logs`, release, `capture` for the draw timing): All logs on a fixture
stack, 100,000 lines printed through the fixture daemon (the same socket, hub and fold a daemon's lines take; filled in
0.4 s), then five seconds of scrolling and thirty of following at 200 lines a second. The page draws only the rows in
view, read from the ring as they are drawn; a new filter is one pass over the ring on a background thread (18.5 ms for
100k lines and a pattern).

The follow budget is not met, and the measurements say why: a window that redraws at all sits at about 220–250 MB here,
whatever is drawn. The stack page idles at 56 MB; four seconds of redrawing the *Map* (no logs open) took it to 220 MB;
following at four redraws a second (the logs take streaming lines in every 250 ms, as Go paced its pushes) peaked at
250 MB, and at one redraw a second still 236 MB. The plan's own spike found the same floor (216 MB at ten redraws a
second, 168 MB for a bare Metal view). Ten seconds after the lines stop the window is back at 88–103 MB. Meeting 160 MB
while following needs the redraw floor itself lowered (the drawable's size and count, gpui's surfaces), not the logs
view; that is open.

On this machine the window's frames were paced at 33 ms even with nothing to draw, so frame intervals cannot show a
16 ms overrun; the draw timing above measures a frame's work directly instead.

### After M2 steps 2.3, 2.4, 2.7 (⌘K, Needs you, keys and menus), measured 2026-11-13

Same machine and method (`release-app`; `doze-app bench --fixture larder --idle 30`, footprint at 12 s and 27 s, two
runs).

| | Budget | Measured |
|---|---|---|
| Binary, `release-app`, no capture | ≤ 16 MB | 12,451,376 B (+315 KB for the palette and attention models, the bell, the alerts, the help sheet and the menus) |
| Binary with `fixtures` | | 12,700,304 B |
| Menu bar ready | ≤ 100 ms | 60–65 ms |
| First frame after the tray click | ≤ 100 ms | 47–48 ms |
| Window open and idle (larder's page) | ≤ 85 MB | 61 / 57 MB and 67 / 63 MB |

Needs you is built off the UI thread on each hub batch (a crash's port is looked up with `lsof`, cached three seconds)
and draws nothing while nothing changes; an item waiting out its grace or its "fixed" asks for one more build three
seconds on, then stops.

**Why a redrawing window sits at 220–260 MB (the follow budget).** Investigated with `footprint -v` while `doze-app bench
--fixture shop --logs --follow` ran, and with the vendored renderer temporarily instrumented (every Metal texture and
buffer gpui allocates logged; knobs for the drawable count, the frame source and the command queue). Findings:

- **What gpui allocates is small.** For the whole run: one path intermediate texture (2560 × 1602, 16 MB, private), two
  1024² atlas textures (shared), one 2 MB instance buffer. The instance buffer never grew; the atlas never passed two
  textures. The drawables are three IOSurfaces of 16 MB (48 MB, mapped).
- **The jump is the GPU driver's.** While frames are being drawn, `footprint` shows about 147 MB of *Owned physical
  footprint (unmapped) (graphics)*: eighteen regions of exactly 8 MB plus a few small ones. None of them is a texture or
  buffer gpui made. They appear within a frame or two of drawing (the window's first frames show 220 MB, then 74 MB once
  idle) and go about ten seconds after the last frame (88–113 MB), which is the "back under 100 MB" figure.
- **Nothing in the app moves it.** Measured follow peaks (MB): window 800 × 500 / 1280 × 800 / 1600 × 1000 → 258 / 259 /
  258 (it does not scale with pixels, so it is not render targets); 3 vs 2 drawables → 259 / 260; command queue capped at
  2 or 4 command buffers → 260 / 258; `CAMetalDisplayLink` vs the CVDisplayLink fallback → 259 / 241 (one run each; the
  fallback's 18 MB is within run-to-run spread and not adopted). The Map redrawing with no logs reaches the same 220 MB, and
  one redraw a second still holds it, because the driver keeps its working set while frames keep coming at all.
- **So it is a fixed per-process cost of an active Metal context on this Mac** (the plan's spike: 168 MB for a bare Metal
  view), not text layout, the atlas or the logs view. Getting under 160 MB while following would need not drawing with
  the GPU at all for a while: frames spaced further apart than the driver's ~10 s idle window, which is not "following".

Recommendation for the owner (§6 budget row): measure the follow line as *growth over the redraw floor* (the logs view
adds 20–40 MB over a window that redraws anything: 221 MB with All logs open, 241–260 MB following 200 lines a second)
and keep "back under 100–115 MB within 10 s of stopping", or accept ~260 MB while a window streams. The knobs used for
the measurements were not kept.

### M2 combined (act + ⌘K + Needs you, wired), measured 2026-11-13

Same machine and method (`release-app`; `doze-app bench --fixture larder --idle 30`, footprint at 12 s and 27 s, two
runs).

| | Budget | Measured |
|---|---|---|
| Binary, `release-app`, no capture | ≤ 16 MB | 12,833,104 B (+382 KB over the ⌘K/Needs you build: the verbs, dialogs, toasts, the checks before Up, the empty folder) |
| Binary with `fixtures` | | 13,065,600 B |
| Menu bar ready | ≤ 100 ms | 71 / 82 ms |
| First frame after the tray click | ≤ 100 ms | 72 / 42 ms (the first run cold) |
| Window open and idle (larder's page) | ≤ 85 MB | 59 / 55 MB and 59 / 55 MB |

Acting adds nothing at rest: Needs you is built again from acting only when a stack begins or ends an action or a
failure comes or goes (a toast alone does not), and the toasts' expiry timer runs only while a toast shows.

### The Map for 20–150 services (branch `app-map-150`), measured 2026-11-13

Same machine and method (`release-app`; `doze-app bench --fixture larder --idle 30`, footprint at 12 s and 27 s, two
runs; and the same on `medium-150`, a 142-card stack drawn by region). Frame times: `doze-app bench --fixture
medium-150x500 --map` (a `release` build with `capture`): each frame drawn in full offscreen (layout, paint, the GPU's
render and the readback a screen frame does not do), 120 frames a phase.

| | Budget | Measured |
|---|---|---|
| Binary, `release-app`, no capture | ≤ 16 MB | 12,949,072 B (+116 KB over M2: regions, the tile and its list, the focus views, the fades, the camera's flights) |
| Binary with `fixtures` | | 13,214,624 B |
| Menu bar ready | ≤ 100 ms | 90 / 76 ms (larder), 90 / 83 ms (medium-150) |
| First frame after the tray click | ≤ 100 ms | 64 / 41 ms (larder), 56 / 58 ms (medium-150) |
| Window open and idle | ≤ 85 MB | larder 65 / 61 and 77 / 72 MB; medium-150 74 / 70 and 74 / 70 MB |
| Layout, 150 services and 500 calls | ≤ 20 ms | 0.63 ms (best of five in the app; `cargo bench -p doze-map`: 0.57 ms median) |
| Frames over 16 ms at 150 / 500 | 0 | 0 of 720: pan max 5.4 ms, zoom 5.7, hover 6.0, every line 6.4, a selection mid-fade 6.2, a camera flight 6.8 (medians 4.8–5.3 ms) |
| Frames over 16 ms at 2,000 (synthetic, by region) | — | 0 of 480 before the fades (max 5.9 ms) |

Before the fades and eased zoom (the same bench, same build otherwise): pan max 5.7 ms, zoom 6.3, hover 5.2, every line
5.3. The fades cost about half a millisecond a frame while they run and nothing at rest.

**After the region links and the states (same branch, 2026-11-13).** One link per pair of regions under opaque frames
(the grid routing removed), and the state marks, words and module versions every screen draws. `release-app`:
12,965,680 B (13,231,248 B with `fixtures`); menu bar ready 71–90 ms; first frame 47 / 55 ms (larder), 73 / 74 ms
(medium-150); idle 59 / 55 MB (larder), 73 / 69 MB (medium-150). Frames at 150 / 500 (same bench): 0 of 720 over 16 ms;
max pan 9.0 ms, zoom 4.8, hover 5.3, every line 5.3, a selection mid-fade 5.2, a flight 4.5 (medians 3.8–4.0 ms).
Layout 1.4 ms; the overview with its links under a millisecond.
### M3 steps 3.1, 3.2, 3.5 (the menu bar complete, notifications, Doze.app), measured 2026-11-13

Same machine and method (`release-app`; `doze-app bench --fixture larder`, footprint sampled with `footprint`; menu
bar only is `doze-app --menu-bar` under a throwaway `DOZE_HOME`). The bench now starts the app's round-the-clock part
as a launch does (`crate::around`: the menu, Needs you while no window is open, the notification rules).

| | Budget | Measured |
|---|---|---|
| Binary, `release-app`, no capture | ≤ 16 MB | 12,899,472 B (+66 KB over M2 combined: the tray model, the notification rules, `open`) |
| Packages | limit 560 | 535 (no new crate: notifications are gpui's own `UNUserNotificationCenter` path) |
| Menu bar ready | ≤ 100 ms | 75 ms; 135 ms in a second run while another worktree was building (machine busy) |
| First frame after the tray click | ≤ 100 ms | 47 / 54 ms |
| Window open and idle (larder's page) | ≤ 85 MB | 60 MB at 12 s, 56 MB at 27 s; 57 MB |
| Menu bar only, footprint | ≤ 18 MB (PLAN §6); ≤ 35 MB (M3 brief) | 18 MB on an empty home; 20 MB with one live stack (fixture in its own process; M2: 21 MB); 22 MB with the fixture in the process |
| After the window closes, footprint | ≤ 35 MB | 37 MB with the fixture daemon in the process; **35–36 MB with it in its own process** (below) |
| CPU, menu bar only | ≤ 0.05 % | 0.0 % (ps, sampled at 25 s) |

The menu is rebuilt only when its signature changes: Needs you's detail (its "next in 4s") is left out of the
signature, and the stack line no longer carries the countdown (Go's line did, so Go rebuilt its menu every second
through a crash loop).

**After the window closes, the fixture out of the process.** `doze-app fixture-serve larder ROOT` (feature `fixtures`)
runs the fixture daemon alone, on its stack's own socket; the app (`release-app`, no fixtures) is benched against
`DOZE_HOME=ROOT/home` like a real home, so the reading is the app alone. Three runs each, interleaved, M2's binary
(`origin/app-m2`) against M3's, `--idle 15`, footprint 3 s and 8 s after the close:

| | Window open | 3 s after close | 8 s after close |
|---|---|---|---|
| M2 | 59 / 63 / 59 MB | 36 / 36 / 35 MB | 35 / 35 / 35 MB |
| M3 | 60 / 59 / 60 MB | 36 / 36 / 36 MB | 36 / 35 / 36 MB |

M3 costs at most 1 MB over M2 after the close (the menu bar's own Needs you list and notification rules). The 37 MB
was the in-process fixture plus noise. A 60 s reading after the close stays at 36 MB; `footprint -v` puts 20 MB of
it in Malloc Small: what the window's libraries (gpui-component, the fonts and their caches) leave in the heap after
the window is dropped. That is M2's floor too, sitting on the 35 MB line; bringing it under is a 3.6 (`app-bench`)
item, not this step's.

**Menu bar only, the fixture out of the process** (larder served by `doze-app fixture-serve`, the app `--menu-bar` on
that home, `release-app`): M3 20 MB at 10 s and 25 s (two runs); M2's binary 21 MB the same way. So with one live stack
the menu-bar-only app sits 2 MB over PLAN §6's 18 MB (18 MB on an empty home), as M2 did; under the M3 brief's 35 MB.
The menu bar's own Needs you list, notification rules and service submenus cost nothing measurable here.

### M3 Activity and Settings (steps 3.3, 3.4), measured 2026-11-13

Historical: the owner removed Activity on 2026-11-28 ("very little use"); the figures below are as measured with it in.

Same machine and method (`release-app`; `doze-app bench --fixture larder --idle 30`, footprint of that pid at 12 s and
27 s, two runs).

| | Budget | Measured |
|---|---|---|
| Binary, `release-app`, no capture | ≤ 16 MB | 13,131,648 B (+298 KB over M2 combined: Activity, Settings, the leftovers look, the admin prompt, the login item) |
| Binary with `fixtures` | | 13,363,952 B |
| Packages (`cargo tree -p doze-app --edges normal`, unique lines) | limit 560 | 540 (no new outside crate: `doze-journal` and `doze-os` were in the tree) |
| Menu bar ready | ≤ 100 ms | 71 / 90 ms |
| First frame after the tray click | ≤ 100 ms | 44 / 48 ms |
| Window open and idle (larder's page) | ≤ 85 MB | 60 / 56 MB and 60 / 56 MB |

**The update check's HTTPS client (PLAN.md Q6).** Measured on a small program that fetches GitHub's latest release and
reads its JSON (opt "s", fat LTO, stripped, darwin/arm64): 337,296 B with the system's `curl` as a subprocess;
933,856 B with `minreq` 2 and rustls (+0.58 MB, +13 crates); 1,284,080 B with `ureq` 3, rustls and the platform
verifier (+0.93 MB, +32 crates). rustls is in the workspace's lock for other crates but not in the app's tree. The app
uses `curl` (`doze_desk::settings::update::fetch`): no bytes, no crates, and the check runs only when About opens or is
asked (never in the background), so a subprocess per check costs nothing at rest. With no `curl`, About says it could not
reach GitHub. When the Rust CLI has `doze version --check`, the app asks it instead.

Activity at rest (historical: Activity was removed 2026-11-28): it reads the journal again every ten seconds while shown (as Go's page did), off the UI thread, and
redraws only when a figure changed; the strips are painted, so a 2,000-service stack builds only the rows in view
(`doze-desk` lays out 2,000 services over 10,000 events in a few milliseconds, `tests/activity.rs`).

**The app carries the CLI (core C1, 2026-11-14).** Owner decision: Doze.app holds the GUI and the full CLI in one
binary, `doze-app <command>` being the doze CLI (`doze` alone stays CLI-only, under 10 MB). Linking `doze-cli` into
`doze-app` (darwin/arm64, `release-app`):

| | Line | app-try (a112aa29) | With the CLI |
|---|---|---|---|
| Binary | ≤ 16 MB | not re-measured here (13,131,648 B at M3 combined) | 15,137,792 B |
| Packages (`cargo tree -p doze-app --edges normal --target aarch64-apple-darwin`, unique lines) | was 560, now 640 | 537 | 631 |

The 94 packages are the CLI's own: clap, the registry client (ureq, rustls, ring, the platform roots, ed25519), the
YAML reader and jiff for the wall clock. The package line moves to 640 (the measured 631 plus 9) because the owner's
decision puts them there; the byte line stays 16 MB, now with 0.86 MB of room. If that room is needed back, the
lever is one HTTP and TLS stack shared by the app and the CLI (core plan §6.3).

## Core P1 (dns-setup, trust, doctor --fix), measured 2026-11-14, release

The privileged commands bring three things into the CLI: the zone's setup and trust scripts and the doze certificate
authority (doze-names `setup`: x509 and p256 were in the tree, now linked), the network daemon the setup installs, which
is this same program run as `__doze-netd` (doze-names `netd`: tun-rs and the crates under it), and `doze-doctor`. A
separate netd binary would save the CLI those bytes but would be a second program to ship, install and keep in step;
Go's model, which the plan keeps, is one binary.

| | Line | Before (C1 + app, 10e18e80) | P1 |
|---|---|---|---|
| `doze`, darwin/arm64, `release` | 9 MB (ceiling 10) | about 3.8 MB | 4,592,176 B (+0.79 MB) |
| `doze`, Linux aarch64 (Lima VM), `release` | 9 MB | not measured | 4,986,168 B, 185 packages |
| `doze-app`, darwin/arm64, `release-app` | 16 MB | 15,137,792 B | 15,654,752 B (+517 KB) |
| `doze-app` packages (CI's count) | was 640, now 650 | 631 | 640 |

New packages: `doze-doctor`, `tun-rs`, `nix`, `route_manager`, `getifaddrs`, `ipnet`, `memoffset` (the network
daemon), `privesc` (UAC on Windows; on macOS and Linux the system's prompt is `doze-os`'s). The app's package line
moves to 650: the measured 640 plus the room the C1 line had. **The app's byte room is now 345 KB under 16 MB**: the
next core crates that join the CLI (the daemon, the engine, config) will not fit in the app without the lever §6.3 names
(one HTTP and TLS stack for the registry client and the front door; ureq + rustls-native-certs is the obvious
duplicate) or a size profile change; this has to be decided before D1 joins the CLI. CI now holds `doze` to 9 MB and
200 packages (the `weight` job).
**doze-aws with every Go service (2026-11-13, release-aws): 7,444,224 B (7.10 MiB) on darwin/arm64, 258 packages, idle 5,344 KB; 11,764,560 B on x86_64 Linux (musl), 10,561,264 B with JSONata off.** Over the "z" base (4,867,344 B / 233 on macOS, 7,481,552 B on Linux): Step Functions, API Gateway and CloudFormation together add 2.58 MB on macOS and 4.28 MB on Linux (1.66 times). The owner raised doze-aws's ceiling to 20 MB the same day; the CI line is 12,400,000 B (musl plus 5%) and 264 packages. Cross-building now needs a C compiler and an ELF archiver for the target (JSONata's `psm`): a `clang --target=x86_64-unknown-linux-musl` wrapper as `CC_x86_64_unknown_linux_musl` and `llvm-ar` as `AR_x86_64_unknown_linux_musl`.


## Core F1 (`doze` with doze-fetch), measured 2026-11-14, release, darwin/arm64

The `doze` CLI (package `doze-cli`) gets its first line in `xtask/weight-limits.txt`. F1 links the registry client: ureq,
rustls with ring, rustls-native-certs, tar and flate2, ed25519-dalek and yaml-rust2. With the F1 audit fixes (cross-process
locks from doze-os, which `doze` already linked): **3,148,064 B, 169 packages**. The F1 audit measured 3.05 MB before
them; the fixes cost about 100 KB (the capped unpack, the lock merge, the platform list), which is the judgement call
the owner leaves to the builder.

- Limit: 4,300,000 B (the macOS size times 1.3 for an x86_64 Linux build, plus 5%, the rule of the doze-aws line) and
  175 packages (six of room). It is re-based from the first Linux CI run.
- Idle memory is not weighed: the CLI serves nothing by itself (the line's `0`; the daemon gets its own line when it
  exists). Downloads run in `doze __fetch` children, so none of this is resident in a daemon.
- The 10 MB ceiling (owner, 2026-11-12) stands far above.

## Core C2b (`doze`: init, add, modules upgrade, bug, open, update), measured 2026-11-14, release, darwin/arm64

| | Line | C2a (#51) | C2a + F1 merged | C2b |
|---|---|---|---|---|
| `doze` bytes | 9,000,000 | 6,207,024 | 6,505,152 (+298,128) | 6,802,928 (+297,776) |
| `doze` packages (CI's count) | 230 | 210 | not counted | 221 (210 without `tls`) |

- **F1 merged in (+298 KB).** doze-fetch replaces doze-cli's registry code (the same bytes) and brings what `doze` did not
  have: the `__fetch` child (module resolve, the engine mirror, archive unpacking with tar and flate2, tokio's process
  support) and the `doze.lock` writer. These are F1's design (downloads run in `doze __fetch`, never in a daemon), and
  `modules upgrade` needs them in `doze` itself.
- **C2b's commands (+298 KB).** doze-detect (Go's detector without its engine table; regex and yaml-rust2 were already
  linked), `init`, `add`, `modules upgrade` (resolving and verifying a module build), `bug`, `open`, `update`, and
  the examples in their help.
- **One HTTP stack.** `doze_cli::http` is doze-fetch's client: ureq over rustls in `doze` (feature `tls`), the system's
  curl without it. The app can build doze-cli with `default-features = false` to drop ureq and rustls; that is the app
  owner's change (its size profile is being worked on separately).
- Over C2a in all: +595,904 B, under the 9 MB line by 2.2 MB. xtask's `doze-cli` line, which F1 had set at 4.3 MB for the
  registry client alone, is now the CLI's: 9,000,000 B and 230 packages, as the `weight-doze` job.

## One build: CI's measurements (2026-11-14)

Main's first CI run with the one build (TLS in the default, the registry with Avro, JSON Schema and Protobuf), run 43588988185 on PR #45,
replaces the estimates above, by the rule of "Limits raised to the measured values": bytes and packages exact, idle the median of three
plus 5%. Small, justified rises under the owner's delegation of 2026-11-14.

| job | measured | old limit | new limit |
|---|---|---|---|
| `doze`, darwin/arm64, `release` | 9 MB (ceiling 10) | about 3.8 MB | 4,592,176 B (+0.79 MB) |
| `doze`, Linux aarch64 (Lima VM), `release` | 9 MB | not measured | 4,986,168 B, 185 packages |
| `doze-app`, darwin/arm64, `release-app` | 16 MB | 15,137,792 B | 15,654,752 B (+517 KB) |
| `doze-app` packages (CI's count) | was 640, now 650 | 631 | 640 |

New packages: `doze-doctor`, `tun-rs`, `nix`, `route_manager`, `getifaddrs`, `ipnet`, `memoffset` (the network
daemon), `privesc` (UAC on Windows; on macOS and Linux the system's prompt is `doze-os`'s). The app's package line
moves to 650: the measured 640 plus the room the C1 line had. **The app's byte room is now 345 KB under 16 MB**: the
next core crates that join the CLI (the daemon, the engine, config) will not fit in the app without the lever §6.3 names
(one HTTP and TLS stack for the registry client and the front door; ureq + rustls-native-certs is the obvious
duplicate) or a size profile change; this has to be decided before D1 joins the CLI. CI now holds `doze` to 9 MB and
200 packages (the `weight` job).

**Data control (2026-11-15: the Data page, `doze-kafka data`, Empty and Erase).** Measured on darwin arm64 against main at 3636c3d2 built the same day: the
default build 8,001,424 to 8,167,424 B (+166,000 B), times 1.3747 is 11,227,858 B on ubuntu x86_64, under its 11,549,536 B line; the lean
build 4,099,056 to 4,198,448 B (+99,392 B), so its CI line rises by that times 1.3747, 5,274,120 to **5,410,754 B**, an estimate until CI
measures it. No new package in either build (143 unique names before and after in the default, 125 in the lean on Linux): the default
tree's package line goes 184 to 186 for two repeat entries (`doze-fs (*)`, `rustix (*)`), as in the registry's `kafka-registry (*)`
before. statvfs (rustix) is behind doze-fs's `space` feature, which only kafka-console turns on, so the lean build and doze-aws do not
carry it. Idle 7,952 KB on darwin (nothing new runs: the usage is walked when a page asks).

doze-aws held (median 8,728 KB of 9,413) and the lean build's idle held (6,920 KB of 7,229). doze-kafka's idle has risen about 1.2 MB since
2026-11-12 (the console, then the registry on by default); that is in issue #36.

**`weight-tls-idle` after the efficiency pass (2026-11-15).** Line not moved: main's idle with TLS rose from about 10,820 KB to about
11,300 KB at 3636c3d2, and the 11,479 KB line was measured before that. Bisected on aarch64 Linux: +268 KB, mostly 086e4b28 (`fix-correct`,
+132) and 0ee5cf74 (`fix-idle`, +68). Numbers and runs are in ci-health.md ("ci-flakes-2"); for the kafka session to explain or take back.

doze-aws, from the same PR's next run (43592223803, main with the aws-tls, aws-gaps and aws-correctness merges): 13,128,520 B and 274
packages, inside the 13,900,000 B / 280 lines its stage set; idle 9,964 / 10,036 / 10,024 KB, median 10,024 KB, so its idle line is
**10,526 KB** (was 9,413). That is +1.06 MB over the median of 8,964 KB measured before those merges; added to issue #36 beside the A14 to
A16 step. In the same run doze-kafka's idle median was 10,648 KB, inside its new 11,013 KB.

## doze's profile: room for the daemon (2026-11-15, core C2b), `doze` on darwin/arm64 and x86_64 Linux

At C2b `doze` was 8,948,248 B on CI's x86_64 Linux, 52 KB under its 9 MB line, with the daemon, the engine and the module host
still to come. Each lever was measured on the C2b head (284d2ff7). Linux numbers are a cross build (`x86_64-unknown-linux-gnu`,
zig as the linker), within 0.3% of CI's (8,924,224 B here against CI's 8,948,248 B for the same code). `doze status` is warm, with
the daemon down, on examples/shop's doze.hcl, median of 80 after 5 warm-ups, on the reference Mac.

| Option | x86_64 Linux | darwin/arm64 | `status` warm (darwin) |
|---|---|---|---|
| C2b as it was (`release`, the broker's profile) | 8,924,224 B | 6,802,944 B | 7.65 / 8.06 ms (two runs) |
| doze's own crates at "s" (doze-*, yaml-rust2, ureq, x509-cert, der, tar, jiff, clap_complete, num-bigint, flate2, winnow) | 7,522,720 B (−1.40 MB) | not measured | |
| the same at "z" | 7,257,776 B (−1.67 MB) | | |
| the same without the crates the broker or doze-aws link (flate2, miniz_oxide, der, doze-os, doze-module-proto), "z" | 7,263,136 B (−1.66 MB) | 7,109,168 B (**+306 KB**) | |
| the same at "s" | | 7,226,160 B (**+423 KB**) | |
| **the whole build at "s": profile `release-doze`** | **7,123,432 B (−1.80 MB)** | **5,531,712 B (−1.27 MB)** | 8.29 / 8.20 ms |
| the whole build at "z" | 6,901,448 B (−2.02 MB) | | |

- **Chosen: `release-doze`**, `inherits = "release"`, `opt-level = "s"`, the same move as the app's `release-app`. It is the only
  option that shrinks both platforms: per-package levels on doze's crates shrank Linux but grew darwin (fat LTO with mixed levels;
  measured twice, the baseline rebuilt to the byte). The broker's profile and its hot path are untouched, since `release` is unchanged.
  The workspace's per-package overrides (clap and regex at "z") are inherited: `release-doze` measures the same as `release`
  with `opt-level` overridden.
- **Headroom**: 1.88 MB under the 9 MB line on x86_64 Linux (target 1.5 MB), 3.47 MB on darwin. CI confirmed it on bc68fd9b: `doze` 7,086,496 B on ubuntu x86_64 (from 8,948,248 B, so 1.91 MB under the line), 219 packages, and a warm `doze status` with a median of 11.15 ms on the shared runner (no earlier CI figure to compare with; the darwin before and after is above).
- **Cost**: about 0.3 ms on a warm `doze status` (7.65–8.06 to 8.20–8.29 ms), inside run-to-run noise and half the 15 ms budget.
  CI's weight-doze job now also reports the x86_64 Linux number (not gated). "z" saves 0.22 MB more on Linux but turns off loop
  vectorisation for the daemon to come (log store, proxy); not worth it with this headroom.
- **Not levers**:
  - Duplicate dependencies (`cargo tree -d`): only getrandom 0.2/0.3/0.4 (ring, doze-names, crypto-bigint), a few KB, and syn 2/3
    (build time only).
  - tokio: 96 KB of `.text`; the daemon needs `net`, `time`, `process`, `signal` and `io-util` anyway.
  - jiff: 104 KB with jiff-core; `tzdb-bundle-platform` bundles only on Windows. chrono with a zone database would not be smaller.
  - Linux carries `.eh_frame` (489 KB) and `.rela.dyn` (352 KB) that Mach-O does not; dropping them needs RUSTFLAGS
    (`-C force-unwind-tables=no`, a static relocation model), which CI's own `RUSTFLAGS` would override, so they are left.
  - What is heavy and linked once (cargo-bloat, Linux `.text`): yaml-rust2 236 KB (doze-fetch's meta.yaml), the regex stack
    about 520 KB (doze-hcl's `regex`), rustls and ring about 600 KB (ureq, the front door). Each is needed; yaml-rust2 is the
    one candidate for a small owned parser later.
- **Builds**: CI's weight-doze job and `cargo xtask weight` build `--profile release-doze` (binary at `target/release-doze/doze`).
  Release tooling for `doze` must use the same profile; `--release` still builds a working, bigger `doze`.
- **The app** (`release-app`, already "s" throughout) is not changed by this: its 16 MB line has been red since C2a
  (16,733,040 B at #51, 17,064,576 B at #53); that is the app's size profile, worked on separately.

## C2c: the daemon inside `doze` (2026-11-15)

With D1's `doze __daemon` merged into C2c (the daemon, the engine, doze-config's full load and the control server are now in the
CLI's binary, as Go's were), `doze` in `release-doze` on darwin/arm64 is 6,211,408 B (C2b: 5,531,712 B, +680 KB) and 234 packages
(C2b: 221). Bytes stay 2.8 MB under the 9 MB line (x86_64 Linux, about 1.29 times darwin, should be near 8.0 MB; CI's weight-doze
job reports it). The package line moves from 230 to 240: the daemon's own crates, a small rise with its reason, under the owner's
delegation of 2026-11-14.

Session 10 (D1's session 9 merged: converge on start, meters, the data ops and the console topic, the plan op; and `connect`):
`doze` in `release-doze` on darwin/arm64 is 6,725,008 B (+514 KB over the line above), about 8.7 MB on x86_64 Linux at CI's
1.29; CI's weight-doze job gives the measured Linux number on this push. Under the 9 MB line, with less room than before:
most of the rise is the daemon's (the console topic and meters), not the CLI's.

Session 11 (D1's session 10 merged: add and remove at run time, `migrate` and `lint` as daemon calls, per-major builds;
and C2c's migrate, lint's module pass, the verbs that start the daemon, sync's block drift, the fetch child's progress line).
Measured 2026-11-15 on the C2c head, `release-doze`; x86_64 Linux is a cross build with zig as the linker (within 0.3% of
CI's, above):

| | x86_64 Linux | darwin/arm64 | packages |
|---|---|---|---|
| session 10 as CI measured it (5328d9e9) | 8,505,920 B | 6,725,008 B | 233 |
| D1 session 10 merged, and this session's work | **8,994,120 B** (5,880 B under the line) | 6,940,192 B | 235 |
| `regex` without its `perf` engines (doze-hcl, doze-detect) | **8,607,968 B** (392 KB under) | **6,723,920 B** | 233 |

- **The lever: `regex` with `default-features = false, features = ["std", "unicode"]`** in doze-hcl and doze-detect, the only
  two users in `doze`. The `perf` features (the lazy DFA, the one-pass and bounded backtracker engines, aho-corasick and
  memchr literal search) make matching faster, never different: the same matches come out of the PikeVM. −386 KB on Linux,
  −216 KB on darwin, two packages fewer (aho-corasick and memchr). Cost: `doze init --dry-run` over a 14,725-file Go
  project (doze-detect's scans) is 12 ms before and 14 ms after (median of four, warm); HCL's `regex` functions run on
  config values of a few bytes. A side effect is closer parity: without the DFA the compiled-size limit no longer refuses
  three `\pL{0,1000}` that Go accepts (`fn2.regex3.07` matches Go now; it was a known difference, hcl-values.md F22).
- Where the rest of the rise went (cargo-bloat, darwin `.text`): doze-daemon 373 KB, doze-engine 398 KB, doze-cli 564 KB,
  doze-config 251 KB. D1 session 10 (add/remove, migrate, lint, per-major builds) is most of +215 KB on darwin; the CLI's
  share this session is migrate, lint's pass and the block drift, a few tens of KB.
- Not taken: `opt-level = "z"` for the whole build (−0.22 MB on Linux at C2b, but no loop vectorisation for the log store
  and the front); `regex-lite` in doze-hcl (Go's `\w` is ASCII in both, but `regex-lite` has no Unicode classes, which
  HCL's `regex` must take). doze-engine's `regex-lite` (31 KB) stays: its log patterns are Go's RE2 and need nothing more.
- The 9 MB line is unchanged; the package line stays 240.

## D2: names, the front door, TLS and downloads in the daemon; `release-doze` at "z" (2026-11-19)

D2 put the zone into the daemon: `doze-bind`, doze-names' resolver and front door (hyper's server and client, rustls'
server side, the CA's leaves), the hand-off to modules, the download fetch. x86_64 Linux is a cross build with zig as
the linker (the base measured 8,652,824 B here against CI's 8,607,968 B, +0.5%), `release-doze`:

| | x86_64 Linux | darwin/arm64 | packages |
|---|---|---|---|
| core-land (4ae41117), "s" | 8,652,824 B | | 233 |
| D2, "s" | **9,192,984 B** (193 KB over the 9 MB line) | 7,171,888 B | 234 (doze-bind) |
| D2, "s" with "z" on doze's own crates, rustls, yaml-rust2, hcl-edit, ureq | 8,729,016 B | **9,009,552 B** (+1.84 MB) | |
| **D2, the whole build at "z"** | **8,754,344 B** | **6,031,248 B** | 234 |

- Where the +540 KB went (cargo-bloat, Linux `.text`, D2 against the base): doze-names +199 KB (the front door, the
  resolver with its upstream relay, the certificate resolver), doze-daemon +87 KB, rustls +65 KB (the server side),
  hyper +28 KB (the server), doze-bind +18 KB, std +19 KB.
- **Chosen: `release-doze` at "z"** (Cargo.toml, dated comment). Per-package levels grew darwin by 1.8 MB again (fat LTO
  with mixed levels, as C2b found), so only the whole build moves. Cost measured on darwin: a warm `doze status` on the
  acme fixture, median of 60, 31.55/30.70 ms at "s" and 31.80/31.24 ms at "z" (both runs include the timer's own process
  start), so about 0.4 ms; the wake bench below is on the "z" build. C2b's reason not to take it (no loop vectorisation
  for the log store and the front) is the price for staying under the line; the splice is tokio's copy either way.
- Headroom: about 250 KB under the 9 MB line on Linux, before CI confirms it.
- Wake, on the "z" build (darwin/arm64, a scratch bench after Go's `test/bench`: boot then down five times over the
  control socket, the journal's `ready` times; postgres 16 and valkey 8 from a local signed registry): names off, db
  median 35.0 ms (32.0–38.8), cache 18.8 ms (17.2–22.6), a valkey PING through the front after a sleep 19.3 ms to its
  PONG; names on (Shared, a private zone): 36.8 ms, 19.5 ms, 20.7 ms. Go's budget (`budget.json`) is 250 ms.

## Headroom for doze (2026-11-26, branch `doze-trim`)

Main had reached 8,993,656 B on CI's x86_64 Linux (232 packages), 6 KB under the 9 MB line, and the next pull requests
were over it. x86_64 Linux here is the zig cross build (main measured 9,022,944 B against CI's 8,993,656 B, +0.3%),
`release-doze`; darwin/arm64 is native. Each row is measured on the row above:

| | x86_64 Linux | darwin/arm64 | packages |
|---|---|---|---|
| main (4ff67532) | 9,022,944 B | 6,181,536 B | 234 (232 on CI) |
| doze-hcl, doze-config and hcl-edit at "z" | 8,822,832 B (−200,112) | 5,853,712 B (−327,824) | |
| serde_json reads bytes only (`from_slice`, never `from_str`) | 8,723,152 B (−99,680) | 5,787,200 B (−66,512) | |
| the wall clock without jiff's `strftime` | 8,599,744 B (−123,408) | 5,687,568 B (−99,632) | |
| the public suffix list decoded per top-level label | **8,607,376 B** (+7,632) | **5,704,112 B** (+16,544) | 234 |

- **The profile.** A custom profile inherits its parent's package overrides: `release` puts doze-hcl, doze-config and
  hcl-edit at "s" (core C2a), so D2's "the whole build at z" left those three at "s". Overriding them in `release-doze`
  makes it whole. D2's warning (mixed levels grew darwin by 1.8 MB) was about "z" on a few crates over an "s" build;
  this is the other way round, and both platforms shrink.
- **serde_json.** Each reader type is a separate copy of every `Deserialize` it reaches: `from_str` and `from_slice`
  of `InstanceView` and the rest of the control types were both in the binary (StrRead about 99 KB of `.text`). Nine
  call sites (doze-cli lint, doze-fetch's child, doze-daemon ctl and topics, doze-journal and doze-projects gojson,
  doze-names routes and ca, doze-module-proto snapshot) now pass `s.as_bytes()`; the input is already UTF-8, so the
  values and the errors are the same.
- **The wall clock.** `clock::wall` (log lines, `why`) formatted `%H:%M:%S` through jiff's `strftime`, which brought
  jiff's whole strtime formatter and its errors. It now adds the zone's offset to the floored second and writes the
  three fields; a unit test holds it to `strftime` over 1900–2100, negative fractions, quarter-hour offsets and both
  DST edges. The zone itself (TZ, IANA, POSIX rules, the system's) is still jiff's.
- **The public suffix list.** doze-config at "z" made a warm `doze status` on the acme fixture (one app domain) about
  2 ms slower: decoding the whole front-coded list into a 10,000-node `BTreeMap` was most of the command (about 5 ms
  of 9 at "s"; 3.8 ms without the domain). The list is now indexed by top-level label in one pass and only the
  label a name ends in is decoded, on first use, which is the same table for that name (only rules that start with
  the label touch its nodes; a unit test compares every node against the whole decode, and tests/psl.rs still
  matches `psl` on every rule). Warm `doze status`, darwin, interleaved, median of 100 on a loaded machine: acme
  10.50/11.14 ms on main and 8.25/8.78 ms on this branch; without the domain 6.25/6.31 and 6.29/6.50 ms.
- **Headroom**: CI's figure should be about 8,579,000 B, 420 KB under the 9 MB line. The line is unchanged.
- **Considered, not taken:**
  - `.eh_frame` and `.eh_frame_hdr` are 1.06 MB of the Linux file and `.rela.dyn` 404 KB. Dropping them needs
    `-C force-unwind-tables=no` or a static relocation model in RUSTFLAGS, which CI's and the release workflow's own
    `RUSTFLAGS` replace; linking with `-z pack-relative-relocs` needs glibc 2.36 and the release builds on ubuntu-22.04
    (2.35); `-no-pie` gives up ASLR for a program that runs a TLS front door. Left.
  - ed25519-dalek to ring's Ed25519 (ring is already linked by rustls): curve25519-dalek and SHA-512 are about 50 KB of
    `.text`, but `verify_strict`'s weak-key and small-order checks would have to be carried by hand, and
    `VerifyingKey` is in doze-fetch's API. Not worth the risk for this size.
  - The RustCrypto stack under the CA (p256, ecdsa, x509-cert, der, spki: about 280 KB of `.text` by symbol) next to
    ring: replacing it means owning the certificate's DER and the key files' formats. The largest remaining lever,
    for a separate change with its own audit.
  - jiff for the zone (about 90 KB with jiff-core before this change, less now): the POSIX rules and TZif reading are
    Go's `time.Local` behaviour and fuzzed; not replaced.

## Core D1 with the module catalog (`doze` carries the daemon), measured 2026-11-15, release, darwin/arm64

| | bytes | packages (normal, unique) |
|---|---|---|
| D1 `__daemon` and `ctl` (b51674d3) | 6,219,760 | 168 |
| + E2's CI fixes, the module catalog, the front, pins in doze.lock, the reaper (96c9137b) | 6,832,160 | 168 |

+612 KB, no new package: doze-module-host and doze-module-proto were already linked through the engine; the cost is the
catalog's and the front's code, F1's module path now reached from the daemon, and E2's merge. Under the 8.5 MB line
(the owner's ceiling for `doze` is 9 MB). Measured with `--release`: the `release-doze` profile is on #53/#56, not on
this branch; Linux with it is measured once D1 and C2c meet (CI's weight job measures x86_64 on each push).
## The app's ceiling raised to 20 MB (2026-11-15, branches `core-c2b`, `core-c2c`)

The owner set the doze app's hard ceiling to **20 MB** on 2026-11-15: `doze-app` carries the GUI, the full CLI and the
daemon, so the old 16 MB line (set when the app was the GUI alone) no longer fits what it is. CI measured doze-app at
17,064,576 B and 662 packages at #53, which failed the 16 MB / 650 line. The CI lines are now:

| | Ceiling | CI line | Measured (#53) |
|---|---|---|---|
| `doze-app`, darwin/arm64, `release-app` | 20 MB | 17,918,000 B (measured + 5%) | 17,064,576 B |
| `doze-app` packages (CI's count) | | 700 | 662 |

Branch `app-size-profile` (#55, merged into `app-finish`) separately brings the app down to about 14.5 MB with a size
profile; when that meets these branches the byte line tightens again to its measured + 5%.

## Data control reaches main (2026-11-15)

The aws session's data-control merge (78ba6190, pushed to main) moved two lines in run 43703449990:

- **doze-aws idle: 10,548 KB** (samples 10,492, 10,692, 10,548) over the 10,526 KB line; the six runs before had medians of 9,820 to 10,140 KB.
  Bytes rose 511,112 B to 13,669,488 B (inside 13,900,000), packages 274. An A/B on aarch64 Linux (binaries cross-built on darwin with zig,
  run in the Lima VM, 7 interleaved samples each): 8,184 KB before (727d8c3f), 8,596 KB after (dae5512c), 8,384 KB after with the start-time
  size check left out. So about 210 KB is `mention_size` (run.rs, 9346ebbc), which walks the data directory on a one-shot OS thread: glibc keeps
  the thread's arena and cached stack after it ends. The other 200 KB comes with the new code (the binary is 346 KB larger on aarch64). The line
  is the median plus 5%, **11,075 KB**. The thread's share is avoidable (the walk could run before the runtime's threads start, or on a thread
  that already exists) and is listed for the aws session in ci-health.md.
- **weight-lean: 5,450,504 B** (+432 B; +368 B on the x86_64 cross-build). The only lean-tree crates the merge touched are doze-store and
  doze-runtime; `Store` now keeps its file's path (d39dd0cd), and kafka-meta opens a `Store`. Kafka never calls `Db::close`, so the closing
  compaction (58834909) does not run in the broker. The line follows: **5,450,504 B**.

## Core M1: the mariadb module, measured 2026-11-14, release, darwin/arm64

`doze-module-mariadb` 905,968 B, beside `doze-module-valkey` 888,128 B and `doze-module-temporal` 903,824 B built the
same way: no new dependency (the module runs the engine's own `mariadb` client, D6). The line for a module of this
kind is 1 MB until the modules plan sets per-module lines.

## One HTTP stack: the app makes its requests through the system's curl (core step 0, measured 2026-11-14)

Same machine and method (darwin/arm64; `release-app` for the app, `release` for `doze`). Before, the app carried two HTTP
paths: the CLI's registry client in the binary (ureq over rustls with ring and the system's trust store, linked when the
CLI joined the app) and the update check's system `curl` (Settings › About, Q6). Now there is one, `doze_cli::http::get`,
built one of two ways by the `doze-cli` feature `tls`:

| Binary | Client | Before (core-m1, b2c73a09) | After |
| `doze-app` | the system's `curl` (no `tls`): the registry and the update check | 15,654,736 B, 640 packages | **14,792,432 B (−862,304 B), 634 packages** |
| `doze` | ureq + rustls in the process (`tls`, the default) | 4,608,720 B | 4,608,720 B (unchanged) |

The 0.84 MB is what the HTTPS client cost the app: ureq, its HTTP parser, rustls's client side, ring, webpki and the
platform roots (a curl build of the same code measured 14,792,432 B too). `doze` keeps the in-process client because it
must work where nothing is installed beside it (a container, a CI image without curl); the app runs on a desktop whose
system ships curl (macOS /usr/bin/curl, Windows 10 and later in System32). Both clients say the same words for the same
failure (`http.rs`; both are tested against a local server in every build). **The app's room under its 16,000,000 B
line is now 1,207,568 B** (was 345,264 B).

**What else `cargo tree -d` shows for the app**, and why it stays:
- `objc2` 0.5 and 0.6, `png` 0.17 and 0.18, `itertools` ×3, `getrandom` ×3, `base64` 0.22 and 0.23, `dirs` 5 and 6,
  `hashbrown` ×2, `miniz_oxide` ×2: all inside GPUI and gpui-component's own trees; none can go without patching them.
- `image` with every format (exr, tiff, webp, jpeg, gif, …: about 0.55 MB with `image` itself): gpui-component turns on
  gpui-pre's default features, which turn on the formats; the app's own `default-features = false` cannot undo it. The
  lever is a patched gpui-component (vendor it, as gpui-pre-apple is), for the app's owner to weigh.
- `syn` 2 and 3, `toml_edit`, `winnow` 0.7 and 1.0: build-time only, no bytes in the binary.
- `jiff` (the CLI's wall clock, about 120 KB with `jiff-core`) beside `chrono` (GPUI's): the CLI could use chrono and
  save that in the app; not done here, the CLI's clock being the CLI's choice.

**The profile lever, measured, not taken:** the same app at `opt-level = "z"` (fat LTO, as `release-aws`) is
**10,915,200 B, 30% smaller** than at `"s"`. doze-aws measured 30 to 60% more CPU per request at `"z"`; for the app that
means frame and layout time, which this step did not measure. It is the lever that makes room for the engine, the daemon
and the config when they join the CLI (the CLI alone is 4.6 MB at `"s"`), and it is the app owner's call, with the
frame-time numbers of `doze-app bench` beside it.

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

### app-finish (full parity, privileged actions), measured 2026-11-14

Same machine and method (`release-app`; `doze-app bench --fixture larder`, `footprint` of that pid; menu bar only is
`doze-app --menu-bar` on an empty throwaway `DOZE_HOME`). The base is `app-try` at a112aa29, built the same way.

| | Budget | app-try (a112aa29) | app-finish |
|---|---|---|---|
| Binary, `release-app`, no capture | ≤ 16 MB | — | 13,447,312 B at the end of the branch (13,430,736 B before the audit's fixes) |
| Binary with `fixtures` | | 13,530,368 B | 13,712,704 B (+182 KB: the run sheet, the command source and plan, the streaming hands, the parity rows) |
| Packages (`cargo tree -p doze-app --edges normal --prefix none`, unique) | limit 560 | 407 | 407 (none added: `objc2-user-notifications` and `block2`, now named by `doze-os` for the notification question at start, were in the tree through gpui) |
| Menu bar ready | ≤ 100 ms | 81–145 ms | 77–180 ms (interleaved runs, same spread; the machine was building in another worktree) |
| First frame after the tray click | ≤ 100 ms | 43–68 ms | 40–96 ms |
| Window open and idle (larder's page) | ≤ 85 MB | **224–226 MB** | **225–226 MB** (0.0 % CPU) |
| After the window closes | ≤ 35 MB | — | 38 MB (two runs, 10 s after the close) |
| Menu bar only, footprint | ≤ 18 MB | — | 19 MB, 0.0 % CPU |

**The open window is over its budget, and was before this branch.** Of the 225 MB, 147 MB is one category,
"Owned physical footprint (unmapped) (graphics)" in 30 regions (GPU memory), against 4 MB in the M3 and Map 150
builds; the rest is in line with those (IOSurface 32 MB, Malloc Small 26 MB). The window is static (0.0 % CPU), so it
is a held allocation, not a redraw loop. Bisected on release builds of the merges into `app-preview`:

| build | open and idle | graphics |
|---|---|---|
| db499759 (M2, before the merges) | 57 MB | 4 MB |
| 8e36b742 (+ app-type) | 56 MB | 4 MB |
| 902ddd0d (+ app-states) | 226 MB | 147 MB |
| 59e22ed2 (+ app-map-150) | 56 MB | 4 MB |
| 4792f2ae (+ app-m3-tray), ebe7d11b (Geist), a112aa29 (app-try) | 224–226 MB | 147 MB |

It is not monotonic in the merge order, so it is an interaction (a texture held for something app-states draws, which
the Map-150 merge happened to avoid and the tray merge brought back), not one commit's cost. Not fixed here: it predates
this branch and needs its own look (Metal's allocation trace in Instruments on the larder page). After the close it
drops to 38 MB, 3 MB over that line (35–36 MB at M3).

What this branch adds at rest: nothing that wakes. The run sheet exists only while open; the config look stamps the
known stacks' files every two seconds (a `stat` each) and redraws only on a change; doctor and the leftovers look keep
their old cadence. Notifications ask for leave once at start, from a bundle only.

### The idle window (app-finish, follow-up), measured 2026-11-14

**Root cause of the 225 MB.** The idle stack page drew one frame a second, and while frames keep coming, even one a
second, the GPU driver keeps about 147 MB of "Owned physical footprint (unmapped) (graphics)" for the process (the
redraw floor described above). The frames came from `shell/clock.rs` (added by `app-states`): while a page shows text
that changes with time alone, it is read again every second, and larder has a dozing instance whose "sleeps in 0:48"
changes every second, so every read was a frame. Evidence, same binary (the renderer's frame counter, vendor
PATCHES.md §3, read by `doze-app bench`): on the external display 27 frames in 27 s of idling, 223–225 MB, 147 MB
graphics; with a log line per read, "sleeps in 0:48" → "0:47" → … once a second.

**Why the bisect was not monotonic.** It measured where the window landed, not the code. `bench` centred the window on
the main display; on this Mac the built-in display's copy of it was hidden (the window reported `Hidden` and the page
still changed every second, but no frames were delivered), so builds measured while it landed there read 56–57 MB
(4 MB graphics) and the rest 224–226 MB. Re-run here: the pre-fix build reads 57 MB on display 0 and 225 MB on display 1.
`bench --display N` now chooses the display, so a reading is never taken from a window the system hides.

**The fix.** Time-driven reads need the person (`shell/attention.rs`): the window counts as in use while it is key and
was touched (a key, a click, the pointer, the wheel; becoming key counts) in the last 30 s. The clock, the instance
page's tick and Activity's ten-second read run only then, and the hub streams the meters only while the window is on
screen and in use (`Root::sync_hub`: a real daemon sends meters every second, so a page showing changing figures would
otherwise draw a frame a second too). Left alone, the page still hears every change of state, at most once a second;
a touch reads everything again at once. Also fixed: the instance page's tick started a second loop on each of its own
reads, so loops doubled every second while a countdown showed (4,092 reads in 10 s in the test).

**Measured** (`release-app`, `doze-app bench --fixture larder --display 1 --check --budget 85`, the window on screen;
footprint at 12 s and 27 s after launch, and 42 s, which is about 10 s after the close; two runs):

| | Budget | before (app-finish b55487cf) | after |
|---|---|---|---|
| Window open and idle (larder, on screen) | ≤ 85 MB | 223–225 MB (147 MB graphics), 27 frames in 27 s | **61 / 57 MB** and 61 / 57 MB (4 MB graphics), **0 frames** |
| The same on the main display (where it was hidden) | | 57 MB | 61 / 57 MB, 0 frames |
| Window in use (`--in-use`: counted as touched at open), then left alone | | — | 224 MB while the countdown ticks (28 frames, the last at 31 s), 78 MB 9 s after the last frame, 73 MB from then on |
| After the window closes | ≤ 35 MB | 38 MB | 37–38 MB |
| Menu bar only (empty home, `--menu-bar`) | ≤ 18 MB | 19 MB | 19 MB, 0.0 % CPU |
| CPU, window open and idle | ≤ 0.3 % | 0.0 % | 0.0 % |
| Binary, `release-app`, no capture | ≤ 16 MB | 13,447,312 B | 13,464,000 B (+16,688 B: attention, hands-off, the bench's check) |
| Binary with `fixtures` | | 13,712,704 B | 13,745,968 B |
| Packages (CI's count, `--target aarch64-apple-darwin`) | limit 560 | 538 | 539 (`gpui-pre-apple`, already in the tree, now named directly for its frame count) |

What a window in use costs is the redraw floor, as before: about 225 MB while something on it moves, back to about
75 MB within ten seconds of the last frame. The open window over the 85 MB line is now the window someone is using,
not one left open.

**The guard.** `shell/idle_tests.rs` (gpui test windows over the fixture daemon, the app's time and the hub's clock run
on together): an untouched window draws 0 frames in 30 s while its countdown runs; a window in use draws, then stops
once left alone, and a touch draws again; a pointer over a window that is not key draws nothing; the meters stream
only while in use; the instance page reads once a second, not more. Without the gate the first two fail, and the
instance test reports 4,092 reads. `doze-app bench --check [--budget MB]` exits 1 when a window left alone drew a frame
or passed the budget (checked: an `--in-use` run with `--budget 85` exits 1 at 223 MB); CI's app job runs it on larder.

Not covered: a window left alone while All logs follows still draws (that is following), and an untouched window's
countdown and "last update Ns ago" show the figure of the last batch until a touch.

### A truthful idle window (app-finish, follow-up), measured 2026-11-14

**What was wrong with the fix above.** Stopping every time-driven read on an untouched window kept it at ~57 MB, but a
window someone was *looking at* without touching froze: "sleeps in 0:48" stayed 0:48, the meters stopped, and a
daemon that froze never got its "last update Ns ago" banner (the page asked for no meters, so it was not even
metered). That is the "untrue dashboard" the banner exists to prevent.

**The rule now** (`shell/attention.rs` `Mode`, `shell/clock.rs`):

| The window is | Words that move with time | Changes of state | Meters | Frames of its own |
|---|---|---|---|---|
| hidden (minimised, covered, another Space, display asleep: the platform's occlusion state) | not read | kept, taken in when shown | not streamed | none |
| on screen, not in use ("glanced at") | to the minute: "sleeps in 4m", "<1m", "up <1m", "last update <1m ago", "next in <1m" | at most once a second | streamed, taken in at most every 10 s | one when a word to the minute changes |
| in use (key, touched in the last 30 s) | to the second, as before | as they come | as they come | as before |

- The words come from doze-display (`doze_display::coarse`, `grain.rs`): fine is Go's and the default everywhere, so
  the CLI and the oracle are unchanged; coarse uses Go's `Ago` units (`4m`, `3h`) and `<1m` for the last minute.
  Every coarse word also notes when it will next read differently, and `coarse` returns the soonest; the window
  schedules one wake for that moment (`arm_next`) instead of ticking. A wake whose words read the same draws nothing
  (the views are `PartialEq`). Needs you and Activity build their words off the UI thread, so they carry the grain
  into the job; the instance page's countdown ring moves when its words do.
- The stale banner: one wake at the shown stack's `last_frame + STALE_AFTER`, put off by every frame; a frozen
  daemon's banner shows in one frame. Entrances (the banner's 240 ms settle) are skipped on a window glanced at, so
  each change is one frame.
- doze-desk: a meters frame now reports `Parts::STATS` only (it reported `INSTANCES` too for each row's ram/cpu/
  connections), so a window can tell the meters moving from a change of state.

**Tests** (`shell/idle_tests.rs`, gpui test windows over the fixture daemon; the daemon's meters arrive every second of
the test's time, `Source::beat`):

- glanced at for 180 s on larder: 4 frames, each one a change of what the page says (at 48.0 s the dozing countdown
  ran out; at 57.7, 117.8 and 177.5 s the rows' "up 18m" turned 19m, 20m, 21m); no frame with nothing changed;
- hidden for 150 s: 0 frames and the page not read; shown again, it catches up at once;
- larder-stale glanced at: the banner "last update <1m ago" in exactly 1 frame, about 3 s after the last frame, then
  "1m ago" at the minute;
- in use: the countdown to the second (a frame a second); left alone, it goes to the minute in one frame, then
  nothing while the words hold;
- `grain.rs`: the coarse words and their next change; fine words are Go's (`last update 5s ago`, `0:48`, `12s`).

`bench --check` now allows a window glanced at `--per-minute N` frames a minute (default 2), and a `--hidden` one
(the app hides once the window is open, as ⌘H) none; CI runs both on larder. `--at 12,30,60` prints the footprint at
those seconds after the window opens.

**Measured** (`release-app` with `fixtures`, `doze-app bench --fixture larder --display 1 --idle 63 --at 12,30,60`).
This Mac's displays were asleep and the session locked while it ran (`pmset -g log`: display off since 18:38), and the
platform reported the window `Hidden` on both displays, so every reading below is a hidden window's:

| | before (1e486a31) | after |
|---|---|---|
| Hidden, footprint at 12 / 30 / 60 s | 60 / 57 / 57 MB | 57 / 57 / 57 MB |
| Hidden, frames in 60 s | 0 | 0 (`--check --hidden`: ok) |

**Not measured yet, for the owner, at the screen:** the visible readings. Untouched for 60 s, expect at most about two
frames in 60 s and ~57–60 MB most of the time, with a spike towards ~200 MB for ~10 s after each frame; in use, the
redraw floor (~225 MB) as before:

```
DOZE_HOME=$(mktemp -d) doze-app bench --fixture larder --display 1 --idle 63 --at 12,30,60 --check --budget 85
DOZE_HOME=$(mktemp -d) doze-app bench --fixture larder --display 1 --idle 63 --at 12,30,60 --in-use
```

**Open: the meters' 10 s.** The fixture sends the same meters frame every second, so the page never changes for
them here. A real daemon's meters do change: a glanced-at stack page then takes them in every 10 s, and if a figure
it shows moves (a row's MB, the vitals), that is a frame every 10 s, the same span as the driver's ~10 s hold, so the
~147 MB would stay. The `--per-minute 2` check would fail for such a page. Options: a longer cadence (30–60 s) or
meters only in use. It needs a decision and a measurement against a live stack.

## The app's size profile: small core, fast GUI (measured 2026-11-15)

The app carries the whole CLI (owner decision) and, with core C2a, doze-config and the HCL crates. Measured on a branch
that merges PR #49 (`app-finish-http`), PR #51 (`core-c2a`) and core step 0 (47276b53, "One HTTP stack", from
core-m1: #49 is only its app half), the `release-app` build with everything at `opt-level = "s"` was **16,102,720 B and
650 packages**, over its 16,000,000 B line. The engine and the daemon have still to join.

**Method.** darwin/arm64 (M5 Max), each option a cargo profile inheriting `release-app` with per-package
`opt-level` overrides (fat LTO, one codegen unit). Size: the plain build, as CI builds it. Timings: the same profile with
`capture`, `doze-app bench` on the external display (`--display 1`; the built-in display hides the window and sends it no
frames): `--fixture larder` (menu bar ready, first frame), `--fixture medium-150 --map` (Map frames drawn in full
offscreen, layout), `--fixture shop --logs` (100k lines: fill, scroll on screen, each frame drawn offscreen). The CLI:
`doze-app status` against `doze-app fixture-serve larder` (a real round trip on the control socket) and `doze-app
version`, 40 runs after 3 warm-ups, median. Options interleaved, rounds in both orders; medians of 3 to 8 rounds. The
machine was shared with other builds (load average 14 to 21), so differences under about 5% are noise. The package
count (650) does not depend on the profile.

| Option | What is at which level | Binary | Map layout | Map pan, median / p99 | Logs: fill 100k; draw, median | First frame | `status` / `version` |
|---|---|---|---|---|---|---|---|
| A (before) | everything "s" | 16,102,720 B | 0.87 ms | 10.5 / 11.4 ms | 389 ms; 7.3 ms | 82 ms | 9.62 / 8.96 ms |
| B | everything "z" | 12,224,112 B | 1.31 ms | 10.6 / 11.3 ms | **990 ms**; 6.8 ms | 74 ms | 9.79 / 9.00 ms |
| C | GUI 3, the core "z" | 17,963,600 B | 1.13 ms | 9.5 / 10.5 ms | 357 ms; 6.8 ms | 73 ms | 9.19 / 8.33 ms |
| D | GUI "s", the core "z" | 15,074,752 B | 1.13 ms | 9.8 / 10.6 ms | 398 ms; 6.8 ms | 69 ms | 9.00 / 8.40 ms |
| E | base "z", the GUI's frame path "s" | 20,966,320 B | | | | | |
| F | base "z", the GUI's frame path 3 | 22,955,248 B | | | | | |
| G | D, and the GUI tree's cold parsers "z" | 14,880,272 B | 1.12 ms | 9.8 / 10.5 ms | 398 ms; 7.1 ms | 74 ms | 9.76 / 8.96 ms |
| H | D, and the GUI's frame path 3 | 22,865,632 B | | | | | |
| **I (taken)** | G, with doze-desk and doze-map back at "s" | **15,240,704 B** | **0.82 ms** | 10.0 / 10.7 ms | 394 ms; 7.2 ms | 76 ms | 9.86 / 9.18 ms |

"The core" is the 124 packages the app links only for the CLI and what it runs (the doze-* core crates, clap, the HCL
and YAML readers, jiff and time, tokio, hyper, rustls, ring, the CA's and netd's crates), serde_json and the regex
crates. "The GUI's frame path" is gpui and its platform crates, gpui-component, the app, taffy, font-kit, core-text,
lyon, etagere, ropey and the text-segmentation crates. "The GUI tree's cold parsers" are what GPUI links but reads once:
the image decoders, markdown and HTML, TOML, the i18n tables, file watching. Logs scroll on screen at the display's
pace in every option (33.3 ms a frame, the external display at 30 Hz), so the offscreen draw time is the figure that
compares.

What the numbers say:
- **"z" everywhere (B) costs the GUI**: the 100k-line fill takes 2.5 times as long and the Map's layout 50% longer.
- **GPUI at opt-level 3 does not fit**: C is 1.9 MB over the line. H and F, which raise only the frame path to 3, and E, which
  lowers everything else to "z", are bigger still (20.9 to 23.0 MB). Mixing opt levels across GPUI's own crates
  inflates the binary under fat LTO. The mechanism was not chased; the measurement rules those options out.
- **The core at "z" costs the GUI nothing**, except that doze-desk and doze-map are the app's own crates on the
  page's path: at "z" (D, G) the Map's layout is 30% slower (0.87 to 1.13 ms). Kept at "s" (I), it is back (0.82 ms).
- **The CLI through the app is within noise**: `status` +2.5% and `version` +2.5% for I against A. A command's time is
  mostly the process starting (dyld and the GUI frameworks), not the CLI's code.

**Taken: I**, 15,240,704 B (−862,016 B, −5.4%), 650 packages; `Cargo.toml`'s `release-app` lists the packages, grouped.
No measurable GUI regression; the CLI under 10%.

**The engine and the daemon.** A probe built from core-d1 as it stands (doze-engine and doze-daemon, serving the control
socket, over a base of tokio and serde_json; fat LTO) adds 619,600 B at "z", 748,912 B at "s" and 1,062,336 B at 3.
At "z", as the core is here, that projects the app to about **15.86 MB**, under 16 MB with about 140 KB of room. Both
crates are still in progress (D1 and E2 are open PRs), so this is a floor. If they grow by more than about a fifth, the
app no longer fits 16 MB. The levers left are a patched gpui-component without the image formats (about 0.55 MB,
above) and the CLI's clock on chrono instead of jiff (about 120 KB). After that, the 16 MB ceiling itself is an owner
question.

**The CI line** first moved to 15,500,000 B, this build plus about 260 KB. It now follows the 20 MB ceiling below.

**The image formats (vendor/gpui-pre/PATCHES.md).** gpui-pre, gpui-pre-macos and gpui-pre-apple each hard-code
`image` with every format it decodes. The app decodes none of them: its tray PNGs go through AppKit, and everything
else is SVG through resvg. All three are now vendored with `features = ["png"]`, and GIF and WebP decoding return an
error. Result: **14,526,560 B (−730,768 B), 634 packages** (was 650). The shots of library, tiles, map, palette, about
and instance (the bat mark and the icons) were compared with the build before the patch and draw the same.

**The ceiling is now 20 MB (owner decision, 2026-11-15).** The app is one binary with the GUI, the whole CLI and,
soon, the daemon, so the 16 MB budget, set for a GUI alone, no longer describes it. The CI line follows the rule the
other binaries use: **the measured size plus 5%, 15,252,888 B**, and the measured package count, 634. With the engine
and the daemon as they stand (+0.62 MB at "z") the app projects to about 15.15 MB, 4.85 MB under the ceiling.

**opt-level 3, checked again with the room** (same method, the machine quieter; medians of 5 interleaved rounds; P is
the profile above with the image patch):

| | Binary | Map layout | Map pan / zoom / hover / fly, median | First frame | `status` / `version` |
|---|---|---|---|---|---|
| P (taken) | 14,526,560 B | 0.56 ms | 5.1 / 5.4 / 5.5 / 6.1 ms | 45 ms | 7.56 / 7.32 ms |
| J: P with doze-desk and doze-map at 3 | 14,806,928 B | 0.79 ms | 6.8 / 6.7 / 8.0 / 8.1 ms | 59 ms | 10.07 / 8.18 ms |
| K: P with the base at 3 (all of GPUI and the app) | 17,348,784 B | 0.70 ms | 5.2 / 4.9 / 5.5 / 5.2 ms | 50 ms | 9.02 / 8.83 ms |

Neither is a real gain. J is no faster anywhere, and reads slower in every figure on this shared machine (the cause
was not chased; it is not a gain either way). K costs 2.8 MB and moves the Map's frames by under a millisecond either way. So P stays. The
logs bench could not run in this round: the window got no frames from the display, as before `--display` existed, so
the logs figures are the ones above.

`doze-app bench --logs` now takes `--display N` as the open bench does. Without it, on a Mac whose built-in display
hides the window, the scroll step waits for frames that never come.


## The app lands on main (2026-11-19, branch `app-land`), release-app, darwin/arm64

app-finish, its one-HTTP-path follow-up and the size profile above, merged over the Rust core (core-land, PR #84). The
core now carries doze-daemon, doze-detect, doze-engine, doze-fetch and doze-module-host into the CLI the app links; by
the profile's own rule (built for size what the app carries but does not draw) they join the "z" list.

| | Line | core-land alone (weight.md, "The app's ceiling raised to 20 MB") | app-land, profile as merged | app-land, new core crates at "z" |
|---|---|---|---|---|
| `doze-app` bytes | 17,918,000 → 16,563,000 | 17,064,576 | 15,922,064 | 15,774,480 |
| `doze-app` packages (CI's count) | 700 → 660 | | 656 | 656 |

The CI line is the measured size plus 5% (16,563,000 B) and the package count plus four, under the owner's 20 MB ceiling.

## The app runs its stacks' daemons (2026-11-19, branch `app-next`), release-app, darwin/arm64

The CLI the app carries starts a stack's daemon as the running program (`doze-app __daemon`), but the app's `main` did
not answer to `__daemon`, so the app's Up started a daemon that exited at once ("unknown flag --config"). The app now
runs the daemon's entry as the `doze` binary does, which links the daemon's serving half (its control server, the
engine's run loop) that the CLI alone did not reach. The packages were already in the tree through the CLI (one more
edge: doze-app → doze-daemon).

| | Line | app-next before (Sleep all, in-place busy state) | with the daemon's entry |
|---|---|---|---|
| `doze-app` bytes | 16,563,000 → 17,491,000 | 15,824,208 | 16,657,840 (+833,632, +5.3%) |
| `doze-app` packages (CI's count) | 660 | 656 | 657 |

A rise with its reason: without it the app cannot start a stack at all. The line is the new measure plus 5%; the
owner's ceiling stays 20 MB.

## A live stack's idle window (2026-11-21, branch `app-design`), release-app, darwin/arm64

**What the owner saw.** The window open and untouched on a real running stack (shop, 13 services, a live daemon):
255 MB footprint, peaks of 401 MB (111 MB IOSurface, ~57 MB driver graphics, ~60 MB heap). The budget above is
85 MB open and idle, 35 MB closed; CI's `bench --fixture larder` passed at 55–77 MB because a still fixture never
moves, and because the bench's window never took the hub's batches at all (`bench` pumped them to the menu bar only),
so no bench had ever measured a window following a live daemon.

**Method.** A real daemon, as the owner's rule asks: a throwaway `DOZE_HOME` under /tmp, the built `doze-app` as CLI
and daemon (as `tests/real_daemon.rs`), and a 14-service stack (nine bun HTTP servers, two `nc` listeners, two bun
workers logging every 3 s, a bun driver hitting four of the servers every 0.7 s; seven dozing ones fell asleep after
their two minutes, so the stack had both kinds). `doze-app bench` now opens the window on a page (`--screen
home|tiles|list|service|logs|activity`, `--select NAME`; `activity` went with the page on 2026-11-28), takes the hub's batches as a launch does (`app::take`),
floats the window over the others (`--on-top`, `doze_os::ui::float_over`: a covered window is sent no frames, and
the first readings here came from a window the system hid), counts the frames the renderer committed over 120 s after
a 3 s settle, samples `footprint` every 5 s, reads the footprint again once 15 s have passed with no frame
(`--settled`), and after the window closes (`--closed`). The causes were found by tracing every batch, read and
redraw against the frames (a temporary `eprintln` trace, not kept).

**What drew the frames (each with its fix):**

1. *Every instance frame was a change of state.* A real daemon sends its instances again every ~3 s with nothing a
   person would call a change, and a connection flips a service between held (`active`) and dozing (`idle`) every
   second. Glanced at, `shell/clock/glance.rs` took any `INSTANCES`/`CONN`/`LOGS`/`JOURNAL` part in within a second,
   and the read picked up the newest meters with it, so the page redrew every 1–3 s. Now a change of state is decided
   on the rendered meaning, not the raw frame: `glance::signature` hashes each stack's running, link and each
   service's state (held and dozing both count as up), error, restarts and switches; only a different signature is
   taken in at once.
2. *The meters every 10 s* (`METERS_EVERY`), which on a live stack always differ: the weight.md "Open: the meters'
   10 s" above, now measured. Everything that is not a change of state (meters, connections, holders, logs, the
   journal) waits for a grid of 30 s (`glance::SLOT`), and so do the words that move with time:
3. *Each row's "up Nm" turned at its own second* (services start seconds apart), and each turn was a wake and a frame:
   up to a dozen frames in a few seconds once a minute. `arm_next` now wakes at the grid step on or after the first
   word's change, so every word, and the meters, change in one frame.
4. *The root redrew the whole window on every batch on a service page, All logs, Activity and Settings*
   (`Root::apply_now`, `refresh_shown`: an unconditional `cx.notify()`). The root draws the sidebar and its foot
   from the hub itself; it now keeps what it drew (`inside::chrome`) and redraws only when that changed.
5. *Doctor's report every 30 s woke every page* (`facts.rs`: notified even when the report was the same), and the
   Library and the stack page heard the facts themselves with fine words (to the second) on a glanced window. A
   report the same as the last now wakes nothing (unless a repair waits for a fresh one), and the root alone hears the
   facts and reads the page shown in the window's words (`clock::hear_facts`).
6. *Activity's clock ticked every 10 s for as long as the page lived, hidden or not* (historical: Activity was removed
   2026-11-28). It now waits 10 s in use, 60 s
   glanced at, and stops while hidden; the window winds it again when it shows (`ActivityView::wind`).
7. *One change, many frames.* A colour or a knob that changed ran its 120 ms transition (a dozen frames), and
   gpui-component's `AreaChart` (a service page's meters) re-derives its hover every frame: after a relayout under a
   resting pointer it asked for frame after frame, 32 frames in 1.6 s at each grid step on a fresh stack's service
   page (found with `bench --real` and a backtrace on `request_animation_frame`). Glanced at, transitions go
   straight to their end (`motion::still`) and charts neither draw in nor answer the pointer, so a change is one frame.

**What held the memory once the frames stopped.** The service page settled at 98 MB: 16.5 MB of it was the renderer's
window-sized path texture (the meters' curves and the countdown ring are paths), resident for good once any path was
drawn. vendor/gpui-pre-apple PATCHES.md §6: its pages go back (`MTLPurgeableState::Empty`) when the last frame
completes with no newer one encoded, and come back with the next frame. And the closed window's heap is handed back
to the system (`doze_os::ui::give_back_memory`, `malloc_zone_pressure_relief`, 2 s after the close).

**Measured** (release-app; `bench --screen S --idle 123 --closed 15 --on-top --settled 85 --at 5,10,…,120`; the live
stack above; before = app-design 723f5907e with only the bench's harness added; after = this branch):

| Page | Frames in 120 s, before → after | Footprint while idle, before | after (min / median / max of 24 samples) | Settled (15 s after a frame) | Closed after 15 s, before → after |
|---|---|---|---|---|---|
| Home (Library) | 2 → 0 | 76–81 MB | 75 / 75 / 80 | 75 | 36 → 36 |
| Stack page, Tiles | 65 → 0–5 | 79 MB, 225 at a minute's turn | 74 / 74 / 79 | 74 | 38 → 38 |
| Stack page, List | 68 → 0–4 | **224 MB** throughout | 74 / 74 / 78 | 74 | 38 → 38 |
| A service's page (api, its logs following) | 121 → 0–3 | **255–257 MB** throughout | 82 / 83 / 92 | 83 (98 before PATCHES §6) | 40 → 40 |
| All logs | 119 → 4 | **231 MB** throughout | 79 / 79 / 83 | 79 | 41 → 39 |
| Activity (historical: removed 2026-11-28) | 2 → 2 | 76–77 MB | 75 / 75 / 80 | 75 | 41 → 39 |

The same through CI's check, `bench --real 13` (a fresh stack of sh and `nc`, its minute words turning; release-app, the
window on top; before = the same harness over 723f5907e):

| `--real 13`, idle | Frames, before → after | Footprint idle, before → after | Settled | Closed |
|---|---|---|---|---|
| Tiles, 120 s | 102 → 3 (one per 30 s step) | 227 → 75 MB | 228 → 71 MB | 41 → 36 MB |
| A service page (driver), 60 s | 60 → 1 | 256 → 88–90 MB (the frame's 10 s) | 258 → under 85 | 44 → 39–40 MB |
| Home, 60 s | 3 → 1 | 80 → 80 MB | 76 → 76 MB | 36 → 37 MB |
| Tiles, hidden, 30 s | → 0 | → 58 MB | | → 38 MB |

The ranges in "after" are runs while the stack's minute words were turning (a fresh stack: one frame per 30 s step
at most) and runs once it had settled (no visible change in two minutes, so no frame at all). A frame on this Mac
brings the driver's ~150 MB back for about ten seconds (the 224 MB at 15, 45, 75 and 105 s of one Tiles run landed
on grid steps); with at most two frames a minute the window spends most of each minute under 85 MB, and 15 s after a
frame it is always under it.

Also: menu bar only (the window never opened) 21 MB, 0.0 % CPU, 9 threads, no idle wake-ups (`top`); the glanced
window 0.0–0.2 % CPU, 11 threads, 0 idle wake-ups, and a 5 s `sample` shows every thread blocked (the main thread and
AppKit's event thread in `mach_msg`, the hub's threads on semaphores, its control client in `recvfrom`, the
discovery thread on a timed wait): nothing busy-polls. The owner's running preview read 344 MB (174 MB driver
graphics), 0.0 % CPU, 15 threads, 2 idle wake-ups at the start of this work.

**The closed window (owner decision, 2026-11-21: "does not use more resources than needed").** Closed, the app read
36–40 MB depending on the page last shown, over the 35 MB line (menu bar only, never opened: 21 MB). Two things held
what nobody could see:

- *The hub's log ring* (up to 100,000 lines, ~24 MB, a stack), kept for the life of the app once a page had shown
  logs. Now, when the window has closed (the hub hidden and no page watching logs), the stack's thread lets the ring
  go (`LogRing::release`: the lines and their text back to the allocator; line numbers and added-counts go on, so
  nothing that remembered them misreads). A page that shows logs again subscribes with the daemon's 400-line backlog,
  as a reconnect does; while the window shows, a page that stops watching keeps the ring (it may be gone back to).
  Tests: `rings.rs` (a released ring holds under 4 KB and takes the backlog again, numbered on), `watch.rs` (kept
  while the window shows, let go when it closes, the stack still followed for the menu bar, the backlog once each on
  reopening), and the app's `shell/reopen_tests.rs` (All logs shows the same lines after a close and a reopen).
- *The doze mark, decoded at 512 px* (`img("brand/doze.svg")` in the Library's head and the sidebar): gpui decodes an
  image at the file's own size and keeps the pixels for the life of the app, a 4 MB allocation for a 32 px mark (found
  with `malloc_history` on a closed window). The app now serves the mark at 64 px (`assets::brand`; the file stays
  512 px for the app icon). It also took 3–5 MB off every open window.

Closed footprint, 15 s after the close (`bench --real 13`, release-app), before → after: Tiles 38 → 33 MB, Home
36–37 → 32 MB, a service page 39–40 → 33 MB, All logs 39 → 35 MB. The open window: Tiles 74 → 69 MB, Home 80 → 72
MB, a service page 78 → 73 MB. CI holds the closed line at 35 MB.

**The guard.** CI's `app` job, beside the still-fixture checks it keeps: `bench --real 13` brings up 13 services of
sh and `nc` (listeners that would sleep after an hour, two workers logging every 2 s, a driver connecting every
second) under the release-app binary as CLI and daemon on a /tmp home, and checks, on Tiles for 120 s, a service page
and Home for 60 s, at most two frames a minute, 85 MB settled and 35 MB closed (Tiles), and a hidden window draws
nothing. Locally, `shell/live_tests.rs` (gpui test windows over the fixture daemon sending moving meters every second
and its instances every third): a glanced stack page draws 3–7 frames in 180 s and its vitals still move; a service
page at most 7; a hidden window none. `idle_tests`' frozen-daemon test now allows the banner's "1m ago" the grid
step after the minute.

## Core M3 landed on main (2026-11-21)

Re-applied on main, with the take-over of a Go module's data (`module/godata`, both modules). That adds one package to each
binary: `doze-bolt`, a read-only bbolt reader of about 300 lines with no dependencies. The package lines move to **293** for
doze-aws (280 on main, +12 for the module SDK as CI counted on 2026-11-15, +1) and **183** for doze-kafka (+1). The kafka
face's other new code (the importer, `serde` and `serde_json`, already in its tree) runs only in `kafka-plugin`'s provision.

## The finished CLI inside the app (cli-finish, 2026-11-21)

Measured on darwin arm64 (`cargo build --profile release-app -p doze-app`, CI's method) on cli-finish with main at
#112 merged: **16,958,368 B**, **657** packages. Main's line was 16,563,000 B (the app as landed, 2026-11-19); the
rise, about +395 KB, is the CLI's finished commands, which the app carries for its own `doze` (one binary, no Go).
The line moves to the measure plus 5%, **17,806,000 B**, under the owner's 20 MB ceiling; packages stay at most 660.

## The window's drawables stop climbing (2026-11-23, branch `eff-app`), release + fixtures, darwin/arm64

A resource audit of the owner's app (open for hours, maximised at 3024 × 1898) found 208 MB, of which 111 MB was five
`CAMetalLayer Display Drawable` IOSurfaces of 22.2 MB each, against the three the layer allows. The cause: each time the
window's `CAMetalDisplayLink` is replaced (covered and shown, minimised, a synchronous draw), the old link was
invalidated while it held the drawable for its next update, and now and then kept it. Fixed in the vendored renderer
(vendor/gpui-pre-apple/PATCHES.md §7). `doze-app bench --churn` now measures it: the window maximised and restored,
dragged through a dozen sizes, minimised and brought back, hidden and shown, then ten quick rounds of all of it, with
the footprint and the drawables `vmmap` lists read after each step (15 s after the last frame).

| `bench --fixture larder --on-top --churn` | before: footprint, drawables (MB held) | after |
|---|---|---|
| fresh window, after drawing | 130 MB, 5 (80); 89–93 MB, 3–4 in three earlier runs | 72 MB, 3 (32) |
| maximised | 136 MB, 3 (67) | 88 MB, 3 (44) |
| restored | 102 MB, 3 (32) | 76 MB, 3 (32) |
| minimised, then brought back | 117 MB, 3 (48) | 92 MB, 3 (48) |
| hidden, then shown | 117 MB, 3 (48) | 92 MB, 3 (48) |
| after ten more rounds | 102 MB, 3 (32) | 76 MB, 3 (32) |
| closed (12 s) | 46 MB, 0 | 40 MB, 0 |

Frames drawn back to back after each step came at the same pace before and after (120 of 120, median 33.3 ms, none
late). `setMaximumDrawableCount(2)` was tried as well and dropped: the count still read three or four, and the
footprint was no lower (fresh 88 MB, shown 129 MB).

The logs bench now leaves the page and closes the window after its follow (`after_logs_left_footprint_mb`,
`after_close_footprint_mb`). Measured: 257 MB peak, 103 MB ten seconds after the follow, 104 MB after leaving the page,
44 MB after closing. A `malloc_zone_pressure_relief` when the logs page goes was tried and not kept: on macOS 27 it
gives back 0 bytes, as does the call `window_gone` already makes (the allocator returns empty pages itself: "Malloc
Small (empty)" held 864 KB dirty of 27.5 MB).

## Workstream 2: runtime, store, timers, gateway (2026-11-27, branch `perf-runtime`), darwin/arm64

The performance review found waste at doze-aws's edges. What changed and what it measured. The machine was building other branches
throughout (load average 25 to 47), so timings are noisy; thread counts are not. Release profile unless said; loopback; 16 clients
from a bun script (`fetch`, a signature-shaped header under `--auth trust`) or 40 `curl --parallel` downloads.

**A flush on macOS is `fsync(2)`.** doze-aws never called `full_flush(false)`, so every group commit, every S3 body and every directory
flush was `F_FULLFSYNC` (3 to 12 ms, spike S6), which also empties the drive's cache for every other program. It now calls it at start,
as doze-kafka does (the reasoning is the owner's call of 2026-11-26 above: a crash of doze-aws or of macOS keeps what was flushed; only a
power cut can lose what the drive had not written; Linux is unchanged).

| 16 clients | `F_FULLFSYNC` | `fsync(2)` |
|---|---|---|
| DynamoDB PutItem (2,000) | 270 to 286 a second | 1,396 to 2,273 a second |
| S3 PutObject, 1 KiB (1,000) | 86 to 88 a second | 440 to 876 a second |

**The blocking pool is 8 threads, kept 2 s** (tokio's default: 512, kept 10 s). A burst of 40 concurrent 8 MiB GetObjects (S3 reads each
piece of a body on a blocking thread) made 34 to 45 threads, which then sat for 10 s. Peak threads by pool size, 4 bursts from bun, two
runs each; and the median of 12 bursts from curl, the sizes taking turns so the machine's load fell on each alike:

| `max_blocking_threads` | peak threads | burst time, median (min to max) |
|---|---|---|
| 512 (before) | 34, 45 | 353 ms (152 to 546) |
| 4 | 7, 7 | 323 ms (203 to 598) |
| 8 (chosen) | 11, 11 | 374 ms (235 to 826) |
| 16 | 19, 19 | 388 ms (182 to 570) |

The transfer time does not depend on the size here (the files are in the page cache; the copy is the work), so the pool is small. 8, not
4: the same pool now opens and closes the services' databases (below), and a restart resumes eight services at once. After a minute the
threads are back to 3 in every case; macOS's footprint after the burst was 6.3 to 6.6 MB in every case too (one earlier run of the old
binary held 45 MB after a burst whose 43 threads all ran; not reproduced). The saving the review counted on is Linux's: glibc keeps an
arena for each thread that ever ran at once (about 210 KB each, the 2026-11-15 measurement above), which 43 threads multiplied.

**One store writer per data directory, not per database.** Every open database had its own `doze-store-writer` thread. With S3, SQS and
DynamoDB in use, doze-aws ran 5 threads; it now runs 3 (one writer). The thread ends when the last database closes, so after the
services are reaped none is left (2 threads before, 1 after, in the after-use run below). Keyed by data directory, not by process:
`aws-cloudformation`'s and `aws-sfn`'s test binaries run dozens of servers at once, and with one thread for all of them each test's
flushes queued behind every other test's (six CloudFormation tests and one Step Functions test missed their timings, every run). DynamoDB
PutItem and S3 PutObject at once (16 clients each, three rounds) ran 1,099 to 1,413 and 379 to 830 a second with one writer against 390
to 1,413 and 216 to 795 with a writer each: within the noise.

**A service opens and closes off the serving thread.** `Service::open` (redb's open and repair, `Records::load` of every SQS message or
Step Functions execution) and `close` (the closing compaction) ran on the one thread that serves every request, at the first call and
after each idle reap. They run on the blocking pool now (`Handle::block_on`, one type-erased hand-off so the 18 services do not each
carry a copy of `block_on`); the actor's calls wait in its inbox. Measured by the test `a_slow_open_does_not_hold_up_another_service`:
another service answered after 2.0 s (the slow open) before, at once after. `Resumable::resume` runs on a task, the eight services at once,
so the ready line no longer waits for their databases. `Db::space` reads the tables' page counts in a read transaction instead of
starting a write, which waited out a commit under way.

**Timers.** `Deadlines` kept the answer of a wake-up that had awaited its save over a deadline a call armed meanwhile (lost or late); every
arm now moves a generation on and a wake-up that finds it moved keeps the earlier deadline. CloudWatch's alarm timer and Step Functions'
clock use the shared `Due` now. No nap is longer than 10 minutes (`LONGEST_NAP`; it was 24 h): the sleep is monotonic and stops while the
laptop sleeps. A task exists only while something is armed, so an idle server still has no timer.

**The gateway's accept loop** backs off 50 ms after a failed accept (out of descriptors was a busy loop and a log line per turn), caps
connections at 1024, closes a connection that sends no head for 60 s (which is also the keep-alive idle limit), and sets `TCP_NODELAY`.
The soft limit on open files is raised toward the hard one at start (macOS starts a terminal's programs at 256). **New dependency:**
`rlimit` 0.11 (doze-kafka's; it links only libc, already in the tree): +1 package (307 to 308 of the 310 line), +208 B (release profile).

**Not changed: a reused `Sleep` in `Lazy::run`.** `timeout` puts its `Sleep` inside the actor's future (no allocation); a reset one
re-registers in the timer wheel just as a new one does. Measured over a million messages through a channel on one thread: 118 to 175 ns
a message with a new timeout, 85 to 149 ns with a reset `Sleep`, 49 to 90 ns with no timer: tens of nanoseconds against a request's tens
of microseconds.

**Weight after use** (`cargo xtask weight doze-aws`, new): the server with `--idle-secs 2`, 20 PutObjects of 64 KiB, 20 SendMessages and
a ReceiveMessage, 20 PutItems, then the reap. First figures, release-aws: 8,928 and 9,136 KB resident, 1 thread. Reported, not yet a
limit.

**The whole workstream weighs** 12,305,040 B against main's 12,237,920 B (release-aws, +67,120 B: the shared timer, the writer, the
gateway's limits and timer, `rlimit`), 308 packages against 307, idle 4,912 KB (median of 4,608, 8,064 and
4,912: macOS idle readings swing that much). The blocking hand-off was first generic per service, 16,720 B more.

## Workstream 6: the leftovers of workstreams 1-4 (2026-11-27, branch `perf-round`), release, darwin/arm64

Before is `perf-round` at 66b1d86ef (workstreams 1-4 merged), after is the branch with this workstream; both `cargo build --release -p
doze-aws`, run back to back on the same seeded data directory (100,000 S3 objects under `deep/` in a versioned bucket with a lifecycle
rule; a DynamoDB table of 100,000 small items), load average 8 to 14. "Stall" is `tools/loop-probe.ts`'s worst round trip (an SQS
ListQueues every 10 ms) while the operation runs; the idle probe's worst was 3 to 12 ms.

| Operation | Before | After |
|---|---|---|
| S3 lifecycle sweep, 100,000 keys: stall | 119, 172, 123 ms | 0.5, 2.2, 0.5 ms |
| S3 ListObjectVersions `--delimiter /`, 100,000 versions under one prefix | 10 to 17 ms (100,005 rows read) | 0.4 to 0.8 ms (a few dozen rows; `list_tests`) |
| DynamoDB DescribeTable, 100,000 items, five in a row: each / stall | 4.4 to 6.5 ms / 4.4 ms | 0.26 to 0.49 ms / 0.7 ms (counted once off the loop, kept until a write) |
| DynamoDB `doze-aws data` empty of that table (deletes and compaction): stall / total | 20.8 ms / 21 ms | 0.5 ms / 11 ms |
| Kinesis mapping, 32 shards, 2,000 PutRecords 3 ms apart (about 1,980 invocations): server CPU | 2.02, 2.08, 2.26 s | 0.88, 1.42, 0.94 s |

What changed: `doze-store` reads (`Db::read_off_loop`, `doze_store::scan`) and compacts (`Db::compact_off_loop`,
`GroupCommit::paused_off_loop`) on the blocking pool, one job each; the S3 lifecycle walk, DescribeTable's counts (and the data view's
usage counts), and DynamoDB's and Kinesis's data-view compaction use them; the S3 janitor naps at most `LONGEST_NAP`; ListObjectVersions
seeks past a folded prefix; `Lazy` numbers its answers and `Due::arm_ordered` drops an older answer's arm (CloudWatch, Step Functions,
DynamoDB); one `doze_runtime::Signals` replaces three copies and counts appends per shard, so a Kinesis mapping reads only the shards
that took records and lists them only when they changed. Not moved: the other thirteen services' data-view compaction (`Db::compact`
on the loop) and Step Functions' (its `core.rs` is workstream 5's; patch kept for the lead).

Size: `release` 23,162,720 B before, 23,311,600 B after (+148,880 B, not yet bisected: `Lazy`'s numbered answers are monomorphised per
service). `release-aws` after: 12,388,544 B, 308 packages, idle 8,000 KB (samples 8,000, 7,920, 8,032), after use 8,880 KB, 1 thread
(`cargo xtask weight doze-aws`); the `release-aws` before build was stopped when work paused. No new crate (`doze-store` turns on
tokio's `rt` feature, already linked).

## Workstream 7a: the store, read-your-writes, compaction everywhere, and the size of the round (2026-11-28, branch `perf-w7a`), release-aws, darwin/arm64

Measured on throwaway servers (`--no-console`, fresh `--data-dir`) of `release-aws` builds, with bun drivers that sign under
`--auth trust` and `tools/loop-probe.ts` (an SQS ListQueues every 10 ms; "stall" is its worst round trip). Base is `perf-round` at
0a57d5545 (workstreams 1-6). The machine was building other branches throughout (load average 23 to 38): rates are noisy, memory
and stalls much less so. Every row is two or more runs.

| | base | after |
|---|---|---|
| Step Functions, 5,000 executions with 10 KB input, footprint after | 67.6 MB (RSS 47.3 MB) | **16.2 MB** (RSS 19.7 MB); 43.0 MB with the hash alone |
| SQS, 100,000 messages sent, footprint after | 84.6 MB (RSS 21.8 MB) | 84.3 MB (RSS 20.8 MB): unchanged, see below |
| DynamoDB PutItem, 16 clients, 2,000 items | 730 to 2,428 a second, server CPU 0.79 to 1.15 s | **5,457 to 15,901 a second**, CPU 0.21 to 0.34 s |
| `doze-aws data compact` after deleting one of two 100,000-event log groups (53 MB back): stall | 568, 1,100, 1,287 ms | 3.8, 151, 196 ms |
| idle (`cargo xtask weight doze-aws`) | | 5,184 KB (samples 7,744, 5,184, 4,800), after use 6,784 KB, 1 thread, 308 packages |

**`Records` keeps a length and a hash of what it wrote, not the bytes.** `Row::written` held each record's encoding to tell a change,
so every table was in memory twice. It is a 16-byte `Seen` now: the length and std's SipHash-1-3 (`DefaultHasher`, fixed keys,
never stored) of the encoding. Two different encodings of one length that hash alike would skip one write: one in 2^64 a change, and
no record can be made to collide on purpose without the keys. No new crate. SQS is unchanged by it: its messages were never
`Records` (they say what changed themselves); what an SQS queue of 100,000 messages holds is the messages and their two indexes.

**Read-your-writes (`doze_store::pending`).** A database's queued, not yet committed writes are kept by the store (an `Arc` of the
batch the writer applies, so no copy) and laid over the file by `Db::get`, `Db::scan`, the row tables' reads and DynamoDB's
`Disk::get`/`Disk::scan`, in the order the writer applies them. An entry leaves after its commit returned. A failed commit, or a
queued write that fails on the writer (review fix B: before, it was dropped alone, and the later writes judged against it still
committed), fails the database: its batch's transaction is aborted, the overlay is dropped before any caller hears, every write not
yet committed answers an error, and the writer refuses the database's writes until it is opened again (a compaction no longer clears
that). A read that cannot see the overlay (`read_off_loop`, DynamoDB's counts) waits for the queued writes first.

*The read-uncommitted window.* AWS's reference: a strongly consistent DynamoDB read reflects every write that received a successful
response before it. doze-aws gives that (a write's caller hears only after its flush, and every read sees the file and the overlay),
and one thing more: a read can also see a write that is queued and not yet acknowledged. If that write's commit then fails, the read
saw a write the file never had, and the write's caller (and every caller after it) gets an error. The window is from the write's
queueing to its commit (the flush under way and the next, milliseconds), and it closes for good with the failure: from then on no
read sees anything the file lacks, and no write is acknowledged until the region is opened again. A commit or a queued write fails
only when the disk does (a full or failing disk) or a stored record cannot be read (a DynamoDB restore's), so a failure is rare and
ends the region's writes until it is reaped or restarted. What each answer waits
for:

| service | before | after |
|---|---|---|
| DynamoDB | a write's answer waited for its commit, inside the actor, so the next call waited too | the answer still waits for its commit (outside the actor: `Answer::durable`); the next call runs at once and reads the queued write; stream consumers are woken after the commit; a backup's or restore's copy (work inside the transaction, which the overlay cannot show) still waits inside the actor; a time-to-live tick's commit is waited for by its timer task |
| Step Functions | the answer waited for its commit outside the actor (`Answer::durable`) | the same; a finished execution stays in memory until its record is committed (review fix B: it left at staging, so a failed commit lost it while ListExecutions listed it), then is read back from disk |
| the others | the answer waits for its commit | unchanged (their writes are laid over too, which only matters to a read before the ack) |

**Step Functions keeps finished executions on disk.** Once a finished execution's record is committed it leaves memory, at the next
call (`Records::evict`, `Core::flush`; a commit that fails keeps it) and a `Summary` stays in the index (what ListExecutions shows and filters on, what `trim` and the data view
count); describe, stop, redrive and DescribeStateMachineForExecution read the record back; a restart reads only the running ones
(`Records::load_where`). The definition each execution carried as its own `String` is a shared `Arc<str>` (`finished::Def`), written
as the same text: the record format and its version are unchanged, so old files read as before.

**The data view's compaction is off the loop in thirteen more services** (apigateway, cloudformation, cloudwatch, eventbridge, iam,
kms, logs, s3, scheduler, secrets, sns, sqs, ssm: `Db::compact_off_loop`; SQS's `Persist` as DynamoDB's `Disk`). Lambda's is the
lambda workstream's. The residual 150 to 200 ms in the table is SQS's own compaction, which the probe (an SQS call) waits for.

**The size of the round.** On darwin/arm64 a Mach-O segment is a whole number of 16 KiB pages, so the file grows in 16 KiB steps
and hides or exaggerates a change; the sum of the sections (`size -m`) is the honest number. `release-aws`, each workstream's merge on
`perf-round` (`cargo build --profile release-aws -p doze-aws`):

| commit | file | sections | sections, change |
|---|---|---|---|
| main db6cbc2c8 | 12,237,920 | 11,987,667 | |
| workstream 2 (a0219644c) | 12,305,040 | 12,059,227 | +71,560 |
| workstream 1 (420201da9) | 12,321,696 | 12,073,499 | +14,272 |
| workstream 3 (a2301ff44) | 12,338,576 | 12,094,223 | +20,724 |
| workstream 4 (66b1d86ef) | 12,355,216 | 12,116,297 | +22,074 |
| workstream 6, reads and compaction off the loop (290d7ef62) | 12,371,808 | 12,119,189 | +2,892 |
| workstream 6, DescribeTable counts (222ca254d) | 12,371,968 | 12,134,117 | +14,928 |
| workstream 6, numbered answers (77240eddb) | 12,388,512 | 12,141,513 | +7,396 |
| workstream 6, the rest (to fc47014d5) | 12,388,544 | 12,148,185 | +6,672 |
| workstream 5 and Step Functions' compaction (0a57d5545) | 12,405,264 | 12,169,021 | +20,836 |
| this workstream, the hash (1f1379235) | 12,421,760 | 12,185,393 | +16,372 |
| this workstream, all of it (4a9db5fb5) | 12,471,808 | 12,231,473 | +46,080 |

The round is +233,888 B of file and +243,806 B of sections over main; the target was +100 KB and it is not met. What `cargo bloat`
(the same profile with symbols) shows: no one generic is to blame. Workstream 6's guess, `Lazy::call_numbered` per service, is the
7.4 KB of 77240eddb. Workstream 2's +71.6 KB is mostly the services' `open` and `close` moved out of their actors into
`off_the_loop::blocking::<S>` (34 instances, 62 KB, with the actors' polls 66 KB smaller: a move plus the new timer, writer and
gateway code). Under fat LTO a small change moves whole functions in or out of their callers (Step Functions', DynamoDB's and
CloudWatch's `handle` came out of `serve` here: 68 KB out, 66 KB in), so a per-commit attribution finer than the table is noise of
some KB. Two tries to shrink this workstream's part (the hash out of line, one compaction future for every service) measured
+1,408 B and were dropped. The one large structural waste found is old: the same generic instantiated in several crates (release
builds do not share generics), 234,804 B of copies over 1,135 names on main and 246,552 B now; the largest are std's sorts of
`String` (16 copies each) and hashbrown's rehash (25). Collapsing those (sorting through one non-generic helper, fewer distinct
map types) is the trim pass's, not this workstream's.

## Review fixes B: the overlay's failure path, heavy turns on the blocking pool, one KMS key made once (2026-11-28, branch `review-b`), release-aws, darwin/arm64

Base is the PR's tip 126b051f3; after is this branch (`cargo build --profile release-aws -p doze-aws`, both). The read-your-writes
fixes (a queued write that fails fails its database, Step Functions keeps a finished execution until its commit) are described in
"Workstream 7a" above.

**Heavy jobs take turns (`doze_runtime::heavy`).** The blocking pool is eight threads (workstream 2). Every service opens and closes
there, and so did the bulk and CPU jobs, unbounded: eight RSA_4096 keys being made at once held every thread, and a service reaped
while idle waited for one of them to finish before it could open. The heavy jobs now take one of four turns first (a process-wide
`tokio::sync::Semaphore`, waited on the event loop, so a waiting job holds no thread): KMS key generation and RSA, elliptic-curve and
import work (`offload.rs`), Lambda's package unpack, code removal, trash emptying and runtime check, S3 copies and upload batches,
API Gateway's client certificates, Logs Insights runs, and every `paused_off_loop` compaction. Open, close, downloads' reads and
short jobs always have the other four threads. Measured with a bun driver (`reopen-probe.ts` in the round's scratch directory):
eight fresh RSA_4096 keys, `--idle-secs 2`, wait until SQS and KMS are reaped, start the eight first Signs, and 100 ms later time an
SQS ListQueues (SQS's reopen). Two runs of five rounds each, load average 6 to 21:

| | before | after |
|---|---|---|
| SQS reopen during eight RSA_4096 first Signs | min 4.6 / 8.6 ms, median 134.5 / 112.3 ms, max 338.0 / 291.5 ms | min 0.7 / 0.9 ms, median 0.8 / 0.9 ms, max 0.9 / 1.8 ms |
| the eight Signs, all done | 730 to 1,328 ms | 1,012 to 1,865 ms (four keys made at a time) |

An open or close that awaited a heavy job could still wait on it (none does: Lambda's open hands its trash to a task and goes on);
`Store::read_off_loop` (a long read) is not a heavy job and still runs beside open and close.

**A key's first RSA material is made once (`aws-kms/src/making.rs`).** Concurrent first uses of one RSA key each made its
material off the actor, and all but the first were thrown away. Now the first call to ask makes it; the others wait (on the event
loop, holding no thread or turn) until the actor has it, and are asked again. Eight concurrent first Signs of one fresh RSA_4096
key, the same driver with one key (`--same`), four rounds:

| | before | after |
|---|---|---|
| keys made for eight first Signs (`concurrent_first_uses_of_a_key_make_its_material_once`, four Signs) | eight (four) | one (one) |
| the eight Signs, all done | 699 to 1,209 ms | 124 to 931 ms (one prime search, whose length varies) |
| server CPU for the four rounds | 15.2 s | 2.1 s |
| SQS reopen meanwhile | median 37.1 ms, max 146.3 ms | median 0.8 ms, max 0.8 ms |

Size: 12,488,416 B before, 12,505,120 B after (file; sections 12,263,565 then 12,279,417 B, +15,852 B: +13,552 for the failure
path and the heavy turns, +2,300 for the KMS dedupe). No new crate; `doze-store` now depends on `doze-runtime` (a workspace crate
every service already links).

## The repository split (2026-12-06): the kafka and aws lines moved out

doze-kafka's and doze-aws's lines (and their history) are in `xtask/weight-limits.txt` of doze-broker and doze-cloud,
weighed by their own `weight-kafka` and `weight-aws` jobs; the containers engine's line is in doze-containers. This
repository weighs doze (doze-cli) and the app. Sections only about kafka or aws moved with them, to docs/port/weight.md
in doze-broker and doze-cloud; the ones above that mention them also hold core's rules or core crates, so they stay.

## `doze containers …` through doze-containers-cli (2026-12-07, branch `containers-c0`, track C0), release-doze, darwin/arm64

`doze` links the commands of Doze Containers as a library (`doze-containers-cli`), the same one the standalone `dzc`
is built from, with what they say (`doze-containers-view`) and the engine's light client (`doze-containers-client`,
with `doze-containers-proto`, `doze-oci` without `store`, and `doze-runspec`). It never links the engine. Measured
with `cargo xtask weight doze-cli` on this branch and on the commit it starts from (`origin/main` 67c8c2661), judged
by `size -m` (a Mach-O file's size moves in 16 KiB pages):

| | main | with the commands | |
|---|---|---|---|
| file | 5,938,368 B | 6,254,928 B | +316,560 B |
| `__TEXT,__text` | 4,226,400 B | 4,509,332 B | +282,932 B |
| `__TEXT,__const` | 1,014,088 B | 1,026,376 B | +12,288 B |
| packages | 184 | 190 | +6: the four above, `doze-containers-view`, `doze-containers-cli` |

Why it is this much: the control protocol's serde code for every view and operation a command reads (the container
view carries runspec's whole `ContainerRequest`, so its deserializer is linked as soon as one list is read), sixteen
commands with their clap arguments, and the words of every board of the CLI's storyboard. Nothing new from outside
the workspace: clap, serde_json, sha2 and hex were in `doze` already, and the view's RFC 3339 stamp is written by
hand instead of pulling a date crate's formatting into a library `dzc` also links.

**The line moves from 9,000,000 B to 9,800,000 B** (packages stay at 240). On x86_64 Linux, where CI weighs, `doze`
stood at 8,900,640 B and 183 packages before these commands (CI's `weight-doze` on pull request 232, which does not
change the binary): 99,360 B under the line, less than the commands add on any platform. 9.8 MB is the figure the
owner set for exactly these commands on 2026-12-04, on the archived containers branch (its `weight-limits.txt`:
"raised to 9.8 MB for the containers commands"), where the same addition measured 434 KB on Linux; that branch
never reached main, so the line here was still 9 MB. The Linux figure with the commands is CI's to record on this
pull request.
What the same two libraries cost `dzc` is weighed where `dzc` is built (doze-containers, track E2).

## The containers commands inside the app's CLI (2026-12-07, branch `containers-c0-cli`, track C0), release-app, darwin/arm64

The app carries the doze CLI for its own `doze` (one binary), so it carries `doze containers …` with it. Measured by
CI's method (`cargo build --profile release-app -p doze-app`, the `macos-app` job): **17,425,120 B** and **659**
packages on main (pull request 232), **17,889,040 B** and **668** packages with the commands (pull request 233): about
+464 KB and +9 packages, the same code that `doze` gains above, at the app's profile. That is 83 KB over the line of
2026-11-21 (17,806,000 B) and 8 packages over 660.

The line moves by the rule used each time before, the measure plus 5%: **18,784,000 B**, under the owner's 20 MB
ceiling; packages to at most **670**. Nothing new is drawn by this: the app's own containers pages (track A1) are
weighed when they are built, and they read `doze-containers-view`, which is in this figure already.

## The live view, `doze containers top` (2026-12-07, branch `containers-c1`, track C1), release-doze, darwin/arm64

`doze-containers-cli` calls the terminal UI's library (`doze-containers-tui`) for `top`, so `doze` carries it, and
`dzc` will. It draws with ratatui through crossterm and nothing else: no async runtime, no effects, spinner or input
crate (the spike in `briefs/containers-build.md`, "Measured: the terminal UI's stack", set that and a line for it: at
most +500 KB of file and +400 KB of `__text` on the binary that carries it). Its core and its crossterm backend are
taken directly (`ratatui-core`, `ratatui-crossterm`): the view writes its own lines and uses no widget, so the
`ratatui` crate over them, with `ratatui-widgets`, was three packages for nothing (the bytes were the same under
LTO). Measured with `cargo xtask weight doze-cli` on this branch and on the commit it starts from (`origin/main`
e74a9260f), judged by `size -m`:

| | main | with the live view (screens 1 to 4) | |
|---|---|---|---|
| file | 6,254,928 B | 6,371,776 B | +116,848 B |
| `__TEXT,__text` | 4,509,332 B | 4,604,060 B | +94,728 B |
| `__TEXT,__const` | 1,026,376 B | 1,038,664 B | +12,288 B |
| packages | 190 | 225 | +35: `doze-containers-tui`, `ratatui-core`, `ratatui-crossterm`, `crossterm` and what they bring |

Both figures are under the live view's own line, and `doze`'s line holds (9,800,000 B and 240 packages; the Linux
figure is CI's `weight-doze` to record on this pull request). The packages are the stack the spike counted (41 at run
time with the whole `ratatui`); about a third are build-time only (derive and attribute macros: `darling`, `strum`'s,
`derive_more`'s, `instability`, `indoc`), which the count includes. What is left of this track adds screens over the
same stack, not packages; the run-time figures (idle memory, idle CPU, first frame) are measured when the last screens
land.

**The app's package line moves from 670 to 700** (`.github/workflows/ci.yml`, the `macos-app` job). The app carries
the doze CLI for its own `doze` (one binary), so it carries `doze containers top` too: 668 packages before, **696**
with it, by CI's own count (`cargo tree -p doze-app --prefix none --edges normal --target aarch64-apple-darwin`).
The line is the measure and a little room, as it was at 670 over 668. The app's byte line does not move: 18,784,000 B
has 894,960 B of room over the 17,889,040 B measured, several times what the live view adds at any profile.

### The whole live view, and what it costs while it runs (2026-12-07, branch `containers-c1-keys`)

All fourteen screens, against the main it will land on (`origin/main` a85bd453c), release-doze, darwin/arm64,
`size -m`:

| | main | with the whole live view | |
|---|---|---|---|
| file | 6,271,504 B | 6,471,632 B | +200,128 B |
| `__TEXT,__text` | 4,516,280 B | 4,683,680 B | +167,400 B |

Under the live view's line (+500 KB of file, +400 KB of `__text`), with no package added since its first part
(`serde_json` and `rustix`, which later parts name, were in the tree already).

At run time, the release `doze` on a pseudo-terminal of 100 by 14 against a real `doze-containersd` (asleep, a
throwaway home), measured from outside with `ps` by `weight_by_hand` in `crates/doze-cli/tests/support/top_by_hand.rs`,
beside the same binary idle in `doze containers status -w` and the same binary's `doze version`.

The spike's lines (5 MB resident, 5 ms first frame) were set on a bare program that only drew; they do not apply to
`doze`, whose own floor is several times that. The lines that hold are against **the same binary**, the live view
over its `status -w`:

| | the line | measured on `doze` | |
|---|---|---|---|
| file | the view adds at most 500 KB | +116,848 B for screens 1 to 4; +200,128 B for all fourteen (both above) | holds |
| resident, idle | the view adds at most 1 MB | 10,048 KiB against `status -w`'s 9,904 KiB: +144 KiB (10,112 KiB a minute later) | holds |
| first frame | the view adds at most 10 ms | 11.0 ms from the program's start to the first whole screen, of which starting `doze` at all (`doze version`) is 3.9 ms: +7.1 ms | holds |
| CPU, idle | at most 10 ms per 10 s | 0 ms in 60 s (`ps` counts in hundredths of a second); an idle view redraws once a minute | holds |

The method, to repeat it: start a `doze-containersd` under a throwaway home; `DOZE_TOP_REAL_HOME=<home>
DOZE_TOP_BIN=<a release doze> cargo test -p doze-cli --test containers_top weight -- --ignored --nocapture` prints
the first frame's time beside `version`'s, then the resident memory and the CPU used over a minute idle; `ps -o rss=`
of the same binary in `containers status -w` gives the floor. The four lines are to be measured again on `dzc` in
doze-containers, with the same run, when the view ships there.

## A stack's `container` blocks (2026-12-08, branch `s1-container-daemon`, track S1), release-doze, darwin/arm64

The stack daemon now drives the containers engine for `container` blocks, and `doze __container` is the process the
stack runs for each awake one. The engine is spoken to through `doze-containers-client`, already in `doze` through
`doze containers`, so no package is added (signal-hook, sha2, hex, regex-lite and the client were all in the tree).

| | main `77bc87c89` | this branch | change |
|---|---|---|---|
| file | 6,488,208 B | 6,521,680 B | +33,472 B |
| `__TEXT,__text` | 4,692,328 B | 4,737,576 B | +45,248 B |
| packages | 226 | 226 | 0 |

On x86_64 Linux (CI's `weight-doze`, the whole S1 stack through #272): 9,868,608 B against main's 9,768,592 B,
+100,016 B (+1.0%), 225 packages (unchanged): over the line of 9,800,000 B by 68,608 B. Work that ships (the block's
decoder, the daemon driving the engine, names and the sleep chain across kinds, the Containers group), no package
added. The line moves to 9,950,000 B (240 packages), about 1.5% over the measured size, kept tight on purpose; the
coordinator approved it 2026-12-08.

What a container costs while it is awake, measured against a real engine (the 0.1.0 dry-run release set, a throwaway
home) with a busybox httpd container: the `doze __container` process is **2,288 KB** phys footprint (`footprint -p`;
RSS 7.0 MB) and makes **0 idle wakeups** (`top -l 3 -s 30`: 0, 0, 0 over 60 s, CPU 0.0). The same binary doing nothing
(`doze __fetch` waiting on stdin) is 2,224 KB, so the process adds 64 KB over the floor of any `doze` process. It has no
async runtime: dropping tokio for a signal-hook pipe saved about 110 KB. It exists only while its container is awake;
asleep, nothing of the container's runs on the Mac. Accepted by the coordinator 2026-12-08. Later weight item: a
container kind inside the stack daemon (no process at all), est. 4-6 days in doze-engine's supervision code.

## One password heals everything (2026-12-09, #294)

Earlier certificates found and removed (`doze_names::setup::forget`), the per-part report of every privileged run
(`doze_doctor::heal`), `doze trust --forget`, doctor's details and actions, and the shown version. Measured with `cargo
xtask weight doze-cli` on this branch and on `origin/main` `836bed56c`, darwin/arm64:

| | main `836bed56c` | this branch | change |
|---|---|---|---|
| file | 6,621,984 B | 6,638,608 B | +16,624 B |
| `__TEXT,__text` | 4,814,772 B | 4,823,576 B | +8,804 B |
| packages | 226 | 226 | 0 |

On x86_64 Linux (CI's `weight-doze`): 9,957,216 B, over the line of 9,950,000 B by 7,216 B. Work that ships, no package
added. The line moves to 9,970,000 B (240 packages), about 0.13% over the measured size; a small, explained rise.

## Every stack and the PATH link under one password (2026-12-10, #295)

The test guard that knows any cargo target folder, every stack's domains and the PATH link in the one repair
(`doze_doctor::repair_parts`), plain doctor lines with details, the warnings-only summary and paths shown without
Windows' verbatim prefix. Measured with `cargo xtask weight doze-cli`, darwin/arm64, against #294's branch:

| | #294 `0b3117f7f` | this branch | change |
|---|---|---|---|
| file | 6,638,608 B | 6,638,640 B | +32 B |
| `__TEXT,__text` | 4,823,576 B | 4,827,480 B | +3,904 B |
| packages | 226 | 226 | 0 |

On x86_64 Linux (CI's `weight-doze`, main with #294 and this merged): 9,976,880 B, over the line of 9,970,000 B by
6,880 B. Of the rise since #294 was measured (9,957,216 B on an older main), this branch's own share is about 4 KB of
code; the rest came with main. No waste found to trim: each addition is a part that ships. The line moves to
9,990,000 B (240 packages).

## The containers' own verbs (2026-12-09, branch `container-verbs`, #290), release-doze

The owner's call (2026-12-09): containers run without Docker's CLI. `doze containers` (and `dzc`, the same library)
gains `run`, `ps`, `logs`, `exec`, `start`, `stop`, `restart`, `rm`, `pull`, `images` and `inspect`, over the control
protocol the CLI already spoke. No package is added: `run -it` and `exec -it` put the terminal in raw mode through the
live view's crossterm, already linked (225 packages on Linux, 226 on macOS, both unchanged).

| | main `85947ef8d` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (CI's `weight-doze`) | 9,919,232 B | 10,041,840 B | +122,608 B (+1.2%) |
| file, darwin/arm64 (`cargo xtask weight doze-cli`) | 6,621,952 B | 6,688,608 B | +66,656 B (+1.0%) |
| packages | 225 / 226 | 225 / 226 | 0 |

Over the line of 9,950,000 B by 91,840 B: eleven verbs with their flags, the stream carrying (Docker's frames, stdin,
resize, Ctrl-C passed on), the request built from `run`'s flags, and their words, all work that ships; nothing was
found to trim that is not the feature itself. The line moves to 10,200,000 B, about 1.5% over the measured size, kept
tight; the hints PR stacked on it (#291) only changes words. Nothing runs while idle: the verbs are one-shot commands.

The app carries the same CLI: on CI's `macos-app` the release-app build is 18,817,856 B (700 packages) against main's
18,668,880 B (699, at `b84f3fe1d`), +148,976 B (+0.8%), over its line of 18,784,000 B by 33,856 B. That line moves to
19,000,000 B (about 1% over the measure, under the owner's 20 MB ceiling), in `.github/workflows/ci.yml`; packages stay
at most 700.

## The app ceiling at 30 MB (2026-12-11, owner)

The owner raised the app's ceiling from 20 MB to 30 MB: "The app size can go as high as 30 mb. Lets not be wasteful but
30 mb is acceptable size." The app measured 18,984,048 B and 700 packages after Home's Containers tab and section (#309),
16 KB and 0 packages under its lines. The lines move to **22,000,000 B** and **760 packages**: room for the next few
screens, not the whole ceiling. The rule is unchanged: a change that moves a number writes its reason here, and the
ceiling is for features, not for a dependency that could be avoided.

## One container to sleep from the terminal (2026-12-11, branch `ct-sleep`), release-doze

`doze containers sleep <name>` (and `dzc sleep <name>`, the same library) puts one container to sleep with the
engine's `container.sleep`, by the app's rule (`page::sleep_refused`), and reports each name in JSON; bare `sleep` is
still the engine's. No package is added. Measured on main `7e95d936d` with #313, which it stacks on:

| | main + #313 | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (zig cross build, `release-doze`) | 10,223,656 B | 10,234,056 B | +10,400 B |
| file, darwin/arm64 (`cargo xtask weight doze-cli`, on #313 alone) | 6,772,112 B | 6,772,144 B | +32 B |
| `__TEXT,__text`, darwin/arm64 (on #313 alone) | 4,943,884 B | 4,947,760 B | +3,876 B |
| packages | 225 / 226 | 225 / 226 | 0 |

CI's `weight-doze` put #313 at 10,190,552 B, on an older main; main since adds about 4.5 KB (#311, #312, on the same
cross build), and this branch's +10,400 B brings it to about 10,205,400 B, about 5.4 KB over the line of 10,200,000 B. The rise is the verb itself: its argument (names beside `--force`), the
loop that resolves each name (as `stop` does, then by `.doze` name as `open` does), the refusals in the app's words,
and the error documents per name; the result reuses `Verbed` rather than a render of its own (that saved 800 B). The
line moves to 10,215,000 B (240 packages). Nothing runs while idle: it is a one-shot command.

## Rust 1.100.1 (2026-12-11, branch `rust-1.100`, #317), release-doze

The toolchain moves from Rust 1.99.1 to 1.100.1, the latest stable release. The branch changes no shipped code beyond
one clippy rewrite (`doze-names`' `faked()`, the same expression per cfg), so the change below is the compiler's.

| | main `1a1f9e3f0` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (CI's `weight-doze`) | 10,195,088 B | 10,216,600 B | +21,512 B (+0.2%) |
| packages | 225 | 225 | 0 |

Over the line then of 10,200,000 B by 16,600 B. Nothing to trim: no code or dependency was added. Main has since taken
`doze containers sleep` (about +10 KB, the line at 10,215,000 B), so with both about 10,227,000 B is expected. The line
moves to 10,240,000 B, about 0.1% over that, kept tight; CI's `weight-doze` on this branch gives the measured figure.

## A stack's container sleeps through its stack (2026-12-11, branch `stack-ct-sleep`), release-doze

`doze containers sleep <name>` of a container a doze stack owns (post-mail in post) no longer refuses it: it finds the
running stack of that name (`doze_projects::running`, then each daemon's `status` names its stack), asks its daemon to
`sleep` the block, as `doze sleep mail` does in the stack's folder, and reads the container again; with doze not running
the stack it is refused with exit 7 and `doze up`. No package is added: doze-projects and doze-control were already in
the binary. Measured with the same x86_64 Linux cross build (zig as the linker) on both sides:

| | main `661bf5c29` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (zig cross build, `release-doze`) | 10,236,704 B | 10,240,720 B | +4,016 B |
| packages | 225 / 240 | 225 / 240 | 0 |

The rise is the routing (the stack found by name, the verb, the re-read), its three refusals in doze-containers-view's
words (not running, `dzc` reaching no stack, the daemon's own) and the note said after it. It is 720 B over the line
of 10,240,000 B on this build, which has run about 0.1% above CI's own; the line moves to 10,245,000 B, kept tight.
Nothing runs while idle: it is a one-shot command.

## gpui-pre 0.3.16 and gpui-component 0.13.0 (2026-12-11, branch `gpui-016`), release-app, darwin/arm64

The app's GPUI moves from gpui-pre 0.3.12 (zed@d2a4fb6) to 0.3.16 (zed@344bcda), and gpui-component from 0.9.1 to
0.13.0, which pins gpui-pre `=0.3.16`. What changed in the vendored crates is in their PATCHES.md; what changed in the
app: windows open through a task (`App::open_window` is asynchronous in 0.3.16, so `app::with_window` runs what waits
for the window once it is there), `gpui::Path` is no longer generic and keeps its curves private (the Map moves a built
path with the vendored `Path::scaled_and_moved`), stroke options are gpui's own (the app no longer depends on `lyon`),
and dismissing a notification is a task, detached.

**Method.** Both builds from the same tree (main `979144a61` and this branch), on the same M-series Mac, the machine
shared with other builds (load 14 to 26). Size and packages as CI counts them. Timings and memory: the `release-app`
profile with `capture` (the fixtures need it), interleaved, medians of 5 runs; the Map bench and the guards once or
twice each. Idle CPU: the process's CPU time (`ps`) over the bench's idle window (20 s), as a share of one core.

| | main (0.3.12 / 0.9.1) | this branch (0.3.16 / 0.13.0) | change |
|---|---|---|---|
| `doze-app` bytes (release-app) | 18,984,048 | 20,391,728 | +1,407,680 (+7.4%) |
| the same, re-measured on main `661bf5c29` (the Setup tab, Rust 1.100.1) | 19,050,144 | 20,457,888 | +1,407,744 (+7.4%) |
| packages (CI's count) | 700 | 688 | −12 |
| first frame, `bench --fixture market` | 52 ms | 50 ms | within noise |
| the window's libraries loaded (`ui_boot_ms`) | 116 ms | 34 ms | −82 ms |
| menu bar ready | 77 ms | 81 ms | within noise |
| idle window: frames in 20 s / CPU | 0 / 0.45% | 0 / 0.50% | within `ps`'s 10 ms resolution |
| idle window footprint / closed | 74 MB / 38 MB | 70 MB / 35 MB | −4 / −3 MB |
| hidden window (`--hidden`) footprint, frames | 59 MB, 0 | 54 MB, 0 | |
| console tab with a busy stream (`--fixture consoles`), frames | 85 MB, 0 | 81 MB, 0 | |
| Map (`--fixture medium-150 --map`): pan / zoom / hover / fly, median | 7.1 / 7.1 / 7.1 / 7.5 ms | 5.5 / 5.5 / 5.5 / 5.5 ms | about −25% |
| window churn (`--churn --on-top`): drawables held, each step | 3 to 4 (32 to 67 MB) | 2 (32 MB; 44 MB maximised) | |
| churn: footprint after ten rounds | 91 MB | 74 MB | −17 MB |
| `doze-app status` (declared, no daemon) / `version`, median of 40 | 13.01 / 5.78 ms | 13.14 / 5.80 ms | within noise |

Every idle guard CI runs passes on both (`--check --per-minute 2`, `--hidden`, the consoles fixture). The first frame
the bench reports with the stack was 71 ms at first: the window now draws its first frame while `open_window`'s task
finishes, before the bench could ask for the next one, so it timed a later frame. The bench now counts the first frame
when the stack is in it already (`bench/mod.rs`); it always is, as before. `status` was timed against the market
fixture's declared stack: `fixture-serve`'s daemon sits under a project key of its own, so the CLI did not reach it,
and both builds were timed the same way.

**Where the 1.4 MB went** (`cargo bloat --crates`, the same profile unstripped; fat LTO blurs the edges, so these are
approximate):

| | KiB |
|---|---|
| SVG text: resvg/usvg 0.46 to 0.49 (rustybuzz and ttf-parser out; harfrust, skrifa and read-fonts in), usvg itself | +290 net |
| gpui-component and gpui-base 0.13 | +446 |
| the app's own crate (GPUI's generics instantiated in it) | +307 |
| gpui (the new path renderer, layout kept between frames) and gpui-macos | +143 |
| jiff 1.x, beside the core's jiff 0.2 (gpui-component's Calendar moved from chrono to jiff) | +66 |
| lyon's tessellator, gone | −49 |

The re-measure is after the branch was rebased onto main with the Setup tab (#314) and Rust 1.100.1 (#317), which
let gpui-pre's `app.rs` and gpui-pre-macros go back to upstream's (vendor/gpui-pre/PATCHES.md §2). Only size and
packages were measured again: the rise is the same to 64 B, and the packages are again 700 and 688.

**The line.** This build is 20,457,888 B, over the old line of 19,000,000 B and under the 22,000,000 B line and the
owner's 30 MB ceiling (the section above). Packages drop to 688. Levers left, not taken here (each is its own change):
GPUI's SVG renderer is built with resvg's `text` (and system fonts); the app's SVGs (icons, the brand mark) have no text,
so a patch like the PNG one could drop harfrust, skrifa, read-fonts and fontdb's use (about 0.5 MB, needs a change in
gpui-pre's `svg_renderer.rs`); and the core on jiff 1.x would drop the second jiff (about 60 KB).

## SVG without text (2026-12-11, branch `gpui-svg`), release-app, darwin/arm64

gpui-pre builds resvg with `text`, `system-fonts` and `memmap-fonts`, hard-coded, so every SVG could draw `<text>`
with a font. None of the app's SVGs has text (the icons and the bat mark), and gpui-component's charts measure their
labels with GPUI's own text system, so the vendored gpui-pre makes SVG text a feature, `svg-text`, off
(vendor/gpui-pre/PATCHES.md §5). With it off an SVG's `<text>` draws nothing; with it on the code is upstream's.

**Method.** Both builds from this branch's tree, one with `--features gpui/svg-text` (upstream's behaviour), so the
change is the only difference. Size and packages as CI counts them; the idle bench interleaved, medians of 5.

| | with SVG text | without | change |
|---|---|---|---|
| `doze-app` bytes (release-app) | 20,408,368 | 19,381,568 | **−1,026,800 (−5.0%)** |
| the same, re-measured on main `661bf5c29` (`gpui-016`'s build for "with") | 20,457,888 | 19,447,632 | −1,010,256 (−4.9%) |
| packages (CI's count) | 688 | 675 | −13 |
| first frame, `bench --fixture market` | 42 ms | 43 ms | within noise |
| idle window footprint / closed | 54 MB / 35 MB | 54 MB / 35 MB | none |
| idle window: frames in 20 s | 0 | 0 | |

The packages that leave: fontdb, harfrust, skrifa, read-fonts, font-types, ttf-parser, memmap2, unicode-script,
unicode-vo, xmlwriter, bytemuck and bytemuck_derive. Memory does not move: upstream built its font database only on the
first SVG drawn, and mapped the font files rather than reading them.

**Checked**: every shot CI takes (78, light and dark), with and without: the icons and the bat mark draw the same;
the shots differ only where any two runs differ (the fixture's temporary paths and process ids, the footer's memory
and CPU, the chart's time phase).

## A stack's container turns off and on through its stack (2026-12-11, branch `stack-ct-offon`), release-doze

`doze containers stop <name>` of a container a doze stack owns (post-mail in post) no longer sends the engine
`container.stop` behind the stack's back, which the stack read as a crash: it asks the stack's daemon `off` for the block,
as `doze off mail` does in the stack's folder, and `start` asks `on` and then `wake`. With doze not running the stack
nothing is sent (exit 7, `doze up`). It is #322's routing (`stack_verb` over doze-control) with two more verbs; no package
is added. Measured with the same x86_64 Linux cross build (zig as the linker) on both sides:

| | #322's head `a3e5834a4` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (zig cross build, `release-doze`) | 10,240,720 B | 10,245,328 B | +4,608 B |
| packages | 225 / 240 | 225 / 240 | 0 |

The rise is the two verbs' routing in `stop` and `start` (doze-containers-cli's `stacked`: the route, the ask, the
container read again, the lines said after), Off and On in doze-containers-view's words (the refusals, the notes, the
⌘K and page verbs the CLI carries with the view), and the `Did` it reports. It is 328 B over the line of 10,245,000 B on
this build, which has run about 0.1% above CI's own; the line moves to 10,250,000 B, kept tight. Nothing runs while
idle: it is a one-shot command.

## A container engine for modules (2026-12-12, branch `module-containers`), release-doze

Module protocol 2.4: a module that sets `caps::CONTAINERS` is handed the built-in engine in each instance
(`Instance.containers`), and the stack's daemon stops the containers labelled with the instance's owner when it stops and
removes them with its data (docs/port/modules/containers-and-names.md, "As built"). The daemon already linked
`doze-containers-client` for a stack's `container` blocks, so no package is added. Measured with the same x86_64 Linux
cross build (zig 0.15.2 as the linker, glibc 2.28) on both sides, and natively on darwin/arm64:

| | main `3cf652b76` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (zig cross build, `release-doze`) | 10,245,328 B | 10,273,440 B | +28,112 B |
| file, darwin/arm64 (`cargo xtask weight doze-cli`) | 6,788,864 B | 6,805,584 B | +16,720 B (one 16 KiB page; `__text` +12,888 B) |
| packages | 226 / 240 | 226 / 240 | 0 |

The rise is the new field in every instance's encoding and decoding (`ContainerEngine`, with its `Address`), the
`ContainerHost` seam and its futures in doze-engine, and the daemon's side (`container/for_modules.rs`): finding the
engine with `engine.status`, listing, stopping and removing by label through the client already linked, the watcher on
the engine's events, and the lines it says. It is 23,440 B over the line of 10,250,000 B on this build, which has run
about 0.1% above CI's own; the line moves to 10,275,000 B. Nothing runs while idle: the watcher waits on the engine's
event channel, and the engine is contacted only when an instance of a module that asked for it starts or stops, or its
data is removed. The six engine modules never set the bit, so a stack without such a module never contacts the engine.
