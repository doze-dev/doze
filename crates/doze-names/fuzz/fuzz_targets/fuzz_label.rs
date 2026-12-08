#![no_main]
//! Any text, as a `dev.doze.domains` label's value, without a panic: at most 17 answers, and every name allowed is a
//! name under containers.doze or under the container's own.

use doze_names::labels::{CONTAINERS_ZONE, LABEL_NAMES_MOST, label_names};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let (own, value) = text.split_once('\n').unwrap_or(("web.containers.doze", &text));
    let got = label_names(value, Some(own));
    assert!(got.len() <= LABEL_NAMES_MOST + 1);
    let own = own.trim_end_matches('.').to_ascii_lowercase();
    for a in got.iter().filter(|a| a.refused.is_none()) {
        assert!(
            a.host.ends_with(&format!(".{CONTAINERS_ZONE}")) || a.host == own || a.host.ends_with(&format!(".{own}")),
            "{a:?}"
        );
        assert!(a.host.len() <= 253 && a.port != Some(0));
    }
});
