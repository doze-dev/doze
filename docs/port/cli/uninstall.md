# `doze uninstall`

One command that takes doze off a computer, and stops before anything that is somebody's data. What it takes away is what
it finds: there is no record of an install to be wrong, so a run after an interrupted one finds the rest and finishes it.

**Prior art.** `rustup self uninstall` says what goes and asks once, with No as the default. `colima delete` asks once for
the machine and again for the data. So: one list, one yes, the data asked for on its own, and the program last.

**Look, show, ask, do, say.** The look (`found.rs`) only reads. What goes, what stays and what is another tool's to remove
is one pure function of it (`steps.rs`), which `--dry-run`, the question and the run all use. `--yes` answers the first
question and never the second: data goes for `--delete-data`, or for the word `delete` typed in a terminal. It prints the list
all the same, on standard error, but with `--json` or `--quiet`.

**The rule behind it:** delete only what doze can show it made, name it beforehand, and when in doubt keep it and say so.

- **Each file is judged by itself, right before it is deleted**, by one walk for every home (`doze_os::fs::remove`). A folder
  goes only when it is empty by then. So a file that came while the password was asked stays, and is named.
- What shows that a file is doze's is in `layout.rs`: a record by the keys doze writes, a certificate by its maker, an
  unpacked download by the checksum noted when it was complete (what came later is not of it), a module build by its marks and its
  program's name, a lock by being empty. A name alone counts only where doze alone gives it. What is not shown to be doze's stays
  and is named. In the person's own `~/.doze` it goes with the data, when that is asked for; in another `DOZE_HOME` never.
- A download's files are all judged before the first goes: removing one changes the date of the others it is a hard link of. A
  download that is all doze's is renamed `.going-<key>` first, so that a run which is killed among them is finished by the next.
  In one with something of a person's in it, a file that was doze's then goes as long as its text is as it was; a run killed
  there leaves the rest, named as files doze does not know.
- A bug report is doze's while its date is the one in its name, which `doze bug` gives it. People are asked to add to it.
- **A project's folder** is taken apart by `in_project.rs`: what the daemon writes at its top and in `run/` is known by name, and
  the rest is named as the person's. `clusters/` and `logs/` go whole, for an engine's files cannot be told from others. The folder
  is renamed `.going-<project>` first; its record and the daemon's lock go last, so a killed run leaves a mark that the home is
  doze's (`ours.rs`). One with a file that stays keeps its name.
- **A project's own folder in the home stays** (`own_folder.rs`): one with any `*.hcl` file anywhere in it, for doze reads them
  all, or a `data_dir`'s records outside `projects/`. Doze did not choose that place. The home itself may be a project's source:
  what is not doze's in it is the project's then.
- **A backup is the person's data**, told by its manifest (`backups.rs`), in every home. Each is listed by project, goes only for
  `--delete-data`, and only when it was there at the yes. One that
  begins as a backup and does not read is named as such, with why. A link at `backups` or `backups/<stack>` is somebody's own,
  for it is the only word of where they are. A `.tar.part` that nobody writes any more is doze's.
- A home that is not the person's `~/.doze` is touched only when something in it shows that doze made it (`ours.rs`): a project's
  record, the registry of names, the engine's record, a doze certificate or a backup.
- **Nothing is deleted whole but by `doze_os::fs::remove_whole`**, and it refuses a folder with a disk in it. What is mounted is
  the system's list of mounts (`disks.rs`), not a device's number: a bind mount on Linux has the number of the folder around it.
  The walk that goes file by file stops at a disk too. `Files::keep_disks` takes what has a disk in it, or is on one, out of
  every list of what may go, so it is said before the question; one that is mounted after the yes is a failure and is named. A
  disk that is mounted while one folder is being deleted can still lose files: nothing on either system prevents that.
- **Nothing goes that was not shown as going.** The steps of the look after the yes are compared with the ones that were shown
  (`Steps::not_in`): one more, and nothing is changed. For the word `delete` the data is looked at right before that question, as
  it would be deleted. The home's files are compared one by one when they go. A part that turns up while the steps are done stays.
