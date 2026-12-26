//! What the names and the translation do while the registry is there and cannot be read (no file left to open, most
//! often): what was last read stands. A folder in the file's place is one that no system reads as a file.
#![allow(clippy::unwrap_used)]

use crate::nat::Forwards;
use crate::pool::Net;
use crate::registry::tests::home;
use crate::table::{TableCache, read_port_table};
use crate::{Name, Registry};
use std::path::Path;

const TRANSLATED: Net = Net {
    a: 127,
    b: 0,
    virtual_: true,
};

/// Puts a folder where `file` was, runs `f`, and puts the file back.
fn unreadable<T>(file: &Path, f: impl FnOnce() -> T) -> T {
    let aside = file.with_extension("aside");
    std::fs::rename(file, &aside).unwrap();
    std::fs::create_dir(file).unwrap();
    let out = f();
    std::fs::remove_dir(file).unwrap();
    std::fs::rename(&aside, file).unwrap();
    out
}

#[test]
fn names_still_resolve_while_the_registry_cannot_be_read() {
    let r = Registry::open(&home(), "t").with_net(TRANSLATED);
    let db = r.claim(&Name::qualified("db", "shop")).unwrap();
    assert_eq!(r.resolve("db.shop.doze"), Some(db.ip));
    unreadable(r.path(), || {
        assert_eq!(r.resolve("db.shop.doze"), Some(db.ip), "as last read");
        assert_eq!(r.resolve("nope.shop.doze"), None);
    });
    // A file that is gone is no names, as ever.
    std::fs::remove_file(r.path()).unwrap();
    assert_eq!(r.resolve("db.shop.doze"), None);
}

#[test]
fn open_connections_keep_their_translation_while_either_file_cannot_be_read() {
    let r = Registry::open(&home(), "t").with_net(TRANSLATED);
    let db = r.claim(&Name::qualified("db", "shop")).unwrap();
    db.forward(5432, 51885).unwrap();
    let v = db.ip.octets();
    let c = TableCache::new(r.path(), TRANSLATED);
    for file in [r.path().to_path_buf(), crate::ports::ports_path(r.path())] {
        unreadable(&file, || {
            assert!(read_port_table(r.path(), TRANSLATED).is_err());
            c.refresh(true);
            assert_eq!(c.current().private(v, 5432), Some(51885), "{file:?}");
        });
    }
    // The failed looks were not taken for the files' state: what is written next is seen.
    db.forward(5432, 51886).unwrap();
    c.refresh(false);
    assert_eq!(c.current().private(v, 5432), Some(51886));
    std::fs::remove_file(r.path()).unwrap();
    c.refresh(false);
    assert!(c.current().is_empty(), "no file is no names");
}
