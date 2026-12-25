//! The daemon for shared containers, looked for by a project's daemon.
#![allow(clippy::unwrap_used)]

use super::*;
use doze_os::local_async::Listener;

/// Its folder is short: a socket's path has to fit in 103 bytes.
fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("{tag}{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// It was stopped in order, and another project starts it much later: it is found then, though nothing here needs it.
#[tokio::test(start_paused = true)]
async fn the_next_one_is_found_however_late_it_comes() {
    let dir = folder("n");
    let hidden = Hidden::of(&dir, dir.join("no-such-doze"), "dev");
    let needed = hidden.needed();
    tokio::pin!(needed);
    let hours = Duration::from_secs(3 * 3600);
    assert!(tokio::time::timeout(hours, &mut needed).await.is_err());
    let socket = hidden.run.socket();
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let _next = Listener::bind(&socket).unwrap();
    let found = tokio::time::timeout(LATER + Duration::from_secs(1), needed).await;
    assert!(found.is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}
