# The reachability checks

doze joins programs, containers and modules by name and by address, over TCP and UDP. Each check here is one such
path, tried with a real client against what is really running.

```sh
just reach --where mac --stack ../doze-examples/shop                  # a project that is already up
just reach --where mac --stack ../doze-examples/shop --with-engine    # and the checks that run a container
just reach --where vm                                                  # on Linux
just reach --where ci                                                  # what CI runs too; needs nothing
```

`--only R-1.1,R-1.16` picks checks and `--dry-run` prints them. It changes no file and starts nothing, but as any
client it wakes what it touches. Each run writes a proof file.

A check ends as pass, fail, gap (known not to work, still so), fixed (a known gap that now works, so take the `gap`
out of `checks.ts`) or skipped (a program it needs is missing). The exit code is 1 if one failed.

Run the Mac's checks before merging a change to `doze-names` or to the daemon's front. CI cannot.

| Check | Path | Where |
|---|---|---|
| 1.1 | a program to a database by name | Mac |
| 1.4 | a program to doze-cloud by name, which gives back addresses with that name | Mac |
| 1.7 | a program to the Kafka broker by name, which advertises that name | Mac |
| 1.10 | a program to a container of the project by name | Mac |
| 1.11 | a program to an app by name, through the front door | Mac |
| 1.12 | the same over https, with a certificate the system trusts | Mac |
| 1.14 | UDP to this computer's loopback, and a closed port that refuses at once | CI |
| 1.16 | UDP to a port of a name that nobody has: refused at once | Mac |
| 2.1 | a container to a database by name | Mac, engine |
| 2.5 | a container to the Kafka broker by name, and the address it advertises | Mac, engine |
| 7.5 | BuildKit fetching the image that a `FROM` names | Mac, engine |
| 9.1 | a program on Linux through systemd-resolved | Linux |

## Paths without a check here

- A container on Linux does not reach `.doze` names or the project's programs at `127.0.0.1`.
- When names are off, a container that asks the Kafka broker gets an address that is the container's own.
- UDP from a container to a `.doze` name, and `RUN` steps of a build that use a `.doze` name, have not been tried.