- Of the engine's data folder only what the engine writes goes (`engine_data.rs`), for `DOZE_CONTAINERS_DATA` may name any.
- The engine's data on Linux is deleted by doze's own script, never by a package's purge. It looks for a mount at or under the
  folder first, before anything is removed, and once more before it deletes.
- **A look that fails is not an empty answer.** What decides that something is deleted has three answers: yes, no and cannot be
  told, and the third one keeps. So for who is in the group (`getent`), what is installed (`dpkg-query`, `rpm`), what is mounted,
  the engine's record, Docker's config, the certificates and their history, who uses the names, and what is in a folder.
- A `Doze.app` is doze's by its bundle id. The record of Docker's default is believed only where it agrees with this engine's
  own socket. The trust goes by the certificates alone (`ca_roots.rs`), so a broken key hides nothing; a certificate that
  cannot be read keeps `ca/`, and that is said.
- A link goes as a link. What it leads to outside the home stays and is named.
- The look wakes nothing: it asks the engine only while its daemon runs, told by its lock, never by a connection. Only with
  `--delete-data` on Linux it asks whose the volumes are, which may start the engine's daemon, and no container. A lock's
  file is opened so that a pipe there is not waited for.

| # | Step | Whose it is | Why here |
|---|---|---|---|
| 1 | The app is asked to quit | `app.rs` | It starts projects and the engine again |
| 2 | Projects down, the shared containers' daemon last | `cmd/down.rs`, found by `found.rs` and `daemons.rs` | They use the engine and the names; the shared daemon serves the others |
| 3 | One password: the engine's package (Linux) and then Docker's place given back, the names, helpers and trust, the link | doze-containers-cli `leaving.rs`, doze-doctor `leaving.rs`, doze-names `remains.rs` | The undo needs records in `~/.doze`, so before it goes. A closed prompt is a no, and little has gone by then |
| 4 | The Docker context, the engine's job and copies (Mac), the login item | doze-containers-cli `leaving.rs`, doze-os `autostart` | The person's own files; no password |
| 5 | `~/.doze`, but the data | `files.rs` | Nothing uses it any more |
| 6 | The data, when asked for | `files.rs` | As late as it can be |
| 7 | The app, then doze itself | `programs.rs` | Until here a second run needs them |

**Root's script** runs each part in a subshell of its own, so one that fails does not stop the next. What came of each is
not read from the script: the machine is looked at again. The link is its last part, and only when all before it is well.

**What runs.** The home's own projects are known by their folders. One whose doze.hcl has a `data_dir` or `home` of its own is
found by its daemon: a process of this user's (`Host::processes`), its file read in its own environment, and proven by the lock
in the folder that file names. One that holds a name in the registry counts too. If one cannot be told, uninstall refuses,
names it with its pid, and says the two ways out: the doze.hcl as it was and `doze down`, or `kill`. A project of another home
is said to be of it. The look is made again after the yes, once root is done and before the engine of a Mac goes, and just before the files go:
whatever started meanwhile stops it there, "still in use". On Linux the engine goes in root's script, so the script looks for
itself right before that part (`root.rs`, `unless_used`): the locks of the homes' projects, the app and the backups, by
`flock`, and a daemon of this person's by its arguments. Without `flock` the engine stays. Of the data only what was there at the yes goes, each project while its daemon's lock is held.

**A backup or a restore holds `locks/backup.lock`** of the home from before it stops anything, wherever its file goes, together
with the others; an uninstall holds `locks/uninstall.lock` from the yes to the end. Each takes its own first and then looks for
the other (`doze_os::copying`), so of two that begin at once one gives way. The system lets go of a killed one's. A doze from
before these locks is seen by what it leaves on the shelf.

