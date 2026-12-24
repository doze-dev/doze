//! Where a stack keeps its state (Go's `paths.go`) and the `.doze` names its blocks get
//! (`DomainFor`, from `domains.go`).

use crate::files::path_string;
use crate::host::Host;
use crate::model::Config;
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};

/// The suffix every doze name ends in.
pub const DOMAIN_SUFFIX: &str = "doze";

/// Go's `filepath.Clean`: `.` and `..` resolved lexically, no trailing slash.
pub fn clean(p: &Path) -> PathBuf {
    let mut out: Vec<Component<'_>> = Vec::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir) => {}
                _ => out.push(c),
            },
            _ => out.push(c),
        }
    }
    if out.is_empty() {
        return PathBuf::from(".");
    }
    out.iter().collect()
}

/// Go's `filepath.Dir`: the folder of `p`, `.` for a bare name.
pub fn dir_of(p: &str) -> String {
    match Path::new(p).parent() {
        Some(d) if !d.as_os_str().is_empty() => path_string(&clean(d)),
        Some(_) => ".".into(),
        None => path_string(&clean(Path::new(p))),
    }
}

/// The absolute folder of `file` (a path as the load names it).
pub fn folder_of(host: &dyn Host, file: &str) -> String {
    path_string(&host.abs(Path::new(&dir_of(file))))
}

/// The `path` expression variable: `path.root` is the folder that holds the config, `path.dir` the folder of the file
/// that declares the expression. Discovery reads one folder, so the two are the same until a file can come from
/// another one.
pub fn variable(config_dir: &str) -> doze_hcl::Value {
    let text = || doze_hcl::Value::String(config_dir.to_owned());
    doze_hcl::Value::Object([("root".to_owned(), text()), ("dir".to_owned(), text())].into())
}

/// `p` against `base` when it is relative; an empty `p` stays empty.
pub fn against(base: &str, p: &str) -> String {
    if p.is_empty() || Path::new(p).is_absolute() {
        return p.to_owned();
    }
    path_string(&clean(&Path::new(base).join(p)))
}

/// The folder that holds the config: `path` itself if it is a folder, else its parent.
pub fn config_dir_of(host: &dyn Host, path: &str) -> String {
    if host.abs(Path::new(path)).is_dir() {
        return path.to_owned();
    }
    dir_of(path)
}

/// `<home>/projects/<slug>`'s slug: the config folder's name and a hash of its absolute path.
///
/// The config folder is the path itself when it is a folder (`-c <dir>`), else its parent; and it is the folder's
/// real path, symlinks resolved, so one project has one slug however it is spelled: from inside it (`/private/tmp/x`
/// on a Mac), `-c /tmp/x` and `-c /tmp/x/doze.hcl` all name the same state (#186). A folder that does not exist keeps
/// its lexical path.
pub fn project_slug(host: &dyn Host, config_path: &str) -> String {
    if config_path.is_empty() {
        return "default".into();
    }
    let abs = host.abs(Path::new(config_path));
    let root = if abs.is_dir() {
        abs.clone()
    } else {
        abs.parent().map_or_else(|| abs.clone(), Path::to_path_buf)
    };
    // Unix only: Windows canonical paths are verbatim (`\\?\C:\…`), which would move every slug there.
    let root = if cfg!(unix) {
        std::fs::canonicalize(&root).unwrap_or(root)
    } else {
        root
    };
    let sum = Sha256::digest(path_string(&root).as_bytes());
    let base = root
        .file_name()
        .map_or_else(|| "/".into(), |n| n.to_string_lossy().into_owned());
    let hash = hex::encode(sum);
    format!("{}-{}", sanitize_slug(&base), hash.get(..8).unwrap_or(""))
}

fn sanitize_slug(s: &str) -> String {
    let mut b = String::new();
    let mut prev_dash = false;
    for r in go_lower(s).chars() {
        if r.is_ascii_lowercase() || r.is_ascii_digit() {
            b.push(r);
            prev_dash = false;
        } else if !prev_dash {
            b.push('-');
            prev_dash = true;
        }
    }
    let out = b.trim_matches('-');
    if out.is_empty() {
        "project".into()
    } else {
        out.into()
    }
}

