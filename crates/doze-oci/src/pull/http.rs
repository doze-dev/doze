//! The little of HTTP a pull needs, as plain values, so the client is tested without a network and the caller
//! chooses the HTTP stack.

use std::fmt;
use std::io::Read;

use crate::error::Error;

const MAX_REDIRECTS: usize = 5;

/// A request the client wants sent. Only `GET` is ever asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// The absolute URL.
    pub url: String,
    /// Header names and values.
    pub headers: Vec<(String, String)>,
}

/// What came back.
pub struct HttpResponse {
    /// The status code.
    pub status: u16,
    /// Header names (any case) and values.
    pub headers: Vec<(String, String)>,
    /// The body, read as it arrives.
    pub body: Box<dyn Read>,
}

impl fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .finish_non_exhaustive()
    }
}

impl HttpResponse {
    /// A header's value, whatever case its name was sent in.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Sends one request and returns its response.
///
/// An implementation must **not follow redirects**: the client follows them itself, because a registry redirects a
/// layer download to a storage host, and the registry's token must not be sent there.
pub trait Transport {
    /// Sends `request`.
    ///
    /// # Errors
    /// The connection failing; an HTTP error status is a response, not an error.
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, Error>;
}

/// `scheme://host[:port]` of a URL.
pub(super) fn origin(url: &str) -> &str {
    let after_scheme = url.find("://").map_or(0, |i| i + 3);
    let end = url
        .get(after_scheme..)
        .and_then(|rest| rest.find(['/', '?', '#']))
        .map_or(url.len(), |i| after_scheme + i);
    url.get(..end).unwrap_or(url)
}

/// How a refused redirect is named in an error, which reaches logs and notices: its scheme and host only. The path
/// and query of a storage host's address are a short-lived key to the blob, and a login in front of the host is a
/// password.
fn named(location: &str) -> String {
    if !(location.starts_with("https://") || location.starts_with("http://")) {
        return "something that is not a web address".to_owned();
    }
    let (scheme, host) = origin(location).split_once("://").unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host: String = host.chars().take(200).collect();
    format!("{scheme}://{host}")
}

fn resolve(base: &str, location: &str) -> Result<String, Error> {
    let bad = || Error::Transport(format!("a redirect to {}", named(location)));
    let absolute = if location.starts_with("https://") || location.starts_with("http://") {
        location.to_owned()
    } else if location.starts_with('/') && !location.starts_with("//") {
        format!("{}{location}", origin(base))
    } else {
        return Err(bad());
    };
    // never from an encrypted connection to a plain one
    if base.starts_with("https://") && !absolute.starts_with("https://") {
        return Err(bad());
    }
    Ok(absolute)
}

/// Sends a `GET`, following redirects. `authorization` goes only to the origin of `url`, never to where it redirects.
pub(super) fn get(
    transport: &impl Transport,
    url: &str,
    accept: Option<&str>,
    authorization: Option<&str>,
) -> Result<HttpResponse, Error> {
    let mut at = url.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        let mut headers = Vec::new();
        if let Some(accept) = accept {
            headers.push(("Accept".to_owned(), accept.to_owned()));
        }
        if let Some(auth) = authorization.filter(|_| origin(&at) == origin(url)) {
            headers.push(("Authorization".to_owned(), auth.to_owned()));
        }
        let response = transport.send(&HttpRequest {
            url: at.clone(),
            headers,
        })?;
        if !matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            return Ok(response);
        }
        let location = response
            .header("location")
            .ok_or_else(|| Error::Transport("a redirect to nowhere".into()))?;
        at = resolve(&at, location)?;
    }
    Err(Error::Transport(format!(
        "more than {MAX_REDIRECTS} redirects"
    )))
}

/// The whole of a small body, refused past `max`.
pub(super) fn read_capped(
    body: &mut dyn Read,
    what: &'static str,
    max: u64,
) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    body.take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(Error::TooLarge {
            what,
            len: out.len() as u64,
            max,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        assert_eq!(
            origin("https://registry-1.docker.io/v2/x"),
            "https://registry-1.docker.io"
        );
        assert_eq!(origin("http://localhost:5000"), "http://localhost:5000");
        assert_eq!(origin("https://a.b?x=/y"), "https://a.b");
    }

    #[test]
    fn redirect_targets() {
        let base = "https://reg.example/v2/x/blobs/sha256:aa";
        assert_eq!(
            resolve(base, "https://cdn.example/b?sig=1").unwrap(),
            "https://cdn.example/b?sig=1"
        );
        assert_eq!(
            resolve(base, "/other").unwrap(),
            "https://reg.example/other"
        );
        assert!(
            resolve(base, "http://cdn.example/b").is_err(),
            "no downgrade"
        );
        assert!(resolve(base, "//evil.example/b").is_err());
        assert!(resolve(base, "relative").is_err());
        assert!(resolve("http://localhost:5000/v2/", "http://localhost:5001/b").is_ok());
    }

    /// A refused redirect's error reaches the log and a notice: it names the host, never the signed path or a login.
    #[test]
    fn a_refused_redirect_is_named_by_its_host_alone() {
        let base = "https://reg.example/v2/x/blobs/sha256:aa";
        let said = |to: &str| resolve(base, to).unwrap_err().to_string();
        let signed =
            said("http://user:hunter2@cdn.example:8080/blob/aa?X-Signature=SECRET&Expires=9");
        assert!(
            signed.ends_with("a redirect to http://cdn.example:8080"),
            "{signed}"
        );
        for secret in ["SECRET", "hunter2", "user", "/blob"] {
            assert!(!signed.contains(secret), "{secret} in {signed}");
        }
        let odd = said("//evil.example/b?token=SECRET");
        assert!(!odd.contains("SECRET") && !odd.contains("evil"), "{odd}");
    }
}
