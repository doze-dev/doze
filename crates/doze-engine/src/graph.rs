//! The needs graph of a stack: checked once when the engine is built (every need declared, no cycle), and the order
//! `up` starts things in, and the order in which a stop ends what a daemon left.

use crate::error::BuildError;
use crate::stack::{Kind, Need, Stack, When};
use std::collections::{BTreeMap, BTreeSet};

/// What each instance holds awake while it runs, by name: all it needs but what is `lazy`. A daemon stops an instance once
/// nothing holds it (`crate::machine_stop`); who stops what a daemon left goes by this.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Holds(BTreeMap<String, Vec<String>>);

impl Holds {
    pub fn of<'a>(all: impl Iterator<Item = (&'a str, &'a [Need])>) -> Holds {
        let held = |needs: &[Need]| {
            let held = needs.iter().filter(|n| n.when != When::Lazy);
            held.map(|n| n.name.clone()).collect()
        };
        Holds(all.map(|(n, needs)| (n.to_owned(), held(needs))).collect())
    }

    /// Of those that are `up`, which are to stop next: no other of them holds one, be it through some that are not up. All,
    /// when they hold each other in a ring.
    #[must_use]
    pub fn next(&self, up: &BTreeSet<String>) -> BTreeSet<String> {
        let mut held = BTreeSet::new();
        for from in up {
            let mut seen = BTreeSet::from([from.as_str()]);
            let mut todo = vec![from.as_str()];
            while let Some(name) = todo.pop() {
                for n in self.0.get(name).into_iter().flatten() {
                    if seen.insert(n) {
                        todo.push(n);
                    }
                }
            }
            seen.remove(from.as_str());
            held.extend(seen);
        }
        let next = up.iter().filter(|n| !held.contains(n.as_str()));
        let next: BTreeSet<String> = next.cloned().collect();
        match next.is_empty() {
            true => up.clone(),
            false => next,
        }
    }
}

impl Stack {
    /// What each of its services holds.
    #[must_use]
    pub fn holds(&self) -> Holds {
        let all = self.services.iter();
        Holds::of(all.map(|s| (s.name.as_str(), s.needs.as_slice())))
    }
}

/// Checks the stack: names unique, every need declared, no cycle (reported along its path).
pub fn check(stack: &Stack) -> Result<(), BuildError> {
    let mut seen = BTreeSet::new();
    for s in &stack.services {
        if !seen.insert(s.name.as_str()) {
            return Err(BuildError::Duplicate(s.name.clone()));
        }
    }
    for s in &stack.services {
        if let Kind::Process(spec) = &s.kind {
            spec.check_block(s.sleep)
                .map_err(|message| BuildError::Invalid {
                    service: s.name.clone(),
                    message,
                })?;
        }
        for n in &s.needs {
            if stack.service(&n.name).is_none() {
                return Err(BuildError::UnknownNeed {
                    service: s.name.clone(),
                    need: n.name.clone(),
                });
            }
        }
    }
    start_order(stack).map(drop)
}

/// Every service, each after what it needs, in declaration order otherwise.
pub fn start_order(stack: &Stack) -> Result<Vec<String>, BuildError> {
    let mut out = Vec::new();
    let mut path = Vec::new();
    for s in &stack.services {
        visit(stack, &s.name, &mut path, &mut out)?;
    }
    Ok(out)
}

fn visit(
    stack: &Stack,
    name: &str,
    path: &mut Vec<String>,
    out: &mut Vec<String>,
) -> Result<(), BuildError> {
    if out.iter().any(|n| n == name) {
        return Ok(());
    }
    if let Some(at) = path.iter().position(|n| n == name) {
        let mut cycle: Vec<String> = path.iter().skip(at).cloned().collect();
        cycle.push(name.to_string());
        return Err(BuildError::Cycle(cycle));
    }
    path.push(name.to_string());
    if let Some(s) = stack.service(name) {
        for n in &s.needs {
            visit(stack, &n.name, path, out)?;
        }
    }
    path.pop();
    out.push(name.to_string());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::ProcessSpec;
    use crate::stack::Service;

    fn stack(services: Vec<Service>) -> Stack {
        Stack {
            name: "t".into(),
            config_name: "doze.hcl".into(),
            home: "/nonexistent".into(),
            data_dir: "/nonexistent".into(),
            state_file: "/nonexistent/.doze/state.json".into(),
            idle_timeout: None,
            extra_env: Default::default(),
            log_limits: Default::default(),
            nodes: Default::default(),
            services,
        }
    }

    fn svc(name: &str) -> Service {
        Service::process(name, ProcessSpec::new(["x"], "."))
    }

    #[test]
    fn order_puts_needs_first() {
        let s = stack(vec![
            svc("web").needs("api"),
            svc("api").needs("db").needs("cache"),
            svc("db"),
            svc("cache"),
        ]);
        assert_eq!(start_order(&s).unwrap(), ["db", "cache", "api", "web"]);
        assert!(check(&s).is_ok());
    }

    /// (what is up) → each round of stops.
    #[test]
    fn what_holds_another_stops_before_it() {
        let lazy = |name: &str| Need {
            name: name.into(),
            when: When::Lazy,
        };
        let mut web = svc("web").needs("api");
        web.needs.push(lazy("mail"));
        let holds = stack(vec![
            web,
            svc("api").needs("db").needs("cache"),
            svc("db"),
            svc("cache"),
            svc("mail"),
            svc("left").needs("right"),
            svc("right").needs("left"),
        ])
        .holds();
        for (up, want) in [
            ("web api db cache", vec!["web", "api", "cache db"]),
            ("web db", vec!["web", "db"]),
            ("web mail", vec!["mail web"]),
            ("db cache", vec!["cache db"]),
            ("db gone", vec!["db gone"]),
            ("left right", vec!["left right"]),
            ("", vec![]),
        ] {
            let mut up: BTreeSet<String> = up.split_whitespace().map(str::to_owned).collect();
            let mut rounds = Vec::new();
            while !up.is_empty() {
                let next = holds.next(&up);
                up.retain(|n| !next.contains(n));
                rounds.push(next.into_iter().collect::<Vec<_>>().join(" "));
            }
            assert_eq!(rounds, want);
        }
    }

    #[test]
    fn cycles_unknowns_and_twins_are_refused() {
        let s = stack(vec![
            svc("a").needs("b"),
            svc("b").needs("c"),
            svc("c").needs("a"),
        ]);
        assert_eq!(
            check(&s),
            Err(BuildError::Cycle(vec![
                "a".into(),
                "b".into(),
                "c".into(),
                "a".into()
            ]))
        );
        let s = stack(vec![svc("a").needs("zz")]);
        assert_eq!(
            check(&s).err().map(|e| e.to_string()).unwrap_or_default(),
            "instance \"a\" depends on undeclared instance \"zz\""
        );
        let s = stack(vec![svc("a"), svc("a")]);
        assert_eq!(check(&s), Err(BuildError::Duplicate("a".into())));
    }
}
