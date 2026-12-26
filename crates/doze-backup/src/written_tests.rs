#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;
use crate::manifest::{Block, FORMAT};
use crate::opened::Opened;
use std::io::Read;

fn at(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("dz-backup-{name}-{}.tar", std::process::id()))
}

fn write(path: &Path, parts: &[&[u8]]) -> Manifest {
    let mut w = Written::begin(path).unwrap();
    let mut block = Block {
        name: "db".into(),
        ..Block::default()
    };
    for (n, bytes) in parts.iter().enumerate() {
        let mut part = Part {
            name: format!("p{n}"),
            ..Part::default()
        };
        let entry = format!("db/p{n}.tar.gz");
        w.part(&entry, &mut part, |to| to.write_all(bytes)).unwrap();
        block.parts.push(part);
    }
    let manifest = Manifest {
        format: FORMAT,
        project: "shop".into(),
        blocks: vec![block],
        ..Manifest::default()
    };
    w.finish(&manifest).unwrap();
    manifest
}

#[test]
fn what_is_written_is_read_back_and_checked() {
    let path = at("back");
    let long = vec![9; 700_000];
    let wrote = write(&path, &[b"first", &long]);
    let o = Opened::at(&path).unwrap();
    assert_eq!(o.manifest, wrote);
    for (part, is) in o.manifest.blocks[0]
        .parts
        .iter()
        .zip([&b"first"[..], &long])
    {
        o.check(part, &|| false).unwrap();
        let mut back = Vec::new();
        o.part(part).unwrap().read_to_end(&mut back).unwrap();
        assert_eq!(back, is);
        assert_eq!(part.bytes, is.len() as u64);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    }
    assert!(!path.with_extension("tar.part").exists());
    std::fs::remove_file(&path).unwrap();
}

/// Cut anywhere, it is refused: never read as a smaller backup.
#[test]
fn one_cut_short_or_changed_is_refused() {
    let path = at("cut");
    write(&path, &[b"first", b"second"]);
    let whole = std::fs::read(&path).unwrap();
    let last = whole.len() - 1024;
    for cut in [0, 100, 512, 1500, 2100, 3000, last - 600] {
        std::fs::write(&path, &whole[..cut]).unwrap();
        let why = Opened::at(&path).unwrap_err();
        assert!(
            why.contains("cut short") || why.contains("no backup"),
            "{cut}: {why}"
        );
    }
    let mut changed = whole;
    let o = {
        std::fs::write(&path, &changed).unwrap();
        Opened::at(&path).unwrap()
    };
    let part = &o.manifest.blocks[0].parts[1];
    let gz = changed
        .windows(3)
        .rposition(|w| w == [0x1f, 0x8b, 8])
        .unwrap();
    changed[gz + 12] ^= 1;
    std::fs::write(&path, &changed).unwrap();
    assert!(o.check(part, &|| false).unwrap_err().contains("damaged"));
    assert_eq!(o.check(part, &|| true).unwrap_err(), crate::STOPPED);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn one_given_up_leaves_nothing() {
    let path = at("given-up");
    let mut w = Written::begin(&path).unwrap();
    let failed = w.part("db/x.tar.gz", &mut Part::default(), |_| {
        Err(io::Error::other("the disk is full"))
    });
    assert!(failed.is_err());
    drop(w);
    assert!(!path.exists() && !path.with_extension("tar.part").exists());
}

#[test]
fn a_newer_doze_s_is_said_to_be_one() {
    let path = at("newer");
    let w = Written::begin(&path).unwrap();
    let newer = Manifest {
        format: FORMAT + 1,
        ..Manifest::default()
    };
    w.finish(&newer).unwrap();
    assert!(Opened::at(&path).unwrap_err().contains("newer doze"));
    std::fs::write(&path, b"some other file").unwrap();
    assert!(Opened::at(&path).unwrap_err().contains("no backup"));
    std::fs::remove_file(&path).unwrap();
}
