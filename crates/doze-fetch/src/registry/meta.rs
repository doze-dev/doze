//! A module's `meta.yaml`: the documentation the registry site renders and `doze modules docs` prints, as
//! `doze-module-release` (and Go's `dzm meta` before it) writes it from the module's own manifest. It is prose, not
//! signed, and doze never runs anything because of it: what decides what runs is the signed index. Its `client` is
//! shown (docs, the app) but `doze connect` takes the client from the signed module's own hello.

use super::yaml::{self, YamlError, get, text, texts};
use doze_module_proto::msg::hints::{ClientCommand, Detect};
use doze_order::Keyed;
use serde::Serialize;
use std::collections::BTreeMap;
use yaml_rust2::Yaml;
use yaml_rust2::yaml::Hash;

/// One argument a block takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Arg {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub required: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub default: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub desc: String,
    /// The first module version that takes it, when it arrived later.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub since: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub until: String,
}

/// A nested block type and its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlockDoc {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub desc: String,
    pub arguments: Vec<Arg>,
}

/// The documentation of one module.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Meta {
    pub title: String,
    pub tagline: String,
    pub category: String,
    pub engine: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    pub example: String,
    pub description: String,
    pub homepage: String,
    pub arguments: Vec<Arg>,
    pub blocks: Vec<BlockDoc>,
    /// The instance label the example uses (`doze add` and `doze init` name a new block with it).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// The `version` written when none is named.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub default_version: String,
    /// The module's shell client as the unsigned meta.yaml states it, for display only (`doze connect` runs the one
    /// the signed module's hello gives); none means no shell is offered.
    #[serde(skip)]
    pub client: Option<ClientCommand>,
    /// How a project shows it uses the engine (`doze init`, the app's empty folder); none means it is never guessed.
    #[serde(skip)]
    pub detect: Option<Detect>,
}

/// A published example as a doze.hcl has it. A module released before 0.3.0 leaves out the word `module`, and doze refuses
/// the block then.
fn as_doze_hcl(example: String) -> String {
    match example.trim_start().starts_with("module ") || example.trim().is_empty() {
        true => example,
        false => format!("module {}", example.trim_start()),
    }
}

// fuzz:parser fuzz_meta
/// Reads a module's documentation.
pub fn parse(src: &str) -> Result<Meta, YamlError> {
    let h = yaml::mapping(src)?;
    let config = yaml::sub(&h, "config")?;
    Ok(Meta {
        title: text(&h, "title"),
        tagline: text(&h, "tagline"),
        category: text(&h, "category"),
        engine: text(&h, "engine"),
        port: get(&h, "port").as_i64().and_then(|p| u16::try_from(p).ok()),
        example: as_doze_hcl(text(&h, "example")),
        description: text(&h, "description"),
        homepage: text(&h, "homepage"),
        arguments: config.map(args).unwrap_or_default(),
        blocks: config
            .and_then(|c| get(c, "blocks").as_vec())
            .map(|bs| bs.iter().filter_map(Yaml::as_hash).map(block).collect())
            .unwrap_or_default(),
        label: text(&h, "exampleLabel"),
        default_version: text(&h, "defaultVersion"),
        client: get(&h, "client")
            .as_hash()
            .map(client)
            .filter(|c| !c.program.is_empty()),
        detect: get(&h, "detect").as_hash().map(detect),
    })
}

fn strings_map(h: &Hash, key: &str) -> BTreeMap<String, String> {
    get(h, key)
        .as_hash()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((yaml::scalar(k)?, yaml::scalar(v)?)))
                .keyed()
        })
        .unwrap_or_default()
}

fn client(h: &Hash) -> ClientCommand {
    ClientCommand {
        program: text(h, "program"),
        args: texts(h, "args"),
        env: strings_map(h, "env"),
        fallbacks: texts(h, "fallbacks"),
    }
}

fn detect(h: &Hash) -> Detect {
    let packages = get(h, "packages")
        .as_hash()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| {
                    // One package may be written without the list around it.
                    let names = match v {
                        Yaml::Array(a) => a.iter().filter_map(yaml::scalar).collect(),
                        one => vec![yaml::scalar(one)?],
                    };
                    Some((yaml::scalar(k)?, names))
                })
                .keyed()
        })
        .unwrap_or_default();
    Detect {
        packages,
        images: texts(h, "images"),
        env: strings_map(h, "env"),
    }
}

fn args(h: &Hash) -> Vec<Arg> {
    get(h, "arguments")
        .as_vec()
        .map(|v| v.iter().filter_map(Yaml::as_hash).map(arg).collect())
        .unwrap_or_default()
}

fn arg(a: &Hash) -> Arg {
    Arg {
        name: text(a, "name"),
        ty: text(a, "type"),
        required: get(a, "required").as_bool() == Some(true),
        default: text(a, "default"),
        desc: text(a, "desc"),
        since: text(a, "since"),
        until: text(a, "until"),
    }
}

fn block(b: &Hash) -> BlockDoc {
    BlockDoc {
        name: text(b, "name"),
        label: text(b, "label"),
        desc: text(b, "desc"),
        arguments: args(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The module contract grows (`client`, `detect`, …): a document with fields this doze does not read still parses,
    /// and what it does read is intact. The cache keeps the published bytes as they are, so a newer reader finds them.
    #[test]
    fn fields_this_doze_does_not_read_are_left_alone() {
        let src = "title: Viewdb\ntagline: kv\ncategory: cache\nengine: viewdb\nport: 6379\nexample: 'viewdb \"cache\" {}'\n\
                   client:\n  program: viewdb-cli\n  args: [-p, '{port}']\n\
                   detect:\n  packages:\n    npm: [ioredis, redis]\n  images: [viewdb/viewdb]\n\
                   exampleLabel: cache\nsomethingNew: {nested: [1, 2]}\n";
        let m = parse(src).unwrap();
        assert_eq!(
            (m.title.as_str(), m.engine.as_str(), m.port),
            ("Viewdb", "viewdb", Some(6379))
        );
        // Written without the word `module`, and shown as doze takes it; one written with it is left as it is.
        assert_eq!(m.example, "module viewdb \"cache\" {}");
        assert_eq!(as_doze_hcl(m.example.clone()), m.example);
        assert_eq!(as_doze_hcl(String::new()), "");
    }
}
