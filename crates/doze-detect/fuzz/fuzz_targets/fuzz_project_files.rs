#![no_main]
//! Any text, as a project's Compose file with its blocks written out, `.env`, list of packages or Makefile, without a
//! panic; an alias bomb costs nothing (an alias shares what it names, and is never copied out).

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        for c in doze_detect::compose_blocks(text, "A=1").unwrap_or_default() {
            let _ = c.render(true);
        }
        let _ = doze_detect::dotenv(text);
        let _ = doze_detect::requirements(text);
        let _ = doze_detect::toml_dependencies(text);
        let _ = doze_detect::requires(text);
        let _ = doze_detect::make_targets(text);
        let _ = doze_detect::quote(text);
    }
});
