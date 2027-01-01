#![allow(clippy::unwrap_used)]
use super::*;

enum E<'a> {
    Dir(&'a str),
    File(&'a str, &'a str),
    Link(&'a str, &'a str),
}
use E::{Dir, File, Link};

fn tar_of(all: &[E<'_>]) -> Vec<u8> {
    let mut out = tar::Builder::new(Vec::new());
    for e in all {
        let mut h = tar::Header::new_gnu();
        h.set_mode(0o700);
        match e {
            Dir(at) => {
                h.set_entry_type(tar::EntryType::Directory);
                h.set_size(0);
                out.append_data(&mut h, at, io::empty()).unwrap();
            }
            File(at, text) => {
                h.set_size(text.len() as u64);
                out.append_data(&mut h, at, text.as_bytes()).unwrap();
            }
            Link(at, to) => {
                h.set_entry_type(tar::EntryType::Symlink);
                h.set_size(0);
                out.append_link(&mut h, at, to).unwrap();
            }
        }
    }
    out.into_inner().unwrap()
}

fn image(all: &[E<'_>]) -> BTreeMap<PathBuf, Is> {
    let tar = tar_of(all);
    let mut out = BTreeMap::new();
    for e in tar::Archive::new(tar.as_slice()).entries().unwrap() {
        let mut e = e.unwrap();
        if let Some(is) = file(&mut e).unwrap() {
            out.insert(under(&e).unwrap(), is);
        }
    }
    out
}

#[test]
fn only_a_file_that_is_not_the_images_was_written() {
    let its = image(&[
        Dir("html/"),
        File("html/index.php", "<?php"),
        Link("html/a", "b"),
    ]);
    let cases = [
        ("nothing", vec![Dir("0/")], false),
        // postgres:18 makes them before it looks for its password.
        (
            "folders",
            vec![Dir("0/"), Dir("0/18/"), Dir("0/18/docker/")],
            false,
        ),
        (
            "the image's own",
            vec![Dir("0/"), File("0/index.php", "<?php"), Link("0/a", "b")],
            false,
        ),
        ("a part of them", vec![File("0/index.php", "<?php")], false),
        (
            "another file",
            vec![File("0/index.php", "<?php"), File("0/PG_VERSION", "18")],
            true,
        ),
        (
            "one that was changed",
            vec![File("0/index.php", "<?PHP")],
            true,
        ),
        ("an empty one", vec![File("0/.lock", "")], true),
        ("a link elsewhere", vec![Link("0/a", "c")], true),
        ("a file for a link", vec![File("0/a", "b")], true),
    ];
    for (what, volume, want) in cases {
        assert_eq!(
            differs(tar_of(&volume).as_slice(), &its).unwrap(),
            want,
            "{what}"
        );
    }
}

#[test]
fn of_an_image_with_nothing_there_every_file_was_written() {
    let none = BTreeMap::new();
    assert!(!differs(tar_of(&[Dir("0/"), Dir("0/a/")]).as_slice(), &none).unwrap());
    assert!(differs(tar_of(&[File("0/a", "")]).as_slice(), &none).unwrap());
}

/// The engine shows one place at a time: asked for the image with the volume half read, it said nothing for a minute, and
/// each `doze up` of a half made mysql waited for that.
#[test]
fn the_image_is_read_before_the_volume_is_opened() {
    let opened = std::cell::Cell::new(false);
    let image = || {
        assert!(!opened.get(), "the volume is open");
        Ok(BTreeMap::new())
    };
    let tar = tar_of(&[File("0/a", "x")]);
    let volume = || {
        opened.set(true);
        Ok(tar.as_slice())
    };
    assert!(compared(image, volume).unwrap());
}

#[test]
fn a_path_is_a_part_of_an_address() {
    assert_eq!(escaped("/var/lib/my sql?a&b"), "/var/lib/my%20sql%3Fa%26b");
    assert_eq!(escaped("db@sha256:0a"), "db@sha256:0a");
}

#[test]
fn the_ports_of_an_image_are_those_that_carry_tcp() {
    let all = ["33060/tcp", "3306/tcp", "53/udp", "80", "x/tcp"].map(String::from);
    assert_eq!(tcp(all.iter()), [80, 3306, 33060]);
}

#[test]
fn an_image_says_what_it_runs_and_with_what() {
    let config = serde_json::json!({
        "ExposedPorts": {"5432/tcp": {}},
        "Entrypoint": ["docker-entrypoint.sh"],
        "Cmd": ["postgres", "-c", "fsync=off"],
    });
    let runs = Serves {
        ports: vec![5432],
        entrypoint: vec!["docker-entrypoint.sh".into()],
        program: "postgres".into(),
    };
    assert_eq!(said_in(&config), runs);
    let none = serde_json::json!({"Entrypoint": null, "Cmd": null});
    assert_eq!(said_in(&none), Serves::default());
}
