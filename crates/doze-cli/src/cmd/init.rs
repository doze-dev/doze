//! `doze init [--wizard] [--force] [--dry-run]` (Go cmd/doze/init.go): writes a doze.hcl from what the project says
//! (doze-detect), every block with the reason it was found; with `--wizard` on a terminal, asks instead.
//!
//! Databases and other well-known images are `container` blocks, from doze-detect's table; the modules it can
//! recognise are the ones that declare how (`detect` in their `meta.yaml`, through doze-fetch).
//!
//! Better than Go: it never invents. Finding nothing, it writes a commented starter that shows what a
//! block looks like, where Go wrote a postgres one; the wizard has no default pick. With no module's declaration to be had
//! (offline, nothing cached) it says so and exits 11: the file it wrote could not have any module in it.

use super::decl;
use crate::cli::setup::Init;
use crate::config::Loader;
use crate::ctx::{Ctx, VERSION};
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::view::View;
use doze_config::kinds::RECIPES as PAGES;
use doze_detect::recipes::{RECIPES, Recipe};
use doze_detect::{Container, Declared, Found};
use serde::Serialize;
use std::path::Path;

/// What `init` wrote, or would write.
#[derive(Debug, Default, Serialize)]
pub struct Inited {
    pub file: String,
    pub written: bool,
    /// Each block found and why, `kind name why`.
    pub found: Vec<Finding>,
    pub notes: Vec<String>,
    /// The file's text, with `--dry-run`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Nothing was found, so the file is a commented starter.
    pub starter: bool,
    /// The table was already shown (before the question).
    #[serde(skip)]
    shown: bool,
    /// The wizard's last check, when asked for.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub checked: String,
    /// The person said no.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub declined: bool,
}

/// One block found.
#[derive(Debug, Serialize)]
pub struct Finding {
    pub kind: String,
    pub name: String,
    pub why: String,
}

/// The file init writes (`-c`, or doze.hcl here) and how it is shown; a folder, or a file that is there without
/// `--force`, is refused.
fn target(
    ctx: &Ctx<'_>,
    mode: &Mode,
    force: bool,
) -> Result<(std::path::PathBuf, String), Diagnostic> {
    let path = ctx.cwd.join(
        mode.config
            .as_deref()
            .unwrap_or(Path::new(crate::project::CONFIG)),
    );
    let shown = crate::project::shown(&path, &ctx.cwd);
    if path.is_dir() {
        return Err(Diagnostic::new(
            ids::WAY_REFUSED,
            format!("-c names a folder ({shown}); init writes one file"),
        )
        .fix(format!("name the file to write: -c {shown}/doze.hcl")));
    }
    if path.exists() && !force {
        return Err(exists(&shown, "already exists"));
    }
    Ok((path, shown))
}

fn exists(shown: &str, how: &str) -> Diagnostic {
    Diagnostic::new(ids::CONFIG_EXISTS, format!("{shown} {how}")).fix(format!(
        "write in it what is missing ({PAGES} has blocks to copy) · doze init --force overwrites it"
    ))
}

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Init) -> Outcome {
    let (path, shown) = target(ctx, mode, a.force)?;
    let known = decl::all(ctx);
    let dir = path.parent().unwrap_or(&ctx.cwd).to_path_buf();
    let mut found = doze_detect::scan(&dir, &known.declared);
    if a.wizard {
        found = Found {
            stack: found.stack,
            ..Found::default()
        };
    }
    let mut done = Inited {
        file: shown.clone(),
        notes: found
            .left_out
            .iter()
            .chain(found.drafts.iter().map(|d| &d.said))
            .cloned()
            .collect(),
        ..Inited::default()
    };
    // A person at a terminal is asked; never under -y, --json or a pipe (the envelope is the only stdout there).
    let asks = !mode.yes && !mode.json && ctx.interactive();
    let text = if !found.is_empty() {
        detected(&found, &mut done)
    } else if asks {
        // Nothing found, or --wizard: the questions (Go's init), with no default pick.
        match wizard(ctx, &known.declared, &mut done, (&found.stack, a.wizard)) {
            Some(t) => t,
            None => return Ok(Done::ok(View::Inited(done))),
        }
    } else {
        done.starter = true;
        starter(&found)
    };
    must_read(ctx, mode, &path, text.as_bytes(), &shown)?;
    if done.checked == LINT_ASKED {
        // What the wizard asked for: the file read as doze reads it, its blocks counted.
        let n = Loader::new(ctx, mode)
            .parse_shape(&text, &path)
            .map_or(0, |c| c.instances.len());
        done.checked = format!("{shown} reads as a config — {n} service(s)");
    }
    if !done.shown && !a.dry.dry_run && asks && !found.is_empty() {
        let _ = write!(ctx.out, "{}", done.table(mode.out()));
        done.shown = true;
        if !confirm(ctx, &format!("Write {shown} with this?")) {
            done.declined = true;
            return Ok(Done::ok(View::Inited(done)));
        }
    }
    if a.dry.dry_run {
        done.text = text;
    } else {
        write(&path, text.as_bytes(), &shown, a.force)?;
        done.written = true;
    }
    // Rule 3: with no module's declaration to be had, no module could be guessed; the run says so and is partial.
    let problem = known.none.then(|| {
        Diagnostic::new(ids::NOT_ALL_CHECKED, known.missing.clone())
            .note("the file was written from what the project says, without modules")
            .fix("check the network and run doze init --force again · or write its block by hand, such as module kafka \"events\" { … }")
    });
    if !known.none && !known.missing.is_empty() {
        done.notes.push(known.missing);
    }
    Ok(Done {
        view: View::Inited(done),
        problem,
    })
}

