//! What `doze uninstall` leaves where it is, and says so: what somebody else uses, what another tool or vendor put there, a
//! folder that is not shown to be doze's, data that the home only leads to, and what docker or macOS still needs.
#![cfg(any(target_os = "macos", target_os = "linux"))] // WHY: the engine, the link and the sh script
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/uninstall_world.rs"]
mod world;

use doze_cli::ctx::Refused;
use std::path::Path;
use world::{MAC, NONE, Part, World, is_there, link, write};

/// Who else uses the names keeps them, and their files with them.
#[test]
fn the_names_stay_while_somebody_else_uses_them() {
    for who in ["dzc", "doze-aws", "doze-kafka"] {
        let mut w = World::new("others", &[Part::Names, Part::Files, Part::Link]);
        write(&w.at("bin").join(who), "");
        w.host
            .env
            .insert("PATH".into(), w.at("bin").display().to_string());
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 0, "{who}: {}", ran.stderr);
        assert_eq!(w.left(), [Part::Names], "{who}");
        assert!(
            ran.stdout.contains(&format!("used by {who}")),
            "{}",
            ran.stdout
        );
        assert!(w.sb.home().join("names.json").is_file(), "{who}");
    }
}

/// What Homebrew installed is Homebrew's to remove, and a program that is not where doze puts one is the person's.
#[test]
fn what_another_tool_installed_is_said_and_stays() {
    let mut w = World::new("brew", &[Part::App, Part::Files]);
    std::fs::create_dir_all(w.at("system/opt/homebrew/Caskroom/doze")).unwrap();
    let brewed = w.at("homebrew/Cellar/doze/0.3.0/bin/doze");
    write(&brewed, "");
    w.host.exe = Some(brewed);
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(w.has(Part::App));
    for said in ["brew uninstall --cask doze", "brew uninstall doze "] {
        assert!(ran.stdout.contains(said), "{said}: {}", ran.stdout);
    }
    let w = World::new("hand", &[Part::Files]);
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert!(
        ran.stdout
            .contains(&format!("delete {}", w.at("elsewhere/doze").display())),
        "{}",
        ran.stdout
    );
    assert!(w.at("elsewhere/doze").is_file());
}

const RECORD: &str = r#"{"schema": 1, "config": "/w/shop/doze.hcl"}"#;

/// A `DOZE_HOME` of its own that is doze's takes nothing with it that there is one of on a computer.
#[test]
fn another_doze_home_goes_alone() {
    let mut w = World::new(
        "home",
        &[
            Part::App,
            Part::Link,
            Part::Login,
            Part::Program,
            Part::Files,
            Part::Data,
        ],
    );
    w.of_a_doze_home();
    write(&w.sb.home().join("projects/shop-1/project.json"), RECORD);
    let ran = w.doze(NONE, &["uninstall", "--dry-run", "--delete-data"]);
    assert!(ran.stdout.contains(": modules, shared\n"), "{}", ran.stdout);
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(
        w.left(),
        [Part::Link, Part::Login, Part::App, Part::Program]
    );
    assert_eq!(w.prompts(), 0);
    assert!(!w.sb.home().exists());
}

