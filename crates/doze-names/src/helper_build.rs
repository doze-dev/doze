//! Which build of the network daemon's and the repair helper's code a program carries (its id comes from `build.rs`:
//! a hash of the sources netd and fixd run). The id is embedded in every doze binary as a marker, so the copy setup
//! installed (/Library/PrivilegedHelperTools/dev.doze.netd) can be read for it without running it: a doze whose id
//! differs from the installed helper's is a newer (or older) build, and setup installs again. The doze CLI and the
//! desktop app share the id when built from the same sources, so either may have installed the helper.

/// This program's build id of the helper code: 16 hex digits.
pub const ID: &str = env!("DOZE_NETD_BUILD");

/// The marker in the binary: `DOZE-NETD-BUILD=<id>;`. Kept by the linker (`#[used]`) whatever else is linked.
#[used]
static MARK: &str = concat!("DOZE-NETD-BUILD=", env!("DOZE_NETD_BUILD"), ";");

/// The build id a binary's bytes carry, when they carry one (an older doze carries none).
pub fn of_bytes(bytes: &[u8]) -> Option<String> {
    // The needle is made at run time, so it is not itself a marker in the binary that is read.
    let needle: Vec<u8> = ["DOZE-NETD", "-BUILD="].concat().into_bytes();
    bytes
        .windows(needle.len())
        .enumerate()
        .filter(|(_, w)| *w == needle.as_slice())
        .find_map(|(at, _)| {
            let id = bytes.get(at + needle.len()..at + needle.len() + 17)?;
            let (hex, end) = id.split_at(16);
            (end == b";" && hex.iter().all(u8::is_ascii_hexdigit))
                .then(|| String::from_utf8_lossy(hex).into_owned())
        })
}

/// The build id of the binary at `path`; `None` when it cannot be read or carries none. The last answer is kept
/// for the same file (its length and modification time), so doctor's repeated checks read the helper once.
pub fn of_file(path: &std::path::Path) -> Option<String> {
    type Seen = (
        std::path::PathBuf,
        u64,
        std::time::SystemTime,
        Option<String>,
    );
    static LAST: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
    let meta = std::fs::metadata(path).ok()?;
    let (len, at) = (meta.len(), meta.modified().ok()?);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((p, l, m, id)) = last.as_ref()
        && p == path
        && *l == len
        && *m == at
    {
        return id.clone();
    }
    let id = of_reader(std::fs::File::open(path).ok()?, CHUNK);
    *last = Some((path.to_path_buf(), len, at, id.clone()));
    id
}

/// How much of a binary is read at a time while looking for its marker.
const CHUNK: usize = 64 * 1024;
/// What each read keeps from the one before: one byte less than a whole marker (`DOZE-NETD-BUILD=` + 16 + `;`),
/// so a marker that spans two reads is whole in the second.
const OVERLAP: usize = 32;

/// The build id in what `r` reads, read `chunk` bytes at a time (memory stays at about one chunk, however large the
/// binary), stopping at the first whole marker.
pub fn of_reader(mut r: impl std::io::Read, chunk: usize) -> Option<String> {
    let mut window: Vec<u8> = Vec::with_capacity(chunk + OVERLAP);
    let mut buf = vec![0u8; chunk.max(1)];
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => return None,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        window.extend_from_slice(buf.get(..n)?);
        if let Some(id) = of_bytes(&window) {
            return Some(id);
        }
        let keep = window.len().min(OVERLAP);
        window.drain(..window.len() - keep);
    }
}

/// Whether the helper at `path` is a build other than this program's: an older doze (no id, or another one). A
/// helper that is not there is not "other" (setup's check says it is missing).
pub fn differs(path: &std::path::Path) -> bool {
    path.exists() && of_file(path).as_deref() != Some(ID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_read_back_from_a_binary_and_only_a_whole_marker_counts() {
        // Markers for the test are made at run time: a whole one written as a literal would sit in this very test
        // binary, ahead of its real marker.
        let marked = |id: &str| [b"DOZE-NETD".as_slice(), b"-BUILD=", id.as_bytes()].concat();
        assert_eq!(ID.len(), 16);
        assert!(ID.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(MARK.ends_with(';'));
        let mut bin = b"\x00\x01DOZE-NETD-BUILD=\x00garbage".to_vec();
        bin.extend_from_slice(MARK.as_bytes());
        bin.extend_from_slice(b"\x00tail");
        assert_eq!(
            of_bytes(&bin).as_deref(),
            Some(ID),
            "the bare needle is passed over"
        );
        assert_eq!(of_bytes(b"no marker here"), None);
        assert_eq!(of_bytes(&marked("0123456789abcdef")), None, "no terminator");
        assert_eq!(
            of_bytes(&marked("0123456789abcdef;")).as_deref(),
            Some("0123456789abcdef")
        );
        // Read in chunks: a marker across a chunk boundary is found whole, wherever it falls; none, or one cut short at
        // the end, is none.
        let whole = marked("0123456789abcdef;");
        for at in 0..60 {
            let mut bin = vec![b'x'; at];
            bin.extend_from_slice(&whole);
            bin.extend_from_slice(b"tail");
            for chunk in [8, 33, 40, 64] {
                assert_eq!(
                    of_reader(bin.as_slice(), chunk).as_deref(),
                    Some("0123456789abcdef"),
                    "marker at {at}, chunks of {chunk}"
                );
            }
        }
        assert_eq!(of_reader(&b"no marker in here at all"[..], 8), None);
        let cut = &whole[..whole.len() - 1];
        assert_eq!(of_reader(cut, 8), None, "a marker cut short at the end");
        assert_eq!(of_reader(&[][..], 8), None);
        // This very test binary carries its own marker.
        let me = std::env::current_exe().unwrap();
        assert_eq!(of_file(&me).as_deref(), Some(ID));
        assert!(!differs(&me));
        let dir = std::env::temp_dir().join(format!("dz-build-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("old");
        std::fs::write(&old, b"an older doze, no marker").unwrap();
        assert!(differs(&old));
        std::fs::write(&old, marked("0000000000000000;")).unwrap();
        assert!(differs(&old) || ID == "0000000000000000");
        assert!(!differs(&dir.join("missing")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
