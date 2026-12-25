//! What works with a stock docker CLI (storyboard docker-01): three honest columns, from the engine's own status
//! notes (doze-containers' `docs/port/containers/STATUS.md`) and what was and was not checked there. The same rows
//! are said by `doctor --docker` and written in `docs/containers/docker.md`; a test holds the two together.
//! "Not checked" means served, and nobody has yet compared it with a real client.

use crate::text::Line;
use doze_display::Tone;

/// How far a row is known to work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Checked with the real client.
    Works,
    /// Served; not compared with a real client yet.
    NotChecked,
    /// Refused in words, in the one shape every refusal has.
    Refused,
}

impl Mark {
    /// `● works`, `◐ not checked`, `✗ refused`.
    #[must_use]
    pub fn said(self) -> &'static str {
        match self {
            Mark::Works => "● works",
            Mark::NotChecked => "◐ not checked",
            Mark::Refused => "✗ refused",
        }
    }

    fn tone(self) -> Tone {
        match self {
            Mark::Works => Tone::Good,
            Mark::NotChecked => Tone::Warn,
            Mark::Refused => Tone::Bad,
        }
    }
}

/// One row: what, how far it works, and what was checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// The commands or the feature.
    pub what: &'static str,
    /// How far it works.
    pub mark: Mark,
    /// What was checked, or why it is refused.
    pub note: &'static str,
}

const fn row(what: &'static str, mark: Mark, note: &'static str) -> Row {
    Row { what, mark, note }
}

/// The matrix, as of the engine's status notes of 9 December 2026.
pub const ROWS: [Row; 19] = [
    row(
        "docker run, start, stop, restart, kill, rm, rename",
        Mark::Works,
        "checked with the real docker CLI",
    ),
    row(
        "docker exec, attach, logs, top, stats, wait",
        Mark::Works,
        "checked; stats not compared byte for byte",
    ),
    row(
        "docker pull, images, tag, rmi, save, load, history",
        Mark::Works,
        "pulls checked from Docker Hub, ghcr, quay, gcr, mcr, public.ecr.aws",
    ),
    row(
        "docker build, with BuildKit and with the classic builder",
        Mark::Works,
        "21 of 21 checks on a Mac, 19 of 19 on Linux, with buildx and Compose build",
    ),
    row(
        "docker buildx with the docker-container driver",
        Mark::Works,
        "checked",
    ),
    row(
        "docker compose up --wait, down -v, build, watch",
        Mark::Works,
        "checked with Compose 5.4; watch 17 of 17, as Docker",
    ),
    row(
        "docker login, private registries, docker push",
        Mark::Works,
        "checked against a registry with a login, under TLS; no real account at a public registry tried",
    ),
    row(
        "docker cp, both ways",
        Mark::Works,
        "30 of 30 cases as Docker's, 100 MiB each way",
    ),
    row(
        "Networks: bridge, user bridges, host, none, container:",
        Mark::Works,
        "names resolve between containers; host.docker.internal is the Mac",
    ),
    row(
        "Volumes: named and unnamed, with copy-up",
        Mark::Works,
        "checked",
    ),
    row(
        "-v /a/folder/on/the/Mac:/in/the/container",
        Mark::Works,
        "81 of 81 checks; mount propagation is not carried",
    ),
    row(
        "Published ports: TCP and UDP, IPv4 and IPv6, on localhost",
        Mark::Works,
        "25 of 25 checks, a sleeping container woken by its first datagram",
    ),
    row(
        "Testcontainers with Ryuk",
        Mark::Works,
        "Testcontainers for Go: 7 of 7 on a Mac and on Linux",
    ),
    row(
        "docker pause, commit, export, update, events, system df",
        Mark::NotChecked,
        "served; not each checked against a real client",
    ),
    row(
        "Network drivers other than bridge (overlay, macvlan)",
        Mark::Refused,
        "only bridge networks are built",
    ),
    row(
        "Custom seccomp profiles, host devices",
        Mark::Refused,
        "refused",
    ),
    row(
        "Registries on plain HTTP, or with a certificate that does not check out",
        Mark::Works,
        "once named: `settings insecure host:port`; localhost needs no naming",
    ),
    row(
        "certs.d, client certificates for a registry",
        Mark::Refused,
        "a private CA goes in this machine's trust store instead",
    ),
    row(
        "Swarm, services, secrets, configs, plugins, image search",
        Mark::Refused,
        "not served: refused in words",
    ),
];

/// The first line said above the rows.
pub const TITLE: &str = "What works with a stock docker CLI (Docker Engine API 1.54)";

/// The rows as `doctor --docker` says them: the mark, the commands, what was checked, in columns.
#[must_use]
pub fn lines() -> Vec<Line> {
    let what = ROWS
        .iter()
        .map(|r| r.what.chars().count())
        .max()
        .unwrap_or(0);
    let mut out = vec![Line::of(TITLE), Line::new()];
    out.extend(ROWS.iter().map(|r| {
        Line::new()
            .span(r.mark.tone(), format!("{:<15}", r.mark.said()))
            .text(format!("{:<what$}   ", r.what))
            .dim(r.note)
    }));
    out
}

/// The same rows as a Markdown table, as `docs/containers/docker.md` holds them.
#[must_use]
pub fn markdown() -> String {
    let mut out = String::from("| What | Works | Checked |\n|---|---|---|\n");
    for r in &ROWS {
        out.push_str(&format!(
            "| {} | {} | {} |\n",
            r.what,
            r.mark.said(),
            r.note
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
    use super::*;

    /// Board docker-01 (audit 2026-12-09: `doctor --docker` and the docs' matrix did not exist).
    #[test]
    fn the_matrix_says_each_row_in_three_columns() {
        let said: Vec<String> = lines().iter().map(Line::plain).collect();
        assert_eq!(said[0], TITLE);
        assert!(
            said[2]
                .starts_with("● works        docker run, start, stop, restart, kill, rm, rename  ")
        );
        assert!(said[2].ends_with("   checked with the real docker CLI"));
        // The notes start in one column.
        let at = |l: &str, note: &str| l.find(note).unwrap();
        assert_eq!(at(&said[2], "checked with"), at(&said[6], "checked"));
        assert!(
            said.iter()
                .any(|l| l.starts_with("✗ refused      Swarm, services"))
        );
        assert_eq!(said.len(), ROWS.len() + 2);
    }

    /// The docs' table is these rows: a change to one is a change to the other.
    #[test]
    fn the_docs_hold_the_same_rows() {
        let docs = include_str!("../../../docs/containers/docker.md");
        assert!(
            docs.contains(&markdown()),
            "docs/containers/docker.md differs from the matrix; put this table in it:\n{}",
            markdown()
        );
    }
}
