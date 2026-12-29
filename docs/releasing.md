# Releasing

A release is a tag on a commit of `main`: `vX.Y.Z`, or `vX.Y.Z-beta.N` for a [beta](#betas). The workflow
[`release.yml`](../.github/workflows/release.yml) builds the Linux files and publishes everything on this repository's
releases page. The macOS files, Doze.app and the `doze` command, are built, signed and notarised on a maintainer's Mac,
because GitHub rarely has a Mac free. A version that is out is never changed; a mistake is fixed by a higher one.

There has been no release yet.

## Steps

What a Mac and the repository need once is [below](#what-it-needs-once). Two more things have to be on `main` before step 1:

- `packaging/containers-engine.pin` names an engine that is signed with the Developer ID
  ([how to move it](#the-container-engine-inside)). Steps 3 and 5 refuse any other.
- `team` in `tools/release-mac/recipe.ts` names that Developer ID's team.

In every line, `X.Y.Z` may be `X.Y.Z-beta.N`. If something is wrong, see [the way back](#the-way-back).

```sh
# 1. main is green, and on a Mac everything passes. CI has no macOS job.
cargo xtask mac-check --all

# 2. Try the Linux half. This publishes nothing.
gh workflow run release -R doze-dev/doze --ref main -f dry_run=true -f version=X.Y.Z

# 3. Try the macOS half, Apple's part too. This uploads nothing.
just release-mac --dry-run --sign

# 4. Tag the commit of step 1. This starts the real one.
git tag vX.Y.Z <commit> && git push origin vX.Y.Z

# 5. On the Mac: build from the tag, sign, notarise, and send the files to the draft release. Then go back to main.
git switch --detach vX.Y.Z && just release-mac vX.Y.Z --upload
git switch main

# 6. The workflow has stopped at its job `mac-files` if it got there first. Step 5 prints this line with the run's number.
gh run rerun <run> --failed -R doze-dev/doze

# 7. When the release is out, merge the pull request that the workflow opened on the tap.
gh pr merge doze-X.Y.Z --squash -R doze-dev/homebrew-tap

# 8. Install it once on a Mac and once on Linux, with Homebrew and with scripts/install.sh. Then tell people.
gh workflow run announce.yml -R doze-dev/doze-registry -f version=X.Y.Z -f news="What is new, in one line"
```

Nothing is public before step 6 has run to its end.

Step 5 can be stopped and given again at any point. Once it has signed a program it keeps what it has built, and what it has
sent to Apple. After its upload, do not give it again while step 6 is running: the workflow may be publishing those files.
A release that is out is refused. Apple is asked
twice, first about the programs and the app, then about the disk image: the image has to hold the app with Apple's ticket
already in it, so it is made after the first answer. An answer takes minutes as a rule.

Step 8 signs a small file in the registry. `doze update`, the line in the terminal and the app all learn of a new version
from it, so nobody is told before that.

### The way back

| When | What to do |
|---|---|
| Steps 1 to 3 fail | Nothing has left the Mac. Fix it on `main` and begin again. |
| A fault is found after the tag (step 4), and nothing is published | Give that number up. Cancel the run (`gh run cancel <run> -R doze-dev/doze`), delete the draft if there is one, fix the fault on `main`, and tag a higher number. Leave the old tag where it is. |
| Step 5 stops or fails | Give the same command again. `--rebuild` begins afresh. If Apple refused the programs, its log is printed, and that number is given up as above. |
| A job of the workflow fails | Give step 6 again. It repeats only what failed, the pull request on the tap too. |
| Step 6 comes more than 30 days after step 4 | `gh workflow run release -R doze-dev/doze --ref vX.Y.Z -f version=X.Y.Z -f dry_run=false` builds the Linux files again and takes the draft's macOS files. |
| The release is out, and bad | Replace nothing and delete nothing. Do not do step 7 or 8. Release a higher number. If step 7 or 8 is done already, the higher number is what `brew upgrade` and `doze update` offer next. |

To find a draft and delete it. Look first: the second line works on a published release too, and that must never be deleted.

```sh
gh release view vX.Y.Z -R doze-dev/doze --json isDraft,url
gh release delete vX.Y.Z -R doze-dev/doze
```

A pull request that changes the release itself is tried with the label `release-dry-run`. Put the label `ci` on last,
since any other label makes the required check red. Never push a `v*` tag to try something.

## Betas

A beta is `X.Y.Z-beta.N`, with N from 1. No other form is taken. It comes before `X.Y.Z`, and `beta.2` before `beta.10`.

| Who has | is offered |
|---|---|
| a beta | the next beta, then the final release |
| a final release | final releases only |

| Where | What a beta is there |
|---|---|
| `doze version`, Settings › About, the release's page | the whole version, and that it is a beta |
| GitHub | a prerelease, and never "latest" |
| `doze update` and the app | announced in `latest-beta.yaml`, which only a beta reads. Final releases are in `latest.yaml` |
| Homebrew | `brew install doze-dev/tap/doze-beta`, with `--cask` for the app. A final release is written to `doze` and to `doze-beta`, so `brew upgrade` takes people on to it |
| `install.sh` | what `--beta` installs, and what everybody gets while there is no final release |
| deb and rpm | `X.Y.Z~beta.N` inside the package, which sorts before `X.Y.Z`. The file's name keeps the `-` |
| Doze.app's `Info.plist` | `X.Y.Z` in the two version keys, where macOS takes digits only, and the whole version in `CFBundleGetInfoString`. So Finder shows two betas of one number as the same |
| `doze = ">= X.Y"` in a doze.hcl | counts as `X.Y.Z` |

GitHub's address `/releases/latest` never leads to a beta. While there is no final release it leads to an old module release,
so do not link to it.

## What it needs once

**On the repository**, the secret `HOMEBREW_TAP_TOKEN`: a token for `doze-dev/homebrew-tap` with contents and pull requests,
read and write. Without it a real release refuses to start. No secret of Apple's is on GitHub.

**On the Mac**, the Metal toolchain (`xcodebuild -downloadComponent MetalToolchain`), and what [doze-containers'
page](https://github.com/doze-dev/doze-containers/blob/main/docs/releasing.md#signing-with-apple) sets up. The tool and
both keys are the same in all four repositories:

- the Developer ID certificate and the notary login, in the keychain. Their names are in `DOZE_RELEASE_IDENTITY` and
  `DOZE_RELEASE_NOTARY_PROFILE`;
- the release key, an SSH key with a passphrase, which signs the list of files. Its public half is in
  `tools/release-mac/allowed-signers`. The workflow reads that file from `main`, so taking the line out ends the key at once.

`team` in `tools/release-mac/recipe.ts` names whose Developer ID it must be. While it is not there, any team's is taken;
files that are signed ad hoc never are.

## The files

| File | |
|---|---|
| `Doze-<v>.dmg`, `Doze.app.zip` | the app, signed and notarised, with the `doze` command and the container engine inside |
| `doze_<v>_darwin_arm64.tar.gz` | the same command for a Mac, with the engine in `libexec` |
| `doze_<v>_linux_amd64.tar.gz`, `…_arm64.tar.gz` | the command for Linux, built on Ubuntu 22.04 so that older systems can run it |
| `doze_<v>_amd64.deb`, `doze-<v>-1.x86_64.rpm`, and arm64 | the same as packages |
| `checksums.txt` | what `install.sh` compares with |
| `mac-build.json`, `mac-build.json.sig` | from which commit the macOS files were built, which checks passed, Apple's answers, and the signature |

The names of these files are fixed: `install.sh`, the Homebrew files and `doze update` look for them. Tests in
`doze-desk` and `doze-cli` compare the address they use with the workflow's.

`release-mac` refuses to start unless the tree is clean and the commit is the tag's and on `main`. It builds in a fresh clone
in a temporary folder. It checks that the programs run and say their version, that they need no newer macOS than 11 (the
command) and 14 (the app), that no path of your home folder is inside, that the app's engine answers, and that the disk
image holds the very app of the zip. `--dry-run` does all of it for any clean commit and signs ad hoc; with
`--sign` it signs with the Developer ID and asks Apple. GitHub does not see that build. The signature is a maintainer's word for it, and the run's summary says so.

## The container engine inside

`packaging/containers-engine.pin` names a release of doze-containers and has its checksums. The app and the Mac's
tarball carry that engine, and `doze containers install` on Linux fetches it. To move to a newer one, in a pull
request of its own:

```sh
bun tools/engine-pin/engine-pin.ts X.Y.Z
```

A signed app may only hold an engine that the same team signed, so `release-mac` refuses any other before it builds:
the pin has to name a release of doze-containers that was signed with the Developer ID. A local app is signed ad hoc, and takes any
engine.

## The app for Linux

It is built and packaged only with `-f linux_app=true`, or when the repository variable `DOZE_LINUX_APP` is `true`.
[linux-app.md](linux-app.md) says what is missing. The first time, compare the `depends` in
`packaging/linux/nfpm-doze-app.yaml` with the `ldd` that the job prints.

## The SDK and the modules

The SDK is released as a tag alone, `sdk-vX.Y.Z`, on `main`. Raise the minor number for a change that breaks
something, and say what in the tag's message.

The modules are released from their own repositories, with `doze-module-release` from here. The tags `module/…` in
this repository are older module releases. Leave them: lock files point to them.
