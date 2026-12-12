## netd translates UDP (2026-12-12, branch `reach-netd-udp`, #340), release-doze

Step 6 of the reachability note (docs/port/names/reachability.md): the macOS network daemon translates UDP as it
does TCP (`nat_udp.rs`), answers a port nobody registered with an ICMP port unreachable (at most 100 a second), turns
round ICMP errors about translated packets, and passes UDP fragments; its table reads the `N/udp` keys. The daemon is
the `doze` binary run as the helper, so it is counted in doze-cli. No package is added.

| | main `cb40959e9` | this branch | change |
|---|---|---|---|
| file, x86_64 Linux (CI's `weight-doze`) | 10,304,520 B (#338's run) | 10,312,744 B (#340's run on main) | +8,224 B (+4,176 B on #338's old base) |
| `__text`, macOS arm64 (`size -m`, release-doze) | 5,009,352 B | 5,012,300 B | +2,948 B |
| file, macOS arm64 | 6,838,880 B | 6,838,912 B | +32 B |
| packages | 225 / 240 | 225 / 240 | 0 |

The rise is the UDP path, the unreachable built in the read buffer, the ICMP error rewrite and the rate limit. It is
5,744 B over the line of 10,307,000 B, so the line moves to 10,315,000 B. Nothing new runs while idle: the daemon's loop is
the same loop, and a datagram costs what a TCP segment does.

Rebased on main `d3c795836` (#347's queue run: 10,372,056 B), the same +8,416 B gives about 10,380,500 B, and the line moves to 10,386,000 B.
