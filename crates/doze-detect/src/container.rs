//! A `container` block: what is in it, and how it is written. `doze init` fills one from a Compose file's service or
//! from a recipe, and both are written by [`Container::render`].

use crate::expr::Expr;
use crate::recipes::{self, Attr, Kept, Recipe};
use crate::render::quote;
use std::fmt::Write as _;

/// One `container` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub name: String,
    /// Why it is here: the first comment above the block.
    pub why: String,
    /// What the block does not carry, or does in another way: the comments under it.
    pub remarks: Vec<String>,
    /// The protocol it speaks (a recipe's), or empty.
    pub(crate) speaks: &'static str,
    /// An app that reads it waits for the project's migration.
    pub(crate) database: bool,
    pub(crate) image: Expr,
    /// The port inside it; 0 for none.
    pub port: u16,
    /// Where it is fronted on this machine when that is another port; else 0.
    pub host_port: u16,
    pub(crate) udp: bool,
    pub beside: Vec<SidePort>,
    pub(crate) env: Vec<(String, Expr)>,
    pub(crate) env_file: Option<Expr>,
    pub(crate) entrypoint: Vec<Expr>,
    pub(crate) command: Vec<Expr>,
    /// The `ready` expression; empty leaves the question to the image.
    pub(crate) ready: String,
    pub(crate) ready_timeout: String,
    /// How a client reaches it, `$HOST` and `$PORT` in it; `None` when it is http or not known.
    pub(crate) url: Option<Expr>,
    pub(crate) volumes: Vec<Volume>,
    pub(crate) mounts: Vec<Mount>,
    pub(crate) user: Option<Expr>,
    pub(crate) workdir: String,
    pub(crate) platform: String,
    pub(crate) init: Option<bool>,
    /// Its `sleep`; empty for the stack's own.
    pub(crate) sleep: &'static str,
    pub(crate) enabled: bool,
    /// References of `after`.
    pub(crate) after: Vec<String>,
}

/// A port of a block beside its main one: `port "web" { … }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidePort {
    pub name: String,
    /// The port inside the container.
    pub port: u16,
    /// Where it is on this machine when that is another port; else 0.
    pub host_port: u16,
    pub(crate) udp: bool,
}

impl SidePort {
    /// The port it takes on this machine.
    pub fn fronted(&self) -> u16 {
        match self.host_port {
            0 => self.port,
            host => host,
        }
    }
}

/// Said where a volume would be, when the image's name does not say its version.
pub(crate) const NO_VERSION: &str = "its data has no volume: where it is kept depends on the version, which the image's name does not say; name a tag (postgres:18), or write the volume";

/// A volume the engine keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Volume {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) read_only: bool,
}

/// A file or a folder of this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mount {
    pub(crate) source: Expr,
    pub(crate) path: String,
    pub(crate) read_only: bool,
}

impl Mount {
    /// Whether it reads as a folder that the container fills: in the project, written to, and not named like a file.
    /// Docker makes such a one when it is not there; doze does when its block says so.
    fn makes(&self) -> bool {
        let last = |p: &str| p.rsplit('/').next().unwrap_or_default().to_owned();
        let source = self.source.literal().filter(|s| s.starts_with("./"));
        !self.read_only
            && source.is_some_and(|s| !last(s).contains('.'))
            && !last(&self.path).contains('.')
    }
}

impl Container {
    /// A block with an image and nothing else.
    pub(crate) fn bare(name: &str, image: &str) -> Container {
        Container {
            name: name.to_owned(),
            why: String::new(),
            remarks: Vec::new(),
            speaks: "",
            database: false,
            image: Expr::from(image),
            port: 0,
            host_port: 0,
            udp: false,
            beside: Vec::new(),
            env: Vec::new(),
            env_file: None,
            entrypoint: Vec::new(),
            command: Vec::new(),
            ready: String::new(),
            ready_timeout: String::new(),
            url: None,
            volumes: Vec::new(),
            mounts: Vec::new(),
            user: None,
            workdir: String::new(),
            platform: String::new(),
            init: None,
            sleep: "",
            enabled: true,
            after: Vec::new(),
        }
    }

