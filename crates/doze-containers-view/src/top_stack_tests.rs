#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::Here;
use crate::container::tests::{compose, container};
use crate::labels::{BLOCK, COMPOSE_SERVICE, STACK};
use doze_containers_proto::control::{ContainerPhase, Owner};

fn member(name: &str, service: &str, phase: ContainerPhase) -> Container {
    let mut c = container(name, phase);
    c.request
        .labels
        .insert(COMPOSE_SERVICE.into(), service.into());
    compose(&mut c, "shop");
    c
}

fn of_stack(name: &str, block: &str) -> Container {
    let mut c = container(name, ContainerPhase::Asleep);
    c.request.labels.insert(STACK.into(), "post".into());
    c.request.labels.insert(BLOCK.into(), block.into());
    c.request.labels.insert(PORT.into(), "8025".into());
    c.owner = Owner::DozeStack {
        stack: "post".into(),
        block: Some(block.into()),
    };
    c
}

fn names(cs: &[&Container]) -> Vec<String> {
    cs.iter().map(|c| c.name.clone()).collect()
}

fn plain(lines: &[Line]) -> String {
    let lines: Vec<String> = lines.iter().map(Line::plain).collect();
    lines.join("\n")
}

#[test]
fn a_compose_project_names_its_files_and_a_relative_one_is_taken_from_its_folder() {
    let mut web = member("shop-web-1", "web", ContainerPhase::Running);
    let kind = GroupKind::Compose("shop".into());
    let Source::Unknown(none) = source(&kind, &[&web]) else {
        panic!("no label, no file");
    };
    assert!(plain(&none).contains("do not name the project's file"));
    assert!(!plain(&none).contains("brought up in"));
    let labels = &mut web.request.labels;
    labels.insert(COMPOSE_DIR.into(), "/Users/you/code/shop".into());
    let Source::Unknown(with_dir) = source(&kind, &[&web]) else {
        panic!("still no file");
    };
    assert!(plain(&with_dir).ends_with("It was brought up in /Users/you/code/shop"));
    web.request.labels.insert(
        COMPOSE_FILES.into(),
        "/Users/you/code/shop/compose.yaml, compose.override.yaml".into(),
    );
    assert_eq!(
        source(&kind, &[&web]),
        Source::Compose(vec![
            "/Users/you/code/shop/compose.yaml".into(),
            "/Users/you/code/shop/compose.override.yaml".into(),
        ])
    );
    let home = Some("/Users/you");
    assert_eq!(
        file_heading("/Users/you/code/shop/compose.yaml", home, (0, 1)),
        ("compose.yaml".into(), "~/code/shop/compose.yaml".into())
    );
    let (_, second) = file_heading("/srv/compose.override.yaml", home, (1, 2));
    assert_eq!(second, "/srv/compose.override.yaml · file 2 of 2");
}

#[test]
fn a_doze_stack_says_what_the_engine_knows_and_nothing_it_does_not() {
    let mail = of_stack("post-mail-1", "mail");
    let kind = GroupKind::Stack("post".into());
    let Source::Unknown(lines) = source(&kind, &[&mail]) else {
        panic!("the engine holds no path to a doze.hcl");
    };
    let said = plain(&lines);
    assert!(said.contains("The engine is not told where that file is"));
    assert!(said.ends_with("  block mail → post-mail-1, port 8025"));
    assert_eq!(service(&mail), "mail");
    assert_eq!(about(&kind, 1), "A doze stack of 1 container.");
    assert_eq!(stop_word(&kind), "turn off all");
    let (asked, keys) = stop_question(&kind, &["post-mail-1".into()]);
    assert_eq!(
        asked.plain(),
        " Turn off all 1 of post: post-mail-1? Nothing wakes them until they are turned on."
    );
    assert!(keys.plain().contains("y turn them off"));
}

#[test]
fn the_keys_for_all_act_on_the_members_they_can_and_say_who_is_left() {
    let web = member("shop-web-1", "web", ContainerPhase::Running);
    let db = member("shop-db-1", "db", ContainerPhase::Asleep);
    let job = member("shop-job-1", "job", ContainerPhase::Exited);
    let all = [&web, &db, &job];
    assert_eq!(summary(&all), "1 of 3 awake");
    assert_eq!(service(&web), "web");
    // A stopped member is started before a sleeping one is woken: the word says which the key does.
    let (word, who) = up(&all).unwrap();
    assert_eq!(
        (word, names(&who)),
        ("start all", vec!["shop-job-1".into()])
    );
    let (word, who) = up(&[&web, &db]).unwrap();
    assert_eq!((word, names(&who)), ("wake all", vec!["shop-db-1".into()]));
    assert_eq!(up(&[&web]), None);
    assert_eq!(names(&to_stop(&all)), ["shop-web-1", "shop-db-1"]);
    assert!(any_on(&all) && !any_on(&[&job]));
    // The awake one has no address here, so nothing would wake it: it is left, and said.
    let (sleeps, stays) = to_sleep(&all, Here::Fronted);
    assert!(sleeps.is_empty());
    assert_eq!(stays.len(), 1);
    let said = going_to_sleep(0, "shop", &stays);
    assert!(
        said.starts_with("sleeping 0 of shop: a connection wakes each · shop-web-1 has no address")
    );
    assert_eq!(
        going_up("start all", 2, "shop"),
        "starting 2 of shop, each after the ones it waits for"
    );
    assert_eq!(
        nothing_to("up", "shop"),
        "every one of shop is awake already"
    );
}

#[test]
fn a_merged_line_keeps_its_time_in_front_and_a_long_service_is_cut() {
    assert_eq!(
        merged(Some("2026-12-07T17:20:01.5Z"), "web", 5, "GET /"),
        "2026-12-07T17:20:01.5Z web   │ GET /"
    );
    assert_eq!(merged(None, "web", 3, "raw"), "web │ raw");
    let long = merged(None, "payments-reconciliation-worker", NAMED, "x");
    assert_eq!(long, "payments…-worker │ x");
    assert_eq!(quiet(&[]), None);
    let many: Vec<String> = ["db", "cache", "mail", "search", "queue"]
        .map(String::from)
        .to_vec();
    assert_eq!(
        quiet(&many).unwrap(),
        "no lines from db, cache, mail and 2 more"
    );
    assert_eq!(log_state(true, 1204, None), "following · 1,204 lines kept");
    assert_eq!(
        log_state(false, 2000, Some(12)),
        "not following · 12 of 2,000 lines"
    );
}

#[test]
fn the_keys_under_the_services_are_only_the_ones_that_would_do_something() {
    let kind = GroupKind::Compose("shop".into());
    let offers = Offers {
        up: Some("wake all"),
        sleep: false,
        stop: Some("stop all"),
        files: 2,
        answering: true,
    };
    let keys = |part, o: &Offers| {
        let keys = legend(part, o);
        let keys: Vec<String> = keys
            .iter()
            .map(|k| format!("{} {}", k.key, k.does))
            .collect();
        keys.join(" · ")
    };
    assert_eq!(
        keys(Part::Services, &offers),
        "⏎ details · a wake all · x stop all · f file · l logs · esc back"
    );
    let down = Offers {
        answering: false,
        ..offers
    };
    assert_eq!(
        keys(Part::Services, &down),
        "⏎ details · f file · l logs · esc back"
    );
    assert_eq!(
        keys(Part::File, &offers),
        "f next file · g G top bottom · l logs · esc services"
    );
    assert_eq!(heading_legend(&kind)[0].does, "open shop");
    assert!(on_heading(&kind).starts_with("shop · compose is selected, not a container"));
}
