//! A Compose project as its screen's tests see it: shop's three labelled as Compose labels them, the file they
//! name, and what each has written.

use super::{Run, awake, containers, id, stats};
use doze_containers_client::control::ContainerView;
use doze_containers_tui::{Cmd, Msg};
use doze_containers_view::container::GroupKind;

pub(crate) const FILE: &str = "/Users/you/code/shop/compose.yaml";

pub(crate) const COMPOSE: &str = "name: shop
services:
  web:
    image: node:22-alpine
    ports: [3000:3000]
    depends_on: [api]
  api:
    image: acme/api:1
    ports: [8081:8080]
    depends_on: [db]
  db:
    image: postgres:17
    ports: [5432:5432]
    volumes: [data:/var/lib/postgresql/data]
volumes:
  data: {}
";

/// A member of the Compose project `project`, as Compose labels one.
pub(crate) fn member(
    mut c: ContainerView,
    project: &str,
    service: &str,
    file: Option<&str>,
) -> ContainerView {
    let labels = &mut c.request.labels;
    labels.insert("com.docker.compose.project".into(), project.into());
    labels.insert("com.docker.compose.service".into(), service.into());
    if let Some(file) = file {
        let dir = file.rsplit_once('/').map_or("", |(dir, _)| dir);
        labels.insert(
            "com.docker.compose.project.config_files".into(),
            file.into(),
        );
        labels.insert("com.docker.compose.project.working_dir".into(), dir.into());
    }
    c
}

/// Board tui-01's five, the three of shop labelled as Compose labels them.
pub(crate) fn shop() -> Vec<ContainerView> {
    let label = |c: ContainerView| match c.name.as_str() {
        "shop-web-1" => member(c, "shop", "web", Some(FILE)),
        "shop-api-1" => member(c, "shop", "api", Some(FILE)),
        "shop-db-1" => member(c, "shop", "db", Some(FILE)),
        _ => c,
    };
    containers().into_iter().map(label).collect()
}

pub(crate) fn kind() -> GroupKind {
    GroupKind::Compose("shop".into())
}

pub(crate) fn lines(run: &mut Run, name: &str, lines: &[&str]) {
    let lines = lines.iter().map(|l| (*l).to_owned()).collect();
    run.send(Msg::LogLines {
        skipped: 0,
        id: id(name),
        lines,
    });
}

/// What each of shop's three has written, as the engine sends it: not in the order of time across them.
pub(crate) fn chatter(run: &mut Run) {
    lines(
        run,
        "shop-web-1",
        &[
            "2026-12-06T16:58:01.120Z ready on http://0.0.0.0:3000",
            "2026-12-06T16:59:40.007Z GET /cart 200 12ms",
        ],
    );
    lines(
        run,
        "shop-db-1",
        &["2026-12-06T14:55:00.000Z database system is ready to accept connections"],
    );
    lines(
        run,
        "shop-api-1",
        &[
            "2026-12-06T16:58:00.900Z listening on :8080",
            "2026-12-06T16:59:40.003Z GET /v1/cart 200 4ms",
            "2026-12-06T16:59:41.500Z WARN slow query 812ms",
        ],
    );
}

/// The screen of shop, its file read and its logs arrived.
pub(crate) fn shop_opened() -> Run {
    let mut run = Run::opened(awake(), shop());
    run.send(Msg::Stats(stats()));
    run.keys("k\n");
    let path = FILE.to_owned();
    run.send(Msg::FileRead {
        path,
        answer: Ok(COMPOSE.into()),
    });
    chatter(&mut run);
    run
}

pub(crate) fn each(run: &Run) -> Vec<Cmd> {
    let found = run.asked.iter().rev().find_map(|c| match c {
        Cmd::Each(cmds) | Cmd::Together(cmds) => Some(cmds.clone()),
        _ => None,
    });
    found.unwrap_or_default()
}
