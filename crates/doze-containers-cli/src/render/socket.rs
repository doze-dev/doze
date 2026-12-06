//! Docker's side as documents: the `docker` part of `Engine`, and the kinds `DockerEnv`, `DockerContext`,
//! `DefaultSocket` and `EngineInstall`.

use crate::out::{Render, doc, object};
use crate::paint::Paint;
use doze_containers_view::Line;
use doze_containers_view::docker::Docker;
use serde_json::{Value, json};

/// What `status` says about Docker, as its document.
pub(crate) fn docker_doc(d: &Docker) -> Value {
    let s = &d.default_socket;
    object(json!({
        "host": d.host,
        "context": d.context.word(),
        "defaultSocket": object(json!({
            "path": s.path,
            "holder": s.holder.word(),
            "target": s.target,
            "live": s.live,
        })),
        "cli": d.cli,
        "installCli": d.install_cli,
    }))
}

/// `env` / `shell-init`: lines to print, and the document.
pub(crate) struct Env {
    pub host: String,
    /// What stdout carries: `DOCKER_HOST=…` lines, the address alone, or a shell's lines.
    pub text: String,
    /// Said on stderr in table mode (no docker on the PATH).
    pub note: Option<String>,
}

impl Render for Env {
    fn human(&self, _p: Paint) -> String {
        self.text.clone()
    }
    fn notes(&self, p: Paint) -> String {
        self.note
            .as_ref()
            .map(|n| format!("{} {n}\n", p.warn("!")))
            .unwrap_or_default()
    }
    fn doc(&self) -> Value {
        doc(
            "DockerEnv",
            json!({"dockerHost": self.host, "unset": ["DOCKER_CONTEXT"]}),
        )
    }
}

/// What `context`, `default`, `install` and `uninstall` did (or with `--dry-run` would do).
pub(crate) struct Changed {
    pub kind: &'static str,
    /// The lines a person reads.
    pub said: Vec<Line>,
    /// The script or file, with `--dry-run`, under the first line.
    pub shown: Option<String>,
    pub fields: Value,
}

impl Changed {
    /// One line behind a tick.
    pub(crate) fn ticked(kind: &'static str, said: String, fields: Value) -> Changed {
        Changed {
            kind,
            said: vec![Line::new().good("✓").text(format!("  {said}"))],
            shown: None,
            fields,
        }
    }

    /// One line, and under it what would be run or written.
    pub(crate) fn showing(
        kind: &'static str,
        said: String,
        shown: String,
        fields: Value,
    ) -> Changed {
        Changed {
            kind,
            said: vec![Line::of(said)],
            shown: Some(shown),
            fields,
        }
    }
}

impl Render for Changed {
    fn human(&self, p: Paint) -> String {
        let mut out = p.block(&self.said);
        for l in self.shown.iter().flat_map(|s| s.lines()) {
            out.push_str(&format!("    {l}\n"));
        }
        out
    }
    fn doc(&self) -> Value {
        doc(self.kind, self.fields.clone())
    }
}
