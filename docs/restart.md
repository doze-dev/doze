# When the computer restarts

## With the Doze app open

The app makes macOS wait while the projects stop, at a restart, a shutdown and a log-out. A small window says what it
waits for. In this order:

1. every running project stops, as with `doze down`. What was awake is written down, and that it was the computer that
   ended it;
2. the shared containers stop;
3. the container engine goes to sleep, which writes what is still in its memory to the disk.

All of it may take 40 seconds, because macOS gives up after 45. What has not stopped by then is killed about three
seconds later. macOS does not wait after a long press of the power button, with an empty battery, or with
`sudo reboot`.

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

What always runs otherwise does not start by itself either: an app with `sleep = "never"` starts at its first
connection, and a worker without a port waits for a person, since no connection can wake it. `doze status` and the app
name those, with the command that wakes them. `doze up --last` wakes what ran before.

What `doze off` turned off and what `doze pin` held last as long as the project runs, as with any `doze up`. After a
restart a block that was off is asleep like the others, and its address wakes it.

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

- its folder is gone, or on a disk that is not plugged in;
- `doze.hcl` does not load, or it, a variable it reads or a version in `doze.lock` is not what it was when the project
  ran. Only a person's `doze up` runs something new. A changed comment does not count;
- the files of a module are not on this computer;
- a reset, a restore or a move of its data was cut short;
- on a Mac without the app, its folder is in Desktop, Documents, Downloads or iCloud Drive, or on another disk. macOS
  asks before a program may read those, and nobody may be there to answer.

A port that another program has by then fails that one block. The rest comes back.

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

On Linux the daemons it started are ended when the person's last session ends. A machine that nobody logs in to needs
`loginctl enable-linger`.

### To turn it off

`doze settings after-restart off`, or in the app Settings, "Bring projects back after a restart". It counts for every
project. Turned on again, it brings back only what runs from then on.

## The code

The stop is `crates/doze-desk/src/power_off` and `apps/doze-app/src/power_off.rs`. Which project comes back is decided
in `crates/doze-projects/src/after_restart.rs`, from its record and the system's boot id. What is looked at before one
starts is in `crates/doze-cli/src/after_restart/judge.rs`, and the login item in `crates/doze-os/src/after_restart.rs`.
The daemon starts with `--asleep`, for its whole life: what it would have prepared ahead for containers is done at
their first wake.
