## Core M1: the mariadb module, measured 2026-11-14, release, darwin/arm64

`doze-module-mariadb` 905,968 B, beside `doze-module-valkey` 888,128 B and `doze-module-temporal` 903,824 B built the
same way: no new dependency (the module runs the engine's own `mariadb` client, D6). The line for a module of this
kind is 1 MB until the modules plan sets per-module lines.
