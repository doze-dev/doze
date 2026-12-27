# Take doze off a computer

```sh
doze uninstall --dry-run      # what goes and what stays, changing nothing
doze uninstall                # show it, ask, and do it
doze uninstall --delete-data  # the databases, images and volumes too
```

It lists what it finds, each file and folder by its name, and asks before it changes anything. Then it takes your running
projects down and removes, of what is there:

- doze as Docker's default, and its Docker context (what was the default before is put back);
- the container engine (on Linux only when nobody else on the computer uses it, see below);
- the `.doze` names: the helpers, the look-ups and the trust in doze's certificate;
- the link `/usr/local/bin/doze`, and the start at login;
- the Doze app, which it asks to quit first, and the `doze` program. An app in `/Applications` is every user's on that Mac;
- what doze wrote in `~/.doze`, but your data.

**Your data stays** unless you ask: with `--delete-data`, or by typing `delete` when it asks. `--yes` never answers for
it. The end says where the data is and how much there is. `doze.hcl` and `.doze/` in your projects' folders always stay.

**A backup is your data.** What `doze backup` made stays, and the list says how many there are of which project and where.
With `--delete-data` they are a line of their own, for a backup may be the only copy of its data:

```
2 backups   2 of shop: ~/.doze/backups/shop (1.2 GB); a backup may be the only copy of its data
```

Copy the ones you want to keep to another folder first. Where `~/.doze/backups`, or a project's folder in it, is a link, only
`--delete-data` takes the link. The backups it leads to stay, and the list says where they are.

A backup that this doze cannot read, for a newer doze made it or it is damaged, is listed by its name with the reason. It may
be the only copy of its data all the same.

**A backup or a restore that is not done stops the uninstall**, before anything is changed. While one runs, wait for it,
wherever its file goes (`doze backup --to`). One that you start while doze is being taken away is refused. A
restore that was stopped halfway has your old data in one file, and only doze can put it back: run `doze restore --undo` in
the project's folder, as the message says, or `doze reset` if you want none of it.

**Data and source that are not in doze's own places stay**, also with `--delete-data`: what a link in `~/.doze` leads to, and a
folder that a project names as its own `home` or `data_dir`. That holds inside `~/.doze` too: a folder that has a `doze.hcl`,
or any other `.hcl` file, in it stays whole, and so does such data. With such a file right in `~/.doze`, all that is beside it
and is not doze's stays. A project like that is taken down when it runs, and the list says where its data is. Doze keeps no list of the
ones that are not running, so look for `data_dir` in your `doze.hcl` files.

**A file that doze does not know stays**, wherever in `~/.doze` it is: a script of yours in `bin`, a PDF in `cache`, a key
beside doze's in `ca`. Doze looks at each file just before it deletes it, and goes by what is in the file and not only by its
name. A bug report that you added to is yours as well. What stays is named, before and after. In your own `~/.doze` these files count as data, so `--delete-data` takes them too.

**In a project's folder** (`~/.doze/projects/<project>`) a file of yours beside doze's, or in its `run` folder, is named and
treated the same. Not so in `clusters` and `logs`: those are the databases' own files and what they wrote, which doze cannot tell
from others, so everything in them goes with the project.

**A disk mounted in `~/.doze` is never emptied**, wherever in it and whatever you ask for. The project, backups or folder that
has the disk in it stays whole, and the list says so before you answer. Unmount the disk and run it again if you want the
rest of that folder gone.

**Only what the list shows goes.** When you have answered, doze looks once more. If something would go by then that was not in
the list, or was in it as staying, nothing is changed and you are asked to run it again: somebody stopped using the engine,
say, or you made another volume while the question waited, or the volumes that were listed can no longer be.

**What runs keeps its files.** If the app or a project starts while the question or the password waits, doze stops, names it
and leaves its files, and the container engine with its volumes. The names may be off by then, for the password was for them
too: `doze dns-setup` puts them back. A project that doze cannot take down is named too, and nothing is changed until you have.

**One password** at most is asked for, for the parts that need an administrator. Run it without `sudo`: with `sudo` in front
it still works as you, and `sudo` may ask a second time. On a Mac, macOS may also ask in its own
window whether to stop trusting the certificate. Close either, or let `sudo` refuse the password, and it stops there:
nothing more is deleted, and it says what was done before that. Often that is only that your projects are down.

**What another tool installed** is that tool's to remove, and you are told the command: `brew uninstall --cask doze`, for
one. The names stay while `dzc`, doze-cloud's or doze-broker's own program, or another doze home uses them; so do their files in
`~/.doze`, the certificate among them. A Docker context that docker uses now stays, and you are told how to change it. That is the
one in docker's configuration, which every shell uses, and the one in this shell's `DOCKER_CONTEXT`. Docker does not remove a context
that `DOCKER_CONTEXT` names, so unset that first.

