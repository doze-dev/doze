//! What `install` and `uninstall` decide, apart from asking the machine: which file a release
//! offers for this machine, its line in `SHA256SUMS`, whether an install is refused, and root's one script
//!. Pure, so it is tested on any machine.

use doze_containers_view::Invocation;
use doze_containers_view::problem::{Problem, codes};

/// Where a script install puts the engine: never where a package manager owns files.
pub(crate) const PREFIX: &str = "/usr/local";
/// The group whose members may use the engine's socket.
pub(crate) const GROUP: &str = "doze-containers";
/// The engine's package name (deb and rpm).
pub(crate) const PACKAGE: &str = "doze-containers";
/// The engine's data: images, volumes, containers' layers and logs.
pub(crate) const DATA: &str = "/var/lib/doze-containers";

/// A script install's programs directory under `prefix`.
pub(crate) fn lib(prefix: &str) -> String {
    format!("{prefix}/lib/doze-containers")
}

/// The package managers whose packages the release carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pm {
    Deb,
    Rpm,
}

impl Pm {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Pm::Deb => "apt",
            Pm::Rpm => "dnf",
        }
    }
}

/// What a release offers this machine: the engine's package (when `doze` came from one) or its tarball.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Package(Pm),
    Tarball,
}

/// The engine as it is on this machine now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Present {
    /// The package and its version.
    pub package: Option<(Pm, String)>,
    /// A script install's release (its `RELEASE` file); `Some("")` when the file is missing or empty.
    pub script: Option<String>,
    /// Whether the socket unit is enabled.
    pub enabled: bool,
    /// A script install keeps its `uninstall.sh` beside its programs (every release's does; a development install
    /// from before 2026-12-04 may not).
    pub uninstaller: bool,
    /// Why it cannot be told whether its package is installed.
    pub untold: Option<String>,
}

impl Present {
    pub(crate) fn none(&self) -> bool {
        self.package.is_none() && self.script.is_none()
    }

    /// The version installed, whichever way.
    pub(crate) fn version(&self) -> Option<&str> {
        self.package
            .as_ref()
            .map(|(_, v)| v.as_str())
            .or(self.script.as_deref())
    }
}

/// The release's names for this machine's architecture (`uname -m`): the deb's, the rpm's and the tarball's.
pub(crate) fn arch(machine: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match machine {
        "x86_64" => Some(("amd64", "x86_64", "x86_64")),
        "aarch64" => Some(("arm64", "aarch64", "arm64")),
        _ => None,
    }
}

/// The file the engine's release names for `kind`, as doze-containers' `engine-release.yml` publishes it on the tag
/// `engine/v<version>` (its PACKAGING.md §11): `doze-containers_<v>_<amd64|arm64>.deb`,
/// `doze-containers-<v>-1.<x86_64|aarch64>.rpm`, `doze-containers-<v>-linux-<x86_64|arm64>.tar.gz`.
pub(crate) fn asset(kind: &Kind, version: &str, machine: &str) -> Option<String> {
    let (deb, rpm, tar) = arch(machine)?;
    Some(match kind {
        Kind::Package(Pm::Deb) => format!("{PACKAGE}_{version}_{deb}.deb"),
        Kind::Package(Pm::Rpm) => format!("{PACKAGE}-{version}-1.{rpm}.rpm"),
        Kind::Tarball => format!("{PACKAGE}-{version}-linux-{tar}.tar.gz"),
    })
}

/// The release's list of checksums: one `sha256sum` line per file.
pub(crate) const SUMS: &str = "SHA256SUMS";

/// The kind a file given with `--from` is, by its name.
pub(crate) fn kind_of_file(name: &str) -> Option<Kind> {
    if name.ends_with(".deb") {
        Some(Kind::Package(Pm::Deb))
    } else if name.ends_with(".rpm") {
        Some(Kind::Package(Pm::Rpm))
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        Some(Kind::Tarball)
    } else {
        None
    }
}

/// The sha256 [`SUMS`] gives `file` (`<hex>  <name>`, or `<hex> *<name>` in binary mode).
pub(crate) fn checksum_for(checksums: &str, file: &str) -> Option<String> {
    checksums.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        let (sum, name) = (parts.next()?, parts.next()?);
        let ok = name.strip_prefix('*').unwrap_or(name) == file
            && sum.len() == 64
            && sum.bytes().all(|b| b.is_ascii_hexdigit());
        ok.then(|| sum.to_ascii_lowercase())
    })
}

