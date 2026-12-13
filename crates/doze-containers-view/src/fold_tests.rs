#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use super::*;
use crate::container::tests::container;
use doze_containers_proto::control::{ContainerPhase, ImageGone};
use serde_json::json;

#[derive(Default)]
struct Kept {
    engine: Option<EngineView>,
    containers: Vec<ContainerView>,
    images: Vec<ImageView>,
    volumes: Vec<VolumeView>,
    disk: Option<DiskView>,
    reclaimable: Option<DiskReclaimView>,
    notices: Vec<NeedsYouView>,
}

impl Kept {
    fn apply(&mut self, kind: &EventKind) -> bool {
        Fold {
            engine: &mut self.engine,
            containers: &mut self.containers,
            images: &mut self.images,
            volumes: &mut self.volumes,
            disk: &mut self.disk,
            reclaimable: &mut self.reclaimable,
            notices: Some(&mut self.notices),
        }
        .apply(kind)
    }
}

fn image(n: u8, used_by: &[&str]) -> ImageView {
    serde_json::from_value(json!({
        "digest": format!("sha256:{}", format!("{n:02x}").repeat(32)),
        "references": [format!("img{n}:1")],
        "platform": {"os": "linux", "architecture": "arm64"},
        "unique_bytes": 10, "shared_bytes": 0, "pulled_ms": 1,
        "used_by": used_by,
    }))
    .unwrap()
}

fn volume(name: &str, used_by: &[&str]) -> VolumeView {
    VolumeView {
        name: name.into(),
        bytes: 5,
        used_by: used_by.iter().map(|s| (*s).to_owned()).collect(),
        anonymous: false,
        labels: std::collections::BTreeMap::new(),
    }
}

fn disk(images: usize) -> EventKind {
    EventKind::Disk {
        disk: DiskView::default(),
        reclaimable: DiskReclaimView {
            dry_run: true,
            images: (0..images)
                .map(|n| ImageGone {
                    digest: image(u8::try_from(n).unwrap(), &[]).digest,
                    references: Vec::new(),
                    bytes: 10,
                })
                .collect(),
            volumes: Vec::new(),
            bytes: 10 * images as u64,
        },
    }
}

/// Every event kind, applied to what was kept before it: what is kept after, and whether it said it changed.
/// Applying the same event twice changes nothing the second time (a replay from `seq` is harmless).
#[test]
fn each_event_kind_folds_once_and_a_replay_changes_nothing() {
    let web = container("web", ContainerPhase::Running);
    let steps: Vec<(EventKind, &str)> = vec![
        (EventKind::Container(Box::new(web.clone())), "containers 1"),
        (EventKind::Image(image(1, &[])), "images 1"),
        (EventKind::Image(image(1, &["w"])), "images 1"),
        (EventKind::Image(image(2, &[])), "images 2"),
        (EventKind::Volume(volume("data", &[])), "volumes 1"),
        (disk(1), "reclaim 1"),
        (
            EventKind::ImageRemoved {
                digest: image(2, &[]).digest,
            },
            "images 1",
        ),
        (
            EventKind::VolumeRemoved {
                name: "data".into(),
            },
            "volumes 0",
        ),
        (disk(0), "reclaim 0"),
        (
            EventKind::ContainerRemoved { id: web.id.clone() },
            "containers 0",
        ),
    ];
    let mut k = Kept::default();
    for (event, want) in &steps {
        assert!(k.apply(event), "{want}: the first time it changes");
        assert!(!k.apply(event), "{want}: a replay changes nothing");
        let (what, n) = want.split_once(' ').unwrap();
        let n: usize = n.parse().unwrap();
        let had = match what {
            "containers" => k.containers.len(),
            "images" => k.images.len(),
            "volumes" => k.volumes.len(),
            "reclaim" => k.reclaimable.as_ref().unwrap().images.len(),
            _ => unreachable!(),
        };
        assert_eq!(had, n, "{want}");
    }
    assert_eq!(k.images[0].used_by.as_deref(), Some(&["w".to_owned()][..]));
    for quiet in [
        EventKind::Unknown,
        EventKind::ExecExited {
            stream: doze_containers_proto::StreamTicket("t".into()),
            exit_code: 0,
        },
    ] {
        assert!(!k.apply(&quiet));
    }
}

#[test]
fn a_notice_is_kept_where_the_surface_keeps_them() {
    let notice: NeedsYouView = serde_json::from_value(json!({
        "code": "conflict", "message": "port 80 is taken", "kind": "port-taken", "subject": "web"
    }))
    .unwrap();
    let mut k = Kept::default();
    assert!(k.apply(&EventKind::NeedsYou(notice.clone())));
    assert_eq!(k.notices.len(), 1);
    // On the engine's view, for a surface that keeps them there: nothing without a view.
    let (mut engine, mut rest) = (None, Kept::default());
    let mut fold = |engine: &mut Option<EngineView>, kind: &EventKind| {
        Fold {
            engine,
            containers: &mut rest.containers,
            images: &mut rest.images,
            volumes: &mut rest.volumes,
            disk: &mut rest.disk,
            reclaimable: &mut rest.reclaimable,
            notices: None,
        }
        .apply(kind)
    };
    assert!(!fold(&mut engine, &EventKind::NeedsYou(notice.clone())));
    let view: EngineView =
        serde_json::from_value(json!({"vm": "asleep", "running": 0, "version": "1"})).unwrap();
    assert!(fold(&mut engine, &EventKind::Engine(view)));
    assert!(fold(&mut engine, &EventKind::NeedsYou(notice)));
    assert_eq!(engine.unwrap().needs_you.len(), 1);
}

#[test]
fn a_clean_up_without_volumes_is_the_dry_runs_images_alone() {
    let mut all = match disk(2) {
        EventKind::Disk { reclaimable, .. } => reclaimable,
        _ => unreachable!(),
    };
    all.volumes
        .push(doze_containers_proto::control::VolumeGone {
            name: "data".into(),
            bytes: 7,
            last_used_ms: None,
        });
    all.bytes += 7;
    let images = images_only(&all);
    assert_eq!(
        (images.images.len(), images.volumes.len(), images.bytes),
        (2, 0, 20)
    );
}
