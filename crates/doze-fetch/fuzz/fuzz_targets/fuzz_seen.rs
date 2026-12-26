#![no_main]
//! Any text, as the file of the newest indexes seen, without a panic; what is read is written so that it reads the same.

use doze_fetch::registry::seen;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let lines = seen::parse(text);
    assert_eq!(seen::parse(&seen::render(&lines)), lines);
});
