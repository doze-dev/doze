//! The table of `judge.rs`, row by row, and each taken back.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;
use crate::share::fake::{SECRET, settings};

const NAME: &str = "db";

fn p(name: &str) -> ShareProject {
    ShareProject {
        name: name.into(),
        dir: format!("/code/{name}"),
    }
}

fn wants(project: &str, image: &str) -> Wanted {
    Wanted {
        recalled: Recalled::default(),
        name: NAME.into(),
        settings: Some(serde_json::from_value(settings(image, 5000)).unwrap()),
        project: p(project),
        change: Agreed::No,
        unseen: Vec::new(),
    }
}

fn asks(users: &mut Users, w: &Wanted) -> Result<Verdict, Not> {
    judge(users, w, &|dir| dir == "/code/gone")
}

fn used_by(users: &Users) -> Vec<&str> {
    let all = &users[NAME].projects;
    all.iter().map(|p| p.name.as_str()).collect()
}

/// The port was told to the project that changes it and to nobody else: it moves. With another project it stays, whoever
/// agreed to the rest.
#[test]
fn a_port_moves_when_nobody_else_was_told_it() {
    let at = |project: &str, port: u16, change: Agreed| Wanted {
        settings: Some(serde_json::from_value(settings("db:1", port)).unwrap()),
        change,
        ..wants(project, "db:1")
    };
    for (others, moves) in [(false, true), (true, false)] {
        let mut users = Users::new();
        asks(&mut users, &at("shop", 5000, Agreed::No)).unwrap();
        if others {
            asks(&mut users, &at("blog", 5000, Agreed::No)).unwrap();
        }
        let s = users.get_mut(NAME).unwrap();
        (s.port, s.named) = (Some(5000), Some(5000));
        s.by_port = [p("shop").dir].into();
        let before = users.clone();
        let w = at("shop", 6000, Agreed::Any);
        let did = asks(&mut users, &w).unwrap();
        let told = (users[NAME].port, users[NAME].named);
        assert_eq!(told == (None, None), moves, "{told:?}");
        assert_eq!(users[NAME].by_port.is_empty(), moves);
        undo(&mut users, &w, &did);
        assert_eq!(users, before);
        // Another image is no reason to move.
        asks(
            &mut users,
            &Wanted {
                change: Agreed::Any,
                ..wants("shop", "db:2")
            },
        )
        .unwrap();
        assert_eq!(users[NAME].port, Some(5000));
    }
}

#[test]
fn each_row_of_the_table_and_back() {
    let mut users = Users::new();
    let steps = [
        ("shop", "db:1", Verdict::New),
        ("shop", "db:1", Verdict::Same { joined: false }),
        (
            "shop",
            "db:2",
            Verdict::Change {
                joined: false,
                others: false,
                was: Box::new(Was {
                    ports: BTreeMap::new(),
                    named_ports: BTreeMap::new(),
                    settings: wants("shop", "db:1").settings.unwrap().into(),
                    port: None,
                    named: None,
                    by_port: BTreeSet::new(),
                }),
            },
        ),
        ("blog", "db:2", Verdict::Same { joined: true }),
        (
            "blog",
            "db:3",
            Verdict::Differs(ShareDiffers {
                projects: vec![p("shop")],
                settings: vec!["image".into()],
                unseen: vec![],
            }),
        ),
    ];
    for (project, image, want) in steps {
        let before = users.clone();
        let w = wants(project, image);
        let did = asks(&mut users, &w).unwrap();
        assert_eq!(did, want);
        let mut back = users.clone();
        undo(&mut back, &w, &did);
        assert_eq!(back, before, "{did:?} taken back");
    }
    // Refused: nothing changed, and one that did not use it does not now.
    assert_eq!(used_by(&users), ["shop", "blog"]);
    asks(&mut users, &wants("wiki", "db:3")).unwrap();
    assert_eq!(used_by(&users), ["shop", "blog"]);
    // A person agreed. The other's file has the old settings, so its next ask is refused, until it has them too.
    let agreed = Wanted {
        change: Agreed::Any,
        ..wants("wiki", "db:3")
    };
    let did = asks(&mut users, &agreed).unwrap();
    assert!(matches!(did, Verdict::Change { joined: true, .. }));
    assert!(users[NAME].settings.image().ends_with("db:3"));
    let shop = asks(&mut users, &wants("shop", "db:2")).unwrap();
    assert!(matches!(shop, Verdict::Differs(_)));
    let shop = asks(&mut users, &wants("shop", "db:3")).unwrap();
    assert_eq!(shop, Verdict::Same { joined: false });
}

#[test]
fn without_settings_it_is_as_it_is_for_one_that_uses_it() {
    let mut users = Users::new();
    let as_it_is = |project: &str| Wanted {
        settings: None,
        ..wants(project, "")
    };
    let nobody = serde_json::json!({"container": {"image": "x"}});
    assert!(serde_json::from_value::<SharedSettings>(nobody).is_ok());
    asks(&mut users, &as_it_is("shop")).unwrap_err();
    assert!(users.is_empty());
    asks(&mut users, &wants("shop", "db:1")).unwrap();
    let before = users.clone();
    let no = asks(&mut users, &as_it_is("blog")).unwrap_err();
    assert_eq!(
        no,
        Not::AUser("blog does not use the shared container db".into())
    );
    let same = asks(&mut users, &as_it_is("shop")).unwrap();
    assert_eq!(same, Verdict::Same { joined: false });
    assert_eq!(users, before);
}

