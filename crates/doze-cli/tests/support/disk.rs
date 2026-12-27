//! A disk of a test's own, mounted on a folder: a small image on a Mac, a folder of its own on Linux, where only root may.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Mounted until it is dropped.
pub(crate) struct Disk(PathBuf);

impl Disk {
    /// On the folder `at`, with a file `film` on it; what it is made of is in `beside`. `None`: this user may
    /// not mount one, and `DOZE_TEST_MOUNTS` does not say that it must.
    pub(crate) fn on(at: &Path, beside: &Path) -> Option<Disk> {
        std::fs::create_dir_all(at).unwrap();
        std::fs::create_dir_all(beside).unwrap();
        let s = OsStr::new;
        let run = |program: &str, args: &[&OsStr]| {
            let out = Command::new(program).args(args).output();
            out.is_ok_and(|o| o.status.success())
        };
        let mac = cfg!(target_os = "macos");
        let made = if mac {
            let image = beside.join("disk.dmg");
            let make = ["create", "-size", "4m", "-fs", "HFS+", "-volname", "dz"].map(s);
            let put = ["attach", "-nobrowse", "-mountpoint"].map(s);
            run("hdiutil", &[&make[..], &[image.as_os_str()]].concat())
                && run(
                    "hdiutil",
                    &[&put[..], &[at.as_os_str(), image.as_os_str()]].concat(),
                )
        } else {
            // Of the same disk, so its number is that of the folder around it.
            run("mount", &[s("--bind"), beside.as_os_str(), at.as_os_str()])
        };
        let must = mac || std::env::var_os("DOZE_TEST_MOUNTS").is_some();
        assert!(made || !must, "a disk is mounted");
        made.then(|| {
            std::fs::write(at.join("film"), "mine").unwrap();
            Disk(at.to_owned())
        })
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        // Whoever indexes a new disk is in the way for a moment.
        for _ in 0..100 {
            let ended = if cfg!(target_os = "macos") {
                let mut c = Command::new("hdiutil");
                c.args(["detach", "-quiet"]).arg(&self.0).status()
            } else {
                Command::new("umount").arg(&self.0).status()
            };
            if ended.is_ok_and(|s| s.success()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        eprintln!("{} is still mounted", self.0.display());
    }
}
