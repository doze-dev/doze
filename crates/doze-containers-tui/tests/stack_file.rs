//! The file a group was brought up from, on its screen: a Compose project's, read from this machine's disk; the
//! words when it is not there or not named; and what the engine knows of a doze stack, whose file it is not told.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod support;

use doze_containers_client::control::ContainerView;
use doze_containers_tui::{Cmd, FileBody, Msg, Screen};
use doze_containers_view::container::GroupKind;
use serde_json::json;
use support::group::*;
use support::*;

#[test]
fn a_file_that_is_not_there_says_so_in_the_systems_words() {
    let mut run = Run::opened(awake(), shop());
    run.keys("k\n");
    let path = FILE.to_owned();
    let answer = Err("No such file or directory (os error 2)".to_owned());
    run.send(Msg::FileRead { path, answer });
    run.assert_screen(
        120,
        "
 dzc › shop · compose                                                                                      2 of 3 awake

 ╭─ Services ───────────────────────────────────── 3 ─╮ ╭─ compose.yaml ────────── /Users/you/code/shop/compose.yaml ─╮
 │    SERVICE   STATE        MEM       ADDRESS        │ │  /Users/you/code/shop/compose.yaml could not be read: No    │
 │  ● api       awake        -         api…:8080      │ │  such file or directory (os error 2)                        │
 │  · db        asleep       [64 MB]   db…:5432       │ │                                                             │
 │  ● web       awake        -         web…           │ │  The path is the one Compose wrote on the containers when   │
 │                                                    │ │  it brought the project up: the file may have moved or gone │
 │                                                    │ │  since.                                                     │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 ╰────────────────────────────────────────────────────╯ ╰─────────────────────────────────────────────────────────────╯
 ╭─ Logs ────────────────────────────────────────────────────────────────────────────────── following · 0 lines kept ─╮
 │  reading wakes nothing                                                                                             │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 ╰─ no lines from api, db, web ───────────────────────────────────────────────────────────────────────────────────────╯

 ⏎ details  a wake all  z sleep all  x stop all  f file  l logs  esc back  ^k find anything",
    );
    run.keys("f");
    run.assert_screen(
        80,
        "
 dzc › shop · compose                                              2 of 3 awake

 compose.yaml  /Users/you/code/shop/compose.yaml
 /Users/you/code/shop/compose.yaml could not be read: No such file or directory
 (os error 2)

 The path is the one Compose wrote on the containers when it brought the project
 up: the file may have moved or gone since.















 g G top bottom  l logs  esc services",
    );
    // What is read for a file that is no longer the one shown is dropped.
    let path = "/elsewhere/compose.yaml".to_owned();
    run.send(Msg::FileRead {
        path,
        answer: Ok("x".into()),
    });
    assert!(matches!(
        run.model.stack.as_ref().unwrap().file,
        FileBody::Said(_)
    ));
}

#[test]
fn a_project_of_two_files_steps_through_them() {
    let both = format!("{FILE},/Users/you/code/shop/compose.override.yaml");
    let all: Vec<ContainerView> = shop()
        .into_iter()
        .map(|mut c| {
            if c.name.starts_with("shop-") {
                let key = "com.docker.compose.project.config_files";
                c.request.labels.insert(key.into(), both.clone());
            }
            c
        })
        .collect();
    let mut run = Run::opened(awake(), all);
    run.model.home = Some("/Users/you".into());
    run.keys("k\nf");
    let path = FILE.to_owned();
    run.send(Msg::FileRead {
        path,
        answer: Ok(COMPOSE.into()),
    });
    assert!(
        run.text(80, 24)
            .contains("~/code/shop/compose.yaml · file 1 of 2")
    );
    run.asked.clear();
    run.keys("f");
    let second = "/Users/you/code/shop/compose.override.yaml";
    assert_eq!(run.asked, [Cmd::ReadFile(second.into())]);
    let answer = Ok("services:\n  web:\n    environment:\n      DEBUG: on\n".to_owned());
    run.send(Msg::FileRead {
        path: second.into(),
        answer,
    });
    run.assert_screen(
        80,
        "
 dzc › shop · compose                                              2 of 3 awake

 compose.override.yaml  ~/code/shop/compose.override.yaml · file 2 of 2
 services:
   web:
     environment:
       DEBUG: on
















 f next file  g G top bottom  l logs  esc services",
    );
}

