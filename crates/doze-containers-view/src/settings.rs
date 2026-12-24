//! The engine's settings, as every surface says them: the rows of `settings`, the live view's and the app's, and how
//! a typed size or count is read. The engine keeps them ([`SettingsView`]); nothing here decides a value.

use crate::Line;
use crate::invocation::Invocation;
use doze_containers_proto::control::{Configure, Proxy, ProxyMode, SettingsView};

/// One setting, said: its name, what is in force, what to know about it, and the command that changes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// `Memory`.
    pub label: &'static str,
    /// What is in force.
    pub value: Line,
    /// What a person should know now: a size that waits for a sleep, a range that overlaps.
    pub notes: Vec<Note>,
    /// What is typed after `settings` to change it: `memory 8g`.
    pub change: &'static str,
}

/// A sentence under a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Whether it needs the person (drawn as a warning), or only tells.
    pub warns: bool,
    /// The sentence.
    pub text: String,
}

/// A size in MiB as a person reads it: `8 GB`, `1.5 GB`, `512 MB`.
#[must_use]
pub fn size(mb: u32) -> String {
    if mb < 1024 {
        return format!("{mb} MB");
    }
    let tenths = (u64::from(mb) * 10 + 512) / 1024;
    if tenths % 10 == 0 {
        format!("{} GB", tenths / 10)
    } else {
        format!("{}.{} GB", tenths / 10, tenths % 10)
    }
}

/// A typed memory ceiling in MiB: `8g`, `8gb`, `6144m`, `1.5g`; `auto` is 0 (the engine decides). `None` when it
/// is not one (a bare number says no unit).
#[must_use]
pub fn memory_typed(text: &str) -> Option<u32> {
    let text = text.trim().to_ascii_lowercase();
    if matches!(text.as_str(), "auto" | "default") {
        return Some(0);
    }
    let text = text.strip_suffix('b').unwrap_or(&text);
    let (number, each) = match text.split_at(text.len().checked_sub(1)?) {
        (n, "g") => (n, 1024_u64),
        (n, "m") => (n, 1),
        _ => return None,
    };
    let (whole, tenths) = match number.split_once('.') {
        Some((w, t)) if t.len() == 1 => (w, t.parse::<u64>().ok()?),
        Some(_) => return None,
        None => (number, 0),
    };
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mb = whole
        .parse::<u64>()
        .ok()?
        .checked_mul(each)?
        .checked_add(tenths * each / 10)?;
    u32::try_from(mb).ok().filter(|mb| *mb > 0)
}

/// A typed CPU count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cores {
    /// `auto`: the engine decides.
    Auto,
    /// `all`: every core the machine has.
    All,
    /// `4`.
    Count(u32),
}

impl Cores {
    /// The count to ask the engine for on a machine with `host` cores; 0 hands the choice back to it. Every core
    /// of a machine whose cores are not known is left to the engine too.
    #[must_use]
    pub fn asked(self, host: u32) -> u32 {
        match self {
            Cores::Auto => 0,
            Cores::All => host,
            Cores::Count(n) => n,
        }
    }
}

/// A typed CPU count: `4`, `auto` or `all`.
#[must_use]
pub fn cpus_typed(text: &str) -> Option<Cores> {
    match text.trim().to_ascii_lowercase().as_str() {
        "auto" | "default" => Some(Cores::Auto),
        "all" => Some(Cores::All),
        n if n.bytes().all(|b| b.is_ascii_digit()) => {
            n.parse().ok().filter(|n| *n > 0).map(Cores::Count)
        }
        _ => None,
    }
}

/// A memory ceiling, in a row's words: `up to 6 GB`.
#[must_use]
pub fn memory_said(mb: u32) -> String {
    format!("up to {}", size(mb))
}

/// A CPU count, in a row's words: `4 of 8 cores`; none, or as many as the machine has, is `all 8 cores`.
#[must_use]
pub fn cpus_said(n: Option<u32>, host: u32) -> String {
    match n {
        Some(n) if n < host => format!("{n} of {host} cores"),
        _ => format!("all {host} cores"),
    }
}

