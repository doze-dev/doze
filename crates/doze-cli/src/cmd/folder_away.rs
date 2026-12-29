//! The project of a `doze down --now` whose folder does not answer (a network disk that is gone) or is not there any more:
//! found in what doze wrote down in its own home, by the name of the folder alone. That command has to end a daemon
//! whatever state its project is in, so nothing here reads the folder twice.

use crate::cmd::old_name::Stays;
use crate::config::Loader;
use crate::ctx::Ctx;
use crate::diag::Diagnostic;
use crate::output::Mode;
use crate::project::{self, CONFIG, Project};
use crate::stack::Stack;
use doze_projects::StackKey;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a folder may take: a disk that sleeps is up again by then.
const ANSWERS_WITHIN: Duration = Duration::from_secs(5);

/// What `look` finds on the disk; `None`: it is not done after [`ANSWERS_WITHIN`], and is left to itself.
pub(crate) fn within<T: Send + 'static>(look: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    done_within(ANSWERS_WITHIN, look)
}

fn done_within<T: Send + 'static>(
    most: Duration,
    look: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (done, waits) = std::sync::mpsc::channel();
    let looks = std::thread::Builder::new().name("doze-folder".into());
    looks.spawn(move || drop(done.send(look()))).ok()?;
    waits.recv_timeout(most).ok()
}

/// The stack here, or at `-c`: as every command finds it, or from the records when its folder cannot say.
pub(crate) fn find(ctx: &mut Ctx<'_>, mode: &Mode) -> Result<(Stack, Option<Stays>), Diagnostic> {
    let (cwd, flag) = (ctx.cwd.clone(), mode.config.clone());
    let seen = within(move || {
        let found = project::find(&cwd, flag.as_deref())?;
        // A folder that `-c` names was read to see what is in it.
        found
            .source
            .is_some()
            .then_some(())
            .or_else(|| std::fs::read(&found.config).ok().map(drop))
    });
    let why = match seen {
        Some(Some(())) => return Stack::find_adopting(ctx, mode),
        Some(None) => "it cannot be read",
        None => "its folder does not answer",
    };
    let names = names_of(&ctx.cwd, mode.config.as_deref());
    let Some((config, key)) = recorded(&ctx.home, &names) else {
        return match seen {
            // Whatever is wrong there is said as ever.
            Some(_) => Stack::find_adopting(ctx, mode),
            None => Err(nowhere(&names)),
        };
    };
    let _ = writeln!(
        ctx.err,
        "{}: {why}; what runs of it is stopped by what doze wrote down",
        config.display()
    );
    let dir = config.parent().unwrap_or(&config).to_path_buf();
    let stack = Stack {
        project: Project {
            config,
            dir,
            source: None,
        },
        key,
        loader: Loader::new(ctx, mode).away(why.to_owned()),
    };
    Ok((stack, None))
}

fn nowhere(names: &[PathBuf]) -> Diagnostic {
    let at = names.first().map(|n| n.display().to_string());
    let at = at.unwrap_or_default();
    Diagnostic::new(
        crate::diag::ids::NO_CONFIG,
        format!("the disk of {at} does not answer, and doze has no record of a project there"),
    )
    .fix("doze down --now -c <the project's folder>")
}

/// The doze.hcl files that may be meant, the nearest first, by name alone.
fn names_of(cwd: &Path, flag: Option<&Path>) -> Vec<PathBuf> {
    match flag {
        Some(flag) => {
            let at = doze_config::paths::clean(&cwd.join(flag));
            vec![at.join(CONFIG), at]
        }
        None => cwd
            .ancestors()
            .flat_map(|dir| [dir.join(CONFIG), dir.to_path_buf()])
            .collect(),
    }
}

/// The project doze has a record of under one of `names`, and its state folder.
fn recorded(home: &Path, names: &[PathBuf]) -> Option<(PathBuf, StackKey)> {
    let all = doze_projects::list(home);
    names.iter().find_map(|name| {
        let its = all.iter().find(|p| same_name(Path::new(&p.config), name))?;
        // An older doze wrote down the folder that -c named.
        let mut config = PathBuf::from(&its.config);
        if config.extension().is_none_or(|e| e != "hcl") {
            config.push(CONFIG);
        }
        Some((config, StackKey::new(its.dir())))
    })
}

/// Whether two paths name one file, as far as their spelling tells: macOS has `/tmp` and `/var` in `/private`.
fn same_name(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| -> PathBuf {
        match p.strip_prefix("/private") {
            Ok(rest) if cfg!(target_os = "macos") => Path::new("/").join(rest),
            _ => p.to_path_buf(),
        }
    };
    plain(a) == plain(b)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_look_that_never_ends_is_left_to_itself() {
        let from = std::time::Instant::now();
        let never = || std::thread::sleep(Duration::from_secs(600));
        assert_eq!(done_within(Duration::from_millis(50), never), None);
        assert!(from.elapsed() < Duration::from_secs(5));
        assert_eq!(done_within(Duration::from_secs(5), || 7), Some(7));
    }

    #[test]
    fn a_project_is_found_by_its_name_from_any_folder_in_it() {
        let home = tempfile::tempdir().unwrap();
        for (slug, at) in [
            ("shop-1", "/none/shop/doze.hcl"),
            ("api-2", "/none/shop/api/doze.hcl"),
            ("old-3", "/none/old"),
        ] {
            let dir = home.path().join("projects").join(slug);
            std::fs::create_dir_all(&dir).unwrap();
            let record = format!("{{\"schema\": 1, \"config\": \"{at}\"}}");
            std::fs::write(dir.join(doze_projects::FILE_NAME), record).unwrap();
        }
        let slug = |cwd: &str, flag: Option<&str>| {
            let names = names_of(Path::new(cwd), flag.map(Path::new));
            recorded(home.path(), &names).map(|(_, key)| key.slug())
        };
        assert_eq!(slug("/none/shop/src", None).as_deref(), Some("shop-1"));
        assert_eq!(slug("/none/shop/api/x", None).as_deref(), Some("api-2"));
        assert_eq!(slug("/", Some("/none/shop")).as_deref(), Some("shop-1"));
        let file = Some("../shop/doze.hcl");
        assert_eq!(slug("/none/other", file).as_deref(), Some("shop-1"));
        assert_eq!(slug("/none/other", None), None);
        for (cwd, flag) in [("/none/old/src", None), ("/", Some("/none/old"))] {
            assert_eq!(slug(cwd, flag).as_deref(), Some("old-3"));
            let names = names_of(Path::new(cwd), flag.map(Path::new));
            let (config, _) = recorded(home.path(), &names).unwrap();
            assert_eq!(config, Path::new("/none/old/doze.hcl"));
        }
    }
}