fn post() -> Vec<ContainerView> {
    let of = |name: &str, block: &str, phase: &str, port: u16| {
        let owner = json!({"kind": "doze-stack", "stack": "post", "block": block});
        let mut c = container(name, phase, &[(port, port)], json!({"owner": owner}));
        let labels = &mut c.request.labels;
        labels.insert("dev.doze.stack".into(), "post".into());
        labels.insert("dev.doze.block".into(), block.into());
        labels.insert("dev.doze.port".into(), port.to_string());
        c
    };
    vec![
        of("post-mail-1", "mail", "running", 8025),
        of("post-search-1", "search", "asleep", 7700),
    ]
}

#[test]
fn a_doze_stack_shows_what_the_engine_knows_of_it_and_reads_no_file() {
    let mut run = Run::opened(awake(), post());
    run.keys("k\n");
    assert_eq!(
        run.model.screen,
        Screen::Stack(GroupKind::Stack("post".into()))
    );
    assert!(!run.asked.iter().any(|c| matches!(c, Cmd::ReadFile(_))));
    run.assert_screen(
        120,
        "
 dzc › post · stack                                                                                        1 of 2 awake

 ╭─ Services ───────────────────────────────────── 2 ─╮ ╭─ File ──────────────────────────────────────────────────────╮
 │    SERVICE   STATE        MEM       ADDRESS        │ │  post is a doze stack: its file is the doze.hcl its stack   │
 │  ● mail      awake        -         mail…          │ │  was started from.                                          │
 │  · search    asleep       -         search…        │ │  The engine is not told where that file is, so it is not    │
 │                                                    │ │  shown here.                                                │
 │                                                    │ │                                                             │
 │                                                    │ │  What each container's labels say:                          │
 │                                                    │ │    block mail → post-mail-1, port 8025                      │
 │                                                    │ │    block search → post-search-1, port 7700                  │
 │                                                    │ │                                                             │
 │                                                    │ │                                                             │
 ╰────────────────────────────────────────────────────╯ ╰─────────────────────────────────────────────────────────────╯
 ╭─ Logs ────────────────────────────────────────────────────────────────────────────────── following · 0 lines kept ─╮
 │  reading wakes nothing                                                                                             │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 │                                                                                                                    │
 ╰─ no lines from mail, search ───────────────────────────────────────────────────────────────────────────────────────╯

 ⏎ details  a wake all  z sleep all  x turn off all  f file  l logs  esc back  ^k find anything",
    );
    run.keys("f");
    run.assert_screen(
        80,
        "
 dzc › post · stack                                                1 of 2 awake

 File
 post is a doze stack: its file is the doze.hcl its stack was started from.
 The engine is not told where that file is, so it is not shown here.

 What each container's labels say:
   block mail → post-mail-1, port 8025
   block search → post-search-1, port 7700














 g G top bottom  l logs  esc services",
    );
}

#[test]
fn a_doze_stacks_containers_are_turned_off_by_their_stack() {
    let mut run = Run::opened(awake(), post());
    run.keys("k\nx");
    run.assert_screen(
        80,
        "
 dzc › post · stack                                                1 of 2 awake

 Services  2
   SERVICE   STATE        MEM       ADDRESS
 ● mail      awake        -         mail.post.doze
 · search    asleep       -         search.post.doze
 Logs  following · 0 lines kept · no lines from mail, search
 reading wakes nothing













 Turn off all 2 of post: post-search-1, post-mail-1? Nothing wakes them until
they are turned on.
   y turn them off    n no",
    );
    run.keys("y");
    // Turned off by their stack, never stopped behind its back.
    assert_eq!(each(&run).len(), 2);
    assert!(
        each(&run).iter().all(|c| matches!(c, Cmd::TurnOff { .. })),
        "{:?}",
        each(&run)
    );
}