/// Finding 1. A folder somebody named as the doze home, with everyday names in it and nothing that shows doze made it, or
/// with one thing of theirs beside what doze made: all of it stays, asked for or not, and is said.
#[test]
fn a_folder_that_is_not_shown_to_be_dozes_stays_whole() {
    let everyday = [
        "bin/tool",
        "cache/x",
        "reports/2026.pdf",
        "downloads/a",
        "registry/r",
        "modules/m",
        "shared/s",
        "projects/novel/draft",
        "ca/key",
        "letters/l",
    ];
    let beside = [
        "projects/shop-1/clusters/db/base",
        "names.json",
        "letters/l",
    ];
    for (theirs, why) in [
        (&everyday[..], "bin in it is not doze's"),
        (
            &["modules/doze/kafka/0.2.1-aarch64-apple-darwin/bin/x"][..],
            "nothing in it shows that doze made it",
        ),
        (&beside[..], "letters in it is not doze's"),
    ] {
        for args in [
            &["--yes", "uninstall"][..],
            &["--yes", "uninstall", "--delete-data"],
        ] {
            let mut w = World::new("everyday", &[]);
            w.of_a_doze_home();
            for f in theirs {
                write(&w.sb.home().join(f), "mine");
            }
            if theirs.len() == beside.len() {
                write(&w.sb.home().join("projects/shop-1/project.json"), RECORD);
            }
            let ran = w.doze(NONE, args);
            assert_eq!(ran.code, 0, "{}", ran.stderr);
            for f in theirs {
                assert!(w.sb.home().join(f).is_file(), "{f}: {}", ran.stdout);
            }
            let home = w.sb.home().display().to_string();
            for said in [
                why,
                &format!("the folder {home}"),
                &format!("delete {home}, once you have seen"),
            ] {
                assert!(ran.stdout.contains(said), "{said}: {}", ran.stdout);
            }
        }
    }
}

/// Finding 1. Whatever goes is in the list by its name.
#[test]
fn the_list_names_every_entry_that_goes() {
    let w = World::new("named", &[Part::Files, Part::Data]);
    for f in [
        "ca/x",
        "desk/prefs.json",
        "held/post-mail.json",
        "update.json",
    ] {
        write(&w.sb.home().join(f), "");
    }
    let of = |args: &[&str]| w.doze(NONE, args).stdout;
    let said = of(&["uninstall", "--dry-run"]);
    assert!(
        said.contains(": ca, desk, modules, update.json\n"),
        "{said}"
    );
    let said = of(&["uninstall", "--dry-run", "--delete-data"]);
    let all = ": ca, desk, modules, update.json, held, shared\n";
    assert!(said.contains(all), "{said}");
}

/// `DOZE_HOME=$HOME`: folders with everyday names in it may be the person's, so none is deleted, asked for or not.
#[test]
fn a_home_with_the_persons_own_files_is_left_alone() {
    let mut w = World::new("mixed", &[]);
    for mine in ["bin/tool", "projects/novel/draft"] {
        write(&w.sb.home().join(mine), "mine");
    }
    let me = w.sb.home().display().to_string();
    w.host.env.insert("HOME".into(), me);
    w.host.person_home = Some(w.sb.home().join(".doze"));
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    for mine in ["bin/tool", "projects/novel/draft"] {
        assert!(w.sb.home().join(mine).is_file(), "{mine}");
    }
    assert!(
        ran.stdout.contains("holds your own files too"),
        "{}",
        ran.stdout
    );
}

/// Finding 6. `dzc` keeps the names, so their files stay in the home: that is no failure, and one run is enough.
#[test]
fn what_is_kept_on_purpose_is_no_failure() {
    let mut w = World::new(
        "purpose",
        &[Part::Names, Part::Files, Part::Data, Part::Program],
    );
    w.with_dzc();
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(w.left(), [Part::Names]);
    assert!(World::says(&ran, "used by dzc"), "{}", ran.stdout);
    assert!(w.sb.home().join("names.json").is_file());
    // With what is kept alone there is nothing to do.
    write(&w.at("me/.local/bin/doze"), "");
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(w.left(), [Part::Names]);
}

/// Finding 6. `~/.doze` as a link to another disk: what is in the folder goes, then the link, and the next run finds
/// nothing.
#[test]
fn a_home_that_is_a_link_goes_as_a_link() {
    for data in [true, false] {
        let w = World::new("linked", &[Part::Files, Part::Data]);
        std::fs::rename(w.sb.home(), w.at("disk")).unwrap();
        link(&w.sb.home(), &w.at("disk"));
        let mut args = vec!["--yes", "uninstall"];
        args.extend(data.then_some("--delete-data"));
        let ran = w.doze(NONE, &args);
        assert_eq!(ran.code, 0, "{data}: {}", ran.stderr);
        assert_eq!(is_there(&w.sb.home()), !data);
        assert!(!w.at("disk/modules").exists());
        assert_eq!(w.at("disk/projects").exists(), !data);
        let disk = w.at("disk").display().to_string();
        assert!(w.at("disk").is_dir() && World::says(&ran, &disk));
        let ran = w.doze(NONE, &args);
        assert_eq!(ran.code, 0, "{data}: {}", ran.stderr);
        assert!(
            ran.stdout.contains("nothing of doze here"),
            "{}",
            ran.stdout
        );
    }
}

