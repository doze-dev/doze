//! Whether what a start is given leads to the stack at all. An instance is told addresses of others that it does not wait for:
//! of a need that is `lazy`, and of one that is switched off in doze.hcl. Nothing starts those first, so nothing would find
//! that another program has the port, and a migration would run against that program's data.
//!
//! | The other one                                        | The start                                                  |
//! |------------------------------------------------------|------------------------------------------------------------|
//! | is waited for                                        | its own start says it; asked before, when it had no port   |
//! | is `lazy`, or switched off, and its address is taken | refused, in the words of a need that could not start       |
//! | the same, and nobody else is there                   | goes on                                                    |
//!
//! Only the host knows who is at an address ([`Engine::ask_who_is_there`]); without one it is what [`Engine::unreachable`] says.

use crate::engine::Engine;
use crate::stack::{BoxFuture, Service, When};
use std::sync::{Arc, OnceLock};

/// Why the address of the named instance is not to be given to anybody now, after another try at having it; `None`: it is
/// the instance's, or nobody's.
pub type WhoIsThere = Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync>;

/// The host's answer, once set.
#[derive(Default)]
pub(crate) struct Hook(OnceLock<WhoIsThere>);

impl std::fmt::Debug for Hook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0.get() {
            Some(_) => "Hook(set)",
            None => "Hook(none)",
        })
    }
}

impl Engine {
    /// Has `f` say whose an address is from now on (once; a second call changes nothing).
    pub fn ask_who_is_there(&self, f: WhoIsThere) {
        let _ = self.inner.taken.0.set(f);
    }

    /// The first of what `svc` is told of whose address somebody else has, and who.
    pub(crate) async fn taken_from(&self, svc: &Service) -> Option<(String, String)> {
        let waited = |n: &str| {
            let mut its = svc.needs.iter().filter(|need| need.name == n);
            its.any(|need| need.when != When::Lazy)
        };
        let told = self.stack().nodes.get(&svc.name).map(|n| n.told.clone());
        let needs = svc.needs.iter().map(|n| n.name.clone());
        let mut asked = std::collections::BTreeSet::from([svc.name.clone()]);
        for name in needs.chain(told.unwrap_or_default()) {
            let known = self.unreachable(&name);
            if !asked.insert(name.clone())
                || self.outside(&name).is_some()
                || (waited(&name) && known.is_none())
            {
                continue;
            }
            let why = match self.inner.taken.0.get() {
                Some(f) => f(name.clone()).await,
                None => known,
            };
            if let Some(why) = why {
                return Some((name, why));
            }
        }
        None
    }
}
