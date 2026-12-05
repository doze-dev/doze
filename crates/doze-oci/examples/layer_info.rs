//! Reads a layer file and prints what is in it: `cargo run -p doze-oci --example layer_info -- <file> [tar|gzip|zstd] [-v]`.
//! A way to check the reader against layers of real images.
#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::collections::BTreeMap;

use doze_oci::{EntryKind, LayerKind, LayerLimits, read_layer};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let kind = match args.get(2).map(String::as_str) {
        Some("tar") => LayerKind::Tar,
        Some("zstd") => LayerKind::TarZstd,
        _ => LayerKind::TarGzip,
    };
    let verbose = args.iter().any(|a| a == "-v");
    let file = std::io::BufReader::new(std::fs::File::open(&args[1]).expect("open"));
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    let mut xattrs = 0u64;
    let summary = read_layer(file, kind, &LayerLimits::default(), |entry, _| {
        let name = match entry.kind {
            EntryKind::File { .. } => "file",
            EntryKind::Dir => "dir",
            EntryKind::Symlink { .. } => "symlink",
            EntryKind::Hardlink { .. } => "hardlink",
            EntryKind::CharDevice { .. } | EntryKind::BlockDevice { .. } => "device",
            EntryKind::Fifo => "fifo",
            EntryKind::Whiteout => "whiteout",
            EntryKind::Opaque => "opaque",
        };
        *counts.entry(name).or_default() += 1;
        xattrs += entry.xattrs.len() as u64;
        if verbose {
            println!(
                "{name:9} {:o} {}:{} {}",
                entry.mode,
                entry.uid,
                entry.gid,
                String::from_utf8_lossy(&entry.path)
            );
        }
        Ok(())
    })
    .expect("read layer");
    println!("diff_id {}", summary.diff_id);
    println!(
        "bytes {} entries {} skipped {} xattrs {xattrs}",
        summary.uncompressed_bytes, summary.entries, summary.skipped
    );
    println!("{counts:?}");
}
