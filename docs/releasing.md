# Releasing

A release is a tag, `vX.Y.Z`, on a commit of `main`. The workflow [`release.yml`](../.github/workflows/release.yml)
builds the Linux command and the Mac app, and publishes everything on this repository's releases page. The Mac's
`doze` command is built on a maintainer's Mac, because GitHub rarely has a Mac free. A version that is out is never
changed; a mistake is fixed by a higher one.

There has been no release yet.

## Steps

```sh
# 1. main is green, and on a Mac everything passes. CI has no macOS job.
cargo xtask mac-check --all

# 2. Try it: this builds every file and publishes nothing.
gh workflow run release --ref main -f dry_run=true -f version=X.Y.Z

# 3. Tag that commit. This starts the real one.
git tag vX.Y.Z <commit>
git push origin vX.Y.Z

# 4. On the Mac, build the command from the tag, sign it and send it to the draft release.
git switch --detach vX.Y.Z
just release-mac vX.Y.Z --upload
```

If the workflow gets to its job `cli-macos` before the upload, it stops there and nothing has been published. Step 4
prints the command that continues it, which works for 30 days:

```sh
gh run rerun <run> --failed -R doze-dev/doze
```

Then:

5. Merge the pull request that the workflow opened on `doze-dev/homebrew-tap`.
6. Install it once on a Mac and once on Linux, with `scripts/install.sh` and with Homebrew.
7. Run the workflow `announce` in `doze-dev/doze-registry` with the version and a line of news. It signs the file
   `latest.yaml`, which is where `doze update` and the line in the terminal learn of a new version. The app asks
   GitHub's releases page and needs no announcement.

A pull request that changes the release itself is tried with the label `release-dry-run`. Put the label `ci` on last,
since any other label makes the required check red. Never push a `v*` tag to try something.

## What it needs once

Without these secrets on the repository a real release refuses to start. A dry run needs none and signs ad hoc.

| Secret | |
|---|---|
| `MACOS_CERT_P12`, `MACOS_CERT_PASSWORD`, `DOZE_SIGN_ID` | the Developer ID Application certificate with its key (base64), its password, and its name |
| `NOTARY_KEY_P8`, `NOTARY_KEY_ID`, `NOTARY_ISSUER_ID` | an App Store Connect key, for notarising |
| `HOMEBREW_TAP_TOKEN` | a token for `doze-dev/homebrew-tap` with contents and pull requests, read and write |

**The release key.** The Mac that builds the command signs the list of files with an SSH key that has a passphrase.
Its public half is in `tools/release-mac/allowed-signers`. The workflow reads that file from `main`, so taking the
line out ends the key at once. How to make one, and how the Mac programs of the command line tools are signed with
Apple, is in [doze-containers'
page](https://github.com/doze-dev/doze-containers/blob/main/docs/releasing.md#the-signing-key); the key and the tool
are the same in all four repositories. The tool's `recipe.ts` here names no team yet, so the `doze` in the tarball is
signed ad hoc. The one inside the app is signed with it.

## The files

| File | |
|---|---|
| `Doze-<v>.dmg`, `Doze.app.zip` | the app, signed and notarised, with the `doze` command and the container engine inside |
| `doze_<v>_darwin_arm64.tar.gz` | the command for a Mac, with the engine in `libexec` |
| `doze_<v>_linux_amd64.tar.gz`, `…_arm64.tar.gz` | the command for Linux, built on Ubuntu 22.04 so that older systems can run it |
| `doze_<v>_amd64.deb`, `doze-<v>-1.x86_64.rpm`, and arm64 | the same as packages |
| `checksums.txt` | what `install.sh` compares with |
| `mac-build.json`, `mac-build.json.sig` | from which commit the Mac's command was built, which checks passed, and the signature |

The names of these files are fixed: `install.sh`, the Homebrew formula, the app's update check and `doze update` look
for them. Tests in `doze-desk` and `doze-cli` compare the address they use with the workflow's.

`release-mac` refuses to start unless the tree is clean and the commit is the tag's and on `main`. It builds in a
fresh clone in a temporary folder and checks that the program runs, that it needs no newer macOS than 11, and that no
path of your home folder is inside. GitHub does not see that build. The signature is a maintainer's word for it, and
the run's summary says so.

## The container engine inside

`packaging/containers-engine.pin` names a release of doze-containers and has its checksums. The app and the Mac's
tarball carry that engine, and `doze containers install` on Linux fetches it. To move to a newer one, in a pull
request of its own:

```sh
bun tools/engine-pin/engine-pin.ts X.Y.Z
```

The app and its engine must be signed by the same team, or the bundle is refused. A local app is signed ad hoc, so
`mac-check` will refuse the first engine that is signed with a Developer ID until that rule is changed.

## The app for Linux

It is built and packaged only with `-f linux_app=true`, or when the repository variable `DOZE_LINUX_APP` is `true`.
[linux-app.md](linux-app.md) says what is missing. The first time, compare the `depends` in
`packaging/linux/nfpm-doze-app.yaml` with the `ldd` that the job prints.

## The SDK and the modules

The SDK is released as a tag alone, `sdk-vX.Y.Z`, on `main`. Raise the minor number for a change that breaks
something, and say what in the tag's message.

The modules are released from their own repositories, with `doze-module-release` from here. The tags `module/…` in
this repository are older module releases. Leave them: lock files point to them.