**A project of another doze home** that runs is taken down too when your own `~/.doze` goes, for it uses the same program.
The list says which home it is of, and its data stays there.

**With a `dzc` of your own on a Mac**, the container engine and all of its data stay, also with `--delete-data`, whichever of the two
set the engine up. Doze looks for it on your `PATH`, in `~/.local/bin` and in Homebrew's folders. Remove `dzc` first if you want the
engine gone.

**On Linux there is one container engine for the whole computer.** While another doze home of yours has projects, or others are in the `doze-containers` group, or you
have a `dzc` of your own, the engine and all of its data stay, also with `--delete-data`, and the list says who uses it.
When doze cannot find out who else uses it, that counts as somebody: all of it stays, and the list says what could not be
read. Doze takes you alone out of the group, and your Docker context goes; with a `dzc` or another doze home of your own both stay,
as they need them. Somebody who joins the group while the password waits counts too. Doze's place as Docker's default is the whole computer's, so it stays with the engine, and you are given the command
that puts back what was there.

**Volumes that no project of doze made**, but `docker run` or Compose did, are in the engine's data and go with it. Doze says how
many there are and names the first ten before it asks you about the data. When the engine cannot be asked, it says that, and
that there may be some. `docker volume ls` shows all of them.

With `--delete-data` doze also asks the engine whose volumes it has. When one belongs to a project that is not of this doze home,
all of the engine's data stays, and the list names the project and the command that deletes the data once nobody needs it. The
same goes when that cannot be told. Doze knows of a `DOZE_HOME` from the first time a project with a container ran in it.

`doze containers uninstall` (and `dzc uninstall`) takes the engine itself away, for everybody. It names the other people
and doze homes first and asks; `-y` alone is not enough then, it takes `-y --force`. Their images and volumes it never deletes: with others on
the computer, or when that cannot be told, `--delete-data` is refused; so it is with another doze home that has projects, and for
`doze containers uninstall` with a `dzc` of your own, on a Mac too. `dzc uninstall --delete-data` is refused while Doze uses that
doze home, for your projects' data is in the engine: run `doze uninstall` first. If no Doze is found and projects of it are still
there, they are named before anything goes. With `--force` nothing is asked, and it still names them.
It waits for a backup or a restore too, and removes nothing beside one.

On a Mac `doze containers uninstall --delete-data` deletes what the engine wrote in its data folder and nothing else: a file of
yours in there stays and is named. With a disk mounted in the folder it removes nothing until you have unmounted it.

A disk mounted at `/var/lib/doze-containers`, or under it, is never emptied: with `--delete-data` doze looks for one first, and
removes nothing until you have unmounted it. Where that folder is a link, the link goes, and you are told where the data is.

**In a script**, `doze uninstall --yes` asks nothing. It prints the same list to standard error before it starts, so a log says what
`--delete-data` deleted. With `--json` the list is in the document alone, and with `--quiet` it is left out. Without a terminal and
without `--yes` nothing is changed.

**On Linux your own lines in `/etc/hosts` are never at risk.** Doze writes a whole new copy beside it, `/etc/hosts.doze`, and puts that in
its place. In a container `/etc/hosts` cannot be replaced, so doze writes it in place and keeps the copy until that is done.

**If `~/.doze/containers/engine` is a link**, the engine stays, because doze deletes nothing through a link. You are given the
command that moves the engine's files, and nothing else that is there, back in its place; after that `doze uninstall` takes them.

**If the disk is full or read-only**, doze cannot keep a backup from starting meanwhile, so it changes nothing and says why.

If something cannot be removed, the rest is done all the same, and the end says what is left and what to do (exit code
10). The doze program stays then: run `doze uninstall` again and it finishes. With nothing left it says so.

**A project that doze cannot take down** stops all of it before anything is changed. That happens when its `doze.hcl` was
changed or deleted while it ran. Put the file back as it was and run `doze down`, or end it with the `kill` command you are
shown.

**With a `DOZE_HOME` of its own**, only that folder goes, with its projects and engine, and only when it is shown to be
doze's by something that doze wrote in it. Otherwise all of it stays and you are told. A file in it that doze does not know
stays too, also with `--delete-data`, and is named for you to look at. That goes for a file in a project's folder as well. A run that was stopped halfway is finished by the
next, as in your own `~/.doze`.

**What it cannot tell.** The containers that projects share are called `shared` in every doze home. So on Linux the volumes of
another home's shared containers count as this home's, when doze does not know that home any more: you deleted its folder, or took
it out of the list of homes. An uninstall of a `DOZE_HOME` leaves the volumes of its projects in a Linux machine's engine; the next one names them
and leaves the engine's data to you. What is made in the engine while the password waits goes with the rest.

**On Windows** the names, the
certificate's trust and doze's files go. `doze down` does not stop a project there yet, so end those first, and delete
`doze.exe` last.
