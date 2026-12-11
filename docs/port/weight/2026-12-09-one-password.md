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
