//! "Also on this machine": services other doze programs (a standalone doze-cloud or doze-broker) run here, read from
//! the shared names registry through doze-names' read-only [`doze_names::Peek`]: never written from here, so the
//! Library cannot disturb a name another program holds, and never parsed here, so a change to the file's format is
//! made in one crate.
#![allow(clippy::disallowed_methods, reason = "the app runs it with `aside`")]

use std::path::Path;

use serde::Serialize;

/// The registry as one read found it: what Open uses for a name (`url_for`), port-less while a doze program holds the
/// front door on 80.
pub use doze_names::Peek as Names;

/// A service another doze program runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Other {
    pub name: String,
    /// `doze-cloud`, `doze-broker`.
    pub owner: String,
    pub pid: i64,
    /// Where to open its console.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
}

/// What other doze programs run, by name, from the names registry under `home`; their processes alive.
#[must_use]
pub fn others(home: &Path) -> Vec<Other> {
    let names = doze_names::peek(home);
    names
        .entries()
        .filter(|(host, e)| {
            !host.starts_with('_')
                && !e.owner.is_empty()
                && e.owner != "doze"
                // The containers engine's names are Home's Containers section's, with their addresses there.
                && e.owner != "doze-containers"
                && (host.as_str() == "doze" || host.ends_with(".doze"))
                && !e.target.is_empty()
        })
        .map(|(host, e)| Other {
            name: host.clone(),
            owner: e.owner.clone(),
            pid: e.pid,
            url: names.url_for(host).unwrap_or_default(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Names, others};

    #[test]
    fn reads_the_names_of_other_programs() {
        let dir = tempfile::tempdir().unwrap();
        let me = std::process::id();
        let json = format!(
            r#"{{"_format":{{"pid":{me},"owner":"doze","format":2}},
               "aws.harbour.doze":{{"ip":"127.0.0.2","pid":{me},"owner":"doze-aws","target":"127.0.0.2:4566"}},
               "api.shop.doze":{{"ip":"127.0.0.3","pid":{me},"owner":"doze","target":"127.0.0.3:8080"}},
               "api.shop.containers.doze":{{"ip":"198.19.0.9","pid":{me},"owner":"doze-containers","target":"198.19.0.9:65535"}},
               "dead.doze":{{"pid":999999999,"owner":"doze-kafka","target":"127.0.0.4:9092"}}}}"#
        );
        std::fs::write(dir.path().join("names.json"), json).unwrap();
        let o = others(dir.path());
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].owner, "doze-aws");
        assert_eq!(o[0].url, "http://aws.harbour.doze:4566");
        assert!(others(&dir.path().join("none")).is_empty());
        // The registry's URL for a name: the most specific live name that routes it.
        let names = doze_names::peek(dir.path());
        assert_eq!(
            names.url_for("sqs.aws.harbour.doze").as_deref(),
            Some("http://sqs.aws.harbour.doze:4566"),
            "a subdomain is routed by its parent's name"
        );
        assert_eq!(
            names.url_for("dead.doze"),
            None,
            "a dead holder routes nothing"
        );
        assert_eq!(Names::default().url_for("a.doze"), None);
    }
}