/// Finding 6. Data that the home only leads to stays where it is, and nobody is told that it is deleted.
#[test]
fn data_behind_a_link_stays_and_is_said() {
    // (the link in the home, what is behind it, whether the link stands for the whole of the data)
    for (at, inside) in [
        ("projects", "shop-1/clusters/db/base"),
        ("projects/shop-1", "clusters/db/base"),
        ("projects/shop-1/clusters/db", "base"),
        ("containers", "data/disk.img"),
        ("containers/data", "disk.img"),
    ] {
        let w = World::new("behind", &[Part::Files]);
        let kept = w.at("disk").join(inside);
        write(&kept, "precious");
        link(&w.sb.home().join(at), &w.at("disk"));
        let disk = w.at("disk").display().to_string();
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{at}: {}", ran.stderr);
        assert!(kept.is_file(), "{at}");
        assert!(ran.stdout.contains(&disk), "{at}: {}", ran.stdout);
        assert!(
            ran.stderr.contains(&format!("{disk} is still there")),
            "{at}: {}",
            ran.stderr
        );
        assert!(!is_there(&w.sb.home()), "{at}");
    }
}

/// Finding 6. The engine's data where `DOZE_CONTAINERS_DATA` put it, on a Mac: it stays, and the list says so.
#[test]
fn the_engines_data_outside_the_home_is_listed_as_staying() {
    if !MAC {
        return;
    }
    // The names need the password: after it the data of both kinds is looked at.
    let parts = [Part::Files, Part::Engine, Part::Names, Part::Data];
    let mut w = World::new("elsewhere", &parts);
    let data = w.at("big/images");
    write(&data.join("disk.img"), "image");
    let told = data.display().to_string();
    w.host
        .env
        .insert("DOZE_CONTAINERS_DATA".into(), told.clone());
    for _ in 0..2 {
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(data.join("disk.img").is_file());
    }
    assert_eq!(w.left(), []);
    let mut w = World::new("elsewhere", &[Part::Files, Part::Engine]);
    w.host
        .env
        .insert("DOZE_CONTAINERS_DATA".into(), told.clone());
    let ran = w.doze(NONE, &["uninstall", "--dry-run", "--delete-data"]);
    let stays = ran.stdout.split("This stays").nth(1).unwrap();
    assert!(stays.contains(&told), "{}", ran.stdout);
}

/// Finding 7. A Doze.app that is not doze's by its bundle stays, whoever made it.
#[test]
fn somebody_elses_doze_app_stays() {
    for id in ["com.other.doze", "dev.doze.app.other", ""] {
        let w = World::new("theirs", &[Part::Files, Part::App]);
        w.app_says(id);
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 0, "{id}: {}", ran.stderr);
        assert_eq!(w.left(), [Part::App], "{id}");
        assert!(ran.stdout.contains("it is not doze's"), "{}", ran.stdout);
    }
    let w = World::new("theirs", &[Part::App]);
    std::fs::remove_file(w.at("Applications/Doze.app/Contents/Info.plist")).unwrap();
    assert_eq!(w.doze(NONE, &["--yes", "uninstall"]).code, 0);
    assert!(w.has(Part::App), "one that does not say");
    // The one in /Applications is every user's, and that is said.
    let w = World::new("theirs", &[Part::App]);
    let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
    assert!(
        ran.stdout.contains("every user of this Mac"),
        "{}",
        ran.stdout
    );
}

