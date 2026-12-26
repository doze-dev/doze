//! Favourites: the stacks and pages a person starred, at most [`MOST`], which the menu bar lists above everything that
//! is only running. A page is one service's address in the browser. The app keeps the list with its other preferences
//! (`prefs.json`, `favourites`); this module says what the list may hold and what each of them is now.
//!
//! Pressing a starred page wakes what sleeps behind it, because the address itself does (the front door starts the
//! service on the connection). An address does not start a stack that is down, so there the menu opens doze instead.

use doze_control::InstanceView;
use doze_display as words;
use serde::{Deserialize, Serialize};

use crate::StackKey;
use crate::view::StackView;

/// How many there can be.
pub const MOST: usize = 5;

/// One of them, as it is kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Favourite {
    /// The stack's key (its state folder).
    pub key: String,
    /// The stack's name when it was starred, to name it by once the stack is gone.
    #[serde(default)]
    pub stack: String,
    /// The service whose page it is; empty for the stack itself.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub service: String,
}

impl Favourite {
    /// The stack `st`, or the page of its `service`.
    #[must_use]
    pub fn of(st: &StackView, service: &str) -> Favourite {
        Favourite {
            key: st.key.dir().to_string_lossy().into_owned(),
            stack: st.name.clone(),
            service: service.to_owned(),
        }
    }

    /// The same star, whatever the stack is called now.
    #[must_use]
    pub fn same(&self, other: &Favourite) -> bool {
        self.key == other.key && self.service == other.service
    }

    /// `market storefront`, or `market`.
    #[must_use]
    pub fn name(&self, stacks: &[StackView]) -> String {
        let stack = self.stack_in(stacks).map_or(&self.stack, |s| &s.name);
        let stack = if stack.is_empty() { "a stack" } else { stack };
        if self.service.is_empty() {
            stack.to_owned()
        } else {
            format!("{stack} {}", self.service)
        }
    }

    fn stack_in<'a>(&self, stacks: &'a [StackView]) -> Option<&'a StackView> {
        let key = StackKey::new(&self.key);
        stacks.iter().find(|s| s.key == key)
    }
}

/// Whether `f` is starred.
#[must_use]
pub fn has(list: &[Favourite], f: &Favourite) -> bool {
    list.iter().any(|x| x.same(f))
}

/// There are [`MOST`] already: one has to be taken away first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Full;

/// The list with `f` starred, last; unchanged when it already is.
///
/// # Errors
/// [`Full`] when there are [`MOST`] already.
pub fn add(list: &[Favourite], f: Favourite) -> Result<Vec<Favourite>, Full> {
    if has(list, &f) {
        return Ok(list.to_vec());
    }
    if list.len() >= MOST {
        return Err(Full);
    }
    Ok(list.iter().cloned().chain([f]).collect())
}

/// The list without `f`.
#[must_use]
pub fn remove(list: &[Favourite], f: &Favourite) -> Vec<Favourite> {
    list.iter().filter(|x| !x.same(f)).cloned().collect()
}

/// What a favourite is now.
#[derive(Debug, Clone, PartialEq)]
pub enum Place<'a> {
    /// A stack doze knows, running or not.
    Stack(&'a StackView),
    /// A page that opens, at `url`; `trouble`: what is wrong with its service (`crashing`, `failed`).
    Page {
        st: &'a StackView,
        url: String,
        trouble: Option<&'static str>,
    },
    /// A page nothing answers for now: its stack is down or still connecting, or its service is turned off.
    Shut(&'a StackView),
    /// The stack or the service is not there any more, and how.
    Gone(&'static str),
}

/// What `f` is among `stacks`. Whether a stopped stack's folder is still there is looked at on disk.
#[must_use]
pub fn place<'a>(f: &Favourite, stacks: &'a [StackView]) -> Place<'a> {
    let Some(st) = f.stack_in(stacks) else {
        return Place::Gone("the stack is gone");
    };
    if !st.running && !crate::library::missing_files(&st.dir).is_empty() {
        return Place::Gone("the stack is gone");
    }
    if f.service.is_empty() {
        return Place::Stack(st);
    }
    // Only a daemon that answers and has said its services can say that one is gone.
    if !st.running || !st.link.is_live() || st.instances.is_empty() {
        return Place::Shut(st);
    }
    let Some(v) = st.instance(&f.service) else {
        return Place::Gone("the service is gone");
    };
    match page_of(v) {
        None => Place::Gone("the service has no page"),
        Some(_) if v.disabled || v.paused => Place::Shut(st),
        Some(url) => Place::Page {
            st,
            url,
            trouble: trouble(v),
        },
    }
}

fn trouble(v: &InstanceView) -> Option<&'static str> {
    let w = crate::convert::instance(v);
    words::troubled(&w).then(|| words::look(&w).word())
}

/// The page a browser opens for a service: what its daemon says opens, or, from a daemon older than that field, its
/// https address or an app's name and port. `None` for a database, a queue or a task.
#[must_use]
pub fn page_of(v: &InstanceView) -> Option<String> {
    if v.kind == "task" {
        return None;
    }
    if !v.open_url.is_empty() {
        return Some(v.open_url.clone());
    }
    if !v.https.is_empty() {
        return Some(v.https.clone());
    }
    // A daemon that made the address said what opens: nothing.
    if v.kind != "app" || v.domain.is_empty() || !v.address.is_empty() {
        return None;
    }
    let w = crate::convert::instance(v);
    let r = words::reach(&w)?;
    r.addr
        .starts_with("http")
        .then(|| format!("{}{}", r.addr, r.port.unwrap_or("")))
}

/// The page to open a running stack at: the first https address, else the first app's.
#[must_use]
pub fn page_of_stack(st: &StackView) -> Option<String> {
    let https = st.instances.iter().find(|v| !v.https.is_empty());
    https.map(|v| v.https.clone()).or_else(|| {
        st.instances
            .iter()
            .filter(|v| v.kind == "app")
            .find_map(page_of)
    })
}

#[cfg(test)]
mod tests;
