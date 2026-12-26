# Behaviours: fetching (phase F1)

From Go's `internal/modules` and `internal/binaries` tests at doze `origin/main 23b73d6`. Each Go test names the Rust
test that holds the same behaviour, or why it is elsewhere.

## Modules (`doze_fetch::modules`)

| Go test | Behaviour | Rust test |
|---|---|---|
| `TestResolveSignedModule` | a signed index and archive resolve to the plugin, cached and pinned | `modules::tests::a_fresh_resolve_pins_the_newest_fit_and_a_warm_pin_needs_no_network` |
| `TestSelectionPrefersNewestCompatible` | the stable head if it fits, else the newest that fits | same; `registry::select::tests::picks_as_the_go_doze_does` |
| `TestSelectionSkipsWhatThisDozeCannotRun` | releases needing a newer doze are left out; when nothing is left, which doze to get | `registry::select::tests::picks_as_the_go_doze_does` |
| `TestEngineSupportGates` | a pin that does not run a declared major says to upgrade; with no pin, nothing that runs the majors says, in Go's words, what the newest release supports | `modules::tests::a_pin_is_held_to_its_engines_and_its_checksum`, `modules::gates_tests::a_fresh_resolve_names_what_the_newest_release_supports`. Go's `CheckSupport` (the post-decode pass over every block of a type) reads the config's declared versions: H4, which calls the same pin gate |
| `TestProtocolGates` | a release of another protocol is never taken; nothing for this protocol says so, and releases only for a newer protocol say to update doze | `modules::tests::nothing_published_for_this_protocol_says_so`, `modules::tests::releases_for_a_newer_protocol_say_to_update_doze` |
| `TestUpgradeMovesPin` | a pin holds while a newer release appears; `modules upgrade` re-resolves ignoring the pin and moves it; a second upgrade changes nothing (the lock is not dirty) | `modules::tests::an_upgrade_moves_the_pin_to_the_newest_fit`, `modules::gates_tests::a_pin_holds_until_an_upgrade_and_a_second_upgrade_changes_nothing` |
| `TestRejectUnsignedIndex`, `TestRejectRegistrySignedByAnotherKey` | an index without a signature, or signed by another key, is refused | `modules::tests::an_unsigned_index_or_one_signed_by_another_key_is_refused` |
| `TestRejectTamperedMetadata` | a changed release (protocol, engines, checksums) fails the index signature; a changed archive fails its checksum | `modules::tests::a_tampered_archive_or_index_is_refused`, `modules::gates_tests::a_release_changed_after_signing_is_refused` (each of the three) |
| `TestOneRegistryOneNamespace` | modules come only from `doze/…` | `modules::tests::modules_come_from_the_doze_namespace_only` |
| `TestOfflineUsesTheCache` | registry unreachable, no pin: the newest cached build, unpinned, with a note | `modules::tests::offline_with_no_pin_the_newest_cached_build_will_do` |
| `TestUseLocalPluginIsScopedAndSkipsSupportCheck` | a test's locally built module | not ported: Rust modules are tested through `doze-module-test`, which runs a module binary directly |

## Which index is believed (`doze_fetch::registry::served`)

The registry seals each index as a whole and gives it a serial that only grows. doze-registry's
`docs/how-it-works.md` describes both, and what is still possible: a host that serves the same old index to a machine
that never saw a newer one.

| Behaviour | Rust test |
|---|---|
| The seal is over every byte before the last line, so any change is refused: a release's `doze`, a field this doze does not know, a line added after it. Only the sealed text is read | `tests/registry.rs` in doze-cli (the fixture that doze-registry has too), `modules::index_tests::a_changed_doze_field_is_refused` |
| An index with no seal is refused, from a folder too: a host would only have to leave it out. The message for a folder says to copy the registry again | `modules::index_tests::an_index_without_a_seal_is_refused` |
| The highest serial seen is kept in `<home>/registry-seen`, for each module and address. A lower one chooses no version | `modules::index_tests::an_index_older_than_one_seen_is_refused`, `another_address_is_not_held_to_what_this_one_served` |
| A pinned version goes on working while an older index is served: a build that is here asks nothing, and one that is not is still found by it, since the lock has the checksum | `modules::index_tests::a_lock_goes_on_working_while_an_older_index_is_served` |
| A refused index is an error. Only when no index can be had does the newest cached build stand in | `modules::index_tests::a_refused_index_is_not_passed_over_for_the_cache` |
| Many doze processes at once lose no line of the file (a lock in `<home>/locks`). A home from a backup takes what it is served and remembers from there. A file that cannot be read or written stops nothing | `registry::seen::tests`, `modules::index_tests::a_home_from_a_backup_remembers_again` |
| An older `latest.yaml` does not make doze forget the newer doze it was told of | `tests/registry.rs` in doze-cli |
| An artifact's signature, over a bare checksum that a release states, passes neither for a seal nor for `latest.yaml` | `tests/registry.rs` in doze-cli, `registry::latest::tests` |
| The index of another module or namespace is refused in this one's place | `modules::index_tests::another_modules_index_is_refused` |
| A remembered serial that is no time, or more than a day ahead of both this machine's clock and what is served now, is passed over and replaced | `registry::seen::tests::a_serial_that_cannot_be_right_locks_nobody_out`, `registry::serial::tests` |
| `registry-seen` is readable by its owner only, and no address is written or shown with a login in it | `registry::seen::tests::only_its_owner_reads_the_file`, `registry::tests::a_login_in_an_address_is_never_named` |
| Whoever keeps a copy of the registry is told to copy it again; for the registry's own address, to report it | `modules::index_tests::a_copy_of_the_registry_is_told_to_be_made_again` |
| `doze modules` and `modules docs` say when they go on from this machine's copy because the registry's index was refused | transcript `index-older-copy.txt` |

