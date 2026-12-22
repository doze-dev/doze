//! `settings`: the engine's settings, said whole or changed one at a time (`engine.settings`,
//! `engine.configure`). The engine keeps and checks them; a change wakes nothing and stops nothing.

use super::Run;
use crate::args::{ProxyArgs, Setting, SettingsArgs};
use crate::out::{Done, Outcome, Render, doc, object};
use crate::paint::Paint;
use crate::place::{Conn, Place};
use doze_containers_client::ErrorCode;
use doze_containers_client::control::{Answer, Configure, Op, Proxy, ProxyMode, SettingsView};
use doze_containers_view::problem::{self, Problem, codes};
use doze_containers_view::settings::{self, Row};
use doze_containers_view::{Invocation, Line};
use serde_json::{Value, json};

/// The settings as printed: every row, or the one that changed behind a tick.
struct Said {
    view: SettingsView,
    warm_secs: Option<u64>,
    /// The label of the row that changed.
    changed: Option<&'static str>,
    inv: Invocation,
}

impl Said {
    fn rows(&self) -> Vec<Row> {
        settings::rows(&self.view, self.warm_secs, &self.inv)
    }
}

/// A row's notes, each under the value's column.
fn notes(row: &Row, indent: usize, p: Paint) -> String {
    row.notes
        .iter()
        .map(|n| {
            let mark = if n.warns { p.warn("!") } else { p.dim("·") };
            format!("{:indent$}{mark} {}\n", "", n.text)
        })
        .collect()
}

impl Render for Said {
    fn human(&self, p: Paint) -> String {
        let rows = self.rows();
        if let Some(label) = self.changed {
            return rows
                .iter()
                .filter(|r| r.label == label)
                .map(|r| {
                    let first = Line::new()
                        .good("✓")
                        .text(format!("  {}: ", r.label))
                        .then(r.value.clone());
                    format!("{}\n{}", p.line(&first), notes(r, 3, p))
                })
                .collect();
        }
        let mut out = String::new();
        for r in &rows {
            out.push_str(&format!("  {:<12}{}\n", p.dim(r.label), p.line(&r.value)));
            out.push_str(&notes(r, 14, p));
        }
        out
    }
    fn notes(&self, p: Paint) -> String {
        if self.changed.is_some() {
            return String::new();
        }
        let change = self.inv.cmd("settings memory 8g");
        let all = self.inv.cmd("settings --help");
        format!(
            "\n  {} {}   {} {}\n",
            p.dim("change one:"),
            p.cmd(&change),
            p.dim("all of them:"),
            p.cmd(&all)
        )
    }
    fn doc(&self) -> Value {
        let v = &self.view;
        let overlaps: Vec<Value> = v
            .overlaps
            .iter()
            .map(|o| json!({"subnet": o.subnet, "interface": o.interface}))
            .collect();
        doc(
            "EngineSettings",
            object(json!({
                "memoryMb": v.memory_mb,
                "memoryAutoMb": v.memory_auto_mb,
                "memoryNowMb": v.memory_now_mb,
                "memoryHostMb": v.memory_host_mb,
                "cpus": v.cpus,
                "cpusAuto": v.cpus_auto,
                "cpusHost": v.cpus_host,
                "cpusNow": v.cpus_now,
                "waitsForSleep": v.restart,
                "warmSecs": self.warm_secs,
                "proxy": object(json!({
                    "mode": mode_word(v.proxy.mode),
                    "http": v.proxy.http,
                    "https": v.proxy.https,
                    "noProxy": v.proxy.no_proxy,
                    "containers": v.proxy.containers,
                    "inForce": v.proxy_now,
                })),
                "mirrors": v.mirrors,
                "insecure": v.insecure,
                "addressPool": v.address_pool,
                "addressPoolDefault": v.address_pool_default,
                "overlaps": overlaps,
            })),
        )
    }
}

fn mode_word(mode: ProxyMode) -> &'static str {
    match mode {
        ProxyMode::System => "system",
        ProxyMode::Manual => "manual",
        ProxyMode::Off => "off",
    }
}

pub(crate) fn run(x: &mut Run<'_, '_>, s: &SettingsArgs) -> Outcome {
    if let Some(Setting::Warm(w)) = &s.what {
        return super::warm::run(x, w.time.as_deref());
    }
    // Read before the connection: a mistyped value never reaches the engine.
    let typed = s.what.as_ref().map(|what| typed(x, what)).transpose()?;
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let now = view(x, &mut conn, Op::EngineSettings)?;
    let (view, changed) = match typed {
        Some((label, change)) => {
            let change = change.onto(&now);
            let op = Op::EngineConfigure(Box::new(change));
            (self::view(x, &mut conn, op)?, Some(label))
        }
        None => (now, None),
    };
    let warm_secs = conn.status()?.warm_secs;
    Ok(Done::ok(Said {
        view,
        warm_secs,
        changed,
        inv: *x.inv,
    }))
}

/// The settings an op answers; an engine that does not know the op is told how to get one that does.
fn view(x: &Run<'_, '_>, conn: &mut Conn, op: Op) -> Result<SettingsView, Problem> {
    let asked = matches!(op, Op::EngineSettings);
    match conn.try_call(op) {
        Ok(Answer::Settings(v)) => Ok(*v),
        Ok(_) => Err(problem::unexpected("engine.settings")),
        Err(f) if asked && f.code == ErrorCode::Invalid => {
            let (what, fix) = settings::too_old(x.inv);
            Err(Problem::new(codes::ENGINE_REFUSED, what).fix(fix))
        }
        Err(f) => Err(problem::fault(&f)),
    }
}

