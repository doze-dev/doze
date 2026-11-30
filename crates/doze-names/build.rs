//! The build id of the network daemon's and the repair helper's code (`DOZE_NETD_BUILD`): a hash of the sources
//! netd and fixd run (this crate's and doze-os's, tests left out: a test-only change must not make every machine
//! reinstall, and so restart, its network daemon), their manifests and the workspace's `Cargo.lock` (a dependency
//! bump is other code), and the crate's version. Every program that links doze-names gets the same id from the same
//! inputs, so the doze CLI and the desktop app agree on it, and a doze whose netd or fixd code differs from the
//! installed helper's sees that (`crate::helper_build`). FNV-1a, std only: an identity, not a security check (setup
//! copies the helper as root; nobody else can change it).

use std::path::{Path, PathBuf};

/// Whether a source file is a test's: `tests.rs`, `*_tests.rs`, or anything under a `tests` folder (`p` is the
/// path below the source folder, so where the checkout lives does not count).
fn test_only(p: &Path) -> bool {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    name == "tests.rs"
        || name.ends_with("_tests.rs")
        || p.components().any(|c| c.as_os_str() == "tests")
}

fn files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(root, &p, out);
        } else if p.extension().is_some_and(|x| x == "rs")
            && !test_only(p.strip_prefix(root).unwrap_or(&p))
        {
            out.push(p);
        }
    }
}

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));
    let dirs = [here.join("src"), here.join("../doze-os/src")];
    let mut all = Vec::new();
    for d in &dirs {
        println!("cargo:rerun-if-changed={}", d.display());
        files(d, d, &mut all);
    }
    all.sort();
    let manifests = [
        here.join("Cargo.toml"),
        here.join("../doze-os/Cargo.toml"),
        here.join("../../Cargo.lock"),
    ];
    for m in &manifests {
        println!("cargo:rerun-if-changed={}", m.display());
    }
    all.extend(manifests);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(std::env::var("CARGO_PKG_VERSION")
        .unwrap_or_default()
        .as_bytes());
    for f in &all {
        // The path from the crate (not the absolute one), so a checkout anywhere gives the same id.
        let rel = f.strip_prefix(&here).unwrap_or(f);
        eat(rel.to_string_lossy().as_bytes());
        eat(&std::fs::read(f).unwrap_or_default());
    }
    println!("cargo:rustc-env=DOZE_NETD_BUILD={h:016x}");
}
