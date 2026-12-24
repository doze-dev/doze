//! Whose the stack name `shared` is: the stack in `<doze home>/shared`, and no other, whichever way the name comes
//! about and whether or not the stack takes `.doze` names.

use super::Zone;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A doze home with a shared stack's folder, and another project, both holding a `doze.hcl`.
struct World(PathBuf);

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl World {
    fn new(tag: &str) -> World {
        let dir = std::env::temp_dir().join(format!("dz-names-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let w = World(dir);
        for dir in ["home/shared", "work/shop", "work/shared", "links"] {
            std::fs::create_dir_all(w.at(dir)).unwrap();
        }
        w
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    /// The zone of the stack whose folder is `dir`, its doze.hcl saying `stack` (when given) and `names`.
    fn zone(&self, dir: &Path, stack: Option<&str>, names: bool) -> Result<Zone, String> {
        let stack = stack.map_or_else(String::new, |s| format!("stack = \"{s}\"\n"));
        self.zone_of(dir, &stack, names)
    }

    /// [`World::zone`] of a doze.hcl that starts with `head`.
    fn zone_of(&self, dir: &Path, head: &str, names: bool) -> Result<Zone, String> {
        let hcl = format!("{head}defaults {{\n  names = {names}\n}}\n");
        std::fs::write(dir.join("doze.hcl"), hcl).unwrap();
        let env = BTreeMap::from([
            (
                "DOZE_HOME".to_owned(),
                self.at("home").display().to_string(),
            ),
            ("DOZE_ZONE".to_owned(), String::new()),
        ]);
        let file = dir.join("doze.hcl").display().to_string();
        let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |opts| {
            doze_config::load(&file, opts)
        })
        .unwrap();
        assert_eq!(cfg.defaults.names, names, "the row tests what it says");
        Zone::for_config(&cfg)
    }

    fn refusal(&self) -> String {
        format!(
            "a stack cannot be called \"shared\": that is the stack whose containers every project can use ({}). Set \
             another stack = \"…\" in this project's doze.hcl",
            self.at("home").join("shared").display()
        )
    }
}

/// Every row with names on and with names off: the name is as wrong on 127.0.0.1 as it is in the zone.
fn check(w: &World, rows: &[(&str, Option<&str>, bool)]) {
    for (dir, stack, refused) in rows {
        for names in [true, false] {
            let got = w.zone(&w.at(dir), *stack, names).map(drop);
            let want = if *refused { Err(w.refusal()) } else { Ok(()) };
            assert_eq!(got, want, "{dir}, stack = {stack:?}, names = {names}");
        }
    }
}

#[test]
fn only_the_stack_in_the_doze_homes_shared_folder_is_called_shared() {
    check(
        &World::new("table"),
        &[
            ("home/shared", Some("shared"), false),
            ("home/shared", None, false),
            ("work/shop", Some("shared"), true),
            // The stack's name is a DNS label, so this is the same name.
            ("work/shop", Some("Shared"), true),
            ("work/shared", None, true),
            ("work/shared", Some("shared"), true),
            // The folder's name is the stack's only when doze.hcl gives none.
            ("work/shared", Some("shop"), false),
            ("work/shop", None, false),
            // Another spelling of the same folder.
            ("home/../home/shared", None, false),
            ("home/../work/shared", None, true),
        ],
    );
}

/// The shared stack is the one in the machine's doze home. A project that keeps its own `home` has none there.
#[test]
fn a_projects_own_home_has_no_shared_stack_of_its_own() {
    let w = World::new("own-home");
    let work = w.at("work").display().to_string().replace('\\', "/");
    let head = format!("home = \"{work}\"\n");
    for names in [true, false] {
        let got = w.zone_of(&w.at("work/shared"), &head, names).map(drop);
        assert_eq!(got, Err(w.refusal()), "names = {names}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_is_the_folder_it_leads_to() {
    let w = World::new("link");
    for (link, to) in [
        ("links/shared", "home/shared"),
        ("links/mine", "home/shared"),
        ("links/other", "work/shop"),
        ("work/shop/shared", "work/shared"),
    ] {
        std::os::unix::fs::symlink(w.at(to), w.at(link)).unwrap();
    }
    check(
        &w,
        &[
            ("links/shared", None, false),
            ("links/shared", Some("shared"), false),
            ("links/mine", Some("shared"), false),
            ("links/other", Some("shared"), true),
            ("work/shop/shared", None, true),
        ],
    );
}

/// The other direction: the doze home's own `shared` folder is a link to where the person keeps the stack.
#[cfg(unix)]
#[test]
fn the_shared_folder_may_itself_be_a_link() {
    let w = World::new("linked-home");
    std::fs::remove_dir(w.at("home/shared")).unwrap();
    std::os::unix::fs::symlink(w.at("work/shop"), w.at("home/shared")).unwrap();
    check(
        &w,
        &[
            ("home/shared", None, false),
            ("work/shop", Some("shared"), false),
            ("work/shared", None, true),
        ],
    );
}

/// A file system that ignores case spells one folder many ways.
#[test]
fn another_case_of_the_folder_is_the_same_folder_where_the_disk_says_so() {
    let w = World::new("case");
    if w.at("HOME/SHARED").is_dir() {
        check(&w, &[("HOME/SHARED", None, false)]);
    }
}

#[test]
fn with_no_shared_folder_yet_every_stack_called_shared_is_refused() {
    let w = World::new("none");
    std::fs::remove_dir(w.at("home/shared")).unwrap();
    check(&w, &[("work/shared", None, true)]);
}
