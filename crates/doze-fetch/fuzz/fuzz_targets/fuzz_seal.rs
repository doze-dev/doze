#![no_main]
//! Any bytes, as a sealed file, without a panic: the text and the seal are the whole file, with nothing left over that
//! the seal does not cover, and no seal but the registry's is taken.

use doze_fetch::registry::{seal, signed};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Some((text, sig)) = seal::split(data) {
        assert!(text.ends_with(b"\n") && !sig.contains('\n'));
        assert_eq!([text, b"seal: ", sig.as_bytes(), b"\n"].concat(), data);
    }
    if let Some(key) = signed::builtin_key() {
        assert!(seal::open(data, &key).is_err());
    }
});