/// Go's `resolveHome`: `home`, else the machine's doze home ([`Host::doze_home`]); and the data folder under it. The
/// machine's is kept beside it, for the shared stack.
pub fn resolve_home(cfg: &mut Config, host: &dyn Host) -> Result<(), String> {
    let machine = host.doze_home();
    if cfg.home.is_empty() {
        cfg.home = path_string(machine.as_deref().ok_or_else(|| {
            "resolving home dir for default doze home: $HOME is not defined".to_owned()
        })?);
    }
    // With no home of the machine's to be had, the stack's own is the only one there is.
    cfg.machine_home = machine.map_or_else(|| cfg.home.clone(), |m| path_string(&m));
    if cfg.data_dir.is_empty() {
        cfg.data_dir = path_string(&clean(
            &Path::new(&cfg.home)
                .join("projects")
                .join(project_slug(host, &cfg.path)),
        ));
    }
    Ok(())
}

impl Config {
    /// The shared stack's folder: in the machine's doze home, never in a stack's own `home`, as there is one shared
    /// stack for each machine. The messages, `doze … --shared`, the name only it may have and whoever asks it for a
    /// container all mean this folder.
    #[must_use]
    pub fn shared_dir(&self) -> std::path::PathBuf {
        doze_projects::shared::dir(Path::new(&self.machine_home))
    }

    /// Where a block keeps its data: `<data_dir>/clusters/<name>`.
    pub fn cluster_dir(&self, name: &str) -> String {
        path_string(&clean(
            &Path::new(&self.data_dir).join("clusters").join(name),
        ))
    }

    /// The stack's name as a DNS label: `stack`, else the config folder's name.
    pub fn stack(&self) -> String {
        let n = if self.stack_name.is_empty() {
            Path::new(&self.dir)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            self.stack_name.clone()
        };
        let l = domain_label(&n);
        if l.is_empty() { "default".into() } else { l }
    }

    /// `<name>.<stack>.doze`.
    pub fn domain_for(&self, name: &str) -> String {
        format!("{}.{}.{DOMAIN_SUFFIX}", domain_label(name), self.stack())
    }
}

/// Go's `unicode.ToLower`: the simple case mapping, one character for one (`İ` is `i`; Rust's
/// full mapping adds a combining dot).
pub fn go_lower_char(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(one), None) => one,
        (Some(first), Some(_)) if first.is_ascii() => first,
        _ => c,
    }
}

/// Go's `strings.ToLower`.
pub fn go_lower(s: &str) -> String {
    s.chars().map(go_lower_char).collect()
}

/// A name as a DNS label: lower case, anything but letters and digits a dash, no dash at the ends.
pub fn domain_label(name: &str) -> String {
    let s: String = name
        .chars()
        .map(go_lower_char)
        .collect::<String>()
        .chars()
        .map(|r| {
            if r.is_ascii_lowercase() || r.is_ascii_digit() {
                r
            } else {
                '-'
            }
        })
        .collect();
    s.trim_matches('-').to_owned()
}

/// The stack's name as doze.hcl writes it, when it is a plain string (`stack = "shop"`): what a record made before the
/// first load is named. `None` for no `stack`, one that is an expression, or a file that does not parse.
pub fn stack_name(src: &str) -> Option<String> {
    let s = doze_hcl::syntax::Source::new(src);
    let body = doze_hcl::syntax::parse_body(&s).ok()?;
    body.get_attribute("stack").and_then(|a| match &a.value {
        hcl_edit::expr::Expression::String(v) => Some(v.value().clone()),
        _ => None,
    })
}

#[cfg(test)]
mod stack_name_tests {
    #[test]
    fn a_plain_stack_name_is_read() {
        assert_eq!(
            super::stack_name("stack = \"shop\"\n").as_deref(),
            Some("shop")
        );
        assert_eq!(super::stack_name("app \"a\" {\n  run = \"x\"\n}\n"), None);
        assert_eq!(super::stack_name("stack = var.x\n"), None);
        assert_eq!(super::stack_name("stack = \n"), None);
    }
}
