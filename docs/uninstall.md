# Take doze off a computer

```sh
doze uninstall --dry-run      # what goes and what stays, changing nothing
doze uninstall                # show it, ask, and do it
doze uninstall --delete-data  # the databases, images and volumes too
```

It lists what it finds and asks before it changes anything. Then it takes your running projects down and removes, of
what is there:

- doze as Docker's default, and its Docker context (what was the default before is put back);
- the container engine;
- the `.doze` names: the helpers, the look-ups and the trust in doze's certificate;
- the link `/usr/local/bin/doze`, and the start at login;
- the Doze app, which it asks to quit first, and the `doze` program;
- `~/.doze`, but your data.

**Your data stays** unless you ask: with `--delete-data`, or by typing `delete` when it asks. `--yes` never answers for
it. The end says where the data is and how much there is. `doze.hcl` and `.doze/` in your projects' folders always stay, and
so does a folder that a project names as its own `home` or `data_dir`.

**One password** at most is asked for, for the parts that need an administrator. On a Mac, macOS may also ask in its own
window whether to stop trusting the certificate. Close either and it stops there.

**What another tool installed** is that tool's to remove, and you are told the command: `brew uninstall --cask doze`, for
one. The names stay while `dzc`, doze-cloud's or doze-broker's own program, or another doze home uses them.

**In a script**, `doze uninstall --yes` asks nothing; without a terminal and without `--yes` it changes nothing.

If something cannot be removed, the rest is done all the same, and the end says what is left and what to do (exit code
10). The doze program stays then: run `doze uninstall` again and it finishes. With nothing left it says so.

**With a `DOZE_HOME` of its own**, only that folder goes, with its projects and engine. **On Windows** the names, the
certificate's trust and doze's files go. `doze down` does not stop a project there yet, so end those first, and delete
`doze.exe` last.
