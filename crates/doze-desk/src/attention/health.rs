//! A running instance's conditions (module protocol minor 6), one item each: a `bad` one red, a `warn` one yellow.
//! Its fixes are what the module offers: one of its actions (asked first, always), a restart, or its docs page; and
//! the instance's page. Health is not trouble: an instance with a condition is still awake, and an item here never
//! stands for a crash or a failed start (those are [`super::trouble`]'s).

use doze_display::{Check, Instance, Unwell};

use super::{Fix, FixKind, Item, Place};

/// One item per condition of `v`, while it runs; keyed `health:<key>/<instance>/<id>`, so a raise and its clear are
/// the same item coming and going.
pub(crate) fn health_items(stack: &str, key: &str, v: &Instance) -> Vec<Item> {
    if doze_display::unwell(v).is_none() {
        return Vec::new();
    }
    v.checks.iter().map(|c| item(stack, key, v, c)).collect()
}

fn item(stack: &str, key: &str, v: &Instance, c: &Check) -> Item {
    Item {
        id: format!("health:{key}/{}/{}", v.name, c.id),
        // Not now holds until what it says changes.
        print: format!("{}|{}", c.level.word(), c.title),
        red: c.level == Unwell::Bad,
        kind: "health",
        key: key.to_owned(),
        stack: stack.to_owned(),
        instance: v.name.clone(),
        // A button stands beside it.
        title: format!(
            "{}: {}",
            v.name,
            doze_display::without_command(&c.title, &v.name)
        ),
        detail: c.detail.clone(),
        fixes: fixes(c),
        show: Some(Place {
            key: key.to_owned(),
            page: "instance",
            instance: v.name.clone(),
            section: "",
        }),
        ..Item::default()
    }
}

/// The module's fix first (its action, else a restart), then its docs, then the page.
pub fn fixes(c: &Check) -> Vec<Fix> {
    let mut out = Vec::new();
    if !c.fix.is_empty() {
        let mut f = Fix::new(action_label(&c.fix), FixKind::Action).primary();
        f.text.clone_from(&c.fix);
        out.push(f);
    } else if c.restart {
        out.push(Fix::new("Restart", FixKind::Do).verb("restart").primary());
    }
    if !c.doc.is_empty() {
        let mut f = Fix::new("Docs", FixKind::Open);
        f.path.clone_from(&c.doc);
        out.push(f);
    }
    out.push(Fix::new("Open", FixKind::Show));
    out
}

/// An action's id as a button says it: `run_recovery` reads "Run recovery".
pub(crate) fn action_label(id: &str) -> String {
    let words = id.replace(['_', '-', '.'], " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