/// Finding 8. The certificate alone says which root the machine trusts: a key that is broken or gone does not keep the
/// trust, and a certificate that cannot be read keeps the authority's folder and is said.
#[test]
fn a_broken_authority_does_not_stay_trusted_in_silence() {
    use doze_names::trust_store::fake;
    for (broken, told) in [
        ("", true),
        ("root.key", true),
        ("no root.key", true),
        ("root.crt", false),
    ] {
        let w = World::new("authority", &[Part::Names, Part::Files]);
        let dir = w.sb.home().join("ca");
        let fp = doze_names::ca::Ca::load_or_create(&dir)
            .unwrap()
            .fingerprint();
        match broken.strip_prefix("no ") {
            Some(gone) => std::fs::remove_file(dir.join(gone)).unwrap(),
            None if broken.is_empty() => {}
            None => write(&dir.join(broken), "garbage"),
        }
        let crt = dir.join("root.crt").display().to_string();
        // The stand-in keychain is a Mac's. Linux's store is a file, and `uninstall_as_root.rs` proves it on a real one.
        if MAC {
            let mut store = fake::Store::default();
            store.admin.insert(fp.clone());
            fake::install(store);
        }
        let ran = w.doze(NONE, &["--json", "uninstall", "--dry-run"]);
        let v: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
        let script = v["data"]["root_script"].as_str().unwrap();
        let untrusts = script.contains(if MAC { &fp } else { &crt });
        assert_eq!(untrusts, told, "{broken}: {script}");
        for _ in 0..2 {
            let ran = w.doze(NONE, &["--yes", "uninstall"]);
            assert_eq!(ran.code, 0, "{broken}: {}", ran.stderr);
            assert_eq!(dir.is_dir(), !told, "{broken}");
            let said = "whether this computer still trusts it cannot be told";
            assert_eq!(ran.stdout.contains(said), !told, "{broken}: {}", ran.stdout);
        }
        let store = fake::take();
        assert_eq!(
            store.map(|s| s.trusted(&fp)),
            MAC.then_some(!told),
            "{broken}"
        );
    }
    // `doze dns-setup --uninstall` is the same step.
    let w = World::new("authority", &[Part::Names]);
    let crt = w.sb.home().join("ca/root.crt");
    write(&crt, "garbage");
    let ran = w.doze(NONE, &["dns-setup", "--uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(
        crt.is_file() && World::says(&ran, "cannot be told"),
        "{}",
        ran.stdout
    );
}

/// Finding 8. A doze certificate that macOS trusts and no doze home has any more is named, with what removes it.
#[test]
fn an_older_certificate_is_named() {
    use doze_names::trust_store::fake;
    if !MAC {
        return;
    }
    let w = World::new("older", &[Part::Files]);
    let gone = w.at("gone");
    let old = doze_names::ca::Ca::load_or_create(&gone).unwrap();
    let mut store = fake::Store::default();
    store
        .certs
        .push(std::fs::read_to_string(gone.join("root.crt")).unwrap());
    store.admin.insert(old.fingerprint());
    fake::install(store);
    let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
    fake::take();
    let said = format!("delete-certificate -t -Z {}", old.fingerprint());
    assert!(ran.stdout.contains(&said), "{}", ran.stdout);
}

/// Finding 9. While docker uses the doze context it stays, whatever else fails or goes, and how to change it is said each
/// time.
#[test]
fn a_context_that_docker_uses_stays() {
    let mut w = World::new(
        "context",
        &[Part::Context, Part::Names, Part::Files, Part::Program],
    );
    let config = w.at("me/.docker/config.json");
    write(&config, "{\"currentContext\":\"doze\"}");
    let hand = "docker context use default && docker context rm doze";
    let root = w.host.root.replace(Box::new(|_| Err(Refused::Unsupported)));
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    assert!(
        w.has(Part::Context) && ran.stdout.contains(hand),
        "{}",
        ran.stdout
    );
    w.host.root = root;
    w.host.stop_after.set(Some(2));
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 130, "{}", ran.stderr);
    assert!(ran.stdout.contains("Yours to do") && ran.stdout.contains(hand));
    w.host.stop_after.set(None);
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(w.left(), [Part::Context]);
    assert!(ran.stdout.contains(hand), "{}", ran.stdout);
}

