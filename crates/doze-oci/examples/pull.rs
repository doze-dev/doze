//! Pulls an image from a real registry into a store on disk, with `curl` as the HTTP transport:
//! `cargo run -p doze-oci --example pull -- <reference> <store dir> [platform]`.
#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::path::Path;
use std::process::{Command, Stdio};

use doze_fs::fs::RealFs;
use doze_oci::{
    BlobStore, Error, HttpRequest, HttpResponse, Platform, Puller, Reference, Transport,
};

struct Curl;

impl Transport for Curl {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, Error> {
        let headers =
            std::env::temp_dir().join(format!("doze-oci-pull-{}.headers", std::process::id()));
        let mut command = Command::new("curl");
        command
            .args(["-sS", "--max-redirs", "0", "-D"])
            .arg(&headers)
            .arg(&request.url);
        for (name, value) in &request.headers {
            command.arg("-H").arg(format!("{name}: {value}"));
        }
        let mut child = command
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Transport(e.to_string()))?;
        let mut body = child.stdout.take().expect("stdout");
        // curl writes the headers before the first body byte; wait for that byte
        let mut first = [0u8; 1];
        let got = std::io::Read::read(&mut body, &mut first)?;
        let text = std::fs::read_to_string(&headers).unwrap_or_default();
        let mut lines = text.lines();
        let status = lines
            .next()
            .and_then(|l| l.split(' ').nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let parsed = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(n, v)| (n.trim().to_owned(), v.trim().to_owned()))
            .collect();
        let rest = std::io::Read::chain(std::io::Cursor::new(first[..got].to_vec()), body);
        Ok(HttpResponse {
            status,
            headers: parsed,
            body: Box::new(rest),
        })
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let reference: Reference = args[1].parse().expect("reference");
    let platform: Platform = args
        .get(3)
        .map_or_else(Platform::host_linux, |p| p.parse().expect("platform"));
    let store = BlobStore::open(RealFs, Path::new(&args[2])).expect("store");
    let started = std::time::Instant::now();
    let pulled = Puller::new(&Curl, &store)
        .pull(&reference, &platform, &mut |p| println!("  {p:?}"))
        .expect("pull");
    println!(
        "{reference} for {platform}: {} ({} layers, {} bytes) in {:?}",
        pulled.top,
        pulled.manifest.layers.len(),
        pulled.manifest.total_size(),
        started.elapsed()
    );
    println!(
        "runs {:?} {:?}",
        pulled.config.config.entrypoint, pulled.config.config.cmd
    );
}