/// Memory, in a few words: `8 GB` when set, `up to 12 GB (sized for this machine)` when the engine decides.
#[must_use]
pub fn memory_word(v: &SettingsView) -> String {
    match v.memory_mb {
        _ if !v.sized => "this machine's own (containers run on it directly)".to_owned(),
        Some(mb) => memory_said(mb),
        None => format!("{} (sized for this machine)", memory_said(v.memory_auto_mb)),
    }
}

/// CPUs, in a few words: `4 of 8 cores` when set, `6 of 8 cores (sized for this machine)` when the engine decides,
/// `all 8 cores` from an engine that gives every core.
#[must_use]
pub fn cpus_word(v: &SettingsView) -> String {
    match (v.cpus, v.cpus_auto) {
        _ if !v.sized => "this machine's own".to_owned(),
        (None, Some(own)) if own < v.cpus_host => {
            format!(
                "{} (sized for this machine)",
                cpus_said(Some(own), v.cpus_host)
            )
        }
        (n, _) => cpus_said(n, v.cpus_host),
    }
}

/// The proxy, in a few words.
#[must_use]
pub fn proxy_word(proxy: &Proxy, now: Option<&str>) -> String {
    let said = match (proxy.mode, now) {
        (ProxyMode::Off, _) => return "off".to_owned(),
        (ProxyMode::System, Some(url)) => format!("the system's: {url}"),
        (ProxyMode::System, None) => "the system's (it has none)".to_owned(),
        (ProxyMode::Manual, Some(url)) => url.to_owned(),
        (ProxyMode::Manual, None) => "none".to_owned(),
    };
    if proxy.containers {
        format!("{said}, given to new containers")
    } else {
        said
    }
}

fn listed(items: &[String], none: &str) -> String {
    if items.is_empty() {
        format!("none: {none}")
    } else {
        items.join(", ")
    }
}

/// The sentence for a size that is kept but not in force yet.
#[must_use]
pub fn waits(inv: &Invocation) -> String {
    format!(
        "The VM is up with its old size. The new one takes hold once it has slept and woken: {}",
        inv.cmd("sleep")
    )
}

/// The sentences for ranges of the machine's own that the engine's range overlaps.
fn overlaps(v: &SettingsView, inv: &Invocation) -> Vec<Note> {
    let Some(first) = v.overlaps.first() else {
        return Vec::new();
    };
    let more = match v.overlaps.len() - 1 {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    vec![
        Note {
            warns: true,
            text: format!(
                "Overlaps {} ({}){more}: traffic to one of the two goes astray.",
                first.interface, first.subnet
            ),
        },
        Note {
            warns: false,
            text: format!("Move it: {}", inv.cmd("settings addresses 10.210.0.0/16")),
        },
    ]
}

/// A setting. Its label is the word every surface shows on its row, written here once; what a row does is
/// decided by which setting it is, so rewording a label changes the word and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    /// The memory ceiling.
    Memory,
    /// The CPUs.
    Cpus,
    /// How long the VM stays up with nothing running.
    Warm,
    /// The proxy.
    Proxy,
    /// The mirrors of Docker Hub.
    Mirrors,
    /// The registries reached without a certificate that checks out.
    Insecure,
    /// The range new networks take their addresses from.
    Addresses,
}

impl Setting {
    /// Every setting, in the order every surface shows them.
    pub const ALL: [Setting; 7] = [
        Setting::Memory,
        Setting::Cpus,
        Setting::Warm,
        Setting::Proxy,
        Setting::Mirrors,
        Setting::Insecure,
        Setting::Addresses,
    ];

