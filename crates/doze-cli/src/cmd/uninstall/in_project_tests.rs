//! What in a project's folder is the daemon's, name by name.
#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn what_the_daemon_writes_is_doze_s_and_the_rest_is_not() {
    let dir = std::env::temp_dir().join(format!("dz-in-project-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |at: &str| {
        std::fs::create_dir_all(dir.join(at).parent().unwrap()).unwrap();
        std::fs::write(dir.join(at), "x").unwrap();
    };
    for its in [
        "project.json",
        "shares.json",
        "clusters/db/anything",
        "logs/web/1",
        "run/backend-web.pid",
        "run/backend-web.pids/run-7.pid",
        "run/doze.pid.tmp",
        "run/db/postgresql.conf",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain(RUN.iter().map(|f| format!("run/{f}")))
    {
        write(&its);
    }
    // A block that has neither data nor a log is known by the daemon's own list.
    std::fs::write(dir.join("run/blocks.json"), r#"{"cache": {}}"#).unwrap();
    write("run/cache/redis.conf");
    std::fs::create_dir_all(dir.join("run/gone")).unwrap();
    assert_eq!(theirs_in(&dir), Vec::<PathBuf>::new());
    for (at, whole) in [
        ("my-notes.txt", "my-notes.txt"),
        ("novel/draft", "novel"),
        ("run/letter", "run/letter"),
        ("run/letters/anna", "run/letters"),
        ("run/backend-.pid", "run/backend-.pid"),
    ] {
        write(at);
        let whole = dir.join(whole);
        assert_eq!(theirs_in(&dir), std::slice::from_ref(&whole), "{at}");
        remove([&whole]);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
