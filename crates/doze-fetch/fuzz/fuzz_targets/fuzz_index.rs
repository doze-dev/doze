#![no_main]
//! Any text, as a module index from the registry, without a panic; one the registry did not seal is never opened.

use doze_fetch::registry::{index, signed};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some(key) = signed::builtin_key() else {
        return;
    };
    assert!(index::open(data, &key).is_err());
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = index::parse(text);
    }
});
