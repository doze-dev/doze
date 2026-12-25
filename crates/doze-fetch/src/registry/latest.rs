//! The release file: what the newest doze is, two lines of what is new, and whether it fixes a security problem
//! (compat.md rule 7: "a small signed file from the registry … instead of GitHub's API"). Served at
//! `<registry>/latest.yaml` and signed like an index, with the same key:
//!
//! ```yaml
//! schema: 1
//! version: 0.3.0
//! news:
//!   - viewdb sleeps with a snapshot and wakes from it
//! security: false
//! signature: <base64 ed25519 over the hex SHA-256 of {"news":[…],"security":false,"version":"0.3.0"}>
//! ```
//!
//! doze-registry writes it: its workflow `announce`, run by hand after a release with the version and the news
//! (docs/port/core/RELEASE.md). Until a release is announced the check finds nothing newer, and no one is told anything.

use super::signed;
use super::yaml::{self, YamlError, text, texts};
use doze_module_proto::version;
use serde::{Deserialize, Serialize};

/// The path under the registry's root.
pub const PATH: &str = "latest.yaml";

/// What the release file says.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Latest {
    pub version: String,
    pub news: Vec<String>,
    pub security: bool,
}

// Sorted keys, as every signed payload.
#[derive(Serialize)]
struct Payload<'a> {
    news: &'a [String],
    security: bool,
    version: &'a str,
}

/// The bytes the signature covers.
pub fn payload(l: &Latest) -> String {
    let p = Payload {
        news: &l.news,
        security: l.security,
        version: &l.version,
    };
    serde_json::to_string(&p).unwrap_or_default()
}

// fuzz:parser fuzz_latest
/// Reads the release file and checks its signature: an unsigned or wrongly signed file is refused whole.
pub fn parse(src: &str, key: &ed25519_dalek::VerifyingKey) -> Result<Latest, YamlError> {
    let h = yaml::mapping(src)?;
    if yaml::get(&h, "schema").as_i64() != Some(1) {
        return Err(YamlError::new("not a schema-1 release file"));
    }
    let latest = Latest {
        version: text(&h, "version"),
        news: texts(&h, "news").into_iter().take(2).collect(),
        security: yaml::get(&h, "security").as_bool() == Some(true),
    };
    if !version::released(&latest.version) {
        return Err(YamlError::new("the release file names no version"));
    }
    // The two lines are signed as published; taking two of more would change the payload, so check the file's own.
    let published = Latest {
        news: texts(&h, "news"),
        ..latest.clone()
    };
    signed::verify(key, &payload(&published), &text(&h, "signature"))
        .map_err(|e| YamlError::new(format!("the release file is refused: {e}")))?;
    Ok(latest)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A throwaway key, and a file that doze-registry's `announce` wrote and signed with it.
    const KEY: &str = "ZCqZ4rLRcedni6DmQ0/yGkZ+aUY9CFA8oXBtcw5+VAk=";
    const WRITTEN: &str = r#"schema: 1
version: 0.3.0
news:
  - "Names are on: http://web.shop.doze"
  - Containers — shared “as is”
security: true
signature: QNBTiIhyn/cD+YfL6o7EbkNeHKA+rTpT4d9TdOUerWfdVNxI6lbBbjpz7AyEXqwljVAlavLJm3luPyP/nbTBBQ==
"#;

    #[test]
    fn what_the_registry_writes_is_believed() {
        let key = signed::parse_key(KEY).unwrap();
        assert_eq!(
            parse(WRITTEN, &key).unwrap(),
            Latest {
                version: "0.3.0".into(),
                news: vec![
                    "Names are on: http://web.shop.doze".into(),
                    "Containers — shared “as is”".into(),
                ],
                security: true,
            }
        );
        for (from, to) in [
            ("0.3.0", "0.3.1"),
            ("security: true", "security: false"),
            ("“as is”", ""),
        ] {
            let e = parse(&WRITTEN.replace(from, to), &key).unwrap_err();
            assert!(format!("{e:?}").contains("refused"), "{to}: {e:?}");
        }
    }
}
