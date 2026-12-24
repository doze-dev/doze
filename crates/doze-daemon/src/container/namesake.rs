//! Two project folders whose doze.hcl gives the same stack name and a container of the same name share that container
//! and its volumes: the engine's names and labels say the stack and the block, never a folder. A reset in one would
//! delete the other's data, so it is refused while there is another.
//!
//! Another folder is known by the record doze keeps of each project it started. One never started through doze is not
//! known here. A record whose doze.hcl is gone counts for nothing, so a folder that was moved or renamed keeps what it
//! made; the folder itself under another spelling, or through a symbolic link, is not another.

use super::Want;
use doze_config::Kind;
use std::path::{Path, PathBuf};

/// Why a reset of `want`, declared in the folder `dir`, is refused: another project under doze's `home` shares it.
pub(super) fn refusal(home: &Path, dir: &Path, want: &Want) -> Option<String> {
    Some(other(home, dir, &want.stack, &want.block)?.refuses(want))
}

/// Another project's folder with the same stack name.
pub(super) struct Other {
    folder: PathBuf,
    /// Its doze.hcl reads and declares the container; else only its name is known, from when it last ran.
    declares: bool,
}

/// The project in another folder than `dir` whose container `block` is the one of the stack `stack`.
pub(super) fn other(home: &Path, dir: &Path, stack: &str, block: &str) -> Option<Other> {
    let here = real(dir);
    doze_projects::list(home).into_iter().find_map(|p| {
        let config = PathBuf::from(&p.config);
        let folder = config.parent().filter(|_| config.is_file())?;
        if real(folder) == here {
            return None;
        }
        let (shares, declares) = match read(&config) {
            Ok(cfg) => {
                let its =
                    |i: &doze_config::Instance| i.name == block && i.kind() == Kind::Container;
                (cfg.stack() == stack && cfg.instances.iter().any(its), true)
            }
            // What it declares is not known: the stack name it last ran under decides.
            Err(_) => (p.name == stack, false),
        };
        shares.then(|| Other {
            folder: folder.to_path_buf(),
            declares,
        })
    })
}

impl Other {
    fn refuses(&self, want: &Want) -> String {
        let (folder, stack, container) = (self.folder.display(), &want.stack, &want.container);
        let way = "give one of them a name of its own with `stack = \"…\"` in its doze.hcl";
        if self.declares {
            return format!(
                "the project in {folder} has the same stack name, {stack}, so the two share the container {container} and its volumes, and its data would go too: {way}"
            );
        }
        format!(
            "the project in {folder} last ran with the same stack name, {stack}, and its doze.hcl does not read now, so it may share the container {container} and its volumes: mend that file, or {way}"
        )
    }

    /// Why what was made under the name `stack` is left.
    pub(super) fn has_it(&self, stack: &str) -> String {
        format!(
            "the project in {} has the stack name {stack} now",
            self.folder.display()
        )
    }
}

/// Its shape: what it declares, with nothing fetched or started.
fn read(config: &Path) -> Result<doze_config::Config, String> {
    let path = config.to_string_lossy();
    crate::entry::with_options(
        env!("CARGO_PKG_VERSION"),
        &doze_config::NoModules,
        Default::default(),
        |o| doze_config::load_shape(&path, o),
    )
}

fn real(dir: &Path) -> PathBuf {
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
}

#[cfg(test)]
#[path = "namesake_tests.rs"]
mod tests;