/// What would be written has to be a config doze reads, or nothing is.
fn must_read(
    ctx: &Ctx<'_>,
    mode: &Mode,
    path: &Path,
    text: &[u8],
    shown: &str,
) -> Result<(), Diagnostic> {
    Loader::new(ctx, mode)
        .parse_shape(&String::from_utf8_lossy(text), path)
        .map(drop)
        .map_err(|d| {
            Diagnostic::new(
                ids::WOULD_NOT_READ,
                format!("this would leave {shown} unreadable, so nothing was written"),
            )
            .note(d.message)
            .fix("fix what is wrong in the file first: doze lint")
        })
}

/// Writes the file. One that was made since doze looked, while a question stood, is only replaced with `--force`.
fn write(path: &Path, bytes: &[u8], shown: &str, force: bool) -> Result<(), Diagnostic> {
    let written = match std::fs::read(path) {
        Ok(was) if force => doze_os::fs::replace(path, &was, bytes),
        Err(e) if force && e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => doze_os::fs::create_new(path, bytes),
    };
    written.map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists && !force {
            return exists(shown, "was made meanwhile, and stays as it is");
        }
        Diagnostic::new(
            ids::CONFIG_UNWRITABLE,
            format!("{shown} can't be written: {e}"),
        )
        .fix("check the folder's permissions and the free space")
    })
}

fn detected(found: &Found, done: &mut Inited) -> String {
    let rows = [
        (
            "app",
            found
                .apps
                .iter()
                .map(|x| (&x.name, &x.why))
                .collect::<Vec<_>>(),
        ),
        (
            "module",
            found.modules.iter().map(|x| (&x.module, &x.why)).collect(),
        ),
        (
            "container",
            found.containers.iter().map(|x| (&x.name, &x.why)).collect(),
        ),
        (
            "task",
            found.tasks.iter().map(|x| (&x.name, &x.why)).collect(),
        ),
    ];
    for (kind, list) in rows {
        for (name, why) in list {
            done.found.push(Finding {
                kind: kind.into(),
                name: name.clone(),
                why: why.clone(),
            });
        }
    }
    for c in &found.containers {
        let said = c.remarks.iter().map(|r| format!("{}: {r}", c.name));
        done.notes.extend(said);
    }
    done.notes.extend(found.notes.iter().cloned());
    doze_detect::scaffold(found)
}

/// Asks a question on stdout where Enter means yes.
fn confirm(ctx: &mut Ctx<'_>, question: &str) -> bool {
    let _ = write!(ctx.out, "{question} [Y/n]: ");
    let _ = ctx.out.flush();
    let line = ctx
        .host
        .read_line()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    matches!(line.as_str(), "" | "y" | "yes")
}

fn ask(ctx: &mut Ctx<'_>, question: &str) -> Option<String> {
    let _ = write!(ctx.out, "{question}");
    let _ = ctx.out.flush();
    ctx.host.read_line().map(|l| l.trim().to_owned())
}

