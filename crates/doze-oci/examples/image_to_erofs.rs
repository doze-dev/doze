//! Converts every layer of a pulled image to EROFS: `image_to_erofs <dir> <out dir>`, where `<dir>` holds
//! `manifest.json` and each blob named by its hex digest. Writes `00.erofs`, `01.erofs`, ... lowest layer first.
//! A way to check the writer against a real kernel (docs/port/containers/spikes).
#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::path::Path;

use doze_fs::fs::{Fs, RealFs};
use doze_oci::{DirIndex, ImageConfig, LayerKind, LayerLimits, Manifest, write_erofs};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (dir, out) = (Path::new(&args[1]), Path::new(&args[2]));
    let Manifest::Image(manifest) = Manifest::parse(
        &std::fs::read(dir.join("manifest.json")).expect("manifest"),
        None,
    )
    .expect("parse") else {
        panic!("not an image manifest")
    };
    let config =
        ImageConfig::parse(&std::fs::read(dir.join(manifest.config.digest.hex())).expect("config"))
            .expect("config");
    std::fs::create_dir_all(out).expect("out dir");
    let mut dirs = DirIndex::new();
    for (n, layer) in manifest.layers.iter().enumerate() {
        let blob = std::io::BufReader::new(
            std::fs::File::open(dir.join(layer.digest.hex())).expect("layer"),
        );
        let path = out.join(format!("{n:02}.erofs"));
        let (file, _) = RealFs.open_or_create(&path).expect("create");
        let kind = LayerKind::of(&layer.media_type).expect("kind");
        let started = std::time::Instant::now();
        let summary =
            write_erofs(blob, kind, &LayerLimits::default(), &file, &mut dirs).expect("convert");
        assert_eq!(
            summary.layer.diff_id, config.rootfs.diff_ids[n],
            "layer {n}: diff id"
        );
        println!(
            "{n:02} {:>10} tar -> {:>10} erofs, {:>6} inodes, {} xattrs dropped, {:?}",
            summary.layer.uncompressed_bytes,
            summary.image_bytes,
            summary.inodes,
            summary.dropped_xattrs,
            started.elapsed()
        );
    }
}