/// Settings that nobody can read are no reason to lose who uses it, its port or its data.
#[test]
fn settings_nobody_can_read_are_put_right_by_one_alone_or_a_person() {
    let mut users = Users::new();
    asks(&mut users, &wants("shop", "db:1")).unwrap();
    let broken: Kept = serde_json::from_value(serde_json::json!({"container": 7})).unwrap();
    users.get_mut(NAME).unwrap().settings = broken.clone();
    let as_it_is = Wanted {
        settings: None,
        ..wants("shop", "")
    };
    let no = asks(&mut users, &as_it_is).unwrap_err();
    assert!(matches!(no, Not::Read(_)), "{no:?}");
    let before = users.clone();
    let no = asks(&mut users, &wants("blog", "db:1")).unwrap_err();
    assert!(matches!(no, Not::Read(_)), "{no:?}");
    assert_eq!(users, before);
    let agreed = Wanted {
        change: Agreed::Any,
        ..wants("blog", "db:1")
    };
    for w in [wants("shop", "db:1"), agreed] {
        let mut users = before.clone();
        let did = asks(&mut users, &w).unwrap();
        assert!(matches!(did, Verdict::Change { .. }), "{did:?}");
        assert_eq!(users[NAME].settings, w.settings.clone().unwrap().into());
        undo(&mut users, &w, &did);
        assert_eq!(users, before);
    }
}

/// A project whose folder is gone holds up nobody.
#[test]
fn one_that_is_gone_uses_nothing() {
    let mut users = Users::new();
    asks(&mut users, &wants("gone", "db:1")).unwrap();
    let did = asks(&mut users, &wants("shop", "db:2")).unwrap();
    assert!(matches!(did, Verdict::Change { .. }), "{did:?}");
    assert_eq!(used_by(&users), ["shop"]);
}

/// Two of one image, and nothing said has a value of `env`.
#[test]
fn names_alone_tell_them_apart_and_no_value_is_said() {
    let mut users = Users::new();
    asks(&mut users, &wants("shop", "db:1")).unwrap();
    let other = Wanted {
        name: "other".into(),
        ..wants("shop", "db:1")
    };
    assert_eq!(asks(&mut users, &other).unwrap(), Verdict::New);
    let mut value = settings("db:1", 5000);
    value["container"]["env"]["PASSWORD"] = "another".into();
    let w = Wanted {
        settings: Some(serde_json::from_value(value).unwrap()),
        ..wants("blog", "")
    };
    let did = asks(&mut users, &w).unwrap();
    let differs = ShareDiffers {
        projects: vec![p("shop")],
        settings: vec!["PASSWORD".into()],
        unseen: vec![],
    };
    assert_eq!(did, Verdict::Differs(differs.clone()));
    let words = words::differs(NAME, &differs, &w.project);
    let said = format!("{did:?} {w:?} {users:?} {words}");
    assert!(
        !said.contains(SECRET) && !said.contains("another\""),
        "{said}"
    );
}

/// While the data is new: a project that comes for the first time never knew the old, one that is back may have.
#[test]
fn one_that_joins_while_it_is_shut_is_not_waited_for() {
    let mut users = Users::new();
    asks(&mut users, &wants("shop", "db:1")).unwrap();
    users.get_mut(NAME).unwrap().shut = Some(Shut::default());
    asks(&mut users, &wants("shop", "db:1")).unwrap();
    asks(&mut users, &wants("blog", "db:1")).unwrap();
    let quiet = &users[NAME].shut.as_ref().unwrap().quiet;
    assert_eq!(quiet.iter().collect::<Vec<_>>(), ["/code/blog"]);
}

/// A yes covers what the person was shown, and nobody and nothing besides.
#[test]
fn a_yes_covers_what_was_shown_and_no_more() {
    let volume = |name: &str| UnseenVolume {
        volume: format!("shared.db.{name}"),
        name: name.into(),
        path: "/data".into(),
    };
    let mut users = Users::new();
    for project in ["shop", "blog"] {
        asks(&mut users, &wants(project, "db:1")).unwrap();
    }
    let lost = Wanted {
        unseen: vec![volume("data")],
        ..wants("wiki", "db:2")
    };
    let Verdict::Differs(shown) = asks(&mut users, &lost).unwrap() else {
        panic!("others use it");
    };
    assert_eq!(shown.unseen, [volume("data")]);
    let with = |shown: &ShareDiffers| Wanted {
        change: Agreed::To(shown.clone()),
        ..lost.clone()
    };
    let less = [
        ShareDiffers {
            projects: vec![p("shop")],
            ..shown.clone()
        },
        ShareDiffers {
            settings: vec!["env".into()],
            ..shown.clone()
        },
        ShareDiffers {
            unseen: vec![volume("other")],
            ..shown.clone()
        },
    ];
    for less in less {
        let before = users.clone();
        let again = asks(&mut users, &with(&less)).unwrap();
        assert_eq!(again, Verdict::Differs(shown.clone()));
        assert_eq!(users, before);
    }
    // One of them went meanwhile: that is less than was shown.
    users.get_mut(NAME).unwrap().projects.remove(1);
    let did = asks(&mut users, &with(&shown)).unwrap();
    assert!(matches!(did, Verdict::Change { others: true, .. }));
}
