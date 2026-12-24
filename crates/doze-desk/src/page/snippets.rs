//! A module's connect line in the language you are in: the same URL, rendered several ways (the Go page's
//! `Snippets`).

use super::instance::InstancePage;

/// One language's lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub lang: &'static str,
    /// What is drawn: a secret in the URL as doze.hcl writes it.
    pub drawn: String,
    /// What Copy hands over.
    pub copied: String,
}

/// Each language's lines to paste; empty when the module has no URL or address.
pub fn snippets(p: &InstancePage) -> Vec<Snippet> {
    let row = p
        .connect
        .iter()
        .find(|r| r.k == super::parts::URL)
        .or_else(|| p.connect.iter().find(|r| r.k == super::parts::ADDRESS));
    let Some(row) = row else {
        return Vec::new();
    };
    let url = if row.copy.is_empty() {
        &row.v
    } else {
        &row.copy
    };
    if url.is_empty() {
        return Vec::new();
    }
    let env = p
        .connect
        .iter()
        .find(|r| r.k == "Env var")
        .and_then(|r| r.v.split(['=', ' ']).next())
        .filter(|e| !e.is_empty())
        .unwrap_or("URL");
    let (drawn, copied) = (lines(env, &row.v, url), lines(env, url, url));
    drawn
        .into_iter()
        .zip(copied)
        .map(|((lang, drawn), (_, copied))| Snippet {
            lang,
            drawn,
            copied,
        })
        .collect()
}

/// Each language's lines that set `env` to `url`; `speaks` is the URL whose scheme says which clients open it.
fn lines(env: &str, url: &str, speaks: &str) -> Vec<(&'static str, String)> {
    let mut out = vec![
        (
            "Node",
            format!(
                "// {env} is already set when doze starts your app.\n// From a terminal: eval \"$(doze env)\"\nconst url = process.env.{env} ?? \"{url}\""
            ),
        ),
        (
            "Python",
            format!(
                "import os\n# {env} is already set when doze starts your app.\nurl = os.environ.get(\"{env}\", \"{url}\")"
            ),
        ),
        (
            "Go",
            format!(
                "// {env} is already set when doze starts your app.\nurl := cmp.Or(os.Getenv(\"{env}\"), \"{url}\")"
            ),
        ),
        (
            "Shell",
            format!("export {env}={url}\n# or everything at once: eval \"$(doze env)\""),
        ),
        (".env", format!("{env}={url}")),
    ];
    // TODO(module contract): the psql and redis-cli lines are module-specific. They switch to the client the module
    // declares (manifest `client`, through the SDK and protocol) once that field lands; until then they stay, for
    // parity with Go. Nothing else here may know a module.
    if speaks.starts_with("postgres") {
        out.push(("psql", format!("psql \"{url}\"")));
    }
    if speaks.starts_with("redis") {
        out.push(("redis-cli", format!("redis-cli -u \"{url}\"")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::snippets;
    use crate::page::instance::InstancePage;
    use crate::page::parts::Kv;

    #[test]
    fn a_postgres_url_in_every_language_and_psql() {
        let p = InstancePage {
            connect: vec![
                Kv {
                    k: "URL".into(),
                    v: "postgres://x@db:5432/x".into(),
                    copy: "postgres://x@db:5432/x".into(),
                    ..Kv::default()
                },
                Kv {
                    k: "Env var".into(),
                    v: "DATABASE_URL".into(),
                    ..Kv::default()
                },
            ],
            ..InstancePage::default()
        };
        let s = snippets(&p);
        let names: Vec<&str> = s.iter().map(|s| s.lang).collect();
        assert_eq!(names, ["Node", "Python", "Go", "Shell", ".env", "psql"]);
        assert_eq!(s[4].copied, "DATABASE_URL=postgres://x@db:5432/x");
        assert!(s.iter().all(|s| s.drawn == s.copied));

        // A secret in the URL is drawn as doze.hcl writes it, and copied as it is.
        let mut p = p;
        p.connect[0].v = "postgres://x:${var.pw}@db:5432/x".into();
        p.connect[0].copy = "postgres://x:s3cret@db:5432/x".into();
        for s in snippets(&p) {
            assert!(
                s.drawn.contains("x:${var.pw}@") && !s.drawn.contains("s3cret"),
                "{s:?}"
            );
            assert!(s.copied.contains("x:s3cret@"), "{s:?}");
        }
        assert!(snippets(&InstancePage::default()).is_empty());
    }
}
