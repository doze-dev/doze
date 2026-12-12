## Why a container stopped (2026-12-12, branch `ct-why-stopped`), release-doze

When a container fails, the live view's details (`doze containers top`, built into doze) now say why it stopped: the
cause in words, the log line that shows it, and the fix to copy (`doze-containers-view::why`, `why_read`, `why_fix`,
shared with the app). The rules match the images' own wording (Postgres, MySQL and MariaDB with no password, a
variable said missing, port in use, `exec format error`, command not found, permission denied, out of memory), so
the size is mostly the words and the fixes. The terminal UI reads a failed container's last 60 lines once when its
details open (`container.logs` without follow: it wakes nothing). No package is added.

| | main (queue run of #333, CI) | this branch (CI) | change |
|---|---|---|---|
| file, x86_64 Linux (`release-doze`, CI's weight-doze) | 10,255,160 B | 10,299,560 B | +44,400 B |
| file, darwin/arm64 (`cargo xtask weight doze-cli`, main `4af3904b9`) | 6,822,336 B | 6,838,784 B | +16,448 B (one 16 KiB page; `__text` +3,276 B) |
| packages | 225 / 240 | 225 / 240 | 0 |

On main with #341 (its queue run: 10,293,576 B, line 10,295,000 B) this was about 10,338,000 B. Rebased on main
with #338 (its CI build: 10,304,520 B, line 10,307,000 B) it is about 10,349,000 B, so the line moves to 10,355,000 B.
Nothing runs while idle: the reading happens only when a failed container's details open.