/// What the wizard offers: a well-known image, or a module that is not one.
#[derive(Debug, Clone, Copy)]
enum Offer<'a> {
    Image(&'static Recipe),
    Module(&'a Declared),
}

impl Offer<'_> {
    fn name(&self) -> &str {
        match self {
            Offer::Image(r) => r.name,
            Offer::Module(d) => &d.module,
        }
    }

    fn about(&self) -> &str {
        match self {
            Offer::Image(r) => r.about,
            Offer::Module(d) => &d.about,
        }
    }
}

fn offers(declared: &[Declared]) -> Vec<Offer<'_>> {
    let images = RECIPES.iter().filter(|r| !r.image.is_empty());
    let modules = doze_detect::beside_recipes(declared).into_iter();
    images
        .map(Offer::Image)
        .chain(modules.map(Offer::Module))
        .collect()
}

/// The wizard (Go's `runWizard`): which services, an app command, and whether to check it. No default pick: Enter
/// on the first question picks nothing. `None` when nothing was chosen.
fn wizard(
    ctx: &mut Ctx<'_>,
    declared: &[Declared],
    done: &mut Inited,
    (stack, asked_for): (&str, bool),
) -> Option<String> {
    let offers = offers(declared);
    let found = match asked_for {
        true => "",
        false => "Nothing to run was found in this folder. ",
    };
    let _ = writeln!(
        ctx.out,
        "{found}What does the project need? (Ctrl-C ends this, and writes nothing)\n"
    );
    for (i, d) in offers.iter().enumerate() {
        let _ = writeln!(ctx.out, "  {:>2}  {:<12} {}", i + 1, d.name(), d.about());
    }
    let _ = writeln!(ctx.out);
    let picks = loop {
        let Some(line) = ask(ctx, "Services — numbers or names, space-separated: ") else {
            break Vec::new();
        };
        match picks(&line, &offers) {
            Ok(picks) => break picks,
            Err(said) => {
                let _ = writeln!(ctx.out, "{said}");
            }
        }
    };
    let app = ask(ctx, "App command — e.g. 'go run . serve' (Enter to skip): ").unwrap_or_default();
    if picks.is_empty() && app.is_empty() {
        done.notes
            .push("nothing selected — run doze init again to pick services".into());
        return None;
    }
    let lint = ask(ctx, "Validate it now with doze lint? [y/N]: ")
        .is_some_and(|a| matches!(a.to_lowercase().as_str(), "y" | "yes"));
    for d in &picks {
        done.found.push(Finding {
            kind: match d {
                Offer::Image(_) => "container".into(),
                Offer::Module(_) => "module".into(),
            },
            name: d.name().to_owned(),
            why: "picked".into(),
        });
    }
    done.shown = true;
    if lint {
        done.checked = LINT_ASKED.into();
    }
    Some(scaffold(stack, &picks, &app))
}

/// "1 3 valkey": the offers named, each once, in the order given. `Err`: the words that name none, for a person.
fn picks<'a>(line: &str, offers: &[Offer<'a>]) -> Result<Vec<Offer<'a>>, String> {
    let mut out: Vec<Offer<'a>> = Vec::new();
    let mut wrong = Vec::new();
    let names: Vec<String> = offers.iter().map(|o| o.name().to_owned()).collect();
    let words = line.split([' ', '\t', ',']).filter(|w| !w.is_empty());
    for word in words {
        let name = word.to_lowercase();
        let known =
            doze_config::kinds::runs_as(&name).map_or(name.as_str(), |(program, _)| program);
        let hit = offers
            .iter()
            .enumerate()
            .find(|(i, d)| {
                [name.as_str(), known].contains(&d.name()) || (i + 1).to_string() == word
            })
            .map(|(_, d)| *d);
        match hit {
            Some(d) if out.iter().any(|o| o.name() == d.name()) => {}
            Some(d) => out.push(d),
            None => wrong.push(match crate::suggest::nearest(&name, &names) {
                Some(near) => format!("There is no {word:?} in the list; did you mean {near}?"),
                None => format!("There is no {word:?} in the list."),
            }),
        }
    }
    match wrong.is_empty() {
        true => Ok(out),
        false => Err(wrong.join("\n")),
    }
}

