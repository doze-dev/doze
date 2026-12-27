//! Unpacking a verified archive into the cache (Go's `ensureDownload` tail): into `<dir>.tmp` first, its `bin/` moved
//! to the top if the archive nests it, the archive's checksum recorded beside it, then renamed into place, so a
//! half-unpacked build is never mistaken for a whole one. The `tar` crate keeps every entry inside the folder (Go's
//! check covered `..` names but would write through a symlink the archive made).

use doze_order::Order;
use std::io;
use std::path::{Path, PathBuf};

/// Where an unpacked build records the checksum of the archive it came from (Go's `.doze-archive-sha`).
pub const SHA_FILE: &str = ".doze-archive-sha";

/// The checksum a cached build was unpacked from, if it says.
pub fn recorded_sha(content_dir: &Path) -> Option<String> {
    let s = std::fs::read_to_string(content_dir.join(SHA_FILE)).ok()?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// Whether a folder exists and has something in it.
pub fn has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some())
}

/// Unpacks the `.tar.gz` bytes into `content_dir`, which ends up with a non-empty `bin/`; returns that `bin/`.
pub fn unpack(archive: &[u8], content_dir: &Path, digest: &str) -> Result<PathBuf, String> {
    // Appended, never `with_extension` (which would make `0.2.1-x` and `0.2.2-x` share `0.2.tmp`), and per process.
    let mut tmp_name = content_dir.as_os_str().to_owned();
    tmp_name.push(format!(".tmp{}", std::process::id()));
    let tmp = PathBuf::from(tmp_name);
    // Under the build's lock: what an earlier child (killed mid-unpack) left is cleared first.
    clear_tmps(content_dir);
    let r = unpack_via(archive, content_dir, digest, &tmp);
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    r
}

