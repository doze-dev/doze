//! The stack name `shared` is no project's, whichever way it comes about and whether or not the stack takes `.doze`
//! names.

use super::Zone;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A doze home, and projects in folders of these names.
struct World(PathBuf);

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl World {
    /// The zone of the stack in `folder`, its doze.hcl saying `stack` (when given) and `names`.
    fn zone(&self, folder: &str, stack: Option<&str>, names: bool) -> Result<Zone, String> {
        let dir = self.0.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        let stack = stack.map_or_else(String::new, |s| format!("stack = \"{s}\"\n"));
        let hcl = format!("{stack}defaults {{\n  names = {names}\n}}\n");
        std::fs::write(dir.join("doze.hcl"), hcl).unwrap();
        let env = BTreeMap::from([
            (
                "DOZE_HOME".to_owned(),
                self.0.join("home").display().to_string(),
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
}

#[test]
fn no_stack_is_called_shared() {
    let w = World(std::env::temp_dir().join(format!("dz-names-shared-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&w.0);
    let refusal = "a stack cannot be called \"shared\": the containers that projects share have their addresses under \
                   that name (<name>.shared.doze). Set another stack = \"…\" in this project's doze.hcl";
    for (folder, stack, refused) in [
        ("shop", Some("shared"), true),
        // The stack's name is a DNS label, so this is the same name.
        ("shop", Some("Shared"), true),
        // The folder's name is the stack's only when doze.hcl gives none.
        ("shared", None, true),
        ("shared", Some("shop"), false),
        ("shop", None, false),
        // In the doze home too.
        ("home/shared", None, true),
    ] {
        for names in [true, false] {
            let got = w.zone(folder, stack, names).map(drop);
            let want = if refused {
                Err(refusal.to_owned())
            } else {
                Ok(())
            };
            assert_eq!(got, want, "{folder}, stack = {stack:?}, names = {names}");
        }
    }
}
