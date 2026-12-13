#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use doze_module_host::Notice;
use std::sync::Mutex;

fn said() -> (Say, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let keep = lines.clone();
    let say: Say = Arc::new(move |l: &str| keep.lock().unwrap().push(l.to_owned()));
    (say, lines)
}

fn record(level: u8, message: &str, instance: Option<&str>) -> Notice {
    Notice::Log(LogRecord {
        level,
        message: message.into(),
        instance: instance.map(str::to_owned),
        fields: Default::default(),
    })
}

#[tokio::test]
async fn a_record_about_a_starting_instance_is_written_in_its_run() {
    let dir = std::env::temp_dir().join(format!("doze-notices-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = doze_engine::Engine::builder("s", &dir).build().unwrap();
    let run = engine.logs().begin("db").unwrap();
    let slot = Arc::new(OnceLock::new());
    let (say, lines) = said();
    let sink = sink(slot.clone(), say);
    // Before the engine is attached, the daemon's log has it.
    sink("postgres", record(2, "planning", Some("db")));
    let _ = slot.set(engine.clone());
    sink(
        "postgres",
        record(2, "reading db's data with Postgres 17", Some("db")),
    );
    run.close();
    let text = engine
        .logs()
        .tail("db", i64::from(run.id()), 10)
        .unwrap()
        .into_iter()
        .map(|l| (l.stream, l.text))
        .collect::<Vec<_>>();
    assert_eq!(
        text,
        vec![(
            STREAM.to_owned(),
            "reading db's data with Postgres 17".to_owned()
        )]
    );
    assert_eq!(
        *lines.lock().unwrap(),
        vec!["doze daemon: postgres (db): planning".to_owned()]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_record_with_no_run_open_and_the_events_go_to_the_daemons_log() {
    let dir = std::env::temp_dir().join(format!("doze-notices-log-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = doze_engine::Engine::builder("s", &dir).build().unwrap();
    let slot = Arc::new(OnceLock::new());
    let _ = slot.set(engine);
    let (say, lines) = said();
    let sink = sink(slot, say);
    sink(
        "kafka",
        record(1, "not carried from the Go data: acls", Some("events")),
    );
    sink("kafka", record(0, "gone", None));
    let progress = |done| {
        Notice::Event(Event::Progress {
            for_call: 3,
            done,
            total: 10,
            what: "downloading valkey 8.1".into(),
        })
    };
    sink("valkey", progress(0));
    sink("valkey", progress(5));
    sink(
        "temporal",
        Notice::Event(Event::Health {
            instance: "flows".into(),
            healthy: false,
            detail: "no answer".into(),
        }),
    );
    assert_eq!(
        *lines.lock().unwrap(),
        vec![
            "doze daemon: kafka (events): warning: not carried from the Go data: acls".to_owned(),
            "doze daemon: kafka: error: gone".to_owned(),
            "doze: valkey: downloading valkey 8.1".to_owned(),
            "doze daemon: temporal says flows is unwell: no answer".to_owned(),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