/// Every `<build>.tmp*` beside the build.
pub(crate) fn clear_tmps(content_dir: &Path) {
    let (Some(parent), Some(name)) = (content_dir.parent(), content_dir.file_name()) else {
        return;
    };
    let prefix = format!("{}.tmp", name.to_string_lossy());
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for e in entries.flatten() {
        if e.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

fn unpack_via(
    archive: &[u8],
    content_dir: &Path,
    digest: &str,
    tmp: &Path,
) -> Result<PathBuf, String> {
    let tmp = tmp.to_path_buf();
    untar(archive, &tmp, UNPACKED_LIMIT).map_err(|e| format!("extracting: {e}"))?;
    // Nobody else may change a binary in place (Go kept a 0666 or 0777 entry's write bits; fetch.md D-modes).
    doze_os::fs::drop_shared_write(&tmp).map_err(|e| format!("extracting: {e}"))?;
    let bin = find_bin(&tmp).ok_or("the archive has no bin/ directory")?;
    if let Some(inner) = bin.parent().filter(|p| *p != tmp) {
        for e in std::fs::read_dir(inner)
            .map_err(|e| e.to_string())?
            .flatten()
        {
            std::fs::rename(e.path(), tmp.join(e.file_name())).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(tmp.join(SHA_FILE), format!("{digest}\n")).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(content_dir);
    if let Some(parent) = content_dir.parent() {
        doze_os::fs::create_private(parent).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, content_dir).map_err(|e| e.to_string())?;
    let bin = content_dir.join("bin");
    if !has_files(&bin) {
        return Err("the build has no executables".into());
    }
    Ok(bin)
}

/// The most an archive may unpack to (the largest module build is some tens of MB): a small archive that inflates
/// without end is refused instead of filling the disk.
const UNPACKED_LIMIT: u64 = 4 << 30;

/// A reader that fails once more than `left` bytes have come through.
struct Capped<R> {
    inner: R,
    left: u64,
}

impl<R: io::Read> io::Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.left = self
            .left
            .checked_sub(n as u64)
            .ok_or_else(|| io::Error::other("the archive unpacks to more than doze accepts"))?;
        Ok(n)
    }
}

/// Unpacks `.tar.gz` bytes into `dest` as they are (no `bin/` asked for), under the same size cap: a service's
/// download.
pub fn untar_into(archive: &[u8], dest: &Path) -> io::Result<()> {
    untar(archive, dest, UNPACKED_LIMIT)
}

fn untar(archive: &[u8], dest: &Path, cap: u64) -> io::Result<()> {
    doze_os::fs::create_private(dest)?;
    let gz = Capped {
        inner: flate2::read::GzDecoder::new(archive),
        left: cap,
    };
    let mut a = tar::Archive::new(gz);
    // Modes are kept to their permission bits (setuid and setgid dropped), as Go masked with 0o777.
    a.set_preserve_permissions(false);
    a.set_overwrite(true);
    a.unpack(dest)
}

/// The first `bin` folder, breadth first (the top's own before a nested one).
fn find_bin(root: &Path) -> Option<PathBuf> {
    let mut queue = vec![root.to_path_buf()];
    while !queue.is_empty() {
        let mut next = Vec::new();
        for dir in queue {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut subdirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                // A real folder only: a `bin` that is a link (to `/usr/bin`, say) is not the build's.
                .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
                .collect();
            subdirs.order();
            if let Some(b) = subdirs
                .iter()
                .find(|p| p.file_name().is_some_and(|n| n == "bin"))
            {
                return Some(b.clone());
            }
            next.extend(subdirs);
        }
        queue = next;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A `.tar.gz` holding `files` (path, contents, executable).
    pub(crate) fn targz(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        for (path, body, exe) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(body.len() as u64);
            h.set_mode(if *exe { 0o755 } else { 0o644 });
            h.set_cksum();
            b.append_data(&mut h, path, *body).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn a_nested_bin_comes_to_the_top_and_the_sha_is_kept() {
        let tmp = tempfile::Builder::new()
            .prefix("doze-fetch-archive-")
            .tempdir()
            .unwrap();
        let d = tmp.path();
        let content = d.join("viewdb/9.1.1-x");
        let a = targz(&[
            ("viewdb-9/bin/viewdb-server", b"#!", true),
            ("viewdb-9/README", b"r", false),
        ]);
        let bin = unpack(&a, &content, "sha256:ab").unwrap();
        assert!(bin.join("viewdb-server").exists() && content.join("README").exists());
        assert_eq!(recorded_sha(&content).as_deref(), Some("sha256:ab"));
        assert!(
            !d.join(format!("viewdb/9.1.1-x.tmp{}", std::process::id()))
                .exists()
        );
        let none = targz(&[("lib/x.so", b"x", false)]);
        assert!(
            unpack(&none, &d.join("other"), "sha256:1")
                .unwrap_err()
                .contains("no bin/")
        );
    }

    /// Audit F1, minor 7: a `bin` that is a link out of the build is not taken as its `bin/`; an archive that inflates
    /// past the cap is refused.
    #[test]
    fn a_linked_bin_and_an_inflating_archive_are_refused() {
        let tmp = tempfile::Builder::new()
            .prefix("doze-fetch-link-")
            .tempdir()
            .unwrap();
        let d = tmp.path();
        let outside = d.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("tool"), b"x").unwrap();
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        h.set_cksum();
        b.append_link(&mut h, "bin", &outside).unwrap();
        let a = b.into_inner().unwrap().finish().unwrap();
        let content = d.join("cache/x/1-t");
        assert!(unpack(&a, &content, "sha256:ab").is_err());
        assert!(!content.join("bin/tool").exists());
        let big = targz(&[("bin/zeros", &vec![0u8; 2 << 20], true)]);
        let err = untar(&big, &d.join("big"), 1 << 20).unwrap_err();
        assert!(format!("{err:?}").contains("more than"), "{err:?}");
    }

    /// F1 audit 2, minor 3: a failed unpack leaves no tmp folder, and one left by an earlier child is cleared.
    #[test]
    fn a_failed_unpack_leaves_no_tmp() {
        let tmp = tempfile::Builder::new()
            .prefix("doze-fetch-tmp-")
            .tempdir()
            .unwrap();
        let d = tmp.path();
        let content = d.join("v/1-t");
        std::fs::create_dir_all(d.join("v/1-t.tmp999999")).unwrap();
        assert!(unpack(b"not an archive", &content, "sha256:1").is_err());
        let left: Vec<_> = std::fs::read_dir(d.join("v")).unwrap().flatten().collect();
        assert!(left.is_empty(), "{left:?}");
    }

    /// F1 audit 3, minors 1 and 2: setuid and setgid are dropped and nobody but the user may write what is unpacked
    /// (4755 becomes 755, 0777 becomes 755, 0666 becomes 644). Unix only: Windows has no modes to read.
    #[test]
    fn unpacked_modes_lose_setuid_and_shared_write() {
        let tmp = tempfile::Builder::new()
            .prefix("doze-fetch-modes-")
            .tempdir()
            .unwrap();
        let d = tmp.path();
        let content = d.join("x/1-t");
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        for (path, mode) in [("bin/suid", 0o4755), ("bin/ww", 0o777), ("share/f", 0o666)] {
            let mut h = tar::Header::new_gnu();
            h.set_size(1);
            h.set_mode(mode);
            h.set_cksum();
            b.append_data(&mut h, path, &b"x"[..]).unwrap();
        }
        let a = b.into_inner().unwrap().finish().unwrap();
        unpack(&a, &content, "sha256:ab").unwrap();
        for (path, want) in [("bin/suid", 0o755), ("bin/ww", 0o755), ("share/f", 0o644)] {
            if let Some(m) = doze_os::fs::mode(&content.join(path)) {
                assert_eq!(m, want, "{path}: {m:o}");
            }
        }
    }

    /// Go's `TestADownloadCannotEscapeItsDirectory`: an entry naming a path outside is not written there.
    #[test]
    fn an_archive_cannot_write_outside_its_folder() {
        let tmp = tempfile::Builder::new()
            .prefix("doze-fetch-escape-")
            .tempdir()
            .unwrap();
        let d = tmp.path();
        let content = d.join("cache/x/1-t");
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(1);
        h.set_mode(0o755);
        // set_path refuses "..", so the name goes into the header's raw bytes as a hostile archive would have it.
        let name = b"../../escaped";
        if let Some(raw) = h.as_old_mut().name.get_mut(..name.len()) {
            raw.copy_from_slice(name);
        }
        h.set_cksum();
        b.append(&h, &b"x"[..]).unwrap();
        let mut h = tar::Header::new_gnu();
        h.set_size(1);
        h.set_mode(0o755);
        h.set_cksum();
        b.append_data(&mut h, "bin/ok", &b"y"[..]).unwrap();
        let a = b.into_inner().unwrap().finish().unwrap();
        let _ = unpack(&a, &content, "sha256:ab");
        assert!(!d.join("cache/escaped").exists() && !d.join("escaped").exists());
    }
}
