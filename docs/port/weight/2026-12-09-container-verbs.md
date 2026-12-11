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
