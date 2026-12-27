//! Any bytes: formatting never panics and changes only spaces and tabs between tokens.
#![no_main]

use doze_hcl::fmt::format;
use libfuzzer_sys::fuzz_target;

fn without_blanks(b: &[u8]) -> Vec<u8> {
    b.iter().copied().filter(|c| *c != b' ' && *c != b'\t').collect()
}

fuzz_target!(|data: &[u8]| {
    let out = format(data);
    // A leading byte order mark becomes blanks, as in Go.
    let body = data.strip_prefix(&[0xef, 0xbb, 0xbf][..]).unwrap_or(data);
    assert_eq!(without_blanks(&out), without_blanks(body));
});
