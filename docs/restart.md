# When the computer restarts

## With the Doze app open

The app makes macOS wait while the projects stop, at a restart, a shutdown and a log-out. A small window says what it
waits for. In this order:

1. every running project stops, as with `doze down`. What was awake is written down, and that it was the computer that
   ended it;
2. the shared containers stop;
3. the container engine goes to sleep, which writes what is still in its memory to the disk.

All of it may take 40 seconds, because macOS gives up after 45. What has not stopped by then is killed about three
seconds later. A project of which something still runs after its stop counts as running: it is asked to stop again until
that time is over. Once somebody calls the log-out off, a project that was started again is left alone. macOS does not wait after a long press of the power button, with an empty battery, or with
`sudo reboot`.

Whatever hangs meanwhile, a disk, a daemon or the engine, holds up only itself: each question is asked on a thread of its
own and the last answer stands until the next. A timer that waits for none of them lets the Mac go on after 41 seconds.

Quitting the app is something else. Your projects go on running.

## With the command alone

Nothing makes macOS wait. Everything is asked to stop at the same moment and killed about three seconds later,
whatever `stop_timeout` says. A database keeps what it had committed and recovers at its next start, as after a crash.
An app that saves something as it stops may not get to it. So run `doze sleep` in each project first. After a
`doze down` the project does not come back by itself.

## Afterwards

The projects that were running come back at the next login, all asleep. Their addresses answer, and the first
connection wakes a block with what it needs. Until then no block runs, no task runs, no image or module is
downloaded and the container engine is not started. Nothing is asked and no window opens.

What always runs otherwise does not start by itself either. An app with `sleep = "never"` starts at its first connection.
A worker without a port, which no connection can wake, starts with the first use of the project if it ran before the
restart: the first connection to any block, or the first `doze wake`. Without that a web app would queue jobs for a worker
that nobody sees asleep. To look at the project, with `doze status` or in the app, is no use of it and wakes nothing.
`doze status` names the workers that wait for that.

What `doze off` turned off is off again, and what `doze pin` held is pinned again: it stays awake once something wakes it.
A `doze up` that gives the project the environment of your terminal, as below, leaves both as they are. It starts the
rest and passes over what is off, and what needs that, with a line for each. Only `doze up` with the name of such a block
is refused. A `doze up` after a
`doze down` starts without either, as ever.

What `doze sleep` put to sleep, all of the project or one worker, does not wake with the first use after a restart. It is
written down the moment you ask, so it holds when the computer goes off right after.

`doze sleep` while the workers wake holds: what had woken goes to sleep, and the rest stays asleep. A worker that does not
start at the first use is tried again after the next restart.

### The environment

The apps get what your login shell sets: the login item starts that shell once, as a terminal does, and takes over its
whole environment. So a key that `.zshrc` exports is there. The values go to the project's processes and are written
nowhere. A `DOZE_…` variable of the shell counts only when the login item was started without it, and what marks a test, or
says where the doze home is, never does. What only one terminal had is not there: what direnv sets in a folder, an `export` typed by hand, a `--var`.
`doze up` from that terminal gives the project its environment: as long as nothing of a project that came back is awake,
`doze up` starts its daemon again. The daemon itself decides that at the last moment, so nothing that wakes meanwhile is
stopped. When something is awake already, `doze up` leaves it alone and names the
variables of the terminal that the project has not, if any matters to an app; `doze down` and `doze up` give it those. For a changed `doze.hcl` `doze up` does restart
what is awake, as ever, and wakes it again.

A shell that has not answered after 10 seconds is ended. The projects come back all the same, with an ordinary `PATH` and
nothing else of the shell, and `doze status` and `doze doctor` say so. The same when no program can be started with that
environment, for it is too large. When the login item could not go on at all, those two and the app say why.

| The project | At the next login |
|---|---|
| ran when the computer went off: power loss, a restart, a log-out | comes back |
| was stopped by the app because the computer went off | comes back |
| was ended with `doze down`, or switched off in the app | stays down |
| was never brought up with this doze, or its `doze up` did not work | stays down |
| its daemon crashed, or was killed, and the computer stayed on | stays down |
| could not come back at the last login | is tried again |

doze cannot tell a daemon that crashed shortly before the restart from one that the restart ended. The last word was
`up`, so it comes back.

What cannot come back is left down, with the reason in `doze status`, `doze doctor` and the app. It is tried again at
the next login and not before, and `doze up` starts it at any time. The reasons:

- its folder is on a disk that is not plugged in, or that does not answer within five seconds. The other projects come back
  meanwhile. `doze status` there says so within the same five seconds, and `doze down -c <its folder>` ends what runs of it
  without the folder. Once the disk is there again, `doze up` starts it at once, and so does the next login;
