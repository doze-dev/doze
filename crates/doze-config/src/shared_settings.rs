//! What a container that projects share is: its name, which alone says which one it is, and its settings, which every
//! project that uses it must have the same (docs/containers.md). The settings are the block's as
//! doze.hcl has resolved them. They go to the daemon that runs it and into its record, and here is the one comparison
//! of two, for that daemon, the CLI and the app.
//!
//! An `env` holds passwords, so nothing here prints a value: not the `Debug`, not a refusal, not the comparison.

use crate::container::{self, words as w};
use crate::container_ports::{self, Main};
use crate::model::{Container, ContainerPort, Instance, Kind, Mount, Spec, Transport, Volume};
use doze_hcl::value::quote::go_quote;
use doze_oci::Reference;
use doze_order::{Distinct, Keyed, Order};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// How long a name may be: it is a label of an address.
pub(crate) const LONGEST: usize = 63;

/// A shared container as one project's doze.hcl asks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedContainer {
    pub name: String,
    pub settings: SharedSettings,
    /// The file `env_file` names, whose variables are among the settings; empty if none. For the warning that there is no
    /// such file: where a project keeps its variables is no setting.
    pub env_file: String,
    /// Why that file could not be read, though it is there: then nobody is asked for the container.
    pub unread: Option<String>,
}

/// The settings of a shared container.
///
/// The block's `url` is none of them: it says how one project's clients reach it, and in which database, so two projects
/// may well write two.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SharedSettings {
    /// The port it is reached at: the block's `host_port`, else its `port`; 0: none.
    port: u16,
    #[serde(with = "carried")]
    protocol: Transport,
    /// Its `port` blocks, by name; what a `url` in one says is one project's, as the block's own is.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ports: Vec<ContainerPort>,
    /// Its `env` has the variables of `env_file` too, and `env_file` is empty.
    container: Container,
}

/// The image, the port and the names of the variables: a command or a probe may have a password in it as well.
impl std::fmt::Debug for SharedSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedSettings")
            .field("image", &self.container.image)
            .field("port", &self.port)
            .field("env", &names(&self.container.env))
            .finish_non_exhaustive()
    }
}

/// The names of `env`, as they may be said.
fn names(env: &BTreeMap<String, String>) -> String {
    doze_os::dotenv::said(env.iter().map(|(k, v)| (k.as_str(), v.as_str())), "")
}

/// `protocol` as doze.hcl's word.
pub(crate) mod carried {
    use crate::model::Transport;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde gives a reference")]
    pub(crate) fn serialize<S: Serializer>(t: &Transport, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(t.word())
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Transport, D::Error> {
        let word = String::deserialize(d)?;
        Transport::from_word(&word)
            .ok_or_else(|| D::Error::custom("protocol is not one doze knows"))
    }
}

impl SharedSettings {
    /// The settings of the container block `i`, and why its `env_file` is not among them; `None` for any other block.
    pub(crate) fn of(i: &Instance) -> Option<(SharedSettings, Option<String>)> {
        let mut container = i.container()?.clone();
        if let Ok(image) = container.image.parse::<Reference>() {
            // Two spellings of one image are one setting.
            container.image = image.familiar();
        }
        let file = crate::container_env::from_file(&std::mem::take(&mut container.env_file));
        let mut env = file.vars;
        env.append(&mut container.env);
        container.env = env;
        container.unset_mounts.clear();
        container.volumes.order_by(|a, b| a.name.cmp(&b.name));
        container.mounts.order_by(|a, b| a.path.cmp(&b.path));
        let mut ports = i.ports.clone();
        ports.iter_mut().for_each(|p| p.url.clear());
        ports.order_by(|a, b| a.name.cmp(&b.name));
        let settings = SharedSettings {
            ports,
            port: i.port,
            protocol: i.protocol,
            container,
        };
        Some((settings, file.unread))
    }

    /// The image, as a person writes it.
    #[must_use]
    pub fn image(&self) -> &str {
        &self.container.image
    }

    /// The port it is reached at; 0: none.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Its ports beside [`Self::port`], by name.
    #[must_use]
    pub fn ports(&self) -> &[ContainerPort] {
        &self.ports
    }

    /// Its variables, those of the block's `env_file` among them.
    pub(crate) fn env(&self) -> &BTreeMap<String, String> {
        &self.container.env
    }

    /// The folders and files of this machine it mounts.
    pub(crate) fn mounts(&self) -> &[Mount] {
        &self.container.mounts
    }

    /// The volumes that `other` does not name, each with its path.
    #[must_use]
    pub fn volumes_not_in(&self, other: &SharedSettings) -> Vec<(String, String)> {
        let named = |v: &&Volume| other.container.volumes.iter().any(|o| o.name == v.name);
        let mine = self.container.volumes.iter().filter(|v| !named(v));
        mine.map(|v| (v.name.clone(), v.path.clone())).collect()
    }