/// A `doze` context that leads to another address than the engine's is named, and stays.
#[test]
fn a_context_with_an_old_address_is_named() {
    let w = World::new("old", &[Part::Context, Part::Files]);
    let meta = w.at("me/.docker/contexts/meta");
    let one = std::fs::read_dir(&meta).unwrap().next().unwrap().unwrap();
    let file = one.path().join("meta.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let socket = w.at("run/docker.sock").display().to_string();
    assert!(text.contains(&socket), "{text}");
    write(&file, &text.replace(&socket, "/older/docker.sock"));
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(w.left(), [Part::Context]);
    assert!(
        ran.stdout
            .contains("docker context rm doze   (it has an old address)")
    );
}

/// Finding 5. A record in the home that names another socket or another engine gives nothing back as root, and no word of it
/// runs.
#[test]
fn a_record_that_is_not_the_engines_runs_nothing_as_root() {
    let w = World::new("record", &[Part::Files]);
    let socket = w.at("system/var/run/docker.sock");
    link(&socket, Path::new("/other/engine.sock"));
    let bad = format!("$(touch {})", w.at("ran").display());
    let record = serde_json::json!({"socket": bad, "was": null, "ours": "/other/engine.sock"});
    let at = w.sb.home().join("containers/default-socket.json");
    write(&at, &record.to_string());
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!w.at("ran").exists());
    let to = std::fs::read_link(&socket).unwrap();
    assert_eq!(to, Path::new("/other/engine.sock"));
    assert_eq!(w.prompts(), 0);
}

