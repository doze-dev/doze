//! The engine's settings as a surface with buttons and fields offers them (the app): a size's choices as data to
//! press, and each typed setting's sheet (its title, what the setting does, its fields) with the change a filled
//! sheet asks for. A row's words, what may be typed and how it is read stay [`crate::settings`]'; nothing here
//! decides a value.

use std::collections::BTreeMap;

use crate::settings::{self, Change};
use doze_containers_proto::control::{ProxyMode, SettingsView};

/// The rows whose value is one of a few sizes, pressed: [`choices`] says them.
pub const SIZES: [&str; 2] = ["Memory", "CPUs"];
/// The rows whose value is typed, each in its [`sheet`], in the order a surface lists them.
pub const TYPED: [&str; 4] = ["Proxy", "Mirrors", "Insecure", "Addresses"];

/// One choice of a size: its word, whether it is the one kept, and the change pressing it asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// `4 GB`, `Auto`; `2`, `All`.
    pub word: String,
    /// It is the one kept.
    pub on: bool,
    /// What pressing it asks of the engine.
    pub change: Change,
}

/// The choices of the size row `label`, smallest first and the engine's own last (`Auto`, `All`); a size the
/// person typed elsewhere that is none of them takes its place among them. None for a row that is typed, and on
/// a host where sizes cannot be set.
#[must_use]
pub fn choices(label: &str, v: &SettingsView) -> Vec<Choice> {
    let (mut all, now) = match label {
        "Memory" if v.sized => (
            settings::memory_choices(v.memory_host_mb),
            v.memory_mb.unwrap_or(0),
        ),
        "CPUs" if v.sized => (settings::cpu_choices(v.cpus_host), v.cpus.unwrap_or(0)),
        _ => return Vec::new(),
    };
    if now != 0 && !all.contains(&now) {
        all.push(now);
        all.sort_unstable();
    }
    all.push(0);
    let memory = label == "Memory";
    all.into_iter()
        .filter_map(|n| {
            let (word, typed) = match (memory, n) {
                (true, 0) => ("Auto".to_owned(), "auto".to_owned()),
                (false, 0) => ("All".to_owned(), "all".to_owned()),
                (true, mb) => (settings::size(mb), format!("{mb}m")),
                (false, n) => (n.to_string(), n.to_string()),
            };
            Some(Choice {
                word,
                on: n == now,
                change: settings::typed(label, &typed, v).ok()?,
            })
        })
        .collect()
}

/// What a field of a sheet takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A line of text.
    Text,
    /// One of `choices`.
    Choice,
    /// On or off (`true`, `false`).
    Switch,
}

/// One field of a sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// What [`filled`] reads it by.
    pub id: &'static str,
    /// Its name above it.
    pub label: &'static str,
    /// What it takes.
    pub kind: Kind,
    /// What it holds when the sheet opens: what is kept.
    pub value: String,
    /// What may be typed, under it.
    pub help: &'static str,
    /// A [`Kind::Choice`]'s choices.
    pub choices: Vec<&'static str>,
}

/// A typed setting's sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    /// The row it changes.
    pub label: &'static str,
    /// Its title.
    pub title: &'static str,
    /// What the setting does, in a sentence.
    pub about: &'static str,
    /// Its fields, in order.
    pub fields: Vec<Field>,
}

/// The one field of a sheet that has one.
pub const VALUE: &str = "value";
/// The proxy sheet's fields.
pub const MODE: &str = "mode";
/// The proxy for http.
pub const HTTP: &str = "http";
/// The proxy for https.
pub const HTTPS: &str = "https";
/// What is reached directly.
pub const BYPASS: &str = "bypass";
/// Whether new containers are given it.
pub const CONTAINERS: &str = "containers";

/// The proxy's modes as the sheet's choice says them, in its order.
const MODES: [(&str, ProxyMode); 3] = [
    ("System", ProxyMode::System),
    ("Manual", ProxyMode::Manual),
    ("Off", ProxyMode::Off),
];

fn mode_word(mode: ProxyMode) -> &'static str {
    MODES
        .iter()
        .find(|(_, m)| *m == mode)
        .map_or("System", |(w, _)| w)
}

fn mode_of(word: &str) -> ProxyMode {
    MODES
        .iter()
        .find(|(w, _)| *w == word)
        .map_or(ProxyMode::System, |(_, m)| *m)
}

fn text(id: &'static str, label: &'static str, value: String, help: &'static str) -> Field {
    Field {
        id,
        label,
        kind: Kind::Text,
        value,
        help,
        choices: Vec::new(),
    }
}