**One that is not done** refuses the uninstall in the same way as what runs (`not_done`): a note in `restores/` that is not
placed or does not read, a held `restoring.lock`, a `.tar.part` that is being written. Uninstall does not finish a restore
itself: that takes the engine and the project's own file, and may fail, while stopping loses nothing. For the person's own
`~/.doze` the other homes are asked too, as the program and the engine go. The note of a restore that is over stays and
goes with the projects' data. What a copy leaves in an engine that stays (the image `doze-copies-a-volume`, a few hundred
bytes) is left there.

**The engine's folder as a link** (a Mac) is no step of anybody's: `doze uninstall` and `doze containers uninstall` both say
where it leads and the command that puts it right, and leave the engine as it is.

**A step that fails** is kept for the end, with what to do, and the exit code is 10. What a second run would need stays: the
records of what was not undone, and the program. A password that is not given or Ctrl-C stops there; run it again to go on.

**Whether root's part began** is not told by an exit code: sudo ends with 1 for a refused password and for a script that did.
The script says a word first, on an output of its own (`doze_os::privilege::begun`), for `doze`, `dzc` and the system's prompt
alike. No word is a no (`Refused::before_root`).

**Where it can be refused, fail or be cut off**, and what is gone by then. Every step that is done is printed with a ✓; a run that is
stopped repeats them, also with `--quiet` and `--json` ("done before that: …", or "nothing was changed").

| Where | Gone by then | What it says | Test |
|---|---|---|---|
| The look: something runs that cannot be told, or a copy is not done | nothing | who, and what to do | `uninstall_running`, `uninstall_backups` |
| No terminal, no to a question, no to the data that `--delete-data` asked for | nothing | "nothing was changed" | `uninstall` |
| The look after the yes: something started, or would go and was not shown | nothing | what, and to run it again | `uninstall_running`, `uninstall_meanwhile` |
| The home cannot be written to; a backup began | nothing | why | `uninstall_backups` |
| The app does not quit, or a project does not go down | the projects before it; the names, once the password is given | "still in use"; the engine, all files and the programs stay | `uninstall_running` |
| The password: refused, closed, nobody to ask, no `sudo` | the projects are down; on a Mac maybe the trust in the certificate, for macOS asks for that first | what was done before | `a_sudo_that_refuses_is_a_no_and_takes_nothing`, as root `a_sudo_that_refuses_deletes_nothing` |
| Root's script: the engine's guard says no (in use, a member, a volume, a mount, or it cannot be told) | the names; not Docker's place, the engine or its data | what keeps it | `uninstall_users`, `uninstall_meanwhile`, `uninstall_disks` |
| Root's script: one part fails | the other parts, but the link; then all that needs no password | each part that is still here, and why. While the engine's data is, the projects' records stay too | `uninstall`, `the_projects_wait_for_the_engines_data` |
| Root's script is killed, or the computer goes off | the parts before | nothing can be said; the next look finds the rest. The hosts file is written only when it is as it was read, and a whole copy takes its place | `a_run_stopped_after_any_step_is_finished_by_the_next` |
| Something starts while the password waits | root's part, but the engine (Linux) | "still in use"; nothing more goes | `uninstall_meanwhile` |
| The engine of a Mac does not go | root's part, with Docker's place | why; its data and copies stay, the rest goes | `uninstall_running` |
| A file or a project's folder does not go, is in use or is new | all that did go | each by its path; the program stays | `uninstall_running`, `uninstall_projects` |
| Ctrl-C after any step | the steps before | "done before that: …" | `a_run_stopped_after_any_step_is_finished_by_the_next` |
| The last look finds something back, or the program does not go | the rest | what, and the program stays | `uninstall_meanwhile` |

**What stays, and is said**: the data, with where and how much; `.doze/` and `doze.hcl` in the projects; what Homebrew or a
package put there, with its command; the names while `dzc`, doze-aws, doze-kafka or another doze home uses them; the Docker
context while docker uses it. "Yours to do" is printed on every ending. None of this is a failure.

