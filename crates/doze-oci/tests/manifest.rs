//! Image documents in the shapes real registries serve them.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_oci::{
    Digest, Error, ImageConfig, LayerKind, MAX_LAYERS, MAX_MANIFEST_BYTES, Manifest, Platform,
};

fn d(byte: &str) -> String {
    format!("sha256:{}", byte.repeat(32))
}

/// A buildx-style OCI index: two images and their attestations.
fn index() -> String {
    format!(
        r#"{{"schemaVersion":2,"mediaType":"application/vnd.oci.image.index.v1+json","manifests":[
        {{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{}","size":1022,"platform":{{"architecture":"amd64","os":"linux"}}}},
        {{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{}","size":1022,"platform":{{"architecture":"arm64","os":"linux","variant":"v8"}}}},
        {{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{}","size":1022,"platform":{{"architecture":"arm","os":"linux","variant":"v6"}}}},
        {{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{}","size":1022,"platform":{{"architecture":"arm","os":"linux","variant":"v7"}}}},
        {{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{}","size":566,"annotations":{{"vnd.docker.reference.type":"attestation-manifest","vnd.docker.reference.digest":"{}"}},"platform":{{"architecture":"unknown","os":"unknown"}}}}
        ]}}"#,
        d("aa"),
        d("bb"),
        d("c6"),
        d("c7"),
        d("ee"),
        d("aa")
    )
}

fn image(layers: usize, layer_type: &str) -> String {
    let layer = format!(
        r#"{{"mediaType":"{layer_type}","digest":"{}","size":100}}"#,
        d("11")
    );
    format!(
        r#"{{"schemaVersion":2,"mediaType":"application/vnd.docker.distribution.manifest.v2+json",
        "config":{{"mediaType":"application/vnd.docker.container.image.v1+json","digest":"{}","size":50}},
        "layers":[{}]}}"#,
        d("cc"),
        vec![layer; layers].join(",")
    )
}

fn pick(index_json: &str, platform: &str) -> Option<Digest> {
    let Manifest::Index(index) = Manifest::parse(index_json.as_bytes(), None).unwrap() else {
        panic!("not an index")
    };
    index
        .select(&platform.parse::<Platform>().unwrap())
        .map(|d| d.digest.clone())
}

#[test]
fn an_index_gives_the_image_for_the_platform() {
    let json = index();
    assert_eq!(pick(&json, "linux/amd64").unwrap().to_string(), d("aa"));
    assert_eq!(pick(&json, "linux/arm64").unwrap().to_string(), d("bb"));
    assert_eq!(pick(&json, "linux/aarch64").unwrap().to_string(), d("bb"));
    assert_eq!(pick(&json, "linux/arm/v7").unwrap().to_string(), d("c7"));
    assert_eq!(pick(&json, "linux/arm/v6").unwrap().to_string(), d("c6"));
    assert_eq!(pick(&json, "linux/riscv64"), None);
    assert_eq!(pick(&json, "windows/amd64"), None);
}

#[test]
fn an_attestation_is_never_selected() {
    assert_eq!(pick(&index(), "unknown/unknown"), None);
    let Manifest::Index(index) = Manifest::parse(index().as_bytes(), None).unwrap() else {
        panic!()
    };
    assert_eq!(index.platforms().len(), 4);
}

#[test]
fn the_content_type_decides_and_may_carry_parameters() {
    let json = index();
    let ct = Some("application/vnd.oci.image.index.v1+json; charset=utf-8");
    assert!(matches!(
        Manifest::parse(json.as_bytes(), ct).unwrap(),
        Manifest::Index(_)
    ));
    let wrong = Manifest::parse(json.as_bytes(), Some("text/html"));
    assert!(matches!(wrong, Err(Error::Unsupported(_))));
}

#[test]
fn a_docker_manifest_parses_and_sums() {
    let json = image(3, "application/vnd.docker.image.rootfs.diff.tar.gzip");
    let Manifest::Image(m) = Manifest::parse(json.as_bytes(), None).unwrap() else {
        panic!("not an image")
    };
    assert_eq!(m.layers.len(), 3);
    assert_eq!(m.total_size(), 350);
    assert_eq!(
        LayerKind::of(&m.layers[0].media_type).unwrap(),
        LayerKind::TarGzip
    );
}

#[test]
fn shape_decides_when_nothing_says() {
    let bare = format!(
        r#"{{"schemaVersion":2,"manifests":[{{"mediaType":"x","digest":"{}","size":1}}]}}"#,
        d("aa")
    );
    assert!(matches!(
        Manifest::parse(bare.as_bytes(), None).unwrap(),
        Manifest::Index(_)
    ));
}

#[test]
fn refusals() {
    let too_many = image(
        MAX_LAYERS + 1,
        "application/vnd.oci.image.layer.v1.tar+gzip",
    );
    assert!(matches!(
        Manifest::parse(too_many.as_bytes(), None),
        Err(Error::Unsupported(_))
    ));
    assert!(
        Manifest::parse(
            image(MAX_LAYERS, "application/vnd.oci.image.layer.v1.tar+zstd").as_bytes(),
            None
        )
        .is_ok()
    );

    let foreign = image(
        1,
        "application/vnd.docker.image.rootfs.foreign.diff.tar.gzip",
    );
    assert!(matches!(
        Manifest::parse(foreign.as_bytes(), None),
        Err(Error::Unsupported(_))
    ));

    let with_urls = image(1, "application/vnd.oci.image.layer.v1.tar+gzip").replace(
        r#""size":100"#,
        r#""size":100,"urls":["https://example.com/x"]"#,
    );
    assert!(matches!(
        Manifest::parse(with_urls.as_bytes(), None),
        Err(Error::Unsupported(_))
    ));

    let schema1 = br#"{"schemaVersion":1,"name":"x","fsLayers":[]}"#;
    assert!(matches!(
        Manifest::parse(schema1, None),
        Err(Error::Unsupported(_))
    ));

    let bad_digest =
        image(1, "application/vnd.oci.image.layer.v1.tar").replace(&d("11"), "sha256:../../x");
    assert!(matches!(
        Manifest::parse(bad_digest.as_bytes(), None),
        Err(Error::Json { .. })
    ));

    let huge = vec![b' '; usize::try_from(MAX_MANIFEST_BYTES).unwrap() + 1];
    assert!(matches!(
        Manifest::parse(&huge, None),
        Err(Error::TooLarge { .. })
    ));
    assert!(matches!(
        Manifest::parse(b"not json", None),
        Err(Error::Json { .. })
    ));
}

/// The shape `docker inspect` shows for an official image: nulls where nothing is set, PascalCase keys.
const CONFIG: &str = r#"{
  "architecture":"arm64","os":"linux","variant":"v8","created":"2026-10-01T00:00:00Z",
  "config":{"User":"","Env":["PATH=/usr/local/bin:/usr/bin","LANG=C.UTF-8"],"Entrypoint":["docker-entrypoint.sh"],
    "Cmd":["postgres"],"WorkingDir":"","ExposedPorts":{"5432/tcp":{}},"Volumes":{"/var/lib/postgresql/data":{}},
    "Labels":null,"StopSignal":"SIGINT","OnBuild":null,
    "Healthcheck":{"Test":["CMD-SHELL","pg_isready"],"Interval":5000000000,"Retries":3}},
  "rootfs":{"type":"layers","diff_ids":["sha256:1111111111111111111111111111111111111111111111111111111111111111"]},
  "history":[{"created":"2026-10-01T00:00:00Z","created_by":"/bin/sh"}]
}"#;

#[test]
fn a_config_parses_with_nulls_and_extras() {
    let c = ImageConfig::parse(CONFIG.as_bytes()).unwrap();
    assert_eq!(c.platform(), "linux/arm64".parse().unwrap());
    assert_eq!(
        c.config.entrypoint.as_deref(),
        Some(&["docker-entrypoint.sh".to_owned()][..])
    );
    assert_eq!(c.config.cmd.as_deref(), Some(&["postgres".to_owned()][..]));
    assert!(c.config.labels.is_empty());
    assert!(c.config.exposed_ports.contains_key("5432/tcp"));
    assert_eq!(c.config.stop_signal, "SIGINT");
    let h = c.config.healthcheck.unwrap();
    assert_eq!(
        (h.test.len(), h.interval, h.timeout, h.retries),
        (2, 5_000_000_000, 0, 3)
    );
    assert_eq!(c.rootfs.diff_ids.len(), 1);
}

#[test]
fn a_minimal_config_is_all_defaults() {
    let c = ImageConfig::parse(
        br#"{"architecture":"amd64","os":"linux","rootfs":{"type":"layers","diff_ids":[]}}"#,
    )
    .unwrap();
    assert_eq!(c.config.entrypoint, None);
    assert!(c.config.env.is_empty());
    let null_config =
        ImageConfig::parse(br#"{"config":{"Env":null,"Cmd":null,"Healthcheck":null}}"#).unwrap();
    assert_eq!(null_config.config.cmd, None);
}

#[test]
fn a_config_must_go_with_its_manifest() {
    let c = ImageConfig::parse(CONFIG.as_bytes()).unwrap();
    let one = image(1, "application/vnd.oci.image.layer.v1.tar+gzip");
    let two = image(2, "application/vnd.oci.image.layer.v1.tar+gzip");
    let (Manifest::Image(one), Manifest::Image(two)) = (
        Manifest::parse(one.as_bytes(), None).unwrap(),
        Manifest::parse(two.as_bytes(), None).unwrap(),
    ) else {
        panic!()
    };
    assert!(c.check_against(&one).is_ok());
    assert!(c.check_against(&two).is_err());
}

#[test]
fn a_manifest_survives_a_round_trip() {
    let json = image(2, "application/vnd.oci.image.layer.v1.tar+gzip");
    let Manifest::Image(m) = Manifest::parse(json.as_bytes(), None).unwrap() else {
        panic!()
    };
    let again = serde_json::to_vec(&m).unwrap();
    assert_eq!(Manifest::parse(&again, None).unwrap(), Manifest::Image(m));
}

#[test]
fn an_artifact_parses_for_a_registry_but_not_as_an_image() {
    let subject = format!(
        r#"{{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{}","size":7}}"#,
        d("aa")
    );
    let json = format!(
        r#"{{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","artifactType":"application/vnd.example.sbom.v1",
        "config":{{"mediaType":"application/vnd.oci.empty.v1+json","digest":"{}","size":2}},
        "layers":[{{"mediaType":"application/spdx+json","digest":"{}","size":100}}],"subject":{subject}}}"#,
        d("cc"),
        d("11")
    );
    assert!(matches!(
        Manifest::parse(json.as_bytes(), None),
        Err(Error::Unsupported(_))
    ));
    let Manifest::Image(m) = Manifest::parse_any(json.as_bytes(), None).unwrap() else {
        panic!()
    };
    assert_eq!(
        m.artifact_type.as_deref(),
        Some("application/vnd.example.sbom.v1")
    );
    assert_eq!(m.subject.unwrap().digest.to_string(), d("aa"));
    assert!(
        doze_oci::Reference::is_valid_repository("org/app")
            && !doze_oci::Reference::is_valid_repository("Org/app")
    );
    assert!(
        doze_oci::Reference::is_valid_tag("v1.2-rc") && !doze_oci::Reference::is_valid_tag("-x")
    );
}
