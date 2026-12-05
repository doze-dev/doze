//! Layers from outside the tests: real ones, when a directory of them is given, and generated ones.

use std::collections::BTreeMap;
use std::path::Path;

use doze_fs::fs::Fs;
use doze_fs::sim::SimFs;
use doze_oci::{DirIndex, LayerKind, LayerLimits, write_erofs};
use proptest::prelude::*;

use crate::support::Tar;
use crate::support::erofs::Image;
use crate::{LNK, convert};

/// The image of a real layer, if a directory of them is given: `DOZE_OCI_LAYERS=<dir of gzip layer blobs>`.
#[test]
fn real_layers_convert_and_read_back() {
    let Ok(dir) = std::env::var("DOZE_OCI_LAYERS") else {
        return;
    };
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        if !bytes.starts_with(&[0x1f, 0x8b]) {
            continue;
        }
        let fs = SimFs::new();
        let (file, _) = fs.open_or_create(Path::new("/x")).unwrap();
        let limits = LayerLimits::default();
        let mut expect: BTreeMap<String, (u64, doze_oci::Digest)> = BTreeMap::new();
        doze_oci::read_layer(&bytes[..], LayerKind::TarGzip, &limits, |e, data| {
            if let doze_oci::EntryKind::File { size } = e.kind {
                let mut body = Vec::new();
                data.read_to_end(&mut body)?;
                expect.insert(
                    String::from_utf8_lossy(&e.path).into_owned(),
                    (size, doze_oci::Digest::of(&body)),
                );
            }
            Ok(())
        })
        .unwrap();
        write_erofs(
            &bytes[..],
            LayerKind::TarGzip,
            &limits,
            &file,
            &mut DirIndex::new(),
        )
        .unwrap();
        let image = Image(fs.contents(Path::new("/x")).unwrap());
        let seen = image.walk();
        for (path, (size, digest)) in &expect {
            let ino = &seen[path];
            assert_eq!(ino.size, *size, "{path}");
            assert_eq!(doze_oci::Digest::of(&image.data(ino)), *digest, "{path}");
        }
        checked += expect.len();
    }
    assert!(checked > 0);
}

#[derive(Debug, Clone)]
enum Op {
    File(String, Vec<u8>),
    Dir(String),
    Link(String, Vec<u8>),
}

fn a_path() -> impl Strategy<Value = String> {
    proptest::collection::vec("[abc]{1,2}", 1..4).prop_map(|parts| parts.join("/"))
}

fn an_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (a_path(), proptest::collection::vec(any::<u8>(), 0..9000))
            .prop_map(|(p, d)| Op::File(p, d)),
        a_path().prop_map(Op::Dir),
        (a_path(), proptest::collection::vec(1u8..255, 0..200)).prop_map(|(p, t)| Op::Link(p, t)),
    ]
}

/// What the image should hold after `ops`: a later entry replaces an earlier one, a directory keeps its children,
/// and a path used as a directory becomes one.
fn model(ops: &[Op]) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut m: BTreeMap<String, Option<Vec<u8>>> = BTreeMap::new();
    for op in ops {
        let (path, content) = match op {
            Op::File(p, d) => (p, Some(d.clone())),
            Op::Link(p, t) => (p, Some(t.clone())),
            Op::Dir(p) => (p, None),
        };
        let parts: Vec<&str> = path.split('/').collect();
        for i in 1..parts.len() {
            let parent = parts[..i].join("/");
            if m.get(&parent).is_some_and(Option::is_some) {
                m.retain(|k, _| !k.starts_with(&format!("{parent}/")));
            }
            m.insert(parent, None);
        }
        if content.is_some() || m.get(path).is_none_or(Option::is_some) {
            m.retain(|k, _| !k.starts_with(&format!("{path}/")));
            m.insert(path.clone(), content);
        }
    }
    m
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn any_sequence_of_entries_reads_back_as_the_model(ops in proptest::collection::vec(an_op(), 0..40)) {
        let mut t = Tar::default();
        for op in &ops {
            match op {
                Op::File(p, d) => t.file(p, d),
                Op::Dir(p) => t.dir(p),
                Op::Link(p, target) => t.raw(p.as_bytes(), tar::EntryType::Symlink, &target[..target.len().min(99)], b""),
            };
        }
        let (image, seen) = convert(&t.done());
        let expect = model(&ops);
        let got: Vec<&String> = seen.keys().filter(|k| !k.is_empty()).collect();
        prop_assert_eq!(got, expect.keys().collect::<Vec<_>>());
        for (path, content) in &expect {
            match content {
                None => prop_assert!(seen[path].is_dir(), "{}", path),
                Some(bytes) => {
                    let ino = &seen[path];
                    let want = if ino.file_type() == LNK { &bytes[..bytes.len().min(99)] } else { &bytes[..] };
                    prop_assert_eq!(&image.data(ino)[..], want, "{}", path);
                }
            }
        }
    }

    #[test]
    fn any_bytes_as_a_layer_never_panic_the_writer(bytes in proptest::collection::vec(any::<u8>(), 0..3000)) {
        let fs = SimFs::new();
        let (file, _) = fs.open_or_create(Path::new("/x")).unwrap();
        let _ = write_erofs(&bytes[..], LayerKind::Tar, &LayerLimits::default(), &file, &mut DirIndex::new());
    }
}
