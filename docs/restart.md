# When the Mac restarts, shuts down or logs you out

## With the Doze app running

The app has macOS wait while your stacks stop. A small window says what it waits for. You need not do anything, and it ends
by itself:

1. every running stack stops, as `doze down` stops it: what was awake is written down, then apps stop before the databases
   they use, each with the time it declares (`stop_timeout`);
2. the containers that projects share stop;
3. the containers engine goes to sleep, which writes to the disk what is still in its memory. A container you started
   yourself sleeps, and wakes at its next connection.

All of it has 40 seconds, because macOS gives up on a shutdown after 45. What has not stopped by then gets what macOS gives
every program: it is asked to end, and killed about 3 seconds later. macOS does not wait for the app when you press the
power button for long, when the battery is empty, or with `sudo reboot`.

An ordinary Quit of the app is something else: your stacks keep running.

## With the command line alone

Nothing makes macOS wait. At a log-out the stacks may go on running; do not count on it. At a restart or a shutdown everything is asked to stop at the
same moment and is killed about 3 seconds later, whatever `stop_timeout` says. A database that is cut off keeps what it had
committed, and recovers at its next start, as after a crash; an app that saves something as it stops may not get to it.

So before a restart, run this in the folder of each stack:

```console
$ doze down
```

## Afterwards

No stack starts by itself. In the app, switch it on; or run this in its folder:

```console
$ doze up --last
```

Both start what ran last time. The data is where it was.
