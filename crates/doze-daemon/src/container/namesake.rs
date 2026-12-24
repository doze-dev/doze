//! Two project folders whose doze.hcl gives the same stack name and a container of the same name share that container
//! and its volumes: the engine's names and labels say the stack and the block, never a folder. A reset in one would
//! delete the other's data, so it is refused while there is another.
//!
//! Another folder is known by the record doze keeps of each project it started, with the stack name it had then. What its
//! doze.hcl says now does not free it: on another branch, or with a new name it has not been started under, its data is
//! still what it made. Once it has run under another name, that is where its data is. One never started through doze is
//! not known here. A record whose doze.hcl is gone counts for nothing, so a folder that was moved or renamed keeps what it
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
        let now = declares(&config, want);
        (now || p.name == want.stack).then(|| said(folder, now, want))
    })
}

/// The doze.hcl at `config` reads, and has the container of `want`.
fn declares(config: &Path, want: &Want) -> bool {
    let its = |i: &doze_config::Instance| i.name == want.block && i.kind() == Kind::Container;
    read(config).is_ok_and(|cfg| cfg.stack() == want.stack && cfg.instances.iter().any(its))
}

/// `now`: its doze.hcl has the container as it is; else it had it when it last ran, as far as is known.
fn said(folder: &Path, now: bool, want: &Want) -> String {
    let (folder, stack, container) = (folder.display(), &want.stack, &want.container);
    let shares = if now {
        format!(
            "has the same stack name, {stack}, so the two share the container {container} and its volumes, and its data would go too"
        )
    } else {
        format!(
            "last ran with the same stack name, {stack}, so the container {container} and its volumes may be its own too, whatever its doze.hcl says now, and its data would go with them"
        )
    };
    format!(
        "the project in {folder} {shares}: to keep them apart, give one of the two another `stack = \"…\"` in its doze.hcl and start it. A renamed stack starts empty, and no longer sees the data it has now"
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