    /// The word on its row.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Setting::Memory => "Memory",
            Setting::Cpus => "CPUs",
            Setting::Warm => "Stays warm",
            Setting::Proxy => "Proxy",
            Setting::Mirrors => "Mirrors",
            Setting::Insecure => "Insecure",
            Setting::Addresses => "Addresses",
        }
    }

    /// The setting whose row reads `label`.
    #[must_use]
    pub fn of(label: &str) -> Option<Setting> {
        Setting::ALL.into_iter().find(|s| s.label() == label)
    }
}

/// Every setting, in the order every surface shows them. The warm time is the engine view's, so it is passed.
#[must_use]
pub fn rows(v: &SettingsView, warm_secs: Option<u64>, inv: &Invocation) -> Vec<Row> {
    let waits = |on: bool| {
        (on && v.restart)
            .then(|| Note {
                warns: false,
                text: waits(inv),
            })
            .into_iter()
            .collect::<Vec<_>>()
    };
    let pool = if v.address_pool == v.address_pool_default {
        Line::of(&v.address_pool).dim("  the engine's own")
    } else {
        Line::of(&v.address_pool)
    };
    vec![
        Row {
            label: Setting::Memory.label(),
            value: Line::of(memory_word(v)),
            notes: waits(true),
            change: "memory 8g",
        },
        Row {
            label: Setting::Cpus.label(),
            value: Line::of(cpus_word(v)),
            notes: Vec::new(),
            change: "cpus 4",
        },
        Row {
            label: Setting::Warm.label(),
            value: Line::of(crate::machine::warm_word(warm_secs).to_lowercase()),
            notes: Vec::new(),
            change: "warm 30m",
        },
        Row {
            label: Setting::Proxy.label(),
            value: Line::of(proxy_word(&v.proxy, v.proxy_now.as_deref())),
            notes: Vec::new(),
            change: "proxy http://proxy:3128",
        },
        Row {
            label: Setting::Mirrors.label(),
            value: Line::of(listed(&v.mirrors, "images come straight from Docker Hub")),
            notes: Vec::new(),
            change: "mirrors https://mirror.example.com",
        },
        Row {
            label: Setting::Insecure.label(),
            value: Line::of(listed(
                &v.insecure,
                "every registry needs a certificate that checks out",
            )),
            notes: Vec::new(),
            change: "insecure registry.test:5000",
        },
        Row {
            label: Setting::Addresses.label(),
            value: pool,
            notes: overlaps(v, inv),
            change: "addresses 10.210.0.0/16",
        },
    ]
}

/// A change a surface asks for: of the kept settings, or of the warm time (the engine view's own).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// `engine.configure`.
    Configure(Box<Configure>),
    /// `engine.warm`.
    Warm(Option<u64>),
}

/// The change that keeps a memory ceiling of `mb` MiB; 0 hands it back to the engine.
#[must_use]
pub fn memory(mb: u32) -> Change {
    Change::Configure(Box::new(Configure {
        memory_mb: Some(mb),
        ..Configure::default()
    }))
}

/// The change that keeps `n` CPUs; 0 hands the count back to the engine.
#[must_use]
pub fn cpus(n: u32) -> Change {
    Change::Configure(Box::new(Configure {
        cpus: Some(n),
        ..Configure::default()
    }))
}

/// A list typed with spaces or commas; `none` alone is the empty list.
#[must_use]
pub fn list_typed(typed: &str) -> Vec<String> {
    typed
        .split([',', ' '])
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "none")
        .map(str::to_owned)
        .collect()
}

/// What may be typed for the row `label`, in a few words.
#[must_use]
pub fn hint(label: &str) -> &'static str {
    match Setting::of(label) {
        Some(Setting::Memory) => "8g, 6144m, or auto",
        Some(Setting::Cpus) => "a number, auto, or all",
        Some(Setting::Warm) => "5m, 30m, 1h, off, or always",
        Some(Setting::Proxy) => "a URL (http://proxy:3128), system, or off",
        Some(Setting::Mirrors) => "URLs with spaces between, or none",
        Some(Setting::Insecure) => "host[:port] with spaces between, or none",
        Some(Setting::Addresses) => "a private range (10.210.0.0/16), or default",
        None => "",
    }
}

