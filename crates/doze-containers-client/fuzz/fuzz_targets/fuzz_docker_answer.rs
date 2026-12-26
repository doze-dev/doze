//! Any bytes as the engine's answer on its Docker socket: a head and a body, or an error; never a panic, and a body no
//! longer than what came.
#![no_main]

use doze_containers_client::docker::read_answer;
use libfuzzer_sys::fuzz_target;
use std::io::Read;

fuzz_target!(|data: &[u8]| {
    if let Ok(mut body) = read_answer(data) {
        let mut out = Vec::new();
        let _ = body.read_to_end(&mut out);
        assert!(out.len() <= data.len());
    }
});
