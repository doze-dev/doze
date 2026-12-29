//! Instances added to and removed from a running engine (Go's `AddInstance`, `RemoveInstance`): the stack is swapped
//! whole, checked as it was at build time, and the machine learns or forgets the name under the same lock.

use super::Engine;
use crate::error::{BuildError, Error};
use crate::events::Cause;
use crate::stack::{Kind, Service, Stack};
use crate::tasks::Node;
use std::sync::{Arc, PoisonError};

impl Engine {
    /// Adds `svc` to the running stack: its name new, its needs declared, no cycle. Nothing starts.
    pub fn add(&self, svc: Service) -> Result<(), BuildError> {
        let node = Node::of(&svc);
        self.add_declared(svc, node)
    }

    /// The same, for one whose declaration (`node`) says more than the service does: a need on what is disabled.
    pub fn add_declared(&self, svc: Service, node: Node) -> Result<(), BuildError> {
        self.update(|core| {
            let mut slot = self
                .inner
                .stack
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            let mut next = Stack::clone(&slot);
            let (name, task) = (svc.name.clone(), matches!(svc.kind, Kind::Task(_)));
            let ours = svc.as_outside().is_none();
            let policy = crate::process::declared_policy(&svc);
            next.services.push(svc);
            next.nodes.insert(name.clone(), node);
            crate::graph::check(&next)?;
            if ours {
                core.m.declare(&name, task);
                core.m.rests(&name, policy);
            }
            *slot = Arc::new(next);
            Ok(())
        })
    }

    /// A person has put right what held `name` back: its next start is not made to wait for those that failed.
    pub fn let_go(&self, name: &str) {
        self.update(|c| c.m.table_mut().let_go(name));
    }

    /// Removes `name` from the running stack: refused while another instance needs it; otherwise it is taken out of
    /// the run (stopped, and nothing starts it again) and forgotten. Its data, logs and pid records stay (the caller
    /// wipes what it was asked to).
    pub async fn remove(&self, name: &str) -> Result<(), Error> {
        self.service(name)?;
        let needed: Vec<String> = self
            .stack()
            .services
            .iter()
            .filter(|s| s.needs.iter().any(|n| n.name == name))
            .map(|s| s.name.clone())
            .collect();
        if !needed.is_empty() {
            return Err(Error::Failed(format!(
                "instance \"{name}\" is needed by {}; remove {} first",
                quoted(&needed),
                if needed.len() == 1 { "it" } else { "them" }
            )));
        }
        if self.outside(name).is_some() {
            return self.forget(name);
        }
        let was_off = self.get(name).is_some_and(|i| i.off);
        self.set_off(name, true).await?;
        let gone = match self.stop(name, Cause::Command).await {
            Ok(()) => self.forget(name),
            Err(e) => Err(e),
        };
        if gone.is_err() && !was_off {
            // Refused after all: it goes back into the run as it was.
            let _ = self.set_off(name, false).await;
        }
        gone
    }

    /// Forgets a stopped `name` under the lock, refused if something needs it now.
    fn forget(&self, name: &str) -> Result<(), Error> {
        self.update(|core| {
            let mut slot = self
                .inner
                .stack
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(s) = slot
                .services
                .iter()
                .find(|s| s.needs.iter().any(|n| n.name == name))
            {
                return Err(Error::Failed(format!(
                    "instance \"{name}\" is needed by \"{}\"; remove it first",
                    s.name
                )));
            }
            if slot.run_here().any(|s| s.name == name) {
                core.m.forget(name)?;
            }
            core.live.remove(name);
            let mut next = Stack::clone(&slot);
            next.services.retain(|s| s.name != name);
            next.nodes.remove(name);
            *slot = Arc::new(next);
            Ok(())
        })
    }
}

fn quoted(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("\"{n}\""))
        .collect::<Vec<_>>()
        .join(", ")
}
