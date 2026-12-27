//! A Compose service that runs this project's own code (`build`, or a program found in the project) as the `app` block it
//! could be, written as comments: doze builds no image and does not know the command, and what the file sets for the
//! service is worth having beside it.

use super::interpolate::Value;
use super::links::Links;
use super::{File, Planned, one_line, ports, service};
use crate::container::Container;
use crate::expr::Expr;
use crate::render::quote;
use crate::yaml::Node;
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// A block that is written as comments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    /// The service's name in the file.
    pub service: String,
    /// The comment above it.
    pub why: String,
    /// What `doze init` prints of it.
    pub said: String,
    /// The block, without the `#`.
    pub block: String,
}

/// What a Compose service was, that has no container here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Code {
    /// The file builds it.
    Built,
    /// It is the program found in this project under its name.
    Found,
}

/// The folder and the Dockerfile that `build` names, when they are in this project.
fn built_from(node: &Node) -> Option<(String, String)> {
    let build = node.get("build")?;
    let word = |key: &str| build.get(key).and_then(Node::text);
    let context = build.text().or_else(|| word("context")).unwrap_or(".");
    if context.contains([':', '$']) || context.starts_with('/') {
        return None;
    }
    let dir = context.trim_start_matches("./").trim_end_matches('/');
    let dir = if dir == "." { "" } else { dir };
    let file = word("dockerfile").unwrap_or("Dockerfile");
    let mut file = match dir {
        "" => file.to_owned(),
        dir => format!("{dir}/{file}"),
    };
    one_line(&mut file);
    Some((dir.to_owned(), file))
}

/// The command the file gives the service, as a `run` line.
fn command(node: &Node, file: &File<'_>) -> Option<Expr> {
    let found = node.get("command")?;
    let line = match found.text() {
        Some(line) => line.to_owned(),
        None => {
            let word = |w: &str| match w.is_empty() || w.contains([' ', '\t', '"', ';', '&', '|']) {
                true => format!("'{w}'"),
                false => w.to_owned(),
            };
            let words = found.items().into_iter().filter_map(Node::text).map(word);
            words.collect::<Vec<_>>().join(" ")
        }
    };
    let line = Value::read(line.trim())
        .defaulted(&file.dotenv)
        .expr(&mut |t, _| Expr::from(t), &mut |_, _| {});
    (!line.is_empty()).then_some(line)
}

/// How a service that the file builds would be started here, each word of it to `arg`.
fn started(
    c: &Container,
    (node, file): (&Node, &File<'_>),
    port: u16,
    arg: &mut dyn FnMut(&str, String),
) {
    if !c.enabled {
        arg("enabled", "false".into());
    }
    let from = built_from(node);
    let run = command(node, file).map_or_else(
        || match &from {
            Some((_, file)) => {
                format!("\"\" # the command that starts it: what {file} runs, without the image")
            }
            None => "\"\" # the command that starts it".into(),
        },
        |line| line.hcl(),
    );
    arg("run", run);
    if let Some((dir, _)) = from.filter(|(dir, _)| !dir.is_empty()) {
        arg("dir", quote(&dir));
    }
    if port > 0 {
        arg(
            "port",
            format!("{port} # doze listens here; the program listens on $PORT"),
        );
    }
    if !c.ready.is_empty() && !c.ready.starts_with("exec(") {
        arg("ready", c.ready.clone());
    }
}

/// The draft of the service `name`; `None` when the file sets nothing that the app found under its name could need.
pub(super) fn of(
    file: &File<'_>,
    (name, node, code): (&str, &Node, Code),
    port: ports::Port,
    links: &mut Links,
) -> Option<Draft> {
    let label = crate::files::slug(name);
    let p = Planned {
        name,
        node,
        label: label.clone(),
        recipe: None,
        image: String::new(),
        enabled: !service::of_a_profile(node),
        port,
        code: Some(code),
    };
    let after = service::after(&p, links);
    let mut c = service::container(file, &p, after, links, &mut BTreeSet::new());
    let port = p.port.fronted();
    // doze gives an app its $PORT.
    c.env.retain(|(k, _)| k != "PORT");
    let nothing = c.env.is_empty() && c.env_file.is_none() && c.after.is_empty();
    let mut b = String::new();
    if code == Code::Built {
        c.remarks.iter_mut().for_each(one_line);
        for r in &c.remarks {
            let _ = writeln!(b, "# {r}");
        }
    } else if nothing {
        return None;
    }
    let _ = writeln!(b, "app {} {{", quote(&label));
    let mut arg = |name: &str, value: String| {
        let _ = writeln!(b, "  {name} = {value}");
    };
    if code == Code::Built {
        started(&c, (node, file), port, &mut arg);
    }
    if let Some(from) = &c.env_file {
        arg("env_file", from.hcl());
    }
    if !c.after.is_empty() {
        arg("after", format!("[{}]", c.after.join(", ")));
    }
    c.write_env(&mut b);
    b.push('}');
    let (why, said) = words(file.name, name, code, &label, node.get("command").is_some());
    Some(Draft {
        service: name.to_owned(),
        why,
        said,
        block: String::from_utf8_lossy(&doze_hcl::fmt::format(b.as_bytes())).into_owned(),
    })
}

fn words(file: &str, name: &str, code: Code, label: &str, runs: bool) -> (String, String) {
    match code {
        Code::Built => {
            let next = match runs {
                true => "see that `run` starts it here, and take the # away",
                false => "write the command that starts it in `run`, and take the # away",
            };
            let builds =
                format!("{file} builds {name} from this project's code, and doze builds no image");
            (
                format!("{builds}. This is what the file says of it, as an app: {next}"),
                format!(
                    "{builds}. It is in there as an app, commented out, with what the file sets for it: {next}"
                ),
            )
        }
        Code::Found => (
            format!(
                "{file}'s {name} is the app {label} below. This is what the file sets for it: copy what it needs"
            ),
            format!(
                "{file}'s {name} is the app {label}: what the file sets for it is in a comment above it, so copy what it needs"
            ),
        ),
    }
}
