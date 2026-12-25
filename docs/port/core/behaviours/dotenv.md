# `.env` (owner decision, 2026-12-25)

A project's `.env` is read in one way wherever doze reads one: by `env()` in doze.hcl, as an `env_file`, and by
`doze init` for a Compose file. The rule is `doze_os::dotenv::parse`.

## The file's text

| # | Rule | As in |
|---|---|---|
| D1 | A line sets a name: `NAME=value`. Space around the name and the value is dropped. A line with no `=`, with no name, or with a space inside the name sets nothing | all |
| D2 | `export NAME=value` is the same line | all but `docker --env-file` |
| D3 | Lines end in LF or CRLF; a byte order mark at the start is skipped; an empty line, and one whose first character is `#`, is skipped | all |
| D4 | Without quotes, ` #` (a space or a tab, then `#`) starts a comment. Any other `#` is part of the value: `COLOUR=#fff`, `PASSWORD=a#b` | Compose, python-dotenv |
| D5 | In single quotes the text is taken as it is, to the closing quote | all |
| D6 | In double quotes `\n`, `\r`, `\t`, `\"` and `\\` are the characters they name; any other backslash stays | Compose |
| D7 | A quoted value may go on over several lines (a private key); CRLF inside it is a line feed. After the closing quote only a comment may follow | Compose, dotenv |
| D8 | A quote that is not closed that way is text of its line, but for one pair around the whole value, which is dropped (`{"a":1}` in double quotes with its own unescaped) | doze's `env_file` before this |
| D9 | `NAME=` sets it to nothing, which is not the same as leaving it out | all |
| D10 | A name set twice has the later value | all |
| D11 | `$NAME` and `${NAME}` in a value are not filled in: the text is the value, so a password with a `$` in it needs no escape | dotenv for Node, Docker's `--env-file` |

## `env()` in doze.hcl

| # | Rule |
|---|---|
| D20 | `env("X")` is the environment's value; where the environment does not set X, what `.env` beside doze.hcl says (in a folder given with `-c`, the one in that folder); else the default, else nothing. A variable the environment sets to nothing is set |
| D21 | `.env` is read when `env()` first asks for a name the environment does not set, once for a load. Nothing else is taken from it: not `DOZE_VAR_<name>`, `DOZE_HOME` or `DOZE_ZONE`, and no app is given the file (`env_file` does that) |
| D22 | The loader reads it, so `doze lint`, `doze up`, a restart, the daemon and the app see the same value |
| D23 | A `.env` that is there and cannot be read is an error at the `env()` that asked: not allowed, not UTF-8, or no regular file (a pipe would hold the load up). A folder of that name (a Python environment) is as if there were none |
| D24 | The value is `env()`'s: secret when it goes through a `sensitive` variable, as before. No message quotes the file's text |
| D25 | `env("X")` with no default, set nowhere, is empty, as it always was; `doze lint` says so, and both places doze looked |
| D26 | An edit to a value a block reads is an edit to the block: `doze up` and `doze sync` see it. The app counts `.env` among the config's files when a config file calls `env()` |
