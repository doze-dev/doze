//! A folder that is not there: gone, or on a disk that is not connected.

use std::path::Path;

/// Whether the folder `dir` is gone, and not only away.
#[must_use]
pub fn gone(dir: &str) -> bool {
    let dir = Path::new(dir);
    matches!(dir.try_exists(), Ok(false)) && !away(dir, &|p| p.exists())
}

/// Where disks are mounted, and how many folders down a disk is at most: some systems have one of each person between.
const MOUNTED_IN: [(&str, usize); 4] = [
    ("/Volumes", 1),
    ("/mnt", 1),
    ("/media", 2),
    ("/run/media", 2),
];

/// Whether `dir`, which is not there, is on a disk that is not there either: what exists of its path ends above the disk,
/// or nothing of it does (a drive). The folder that disks are mounted in may be away with them: `/run/media` is, from a
/// start of the machine to the first disk.
fn away(dir: &Path, exists: &dyn Fn(&Path) -> bool) -> bool {
    let Some(near) = dir.ancestors().find(|p| exists(p)) else {
        return true;
    };
    let depth = |p: &Path| p.components().count();
    MOUNTED_IN.iter().any(|(place, down)| {
        let place = Path::new(place);
        dir.starts_with(place) && depth(near) < depth(place) + down
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_that_is_not_plugged_in_is_not_a_project_that_is_gone() {
        let there =
            |dirs: &'static [&'static str]| move |p: &Path| dirs.iter().any(|d| Path::new(d) == p);
        let cases: [(&str, &'static [&'static str], bool); 12] = [
            ("/Volumes/Work/shop", &["/", "/Volumes"], true),
            (
                "/Volumes/Work/shop",
                &["/", "/Volumes", "/Volumes/Work"],
                false,
            ),
            ("/mnt/work/shop", &["/", "/mnt"], true),
            ("/media/ann/work/shop", &["/", "/media", "/media/ann"], true),
            ("/media/ann/work/shop", &["/", "/media"], true),
            (
                "/run/media/ann/work/shop",
                &["/", "/run", "/run/media", "/run/media/ann"],
                true,
            ),
            // Made anew at each start of the machine, with the first disk.
            ("/run/media/ann/work/shop", &["/", "/run"], true),
            (
                "/run/media/ann/work/shop",
                &[
                    "/",
                    "/run",
                    "/run/media",
                    "/run/media/ann",
                    "/run/media/ann/work",
                ],
                false,
            ),
            ("/run/shop", &["/", "/run"], false),
            ("/home/ann/shop", &["/", "/home", "/home/ann"], false),
            ("/home/ann/code/shop", &["/", "/home"], false),
            ("/home/ann/shop", &[], true),
        ];
        for (dir, dirs, want) in cases {
            assert_eq!(
                away(Path::new(dir), &there(dirs)),
                want,
                "{dir} with {dirs:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_project_on_a_disk_that_is_away_is_not_gone() {
        let disks = ["/Volumes", "/mnt"];
        let disks = disks.into_iter().find(|d| Path::new(d).is_dir()).unwrap();
        assert!(!gone(&format!("{disks}/dzd-no-such-disk/shop")));
    }
}
