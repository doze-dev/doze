# Whether a stack has names

A stack has `.doze` names unless its doze.hcl says `names = false`. The set-up of the machine takes a password, so many a
machine is without it: a first `doze up`, a CI runner, a system doze cannot set up. A stack starts there all the same, at
127.0.0.1, and nobody is asked for anything.

Three things decide, in this order: what doze.hcl says, then doze-names' `Lead` (`doze-names/src/here.rs`):

1. **doze.hcl.** `names = false` in `defaults` is no names, on every machine. `names = true` is the same as no line.
2. **`DOZE_ZONE`.** `off` (`0`, `false`, `no`) is no names in this environment. `on` (`1`, `true`, `yes`) takes the machine as set
   up without a look: for a resolver doze does not recognise.
3. **The machine**: the system sends `.doze` to doze, and the network daemon's job there is for this doze
   home's registry. What stands on the machine is looked at, no name is asked for: none has been claimed yet.

What shows an address asks the same file (`Here`: the app, the live view, the containers' lists). It starts from `Lead` and
adds what only a list needs: whether the network daemon runs, and whether a name needs its port. So no list shows a name
where a stack was told there are none (`here_tests.rs`, `a_stack_and_a_list_are_told_the_same`).

## The cases

| The case | Names | What the person is told | Test |
|---|---|---|---|
| The machine is set up; no `names` line, or `true` | yes | nothing | `names_default.rs`, `a_stack_has_names_unless…` |
| Not set up: a first `doze up`, in a terminal, without one, or from the app | no: 127.0.0.1 | one line after the project's first `doze up`, with `doze dns-setup`; the doctor says it from then on. No question, no password. The app says it in its machine checks, not after an Up | the same; `doze-cli/tests/names_not_set_up.rs`, a whole start; `trust_hint.rs`, `a_machine_without_names…` |
| The set-up was declined, or taken off again (`doze dns-setup --uninstall`) | no: 127.0.0.1 | the same line, once | the same: doze keeps no note of a refusal |
| CI, a container, no terminal | no: 127.0.0.1 | the same line, once, in the log | the same |
| Linux without the set-up, or with a resolver doze does not know (dnsmasq, a plain resolv.conf) | no: 127.0.0.1 | the same line, once. `DOZE_ZONE=on` where the resolver was pointed at doze by hand | `a_stack_has_names_unless…` |
| Windows, where there is no set-up | no: 127.0.0.1 | nothing: there is no command to give | `trust_hint.rs` |
| Set up for another doze home (`DOZE_HOME`) | no: 127.0.0.1 | the same line | `here.rs`, `a_job_for_another_homes_registry…` |
| `DOZE_ZONE=off` | no: 127.0.0.1 | nothing, but for an app's `domains`, which are not served | `an_apps_domains_are_no_mistake…` |
| `names = false` | no: 127.0.0.1 | two blocks at one port are an error, and so are `domains` | `a_stack_has_names_unless…` |
| The set-up is done while the stack runs | at its next `doze up`, which restarts it: ".doze names were turned on or off" | that line | `a_stack_moves_onto_names…` |
| A shared container | the stack is told its name where the stack has names, else 127.0.0.1 and a port | as [shared.md](../containers/shared.md) says | `shared.rs`; `reached_tests.rs` |

The CLI, the daemon and the app read one config through one rule, so an app's `env`, a container's `env`, `doze url`, `doze env`,
`doze status` and the app's pages say the same address.

## Two blocks at one port

With names, two databases are both at 5432, and a doze.hcl need not say anything to keep them apart. A stack that would have
names and has none here is still to start, so its blocks are moved apart (`doze-config/src/spread.rs`): an app's port, a
service's and a `host_port` stay, then the others in the order of the file, a container's `port` blocks after every main port; the second to want a port gets the next one that no block
has or wants. A container's or a module's port below 1024 is moved too (80 is 8080): at a name doze's front door leads there, and on 127.0.0.1 a
Mac or Linux keeps those from its users. A port that another program has is passed over, and said; while the stack runs its
daemon's record (`run/ports.given`) says which each got, for they are not free then. The record stays when the daemon ends, and the
next one gives each block the same again unless another program has it by then, so taking a block out of doze.hcl moves no other: not even to the port it asks for, where whoever used the one that
left may still go. That is said, with what moves it (`host_port`, or `listen` for a module). `doze up` says each that moved. Its `url` and what other blocks read of it follow. `doze lint` says nothing: the
file has no mistake. With `names = false` it is an error, as it was.

Another project's block, or another program, at the port that a block keeps is still a refusal: that block fails, the rest of the
stack runs, and the reason names the port and says that `doze dns-setup` gives the block an address of its own. Names are what
lets two projects have the same ports.

## What the file says does not depend on the machine

`doze lint` finds the same on every machine: two blocks with one name, a stack called `containers`. So are two
blocks at one port: a `host_port` that another block has too is a warning, with a port that no block has, whether or not
this machine has names. With `names = false` in the file two blocks at one port are a mistake, said the same way.

## A stack that had no `names` line before 0.3.0

On a machine that is set up, its next `doze up` restarts it with names:

| | Before | Now |
|---|---|---|
| A container's or a module's address | `127.0.0.1:5432` | `db.shop.doze:5432`; nothing listens on 127.0.0.1 |
| An app's or a service's `port` | `127.0.0.1:3000` | its name, and `127.0.0.1:3000` too |
| A `port "web"` block of a container | `127.0.0.1:8025` | its container's name, and that port |
| A `host_port` | `127.0.0.1:18025` | its name, and `127.0.0.1:18025` too |
| `container.db.url`, `$HOST` and `$PORT` in `env` | 127.0.0.1 | the name |
| http and https | `http://localhost:3000` | also `http://web.shop.doze`, and `https://` where the authority is trusted |
| The authority's variables (`NODE_EXTRA_CA_CERTS`, …) | not given | given to apps |
| Data | | the same: it goes by the block, not by the address |

A tool set to `127.0.0.1:5432` by hand (a database client) needs the new address, a `host_port`, or `names = false`.