    /// A new block of `recipe`, with a development login where the image has one. `image` is the recipe's own, or
    /// another it holds for.
    pub fn fresh(recipe: &Recipe, name: &str, image: &str) -> Container {
        let env: Vec<(String, Expr)> = recipe
            .env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Expr::from(*v)))
            .collect();
        let notes = [recipe.note, recipe.ready_note];
        let mut remarks: Vec<String> = notes
            .into_iter()
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .collect();
        let volumes = match recipe.kept(image, true) {
            Kept::At { path, .. } => vec![Volume {
                name: "data".into(),
                path: path.into(),
                read_only: false,
            }],
            Kept::Nowhere => Vec::new(),
            Kept::Unknown => {
                remarks.push(NO_VERSION.into());
                Vec::new()
            }
        };
        let beside = recipe.beside.filter(|b| b.is_in(image));
        let beside = beside.map(|b| SidePort {
            name: b.name.into(),
            port: b.port,
            host_port: 0,
            udp: false,
        });
        Container {
            beside: beside.into_iter().collect(),
            speaks: recipe.speaks,
            database: recipe.database,
            port: recipe.port,
            ready: recipe.ready_for(&env),
            ready_timeout: recipe.ready_timeout.into(),
            sleep: recipe.sleep,
            url: recipe.url(&env, None),
            command: recipe.command.iter().map(|w| Expr::from(*w)).collect(),
            env,
            volumes,
            remarks,
            enabled: recipe.pulls(),
            ..Container::bare(name, image)
        }
    }

    /// The ports it takes on this machine beside [`Container::fronted`].
    pub(crate) fn fronted_beside(&self) -> impl Iterator<Item = u16> {
        self.beside.iter().map(SidePort::fronted)
    }

    /// The port it takes on this machine; 0 for none.
    pub(crate) fn fronted(&self) -> u16 {
        if self.host_port > 0 {
            self.host_port
        } else {
            self.port
        }
    }

    /// Whether `container.<name>.url` says how to reach it: the block writes its own, or it speaks http.
    pub(crate) fn has_url(&self) -> bool {
        self.port > 0
            && (self.url.is_some()
                || recipes::speaking(self.speaks).is_some_and(|r| r.scheme.is_empty()))
    }

    /// How an app reads it, as `(variable, reference)`: by the variable its protocol usually has, else by its name.
    /// `None` when it has no port.
    pub fn wiring(&self) -> Option<(String, String)> {
        let usual = recipes::speaking(self.speaks).and_then(|r| r.vars.first());
        let name = self.name.replace('-', "_").to_uppercase();
        let refer = |attr: &str| format!("container.{}.{attr}", self.name);
        match usual {
            _ if self.port == 0 => None,
            Some((var, attr)) if *attr != Attr::Url || self.has_url() => {
                Some(((*var).to_owned(), refer(attr.word())))
            }
            _ if self.has_url() => Some((format!("{name}_URL"), refer("url"))),
            _ => Some((format!("{name}_ADDR"), refer("address"))),
        }
    }

    /// The block, laid out as `doze fmt` lays it out, with its remarks above it when `remarks` is true (`why` is the
    /// caller's to write).
    pub fn render(&self, remarks: bool) -> String {
        let mut b = String::new();
        if remarks {
            for r in &self.remarks {
                let _ = writeln!(b, "# {r}");
            }
        }
        let _ = writeln!(b, "container {} {{", quote(&self.name));
        let mut arg = |name: &str, value: String| {
            let _ = writeln!(b, "  {name} = {value}");
        };
        if !self.enabled {
            arg("enabled", "false".into());
        }
        arg("image", self.image.hcl());
        if self.port > 0 {
            arg("port", self.port.to_string());
        }
        if self.host_port > 0 {
            arg("host_port", self.host_port.to_string());
        }
        if self.udp {
            arg("protocol", quote("udp"));
        }
        self.process(&mut arg);
        if !self.ready.is_empty() {
            arg("ready", self.ready.clone());
        }
        if !self.ready_timeout.is_empty() {
            arg("ready_timeout", quote(&self.ready_timeout));
        }
        if let Some(url) = &self.url {
            arg("url", url.hcl());
        }
        if !self.sleep.is_empty() {
            arg("sleep", quote(self.sleep));
        }
        if !self.after.is_empty() {
            arg("after", format!("[{}]", self.after.join(", ")));
        }
        self.maps(&mut b);
        b.push('}');
        String::from_utf8_lossy(&doze_hcl::fmt::format(b.as_bytes())).into_owned()
    }

    /// What it runs and as whom.
    fn process(&self, arg: &mut dyn FnMut(&str, String)) {
        let list = |words: &[Expr]| {
            let words: Vec<String> = words.iter().map(Expr::hcl).collect();
            format!("[{}]", words.join(", "))
        };
        if !self.platform.is_empty() {
            arg("platform", quote(&self.platform));
        }
        if !self.entrypoint.is_empty() {
            arg("entrypoint", list(&self.entrypoint));
        }
        if !self.command.is_empty() {
            arg("command", list(&self.command));
        }
        if let Some(user) = &self.user {
            arg("user", user.hcl());
        }
        if !self.workdir.is_empty() {
            arg("workdir", quote(&self.workdir));
        }
        if let Some(init) = self.init {
            arg("init", init.to_string());
        }
        if let Some(file) = &self.env_file {
            arg("env_file", file.hcl());
        }
    }

    /// Its variables.
    pub(crate) fn write_env(&self, b: &mut String) {
        if self.env.is_empty() {
            return;
        }
        b.push_str("\n  env = {\n");
        for (k, v) in &self.env {
            let _ = writeln!(b, "    {} = {}", key(k), v.hcl());
        }
        b.push_str("  }\n");
    }

    /// Its other ports, variables, volumes and mounts.
    fn maps(&self, b: &mut String) {
        for p in &self.beside {
            let _ = write!(b, "\n  port {} {{\n    port = {}\n", quote(&p.name), p.port);
            if p.host_port > 0 {
                let _ = writeln!(b, "    host_port = {}", p.host_port);
            }
            if p.udp {
                let _ = writeln!(b, "    protocol = \"udp\"");
            }
            b.push_str("  }\n");
        }
        self.write_env(b);
        let read_only = |ro: bool| if ro { "    read_only = true\n" } else { "" };
        for v in &self.volumes {
            let _ = write!(
                b,
                "\n  volume {} {{\n    path = {}\n{}  }}\n",
                quote(&v.name),
                quote(&v.path),
                read_only(v.read_only)
            );
        }
        for m in &self.mounts {
            let _ = write!(
                b,
                "\n  mount {{\n    source = {}\n    path = {}\n{}{}  }}\n",
                m.source.hcl(),
                quote(&m.path),
                read_only(m.read_only),
                if m.makes() { "    create = true\n" } else { "" }
            );
        }
    }
}

