//! The release file: what the newest doze is, two lines of what is new, and whether it fixes a security problem
//! ("a small signed file from the registry … instead of GitHub's API"). Served at
//! `<registry>/latest.yaml` and signed with the registry key:
//!
//! ```yaml
//! schema: 1
//! version: 0.3.0
//! news:
//!   - viewdb sleeps with a snapshot and wakes from it
//! security: false
//! signature: <base64 ed25519 over "doze latest " and the hex SHA-256 of {"news":[…],"security":false,"version":"0.3.0"}>
//! ```
//!
//! A beta is told in a file of its own, `latest-beta.yaml`, of the same form. Only a doze that is a beta reads it, beside
//! the other one: it is offered whichever is newer, so the next beta and then the final release.
//!
//! doze-registry writes both: its workflow `announce`, run by hand after a release with the version and the news
//! (docs/releasing.md). Until a release is announced the check finds nothing newer, and no one is told anything.

use super::signed;
use super::yaml::{self, YamlError, text, texts};
use doze_module_proto::version;
use serde::{Deserialize, Serialize};

/// The path under the registry's root.
pub const PATH: &str = "latest.yaml";
/// The newest beta's, beside it.
pub const BETA_PATH: &str = "latest-beta.yaml";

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

/// What is signed starts with these words, as an index's seal does with its own: an artifact's signature is over a bare
/// SHA-256 that a module's release states, and must not pass for this file's.
const WORDS: &str = "doze latest ";

/// What the registry signs.
pub fn message(l: &Latest) -> String {
    format!("{WORDS}{}", signed::sha256_hex(payload(l).as_bytes()))
}

/// What the file says, as it is hashed.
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
    signed::verify_message(key, &message(&published), &text(&h, "signature"))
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
signature: rlhulntML8rtZqm/belYjkJhLrCDjkw5elvcllofJi86Ff4RkI3EjYaBS5OF8rN3h8OmASKjeE72/KG1wiAmBQ==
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

    /// The same file with a signature over its bare SHA-256, which is what an artifact's is: a module's release states
    /// that checksum, so whoever makes a release could have had this one made.
    #[test]
    fn an_artifacts_signature_does_not_pass_for_one() {
        const ARTIFACTS: &str = "QNBTiIhyn/cD+YfL6o7EbkNeHKA+rTpT4d9TdOUerWfdVNxI6lbBbjpz7AyEXqwljVAlavLJm3luPyP/nbTBBQ==";
        let key = signed::parse_key(KEY).unwrap();
        let (head, _) = WRITTEN.split_once("signature: ").unwrap();
        let read = |sig: &str| parse(&format!("{head}signature: {sig}\n"), &key);
        assert!(format!("{:?}", read(ARTIFACTS).unwrap_err()).contains("refused"));
        assert!(format!("{:?}", read("").unwrap_err()).contains("refused"));
    }
}