/// A package's version without its packaging release (`0.4.0-1` → `0.4.0`), as `doze version` says it.
pub(crate) fn upstream(version: &str) -> &str {
    match version.rsplit_once('-') {
        Some((v, rel)) if !rel.is_empty() && rel.bytes().all(|b| b.is_ascii_digit()) => v,
        _ => version,
    }
}

/// Which way the engine is installed, or why not. `doze_pm`: the package manager that owns this `doze`.
pub(crate) fn decide(
    present: &Present,
    doze_pm: Option<Pm>,
    from: Option<&str>,
    inv: &Invocation,
) -> Result<Kind, Problem> {
    let kind = match from {
        Some(name) => kind_of_file(name).ok_or_else(|| {
            Problem::new(
                codes::USAGE,
                format!("{name} is not an engine release file (a .tar.gz, .deb or .rpm)"),
            )
        })?,
        None => doze_pm.map_or(Kind::Tarball, Kind::Package),
    };
    match (&kind, &present.package, &present.script) {
        (Kind::Tarball, Some((pm, _)), _) => Err(Problem::new(
            codes::ENGINE_PACKAGED,
            format!(
                "the {PACKAGE} package owns the engine here: a script install beside it would take its units over"
            ),
        )
        .fix(match pm {
            Pm::Deb => format!("sudo apt-get install --only-upgrade {PACKAGE}   (update it as doze was)"),
            Pm::Rpm => format!("sudo dnf upgrade {PACKAGE}   (update it as doze was)"),
        })),
        (Kind::Package(_), _, Some(_)) => Err(Problem::new(
            codes::ENGINE_PACKAGED,
            format!(
                "a script install of the engine is in {}: its units would hide the package's",
                lib(PREFIX)
            ),
        )
        .fix(format!(
            "{}   (keeps the data), then {}",
            inv.cmd("uninstall"),
            inv.cmd("install")
        ))),
        _ => Ok(kind),
    }
}

/// Single-quoted for `sh`: every value that reaches a script goes through this, whoever wrote it.
pub(crate) fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The command that says `text` on a script's stderr.
pub(crate) fn say(text: &str) -> String {
    format!("printf '%s\\n' {} >&2", quote(text))
}

/// Root's one script: the file copied into a directory of root's own and checked again there (the person's
/// temporary directory is writable by their other processes), then installed; `user` added to the group.
pub(crate) fn install_script(
    kind: &Kind,
    file: &str,
    sha256: &str,
    version: &str,
    user: Option<&str>,
    prefix: &str,
) -> String {
    let name = match kind {
        Kind::Package(Pm::Deb) => "engine.deb",
        Kind::Package(Pm::Rpm) => "engine.rpm",
        Kind::Tarball => "engine.tar.gz",
    };
    let mut s = format!(
        "set -e\nd=$(mktemp -d)\ntrap 'rm -rf \"$d\"' EXIT\ncp {} \"$d/{name}\"\n\
         [ \"$(sha256sum \"$d/{name}\" | cut -d' ' -f1)\" = {sum} ] || \
         {{ echo 'the engine file changed after doze checked it; nothing was installed' >&2; exit 4; }}\n",
        quote(file),
        sum = quote(sha256),
    );
    match kind {
        Kind::Package(Pm::Deb) => s.push_str(&format!("apt-get install -y \"$d/{name}\"\n")),
        Kind::Package(Pm::Rpm) => s.push_str(&format!("dnf install -y \"$d/{name}\"\n")),
        Kind::Tarball => {
            let lib = quote(&lib(prefix));
            s.push_str(&format!(
                "tar -xzf \"$d/{name}\" -C \"$d\"\n\"$d/doze-containers/install.sh\" --prefix {}\n\
                 install -m 0755 \"$d/doze-containers/uninstall.sh\" {lib}/uninstall.sh\n\
                 printf '%s\\n' {} > {lib}/RELEASE\n",
                quote(prefix),
                quote(version),
            ));
        }
    }
    if let Some(u) = user {
        s.push_str(&format!("usermod -aG {GROUP} {}\n", quote(u)));
    }
    s
}

/// The members a line of the machine's groups names (`doze-containers:x:998:ann,ben`).
pub(crate) fn members(line: &str) -> impl Iterator<Item = &str> {
    let last = line.trim().splitn(4, ':').nth(3).unwrap_or_default();
    last.split(',').filter(|who| !who.is_empty())
}