/// The wizard's third answer was yes: the file is read and counted once it is made.
const LINT_ASKED: &str = "\0lint";

const HEADER: &str = "# doze.hcl — declarative local services.\n\
# Each service has a name, <name>.<stack>.doze. It starts at its first connection and sleeps when nothing uses it.\n\
# Edit freely, then: doze lint · doze up · doze status\n\n";

const DEFAULTS: &str = "defaults {\n  sleep = \"2m\"\n}\n";

/// The stack's name is written down: without it, it is the folder's, and changes when that is renamed.
fn named(stack: &str) -> String {
    match stack {
        "" => String::new(),
        name => format!("stack = {}\n\n", doze_detect::quote(name)),
    }
}

/// The line a new doze.hcl starts with: the oldest doze the stack needs (this one's major and minor); none for a
/// development build (Go's `dozeversion.Marker`).
fn marker(version: &str) -> String {
    let v = version.trim_start_matches('v');
    if !doze_module_proto::version::released(version) {
        return String::new();
    }
    let mm: Vec<&str> = v.split('.').take(2).collect();
    format!(
        "doze = \">= {}\" # the oldest doze this stack needs\n\n",
        mm.join(".")
    )
}

/// The wizard's file (Go's `scaffoldFor`): each pick's block, and the app wired to what it picked.
fn scaffold(stack: &str, picks: &[Offer<'_>], app: &str) -> String {
    let mut b = format!("{HEADER}{}{}{DEFAULTS}", marker(VERSION), named(stack));
    // Two picks may go by one name (valkey and redis are both a cache); the app is given the first.
    let mut names: Vec<String> = if app.is_empty() {
        vec![]
    } else {
        vec!["api".into()]
    };
    let mut env: Vec<(String, String)> = Vec::new();
    for pick in picks {
        let label = match pick {
            Offer::Image(r) => r.label,
            Offer::Module(d) => &d.label,
        };
        let name = doze_detect::free_name(label, |n| names.iter().any(|t| t == n));
        let (block, wiring) = match pick {
            Offer::Image(r) => {
                let c = Container::fresh(r, &name, r.image);
                (c.render(true), c.wiring())
            }
            Offer::Module(d) => (
                doze_detect::render_module(&d.module, &name, &d.version, d.port),
                doze_detect::wiring(d).map(|(e, a)| (e, format!("module.{name}.{a}"))),
            ),
        };
        b.push_str(&format!("\n{block}\n"));
        env.extend(wiring.filter(|(e, _)| !env.iter().any(|(k, _)| k == e)));
        names.push(name);
    }
    if !app.is_empty() {
        b.push_str(&format!(
            "\napp \"api\" {{\n  run  = {}\n  port = 8080 # doze listens here; your app listens on $PORT\n",
            doze_detect::quote(app)
        ));
        let env: Vec<String> = env.iter().map(|(e, r)| format!("    {e} = {r}")).collect();
        if !env.is_empty() {
            b.push_str(&format!("\n  env = {{\n{}\n  }}\n", env.join("\n")));
        }
        b.push_str("}\n");
    }
    String::from_utf8_lossy(&doze_hcl::fmt::format(b.as_bytes())).into_owned()
}

/// What `init` writes when it found nothing to run: never an invented block, but a whole one to take the # from, which needs
/// no network, and what it read and could not use.
fn starter(found: &Found) -> String {
    let mut left_out: String = found.left_out.iter().map(|l| format!("# {l}\n")).collect();
    left_out.push_str(&doze_detect::drafts(found));
    let commented = |text: &str| -> String {
        let line = |l: &str| format!("# {l}").trim_end().to_owned() + "\n";
        text.lines().map(line).collect()
    };
    let example = doze_detect::recipes::recipe("postgres")
        .map(|r| Container::fresh(r, r.label, r.image).render(true));
    format!(
        "{HEADER}{}{}{DEFAULTS}\n\
         # doze found nothing it runs in this folder. Write a block for each thing the project needs. This one is a\n\
         # PostgreSQL, when the # before each line is gone:\n#\n{}#\n\
         # Blocks to copy for other tools: {PAGES}\n\
         # Any image is a container, your own programs are app blocks: app \"api\" {{ run = \"...\" }}, and doze's own\n\
         # programs are modules: module kafka \"events\" {{ ... }}, which `doze modules docs kafka` shows whole.\n{}",
        marker(VERSION),
        named(&found.stack),
        commented(&example.unwrap_or_default()),
        left_out
    )
}

impl Inited {
    fn table(&self, p: Paint) -> String {
        if self.found.is_empty() {
            return String::new();
        }
        let mut out = format!("{}\n", p.cmd("Found in this project:"));
        for f in &self.found {
            out.push_str(&format!(
                "  {:<9} {:<14} {}\n",
                f.kind,
                f.name,
                p.dim(&f.why)
            ));
        }
        for n in &self.notes {
            out.push_str(&format!("  {}\n", p.dim(n)));
        }
        out.push('\n');
        out
    }

    pub(crate) fn human(&self, p: Paint) -> String {
        let mut out = if self.shown || self.starter {
            String::new()
        } else {
            self.table(p)
        };
        if self.declined {
            out.push_str("nothing written — doze init --wizard asks instead\n");
            return out;
        }
        if !self.text.is_empty() {
            out.push_str(&self.text);
            out.push_str(&format!(
                "{}\n",
                p.dim("  dry run: nothing was written · doze init writes this")
            ));
            return out;
        }
        if !self.written {
            for n in &self.notes {
                out.push_str(&format!("{n}\n"));
            }
            return out;
        }
        if self.starter {
            out.push_str(&format!(
                "{} wrote {} · found nothing doze runs here, so it is a commented starter\n{} write in it what the project needs · blocks to copy: {PAGES}\n",
                p.ok("✓"),
                self.file,
                p.dim("  next:")
            ));
            for n in &self.notes {
                out.push_str(&format!("  {}\n", p.dim(n)));
            }
        } else {
            out.push_str(&format!(
                "{} wrote {}\n{} read it   ·   doze lint   ·   doze up   ·   more blocks to copy: {PAGES}\n",
                p.ok("✓"),
                self.file,
                p.dim("  next:")
            ));
        }
        if !self.checked.is_empty() {
            out.push_str(&format!("{} {}\n", p.ok("✓"), self.checked));
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A beta asks for its release's major and minor, which `too_old` says it has.
    #[test]
    fn a_new_file_asks_for_a_doze_that_the_one_writing_it_is() {
        for (v, line) in [
            ("0.4.0", ">= 0.4"),
            ("v0.4.0-beta.1", ">= 0.4"),
            ("dev", ""),
        ] {
            assert!(marker(v).contains(line), "{v}: {}", marker(v));
            let need = marker(v).split('"').nth(1).map(|n| n.replace(">= ", ""));
            assert!(
                !need.is_some_and(|n| doze_module_proto::version::too_old(v, &n)),
                "{v}"
            );
        }
    }

    /// The question may stand for as long as it takes to write the file by hand.
    #[test]
    fn a_file_made_meanwhile_is_kept() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("doze.hcl");
        write(&file, b"one", "doze.hcl", false).unwrap();
        let d = write(&file, b"two", "doze.hcl", false).unwrap_err();
        assert_eq!(d.id, ids::CONFIG_EXISTS);
        assert!(d.message.contains("doze.hcl was made meanwhile"));
        assert_eq!(std::fs::read(&file).unwrap(), b"one");
        write(&file, b"two", "doze.hcl", true).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
    }

    #[test]
    fn a_word_that_names_nothing_is_said_and_never_dropped() {
        let offers = offers(&[]);
        let names = |line: &str| -> Result<Vec<String>, String> {
            picks(line, &offers).map(|p| p.iter().map(|o| o.name().to_owned()).collect())
        };
        for (line, want) in [
            ("", vec![]),
            ("1 valkey", vec!["postgres", "valkey"]),
            ("postgres, Valkey,1", vec!["postgres", "valkey"]),
        ] {
            assert_eq!(names(line).unwrap(), want, "{line}");
        }
        for (line, want) in [
            (
                "postgrs",
                "There is no \"postgrs\" in the list; did you mean postgres?",
            ),
            ("valkey 99", "There is no \"99\" in the list."),
            (
                "psotgres zzz",
                "There is no \"psotgres\" in the list; did you mean postgres?\nThere is no \"zzz\" in the list.",
            ),
        ] {
            assert_eq!(names(line).unwrap_err(), want, "{line}");
        }
    }
}
