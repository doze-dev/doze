//! What Up starts: the one rule the CLI's `doze up`, the app's Up and its start sheet, and the stopped page's "starts
//! on Up" all use (Go `chooseUpTargets`, `bootClosure`). The roots are what was asked for, kept to what is still
//! declared and enabled; with none, every enabled instance, tasks included. Each root comes with what it needs, all
//! the way down, each after what it needs.
//!
//! The stack is given as its instances' names, whether each is enabled and what each needs, so the CLI (from its
//! loaded config) and the app (from `doze --json status`) ask the same function.

/// One declared instance, as the start set reads it.
#[derive(Debug, Clone)]
pub struct Node<'a> {
    pub name: &'a str,
    pub enabled: bool,
    /// What it needs, in the file's order.
    pub needs: Vec<&'a str>,
}

/// `names` kept to what is still declared and enabled, in their order.
pub fn kept(nodes: &[Node<'_>], names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|n| nodes.iter().any(|d| d.name == n.as_str() && d.enabled))
        .cloned()
        .collect()
}

/// Every enabled instance, in declaration order.
pub fn everything(nodes: &[Node<'_>]) -> Vec<String> {
    nodes
        .iter()
        .filter(|d| d.enabled)
        .map(|d| d.name.to_owned())
        .collect()
}

/// The roots and everything they need, each after what it needs. A name not declared is left out; a root that is off
/// stays (the daemon says it is off), a dependency that is off does not come, nor what only it needed.
pub fn closure(nodes: &[Node<'_>], roots: &[String]) -> Vec<String> {
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for r in roots {
        visit(nodes, r, true, &mut seen, &mut out);
    }
    out
}

fn visit<'a>(
    nodes: &[Node<'a>],
    name: &str,
    root: bool,
    seen: &mut Vec<&'a str>,
    out: &mut Vec<String>,
) {
    let Some(d) = nodes.iter().find(|d| d.name == name && (root || d.enabled)) else {
        return;
    };
    if seen.contains(&d.name) {
        return;
    }
    seen.push(d.name);
    for n in &d.needs {
        visit(nodes, n, false, seen, out);
    }
    out.push(d.name.to_owned());
}

/// What Up starts when asked for `asked` (chosen names, or last time's set): those still declared and enabled, else
/// everything; each with what it needs.
pub fn start_set(nodes: &[Node<'_>], asked: &[String]) -> Vec<String> {
    closure(nodes, &roots(nodes, asked))
}

/// What Up starts from: `asked`, kept to what is still declared and enabled; else every enabled instance.
pub fn roots(nodes: &[Node<'_>], asked: &[String]) -> Vec<String> {
    let roots = kept(nodes, asked);
    if roots.is_empty() {
        everything(nodes)
    } else {
        roots
    }
}

/// Last time's set as a bare `doze up` offers it: the names still declared and enabled, or nothing when none are left
/// or they start everything anyway (so there is nothing smaller to offer).
pub fn last_offered(nodes: &[Node<'_>], last: &[String]) -> Vec<String> {
    let keep = kept(nodes, last);
    let all = closure(nodes, &everything(nodes)).len();
    if keep.is_empty() || closure(nodes, &keep).len() == all {
        Vec::new()
    } else {
        keep
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    /// web needs api, api needs db and cache; seed (a task) needs db; old is off; worker needs off.
    fn stack() -> Vec<(String, bool, Vec<String>)> {
        vec![
            ("db".into(), true, vec![]),
            ("cache".into(), true, vec![]),
            ("api".into(), true, s(&["db", "cache"])),
            ("web".into(), true, s(&["api"])),
            ("seed".into(), true, s(&["db"])),
            ("old".into(), false, vec![]),
            ("worker".into(), true, s(&["old"])),
        ]
    }

    fn nodes(st: &[(String, bool, Vec<String>)]) -> Vec<Node<'_>> {
        st.iter()
            .map(|(n, e, needs)| Node {
                name: n,
                enabled: *e,
                needs: needs.iter().map(String::as_str).collect(),
            })
            .collect()
    }

    #[test]
    fn the_start_set_by_what_was_asked() {
        let st = stack();
        let n = nodes(&st);
        let all = s(&["db", "cache", "api", "web", "seed", "worker"]);
        let rows: [(&[&str], &[&str]); 7] = [
            // nothing asked: everything enabled, tasks included
            (&[], &["db", "cache", "api", "web", "seed", "worker"]),
            // one root: it and what it needs, each after what it needs
            (&["web"], &["db", "cache", "api", "web"]),
            (&["seed"], &["db", "seed"]),
            // a name that is gone or off counts as not asked
            (&["gone"], &["db", "cache", "api", "web", "seed", "worker"]),
            (&["old"], &["db", "cache", "api", "web", "seed", "worker"]),
            // what only an off instance needed does not come
            (&["worker"], &["worker"]),
            (&["web", "gone"], &["db", "cache", "api", "web"]),
        ];
        for (asked, want) in rows {
            assert_eq!(start_set(&n, &s(asked)), s(want), "asked {asked:?}");
        }
        assert_eq!(everything(&n), all);
    }

    #[test]
    fn an_asked_root_that_is_off_is_left_for_the_daemon_to_refuse() {
        let st = stack();
        let n = nodes(&st);
        assert_eq!(closure(&n, &s(&["old"])), s(&["old"]));
        assert_eq!(closure(&n, &s(&["worker"])), s(&["worker"]));
        assert!(closure(&n, &s(&["gone"])).is_empty());
    }

    #[test]
    fn last_time_is_offered_only_when_it_is_smaller() {
        let st = stack();
        let n = nodes(&st);
        assert_eq!(last_offered(&n, &s(&["web"])), s(&["web"]));
        assert_eq!(last_offered(&n, &s(&["web", "gone"])), s(&["web"]));
        assert!(last_offered(&n, &[]).is_empty());
        assert!(last_offered(&n, &s(&["gone"])).is_empty());
        assert!(last_offered(&n, &s(&["web", "seed", "worker"])).is_empty());
    }

    /// Asking again for what a start set gave starts the same set (no quirks: idempotent).
    #[test]
    fn the_start_set_of_a_start_set_is_itself() {
        let st = stack();
        let n = nodes(&st);
        for asked in [
            s(&[]),
            s(&["web"]),
            s(&["seed"]),
            s(&["worker"]),
            s(&["gone"]),
        ] {
            let once = start_set(&n, &asked);
            assert_eq!(start_set(&n, &once), once, "asked {asked:?}");
        }
    }

    /// A cycle in what needs what (the loader refuses one, a hand-made list may not) ends.
    #[test]
    fn a_cycle_ends() {
        let st = vec![
            ("a".to_owned(), true, s(&["b"])),
            ("b".to_owned(), true, s(&["a"])),
        ];
        assert_eq!(start_set(&nodes(&st), &s(&["a"])), s(&["b", "a"]));
    }
}