    /// The settings that are not the same in `other`, by the names doze.hcl gives them, a variable of `env` by its own
    /// (`port`, `volume "data"`, `POSTGRES_PASSWORD`); empty when the two are the same.
    #[must_use]
    pub fn differs(&self, other: &SharedSettings) -> Vec<String> {
        // Taken apart with no `..`, so that a setting added to a container does not compile until it is compared here.
        let Container {
            image,
            port,
            env,
            env_file: _,
            command,
            entrypoint,
            ready,
            ready_timeout,
            stop_timeout,
            sleep,
            volumes,
            mounts,
            // One it starts without is not there, for `mounts` too.
            unset_mounts: _,
            platform,
            user,
            workdir,
            trust_doze_ca,
            init,
            host_port,
        } = &self.container;
        let o = &other.container;
        // Without a `host_port` it is reached at its `port`, which is compared.
        let held = |s: &SharedSettings| s.container.host_port.then_some(s.port);
        let one = [
            (w::IMAGE, *image != o.image),
            (w::PORT, *port != o.port),
            (
                w::HOST_PORT,
                *host_port != o.host_port || held(self) != held(other),
            ),
            (crate::protocol::WORD, self.protocol != other.protocol),
            (w::COMMAND, *command != o.command),
            (w::ENTRYPOINT, *entrypoint != o.entrypoint),
            (w::READY, *ready != o.ready),
            (w::READY_TIMEOUT, *ready_timeout != o.ready_timeout),
            (w::STOP_TIMEOUT, *stop_timeout != o.stop_timeout),
            (w::SLEEP, *sleep != o.sleep),
            (w::PLATFORM, *platform != o.platform),
            (w::USER, *user != o.user),
            (w::WORKDIR, *workdir != o.workdir),
            (w::TRUST_DOZE_CA, *trust_doze_ca != o.trust_doze_ca),
            (w::INIT, *init != o.init),
        ];
        let mut out: Vec<String> = one
            .into_iter()
            .filter(|(_, differs)| *differs)
            .map(|(name, _)| name.to_owned())
            .collect();
        out.extend(unlike(&self.ports, &other.ports, ContainerPort::title));
        out.extend(unlike(volumes, &o.volumes, |v: &Volume| {
            format!("{} {}", w::VOLUME, go_quote(&v.name))
        }));
        out.extend(unlike(mounts, &o.mounts, |m: &Mount| {
            format!("{} at {}", w::MOUNT, m.path)
        }));
        let names: BTreeSet<&String> = env.keys().chain(o.env.keys()).distinct();
        let changed = names.into_iter().filter(|n| env.get(*n) != o.env.get(*n));
        let may = |n: &String| {
            let values = [env.get(n), o.env.get(n)];
            values
                .iter()
                .flatten()
                .all(|v| doze_os::dotenv::may_be_said(n, v))
        };
        let (names, others): (Vec<_>, Vec<_>) = changed.partition(|n| may(n));
        out.extend(names.into_iter().cloned());
        // Never what such a line says, which may be a secret.
        out.extend((!others.is_empty()).then(|| doze_os::dotenv::UNSAID.to_owned()));
        out
    }

    /// Whether doze.hcl would have allowed them: for settings that came over a socket or from a record. An error says what
    /// is wrong, and quotes no variable's value.
    pub fn check(&self) -> Result<(), String> {
        let c = &self.container;
        container::check_image(&c.image)?;
        if !c.env_file.is_empty() {
            return Err("env_file is read where the block is, not here".into());
        }
        if c.port == 0 && self.port > 0 {
            return Err("host_port needs a port".into());
        }
        if c.port > 0 && self.port == 0 {
            return Err("a port that is reached nowhere".into());
        }
        if !c.host_port && self.port != c.port {
            return Err("it is reached at another port than its own, and has no host_port".into());
        }
        let main = Main {
            inside: c.port,
            port: self.port,
        };
        container_ports::check(main, &self.ports)?;
        if let Some(p) = &c.ready {
            crate::runspec::check_probe(p)?;
            if p.needs_port() && self.port == 0 {
                return Err(format!("ready = {}(…) needs a port to probe", p.kind));
            }
        }
        if c.ready_timeout.is_some_and(|t| t.is_zero()) {
            return Err("ready_timeout is not a duration".into());
        }
        let most = crate::runspec::MOST_STOP_TIMEOUT;
        if c.stop_timeout.is_some_and(|t| t.is_zero() || t > most) {
            return Err("stop_timeout is no duration of at most two minutes".into());
        }
        for (word, argv) in [(w::COMMAND, &c.command), (w::ENTRYPOINT, &c.entrypoint)] {
            if argv.as_ref().is_some_and(Vec::is_empty) {
                return Err(format!("{word} is empty"));
            }
        }
        let bad = |k: &String| k.is_empty() || k.contains(['=', '\0']);
        if c.env.keys().any(bad) {
            return Err("one of its variables has what is no name of a variable".into());
        }
        container::check_platform(&c.platform)?;
        container::check_workdir(&c.workdir)?;
        self.check_paths()
    }