/// A variable's name as a map's key: bare when it is an identifier.
fn key(name: &str) -> String {
    let mut chars = name.chars();
    let bare = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !matches!(name, "for" | "null" | "true" | "false" | "if" | "in");
    if bare { name.to_owned() } else { quote(name) }
}

/// The value `env` gives the first of `names` it has.
fn said<'e>(env: &'e [(String, Expr)], names: &[&str]) -> Option<&'e Expr> {
    names
        .iter()
        .find_map(|n| env.iter().find(|(k, _)| k == n))
        .map(|(_, v)| v)
        .filter(|v| !v.is_empty())
}

impl Recipe {
    /// The `ready` expression for a container with these variables. A user that is not written out is read by the
    /// probe itself, which runs with the container's variables.
    pub(crate) fn ready_for(&self, env: &[(String, Expr)]) -> String {
        let set = |(name, value): &(&str, &str)| {
            said(env, &[name]).and_then(Expr::literal) == Some(*value)
        };
        if !self.ready_with.is_empty() && !self.ready_with.iter().any(set) {
            return "tcp()".into();
        }
        if !self.ready.contains("{user}") {
            return self.ready.to_owned();
        }
        let login = self.login.unwrap_or_default();
        let plain = |u: &str| {
            u.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        };
        let named = |names: &[&'static str]| {
            let set = |n: &&'static str| said(env, &[*n]).is_some();
            let first = names.iter().copied().find(set);
            first.or(names.first().copied()).unwrap_or_default()
        };
        let password = match said(env, login.user) {
            Some(_) => named(login.password),
            None => named(login.admin_password),
        };
        let user = match said(env, login.user) {
            None => login.admin.to_owned(),
            Some(u) => match u.literal().filter(|u| plain(u)) {
                Some(u) => u.to_owned(),
                None => format!(
                    "\\\"${}\\\"",
                    login.user.first().copied().unwrap_or_default()
                ),
            },
        };
        self.ready
            .replace("{user}", &user)
            .replace("{password}", &format!("\\\"${password}\\\""))
    }

    /// Its URL for a container with these variables, `password` for one that takes it from its command. `None` when
    /// it speaks http, whose address needs no help.
    pub(crate) fn url(&self, env: &[(String, Expr)], password: Option<&Expr>) -> Option<Expr> {
        if self.scheme.is_empty() {
            return None;
        }
        let mut url = Expr::from(format!("{}://", self.scheme).as_str());
        let login = self.login.unwrap_or_default();
        let user = said(env, login.user);
        let admin = Expr::from(login.admin);
        let (user, password) = match (user, password) {
            (None, Some(p)) => (None, Some(p)),
            (Some(u), _) => (Some(u), said(env, login.password)),
            (None, None) if login.admin_password.is_empty() => {
                (Some(&admin), said(env, login.password))
            }
            (None, None) => (Some(&admin), said(env, login.admin_password)),
        };
        let user = user.filter(|u| !u.is_empty());
        let signed_in = user.is_some() || password.is_some();
        if let Some(u) = user {
            url.push(u.url_encoded());
        }
        if let Some(p) = password {
            url.push_text(":");
            url.push(p.url_encoded());
        }
        url.push_text(if signed_in {
            "@$HOST:$PORT"
        } else {
            "$HOST:$PORT"
        });
        let database = said(env, login.database).or(user.filter(|_| login.database_is_user));
        let query = if signed_in || !login.query_with_login {
            login.query
        } else {
            ""
        };
        if let Some(d) = database {
            url.push_text("/");
            url.push(d.url_encoded());
        } else if !query.is_empty() {
            url.push_text("/");
        }
        url.push_text(query);
        Some(url)
    }
}
