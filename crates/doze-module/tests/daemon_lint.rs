//! `lint` over the wire with the echo module: the file on disk, as the modules themselves check it, with the stack up.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

mod daemon_support;

use daemon_support::*;

async fn ask(sock: &std::path::Path, line: String) -> serde_json::Value {
    let sock = sock.to_path_buf();
    tokio::task::spawn_blocking(move || Raw::open(&sock).ask(&line))
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lint_loads_the_file_on_disk_through_the_modules() {
    let (dir, _port) = project("lint");
    let Some((d, s, sock, front)) = serve(&dir).await else {
        return;
    };
    let r = ask(&sock, r#"{"id":1,"op":"lint"}"#.into()).await;
    assert_eq!(r["ok"], true, "{r}");
    let other = serde_json::json!({"id": 2, "op": "lint", "input": dir.join("x.hcl")}).to_string();
    let r = ask(&sock, other).await;
    assert!(
        r["error"]
            .as_str()
            .is_some_and(|e| e.starts_with("this daemon serves")),
        "{r}"
    );
    // An edit the module refuses: the module's own check, at lint time, with the stack still up.
    let hcl = dir.join("doze.hcl");
    let text = std::fs::read_to_string(&hcl).unwrap();
    std::fs::write(&hcl, text.replacen("version = \"2\"", "version = \"7\"", 1)).unwrap();
    let r = ask(&sock, r#"{"id":3,"op":"lint"}"#.into()).await;
    assert!(
        r["ok"] != true
            && r["error"]
                .as_str()
                .is_some_and(|e| e.contains("is not a version the echo module serves")),
        "{r}"
    );
    // A type whose build cannot be had (the registry unreachable): unchecked, with why, and not a mistake.
    std::fs::write(&hcl, format!("{text}\nmodule offline \"o\" {{\n}}\n")).unwrap();
    let r = ask(&sock, r#"{"id":4,"op":"lint"}"#.into()).await;
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(
        r["unchecked"],
        serde_json::json!([{"type": "offline", "why": "fetching module index doze/offline/index.yaml: registry.test: no answer within 3s"}]),
        "{r}"
    );
    s.stop();
    front.close();
    d.engine().shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
