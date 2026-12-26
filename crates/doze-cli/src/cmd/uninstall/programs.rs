//! Doze's programs on this computer, and whose each is to remove: the app and the file doze's installer put in place are
//! doze's; what Homebrew or a package manager installed is that tool's, and its command is said; a program anywhere else
//! is the person's.

use crate::ctx::Ctx;
use crate::install::Install;
use std::path::{Path, PathBuf};

/// Who removes a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Remover {
    /// Doze.
    Doze,
    /// The tool that installed it, or the person: with this command.
    Command(String),
    /// The person: what to do, where there is no command for it.
    Hand(String),
}

/// One program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Program {
    /// A person's word for it.
    pub(crate) what: &'static str,
    pub(crate) at: PathBuf,
    pub(crate) by: Remover,
}

/// What a program is called.
pub(super) const APP: &str = "the Doze app";
const PROGRAM: &str = "the doze program";

/// Every doze that is installed here: the app, this program, and the others where doze's installer, its packages and
/// Homebrew put one.
pub(crate) fn look(ctx: &Ctx<'_>) -> Vec<Program> {
    let mut out = apps(ctx);
    let own = ctx.host.exe();
    let brewed = ctx.host.setup_paths().homebrew_doze;
    let installed = installer_folders(ctx).into_iter().map(|d| d.join("doze"));
    let there = own
        .iter()
        .cloned()
        .chain(installed)
        .chain([brewed.clone()])
        .chain([ctx.host.system_file("/usr/bin/doze")]);
    for at in there {
        if !at.is_file() || out.iter().any(|p| holds(p, &at)) {
            continue;
        }
        out.push(Program {
            what: PROGRAM,
            by: if at == brewed {
                Remover::Command("brew uninstall doze".into())
            } else {
                remover(ctx, &at)
            },
            at,
        });
    }
    out
}

/// Whether `at` is `p` or in it, wherever links lead.
fn holds(p: &Program, at: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    real(at).starts_with(real(&p.at))
}

fn remover(ctx: &Ctx<'_>, at: &Path) -> Remover {
    if Install::of(Some(at)) == Install::Brew {
        return Remover::Command("brew uninstall doze".into());
    }
    if let Some(bundle) = at
        .ancestors()
        .find(|a| a.extension().is_some_and(|x| x == "app"))
    {
        return Remover::Hand(format!("move {} to the Bin", doze_os::fs::shown(bundle)));
    }
    if let Some(command) = package(ctx, at) {
        return Remover::Command(command);
    }
    // A running program cannot delete itself on Windows, and nothing doze makes puts one there.
    let ours = cfg!(unix)
        && at.parent().is_some_and(|dir| {
            installer_folders(ctx)
                .iter()
                .any(|d| d == dir || std::fs::canonicalize(d).is_ok_and(|d| d == dir))
        });
    if ours {
        Remover::Doze
    } else {
        Remover::Hand(format!("delete {}", doze_os::fs::shown(at)))
    }
}

/// Where `scripts/install.sh` puts doze.
pub(crate) fn installer_folders(ctx: &Ctx<'_>) -> Vec<PathBuf> {
    let told = ctx.var("DOZE_INSTALL_DIR").map(PathBuf::from);
    let usual = ctx.person().map(|h| h.join(".local").join("bin"));
    told.into_iter().chain(usual).collect()
}

/// The command that removes the Linux package `at` is from.
fn package(ctx: &Ctx<'_>, at: &Path) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let ask = |program: &str, args: &[&str]| -> Option<String> {
        let mut args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        args.push(at.display().to_string());
        let (code, out) = ctx.host.output(Path::new(program), &args).ok()?;
        let text = String::from_utf8_lossy(&out).trim().to_owned();
        (code == 0 && !text.is_empty()).then_some(text)
    };
    if let Some(said) = ask("dpkg-query", &["-S"]) {
        let name = said.split([':', ',']).next()?.trim().to_owned();
        return Some(format!("sudo apt-get remove {name}"));
    }
    ask("rpm", &["-qf", "--qf", "%{NAME}"]).map(|name| format!("sudo dnf remove {name}"))
}

fn apps(ctx: &Ctx<'_>) -> Vec<Program> {
    let cask = ["/opt/homebrew/Caskroom/doze", "/usr/local/Caskroom/doze"]
        .iter()
        .any(|at| ctx.host.system_file(at).is_dir());
    let mut out: Vec<Program> = ctx
        .host
        .applications()
        .into_iter()
        .map(|d| d.join("Doze.app"))
        .filter(|a| a.is_dir())
        .map(|at| Program {
            what: APP,
            by: if cask {
                Remover::Command("brew uninstall --cask doze".into())
            } else {
                Remover::Doze
            },
            at,
        })
        .collect();
    let linux = ctx.host.system_file("/usr/bin/doze-app");
    if cfg!(target_os = "linux") && linux.is_file() {
        out.push(Program {
            what: APP,
            by: remover(ctx, &linux),
            at: linux,
        });
    }
    out
}

/// Lines a person put in their shell's start-up files that run doze: each would fail in every new shell.
pub(crate) fn shell_lines(ctx: &Ctx<'_>) -> Vec<PathBuf> {
    const FILES: [&str; 7] = [
        ".zshrc",
        ".zprofile",
        ".zshenv",
        ".bashrc",
        ".bash_profile",
        ".profile",
        ".config/fish/config.fish",
    ];
    const RUNS: [&str; 3] = [
        "doze completion",
        "doze containers shell-init",
        "doze cs shell-init",
    ];
    let Some(home) = ctx.person() else {
        return Vec::new();
    };
    FILES
        .iter()
        .map(|f| home.join(f))
        .filter(|at| {
            std::fs::read_to_string(at).is_ok_and(|text| {
                text.lines()
                    .filter(|l| !l.trim_start().starts_with('#'))
                    .any(|l| RUNS.iter().any(|r| l.contains(r)))
            })
        })
        .collect()
}