/// Finding 4. While `dzc` uses the engine too, it stays in the list and in root's step, with its data, whatever is asked.
#[test]
fn the_engine_stays_for_dzc() {
    let mut w = World::new("engine", &[Part::Engine, Part::Files, Part::Socket]);
    if MAC {
        // The engine's record says who installed it: a dzc that is still here, with its set.
        write(&w.at("dzc-set/manifest.json"), "{}");
        let state = serde_json::json!({"doors": [{"program": "dzc", "set": w.at("dzc-set")}]});
        let at = w.sb.home().join("containers/engine/state.json");
        write(&at, &state.to_string());
        write(&w.sb.home().join("containers/data/disk.img"), "image");
    } else {
        w.with_dzc();
        write(&w.at("system/var/lib/doze-containers/layer"), "image");
    }
    let ran = w.doze(NONE, &["--json", "uninstall", "--dry-run", "--delete-data"]);
    let v: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
    let steps: Vec<&str> = v["data"]["goes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["step"].as_str().unwrap())
        .collect();
    assert_eq!(steps, ["files"], "{v}");
    assert!(v["data"].get("root_script").is_none(), "{v}");
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(w.left(), [Part::Socket, Part::Engine]);
    assert_eq!(w.prompts(), 0);
    assert!(ran.stdout.contains("the container engine") && ran.stdout.contains("dzc"));
    let data = if MAC {
        w.sb.home().join("containers/data/disk.img")
    } else {
        w.at("system/var/lib/doze-containers/layer")
    };
    assert!(data.is_file());
}

/// Finding 4. On Linux one engine serves the whole machine: the other members of its group keep it, its data and the group;
/// only this person leaves the group.
#[test]
fn other_people_of_a_linux_machine_keep_the_engine() {
    if MAC {
        return;
    }
    let mut w = World::new("members", &[Part::Engine, Part::Files, Part::Data]);
    write(&w.at("system/var/lib/doze-containers/layer"), "image");
    write(&w.at("system/group"), "me,anna");
    let (system, before) = (w.at("system"), w.host.programs.take().unwrap());
    w.host.env.insert("USER".into(), "me".into());
    w.host.programs = Some(Box::new(move |program, args| {
        let members = std::fs::read_to_string(system.join("group")).unwrap();
        match (program, args.first().map(String::as_str)) {
            ("getent", Some("group")) => Some((0, format!("doze-containers:x:990:{members}\n"))),
            // Ben is in no list of the group's: it is their own first group.
            ("getent", Some("passwd")) => {
                let people = "root:x:0:0::/root:/bin/sh\nanna:x:1001:1001::/home/anna:/bin/sh\n";
                Some((0, format!("{people}ben:x:1002:990::/home/ben:/bin/sh\n")))
            }
            ("id", Some("-un")) => Some((0, "me\n".into())),
            ("id", Some("-nG")) if members.contains("me") => {
                Some((0, "me doze-containers\n".into()))
            }
            ("id", Some("-nG")) => Some((0, "me\n".into())),
            _ => before(program, args),
        }
    }));
    let group = w.at("system/group");
    w.host.root = Some(Box::new(move |plan| {
        assert!(plan.script.contains("gpasswd -d 'me' "), "{}", plan.script);
        for never in ["apt-get", "groupdel", "rm -rf"] {
            assert!(!plan.script.contains(never), "{never}: {}", plan.script);
        }
        write(&group, "anna");
        Ok(())
    }));
    for prompts in [1, 1] {
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        for who in ["the user anna", "the user ben"] {
            assert!(ran.stdout.contains(who), "{who}: {}", ran.stdout);
        }
        assert_eq!(w.prompts(), prompts);
    }
    assert_eq!(w.left(), [Part::Engine]);
    assert!(w.at("system/var/lib/doze-containers/layer").is_file());
}

/// The engine that the installer put beside doze goes with it, and stays when there is something else in it or `dzc` uses it.
#[test]
fn the_engines_files_beside_doze_go_or_are_named() {
    for (what, goes) in [("alone", true), ("with a file", false), ("with dzc", false)] {
        let w = World::new("beside", &[Part::Program]);
        let set = w.at("me/.local/libexec/doze-containers");
        write(&set.join("doze-vmm"), "");
        let file = serde_json::json!({"bytes": 0, "sha256": "00"});
        let manifest = serde_json::json!({
            "format": 1, "engine": "0.1.11", "commit": "7691fba26caf", "dirty": false,
            "guest_proto": 2, "files": {"doze-vmm": file},
        });
        write(&set.join("manifest.json"), &manifest.to_string());
        match what {
            "with a file" => write(&set.join("notes.txt"), "mine"),
            "with dzc" => write(&w.at("me/.local/bin/dzc"), ""),
            _ => {}
        }
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 0, "{what}: {}", ran.stderr);
        assert_eq!(set.exists(), !goes, "{what}: {}", ran.stdout);
        let named = ran.stdout.contains(&format!("delete {}", set.display()))
            || ran
                .stdout
                .contains("delete ~/.local/libexec/doze-containers");
        assert_eq!(named, !goes, "{what}: {}", ran.stdout);
    }
}

/// Looking wakes nothing: no socket of the engine is connected to while its daemon does not run, for launchd or systemd would
/// start it for that.
#[test]
fn a_look_connects_to_no_socket_of_the_engine() {
    let w = World::new(
        "wake",
        &[Part::Engine, Part::Files, Part::Socket, Part::Context],
    );
    // The control socket and the Docker one.
    let sockets = [w.at("run/engine.sock"), w.at("run/docker.sock")];
    let heard: Vec<_> = sockets
        .iter()
        .map(|at| {
            let _ = std::fs::remove_file(at);
            let l = std::os::unix::net::UnixListener::bind(at).unwrap();
            l.set_nonblocking(true).unwrap();
            l
        })
        .collect();
    // Whoever connects is counted and hung up on, so that a look that does so ends too.
    let calls = |heard: &[std::os::unix::net::UnixListener]| -> usize {
        heard.iter().filter(|l| l.accept().is_ok()).count()
    };
    let done = std::sync::atomic::AtomicBool::new(false);
    let (ran, count) = std::thread::scope(|s| {
        let counted = s.spawn(|| {
            let mut n = 0;
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                n += calls(&heard);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            n + calls(&heard)
        });
        let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        (ran, counted.join().unwrap())
    });
    assert!(
        ran.stdout.contains("the container engine"),
        "{}",
        ran.stdout
    );
    assert_eq!(count, 0, "a look connected to the engine's socket");
}

