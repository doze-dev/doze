//! The build id of the network daemon's and the repair helper's code (`DOZE_NETD_BUILD`): a hash of this crate's
//! sources and doze-os's (the code netd and fixd run), and the crate's version. Every program that links doze-names
//! gets the same id from the same sources, so the doze CLI and the desktop app agree on it, and a doze whose netd or
//! fixd code differs from the installed helper's sees that (`crate::helper_build`). FNV-1a, std only: an identity, not a
//! security check (setup copies the helper as root; nobody else can change it).

use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));
    let roots = [here.join("src"), here.join("../doze-os/src")];
    let mut all = Vec::new();
    for r in &roots {
        println!("cargo:rerun-if-changed={}", r.display());
        files(r, &mut all);
    }
    all.sort();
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
