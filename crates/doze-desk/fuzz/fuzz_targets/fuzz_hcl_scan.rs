#![no_main]
//! Any text, read as the CLI's `--json` envelopes (`doze status`, `doze doctor`) and as the loader's error words,
//! without a panic. Painted for the Setup tab, every line is one of the text's and every coloured stretch and block name
//! lies inside its line, on character boundaries.

use doze_desk::library::parse_doctor;
use doze_desk::overview::{config_error, parse_status};
use doze_desk::{StackKey, StackView};
use libfuzzer_sys::fuzz_target;
use std::time::UNIX_EPOCH;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = parse_status(text);
    let _ = parse_doctor(text);
    let stack = StackView::new(StackKey::new("/nonexistent"));
    let ce = config_error(&stack, text, None, UNIX_EPOCH);
    assert!(ce.excerpt.is_empty());
    let (lines, heads) = doze_desk::setup::paint(text);
    assert_eq!(
        lines.len(),
        text.split('\n').count() - usize::from(text.ends_with('\n'))
    );
    for l in &lines {
        for (r, _) in &l.spans {
            assert!(l.text.get(r.clone()).is_some(), "{r:?} in {:?}", l.text);
        }
    }
    for h in &heads {
        let line = lines
            .get(h.line)
            .map(|l| l.text.as_str())
            .unwrap_or_default();
        assert!(line.get(h.at.clone()).is_some(), "{h:?}");
    }
});
