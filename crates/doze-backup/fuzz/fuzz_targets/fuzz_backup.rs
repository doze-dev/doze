//! Any bytes, read as a backup somebody handed over: its entries and its manifest are found or refused, never a panic,
//! and never more read than there is.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| doze_backup::opened::try_read(data));