## How long the registry is waited for (`doze_fetch::registry::Wait`)

| Behaviour | Rust test |
|---|---|
| With a copy or a build here to go on with, 3 s and one try. Without one, and for `modules upgrade`, `modules verify` and `doze update`, 20 s in all: a try that hangs gives way to a second one half-way, and each address of a list gets its share. After 3 s doze says what it waits for | `registry::tests::a_long_wait_outlasts_a_slow_answer_and_says_what_it_waits_for`, `a_long_wait_tries_again_and_reaches_every_host` |
| Once the registry did not answer, the same command does not wait as long again for the next module | `doze-cli`: `cmd/fetch.rs`, `cmd/upgrade.rs` |

## Archives (`doze_fetch::verified`, `archive`)

doze fetched engine builds from the doze-binaries mirror (`DOZE_MIRROR`) until 2026-12-25. The engine modules went, no
module asks for one, and a module that does is told that there are none (`doze_daemon::catalog::NoEngineBuilds`).

| Go test | Behaviour | Rust test |
|---|---|---|
| `TestEnsureDownloadTarGzWithOneTopLevelDirectory` | a nested `bin/` comes to the top; the archive's sha is kept | `archive::tests::a_nested_bin_comes_to_the_top_and_the_sha_is_kept` |
| `TestAChangedDownloadIsRefused`, `TestCacheHitHonoursTheLock` | a download or a cached build that differs from the lock's pin is refused | `verified::tests::a_build_is_fetched_verified_cached_and_held_to_its_pin`, `modules::gates_tests::a_cold_download_is_held_to_the_lock` |
| `TestADownloadCannotEscapeItsDirectory` | an archive entry naming `../…` is not written outside | `archive::tests::an_archive_cannot_write_outside_its_folder` |
| `TestEnsureDownloadZipAndBareBinary`, `TestTheLockPinsADownloadOnce`, `TestADownloadStopsWithItsContext` | `download(…)` inputs of tasks (any URL, zip or bare binary) | E2 (tasks and `inputs`); the lock's `downloads` record is here (`Lock::record_download`) |

## The `__fetch` child (`doze_fetch::child`)

