//! What the broker lets each caller do: the ACLs it holds, and the rules to apply them with.
//!
//! The ACLs are an immutable snapshot behind an `ArcSwap`: a check loads it (one atomic load) and never waits,
//! and a change is built aside and swapped in by whoever holds the broker's ACL lock. With nothing stored and
//! the default allowing, a check is that load and a length test, which is the whole cost of leaving this
//! feature unused.

use std::collections::BTreeSet;
use std::sync::Arc;

use arc_swap::ArcSwap;
use kafka_auth::authz::{Acl, AclSet, Operation, Resource, ResourceType, Rules};
use kafka_meta::AclRecord;

use crate::Caller;

mod rights;

pub(crate) use self::rights::{TopicRights, permits};

/// The authorizer of one broker.
#[derive(Debug)]
pub(crate) struct Authorizer {
    set: ArcSwap<AclSet>,
    rules: Arc<Rules>,
    /// How many ACLs are in force, sent after each change is in force: the console's door watches it.
    count: tokio::sync::watch::Sender<usize>,
}

impl Authorizer {
    pub(crate) fn new(
        stored: Vec<AclRecord>,
        default_allow: bool,
        super_users: BTreeSet<String>,
    ) -> Self {
        let set = set_of(stored);
        let (count, _) = tokio::sync::watch::channel(set.len());
        Self {
            set: ArcSwap::from_pointee(set),
            count,
            rules: Arc::new(Rules {
                default_allow,
                super_users,
            }),
        }
    }

    /// Whether `who` may do `op` on the resource.
    pub(crate) fn allows(
        &self,
        who: &Caller,
        kind: ResourceType,
        name: &str,
        op: Operation,
    ) -> bool {
        let set = self.set.load();
        if set.is_empty() && self.rules.default_allow {
            return true;
        }
        self.rules
            .authorize(&set, who.subject(), Resource { kind, name }, op)
    }

    /// Whether `who` may do `op` on at least one resource of type `kind`.
    pub(crate) fn allows_some(&self, who: &Caller, kind: ResourceType, op: Operation) -> bool {
        let set = self.set.load();
        if set.is_empty() && self.rules.default_allow {
            return true;
        }
        self.rules
            .authorize_by_resource_type(&set, who.subject(), kind, op)
    }

    /// What `who` may DESCRIBE, as a value to keep: `None` if it is not narrowed at all (the default allows and no ACL
    /// is stored, or it is a super user), which costs one atomic load and no allocation.
    pub(crate) fn describe_rights(&self, who: &Caller) -> Option<TopicRights> {
        let set = self.set.load();
        if (set.is_empty() && self.rules.default_allow)
            || self.rules.super_users.contains(who.principal().as_str())
        {
            return None;
        }
        Some(TopicRights::new(
            arc_swap::Guard::into_inner(set),
            Arc::clone(&self.rules),
            who,
        ))
    }

    /// The ACLs now in force.
    pub(crate) fn snapshot(&self) -> Arc<AclSet> {
        self.set.load_full()
    }

    /// Puts `set` in force. Callers hold the broker's ACL lock, so two changes are never built from the same
    /// snapshot.
    pub(crate) fn replace(&self, set: AclSet) {
        let len = set.len();
        self.set.store(Arc::new(set));
        self.count.send_replace(len);
    }

    /// How many ACLs are in force: one atomic load and a length, no copy.
    pub(crate) fn len(&self) -> usize {
        self.set.load().len()
    }

    /// The count of ACLs in force, told after each change.
    pub(crate) fn watch(&self) -> tokio::sync::watch::Receiver<usize> {
        self.count.subscribe()
    }
}

fn set_of(stored: Vec<AclRecord>) -> AclSet {
    AclSet::new(stored.into_iter().map(acl_of))
}

pub(crate) fn acl_of(r: AclRecord) -> Acl {
    Acl {
        resource_type: r.resource_type,
        name: r.name,
        pattern_type: r.pattern_type,
        principal: r.principal,
        host: r.host,
        operation: r.operation,
        permission: r.permission,
    }
}

pub(crate) fn record_of(a: &Acl) -> AclRecord {
    AclRecord {
        resource_type: a.resource_type,
        name: a.name.clone(),
        pattern_type: a.pattern_type,
        principal: a.principal.clone(),
        host: a.host.clone(),
        operation: a.operation,
        permission: a.permission,
    }
}
