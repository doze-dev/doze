#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::plan::*;
use super::sha256;

const INV: Invocation = Invocation::DOZE;
use doze_containers_view::Invocation;
use doze_containers_view::problem::codes;
use std::process::Command;

#[test]
fn the_release_names_match_what_the_release_job_publishes() {
    assert_eq!(
        asset(&Kind::Tarball, "0.4.0", "x86_64").unwrap(),
        "doze-containers_0.4.0_linux_amd64.tar.gz"
    );
    assert_eq!(
        asset(&Kind::Package(Pm::Deb), "0.4.0", "aarch64").unwrap(),
        "doze-containers_0.4.0_arm64.deb"
    );
    assert_eq!(
        asset(&Kind::Package(Pm::Rpm), "0.4.0", "aarch64").unwrap(),
        "doze-containers-0.4.0-1.aarch64.rpm"
    );
    assert!(asset(&Kind::Tarball, "0.4.0", "riscv64").is_none());
}

#[test]
fn a_checksum_line_is_found_by_its_exact_name_in_either_mode() {
    let a = "a".repeat(64);
    let b = "B".repeat(64);
    let sums = format!(
        "{a}  doze_0.4.0_linux_amd64.tar.gz\n{b} *doze-containers_0.4.0_linux_amd64.tar.gz\nnot a line\n"
    );
    assert_eq!(
        checksum_for(&sums, "doze-containers_0.4.0_linux_amd64.tar.gz").unwrap(),
        "b".repeat(64)
    );
    assert!(checksum_for(&sums, "linux_amd64.tar.gz").is_none());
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
    };
    let keep = uninstall_script(&both, false, "/usr/local");
    assert!(keep.contains("'/usr/local/lib/doze-containers'/uninstall.sh\n"));
    assert!(keep.contains("apt-get remove -y doze-containers"));
    assert!(!keep.contains("rm -rf /var/lib") && !keep.contains("groupdel"));
    let rpm = Present {
        package: Some((Pm::Rpm, "0.4.0".into())),
        ..Present::default()
    };
    let gone = uninstall_script(&rpm, true, "/usr/local");
    assert!(gone.contains("dnf remove -y doze-containers"));
    assert!(gone.contains("/proc/mounts") && gone.contains("rm -rf /var/lib/doze-containers"));
    assert!(gone.contains("groupdel doze-containers"));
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
        "#!/bin/sh\nset -eu\n[ \"$1\" = --prefix ]\nmkdir -p \"$2/lib/doze-containers\"\necho ran > \"$2/lib/doze-containers/doze-containersd\"\n",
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
    assert!(lib.join("doze-containersd").exists() && lib.join("uninstall.sh").exists());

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
