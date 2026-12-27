#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::plan::*;
use super::{sha256, version_in};

const INV: Invocation = Invocation::DOZE;
use doze_containers_view::Invocation;
use doze_containers_view::problem::codes;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

/// The engine's release as doze-containers' engine-release.yml lists it in its run summary (engine/v0.1.0's names,
/// PACKAGING.md §11): every file `install` may fetch is one of these, and the sums are `sha256sum`'s lines.
const RELEASE: [&str; 8] = [
    "doze-containers-0.1.0-darwin-arm64.tar.gz",
    "doze-containers-0.1.0-linux-x86_64.tar.gz",
    "doze-containers-0.1.0-linux-arm64.tar.gz",
    "doze-containers_0.1.0_amd64.deb",
    "doze-containers_0.1.0_arm64.deb",
    "doze-containers-0.1.0-1.x86_64.rpm",
    "doze-containers-0.1.0-1.aarch64.rpm",
    "doze-containers.rb",
];

#[test]
fn the_release_names_are_the_engine_releases_own() {
    let kinds = [
        Kind::Tarball,
        Kind::Package(Pm::Deb),
        Kind::Package(Pm::Rpm),
    ];
    for machine in ["x86_64", "aarch64"] {
        for kind in &kinds {
            let name = asset(kind, "0.1.0", machine).unwrap();
            assert!(
                RELEASE.contains(&name.as_str()),
                "{name} is not a file of the release"
            );
            assert_eq!(kind_of_file(&name).as_ref(), Some(kind), "{name}");
        }
    }
    assert_eq!(
        asset(&Kind::Tarball, "0.1.0", "x86_64").unwrap(),
        "doze-containers-0.1.0-linux-x86_64.tar.gz"
    );
    assert_eq!(
        asset(&Kind::Tarball, "0.1.0", "aarch64").unwrap(),
        "doze-containers-0.1.0-linux-arm64.tar.gz"
    );
    assert_eq!(SUMS, "SHA256SUMS");
    assert!(asset(&Kind::Tarball, "0.1.0", "riscv64").is_none());
}

#[test]
fn a_checksum_line_is_found_by_its_exact_name_in_either_mode() {
    // SHA256SUMS as the release writes it (`sha256sum -- *`), one line per file, and one in binary mode.
    let mut sums = String::new();
    for (i, name) in RELEASE.iter().enumerate() {
        sums.push_str(&format!("{}  {name}\n", format!("{i:x}").repeat(64)));
    }
    let b = "B".repeat(64);
    sums.push_str(&format!(
        "{b} *other-0.1.0-linux-arm64.tar.gz\nnot a line\n"
    ));
    assert_eq!(
        checksum_for(&sums, "doze-containers-0.1.0-linux-arm64.tar.gz").unwrap(),
        "2".repeat(64)
    );
    assert_eq!(
        checksum_for(&sums, "other-0.1.0-linux-arm64.tar.gz").unwrap(),
        "b".repeat(64)
    );
    assert!(checksum_for(&sums, "linux-arm64.tar.gz").is_none());
    assert!(checksum_for("abc  f\n", "f").is_none(), "not a sha256");
}

#[test]
fn a_package_version_compares_without_its_packaging_release() {
    assert_eq!(upstream("0.4.0-1"), "0.4.0");
    assert_eq!(upstream("0.4.0"), "0.4.0");
    assert_eq!(upstream("0.4.0-rc1"), "0.4.0-rc1");
}

#[test]
fn the_channel_follows_doze_and_never_puts_one_install_beside_another() {
    let none = Present::default();
    assert_eq!(decide(&none, None, None, &INV).unwrap(), Kind::Tarball);
    assert_eq!(
        decide(&none, Some(Pm::Deb), None, &INV).unwrap(),
        Kind::Package(Pm::Deb)
    );
    assert_eq!(
        decide(&none, None, Some("engine.rpm"), &INV).unwrap(),
        Kind::Package(Pm::Rpm)
    );
    let packaged = Present {
        package: Some((Pm::Deb, "0.3.0".into())),
        ..Present::default()
    };
    let e = decide(&packaged, None, None, &INV).unwrap_err();
    assert_eq!(e.code, codes::ENGINE_PACKAGED);
    // The package updates over its own install.
    assert!(decide(&packaged, Some(Pm::Deb), None, &INV).is_ok());
    let scripted = Present {
        script: Some("0.3.0".into()),
        ..Present::default()
    };
    assert_eq!(
        decide(&scripted, Some(Pm::Rpm), None, &INV)
            .unwrap_err()
            .code,
        codes::ENGINE_PACKAGED
    );
    assert!(
        decide(&scripted, None, None, &INV).is_ok(),
        "a script install updates in place"
    );
    assert_eq!(
        decide(&none, None, Some("engine.zip"), &INV)
            .unwrap_err()
            .code,
        codes::USAGE
    );
}