/// Everybody in the group: whom its line names, and whose own first group it is, which only the machine's list of people
/// (`getent passwd`) says.
pub(crate) fn everybody<'a>(line: &'a str, people: &'a str) -> Vec<&'a str> {
    let id = line.trim().split(':').nth(2).filter(|id| !id.is_empty());
    let theirs = people.lines().filter_map(|person| {
        let mut parts = person.split(':');
        let name = parts.next().filter(|name| !name.is_empty())?;
        (id.is_some() && parts.nth(2) == id).then_some(name)
    });
    let mut all: Vec<&str> = members(line).collect();
    for name in theirs {
        if !all.contains(&name) {
            all.push(name);
        }
    }
    all
}

/// The script that adds `user` to the group, when the engine is already in place.
pub(crate) fn group_script(user: &str) -> String {
    format!("set -e\nusermod -aG {GROUP} {}\n", quote(user))
}

/// Root's script for `uninstall`: the package removed by its manager, a script install by its own uninstaller.
/// `delete_data`: images, volumes and the group go too. Nothing at all goes while something is mounted there or that cannot
/// be told: `rm` would go into the mount. The uninstaller and the package are never asked to delete the data, for neither
/// looks as closely; the package is purged only once the data is gone.
pub(crate) fn uninstall_script(present: &Present, delete_data: bool, at: &At) -> String {
    let (prefix, data) = (at.prefix.as_str(), at.data.as_str());
    let mut s = String::from("set -e\n");
    if delete_data {
        s.push_str(&nothing_mounted(data, &at.mounts));
        s.push_str("nothing_mounted 'nothing is removed'\n");
    }
    if present.script.is_some() {
        s.push_str(&format!("{}/uninstall.sh\n", quote(&lib(prefix))));
    }
    match present.package.as_ref().map(|(pm, _)| *pm) {
        Some(Pm::Deb) => s.push_str(&format!("apt-get remove -y {PACKAGE}\n")),
        Some(Pm::Rpm) => s.push_str(&format!("dnf remove -y {PACKAGE}\n")),
        None => {}
    }
    if delete_data {
        s.push_str(&format!(
            "nothing_mounted 'it stays'\nrm -rf -- {}\ngroupdel {GROUP} 2>/dev/null || true\n",
            quote(data),
        ));
        // One that was removed earlier is still in dpkg's list too.
        s.push_str(&format!(
            "status=$(dpkg-query -W -f '${{db:Status-Status}}' {PACKAGE} 2>/dev/null) || status=\n\
             if [ \"$status\" = config-files ]; then apt-get purge -y {PACKAGE}; fi\n"
        ));
    }
    s
}

/// `$at` as the list of mounts writes it: a space, a tab, a new line and a backslash are `\` and three digits there.
const LISTED: &str = r#"listed=$(printf '%s\n' "$at" | LC_ALL=C sed -e ':a' -e '$!{' -e N -e ba -e '}' -e 's/\\/\\134/g' -e 's/ /\\040/g' -e "s/$(printf '\t')/\\\\011/g" -e 's/\n/\\012/g')"#;

/// The shell function that ends the script when a disk is mounted at `data` or under it, or when the list of `mounts` does
/// not say; its argument is what comes of that. The list has the place itself, wherever a link above it leads. A `data`
/// that is a link goes as a link, whatever is mounted where it leads.
fn nothing_mounted(data: &str, mounts: &str) -> String {
    let (data, mounts) = (quote(data), quote(mounts));
    format!(
        "nothing_mounted () {{\n\
         up=$(cd -P -- \"$(dirname -- {data})\" && pwd) || up=$(dirname -- {data})\n\
         at=$up/$(basename -- {data})\n\
         {LISTED}\n\
         found=0; grep -qF -e \" $listed/\" -e \" $listed \" -- {mounts} || found=$?\n\
         if [ $found = 0 ]; then printf '%s\\n' \"something is mounted at $at or under it: $1\" >&2; exit 3; fi\n\
         if [ $found != 1 ]; then printf '%s\\n' \"whether something is mounted under $at cannot be told: $1\" >&2; exit 3; fi\n\
         }}\n"
    )
}

/// Where the engine is, its data, and the machine's list of mounts ([`PREFIX`], [`DATA`], `/proc/mounts`, or all three
/// under a test's root).
#[derive(Debug, Clone)]
pub(crate) struct At {
    pub prefix: String,
    pub data: String,
    pub mounts: String,
}

impl At {
    pub(crate) fn of(at: impl Fn(&str) -> std::path::PathBuf) -> At {
        let at = |path| at(path).display().to_string();
        At {
            prefix: at(PREFIX),
            data: at(DATA),
            mounts: at("/proc/mounts"),
        }
    }
}

/// Root's script that takes `user` out of the group, for an engine that others go on using.
pub(crate) fn leave_script(user: &str) -> String {
    format!("set -e\ngpasswd -d {} {GROUP}\n", quote(user))
}
