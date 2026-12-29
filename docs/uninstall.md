# `doze uninstall`

It takes doze off a computer and stops before anything that is somebody's data. What a user needs to know is on the
website: [Uninstall](https://doze-dev.com/docs/help/uninstall/). This page has the rules it keeps and the unusual
cases, for whoever changes `crates/doze-cli/src/cmd/uninstall/`.

There is no record of an installation that could be wrong. It looks at what is there, so a run after one that was cut
short finds the rest.

## The rules

**Look, show, ask, do, say.** The look only reads. What goes and what stays is worked out from it by one pure function
(`steps.rs`), which `--dry-run`, the question and the run all use. The end says what is left.

**Data needs a yes of its own**: `--delete-data`, or the word `delete` typed at a terminal. `--yes` never gives it. A
backup is data, and has a line of its own, because it may be the only copy.

**Each file is judged by itself, right before it goes.** What proves that it is doze's is in `layout.rs`, and it is
what is in the file. The name alone counts only where nobody but doze gives such a name. A file that doze does not
know stays and is named. In the person's own `~/.doze` it goes with `--delete-data`; in another `DOZE_HOME` never.
Inside a project's `clusters/` and `logs/` files cannot be told apart, so those go whole.

**Nothing goes that was not shown.** After the answer it looks again. If something would go by then that was not in
the list, nothing is changed and it asks to be run again.

**Not knowing means keeping.** Every look has three answers: yes, no, and cannot be told.

**Never through a link, never into another disk.** A link goes as a link. A folder with a disk mounted in it stays
whole (`doze_os::fs::remove_whole` refuses it).

**A project's own folder stays**, also inside `~/.doze`: any folder with an `.hcl` file in it, and what a `data_dir`
or `home` points to.

**What another tool installed is that tool's.** For Homebrew and packages it prints the command.

## The steps

| | Step | Why here |
|---|---|---|
| 1 | the app is asked to quit | it would start projects again |
| 2 | projects down, the shared containers last | they use the engine and the names |
| 3 | one password: the engine's package on Linux, Docker's default, the names, helpers and certificate, the link in `/usr/local/bin` | undoing them needs records in `~/.doze` |
| 4 | the Docker context, the engine on a Mac, the login items: the app's, and the one that brings projects back after a restart | the person's own, no password |
| 5 | `~/.doze`, but not the data | nothing uses it now |
| 6 | the data, if asked for | as late as possible |
| 7 | the app, and doze itself | until here a second run needs them |

If the password is refused or Ctrl-C is pressed, it stops there and says what was done before. If a step fails, the
others are done all the same, the program stays so that it can be run again, and the exit code is 10. Root's script
says a word on a channel of its own when it begins, because `sudo` ends with 1 both for a wrong password and for a
script that failed.

## What stops it before it starts

- A project it cannot take down, for example because its `doze.hcl` was changed while it ran. It names the project,
  its process, and what to do.
- A backup or restore that is not finished. `doze backup` and `doze uninstall` each hold a lock (`locks/backup.lock`,
  `locks/uninstall.lock`) and look for the other's. A restore that was cut short has the old data in one file, and
  only doze can put it back: `doze restore --undo`.
- A disk that is full or read-only, since then it cannot keep a backup from starting meanwhile.

## When others use the same things

**The engine on Linux is one for the whole computer.** It and all of its data stay while anybody else is in the group
`doze-containers`, another doze home has projects, or the person has a `dzc` of their own, and also when that cannot
be found out. The person alone leaves the group. Root's script checks once more just before it removes anything.

**The engine on a Mac** is the person's. It stays, with its data, when they have a `dzc` of their own.

**Volumes made by `docker run` or Compose** are in the engine's data and go with it. It names the first ten before it
asks. If a volume belongs to a project that this doze home does not have, all of the engine's data stays.

**The names** stay while `dzc`, a standalone doze-cloud or doze-broker, or another doze home uses them.

**With a `DOZE_HOME` of its own** only that folder goes, and only if something in it shows that doze made it.

`doze containers uninstall` and `dzc uninstall` take only the engine away. With other users around they need
`-y --force` in a script, and they never delete data that is not one person's.

## Known limits

- A disk that is mounted while one folder is being deleted can lose files. Neither system can prevent that.
- The volumes of another doze home's shared containers cannot be told from this one's when doze does not know that
  home any more.
- On Linux an uninstall of a `DOZE_HOME` leaves its projects' volumes in the engine. The next one names them.
- On Windows it removes the names, the certificate and doze's files. `doze down` does not stop a project there yet, so
  end those first and delete `doze.exe` last.

## The tests

`crates/doze-cli/tests/uninstall*.rs`, one file for each subject: what runs, backups, disks, other users, what changed
meanwhile, odd names. `a_run_stopped_after_any_step_is_finished_by_the_next` cuts a run after every step.
`.github/ci/uninstall-as-root.sh` runs the whole command as root, in a container made for it with systemd inside; CI
runs it.