#[test]
fn the_uninstall_script_removes_each_install_and_the_data_only_when_asked() {
    let both = Present {
        package: Some((Pm::Deb, "0.4.0".into())),
        script: Some("0.4.0".into()),
        enabled: true,
        uninstaller: true,
        untold: None,
    };
    let keep = uninstall_script(&both, false, &real());
    assert!(keep.contains("'/usr/local/lib/doze-containers'/uninstall.sh\n"));
    assert!(keep.contains("apt-get remove -y doze-containers"));
    assert!(!keep.contains("rm -rf") && !keep.contains("groupdel"));
    let rpm = Present {
        package: Some((Pm::Rpm, "0.4.0".into())),
        ..Present::default()
    };
    let gone = uninstall_script(&rpm, true, &real());
    assert!(gone.contains("dnf remove -y doze-containers"));
    assert!(gone.contains("/proc/mounts") && gone.contains("rm -rf -- '/var/lib/doze-containers'"));
    assert!(gone.contains("groupdel doze-containers"));
    // Debian's purge deletes the data without a look of its own to rely on: it comes once that is gone.
    let deb = uninstall_script(&both, true, &real());
    let (first, last) = deb.split_once("rm -rf --").unwrap();
    assert!(first.contains("apt-get remove -y") && !first.contains("purge"));
    assert!(last.contains("apt-get purge -y doze-containers"));
}

fn real() -> At {
    At::of(|p| Path::new(p).to_owned())
}