- its folder is gone. If you moved it, `doze up` in the new place. If it comes back, so does the project at the next login.
  doze never gives it up by itself, for it cannot tell a deleted folder from one that is away. If you deleted it,
  `doze down -c <its folder>` ends that: doze finds the project by what it wrote down, stops what may still run of it, and
  deletes no data. Remove in the app takes it off the list;
- `doze.hcl` does not load, or it, a variable it reads or a version in `doze.lock` is not what it was when the project
  ran. Only a person's `doze up` runs something new. A changed comment does not count;
- the `env_file` of a container gives it other variables. Its first use would make the container again, which `doze up` does
  with a yes. An app takes what its `env_file` says when it is first used;
- the files of a module are not on this computer;
- a reset, a restore or a move of its data was cut short;
- on a Mac without the app, its folder is in Desktop, Documents, Downloads or iCloud Drive, or on another disk, also by
  way of a link. macOS asks before a program may read those, and nobody may be there to answer.

A project whose `home` or `data_dir` in `doze.hcl` is a folder outside `~/.doze` never comes back by itself. That folder may
be on a disk that is not there yet, and doze does not start on it while nobody is looking. `doze up` says so.

A port that another program has by then fails that one block. The rest comes back. So it is with a containers engine that
hangs: the project is back, and what is no container works.

### The login item

One small login item runs `doze __after-restart`, which starts the daemons one after another and ends. No process
stays for it.

| System | What it is |
|---|---|
| macOS | `~/Library/LaunchAgents/dev.doze.after-restart.plist` |
| Linux with systemd for each user | `~/.config/systemd/user/dev.doze.after-restart.service` |
| Linux without it, with a desktop | `~/.config/autostart/dev.doze.after-restart.desktop` |
| Linux with neither, Windows | none: projects do not come back by themselves, and `doze settings` says so |

The first `doze up` that works puts it there and says so once. It is never put there in CI, or for a `DOZE_HOME` that is
not `~/.doze`. When the program it runs is gone, because the app was moved or a package was removed, the next
`doze up` or the app's next start puts it there anew. `doze uninstall` lists and removes it. It has nothing to do with
"Open at login", which opens the app: each works with or without the other. Both may be at work at once, since a
project's lock lets one of them start it.

The item runs the doze that put it there. `doze up` from another copy changes that only when this copy is installed (among
the applications, or where Homebrew, a package or you put programs: `/usr/local`, `~/.local/bin`) and the item runs either a
doze that is not installed, such as a build or a download, or an older one. So trying another doze changes nothing for the
next login. `doze settings after-restart on` always has the item run the doze it is typed with.

macOS shows a notice, "Background Items Added", when the item is put there. It is listed in System Settings, General, Login
Items & Extensions, and can be switched off there. doze leaves that switch alone: when the item did not run at the last
login, `doze status`, `doze doctor`, `doze settings` and the app say so, with where to allow it.

On Linux the daemons it started are ended when the person's last session ends. A machine that nobody logs in to needs
`loginctl enable-linger`.

### To turn it off

`doze settings after-restart off`, or in the app Settings, "Bring projects back after a restart". It counts for every
project. Turned on again, it brings back only what runs from then on.

## To check it on a computer in use

1. Back up the data that matters, and write down what `doze status` says in each project.
2. Install the new doze. Quit the app and open it again: an app that still runs is the old one, and its stop at the
   shutdown counts as yours, so nothing would come back.
3. `doze up` once in every project, also in those that run. Only that writes down that the project is to come back.
4. `doze settings` names the login item, and `plutil -p ~/Library/LaunchAgents/dev.doze.after-restart.plist` shows the
   program you installed. `doze doctor` has no line "after a restart". System Settings, General, Login Items & Extensions
   allows doze.
5. `doze down` in one project that does not matter: it has to stay down.
6. Restart from the Apple menu, not with `sudo reboot`.
7. Log in and, before you open a browser, whose tabs would wake projects, look at `doze status` in each project. All
   but the one are there and asleep.
8. Open one address and compare its data with the backup. Its workers wake with it. Look at an app that needs a key from
   your shell.
9. What is not back says why in `doze doctor`, and `doze up` starts it.

The way back is `doze settings after-restart off`, and then the older doze.

## The code

The stop is `crates/doze-desk/src/power_off` and `apps/doze-app/src/power_off.rs`. Which project comes back is decided
in `crates/doze-projects/src/after_restart.rs`, from its record and the system's boot id. What is looked at before one
starts is in `crates/doze-cli/src/after_restart/judge.rs`, and the login item in `crates/doze-os/src/after_restart.rs`.
The daemon starts with `--asleep`, for its whole life: what it would have prepared ahead for containers is done at
their first wake. What was off, pinned or running before is in `crates/doze-daemon/src/came_back.rs`, and what the login
item did last in `crates/doze-projects/src/at_login.rs`.
