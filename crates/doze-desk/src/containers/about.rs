//! A container page's "How it runs" card (owner, 2026-12-12): the image, its memory while there is no chart of it,
//! its health, and what it was asked to be (doze-containers-view's `details`): command, restart rule, networks and
//! mounts, each a row only when it has something. The environment is drawn under them, its secrets hidden until
//! asked ([`env()`]).

use doze_containers_view::details::Details;

use crate::page::parts::Kv;

fn kv(k: &str, v: &str, mono: bool) -> Kv {
    Kv {
        k: k.to_owned(),
        v: v.to_owned(),
        copy: if mono { v.to_owned() } else { String::new() },
        mono,
        dim: false,
        note: String::new(),
    }
}

/// The card's rows: from the page's vitals (`Memory`, `Image`, `Health`), Memory left out while `charted` (its chart
/// says it), then `d`'s.
#[must_use]
pub fn rows(vitals: &[Kv], d: &Details, charted: bool) -> Vec<Kv> {
    let mut out: Vec<Kv> = vitals
        .iter()
        .filter(|r| !(charted && r.k == "Memory"))
        .cloned()
        .collect();
    if let Some(c) = &d.command {
        out.push(kv("Command", c, true));
    }
    if let Some(r) = &d.restart {
        out.push(kv("Restarts", r, false));
    }
    if let Some(n) = &d.networks {
        out.push(kv("Networks", n, false));
    }
    for (i, m) in d.mounts.iter().enumerate() {
        out.push(kv(if i == 0 { "Mounts" } else { "" }, m, false));
    }
    out
}

/// The environment as drawn: `NAME=value` each, a secret's value masked unless `shown`; and whether any is secret
/// (the card then offers Show secrets).
#[must_use]
pub fn env(d: &Details, shown: bool) -> (Vec<String>, bool) {
    let any = d.env.iter().any(doze_containers_view::details::Env::secret);
    let lines = d
        .env
        .iter()
        .map(|e| format!("{}={}", e.name, if shown { &e.value } else { &e.masked }))
        .collect();
    (lines, any)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::containers::container_page;
    use crate::containers::fixtures::{NOW, day};

    #[test]
    fn the_card_says_only_what_there_is() {
        let e = day();
        let api = container_page(&e, "blog-api-1", NOW, true).unwrap();
        let keys = |charted| -> Vec<String> {
            rows(&api.vitals, &api.details, charted)
                .into_iter()
                .map(|r| r.k)
                .collect()
        };
        assert_eq!(
            keys(false),
            [
                "Memory", "Image", "Command", "Restarts", "Networks", "Mounts"
            ]
        );
        assert_eq!(keys(true)[0], "Image", "its chart says its memory");
        let r = rows(&api.vitals, &api.details, true);
        assert_eq!(
            (r[1].v.as_str(), r[1].copy.as_str()),
            ("node dist/server.js", "node dist/server.js")
        );
        assert_eq!(r[2].v, "always, unless someone stopped it");
        let db = container_page(&e, "blog-db-1", NOW, true).unwrap();
        let keys: Vec<String> = rows(&db.vitals, &db.details, true)
            .into_iter()
            .map(|r| r.k)
            .collect();
        assert_eq!(
            keys,
            ["Image", "Health", "Networks"],
            "no command, restart rule or mount given"
        );
    }

    #[test]
    fn secrets_are_masked_until_shown() {
        let api = container_page(&day(), "blog-api-1", NOW, true).unwrap();
        let (hidden, any) = env(&api.details, false);
        assert!(any);
        assert_eq!(
            hidden,
            [
                "NODE_ENV=production",
                "PORT=8081",
                "DATABASE_URL=postgres://blog:••••••••@db:5432/blog",
                "JWT_SECRET=••••••••",
                "LOG_LEVEL=info",
            ]
        );
        let (shown, _) = env(&api.details, true);
        assert_eq!(shown[3], "JWT_SECRET=4f9c1e7a2b");
        let web = container_page(&day(), "blog-web-1", NOW, true).unwrap();
        assert_eq!(env(&web.details, false), (Vec::new(), false));
    }
}