**The engine is one for all of a Linux machine.** The other members of the `doze-containers` group, and a `dzc` that is not the
engine's own, are its other users. So is another doze home with
projects: `~/.doze/homes` has each home that made names or prepared a container. While there are any, the engine, its data and the group stay, whatever was asked; this
person alone leaves the group, and their Docker context goes, unless their own `dzc` or other home needs both. Members are read from the
group's list and from everybody's primary group; a `getent` that fails or says nothing keeps all of it, with the reason. A
directory service that does not list its users can still hide a primary group. Docker's default place is the machine's: it
stays, with the command that gives it back. Root's script reads the group
once more, and ends for a member who was not there at the look.

**Whose volumes the engine has** is asked before its data goes (`volumes_of.rs`): each has its project's name in the label
`dev.doze.stack`. The engine answers, or its own record does when it sleeps; where only root may read that, root's script looks. A
volume of a project that this home does not have keeps all of the data, and so does a look that fails. The volume's other label is a
number that only its own home's record knows, so whose a volume of `shared` is cannot be told from the engine: it counts as this
home's. The names of volumes without the label are said before the question, on a Mac too, where the engine is asked while it
runs and its record is read otherwise.

**Root sees less than the person in some homes** (a network disk, a folder mounted with FUSE). So root's look opens each folder that
it judges by: one that does not open, and is not shown to be gone, keeps the engine.

`doze containers uninstall` makes the same look for users (`users.rs`): it names the others,
wants `-y --force` where nothing is asked, and never deletes data that is not one person's. On a Mac each person has an engine, and
the other user is a `dzc` of theirs. It is looked for on the computer (`leaving.rs`, `own_dzc`): the engine's record names it only when it
set an engine up, and with a folder that goes at a `brew upgrade`. The other way round `dzc uninstall --delete-data` refuses while Doze uses
the home, on both systems (`of_doze.rs`): Doze runs in it, or is on the computer and the home is `~/.doze` or has projects or the
app's folder in it. Doze is looked for where a terminal, its installers and packages put it, where the engine's record says it
installed from, and where it last used the names. Records of a place where it is gone count for nothing. With no Doze found, projects
that are left are named before the question.

**On a Mac Docker's place is given back before the engine goes**, and on Linux after. The engine of a Mac goes as the person, after
root's one password, so a refused password leaves both. Given back last, the place would need a second password. When the engine then
stays for some other reason, the place is given back all the same; `doze containers default` takes it again.

**With a `DOZE_HOME` that is not the person's own `~/.doze`** only that home goes, with its projects, engine and names. The
app, the link, the login item and the program belong to the own home.

**On Windows** there is no engine, link or app to take away, a running daemon cannot be stopped yet and a program cannot
delete itself: the names and the home go, and the rest is said.

**Release note:** `doze uninstall` takes doze off your computer in one go, and asks before it touches your data. `doze
dns-setup --uninstall` now takes the `/usr/local/bin/doze` link away too.

**Proof.** `tests/uninstall.rs` holds what is found times what is asked, a second run, a stop after every step and each
failure, in a sandbox; `tests/uninstall_keeps.rs` what stays and is said (`layout_tests.rs` file by file); `tests/uninstall_users.rs` who else uses the engine, and looks that fail; `tests/uninstall_backups.rs` backups, restores and changed files, in both homes; `tests/uninstall_disks.rs` a disk of
the test's own in each place; `tests/uninstall_running.rs` what runs, with real
daemons; `tests/uninstall_meanwhile.rs` what starts at each moment after the yes; `tests/uninstall_projects.rs` a project's folder;
`tests/uninstall_odd_names.rs` names and files that would steer a shell, a terminal or doze. Every root script is run with paths a shell would act on (`hostile_tests.rs` in doze-names, and beside each). `tests/uninstall_as_root.rs` does it for real as root in a throwaway Linux container
with systemd, which `.github/ci/uninstall-as-root.sh` makes and CI's `check` runs.
