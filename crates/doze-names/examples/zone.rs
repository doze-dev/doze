//! A throwaway zone: the resolver and the front door of a home given on the command line, on the ports given, for
//! measurements and checks that must not touch the machine's own zone (doze-containers'
//! `spikes/e0-containers/names/first-byte.sh`).
//!
//!   cargo run -p doze-names --example zone -- HOME 127.0.0.1:15353 127.0.0.1:18480
#![allow(clippy::print_stderr, clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (home, dns, front, tls) = match args.as_slice() {
        [home, dns, front] => (home, dns, front, "127.0.0.1:0".to_owned()),
        [home, dns, front, tls] => (home, dns, front, tls.clone()),
        _ => {
            eprintln!("usage: zone HOME RESOLVER_ADDR FRONT_DOOR_ADDR [TLS_ADDR]");
            std::process::exit(2);
        }
    };
    let home = PathBuf::from(home);
    let reg = doze_names::Registry::open(&home, "zone");
    let log: doze_names::resolver::Log = std::sync::Arc::new(|line| eprintln!("{line}"));
    let mut rc = doze_names::resolver::ResolverConfig::from_registry(&reg);
    rc.addr = dns.clone();
    rc.log = log.clone();
    let _resolver = doze_names::resolver::serve(rc);
    let mut fc = doze_names::front_door::FrontConfig::for_zone(&reg, &home.join("ca"));
    fc.plain = front.clone();
    fc.tls = tls;
    fc.log = log;
    let _door = doze_names::front_door::serve(fc);
    eprintln!("zone: {} on {dns} and {front}", home.display());
    std::future::pending::<()>().await;
}
