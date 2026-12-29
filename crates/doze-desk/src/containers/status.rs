//! The status line at the foot of every page: what the app itself costs, the
//! containers engine's state, how many containers run, and where `docker` points. Calm when docker reaches Doze;
//! amber, with the reason and one thing to do, when it does not.
//!
//! The app's own figures are read by the caller (`doze_os::usage`) at the line's refresh and never faster; the
//! Docker facts are read off the UI thread (`tools::read_pointing`), rarely: they change when a person changes
//! them. Nothing here wakes the engine.

use doze_containers_view::docker::{Docker, Holder, Pointed};
use doze_containers_view::machine;
use doze_display as words;

use super::home::dot;
use super::state::{EngineState, Reach};

/// What the app costs now.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Own {
    /// Its memory footprint, when the system says.
    pub bytes: Option<u64>,
    /// Its CPU since the last reading, in percent of one core; nothing on the first reading.
    pub cpu: Option<f64>,
}

/// The one thing the amber part offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fix {
    /// The Engine page, whose Docker card points docker here (the shell line, the default socket).
    PointHere,
}

impl Fix {
    /// Its label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Fix::PointHere => "Show how",
        }
    }
}

/// Where docker points, said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerSaid {
    /// It reaches Doze: drawn calm. Otherwise amber.
    pub calm: bool,
    /// `docker → Doze`, `docker points at Colima`.
    pub text: String,
    /// What to do, when amber.
    pub fix: Option<Fix>,
}

/// The line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatusLine {
    /// `Doze 142 MB · 0.3% CPU`.
    pub own: String,
    /// The engine's dot (`g`, `z`, `b`, `r`) and words (`engine awake 41m`); nothing before it was looked for.
    pub engine: Option<(&'static str, String)>,
    /// `3 awake · 1 asleep`, in the Containers tab's words; nothing when the engine holds no container.
    pub running: String,
    /// Where docker points; nothing when no engine answers (there is nothing to point at) or before it was read.
    pub docker: Option<DockerSaid>,
}

/// A share of a core as the line writes it: `0.3%` under ten, `14%` above.
fn cpu(p: f64) -> String {
    let p = if p.is_finite() { p.max(0.0) } else { 0.0 };
    if p < 10.0 {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

fn own(o: Own) -> String {
    let mut parts = vec!["Doze".to_owned()];
    if let Some(b) = o.bytes {
        parts.push(words::mb(i64::try_from(b).unwrap_or(i64::MAX)));
    }
    let mut out = parts.join(" ");
    if let Some(p) = o.cpu {
        out.push_str(&format!(" · {} CPU", cpu(p)));
    }
    out
}

fn engine(e: &EngineState, now_ms: u64) -> Option<(&'static str, String)> {
    if let Some(v) = &e.engine {
        let said = machine::pill(v, now_ms);
        let words = format!("engine {}", said.text);
        return Some(match (e.reach, e.silence(now_ms)) {
            (_, Some(silent)) => ("y", format!("engine {silent}")),
            (Reach::Lost, None) => (dot(said.mark.tone), format!("{words} · does not answer")),
            _ => (dot(said.mark.tone), words),
        });
    }
    match e.reach {
        Reach::NoEngine | Reach::Stopped | Reach::Lost => {
            Some(("z", "no containers engine running".to_owned()))
        }
        Reach::Unknown | Reach::Connected => None,
    }
}

fn running(e: &EngineState) -> String {
    super::vitals::counts(e)
}

/// Whether docker's side is worth the line at all: Doze runs containers itself (`doze containers run`), so a docker
/// CLI that is missing, or here and pointed nowhere, is nothing to warn about.
#[must_use]
pub fn docker_matters(d: &Docker) -> bool {
    d.cli.is_some()
        && (d.pointed() != Pointed::No
            || !matches!(d.default_socket.holder, Holder::None | Holder::Doze))
}

/// Where docker points, in the line's words.
#[must_use]
pub fn docker(d: &Docker) -> DockerSaid {
    let calm = |text: &str| DockerSaid {
        calm: true,
        text: text.to_owned(),
        fix: None,
    };
    let amber = |text: String| DockerSaid {
        calm: false,
        text,
        fix: Some(Fix::PointHere),
    };
    if d.cli.is_none() {
        return calm("none needed: doze containers run works without docker");
    }
    match d.pointed() {
        Pointed::Shell | Pointed::Context | Pointed::DefaultSocket => calm("docker → Doze"),
        Pointed::No => match d.default_socket.holder {
            Holder::None | Holder::Doze => DockerSaid {
                fix: Some(Fix::PointHere),
                ..calm("docker is not pointed here; none is needed")
            },
            h => amber(format!("docker points at {}", h.name())),
        },
    }
}

/// The line, as of `now_ms`.
#[must_use]
pub fn line(o: Own, e: &EngineState, d: Option<&Docker>, now_ms: u64) -> StatusLine {
    let answers = e.engine.is_some();
    StatusLine {
        own: own(o),
        engine: engine(e, now_ms),
        // Of one that hangs that is not known now, and the engine's words say so.
        running: if e.is_last_word() {
            String::new()
        } else {
            running(e)
        },
        docker: d.filter(|d| answers && docker_matters(d)).map(docker),
    }
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