| Behaviour | Rust test |
|---|---|
| A build found under the lock is taken as cached, never unpacked over one that may be running; a failed or killed unpack leaves no tmp folder | `modules::gates_tests::a_build_found_under_the_lock_is_not_unpacked_again`, `archive::tests::a_failed_unpack_leaves_no_tmp` |
| `modules upgrade` needs the registry: offline it fails with the registry's error (no cache fallback), as Go's `Upgrade` | `modules::gates_tests::an_upgrade_needs_the_registry` |
| A pin with no `protocol:` (Go omitted it) is resolved again; the engine builds an older doze pinned are passed over whatever they say, and kept in the file | `modules::gates_tests::a_pin_with_no_protocol_is_resolved_again`, `modules::gates_tests::an_older_dozes_engine_pins_are_passed_over_and_kept` |
| A `file://` read keeps the same size limits as a download; unpacked modes lose setuid, setgid and the group and other write bits (D below); a `file://` artifact is taken only from a manifest or index on this machine | `registry::http::tests::a_file_url_over_its_limit_is_refused`, `archive::tests::unpacked_modes_lose_setuid_and_shared_write`, `verified::tests::a_remote_manifest_may_not_name_a_local_file` |
| When the doze.lock lock folder (`<home>/locks`) cannot be made, the request still succeeds, unpinned, with a note naming the folder; a tmp left beside a cached build is swept whenever that build is used | `child::tests::a_lock_folder_that_cannot_be_made_is_named`, `verified::tests::a_tmp_beside_a_cached_build_is_swept` |
| Parallel children filling one build take its file lock (`<build>.lock`) in turn, and one that finds it there once it holds the lock takes it as cached | `modules::tests::parallel_fills_of_one_build_all_end_with_it` (fails without the lock) |
| Children resolving different modules at once all save into one `doze.lock`: each re-reads it under a lock in the doze home and changes only its own pin | `child::tests::concurrent_saves_keep_every_pin` (fails without the lock) |
| A request that persists writes the pin and says "pinned … in doze.lock — commit the lockfile …" once, after the save (Go logged it after `Save`); a read command writes nothing and says nothing | `child::tests::a_persisted_module_request_pins_it_and_says_so_once` |
| A lock written by a newer doze is said with each resolve that reads it (Go's `loadLock`) | `child::tests::a_lock_from_a_newer_doze_is_said` |
| A relative artifact address is fetched from the registry base that served the index | `modules::gates_tests::a_relative_artifact_comes_from_the_base_that_answered` |
| An unpacked `bin` must be a real folder (a link out of the build is not taken); an archive that inflates past 4 GiB is refused | `archive::tests::a_linked_bin_and_an_inflating_archive_are_refused` |
| The cache keeps a `meta.yaml` as published, fields this doze does not read included | `registry::tests::the_cache_keeps_the_published_bytes` |

## The lock (`doze_fetch::lock`)

| Go test | Rust test |
|---|---|
| `TestLockRoundTrip`, `TestLockModulePinRoundTrip` | `tests/yaml_oracle.rs` (byte for byte against Go's yaml.v3: 1,320 scalars, 215 keys, three whole locks), `lock_tests::reads_what_go_writes` |
| `TestLockMissingFile` | `modules::gates_tests::a_missing_lock_reads_as_empty` |
| `TestLockDropsPreRedesignModuleEntries` | `lock_tests::reads_what_go_writes` (a versionless pin is dropped and marks the lock dirty) |
| `TestLockResolvedChangeResetsHashes` | `lock_tests::records_change_it_only_when_something_differs` |

## Where Rust differs from Go, on purpose

| Go | Rust | Why |
|---|---|---|
| A pin to another module protocol is an error ("run doze modules upgrade") | a pin to an older protocol (a lock written by the Go doze, protocol 1) is resolved again and replaced, with a note; a newer one says to update doze | the Rust doze speaks protocol 2 only; every Go project's lock would otherwise stop working on upgrade |
| Downloads run in the daemon | in `doze __fetch`, a child per request (`ChildDownloads`) | the daemon never holds an HTTPS client or its memory (PLAN.md weight rules) |
| The registry has no override | `DOZE_REGISTRY` (hosts, `file://` or directories) | tests, mirrors, and the Pages host while `registry.doze-dev.com` has no DNS answer; the built-in key still decides what runs |
| Fields of `meta.yaml` and the index outside what it reads are ignored on read | the same, and the cache keeps the published bytes | the module contract grows (`client`, `detect`); a newer reader finds them |
| Unpacked modes are masked with 0o777, so a 0666 or 0777 entry stays writable by everyone | the group and other write bits are cleared too (0777 becomes 0755) | the cache is 0755: anyone could otherwise change a binary in place and have doze run it |
| A manifest's absolute artifact URL may be `file://` wherever the manifest came from | only when the manifest or index itself is on this machine | a remote, unsigned manifest must not make doze read (and hash, or unpack) local files |
| The unpack folder is `<build>.tmp` | `<build>.tmp<pid>`, beside the build | parallel children must not share it |
| A `doze.lock` that does not parse is dropped and the resolve goes on | the child fails with the parse error, naming where | a lock that is half a merge conflict must be fixed, not silently replaced |
| A pin's version is joined into the cache path | a version that is not a plain dotted name (`/abs`, `../x`) refuses the lock | an absolute version replaced the whole path and ran a file from the repo |
| A development build writes `doze: dev` | never: only a released version is stamped | `dev` compares above every release as text and would stick |

Open, for later phases: `doze.lock`'s writer lock is the child's; `modules upgrade` (C2) must take the same locked merge (to be made the one public writer), and the lock key should come from the canonical path. A pin that says protocol 2 for a release that is protocol 1 is caught by the module handshake, not here (as in Go). `Meta.client` comes from the unsigned meta.yaml and is for display (its doc says so): `connect` takes its client from the signed module's hello. `file:///C:/…` on Windows is not yet read as a drive path.

A known limit, shared with Go (and one Go now meets): an offline Go doze, whose `newestCached` ignores protocol, may pick a protocol-2 build the Rust doze cached and fail its handshake.

## Live

`tests/live_registry.rs` (CI `os` job, `DOZE_LIVE_REGISTRY=1`): every module at https://doze-registry.pages.dev
(aws, kafka, and the engine modules for as long as the registry lists them) verifies with the built-in key, and each one's newest
build for the runner downloads, matches its checksum and signature, and unpacks to a plugin (macOS and Linux; the
registry publishes no Windows builds yet, so Windows checks the indexes). It fails while the live indexes have no seal, which
is what keeps a doze that asks for one from landing before the registry serves it. Until then
`DOZE_LIVE_REGISTRY=0 cargo xtask mac-check` leaves it out of a run on a Mac, which then does not
stamp that part for a push. Checked locally on macOS 2026-11-14: 8 of 8 (the
engine modules were listed then).

The same test resolves every module the way this doze will (`Modules::resolve`, protocol 2): it must take a protocol-2
release or say "no release of module … speaks module protocol 2 … it has to be published for this doze". **Every release
published today is protocol 1** (the Go doze's), so today every module says the second: protocol-2 releases come with the
M track (the Rust modules), and until they are published a project cannot run its modules on the Rust doze. This test
turns the day they are published into a visible change (it never takes a protocol-1 build).
