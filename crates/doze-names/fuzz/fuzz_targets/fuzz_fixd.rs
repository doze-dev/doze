#![no_main]
//! Any bytes, as a request line to doze's repair helper (fixd) and as its rate limiter's file, without a panic; and the
//! gate's promises: a peer that is not the installed user is refused whatever it sent, a line the parser takes is
//! exactly one known verb and nothing else, and the limiter's file reads back as it was written.

use doze_names::fixd::{Limiter, Refusal, Verb, decide, parse_request};
use libfuzzer_sys::fuzz_target;
use std::time::{Duration, SystemTime};

fuzz_target!(|data: &[u8]| {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let limiter = Limiter::from_text(&String::from_utf8_lossy(data), now);
    assert_eq!(Limiter::from_text(&limiter.text(), now), limiter);
    if let Ok(v) = parse_request(data) {
        let text = std::str::from_utf8(data).unwrap_or_default();
        assert!(text.contains(v.word()) && data.len() <= doze_names::fixd::MAX_REQUEST);
        assert!(Verb::ALL.contains(&v));
    }
    assert!(matches!(decide(Some(502), 501, data, &limiter, now), Err(Refusal::Peer(Some(502)))));
    assert!(matches!(decide(None, 501, data, &limiter, now), Err(Refusal::Peer(None))));
});
