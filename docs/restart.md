# When the computer restarts

## With the Doze app open

The app makes macOS wait while the projects stop, at a restart, a shutdown and a log-out. A small window says what it
waits for. In this order:

1. every running project stops, as with `doze down`. What was awake is written down;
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
An app that saves something as it stops may not get to it. So run `doze down` in each project first.

## Afterwards

No project starts by itself. Switch it on in the app, or run `doze up --last` in its folder. Both start what ran
before.

The code is `crates/doze-desk/src/power_off` and `apps/doze-app/src/power_off.rs`.
