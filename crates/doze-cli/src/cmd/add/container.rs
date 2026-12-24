//! The `container` block `doze add` writes: a well-known image set up from doze-detect's table (`doze add postgres`),
//! or any image by its own name (`doze add ghcr.io/org/app:1`, or `doze add nginx --as container`). The registry is not asked: neither
//! needs it.

use super::{Added, Wiring, free_name, free_port, taken};
use crate::cli::setup::Add;
use crate::diag::{Diagnostic, ids};
use doze_config::model::Config;
use doze_detect::Container;
use doze_detect::recipes::{self, Recipe};
use doze_hcl::edit::Edit;

/// The block of `recipe`, at the version asked for.
pub(super) fn known(
    ed: &Edit,
    recipe: &Recipe,
    a: &Add,
    config: Option<&Config>,
) -> Result<Added, Diagnostic> {
    if recipe.image.is_empty() {
        let name = recipe.name;
        return Err(Diagnostic::new(
            ids::WAY_REFUSED,
            format!("doze has no image to run {name} from: its makers no longer publish one"),
        )
        .fix(format!(
            "name one you can pull: doze add <image> --as container · or install it: doze add {name} --as installed"
        )));
    }
    let name = a
        .name
        .clone()
        .unwrap_or_else(|| free_name(ed, recipe.label));
    let image = recipe.image_at(a.version.as_deref().unwrap_or_default());
    Ok(added(
        Container::fresh(recipe, &name, &image),
        a.port,
        config,
    ))
}

/// The block of an image named as it is pulled. One the table knows is set up; of any other, only its port is known,
/// when `--port` gives it.
pub(super) fn image(ed: &Edit, image: &str, a: &Add, config: Option<&Config>) -> Added {
    let image = match &a.version {
        Some(v) => format!("{}:{v}", untagged(image)),
        None => image.to_owned(),
    };
    if let Some((r, true)) = recipes::for_image(&image) {
        let name = a.name.clone().unwrap_or_else(|| free_name(ed, r.label));
        return added(Container::fresh(r, &name, &image), a.port, config);
    }
    let name = a.name.clone().unwrap_or_else(|| {
        let path = untagged(&image);
        free_name(
            ed,
            &doze_detect::slug(path.rsplit('/').next().unwrap_or(path)),
        )
    });
    let mut c = Container::bare(&name, &image);
    c.port = a.port.unwrap_or(0);
    if c.port == 0 {
        c.remarks.push(
            "doze does not know this image: write port = the port it listens on, so that apps can reach it".into(),
        );
    }
    added(c, None, config)
}

/// An image's name without its tag and digest. A colon before the last `/` is a registry's port.
fn untagged(image: &str) -> &str {
    let image = image.split('@').next().unwrap_or(image);
    match image.rsplit_once(':') {
        Some((name, tag)) if !tag.contains('/') => name,
        _ => image,
    }
}

/// What is said of the block `c`. `asked` is the port it is to have on this machine; without one it is the usual
/// port, or the next free one when names are off and another block has it.
fn added(mut c: Container, asked: Option<u16>, config: Option<&Config>) -> Added {
    // With names on, each container has an address of its own, so blocks share the usual port.
    let (port, port_moved) = match (asked, config.filter(|cfg| !cfg.defaults.names)) {
        (Some(p), _) => (p, String::new()),
        (None, Some(cfg)) => free_port(c.port, &taken(cfg, None)),
        (None, None) => (c.port, String::new()),
    };
    if port != c.port {
        c.host_port = port;
    }
    Added {
        file: String::new(),
        kind: "container".into(),
        module: String::new(),
        block: c.render(true),
        wiring: c.wiring().map(|(env, reference)| Wiring { env, reference }),
        name: c.name,
        written: false,
        port_moved,
        how: Vec::new(),
    }
}
