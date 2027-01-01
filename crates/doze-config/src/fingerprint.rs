//! What a block and a stack-wide setting are and run with, hashed, so that a running daemon's record can be compared
//! with doze.hcl as it is now (Go's `Fingerprint` and `BlockFingerprints`).
//!
//! The rule: everything the daemon runs with is in a print, except a block's `url`, which has one of its own because an
//! edit to it alone needs no restart. So the structs are taken apart here with no `..`: a field added to one does not
//! compile until somebody has said whether it counts. What is inside a counted field is hashed from its `Debug`,
//! which has every field of it.
//!
//! Prints are only ever compared with prints from the same build, so they need not agree with Go's.

use crate::container_ports::Page;
use crate::model::{Config, ContainerPort, Instance, Kind, Spec};
use doze_order::{Distinct, Keyed, Order};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// A block's kind, type and fingerprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockPrint {
    pub kind: Kind,
    pub ty: String,
    pub fingerprint: String,
    /// The print of the block's `url`, empty without one: apart from `fingerprint`, because an edit to it alone needs
    /// no restart. A print, as a url may hold a password.
    pub url: String,
    /// What a module block has it make, by name (`bucket receipts`), to say which of them are new. Counted in `fingerprint`.
    pub makes: Vec<String>,
}

impl BlockPrint {
    /// Whether the two run the same thing: only their `url` may differ.
    #[must_use]
    pub fn runs_as(&self, other: &BlockPrint) -> bool {
        (self.kind, &self.ty, &self.fingerprint) == (other.kind, &other.ty, &other.fingerprint)
    }
}

/// The names whose print is not the same in both, or is in one of them only, in name order.
#[must_use]
pub fn differing(then: &BTreeMap<String, String>, now: &BTreeMap<String, String>) -> Vec<String> {
    let names: std::collections::BTreeSet<&String> = then.keys().chain(now.keys()).distinct();
    names
        .into_iter()
        .filter(|n| then.get(*n) != now.get(*n))
        .cloned()
        .collect()
}

/// The stack-wide settings whose print is another one now ([`Config::setting_prints`]), in name order. Every doze writes all
/// that it knows, so one that is in only one of the two is no edit: the other was written by a doze that knew less.
#[must_use]
pub fn changed_settings(
    then: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut names = differing(then, now);
    names.retain(|n| then.contains_key(n) && now.contains_key(n));
    names
}

fn print_of(text: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(text))
}

impl Instance {
    /// Its `url`, and that of each of its other ports; empty when none has one. Of several ports the order they are written
    /// in can say which is the page, and nothing else.
    fn urls(&self) -> String {
        let mut named: Vec<_> = self.ports.iter().filter(|p| !p.url.is_empty()).collect();
        named.order_by_key(|p| &p.name);
        let urls = named.into_iter().fold(self.url.clone(), |all, p| {
            format!("{all}\n{} {}", p.name, p.url)
        });
        match self.page(false) {
            Some(Page::Port(p)) if self.ports.len() > 1 => format!("{urls}\npage {}", p.name),
            _ => urls,
        }
    }

    /// What it is and what it runs with: every field but those named as left out below.
    pub fn fingerprint(&self) -> String {
        let Instance {
            // Said with its default, below.
            kind: _,
            ty,
            name,
            version,
            listen,
            port,
            protocol,
            ports,
            domains,
            cert,
            key,
            spec,
            deps,
            enabled,
            after,
            refs,
            sleep,
            no_routes,
            body_print,
            // Counted with `body_print`.
            body_blocks: _,
            // What the module answers for the block, not what the file says: the shape pass, which is what is compared, has
            // no module to ask. Its version and its body are counted.
            hands_back: _,
            // How a client reaches it: nothing that runs. `BlockPrint::url` has its print.
            url: _,
            // Where the block is in the file: a block added above it does not change it.
            index: _,
            // The file's own words, for a tooltip; what they refer to is in `refs` and `after`.
            quotes: _,
            // How its secret texts are shown: what they are is in `spec`.
            shown: _,
            // The folder doze.hcl is in, as the reader spells it: another folder is another stack.
            dir: _,
        } = self;
        let mut deps: Vec<String> = deps
            .iter()
            .map(|d| format!("{}:{}", d.name, d.condition.as_str()))
            .collect();
        deps.order();
        let spec = match spec {
            // The shape pass: the module block's body as its print (an edit inside the block is a change).
            Spec::None => body_print.clone(),
            // Of a shared container its name and settings, whose own `Debug` leaves values out: the project asks for it
            // again when one changed.
            Spec::Shared(s) => format!("{} {:?}", s.name, s.settings.whole()),
            decoded => format!("{decoded:?}"),
        };
        let head = (self.kind().as_str(), ty, name, version, enabled);
        let mut ports: Vec<ContainerPort> = ports.iter().map(without_url).collect();
        ports.order_by_key(|p| p.inside);
        let reached = (listen, port, protocol, ports, domains, cert, key);
        let around = (deps, after, refs, sleep, no_routes);
        print_of(format!("{head:?}\n{reached:?}\n{around:?}\n{spec}"))
    }
}

/// Its `url` is with the block's in [`BlockPrint::url`].
fn without_url(p: &ContainerPort) -> ContainerPort {
    ContainerPort {
        url: String::new(),
        ..p.clone()
    }
}

fn without_names(d: &crate::model::Defaults) -> crate::model::Defaults {
    crate::model::Defaults {
        names: false,
        unnamed: None,
        ..d.clone()
    }
}

impl Config {
    /// Every block's print, by name.
    pub fn block_fingerprints(&self) -> BTreeMap<String, BlockPrint> {
        self.instances
            .iter()
            .map(|d| {
                (
                    d.name.clone(),
                    BlockPrint {
                        kind: d.kind(),
                        ty: d.ty.clone(),
                        fingerprint: d.fingerprint(),
                        url: match d.urls().as_str() {
                            "" => String::new(),
                            urls => print_of(urls),
                        },
                        makes: d.body_blocks.clone(),
                    },
                )
            })
            .keyed()
    }

    /// The print of each stack-wide setting, by its name in doze.hcl: what the daemon runs with that is no block's.
    pub fn setting_prints(&self) -> BTreeMap<String, String> {
        let Config {
            listen,
            home,
            data_dir,
            stack_name,
            defaults,
            tls,
            // Each has its own print ([`Self::block_fingerprints`]).
            instances: _,
            // The same blocks as written: what runs is their instance.
            services: _,
            tasks: _,
            containers: _,
            // Not run: a daemon that reads the file again takes them as they are then.
            outputs: _,
            output_order: _,
            // What `doze lint` says of the file.
            warnings: _,
            start_warnings: _,
            // Where the file is, as the reader spells it: another folder is another stack.
            path: _,
            dir: _,
            places: _,
            // Each is in the print of its block.
            moved_ports: _,
            // What it was read from, not what came out of it.
            inputs: _,
        } = self;
        [
            ("listen", format!("{listen:?}")),
            ("home", format!("{home:?}")),
            ("data_dir", format!("{data_dir:?}")),
            ("stack", format!("{stack_name:?}")),
            ("defaults", format!("{:?}", without_names(defaults))),
            // Not only doze.hcl decides them: the machine's setup does too.
            ("names", format!("{:?}", defaults.names)),
            ("tls", format!("{tls:?}")),
        ]
        .into_iter()
        .map(|(name, text)| (name.to_owned(), print_of(text)))
        .keyed()
    }
}
