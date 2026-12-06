//! The documents Docker Hub served for three images (tests/fixtures), read as a pull would read them.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_oci::{Digest, ImageConfig, LayerKind, Manifest, Platform};

fn fixture(image: &str, file: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/{image}/{file}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(path).unwrap()
}

fn walk(image: &str) -> (usize, ImageConfig) {
    let arm: Platform = "linux/arm64".parse().unwrap();
    let Manifest::Index(index) = Manifest::parse(&fixture(image, "index.json"), None).unwrap()
    else {
        panic!("{image}: the tag should answer with an index")
    };
    let chosen = index.select(&arm).unwrap();
    let manifest_bytes = fixture(image, "manifest.json");
    assert_eq!(
        Digest::of(&manifest_bytes),
        chosen.digest,
        "{image}: the index points at this manifest"
    );
    assert_eq!(manifest_bytes.len() as u64, chosen.size);
    assert!(index.select(&"linux/amd64".parse().unwrap()).is_some());
    assert!(index.platforms().iter().all(|p| !p.is_unknown()));

    let Manifest::Image(manifest) = Manifest::parse(&manifest_bytes, None).unwrap() else {
        panic!()
    };
    let config_bytes = fixture(image, "config.json");
    assert_eq!(
        Digest::of(&config_bytes),
        manifest.config.digest,
        "{image}: the manifest points at this config"
    );
    let config = ImageConfig::parse(&config_bytes).unwrap();
    config.check_against(&manifest).unwrap();
    assert!(arm.accepts(&config.platform()));
    for layer in &manifest.layers {
        LayerKind::of(&layer.media_type).unwrap();
    }
    (manifest.layers.len(), config)
}

#[test]
fn alpine() {
    let (layers, config) = walk("alpine-3.20");
    assert_eq!(layers, 1);
    assert_eq!(config.config.cmd.unwrap(), ["/bin/sh"]);
    assert_eq!(config.config.entrypoint, None);
}

#[test]
fn postgres() {
    let (layers, config) = walk("postgres-16");
    assert_eq!(layers, 13);
    assert_eq!(config.config.entrypoint.unwrap(), ["docker-entrypoint.sh"]);
    assert_eq!(config.config.cmd.unwrap(), ["postgres"]);
    assert!(config.config.exposed_ports.contains_key("5432/tcp"));
    assert!(
        config
            .config
            .volumes
            .contains_key("/var/lib/postgresql/data")
    );
    assert_eq!(config.config.stop_signal, "SIGINT");
    assert!(config.config.env.iter().any(|e| e.starts_with("PGDATA=")));
}

#[test]
fn node() {
    let (layers, config) = walk("node-22-slim");
    assert_eq!(layers, 5);
    assert_eq!(config.config.cmd.unwrap(), ["node"]);
    assert!(
        config
            .config
            .env
            .iter()
            .any(|e| e.starts_with("NODE_VERSION=22."))
    );
}
