//! The registry the pulls run against: one in memory that behaves as real ones do, and the image it serves.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

use doze_fs::sim::SimFs;
use doze_oci::{
    BlobStore, Digest, Error, HttpRequest, HttpResponse, Platform, Reference, Transport,
};

pub(crate) const TOKEN: &str = "Bearer good-token";
pub(crate) const CHALLENGE: &str = r#"Bearer realm="https://auth.example/token",service="reg.example",scope="repository:team/app:pull""#;

/// A registry at `https://reg.example`, its token service at `https://auth.example`, its blobs at `https://cdn.example`.
#[derive(Default)]
pub(crate) struct Fake {
    /// URL to (content type, body).
    pub(crate) pages: BTreeMap<String, (String, Vec<u8>)>,
    /// Every request sent, in order.
    pub(crate) log: RefCell<Vec<HttpRequest>>,
    pub(crate) open: bool,
    pub(crate) needs_login: bool,
    pub(crate) basic_only: bool,
    pub(crate) redirect_blobs: bool,
    pub(crate) loop_redirects: bool,
}

pub(crate) fn respond(status: u16, headers: &[(&str, &str)], body: &[u8]) -> HttpResponse {
    let headers = headers
        .iter()
        .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
        .collect();
    HttpResponse {
        status,
        headers,
        body: Box::new(std::io::Cursor::new(body.to_vec())),
    }
}

impl Transport for Fake {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, Error> {
        self.log.borrow_mut().push(request.clone());
        let auth = request
            .headers
            .iter()
            .find(|(n, _)| n == "Authorization")
            .map(|(_, v)| v.as_str());
        let url = request.url.as_str();
        if url.starts_with("https://auth.example/token") {
            let logged_in = auth == Some("Basic dXNlcjpwYXNz");
            return Ok(if self.needs_login && !logged_in {
                respond(401, &[], br#"{"errors":[{"code":"UNAUTHORIZED","message":"incorrect username or password"}]}"#)
            } else {
                respond(200, &[], br#"{"token":"good-token","expires_in":300}"#)
            });
        }
        if let Some(rest) = url.strip_prefix("https://cdn.example") {
            assert!(
                auth.is_none(),
                "the registry's token went to the storage host"
            );
            return Ok(
                match self.pages.get(&format!("https://reg.example{rest}")) {
                    Some((_, body)) => respond(200, &[], body),
                    None => respond(404, &[], b""),
                },
            );
        }
        let allowed = self.open
            || auth
                == Some(if self.basic_only {
                    "Basic dXNlcjpwYXNz"
                } else {
                    TOKEN
                });
        if !allowed {
            let challenge = if self.basic_only {
                r#"Basic realm="reg""#
            } else {
                CHALLENGE
            };
            return Ok(respond(
                401,
                &[("Www-Authenticate", challenge)],
                br#"{"errors":[{"code":"UNAUTHORIZED","message":"authentication required"}]}"#,
            ));
        }
        if self.loop_redirects {
            return Ok(respond(307, &[("Location", url)], b""));
        }
        if self.redirect_blobs && url.contains("/blobs/") {
            let to = url.replace("https://reg.example", "https://cdn.example");
            return Ok(respond(307, &[("Location", &to)], b""));
        }
        Ok(match self.pages.get(url) {
            Some((content_type, body)) => respond(200, &[("Content-Type", content_type)], body),
            None => respond(404, &[], br#"{"errors":[{"code":"MANIFEST_UNKNOWN","message":"manifest unknown","detail":{}}]}"#),
        })
    }
}

pub(crate) struct Image {
    pub(crate) layers: Vec<Vec<u8>>,
    pub(crate) config: Vec<u8>,
    pub(crate) manifest: Vec<u8>,
    pub(crate) index: Vec<u8>,
}

pub(crate) fn layer_bytes(n: usize) -> Vec<u8> {
    (0..50_000 + n * 1000)
        .map(|i| (i * (n + 3) % 251) as u8)
        .collect()
}

pub(crate) fn image() -> Image {
    let layers = vec![layer_bytes(1), layer_bytes(2)];
    let ids: Vec<String> = layers
        .iter()
        .map(|l| format!("\"{}\"", Digest::of(l)))
        .collect();
    let config = format!(r#"{{"architecture":"arm64","os":"linux","config":{{"Cmd":["/app"]}},"rootfs":{{"type":"layers","diff_ids":[{}]}}}}"#, ids.join(","))
        .into_bytes();
    let descs: Vec<String> = layers
        .iter()
        .map(|l| format!(r#"{{"mediaType":"application/vnd.oci.image.layer.v1.tar+gzip","digest":"{}","size":{}}}"#, Digest::of(l), l.len()))
        .collect();
    let manifest = format!(
        r#"{{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{{"mediaType":"application/vnd.oci.image.config.v1+json","digest":"{}","size":{}}},"layers":[{}]}}"#,
        Digest::of(&config),
        config.len(),
        descs.join(",")
    )
    .into_bytes();
    let index = format!(
        r#"{{"schemaVersion":2,"mediaType":"application/vnd.oci.image.index.v1+json","manifests":[{{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{}","size":{},"platform":{{"architecture":"arm64","os":"linux"}}}}]}}"#,
        Digest::of(&manifest),
        manifest.len()
    )
    .into_bytes();
    Image {
        layers,
        config,
        manifest,
        index,
    }
}

pub(crate) const OCI_INDEX: &str = "application/vnd.oci.image.index.v1+json";
pub(crate) const OCI_MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";

pub(crate) fn registry(image: &Image) -> Fake {
    let mut fake = Fake::default();
    let base = "https://reg.example/v2/team/app";
    fake.pages.insert(
        format!("{base}/manifests/1.0"),
        (OCI_INDEX.into(), image.index.clone()),
    );
    fake.pages.insert(
        format!("{base}/manifests/{}", Digest::of(&image.index)),
        (OCI_INDEX.into(), image.index.clone()),
    );
    fake.pages.insert(
        format!("{base}/manifests/{}", Digest::of(&image.manifest)),
        (OCI_MANIFEST.into(), image.manifest.clone()),
    );
    for blob in image.layers.iter().chain([&image.config]) {
        fake.pages.insert(
            format!("{base}/blobs/{}", Digest::of(blob)),
            ("application/octet-stream".into(), blob.clone()),
        );
    }
    fake
}

pub(crate) fn store() -> BlobStore<SimFs> {
    BlobStore::open(SimFs::new(), Path::new("/store")).unwrap()
}

pub(crate) fn arm() -> Platform {
    "linux/arm64".parse().unwrap()
}

pub(crate) fn reference(s: &str) -> Reference {
    s.parse().unwrap()
}

pub(crate) fn urls(fake: &Fake) -> Vec<String> {
    fake.log
        .borrow()
        .iter()
        .map(|r| r.url.replace("https://reg.example/v2/team/app", ""))
        .collect()
}