/// What the row `label` holds now, as it would be typed: what an edit starts from.
#[must_use]
pub fn typed_now(label: &str, v: &SettingsView, warm_secs: Option<u64>) -> String {
    match Setting::of(label) {
        Some(Setting::Memory) => v
            .memory_mb
            .map_or_else(|| "auto".to_owned(), |mb| format!("{mb}m")),
        Some(Setting::Cpus) => v.cpus.map_or_else(|| "auto".to_owned(), |n| n.to_string()),
        Some(Setting::Warm) => match warm_secs {
            None => "always".to_owned(),
            Some(0) => "off".to_owned(),
            Some(s) if s % 3600 == 0 => format!("{}h", s / 3600),
            Some(s) if s % 60 == 0 => format!("{}m", s / 60),
            Some(s) => format!("{s}s"),
        },
        Some(Setting::Proxy) => match v.proxy.mode {
            ProxyMode::System => "system".to_owned(),
            ProxyMode::Off => "off".to_owned(),
            ProxyMode::Manual => v.proxy.http.clone().unwrap_or_default(),
        },
        Some(Setting::Mirrors) => v.mirrors.join(" "),
        Some(Setting::Insecure) => v.insecure.join(" "),
        Some(Setting::Addresses) if v.address_pool == v.address_pool_default => {
            "default".to_owned()
        }
        Some(Setting::Addresses) => v.address_pool.clone(),
        None => String::new(),
    }
}

/// The change `text` asks of the row `label`. A value that is not one is refused with what may be typed; the
/// engine checks the rest (a ceiling over the machine's memory, a range that is not private).
///
/// # Errors
/// The sentence to say.
pub fn typed(label: &str, text: &str, kept: &SettingsView) -> Result<Change, String> {
    let text = text.trim();
    let wrong = |what: &str| format!("`{text}` is not {what}: {}", hint(label));
    let configure = |c: Configure| Ok(Change::Configure(Box::new(c)));
    match Setting::of(label) {
        Some(Setting::Memory) => memory_typed(text)
            .map(memory)
            .ok_or_else(|| wrong("a size of memory")),
        Some(Setting::Cpus) => cpus_typed(text)
            .map(|typed| cpus(typed.asked(kept.cpus_host)))
            .ok_or_else(|| wrong("a number of CPUs")),
        Some(Setting::Warm) => crate::machine::warm_typed(text)
            .map(Change::Warm)
            .ok_or_else(|| wrong("a time")),
        Some(Setting::Proxy) => {
            let mut proxy = kept.proxy.clone();
            match text {
                "" => return Err(wrong("a proxy")),
                "system" => proxy.mode = ProxyMode::System,
                "off" | "none" => proxy.mode = ProxyMode::Off,
                url => {
                    proxy.mode = ProxyMode::Manual;
                    proxy.http = Some(url.to_owned());
                    proxy.https = None;
                }
            }
            configure(Configure {
                proxy: Some(proxy),
                ..Configure::default()
            })
        }
        Some(Setting::Mirrors) => configure(Configure {
            mirrors: Some(list_typed(text)),
            ..Configure::default()
        }),
        Some(Setting::Insecure) => configure(Configure {
            insecure: Some(list_typed(text)),
            ..Configure::default()
        }),
        Some(Setting::Addresses) => configure(Configure {
            address_pool: Some(match text {
                "default" | "auto" => String::new(),
                range => range.to_owned(),
            }),
            ..Configure::default()
        }),
        None => Err(format!("{label} is not a setting")),
    }
}

/// The change one step up or down asks (`[` and `]`): a stop of a size's scale, the next warm time; `None` at
/// that end and for a row that is typed.
#[must_use]
pub fn stepped(
    label: &str,
    v: &SettingsView,
    warm_secs: Option<u64>,
    larger: bool,
) -> Option<Change> {
    if Setting::of(label) == Some(Setting::Warm) {
        return crate::machine::warm_step(warm_secs, larger).map(Change::Warm);
    }
    crate::settings_scale::scale(label, v)?.beside(larger)
}

