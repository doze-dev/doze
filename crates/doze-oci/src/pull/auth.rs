//! Registry authentication: the `WWW-Authenticate` challenge, the token request it asks for, and the token.
//!
//! The challenge and the token URL are public: the engine's registry session (`docker login`, a push) answers the
//! same challenge the pull client does, with this one parser.

use serde::Deserialize;

use crate::error::Error;

/// What a registry asks for when it answers 401.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Challenge {
    /// Get a token from `realm` for `service` and `scope`, and send it as `Bearer`.
    Bearer {
        /// The token service's URL.
        realm: String,
        /// The registry the token is for, as it names itself.
        service: Option<String>,
        /// What the token must allow (`repository:library/alpine:pull`).
        scope: Option<String>,
    },
    /// Send the user name and password with every request.
    Basic,
}

/// Reads a `WWW-Authenticate` value: a scheme, then `key="value"` pairs separated by commas (a quoted value may hold
/// commas, and a scope does). Nothing for a scheme that is neither `Bearer` nor `Basic`, and for a `Bearer` with no
/// realm.
///
/// ```
/// use doze_oci::{Challenge, parse_challenge, token_url};
///
/// let header = r#"Bearer realm="https://auth.docker.io/token",service="registry.docker.io",scope="repository:library/alpine:pull,push""#;
/// let Some(Challenge::Bearer { realm, service, scope }) = parse_challenge(header) else {
///     panic!("a bearer challenge");
/// };
/// assert_eq!(
///     token_url(&realm, service.as_deref(), scope.as_deref()),
///     "https://auth.docker.io/token?service=registry.docker.io&scope=repository%3Alibrary%2Falpine%3Apull%2Cpush"
/// );
/// assert_eq!(parse_challenge("Basic realm=\"x\""), Some(Challenge::Basic));
/// assert_eq!(parse_challenge("Negotiate"), None);
/// ```
#[must_use]
pub fn parse_challenge(header: &str) -> Option<Challenge> {
    let (scheme, rest) = header.trim().split_once(' ').unwrap_or((header.trim(), ""));
    if scheme.eq_ignore_ascii_case("basic") {
        return Some(Challenge::Basic);
    }
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let (mut realm, mut service, mut scope) = (None, None, None);
    let mut chars = rest.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| *c == ',' || c.is_whitespace()) {
            chars.next();
        }
        let key: String =
            std::iter::from_fn(|| chars.next_if(|c| *c != '=' && *c != ',')).collect();
        if key.is_empty() || chars.next() != Some('=') {
            break;
        }
        let value = if chars.next_if_eq(&'"').is_some() {
            let mut value = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => value.extend(chars.next()),
                    _ => value.push(c),
                }
            }
            value
        } else {
            std::iter::from_fn(|| chars.next_if(|c| *c != ',')).collect()
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "realm" => realm = Some(value),
            "service" => service = Some(value),
            "scope" => scope = Some(value),
            _ => {}
        }
    }
    realm.map(|realm| Challenge::Bearer {
        realm,
        service,
        scope,
    })
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The URL that gives a token for a challenge: its realm, with the service and the scope as query values.
#[must_use]
pub fn token_url(realm: &str, service: Option<&str>, scope: Option<&str>) -> String {
    let mut url = realm.to_owned();
    let mut sep = if realm.contains('?') { '&' } else { '?' };
    for (key, value) in [("service", service), ("scope", scope)] {
        if let Some(value) = value {
            url.push(sep);
            url.push_str(&format!("{key}={}", percent_encode(value)));
            sep = '&';
        }
    }
    url
}

#[derive(Deserialize)]
struct TokenBody {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    access_token: Option<String>,
}

/// The token in a token service's answer (`token`, or `access_token` as OAuth names it).
pub(super) fn parse_token(body: &[u8]) -> Result<String, Error> {
    let parsed: TokenBody = serde_json::from_slice(body).map_err(|source| Error::Json {
        what: "registry token",
        source,
    })?;
    let token = parsed
        .token
        .or(parsed.access_token)
        .filter(|t| !t.is_empty());
    token.ok_or_else(|| {
        Error::Transport("the registry's token service answered without a token".into())
    })
}

/// `Basic <base64 of user:password>`.
pub(super) fn basic(user: &str, password: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let input = format!("{user}:{password}").into_bytes();
    let mut out = String::from("Basic ");
    for chunk in input.chunks(3) {
        let b = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(
                    ALPHABET
                        .get((n >> shift & 63) as usize)
                        .copied()
                        .unwrap_or(b'='),
                ));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_hubs_challenge() {
        let h = r#"Bearer realm="https://auth.docker.io/token",service="registry.docker.io",scope="repository:library/alpine:pull""#;
        assert_eq!(
            parse_challenge(h).unwrap(),
            Challenge::Bearer {
                realm: "https://auth.docker.io/token".into(),
                service: Some("registry.docker.io".into()),
                scope: Some("repository:library/alpine:pull".into()),
            }
        );
    }

    #[test]
    fn odd_challenges() {
        let commas = r#"bearer scope="repository:a/b:pull,push" , realm="https://t.example/x?a=1", error="insufficient_scope""#;
        let Some(Challenge::Bearer {
            realm,
            service,
            scope,
        }) = parse_challenge(commas)
        else {
            panic!()
        };
        assert_eq!(
            (realm.as_str(), service, scope.as_deref()),
            (
                "https://t.example/x?a=1",
                None,
                Some("repository:a/b:pull,push")
            )
        );
        assert_eq!(
            parse_challenge(r#"Basic realm="Registry""#),
            Some(Challenge::Basic)
        );
        assert_eq!(parse_challenge("Negotiate"), None);
        assert_eq!(
            parse_challenge(r#"Bearer service="x""#),
            None,
            "no realm, no way to get a token"
        );
        assert!(parse_challenge(r#"Bearer realm=https://plain.example/t,service=s"#).is_some());
        assert!(parse_challenge(r#"Bearer realm="unterminated"#).is_some());
        assert_eq!(parse_challenge(""), None);
    }

    #[test]
    fn token_urls() {
        let url = token_url(
            "https://auth.docker.io/token",
            Some("registry.docker.io"),
            Some("repository:library/alpine:pull"),
        );
        assert_eq!(
            url,
            "https://auth.docker.io/token?service=registry.docker.io&scope=repository%3Alibrary%2Falpine%3Apull"
        );
        assert_eq!(
            token_url("https://t.example/x?a=1", None, Some("s")),
            "https://t.example/x?a=1&scope=s"
        );
        assert_eq!(
            token_url("https://t.example/x", None, None),
            "https://t.example/x"
        );
    }

    #[test]
    fn tokens() {
        assert_eq!(
            parse_token(br#"{"token":"abc","expires_in":300}"#).unwrap(),
            "abc"
        );
        assert_eq!(parse_token(br#"{"access_token":"xyz"}"#).unwrap(), "xyz");
        assert!(parse_token(br#"{"token":""}"#).is_err());
        assert!(parse_token(b"<html>").is_err());
    }

    #[test]
    fn basic_is_rfc_4648() {
        assert_eq!(
            basic("Aladdin", "open sesame"),
            "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
        );
        assert_eq!(basic("a", ""), "Basic YTo=");
        assert_eq!(basic("ab", ""), "Basic YWI6");
    }
}