fn proxy_fields(v: &SettingsView) -> Vec<Field> {
    let p = &v.proxy;
    vec![
        Field {
            id: MODE,
            label: "Use",
            kind: Kind::Choice,
            value: mode_word(p.mode).to_owned(),
            help: "System: what this machine is set to. Off: none, whatever the system says.",
            choices: MODES.iter().map(|(w, _)| *w).collect(),
        },
        text(
            HTTP,
            "For http",
            p.http.clone().unwrap_or_default(),
            "A URL: http://proxy.example.com:3128",
        ),
        text(
            HTTPS,
            "For https",
            p.https.clone().unwrap_or_default(),
            "A URL. Empty: the one for http.",
        ),
        text(
            BYPASS,
            "Reach directly",
            p.no_proxy.join(" "),
            "Hosts, domains (.example.com) and ranges with spaces between, or none",
        ),
        Field {
            id: CONTAINERS,
            label: "Give it to new containers",
            kind: Kind::Switch,
            value: p.containers.to_string(),
            help: "As HTTP_PROXY, HTTPS_PROXY and NO_PROXY, unless a container sets its own.",
            choices: Vec::new(),
        },
    ]
}

/// The sheet that changes the typed row `label`, holding what is kept; `None` for a row that has none.
#[must_use]
pub fn sheet(label: &str, v: &SettingsView) -> Option<Sheet> {
    let one = |label, title, about, field| {
        Some(Sheet {
            label,
            title,
            about,
            fields: vec![text(
                VALUE,
                field,
                settings::typed_now(label, v, None),
                settings::hint(label),
            )],
        })
    };
    match label {
        "Proxy" => Some(Sheet {
            label: "Proxy",
            title: "Proxy",
            about: "Where the engine's downloads go through.",
            fields: proxy_fields(v),
        }),
        "Mirrors" => one(
            "Mirrors",
            "Docker Hub mirrors",
            "Tried in order before Docker Hub.",
            "URLs",
        ),
        "Insecure" => one(
            "Insecure",
            "Insecure registries",
            "Reached without a certificate that checks out, or over plain http.",
            "Registries",
        ),
        "Addresses" => one(
            "Addresses",
            "Address range",
            "New networks take their addresses from it. Networks that exist keep theirs.",
            "Range",
        ),
        _ => None,
    }
}

/// Whether the sheet of `label` shows its field `id` while its fields hold `values`: a proxy's addresses only
/// when it is manual, and nothing of a proxy that is off.
#[must_use]
pub fn shows(label: &str, id: &str, values: &BTreeMap<String, String>) -> bool {
    if label != "Proxy" || id == MODE {
        return true;
    }
    match mode_of(values.get(MODE).map_or("", String::as_str)) {
        ProxyMode::Manual => true,
        ProxyMode::System => !matches!(id, HTTP | HTTPS),
        ProxyMode::Off => false,
    }
}

/// A filled sheet that cannot be sent: the field it is about, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrong {
    /// The field's id.
    pub field: &'static str,
    /// The sentence to say under it.
    pub text: String,
}

/// The change the sheet of `label` asks for with its fields holding `values`, read as [`settings::typed`] reads
/// what is typed; the engine checks the rest.
///
/// # Errors
/// The field that does not hold what it takes, and the sentence to say.
pub fn filled(
    label: &str,
    values: &BTreeMap<String, String>,
    kept: &SettingsView,
) -> Result<Change, Wrong> {
    let held = |id: &str| values.get(id).map_or("", |v| v.trim());
    if label != "Proxy" {
        return settings::typed(label, held(VALUE), kept)
            .map_err(|text| Wrong { field: VALUE, text });
    }
    let mode = mode_of(held(MODE));
    let typed = match mode {
        ProxyMode::System => "system",
        ProxyMode::Off => "off",
        ProxyMode::Manual if held(HTTP).is_empty() => {
            return Err(Wrong {
                field: HTTP,
                text: "A manual proxy needs its URL.".to_owned(),
            });
        }
        ProxyMode::Manual => held(HTTP),
    };
    let mut change = settings::typed(label, typed, kept).map_err(|text| Wrong {
        field: if mode == ProxyMode::Manual {
            HTTP
        } else {
            MODE
        },
        text,
    })?;
    if let Change::Configure(c) = &mut change
        && let Some(p) = c.proxy.as_mut()
        && mode != ProxyMode::Off
    {
        // A proxy that is off keeps the rest as it was: its fields were not shown.
        if mode == ProxyMode::Manual {
            p.https = Some(held(HTTPS).to_owned()).filter(|u| !u.is_empty());
        }
        p.no_proxy = settings::list_typed(held(BYPASS));
        p.containers = held(CONTAINERS) == "true";
    }
    Ok(change)
}

#[cfg(test)]
#[path = "settings_form_tests.rs"]
mod tests;
