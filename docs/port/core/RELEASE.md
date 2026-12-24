# Releasing the Rust doze

How a doze release is built and published from doze-rs, what each step needs, and what the owner has to do before the
first real one. Written 2026-11-19 with the pipeline itself (`.github/workflows/release.yml`,
`.github/workflows/modules-release.yml`, `scripts/install.sh`, `packaging/`).

## Where releases go

Releases are published to **this repository, doze-dev/doze**. It was doze-rs until 2026-12-06, when the Go repository
that had the name was deleted (the owner: no one used it) and this one was renamed; GitHub redirects every doze-rs URL.
The owner's decision of 2026-11-19 (publish where Go's releases were) is kept by the rename:

- the release files keep Go's names: `doze_<v>_darwin_arm64.tar.gz`, `doze_<v>_linux_amd64.tar.gz`,
  `doze_<v>_linux_arm64.tar.gz`, `checksums.txt`, `Doze-<v>.dmg`, `Doze.app.zip`;
- the app's update check asks `api.github.com/repos/doze-dev/doze/releases/latest` (doze-desk `settings/update.rs`),
  and the CLI's "update by hand" link is `github.com/doze-dev/doze/releases` (doze-cli `install.rs`); a test in each
  crate holds them to the repository `release.yml` publishes to;
- the Homebrew tap (doze-dev/homebrew-tap) keeps `Formula/doze.rb` and gains `Casks/doze.rb`.

The release workflow uploads with the run's own token (no cross-repository token).

Modules are different: each goes to its own rolling release **in this repository, tag = the module's name** (see
"Modules" below).

## What a release contains

| File | Built by | Notes |
|---|---|---|
| `doze_<v>_darwin_arm64.tar.gz` | the owner's Mac (`just release-mac`), checked by job `cli-macos`; in a dry run, `cli-macos` on macos-latest | `doze` (profile `release-doze`), `LICENSE`, `NOTICE`, and the pinned containers engine as `libexec/doze-containers` (the formula and install.sh put it beside `doze`) |
| `doze_<v>_linux_amd64.tar.gz`, `_linux_arm64` | job `cli`, ubuntu-22.04 and ubuntu-22.04-arm | built on 22.04 so the glibc it asks for stays old; the job prints the newest `GLIBC_` symbol |
| `Doze-<v>.dmg`, `Doze.app.zip` | job `app-macos` | Doze.app from `cargo xtask app-bundle --id dev.doze.app --cli <doze> --engine-pin`: `Contents/MacOS/doze-app` (the GUI and the whole CLI, O1) and `Contents/MacOS/doze` (the CLI-only binary, identifier `dev.doze.cli`, which the cask links onto the PATH), each signed with the hardened runtime, and the pinned containers engine (`Contents/Helpers`, `Contents/Resources/containers`, checked by `codesign --verify --deep --strict` and `packaging/darwin/engine-smoke.sh`); the bundle and the image are notarised and stapled |
| `doze_<v>_amd64.deb`, `doze-<v>-1.x86_64.rpm` (and arm64) | job `linux-packages`, nfpm | `/usr/bin/doze`; config `packaging/linux/nfpm-doze.yaml` |
| `doze-app_<v>_amd64.deb`, `doze-app-<v>-1.x86_64.rpm` (and arm64) | job `linux-packages`, **gated** | `/usr/bin/doze-app`, `doze.desktop` (the `doze://` scheme), the icon; depends on `doze` and GPUI's libraries; config `packaging/linux/nfpm-doze-app.yaml` |
| `mac-build.json`, `mac-build.json.sig` | the owner's Mac | where, from which commit, with which tools the macOS CLI was built, and which checks passed; signed by the owner |
| `checksums.txt` | job `assemble` | `sha256sum` over every file above; `install.sh` checks against it |
| `Formula/doze.rb`, `Casks/doze.rb` | job `assemble` | from `packaging/homebrew/*.tmpl`; a real release opens a pull request on the tap with them |

`doze version` (and `doze-app version`) say the release's version: the workflow builds with `DOZE_VERSION=<v>`, without
the `v`, as Go's `doze 0.1.1` did. Each build job checks it.

### The Linux app gate

The Linux desktop app ships at the cut-over (owner, 2026-11-19), but it does not run on Linux yet: another builder is
making it. Its build and packages are therefore behind a gate, off by default:

- the `linux_app` input of a manual run, or
- the repository variable `DOZE_LINUX_APP=true` (for tag-started releases).

