# Where doze keeps things

A list for users is on the website: [Files and ports](https://doze-dev.com/docs/reference/files-and-ports/). This page
says who writes what, and which rules keep it from being lost.

## In the project's folder

| | |
|---|---|
| `doze.hcl`, `*.doze.hcl` | the project. doze changes them only in `doze init`, `doze fmt` and for a `stack` line that a take-over writes: replaced whole, and never one that was saved since doze read it. Where a new file would not be the same one (a second name, another owner, an access list or attributes that cannot be carried over, a folder that hands a list down to every new file in it) or cannot be made (a folder that may not be written) it is written in place: the new text and line ends over all of the old, then cut to its length, so a kill between leaves only empty lines. A power cut in the middle of that can leave a mix of the old and the new text, and there is no copy then. A `doze.hcl.doze-PID` is the new file of a write that was killed; the next write clears it |
| `doze.lock` | the version and checksums of each module and download. To be committed |
| `.doze/state.json` | which tasks ran, with what result. doze ignores it for git |

## In doze's home

`~/.doze`, or `DOZE_HOME`. No other user of the computer can open it.

| | |
|---|---|
| `projects/<folder>-<hash>/` | one project's state, below |
| `projects/shared-<hash>/` | the same for the containers projects share, with their record `shares.json` |
| `backups/<stack>/` | what `doze backup` wrote and what a restore replaced. Never deleted by doze itself |
| `restores/`, `resets/`, `held/` | notes about somebody's data: a restore under way, a reset not finished, which folder has a container |
| `locks/` | files that are only locked, never read |
| `containers/` | the container engine's own: on a Mac its data too, on Linux that is `/var/lib/doze-containers`. `left-volumes.json` in it is the command's: whose each unnamed volume was that `rm` kept |
| `names.json`, `names.ports.json`, `routes.json`, `ca/` | names, their ports, the domains sent to doze, and the certificate authority |
| `modules/`, `downloads/`, `cache/`, `registry/`, `registry-seen` | what was fetched, and the newest index seen |
| `settings.json` | what `doze settings` set for every project |
| `after-restart.json` | what the login item did last: in which start of the computer, which doze it was, why the login shell did not answer, and why it could not go on. Never a value of the shell's ([restart.md](restart.md)) |
| `desk/`, `reports/` | the app's settings; what `doze bug` wrote |

## One project's state

The folder's name is the project folder's name and a hash of its path. `/tmp/x` and `/private/tmp/x` are two projects
for that reason, though on a Mac they are one folder.

| | |
|---|---|
| `project.json` | where the project is (its `doze.hcl`, also when `-c` named the folder), its name, and its folder's number on the disk, by which a moved folder is known. Also when it was last up and down, and who ended it ([restart.md](restart.md)) |
| `clusters/<name>/` | a block's own data, its `$DATA`. A container's volumes are in the engine instead |
| `clusters/<name>/first-start.json` | for a container: what each volume was first filled with, as hashes, whether it was ever ready, how far its first start came and on which ports it listened then ([lifecycle.md](lifecycle.md)) |
| `logs/<name>/` | what it printed |
| `run/doze.daemon.lock` | held by the daemon for its whole life, with its pid in it |
| `run/doze.ctl.lock` | held by `up`, `down` and other commands that start or stop the daemon |
| `run/doze.admin.sock`, `run/doze.pid` | how to reach the daemon |
| `run/backend-<name>.pid`, `.pids/` | the processes it started, for the next daemon if this one is killed |
| `run/doze.not-stopped` | the containers that the last daemon could not stop, for the next `doze down` ([lifecycle.md](lifecycle.md)) |
| `run/blocks.json`, `settings.prints`, `modules.pins` | what it started with, as prints and not as values, for `doze up` to compare |
| `run/places.json` | where each container's data is |
| `run/ports.given` | which port each block got without names |
| `run/came-back` | which blocks are off, pinned, or run without an address, for after a restart |
| `run/journal.jsonl`, `run/doze.log` | what happened and why; what the daemon did |

The path of the socket may have 103 bytes on a Mac, so a very long `DOZE_HOME` is refused with a message (DZ0703).

## Rules for data

People keep databases in here. A change to any code that writes, moves or deletes has to keep these:

- **Is a daemon running?** Only the lock says so. A pid file can be stale and its number another program's by now.
- **Written whole.** A record is written to a new file, flushed and renamed over the old one. One that cannot be read
  is an error with its path. It is never taken for empty and never written over. A `project.json` that is broken, and not
  only out of reach, is set aside as `project.json.bad` (then `.bad-2` and so on), and a new one is begun.
- **Unknown is not no.** A look that fails, a disk that is not plugged in, an engine that does not answer: the answer
  is "cannot be told", and then the data stays.
- **Never by name alone.** What is deleted is proven to be doze's by a label, a lock or its contents.
- **The permission first.** What a person agreed to delete is written down before it goes, so a run that was cut short
  is finished, and nothing else goes.
- **Nothing through a link**, and never into a disk mounted inside doze's home.
- **A newer file is refused.** An older doze that does not know something in a record says so and leaves it alone.

`doze_os::fs` has the functions that hold these rules (`remove`, `remove_whole`, `private_dir`, the atomic write). Use
them and not `std::fs::remove_dir_all`.

## Backup and restore

`doze backup` puts the blocks to sleep, copies their data into one plain tar file and wakes what was awake.
`doze restore` first makes a backup of what is there now, kept as `before-restore-….tar`, and then replaces it.
`doze restore --undo` goes back.

A database that is still setting itself up is never put to sleep for a copy. Named, it is refused; in a backup of the whole
project it is left out. One whose first start was cut off is copied only when it is named, and the output and the backup's
`manifest.json` (`unfinished`) say that it is not whole. One that may be whole, for its port is open but its `ready` check never
passed, is copied with the others, also while it runs. That is said too, and it starts again after the copy without a question. A backup of the project that left one of these out says which, and
ends with exit code 1; the file it wrote is good. A restore puts such a copy back as what it was: half made, and still not started by itself.

From before the first file is replaced until the last one is in place, a note in `restores/` says what is going on,
and nothing in any project starts on that data. If the restore is killed, the next doze that sees the note puts all of
the old data back. When it cannot, because the file is gone or broken, the note stays, and so does the block on
starting, until a person gives the data up with a reset or another restore. The table of every point where it can be
cut short is at the top of `crates/doze-backup/src/note.rs`.
