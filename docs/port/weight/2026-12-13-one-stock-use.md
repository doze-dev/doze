## The engine's stock is folded once, and every surface reads owner and used_by (2026-12-13, branch `one-stock-use`), release-doze

The hub, the terminal UI and the command read the engine's stock from its events (doze#356, engine 0.1.7) instead of
asking again: one fold in doze-containers-view (`fold.rs`) applies `Image`, `ImageRemoved`, `Volume`, `VolumeRemoved` and
`Disk`, the hub and the TUI subscribe from the snapshot's `seq`, and the ad-hoc re-reads and the 2 s `engine.status`
footprint read are gone. A container's stack comes from its `owner` and an image's users from its `used_by`, so the
re-derivations from labels on each surface are deleted. No package is added.

| | main `113fddf76` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (zig as the linker, `release-doze`, each side in its own target dir) | 10,482,304 B | 10,486,816 B | +4,512 B (+0.04%) |
| sections, aarch64 Linux (Lima; the file moves in 64 KiB pages and did not) | `.text` 5,222,044 B | 5,224,732 B | +2,688 B, `.eh_frame` +1,264 B |
| packages | 225 / 240 | 225 / 240 | 0 |

Where it goes: the fold and its event cases, the subscription from `seq` with the reconnect re-read, and `owner` and
`used_by` read where labels were parsed before; the deleted re-reads and re-derivations take some back. Idle it costs
less than before: while the containers page is shown, the app sent one `engine.status` per stats sample (10 in 20 s)
on a second connection, and now sends none; hidden, none before and after. No timer or thread is added.

CI's `weight-doze` on this branch over main `a978e6de6` (after #361, CI: 10,494,616 B) measured 10,499,496 B,
+4,880 B, so the line moves from #361's 10,495,000 B to 10,503,000 B: 3,504 B over the measured figure, which also
holds the next PR's +16 B.
