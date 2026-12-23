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
    let here = real(dir);
    doze_projects::list(home).into_iter().find_map(|p| {
        let config = PathBuf::from(&p.config);
        let folder = config.parent().filter(|_| config.is_file())?;
        if real(folder) == here {
            return None;
        }
        let shares = match read(&config) {
            Ok(cfg) => {
                let its =
                    |i: &doze_config::Instance| i.name == want.block && i.kind() == Kind::Container;
                cfg.stack() == want.stack && cfg.instances.iter().any(its)
            }
            // What it declares is not known: the stack name it last ran under decides.
            Err(_) => p.name == want.stack,
        };
        shares.then(|| said(folder, want))
    })
}

fn said(other: &Path, want: &Want) -> String {
    format!(
        "the project in {} has the same stack name, {}, so the two share the container {} and its volumes, and its data would go too: give one of them a name of its own with `stack = \"…\"` in its doze.hcl",
        other.display(),
        want.stack,
        want.container,
    )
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
