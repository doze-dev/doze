//! What is mounted in a folder, with a disk of the test's own.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::fs::{Whose, remove, sort};

#[test]
fn a_place_is_read_as_the_list_writes_it() {
    let text = b"proc /proc proc rw 0 0\n/dev/sdb1 /home/me/My\\040Disk\\011\\012\\134040 ext4 rw 0 0\nbad\n";
    let all = listed(text);
    let odd = PathBuf::from("/home/me/My Disk\t\n\\040");
    assert_eq!(all, [PathBuf::from("/proc"), odd]);
    assert_eq!(plain(b"a\\"), b"a\\");
    assert_eq!(plain(b"a\\9zz"), b"a\\9zz");
}

#[test]
fn the_top_is_mounted_and_a_folder_of_ones_own_is_not() {
    assert!(disks_in(Path::new("/")).unwrap().contains(&"/".into()));
    let at = std::env::temp_dir().join(format!("dz-no-disk-{}", std::process::id()));
    std::fs::create_dir_all(at.join("a/b")).unwrap();
    assert_eq!(disks_in(&at).unwrap(), Vec::<PathBuf>::new());
    remove_whole(&at).unwrap();
    assert!(!at.exists() && disks_in(&at).unwrap().is_empty());
}

/// A disk in a folder, though its path has a space in it, keeps the folder and what is on it, whoever judges what.
#[test]
fn a_folder_with_a_disk_in_it_is_not_emptied() {
    let top = std::env::temp_dir().join(format!("dz disk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&top);
    let disk = top.join("home/projects/a disk");
    std::fs::create_dir_all(&disk).unwrap();
    std::fs::write(top.join("home/beside"), "x").unwrap();
    let Some(mounted) = Mounted::at(&disk, &top) else {
        return std::fs::remove_dir_all(&top).unwrap();
    };
    std::fs::write(disk.join("photo"), "precious").unwrap();
    let home = top.join("home");
    assert_eq!(disks_in(&home).unwrap(), std::slice::from_ref(&disk));
    assert_eq!(disks_in(&disk).unwrap(), std::slice::from_ref(&disk));
    for at in [&home, &disk] {
        let why = remove_whole(at).unwrap_err().to_string();
        assert!(why.contains("a disk is mounted at"), "{why}");
    }
    let all_dozes = |at: &Path| match at.is_dir() {
        true => Whose::Folder,
        false => Whose::Doze,
    };
    assert_eq!(sort(&home, &all_dozes).theirs, std::slice::from_ref(&disk));
    assert_eq!(
        remove(&home, &all_dozes).theirs,
        std::slice::from_ref(&disk)
    );
    assert!(disk.join("photo").is_file() && !home.join("beside").exists());
    drop(mounted);
    remove_whole(&top).unwrap();
    assert!(!top.exists());
}

/// A disk of this test's own: an image on a Mac, a folder of its own on Linux, where only root may (`None` elsewhere).
struct Mounted(PathBuf);

impl Mounted {
    fn at(at: &Path, top: &Path) -> Option<Mounted> {
        let run = |program: &str, args: &[&std::ffi::OsStr]| {
            let out = std::process::Command::new(program).args(args).output();
            out.is_ok_and(|o| o.status.success())
        };
        let made = if cfg!(target_os = "macos") {
            let image = top.join("disk.dmg");
            let s = std::ffi::OsStr::new;
            let make = ["create", "-size", "4m", "-fs", "HFS+", "-volname", "dz"].map(s);
            run("hdiutil", &[&make[..], &[image.as_os_str()]].concat())
                && run(
                    "hdiutil",
                    &[
                        s("attach"),
                        s("-nobrowse"),
                        s("-mountpoint"),
                        at.as_os_str(),
                        image.as_os_str(),
                    ],
                )
        } else {
            // Of the same disk, so its number is that of the folder around it.
            let from = top.join("from");
            std::fs::create_dir_all(&from).unwrap();
            run(
                "mount",
                &["--bind".as_ref(), from.as_os_str(), at.as_os_str()],
            )
        };
        let must = cfg!(target_os = "macos") || std::env::var_os("DOZE_TEST_MOUNTS").is_some();
        assert!(made || !must, "a disk is mounted");
        made.then(|| Mounted(at.to_owned()))
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        // Whoever indexes a new disk is in the way for a moment.
        for _ in 0..50 {
            let mut end = if cfg!(target_os = "macos") {
                let mut c = std::process::Command::new("hdiutil");
                c.args(["detach", "-quiet"]);
                c
            } else {
                std::process::Command::new("umount")
            };
            if end.arg(&self.0).status().is_ok_and(|s| s.success()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
}