    /// The part of [`SharedSettings::check`] about what is mounted.
    fn check_paths(&self) -> Result<(), String> {
        let c = &self.container;
        let mut taken = BTreeSet::new();
        let paths = c.volumes.iter().map(|v| &v.path);
        for path in paths.chain(c.mounts.iter().map(|m| &m.path)) {
            if !path.starts_with('/') {
                return Err(format!(
                    "{} is not a path inside the container",
                    go_quote(path)
                ));
            }
            if !taken.insert(path.trim_end_matches('/')) {
                return Err(format!("{path} is mounted twice"));
            }
        }
        let mut names = BTreeSet::new();
        for v in &c.volumes {
            if !container::volume_name(&v.name) {
                return Err(format!("{} is no name of a volume", go_quote(&v.name)));
            }
            if !names.insert(&v.name) {
                return Err(format!("volume {} is there twice", go_quote(&v.name)));
            }
        }
        match c
            .mounts
            .iter()
            .find(|m| !Path::new(&m.source).is_absolute())
        {
            Some(m) => Err(format!("{} is not a whole path", go_quote(&m.source))),
            None => Ok(()),
        }
    }

    /// The container block they are, called `name`: what the daemon that runs it plans. Refused when the name or a
    /// setting is none doze.hcl would have allowed.
    pub fn instance(&self, name: &str) -> Result<Instance, String> {
        if !valid_name(name) {
            return Err(format!("{} is {NOT_A_NAME}", go_quote(name)));
        }
        self.check()?;
        Ok(Instance {
            kind: Some(Kind::Container),
            ty: container::CONTAINER_ENGINE.into(),
            name: name.to_owned(),
            port: self.port,
            protocol: self.protocol,
            ports: self.ports.clone(),
            sleep: self.container.sleep,
            spec: Spec::Container(Box::new(self.container.clone())),
            enabled: true,
            ..Instance::default()
        })
    }

    /// Every setting with its value, for a print of the block.
    pub(crate) fn whole(&self) -> impl std::fmt::Debug + '_ {
        (self.port, self.protocol, &self.ports, &self.container)
    }
}

/// What `of` calls each of `mine` and `theirs` that is not in both, the same.
fn unlike<T: PartialEq>(mine: &[T], theirs: &[T], of: impl Fn(&T) -> String) -> Vec<String> {
    let by_name = |all: &[T]| -> BTreeMap<String, usize> {
        all.iter().enumerate().map(|(i, t)| (of(t), i)).keyed()
    };
    let (a, b) = (by_name(mine), by_name(theirs));
    let names: BTreeSet<&String> = a.keys().chain(b.keys()).distinct();
    names
        .into_iter()
        .filter(|n| {
            let here = a.get(*n).and_then(|i| mine.get(*i));
            here != b.get(*n).and_then(|i| theirs.get(*i))
        })
        .cloned()
        .collect()
}

/// Ends a sentence that names what somebody wrote for a name.
pub const NOT_A_NAME: &str = "not a name for a shared container: want a–z, 0–9 and -, at most 63, not starting or ending with -";

/// Whether a shared container may be called `name`.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    let letters = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (1..=LONGEST).contains(&name.len())
        && name.bytes().all(letters)
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// The name a shared container has when its block gives none: the last part of the image's name and its tag, `valkey-9`
/// for `valkey/valkey:9`. `None` when they make none: a digest alone, or more than fits.
#[must_use]
pub fn name_of(image: &str) -> Option<String> {
    let r: Reference = image.parse().ok()?;
    let familiar = r.familiar();
    let named = familiar.split('@').next().unwrap_or_default();
    let last = named.rsplit('/').next().unwrap_or_default();
    if familiar.contains('@') && !last.contains(':') {
        // Two digests of one name are two images, and would be one container.
        return None;
    }
    let mut name = String::new();
    for c in last.chars().map(|c| c.to_ascii_lowercase()) {
        match c {
            'a'..='z' | '0'..='9' => name.push(c),
            _ if name.is_empty() || name.ends_with('-') => {}
            _ => name.push('-'),
        }
    }
    let name = name.trim_end_matches('-');
    valid_name(name).then(|| name.to_owned())
}

#[cfg(test)]
#[path = "shared_settings_tests.rs"]
mod tests;
