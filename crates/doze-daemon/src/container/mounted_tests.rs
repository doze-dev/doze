//! What a block mounts, there or not.
#![allow(clippy::unwrap_used)]

use super::*;
use doze_config::model::{Config, Container, Instance, Mount as Block, Spec};

fn want(source: &Path, create: bool) -> Want {
    let c = Container {
        image: "jaeger:2".into(),
        mounts: vec![Block {
            source: source.to_string_lossy().into_owned(),
            path: "/etc/jaeger.yml".into(),
            create,
            ..Block::default()
        }],
        ..Container::default()
    };
    let i = Instance {
        name: "jaeger".into(),
        spec: Spec::Container(Box::new(c.clone())),
        ..Instance::default()
    };
    Want::new(&Config::default(), &i, &c)
}

fn folder(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("dzmo-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_missing_file_is_said_and_no_folder_is_made_in_its_place() {
    let dir = folder("file");
    let file = dir.join("jaeger.yml");
    let why = there(&want(&file, false)).unwrap_err();
    for said in [
        "jaeger.yml is not there",
        "jaeger mounts it at /etc/jaeger.yml",
        "`doze up jaeger`",
        "`create = true`",
    ] {
        assert!(why.contains(said), "{why}");
    }
    assert!(!file.exists());
    std::fs::write(&file, "").unwrap();
    there(&want(&file, false)).unwrap();
    there(&want(Path::new("/nowhere/docker.sock"), false)).unwrap();
}

#[test]
fn a_folder_the_block_says_to_make_is_made() {
    let dir = folder("made");
    let data = dir.join("data/inner");
    there(&want(&data, true)).unwrap();
    assert!(data.is_dir());
    std::fs::write(data.join("kept"), "").unwrap();
    there(&want(&data, true)).unwrap();
    assert!(data.join("kept").exists());
}

#[test]
fn a_mount_that_changed_says_how_the_container_is_made_again() {
    let said = "starting market-jaeger: what is bound is a file and the container has a folder there; make the container again if that changed";
    let how = how_again(said.into(), "market-jaeger");
    assert!(how.contains("`doze containers rm market-jaeger`"), "{how}");
    assert_eq!(how_again("no memory".into(), "x"), "no memory");
}