/// What was typed, before the kept settings are known.
enum Change {
    /// Ready to send.
    Whole(Configure),
    /// A CPU count: every core is as many as the machine turns out to have.
    Cpus(settings::Cores),
    /// The proxy's flags, laid over the kept proxy.
    Proxy(ProxyArgs),
}

impl Change {
    fn onto(self, now: &SettingsView) -> Configure {
        match self {
            Change::Whole(c) => c,
            Change::Cpus(typed) => Configure {
                cpus: Some(typed.asked(now.cpus_host)),
                ..Configure::default()
            },
            Change::Proxy(a) => Configure {
                proxy: Some(proxy(&a, &now.proxy)),
                ..Configure::default()
            },
        }
    }
}

/// The kept proxy with what was typed laid over it: a URL makes it manual, `system` and `off` say the mode, and
/// each flag changes its own field.
fn proxy(a: &ProxyArgs, kept: &Proxy) -> Proxy {
    let mut p = kept.clone();
    match a.proxy.as_deref() {
        Some("system") => p.mode = ProxyMode::System,
        Some("off" | "none") => p.mode = ProxyMode::Off,
        Some(url) => {
            p.mode = ProxyMode::Manual;
            p.http = Some(url.to_owned());
            p.https = None;
        }
        None => {}
    }
    if let Some(url) = &a.https {
        p.https = Some(url.clone());
    }
    if let Some(list) = &a.bypass {
        p.no_proxy = split(std::slice::from_ref(list));
    }
    if let Some(on) = a.containers {
        p.containers = on;
    }
    p
}

/// The words of a list as one typed line.
fn split(typed: &[String]) -> Vec<String> {
    settings::list_typed(&typed.join(" "))
}

fn typed(x: &Run<'_, '_>, what: &Setting) -> Result<(&'static str, Change), Problem> {
    let wrong = |what: String, fix: &str| {
        Problem::new(codes::USAGE, what).fix(x.inv.cmd(&format!("settings {fix}")))
    };
    let whole = |label, c| Ok((label, Change::Whole(c)));
    match what {
        Setting::Memory { size } => {
            let mb = settings::memory_typed(size).ok_or_else(|| {
                wrong(
                    format!("`{size}` is not a size of memory"),
                    "memory 8g   (or 6144m, auto)",
                )
            })?;
            whole(
                settings::Setting::Memory.label(),
                Configure {
                    memory_mb: Some(mb),
                    ..Configure::default()
                },
            )
        }
        Setting::Cpus { count } => {
            let typed = settings::cpus_typed(count).ok_or_else(|| {
                wrong(
                    format!("`{count}` is not a number of CPUs"),
                    "cpus 4   (or auto, all)",
                )
            })?;
            Ok((settings::Setting::Cpus.label(), Change::Cpus(typed)))
        }
        Setting::Proxy(a) => Ok((settings::Setting::Proxy.label(), Change::Proxy(a.clone()))),
        Setting::Mirrors { urls } => whole(
            settings::Setting::Mirrors.label(),
            Configure {
                mirrors: Some(split(urls)),
                ..Configure::default()
            },
        ),
        Setting::Insecure { hosts } => whole(
            settings::Setting::Insecure.label(),
            Configure {
                insecure: Some(split(hosts)),
                ..Configure::default()
            },
        ),
        Setting::Addresses { range } => {
            let range = match range.as_str() {
                "default" | "auto" => String::new(),
                r => r.to_owned(),
            };
            whole(
                settings::Setting::Addresses.label(),
                Configure {
                    address_pool: Some(range),
                    ..Configure::default()
                },
            )
        }
        Setting::Warm(_) => Err(problem::unexpected("settings warm")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(proxy: Option<&str>) -> ProxyArgs {
        ProxyArgs {
            proxy: proxy.map(str::to_owned),
            https: None,
            bypass: None,
            containers: None,
        }
    }

    #[test]
    fn a_proxy_flag_changes_only_its_own_field() {
        let kept = Proxy {
            mode: ProxyMode::Manual,
            http: Some("http://old:3128".into()),
            https: Some("http://olds:3128".into()),
            no_proxy: vec![".corp".into()],
            containers: true,
        };
        let mut a = args(None);
        a.bypass = Some("localhost, .test".into());
        let p = proxy(&a, &kept);
        assert_eq!(p.no_proxy, ["localhost", ".test"]);
        assert_eq!(
            (p.mode, p.http.as_deref()),
            (ProxyMode::Manual, Some("http://old:3128"))
        );
        // A new address is the proxy for both, until --https says otherwise.
        let p = proxy(&args(Some("http://new:8080")), &kept);
        assert_eq!(
            (p.http.as_deref(), p.https),
            (Some("http://new:8080"), None)
        );
        assert!(p.containers);
        let p = proxy(&args(Some("off")), &kept);
        assert_eq!(
            (p.mode, p.http.as_deref()),
            (ProxyMode::Off, Some("http://old:3128"))
        );
        assert_eq!(proxy(&args(Some("system")), &kept).mode, ProxyMode::System);
    }

    #[test]
    fn a_list_is_typed_with_spaces_or_commas_and_none_empties_it() {
        let typed = [
            "https://a.test,https://b.test".to_owned(),
            "https://c.test".to_owned(),
        ];
        assert_eq!(
            split(&typed),
            ["https://a.test", "https://b.test", "https://c.test"]
        );
        assert_eq!(split(&["none".to_owned()]), Vec::<String>::new());
    }
}
