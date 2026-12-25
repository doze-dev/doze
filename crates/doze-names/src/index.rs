//! The page the front door answers with when a name has no route: an index of what is fronted, with links. At
//! `containers.doze` it lists the containers engine's names, at a stack's own name (`market.doze`) that stack's, and
//! elsewhere everything (a service that is not running is the usual cause of a miss). Small and plain: doze's
//! Graphite colours, dark or light as the system is, no script, nothing fetched. Every name is escaped.

use std::collections::BTreeMap;

use crate::registry::Entry;

/// What the page lists for a host: the names under it when it is an index's name (it ends in `.doze` and names under
/// it are fronted), else every fronted name. `(name, owner, ports)`, sorted; the ports are those the name answers on
/// (`5432`), never the front door's route port, which is plumbing (docs/containers/addresses.md).
pub(crate) fn listed(
    snapshot: &BTreeMap<String, Entry>,
    host: &str,
) -> Vec<(String, String, Vec<String>)> {
    let fronted = |h: &String, e: &Entry| !h.starts_with('_') && !e.target.is_empty();
    let under = format!(".{host}");
    let mine: Vec<_> = snapshot
        .iter()
        .filter(|(h, e)| fronted(h, e) && h.ends_with(&under))
        .collect();
    let rows = if mine.is_empty() {
        snapshot.iter().filter(|(h, e)| fronted(h, e)).collect()
    } else {
        mine
    };
    rows.into_iter()
        .map(|(h, e)| {
            let route = e.target.rsplit_once(':').map(|(_, p)| p);
            let first = snapshot.get(&e.same_as).unwrap_or(e);
            let ports = first
                .ports
                .keys()
                .filter(|p| Some(p.as_str()) != route && !matches!(p.as_str(), "80" | "443"))
                .cloned()
                .collect();
            (h.clone(), e.owner.clone(), ports)
        })
        .collect()
}

/// The page itself. `asked` is the name the browser asked for (escaped here); `index` whether it is an index's own
/// name, which reads as a page of its own rather than a miss.
pub(crate) fn page(asked: &str, index: bool, rows: &[(String, String, Vec<String>)]) -> String {
    let title = if index {
        format!("{} · doze", escape(asked))
    } else {
        format!("No service at {} · doze", escape(asked))
    };
    let lead = if index {
        format!("What runs under <b>{}</b>.", escape(asked))
    } else {
        format!(
            "Nothing answers for <b>{}</b>: it is not running, or it is spelt another way.",
            escape(asked)
        )
    };
    let mut items = String::new();
    for (host, owner, ports) in rows {
        let h = escape(host);
        // Each port as the address it is (`db.containers.doze:5432`): http by name is the front door's, and a
        // database is reached at its own port, never 80.
        let ports: String = ports
            .iter()
            .map(|p| format!(" <span class=p>{h}:{}</span>", escape(p)))
            .collect();
        items.push_str(&format!(
            "<li><a href=\"http://{h}/\">{h}</a>{ports} <a class=s href=\"https://{h}/\">https</a> <span class=o>{}</span></li>\n",
            escape(owner)
        ));
    }
    if items.is_empty() {
        items.push_str("<li class=o>Nothing is fronted here yet.</li>\n");
    }
    format!(
        "{HEAD}<title>{title}</title></head><body><main><h1>doze</h1><p>{lead}</p><ul>\n{items}</ul></main></body></html>\n"
    )
}

const HEAD: &str = "<!doctype html><html><head><meta charset=utf-8><meta name=viewport content=\"width=device-width\">\
<style>:root{--bg:#f7f7f6;--panel:#fff;--line:#e6e6e3;--text:#2a2a2e;--dim:#65656d;--accent:#9f4d08}\
@media(prefers-color-scheme:dark){:root{--bg:#141416;--panel:#1b1b1e;--line:#242428;--text:#d6d6db;--dim:#97979f;--accent:#f0a24b}}\
body{background:var(--bg);color:var(--text);font:15px/1.5 -apple-system,system-ui,sans-serif;margin:0}\
main{max-width:40em;margin:10vh auto;padding:0 1.5em}h1{font-size:1.1em;color:var(--accent);margin:0 0 .5em}\
ul{list-style:none;padding:0;margin:1.5em 0;background:var(--panel);border:1px solid var(--line);border-radius:12px}\
li{padding:.6em 1em;border-top:1px solid var(--line)}li:first-child{border-top:0}\
a{color:var(--text);font-weight:600;text-decoration:none}a:hover{color:var(--accent)}\
a.s,.o,.p{color:var(--dim);font-weight:400;font-size:.9em}.o{float:right}</style>";

/// Text made safe inside HTML.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn entry(owner: &str, target: &str, ports: &[&str]) -> Entry {
        Entry {
            owner: owner.into(),
            target: target.into(),
            ports: ports.iter().map(|p| ((*p).to_owned(), 1)).collect(),
            ..Entry::default()
        }
    }

    fn snapshot() -> BTreeMap<String, Entry> {
        BTreeMap::from([
            ("containers.doze".into(), entry("doze-containers", "", &[])),
            (
                "web.containers.doze".into(),
                entry("doze-containers", "1.2.3.4:5", &["80"]),
            ),
            (
                "db.containers.doze".into(),
                entry("doze-containers", "1.2.3.4:6", &["5432", "6"]),
            ),
            (
                "postgres.market.doze".into(),
                entry("doze", "1.2.3.4:7", &[]),
            ),
            ("_ingress".into(), entry("doze", "0.0.0.0:80", &[])),
            (
                "idle.containers.doze".into(),
                entry("doze-containers", "", &[]),
            ),
        ])
    }

    #[test]
    fn an_index_lists_what_is_fronted_under_it_and_a_miss_lists_everything() {
        let s = snapshot();
        let names = |rows: Vec<(String, String, Vec<String>)>| {
            rows.into_iter().map(|r| r.0).collect::<Vec<_>>()
        };
        assert_eq!(
            names(listed(&s, "containers.doze")),
            ["db.containers.doze", "web.containers.doze"]
        );
        assert_eq!(names(listed(&s, "market.doze")), ["postgres.market.doze"]);
        assert_eq!(names(listed(&s, "nothing.doze")).len(), 3);
    }

    /// A stack's own name for a shared container: the ports are those of the name it stands for.
    #[test]
    fn a_second_name_is_listed_with_the_ports_of_the_first() {
        let mut s = snapshot();
        let second = Entry {
            same_as: "db.containers.doze".into(),
            ..entry("doze", "1.2.3.4:6", &["80", "443"])
        };
        s.insert("db.shop.doze".into(), second);
        let rows = listed(&s, "shop.doze");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows.first().unwrap().2, ["5432"]);
    }

    #[test]
    fn the_page_links_each_name_escapes_and_has_no_script() {
        let rows = listed(&snapshot(), "containers.doze");
        let html = page("containers.doze", true, &rows);
        assert!(html.contains("<a href=\"http://web.containers.doze/\">web.containers.doze</a>"));
        assert!(html.contains("https://db.containers.doze/"));
        assert!(html.contains("<span class=p>db.containers.doze:5432</span>"));
        assert!(
            !html.contains("db.containers.doze:6<"),
            "the route port is plumbing"
        );
        assert!(
            !html.contains("web.containers.doze:80"),
            "80 is the front door's"
        );
        assert!(!html.contains("<script"));
        let miss = page("<x>.doze", false, &[]);
        assert!(miss.contains("&lt;x&gt;.doze") && !miss.contains("<x>"));
        assert!(miss.contains("Nothing is fronted here yet."));
    }
}
