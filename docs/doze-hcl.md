# Reading doze.hcl

What a person can write is on the website: [doze.hcl](https://doze-dev.com/docs/reference/doze-hcl/) and [Values and
functions](https://doze-dev.com/docs/reference/expressions/). This page has the rules behind it that `crates/doze-hcl`
(the language) and `crates/doze-config` (its meaning) keep.

## The language

`doze.hcl` is HCL, as Terraform reads it: the same expressions, templates, conversions and functions. The parser is
the `hcl-edit` crate with [patches of ours](../vendor/hcl-edit/PATCHES.md); the values and functions are ours, written
to give what HashiCorp's Go libraries give. About 5,000 recorded answers of those libraries are in
`crates/doze-hcl/testdata`, and the tests compare with them. The few reviewed differences are in
`known-differences.json` there, and one that starts to match fails the test.

Four differences are on purpose, and they are limits. A number's exponent stops at about 10^±39,000. A width in
`format` is at most 1,000,000, `indent` makes at most 64 MiB, and nesting in JSON and in regular expressions is
bounded. Without them a short file could take the memory or the time of the whole computer. No input may panic: every
parser has a fuzz target.

## The files

`doze` looks for `doze.hcl` here and in the folders above. Beside it, `*.doze.hcl` belong to it too. With
`-c <folder>` every `*.hcl` in that folder does. A folder given that way reads more, because a plain project may have
other tools' `.hcl` files beside its own.

A file is read twice. The first pass takes the shape (which blocks, which names and types) and asks no module and no
other program. `doze lint` ends there. The second, in the daemon, has the modules' answers and the addresses, and
fills in what blocks read of each other.

`doze lint` never uses the network and writes nothing. It names a `watch` or `inputs` pattern that matches no
file. It checks a module block's arguments from the module's documentation that is already here, and says which modules
it could not check. `doze lint --modules` runs the modules, and may fetch and pin them.

## What a relative path starts from

| Setting | Starts from |
|---|---|
| `dir` in `defaults` | the folder of the file that says it |
| `dir` in an `app`, `service` or `task` | `defaults.dir`, else the folder of its file |
| `run`, `setup`, `on_ready`, `stop`, `watch`, `env_file`, a task's `inputs` and `outputs` | the block's `dir` |
| `env_file` in a `container` | `defaults.dir`, else the folder of its file |
| a container's `mount`, certificates and keys, a module's paths | the folder of its file; `defaults.dir` does not move them |
| `home`, `data_dir` | the folder with the config, so that the command and the daemon agree wherever they are run |

`path.root` is the folder with the config, `path.dir` that of the file. A `dir`, `env_file` or `mount` that is not
there is a warning in `lint`, since a `setup` may make it.

## `.env`

`env("X")` is the environment's value. Where the environment does not have X, the project's `.env` is asked, then the
default. The same reader serves `env_file` and `doze init` (`doze_os::dotenv`):

- `NAME=value`, with or without `export`. Later lines win. `NAME=` sets it to nothing, which is not the same as unset.
- Without quotes ` #` starts a comment, and any other `#` is text: `COLOUR=#fff`.
- Single quotes take the text as it is. In double quotes `\n`, `\r`, `\t`, `\"` and `\\` have their meaning. A quoted
  value may have several lines.
- `$NAME` is never filled in, so a password with a `$` needs no escape. Compose does fill it in.

Nothing else is taken from `.env`: not `DOZE_HOME`, not `DOZE_VAR_…`, and no program is given the file. One that is
there and cannot be read is an error, and no message quotes what is in it. An edit to a value that a block reads
counts as an edit to the block.

## Secrets

A value from a `sensitive` variable is marked, and so is every value made from it. The loader notes how each text was
written (`shown.rs`), and whatever shows a text of a block shows that.
[containers.md](containers.md#url-and-values-that-are-secret) says which commands give the value itself.
