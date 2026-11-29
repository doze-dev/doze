//! Identical code folding for the release binary on x86_64 Linux.
//!
//! Release builds do not share generic instances between crates, so the same function (a sort of `String`s, a hash table's
//! rehash, a future's poll) is emitted once per crate that uses it: on main 2026-11-30, 248 KB of copies over 1,178 names
//! (`cargo bloat`, docs/port/weight.md "Trim pass"). lld's `--icf=all` folds identical functions, and identical code under
//! different names too: the release-aws binary on Linux went from 15,410,936 to 15,107,000 B (-303,936 B, -2.0%; .text
//! 8,443,968 to 8,250,752 B), with the same answers on a differential smoke across SQS, DynamoDB, KMS, SNS, S3, Step Functions
//! and the console API.
//!
//! Where: x86_64-unknown-linux-gnu only, whose default linker is rust-lld (since Rust 1.90); other targets link with a linker
//! that has no such flag (Apple's ld, GNU ld). `--icf=safe` folds nothing here (rustc emits no address-significance table),
//! so it is `all`. When: release profiles only (`release-aws` inherits `release`); debug and test builds link as before.
//! Why a build script: CI and the release jobs set `RUSTFLAGS`, which replaces any `.cargo/config.toml` rustflags.
//! `DOZE_NO_ICF=1` turns it off (a build with another linker, say).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DOZE_NO_ICF");
    let target = std::env::var("TARGET").unwrap_or_default();
    let profile = std::env::var("PROFILE").unwrap_or_default();
    let off = std::env::var_os("DOZE_NO_ICF").is_some_and(|v| v == "1");
    if target == "x86_64-unknown-linux-gnu" && profile == "release" && !off {
        println!("cargo:rustc-link-arg-bins=-Wl,--icf=all");
    }
}