/// Folders with doze's names and the person's own files in them, beside a registry of names that doze did write: all of the
/// home stays, whether the data was asked for or not.
#[test]
fn folders_of_the_persons_own_with_dozes_names_stay() {
    let registry = r#"{"_format": {"ip": "", "format": 2}}"#;
    let theirs = [
        "modules/vpc/main.tf",
        "modules/aws/vpc/main.tf",
        "containers/web/Dockerfile",
        "containers/engine/notes.txt",
        "registry/people.json",
        "registry/doze/kafka/people.yaml",
        "desk/plan.txt",
        "projects/novel/run/draft.txt",
        "projects/novel/project.json",
        "bin/tool",
        "cache/x",
    ];
    for one in theirs {
        for args in [
            &["--yes", "uninstall"][..],
            &["--yes", "uninstall", "--delete-data"],
        ] {
            let mut w = World::new("own-names", &[Part::Files]);
            w.of_a_doze_home();
            write(&w.sb.home().join("names.json"), registry);
            write(&w.sb.home().join(one), "{}");
            let ran = w.doze(NONE, args);
            assert_eq!(ran.code, 0, "{one}: {}", ran.stderr);
            assert!(w.sb.home().join(one).is_file(), "{one}: {}", ran.stdout);
            assert!(w.has(Part::Files), "{one}: all of it stays");
            let top = one.split('/').next().unwrap();
            let why = format!("{top} in it is not doze's");
            assert!(ran.stdout.contains(&why), "{one}: {}", ran.stdout);
        }
    }
}

/// `doze dns-setup --uninstall` says when the certificate authority's folder could not be deleted.
#[test]
fn an_authority_that_cannot_be_deleted_is_said() {
    use std::os::unix::fs::PermissionsExt as _;
    let w = World::new("held", &[Part::Names]);
    let dir = w.sb.home().join("ca");
    doze_names::ca::Ca::load_or_create(&dir).unwrap();
    let mode = |mode| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode));
    mode(0o500).unwrap();
    let ran = w.doze(NONE, &["--yes", "dns-setup", "--uninstall"]);
    mode(0o700).unwrap();
    let said = format!("{} is still there, its private key with it", dir.display());
    assert!(World::says(&ran, &said), "{}{}", ran.stdout, ran.stderr);
    assert!(dir.join("root.key").is_file());
}

/// What did not go is named, not "it".
#[test]
fn what_did_not_go_is_named() {
    let mut w = World::new("named", &[Part::Names, Part::Files]);
    w.host.root = Some(Box::new(|_| Ok(())));
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    let said = "still here: the helpers and look-ups of the .doze names";
    assert!(ran.stderr.contains(said), "{}", ran.stderr);
}

/// A record of who uses the names that cannot be read does not say that nobody does: the names stay, and the list says why.
#[test]
fn a_record_of_a_names_user_that_cannot_be_read_keeps_the_names() {
    use std::os::unix::fs::PermissionsExt as _;
    for (at, said) in [
        ("names-users/doze-kafka", "used by doze-kafka ("),
        ("names-users", "used by a program that cannot be told ("),
    ] {
        let w = World::new("records", &[Part::Names, Part::Files]);
        write(
            &w.sb.home().join("names-users/doze-kafka"),
            "/nowhere/doze-kafka",
        );
        let at = w.sb.home().join(at);
        let mode = |mode| std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode));
        mode(0o000).unwrap();
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        let _ = mode(0o700);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(w.has(Part::Names), "{}", ran.stdout);
        assert!(World::says(&ran, said), "{said}: {}", ran.stdout);
    }
}