With the gate off, the Linux packages are the CLI's only and the run says so in a notice. With it on, `linux-packages`
installs GPUI's development libraries, builds `doze-app` with `release-app`, prints its `ldd` (check the `depends` list
in `nfpm-doze-app.yaml` against it the first time), and packages it. Unchecked until the app builds on Linux: the
`depends` names, `StartupWMClass` in `doze.desktop` (it must match the window's app id), and whether the app needs
anything else installed (Go's package carried an AppArmor profile for WebKit's sandbox; GPUI starts no sandbox, so
there is none).

Turn the gate on for good (the variable) once the Linux app passes its checklist; then remove the gate.

## How to cut a release

1. Main is green, `cargo xtask mac-check --all` has passed on it on a Mac (CI has no macOS job), and the version is decided (`X.Y.Z`; numbers only, as Doze.app's bundle version must be).
2. A dry run of exactly that commit, to see every file built:
   `gh workflow run release --ref main -f dry_run=true -f version=X.Y.Z`. Its artifacts are `release-X.Y.Z` (every
   file and `checksums.txt`) and `homebrew-X.Y.Z` (the formula and cask); the `assemble` job's log shows the diff each
   would make to the tap.
3. Tag and push: `git tag vX.Y.Z && git push origin vX.Y.Z`. The tag starts `release.yml` for real:
   - `plan` refuses to start unless every secret below is set;
   - the builds run as in the dry run, but signing and notarising are required, and `cli-macos` takes the macOS CLI the
     owner's Mac built (step 4) instead of building it;
   - `publish` puts every file on the tag's draft, reads it back, and publishes it as release `vX.Y.Z` in doze-dev/doze (a
     published version is never replaced);
   - `tap` opens a pull request on doze-dev/homebrew-tap with the formula and cask. Merge it by hand.
   A manual run with `dry_run=false` does the same for its `version` input; its tag must exist, on the same commit.
4. The macOS CLI, on the Mac, in a clean checkout of the tag:
   `git switch --detach vX.Y.Z && just release-mac vX.Y.Z --upload`. If the workflow got to `cli-macos` first, it is red
   there and has published nothing; go on with `gh run rerun <run> --failed -R doze-dev/doze` (the command prints that
   line with the run's number). GitHub allows a rerun for 30 days, without building the rest again.
5. Check: `curl -fsSL https://raw.githubusercontent.com/doze-dev/doze/main/scripts/install.sh | sh` on a Mac and a
   Linux machine, `brew install doze-dev/tap/doze` and `brew install --cask doze-dev/tap/doze` once the tap pull
   request is merged.

What a release does not do yet: the CLI's ambient update line reads the registry's signed `latest.yaml`
(compat.md rule 7; doze-fetch `registry/latest.rs`), which doze-registry does not publish yet. Until a step in its
`publish.mjs` writes it, `doze update` finds nothing newer and says nothing; the app's About page (GitHub's API) does see
the release.

## The macOS CLI from the owner's Mac

Since 2026-12-24 (the owner: GitHub rarely has a Mac runner free). Doze.app is not part of it: `app-macos` still runs on
GitHub's Mac runner with Apple's signing, and puts this same binary inside the app.

`tools/release-mac/release-mac.ts` refuses unless the tree is clean, HEAD is the commit the tag names here and on GitHub,
and that commit is on origin/main; with `--upload` it also refuses a release that is already published, and a key that is
not on main. It builds in a fresh clone in a temporary folder, with a cargo home, a home and a target folder of its own
(`tools/release-mac/recipe.ts`: the commands the workflow's job ran), and checks that the tarball unpacks and its `doze`
runs, that no program asks for a newer macOS than 11.0, and that none holds a path under the owner's home. It never
publishes; `just release-mac --dry-run` builds HEAD and cannot be uploaded.

`cli-macos` (`tools/release-mac/check.ts`) then checks the signature, by a key on main; the repository, tag, version and
commit; that every check passed; and each size and sha256. Everything after it uses those files, not the draft.

What each check sees: `install.sh` and the formula compare a sha256 with the release's, before and now; they never knew
who built a file, and there are no attestations. Before, the workflow's log showed that the macOS CLI came from the tag's
commit; now `mac-build.json` says so under the owner's signature, and GitHub says in the run's summary that it did not
see that build. Who can push a tag or edit a draft cannot, by that alone, get a macOS CLI of their own published by the
workflow. What this does not stop, before or now: someone with write access can publish a release by hand, or push a tag
on a commit whose workflow they rewrote. Only GitHub's own settings can (a rule on who may create `v*` tags, immutable
releases); neither is on.

### Once: the release key

```sh
ssh-keygen -t ed25519 -f ~/.ssh/doze-release -C "doze release, owner's Mac"     # give it a passphrase
echo "owner-mac namespaces=\"doze-release-mac\" $(cut -d' ' -f1,2 ~/.ssh/doze-release.pub)" >> tools/release-mac/allowed-signers
```

One key serves this repository and doze-containers, doze-cloud and doze-broker: make it once, then merge that line in each by a pull request.
The passphrase is the point: a program running as you, an agent included, cannot sign a release without it. To take a
key back, delete its line from main; the check reads main, so it stops working at once, for old tags too. **Until a key
is on main, no real release can be published.**

## Secrets and who adds them

None of these exist in this repository today (checked 2026-11-19; the only secrets visible to it are the organisation's
Cloudflare pair). A dry run needs none of them.

| Secret | Used by | What it is | Who |
|---|---|---|---|
| `MACOS_CERT_P12` | `app-macos` | the Developer ID Application certificate and key, `.p12`, base64 | owner |
| `MACOS_CERT_PASSWORD` | `app-macos` | the `.p12`'s password | owner |
| `DOZE_SIGN_ID` | `app-macos` | the identity's name, `Developer ID Application: … (TEAMID)` | owner |
| `NOTARY_KEY_P8` | `app-macos` | an App Store Connect API key (`.p8` text) for `notarytool` | owner |
| `NOTARY_KEY_ID`, `NOTARY_ISSUER_ID` | `app-macos` | that key's id and issuer | owner |
| `HOMEBREW_TAP_TOKEN` | `tap` | a fine-grained token, repository doze-dev/homebrew-tap only, **Contents** and **Pull requests: read and write** | owner |

The Go repository used other names for the signing secrets (`DEVELOPER_ID_P12`, `NOTARY_KEY`, …) but has none of them
set either.

`modules-release.yml` needs no secret: it uploads to this repository with `github.token`. The registry hook it leaves commented
needs `REGISTRY_DISPATCH_TOKEN` (Contents: read and write on doze-dev/doze-registry) when it is turned on.

## Owner steps before the first real release

1. Add the secrets above to doze-dev/doze (Settings › Secrets and variables › Actions).
2. Give the tap a `Casks/` directory's first file by merging the first tap pull request. The tap has only
   `Formula/doze.rb` today, generated by goreleaser for Go's v0.1.1; its download URLs went with the Go repository
   (deleted 2026-12-06), so `brew install doze-dev/tap/doze` fails until the new formula replaces it.
3. Optionally set the repository variable `DOZE_LINUX_APP=true` once the Linux app runs (above).
4. Point the website's `https://doze-dev.com/install.sh` (a placeholder on the download page today) at
   `scripts/install.sh`, if the short URL is wanted.

## install.sh

`scripts/install.sh` (POSIX sh, shellcheck clean) installs the CLI-only doze:

- picks `darwin/arm64`, `linux/amd64` or `linux/arm64` from `uname` (Intel Macs are refused, as Go's releases were);
- resolves the latest release through GitHub's API, or takes `DOZE_VERSION` / `--version`;
- downloads the tarball and `checksums.txt` from doze-dev/doze and refuses a file that does not match;
- installs to `~/.local/bin`, or `DOZE_INSTALL_DIR` / `--dir`, by rename (a running doze keeps its old file);
- never uses sudo: an unwritable directory is an error naming the fix; a directory not on `PATH` is printed, not
  written into any profile.

Until the first Rust release there is no "latest": Go's v0.1.1 went with the Go repository (deleted 2026-12-06), so it
stops with "could not find the latest release".

## Modules

`.github/workflows/modules-release.yml` releases one module: postgres, mariadb, ferret, valkey, kvrocks or temporal.

**kafka and aws release from their own repositories** since the repository split (2026-12): doze-broker and
doze-cloud each carry a `modules-release.yml` of their own (and doze-broker the standalone download, now named
doze-broker). Their earlier releases here, the bare-name `kafka` and `aws` releases and the `module/kafka/v*` and
`module/aws/v*` tags, **stay forever**: doze.lock files and the signed registry index name their URLs. doze-registry's
`registry/doze/<name>/source` says which repository it reads a module from.

For the six engine modules here (their macOS targets are still built on GitHub's Mac runner, as these modules are to be
removed from doze):

- trigger: a tag `module/<name>/v<X.Y.Z>`, or a manual run with `module`, `version` and `dry_run` (default true);
- on each target (x86_64 and aarch64 Linux on 22.04, aarch64 macOS) it downloads the engine builds from
  doze-binaries (the same versions as ci.yml's `modules` job: keep the two in step), runs the module's tests with
  `DOZE_ACCEPTANCE=1`, and builds the module;
- `package` fetches the module's published `index.yaml` (404: a first release; any other failure stops the run, or
  older versions would be dropped from the index) and runs `doze-module-release --accepted` once per target, the
  x86_64 Linux binary answering `--describe`; the result (archives, `index.yaml`, `meta.yaml`) is the run's artifact;
- `publish` (real runs) uploads it to the module's rolling release **in doze-dev/doze, tag = the module's name**,
  creating it the first time.

### The hand-off to doze-registry

doze-registry signs; doze-rs only uploads. Since doze-registry #7 (2026-11-21) its `publish.yml` reads each module from
its rolling release here (`https://github.com/doze-dev/doze/releases/download/<name>`: `index.yaml`, `meta.yaml` and
the archives), and its hourly schedule is back: it lists this repository's bare-name releases, so a new module or a
new version is signed within the hour with no token in doze-rs. To sign at once:

    gh workflow run publish.yml -R doze-dev/doze-registry -f modules="<name> ..."

The commented dispatch step at the end of the `publish` job is the faster path; it needs `REGISTRY_DISPATCH_TOKEN`
(owner), which does not exist.

Versions: each Rust module starts above every withdrawn Go-built version of that module: **0.3.0** for postgres,
valkey, kvrocks, temporal, mariadb and ferret (Go reached postgres 0.2.4); kafka and aws did the same in what are now
their own repositories. Those Go versions are withdrawn (doze-registry `withdrawn.yaml`, which now names versions) and may never be
published again. Every Rust release is protocol 2; the Go doze takes only protocol-1 releases, so it never selects one.

### The standalone kafka download

Moved to doze-broker with the broker (2026-12), as the doze-broker download. Its old releases here (`module/kafka/v*`)
stay.

## Testing the pipeline

GitHub starts a manual run only of a workflow that is already on main, so a change to either workflow is tried on its
pull request with a label: `release-dry-run` runs `release.yml` as a dry run of the pull request's code, and
`modules-release-dry-run` runs `modules-release.yml` as a dry run of valkey. (Like any label, each also starts ci.yml
with nothing to do; put `ci` on last.) Once on main:

- `gh workflow run release --ref <branch> -f dry_run=true` builds every file and keeps it as the run's artifacts; with
  no signing secrets on the branch it signs ad hoc and says so.
- `gh workflow run modules-release --ref <branch> -f module=valkey -f version=0.0.1 -f dry_run=true` likewise.
- Never push a `v*` or `module/*` tag to try something: tags are real releases.

## The containers engine: the pin

doze does not build the containers engine; it carries a release of doze-containers (`engine/vX.Y.Z` on
doze-dev/doze-containers), named in `packaging/containers-engine.pin`: `engine X.Y.Z`, then that release's own
`SHA256SUMS` lines, unchanged. Three readers:

- `cargo xtask engine-pin` and `cargo xtask app-bundle --engine-pin` fetch the release's macOS tarball, check it against
  the pinned sha256, check every file of the set against its manifest (version the pin's, `"dirty": false`) and bundle
  it (Doze.app) or put it in the macOS CLI tarball. A pin that names no macOS tarball fails the release.
- `doze containers install` on Linux compiles the pin in and fetches `engine/vX.Y.Z`'s package or tarball, checked
  against the pinned sums (on a Mac it copies the set the install carries).
- `cargo xtask mac-check` (on a Mac; CI has no macOS job) bundles it and runs `engine-smoke.sh` against the bundle's
  files.

To move the pin, after the engine release is published: `bun tools/engine-pin/engine-pin.ts X.Y.Z`, in a pull request
of its own. Signing: the engine's programs are signed by its own release (ad hoc today); once Doze is signed with a
Developer ID, the engine's release must be signed with the same one, or `app-bundle` refuses the set (its programs must
be the app's team).