/// The data goes only while nothing is mounted under it: `rm` would go into the mount.
#[test]
fn data_with_something_mounted_under_it_stays() {
    // A folder whose name a shell would run, break at or end a quote with.
    let root = std::env::temp_dir().join(format!(
        "dz-mounts-{} $(touch ran) 'q'\n\tx\\",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("data/layers")).unwrap();
    // The engine's own uninstaller, which deletes the data by itself when it is asked to.
    let own = root.join("prefix/lib/doze-containers/uninstall.sh");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(
        &own,
        "#!/bin/sh\nlib=$(dirname \"$0\"); : > \"$lib/../../ran\"\n[ \"${1:-}\" != --purge ] || rm -rf \"$lib/../../../data\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ran = root.join("prefix/ran");
    let at = At {
        prefix: root.join("prefix").display().to_string(),
        data: root.join("data").display().to_string(),
        mounts: root.join("mounts").display().to_string(),
    };
    let present = Present {
        script: Some("0.4.0".into()),
        ..Present::default()
    };
    let script = uninstall_script(&present, true, &at).replace("groupdel", "true");
    let real = std::fs::canonicalize(root.join("data")).unwrap();
    // As the kernel writes a path in the list.
    let real = real.display().to_string().replace('\\', r"\134");
    let real = real
        .replace(' ', r"\040")
        .replace('\t', r"\011")
        .replace('\n', r"\012");
    // Under the data, and the data itself on a disk of its own.
    for mounted in [format!("{real}/layers/1"), real.clone()] {
        std::fs::write(&at.mounts, format!("overlay {mounted} overlay rw 0 0\n")).unwrap();
        let (ok, said) = sh(&script);
        assert!(!ok && said.contains("something is mounted at"), "{said}");
        assert!(root.join("data/layers").is_dir(), "{said}");
        assert!(!ran.exists(), "looked before anything was removed");
    }
    // The list of mounts cannot be read: that is not "nothing is mounted".
    std::fs::remove_file(&at.mounts).unwrap();
    let (ok, said) = sh(&script);
    assert!(!ok && said.contains("cannot be told"), "{said}");
    assert!(root.join("data/layers").is_dir() && !ran.exists(), "{said}");
    std::fs::write(&at.mounts, "proc /proc proc rw 0 0\n").unwrap();
    // Something is mounted while the programs go: the data is looked at once more.
    let program = std::fs::read_to_string(&own).unwrap();
    let mounts = r#"cat >> "$lib/../../../mounts" <<'E'"#;
    let mounting = format!("{program}{mounts}\noverlay {real}/layers/1 overlay rw 0 0\nE\n");
    std::fs::write(&own, mounting).unwrap();
    let (ok, said) = sh(&script);
    assert!(!ok && said.contains("it stays"), "{said}");
    assert!(root.join("data/layers").is_dir() && ran.exists(), "{said}");
    std::fs::write(&own, program).unwrap();
    std::fs::write(&at.mounts, "proc /proc proc rw 0 0\n").unwrap();
    let (ok, said) = sh(&script);
    assert!(ok, "{said}");
    assert!(!root.join("data").exists() && !Path::new("ran").exists());
    std::fs::remove_dir_all(&root).unwrap();
}

fn sh(script: &str) -> (bool, String) {
    let out = Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Root's script, run for real (as this user) on a stub release under a temporary prefix: the file is copied and
/// checked again, unpacked, its installer run with the prefix, the uninstaller and RELEASE left beside the programs;
/// a file that changed after the check is refused before anything is installed.
#[test]
fn the_install_script_checks_the_file_again_and_installs_from_it() {
    if Command::new("sha256sum").arg("--version").output().is_err() {
        return; // root's script needs coreutils' sha256sum (every Linux; macOS 15 and later)
    }
    let root = std::env::temp_dir().join(format!("dz-install-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let src = root.join("src/doze-containers");
    std::fs::create_dir_all(&src).unwrap();
    let prefix = root.join("prefix");
    std::fs::write(
        src.join("install.sh"),
        "#!/bin/sh\nset -eu\n[ \"$1\" = --prefix ]\nmkdir -p \"$2/lib/doze-containers\"\necho ran > \"$2/lib/doze-containers/doze-containerd\"\n",
    )
    .unwrap();
    std::fs::write(src.join("uninstall.sh"), "#!/bin/sh\necho removed\n").unwrap();
    let tarball = root.join("engine.tar.gz");
    let made = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "chmod +x {0}/install.sh {0}/uninstall.sh && tar -czf {1} -C {2} doze-containers",
            src.display(),
            tarball.display(),
            root.join("src").display()
        ))
        .status()
        .unwrap();
    assert!(made.success());
    let sha = sha256(&std::fs::read(&tarball).unwrap());
    let script = install_script(
        &Kind::Tarball,
        &tarball.display().to_string(),
        &sha,
        "0.4.0",
        None,
        &prefix.display().to_string(),
    );
    let (ok, said) = sh(&script);
    assert!(ok, "{said}\n{script}");
    let lib = prefix.join("lib/doze-containers");
    assert_eq!(
        std::fs::read_to_string(lib.join("RELEASE")).unwrap(),
        "0.4.0\n"
    );
    assert!(lib.join("doze-containerd").exists() && lib.join("uninstall.sh").exists());

    // The same script with another file's sum: refused, nothing more installed.
    std::fs::remove_dir_all(&prefix).unwrap();
    let wrong = install_script(
        &Kind::Tarball,
        &tarball.display().to_string(),
        &"0".repeat(64),
        "0.4.0",
        None,
        &prefix.display().to_string(),
    );
    let (ok, _) = sh(&wrong);
    assert!(!ok && !prefix.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_group_is_added_for_the_person_named_and_quoted() {
    let s = install_script(
        &Kind::Package(Pm::Deb),
        "/tmp/x/doze-containers_0.4.0_amd64.deb",
        &"a".repeat(64),
        "0.4.0",
        Some("o'brien"),
        "/usr/local",
    );
    assert!(s.contains("apt-get install -y \"$d/engine.deb\""));
    assert!(s.contains("usermod -aG doze-containers 'o'\\''brien'"));
    assert_eq!(
        group_script("ann"),
        "set -e\nusermod -aG doze-containers 'ann'\n"
    );
}

/// A person's own file is of the version it says, not of the one this program would fetch.
#[test]
fn a_file_says_its_own_version() {
    let dir = std::env::temp_dir().join(format!("dz-version-in-{}", std::process::id()));
    let set = dir.join("doze-containers");
    std::fs::create_dir_all(&set).unwrap();
    // As `xtask containers-assets` writes them: VERSION is the commit.
    std::fs::write(set.join("VERSION"), "fec68bd497a1").unwrap();
    let manifest = "{\n  \"format\": 1,\n  \"engine\": \"0.1.99\",\n  \"dirty\": false\n}\n";
    std::fs::write(set.join("manifest.json"), manifest).unwrap();
    let file = dir.join("it.tar.gz");
    let run = |program: &str, args: &[&str]| {
        let out = Command::new(program).args(args).output().ok()?;
        let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        out.status.success().then_some(said)
    };
    let (dir_s, file_s) = (dir.to_str().unwrap(), file.to_str().unwrap());
    run("tar", &["-C", dir_s, "-czf", file_s, "doze-containers"]).unwrap();
    let said = version_in(run, &Kind::Tarball, &file);
    std::fs::remove_file(set.join("manifest.json")).unwrap();
    run("tar", &["-C", dir_s, "-czf", file_s, "doze-containers"]).unwrap();
    let unsaid = version_in(run, &Kind::Tarball, &file);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(said.as_deref(), Some("0.1.99"));
    assert_eq!(unsaid, None);
    // A package's has its packaging release too.
    let deb = |_: &str, _: &[&str]| Some("0.1.99-1".to_owned());
    let deb = version_in(deb, &Kind::Package(Pm::Deb), &file);
    assert_eq!(deb.as_deref(), Some("0.1.99"));
}

#[test]
fn everybody_in_the_group_is_whom_it_names_and_whose_first_group_it_is() {
    let people = "root:x:0:0::/root:/bin/sh\nann:x:1000:1000::/h/ann:/bin/sh\nben:x:1001:998::/h/ben:/bin/sh\n\n:x:9:998\n";
    let of = |line| everybody(line, people);
    assert_eq!(of("doze-containers:x:998:ann\n"), ["ann", "ben"]);
    assert_eq!(of("doze-containers:x:998:ben,ann"), ["ben", "ann"]);
    assert_eq!(of("doze-containers:x:997:"), Vec::<&str>::new());
    // No group, or a line cut short, names nobody.
    for line in ["", "doze-containers", "doze-containers:x:"] {
        assert_eq!(of(line), Vec::<&str>::new(), "{line}");
    }
}
