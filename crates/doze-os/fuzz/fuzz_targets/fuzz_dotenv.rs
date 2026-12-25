#![no_main]
//! Any text, read as a `.env` file, without a panic; every name it yields has no space around or in it and appears in
//! the text.

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    for name in doze_os::dotenv::parse(&text).into_keys() {
        assert!(!name.is_empty() && !name.contains(char::is_whitespace));
        assert!(text.contains(&name));
    }
});
