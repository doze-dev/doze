//! What the list holds, and what each favourite is now.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::conn::Conn;
use serde_json::json;
use std::sync::Arc;

/// A running, answering stack in a folder that is not there (only a stopped stack's folder is looked for).
fn stack(name: &str, instances: serde_json::Value) -> StackView {
    let mut st = StackView::new(StackKey::new(format!("/state/{name}")));
    (st.name, st.running, st.link.conn) = (name.into(), true, Conn::Live);
    st.instances = Arc::new(serde_json::from_value(instances).unwrap());
    st
}

fn market() -> StackView {
    stack(
        "market",
        json!([
            {"name": "storefront", "kind": "app", "state": "active", "address": "storefront.market.doze:3000",
             "open_url": "http://storefront.market.doze"},
            {"name": "admin", "kind": "app", "state": "stopped", "disabled": true, "open_url": "http://admin.market.doze"},
            {"name": "search", "kind": "app", "state": "crashing", "open_url": "http://search.market.doze"},
            {"name": "db", "kind": "module", "state": "active", "address": "db.market.doze:5432"},
        ]),
    )
}

#[test]
fn five_at_most_each_once_in_the_order_they_were_starred() {
    let st = market();
    let mut list = Vec::new();
    for s in ["", "a", "b", "c", "d"] {
        list = add(&list, Favourite::of(&st, s)).unwrap();
    }
    assert_eq!(add(&list, Favourite::of(&st, "e")), Err(Full));
    // Starred already: no change, full or not, whatever the stack was called then.
    let mut old = Favourite::of(&st, "a");
    old.stack = "bazaar".into();
    assert_eq!(add(&list, old.clone()), Ok(list.clone()));
    let less = remove(&list, &old);
    let names: Vec<&str> = less.iter().map(|f| f.service.as_str()).collect();
    assert_eq!(names, ["", "b", "c", "d"]);
    let more = add(&less, Favourite::of(&st, "e")).unwrap();
    assert_eq!(more.last().unwrap().service, "e");
}

#[test]
fn it_reads_back_as_it_was_kept() {
    let f = Favourite::of(&market(), "storefront");
    let kept = serde_json::to_string(&f).unwrap();
    assert_eq!(serde_json::from_str::<Favourite>(&kept).unwrap(), f);
    let least: Favourite = serde_json::from_str(r#"{"key": "/state/market"}"#).unwrap();
    assert!(least.same(&Favourite::of(&market(), "")));
}

#[test]
fn a_page_opens_only_while_something_answers_for_it() {
    let mut st = market();
    let at = |st: &StackView, s: &str| match place(&Favourite::of(st, s), std::slice::from_ref(st))
    {
        Place::Page { url, trouble, .. } => format!("{url} {}", trouble.unwrap_or("well")),
        Place::Shut(_) => "shut".into(),
        Place::Gone(why) => why.into(),
        Place::Stack(_) => "stack".into(),
    };
    assert_eq!(at(&st, "storefront"), "http://storefront.market.doze well");
    assert_eq!(at(&st, "search"), "http://search.market.doze crashing");
    assert_eq!(at(&st, "admin"), "shut", "turned off");
    assert_eq!(at(&st, ""), "stack");
    assert_eq!(at(&st, "db"), "the service has no page");
    assert_eq!(at(&st, "blog"), "the service is gone");
    // While its daemon has not said, nothing is called gone.
    st.link.conn = Conn::Connecting;
    assert_eq!(at(&st, "blog"), "shut");
    // Down: shut while its folder is there, gone with it.
    st.running = false;
    st.dir = String::new();
    assert_eq!(at(&st, "storefront"), "shut");
    let missing = std::env::temp_dir().join("doze-no-such-folder");
    st.dir = missing.to_string_lossy().into_owned();
    st.folder = std::sync::Arc::new(crate::OnDisk::read(&missing, None));
    assert_eq!(at(&st, "storefront"), "the stack is gone");
    assert_eq!(at(&st, ""), "the stack is gone");
    assert_eq!(
        place(&Favourite::of(&st, ""), &[]),
        Place::Gone("the stack is gone")
    );
}

#[test]
fn it_is_called_what_its_stack_is_called_now() {
    let mut st = market();
    let f = Favourite::of(&st, "storefront");
    st.name = "bazaar".into();
    assert_eq!(f.name(&[st]), "bazaar storefront");
    assert_eq!(f.name(&[]), "market storefront");
}

#[test]
fn a_page_is_what_the_daemon_says_opens() {
    let page = |v: serde_json::Value| page_of(&serde_json::from_value(v).unwrap());
    let front = |open: &str| {
        page(
            json!({"name": "front", "kind": "app", "domain": "front.web.doze", "bind": "127.0.0.9:3000", "open_url": open}),
        )
    };
    assert_eq!(
        front("http://front.web.doze").unwrap(),
        "http://front.web.doze"
    );
    // A daemon from before the field: its name and port.
    assert_eq!(front("").unwrap(), "http://front.web.doze:3000");
    assert_eq!(
        page(json!({"name": "db", "kind": "module", "domain": "db.web.doze"})),
        None
    );
    assert_eq!(
        page(json!({"name": "seed", "kind": "task", "open_url": "http://x"})),
        None
    );
    let st = stack(
        "web",
        json!([
            {"name": "api", "kind": "app", "open_url": "http://api.web.doze"},
            {"name": "web", "kind": "app", "https": "https://web.acme.dev", "open_url": "https://web.acme.dev"},
        ]),
    );
    assert_eq!(page_of_stack(&st).unwrap(), "https://web.acme.dev");
}
