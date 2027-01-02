#![no_main]
//! Any text read for a log level without a panic, however long and whatever it lowers to: as the plain way of looking
//! for every pattern reads it. The rank agrees with it.

use libfuzzer_sys::fuzz_target;

#[path = "../../src/level/by_pattern.rs"]
mod by_pattern;

fuzz_target!(|data: &[u8]| {
    let line = String::from_utf8_lossy(data);
    let level = doze_display::level(&line);
    assert_eq!(
        level.map(doze_display::LogLevel::word),
        by_pattern::level(&line)
    );
    let (rank, tag) = doze_display::rank(&line);
    assert_eq!(level.unwrap_or(doze_display::LogLevel::Info), rank);
    assert_eq!(tag.is_some(), level.is_some());
});
