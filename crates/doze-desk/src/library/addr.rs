//! A Library row's address pills (Go `addressesOf`, and `serve/library.go`'s pass over them): every https domain, then
//! the apps by name, three at most; an https one not set up here is no link; an app's opens what the daemon says
//! (`open_url`: port-less behind a doze front door).

use std::collections::HashSet;

use doze_display as words;
use serde::Serialize;

use super::Library;
use crate::view::StackView;

/// One address pill.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Addr {
    pub text: String,
    /// What Open uses; empty for a name that is not http.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    pub up: bool,
    /// An https domain this machine is not set up for yet: not a link, not up (Go `Unready`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unready: bool,
}

impl Addr {
    /// Its title (Go `AddrPill`): why an unready one is no link, else what a click opens, else the name.
    #[must_use]
    pub fn title(&self) -> String {
        if self.unready {
            format!(
                "{} needs a one-time setup on this machine; the stack's page has it",
                self.text
            )
        } else if !self.url.is_empty() {
            format!("Open {}", self.text)
        } else {
            self.text.clone()
        }
    }
}

/// The https pills of the stacks keyed in `unset` (whose domains are not set up here) are not offered as links: the
/// stack's page says what the setup is. (Go `Library`.)
pub fn unready(lib: &mut Library, unset: &[String]) {
    for st in lib.stacks.iter_mut().filter(|s| unset.contains(&s.key)) {
        for a in st
            .addresses
            .iter_mut()
            .filter(|a| a.text.starts_with("https://"))
        {
            a.unready = true;
            a.url.clear();
            a.up = false;
        }
    }
}

/// The pills: every https domain, then the apps by name; three at most, and how many more there are.
pub(super) fn addresses(st: &StackView) -> (Vec<Addr>, usize) {
    let snap = st.words();
    let pairs: Vec<_> = st.instances.iter().zip(&snap.instances).collect();
    let mut out: Vec<Addr> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for (v, i) in &pairs {
        for d in v.domains.iter().filter(|d| !d.starts_with("*.")) {
            if seen.insert(d) {
                out.push(Addr {
                    text: format!("https://{d}"),
                    url: format!("https://{d}"),
                    up: words::awake_now(i),
                    unready: false,
                });
            }
        }
    }
    let mut named: Vec<_> = pairs
        .iter()
        .filter(|(v, _)| v.kind != "task" && !v.domain.is_empty())
        .collect();
    named.sort_by_key(|(v, _)| v.kind != "app");
    for (v, i) in named {
        // What Open opens, as the daemon said it (the registry's URL behind the front door); a view from before the
        // field: an app's web name with its port, a module's only when it says it is web.
        let open = if !v.open_url.is_empty() {
            Some(v.open_url.clone())
        } else if !v.address.is_empty() {
            // The daemon made the address and said nothing opens: no link.
            None
        } else {
            words::reach(i)
                .map(|r| format!("{}{}", r.addr, r.port.unwrap_or_default()))
                .filter(|a| a.starts_with("http"))
                .filter(|_| v.kind != "module" || !v.url.is_empty() || !v.resource.is_empty())
        };
        out.push(match open {
            Some(a) => Addr {
                text: v.shown(&a).into_owned(),
                url: a,
                up: words::awake_now(i),
                unready: false,
            },
            None => Addr {
                text: v.domain.clone(),
                url: String::new(),
                up: words::awake_now(i),
                unready: false,
            },
        });
    }
    let more = out.len().saturating_sub(3);
    out.truncate(3);
    (out, more)
}

#[cfg(test)]
mod tests {
    use super::{Addr, addresses};

    /// A pill is what Open opens, as the daemon said it: the registry's URL behind the front door, or the port-ful one
    /// while something other than doze holds :80; a TCP name is no link.
    #[test]
    fn a_pill_is_what_the_daemon_says_open_opens() {
        let v = |name: &str, kind: &str, open: &str| doze_control::InstanceView {
            name: name.into(),
            kind: kind.into(),
            domain: format!("{name}.shop.doze"),
            endpoint: "127.0.0.4:8080".into(),
            address: format!("{name}.shop.doze:8080"),
            open_url: open.into(),
            ..doze_control::InstanceView::default()
        };
        for open in ["http://api.shop.doze", "http://api.shop.doze:8080"] {
            let mut st = crate::StackView::new(crate::StackKey::new("/k"));
            st.instances =
                std::sync::Arc::new(vec![v("api", "app", open), v("pg", "container", "")]);
            let (a, more) = addresses(&st);
            assert_eq!(more, 0);
            assert_eq!((a[0].text.as_str(), a[0].url.as_str()), (open, open));
            assert_eq!(
                (a[1].text.as_str(), a[1].url.as_str()),
                ("pg.shop.doze", "")
            );
        }
    }

    /// Go `AddrPill`'s title.
    #[test]
    fn a_pill_s_title() {
        let unready = Addr {
            text: "https://dev.shop.example".into(),
            unready: true,
            ..Addr::default()
        };
        assert_eq!(
            unready.title(),
            "https://dev.shop.example needs a one-time setup on this machine; the stack's page has it"
        );
        let link = Addr {
            text: "http://api.shop.doze".into(),
            url: "http://api.shop.doze".into(),
            ..Addr::default()
        };
        assert_eq!(link.title(), "Open http://api.shop.doze");
        let name = Addr {
            text: "db.shop.doze".into(),
            ..Addr::default()
        };
        assert_eq!(name.title(), "db.shop.doze");
    }
}