/// What `[` and `]` move the row `label` through, on one line: a size's scale as a bar, the warm times with the
/// one in force in brackets; `None` for a row that is typed.
#[must_use]
pub fn choices(label: &str, v: &SettingsView, warm_secs: Option<u64>) -> Option<Line> {
    if Setting::of(label) == Some(Setting::Warm) {
        return crate::machine::warm_rows(warm_secs).into_iter().next();
    }
    crate::settings_scale::scale(label, v).map(|s| s.bar())
}

/// What an engine that has no settings yet is told to do.
#[must_use]
pub fn too_old(inv: &Invocation) -> (String, String) {
    (
        "this engine is older than its settings".to_owned(),
        format!(
            "{}   (it replaces the engine with this release's)",
            inv.cmd("install")
        ),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use doze_containers_proto::control::Overlap;

    fn mac() -> SettingsView {
        SettingsView {
            memory_auto_mb: 12288,
            memory_host_mb: 16384,
            cpus_host: 8,
            sized: true,
            address_pool: "172.17.0.0/12".into(),
            address_pool_default: "172.17.0.0/12".into(),
            ..SettingsView::default()
        }
    }

    #[test]
    fn a_size_is_typed_with_its_unit() {
        assert_eq!(memory_typed("8g"), Some(8192));
        assert_eq!(memory_typed("8GB"), Some(8192));
        assert_eq!(memory_typed("1.5g"), Some(1536));
        assert_eq!(memory_typed("6144m"), Some(6144));
        assert_eq!(memory_typed("auto"), Some(0));
        for wrong in ["8", "g", "", "-1g", "0g", "1.25g", "8t", "+8g", "8 g"] {
            assert_eq!(memory_typed(wrong), None, "{wrong}");
        }
        assert_eq!(cpus_typed("4"), Some(Cores::Count(4)));
        assert_eq!(cpus_typed("auto"), Some(Cores::Auto));
        assert_eq!(cpus_typed("All"), Some(Cores::All));
        assert_eq!(cpus_typed("0"), None);
        assert_eq!(cpus_typed("four"), None);
        // Every core is asked for by its count; the engine's own choice by 0.
        assert_eq!(typed("CPUs", "all", &mac()), Ok(cpus(8)));
        assert_eq!(typed("CPUs", "auto", &mac()), Ok(cpus(0)));
        assert_eq!(typed_now("CPUs", &mac(), None), "auto");
    }

    #[test]
    fn sizes_read_in_whole_or_tenth_gigabytes() {
        assert_eq!(size(512), "512 MB");
        assert_eq!(size(8192), "8 GB");
        assert_eq!(size(1536), "1.5 GB");
        assert_eq!(size(12288), "12 GB");
    }

    #[test]
    fn the_rows_say_what_is_in_force() {
        let inv = Invocation::DOZE;
        let said = |v: &SettingsView| -> Vec<String> {
            rows(v, Some(1800), &inv)
                .iter()
                .map(|r| format!("{}: {}", r.label, r.value.plain()))
                .collect()
        };
        assert_eq!(
            said(&mac()),
            [
                "Memory: up to 12 GB (sized for this machine)",
                "CPUs: all 8 cores",
                "Stays warm: 30 min",
                "Proxy: the system's (it has none)",
                "Mirrors: none: images come straight from Docker Hub",
                "Insecure: none: every registry needs a certificate that checks out",
                "Addresses: 172.17.0.0/12  the engine's own",
            ]
        );
        let mut v = mac();
        v.memory_mb = Some(8192);
        v.cpus = Some(4);
        v.restart = true;
        v.proxy = Proxy {
            mode: ProxyMode::Manual,
            containers: true,
            ..Proxy::default()
        };
        v.proxy_now = Some("http://proxy:3128".into());
        v.mirrors = vec!["https://m.example.com".into()];
        v.address_pool = "10.210.0.0/16".into();
        v.overlaps = vec![Overlap {
            subnet: "10.210.4.0/24".into(),
            interface: "utun4".into(),
        }];
        let rows = rows(&v, None, &inv);
        let plain: Vec<String> = rows.iter().map(|r| r.value.plain()).collect();
        assert_eq!(
            plain,
            [
                "up to 8 GB",
                "4 of 8 cores",
                "always",
                "http://proxy:3128, given to new containers",
                "https://m.example.com",
                "none: every registry needs a certificate that checks out",
                "10.210.0.0/16",
            ]
        );
        assert!(
            rows.first()
                .unwrap()
                .notes
                .first()
                .unwrap()
                .text
                .ends_with("doze containers sleep")
        );
        let notes = &rows.last().unwrap().notes;
        assert!(notes.first().unwrap().warns);
        assert_eq!(
            notes.first().unwrap().text,
            "Overlaps utun4 (10.210.4.0/24): traffic to one of the two goes astray."
        );
    }

    #[test]
    fn a_row_steps_along_its_scale_and_a_typed_row_does_not() {
        let mut v = mac();
        assert!(
            choices("Memory", &v, None)
                .unwrap()
                .plain()
                .ends_with("12 GB  [auto]")
        );
        assert_eq!(stepped("Memory", &v, None, false), Some(memory(11264)));
        v.memory_mb = Some(4096);
        assert_eq!(stepped("Memory", &v, None, true), Some(memory(5120)));
        v.cpus = Some(4);
        assert_eq!(stepped("CPUs", &v, None, true), Some(cpus(5)));
        assert_eq!(
            stepped("Stays warm", &v, Some(1800), true),
            Some(Change::Warm(Some(3600)))
        );
        assert_eq!(stepped("Proxy", &v, None, true), None);
        assert_eq!(choices("Proxy", &v, None), None);
    }

    #[test]
    fn what_is_typed_into_a_row_is_its_change_or_says_what_may_be() {
        let v = mac();
        assert_eq!(typed("Memory", " 8g ", &v), Ok(memory(8192)));
        assert_eq!(
            typed("Memory", "8", &v),
            Err("`8` is not a size of memory: 8g, 6144m, or auto".to_owned())
        );
        assert_eq!(typed("Stays warm", "always", &v), Ok(Change::Warm(None)));
        let Ok(Change::Configure(c)) = typed("Proxy", "http://p:3128", &v) else {
            panic!("not a change")
        };
        let p = c.proxy.unwrap();
        assert_eq!(
            (p.mode, p.http.as_deref()),
            (ProxyMode::Manual, Some("http://p:3128"))
        );
        let Ok(Change::Configure(c)) = typed("Mirrors", "https://a.test, https://b.test", &v)
        else {
            panic!("not a change")
        };
        assert_eq!(c.mirrors.unwrap(), ["https://a.test", "https://b.test"]);
        let Ok(Change::Configure(c)) = typed("Addresses", "default", &v) else {
            panic!("not a change")
        };
        assert_eq!(c.address_pool.as_deref(), Some(""));
        // An edit starts from what is kept, as it would be typed.
        for row in rows(&v, Some(1800), &Invocation::DOZE) {
            let now = typed_now(row.label, &v, Some(1800));
            assert!(
                typed(row.label, &now, &v).is_ok() || now.is_empty(),
                "{}",
                row.label
            );
        }
        assert_eq!(typed_now("Stays warm", &v, Some(1800)), "30m");
        assert_eq!(typed_now("Memory", &v, None), "auto");
    }

    #[test]
    fn a_linux_host_has_no_sizes() {
        let mut v = mac();
        v.sized = false;
        assert_eq!(
            memory_word(&v),
            "this machine's own (containers run on it directly)"
        );
        assert_eq!(cpus_word(&v), "this machine's own");
    }
}
