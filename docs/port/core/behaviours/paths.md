# Where a path in doze.hcl is relative to

Go had no stack-wide folder and let each attribute pick its own base. Here every relative path has one base, and this
table is the whole model. Tests: `crates/doze-config/tests/paths.rs` (difference 16 in `tests/differences.rs`).

The *config folder* is the folder that holds the config: the folder `-c` names, or the one the `doze.hcl` is in. Files
are discovered in that one folder, so the folder of the file that declares a block is the config folder today.

| Attribute | Relative to |
|---|---|
| `defaults { dir }` | the folder of the file that declares `defaults` |
| `dir` on an `app`, `service` or `task` | `defaults.dir` when the stack sets one, else the folder of the declaring file |
| a block with no `dir` | runs in that same base |
| `env_file` on an `app`, `service` or `task` | the block's resolved `dir` (not the declaring file's folder) |
| `run`, `setup`, `on_ready`, `stop`, `watch`, task `inputs` and `outputs` | the block's resolved `dir` |
| `env_file` on a `container` | `defaults.dir` when the stack sets one, else the folder of the declaring file: a container has no host `dir`, so its base is the stack's |
| `mount.source` on a `container` | the folder of the declaring file; `defaults.dir` does not move it |
| `tls.cert`, `tls.key`; an app's `cert`, `key` | the folder of the declaring file |
| `home`, `data_dir` | the config folder, not the folder the process starts in, so the CLI and the daemon agree |
| module paths (a postgres `source`) | the folder of the declaring file (`Instance.dir`); `defaults.dir` does not move them |

An absolute path stays as written.

## Expressions

`path.root` is the absolute config folder and `path.dir` the absolute folder of the file that declares the expression.
They are equal until a file can come from another folder. Both work in `variable` defaults, `locals`, blocks and module
bodies; `path.rot` is answered with "Did you mean path.root?".

## Missing folders and files

`doze lint` warns when a resolved `dir`, `env_file` or `mount.source` is not there (a warning, not an error: `setup`, or
another block, may make it). It says nothing of one that a task lists in its `outputs`, in whole or in part. A service that has a `download` and no `dir` runs where the download lands, so its `dir` is not checked.
`doze up` still says it before the start, after `setup` ran (engine.md P8).

## Not changed

A single file given to `-c` reads its `*.doze.hcl` siblings; a folder reads every `*.hcl`. The two are left as they
are: `-c <dir>` is the multi-file form the oracle corpus holds, and reading every `*.hcl` beside a `doze.hcl` would pick
up other tools' files (`.terraform.lock.hcl`).
