#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;

/// A tar with a file, an extended header that says the size of the next, and a long name.
fn some() -> Vec<u8> {
    let mut t = tar::Builder::new(Vec::new());
    let add = |t: &mut tar::Builder<Vec<u8>>, name: &str, bytes: &[u8]| {
        let mut h = Header::new_gnu();
        h.set_mode(0o600);
        h.set_size(bytes.len() as u64);
        t.append_data(&mut h, name, bytes).unwrap();
    };
    add(&mut t, "data/a", &[7; 700]);
    add(&mut t, "data/none", b"");
    add(&mut t, &format!("data/{}", "long/".repeat(40)), &[8; 512]);
    let mut bytes = t.into_inner().unwrap();
    bytes.truncate(bytes.len() - 1024);
    // Its own header has no size, as of a file that is larger than one can say.
    let record = b"12 size=600\n";
    let mut h = Header::new_ustar();
    h.set_entry_type(EntryType::XHeader);
    h.set_size(record.len() as u64);
    h.set_cksum();
    bytes.extend(h.as_bytes());
    bytes.extend(record);
    bytes.resize(bytes.len().next_multiple_of(512), 0);
    let mut h = Header::new_ustar();
    h.set_path("data/big").unwrap();
    h.set_size(0);
    h.set_cksum();
    bytes.extend(h.as_bytes());
    bytes.extend([9; 1024]);
    bytes.extend([0; 1024]);
    bytes
}

fn read(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut back = Vec::new();
    Whole::of(bytes).read_to_end(&mut back).map(|_| back)
}

#[test]
fn a_whole_one_goes_by_as_it_is_in_pieces_of_any_size() {
    let mut all = some();
    assert_eq!(read(&all).unwrap(), all);
    all.extend([0; 9 * 1024]);
    for piece in [1, 511, 512, 513, 4096] {
        let mut w = Walk::new();
        all.chunks(piece).for_each(|p| w.sees(p).unwrap());
        w.ends().unwrap();
    }
}

#[test]
fn one_that_ends_anywhere_before_its_end_is_refused() {
    let all = some();
    for n in (0..all.len()).step_by(64) {
        assert!(read(&all[..n]).is_err(), "{n} of {}", all.len());
    }
}

#[test]
fn one_whose_entries_are_not_where_they_should_be_is_refused() {
    let mut all = some();
    // A file that had grown while it was read.
    all.splice(1536..1536, [1; 512]);
    assert!(read(&all).is_err());
    let mut hole = some();
    let end = hole.len() - 1024;
    hole.splice(end..end, [0; 512]);
    hole[end + 512] = 1;
    assert!(read(&hole).is_err());
}
