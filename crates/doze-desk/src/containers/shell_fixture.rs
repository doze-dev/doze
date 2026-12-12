//! A scripted shell, for shots and tests with a fixed engine: a few commands already run, then what is typed is
//! echoed, Return gives a fresh prompt and ctrl-d ends it with code 0. Nothing is run anywhere.

use super::{ShellIn, ShellOut};

/// The prompt, as bash draws a root prompt in colour.
fn prompt(name: &str) -> String {
    format!("\x1b[1;32mroot@{name}\x1b[0m:\x1b[1;34m/app\x1b[0m# ")
}

/// What the session has written by the time it is shown.
#[must_use]
pub fn script(name: &str) -> Vec<u8> {
    let p = prompt(name);
    let lines = [
        format!("{p}ls -l"),
        "total 20".to_owned(),
        "drwxr-xr-x 1 root root 4096 Dec 12 09:14 \x1b[1;34mdist\x1b[0m".to_owned(),
        "-rw-r--r-- 1 root root  812 Dec 12 09:12 package.json".to_owned(),
        "-rwxr-xr-x 1 root root 1530 Dec 12 09:12 \x1b[1;32mserver.js\x1b[0m".to_owned(),
        "drwxr-xr-x 1 root root 4096 Dec 12 09:12 \x1b[1;34msrc\x1b[0m".to_owned(),
        format!("{p}node --version"),
        "v22.12.0".to_owned(),
        format!("{p}curl -s localhost:3000/health"),
        "{\"ok\":true,\"db\":\"connected\",\"uptime_s\":5122}".to_owned(),
        format!("{p}grep -c ERROR /var/log/app.log"),
        "\x1b[31m0\x1b[0m".to_owned(),
    ];
    let mut out = lines.join("\r\n");
    out.push_str("\r\n");
    out.push_str(&p);
    out.into_bytes()
}

/// What typing `b` echoes, and whether it ends the session.
fn echo(name: &str, b: u8) -> (Vec<u8>, bool) {
    match b {
        b'\r' => (format!("\r\n{}", prompt(name)).into_bytes(), false),
        0x7f => (b"\x08 \x08".to_vec(), false),
        0x04 => (b"exit\r\n".to_vec(), true),
        0x03 => (format!("^C\r\n{}", prompt(name)).into_bytes(), false),
        0x20..=0x7e => (vec![b], false),
        _ => (Vec::new(), false),
    }
}

/// The scripted session for container `name`: its output at once, then (as the future given back, which the caller
/// runs on its own executor: no thread is made) an echo of what comes until ctrl-d or the link is dropped.
pub fn run(
    name: &str,
    keys: async_channel::Receiver<ShellIn>,
    out: async_channel::Sender<ShellOut>,
) -> super::Pump {
    let _ = out.try_send(ShellOut::Began("bash".to_owned()));
    let _ = out.try_send(ShellOut::Bytes(script(name)));
    let name = name.to_owned();
    Box::pin(async move {
        while let Ok(k) = keys.recv().await {
            let ShellIn::Keys(bytes) = k else {
                continue;
            };
            let mut said = Vec::new();
            for b in bytes {
                let (e, end) = echo(&name, b);
                said.extend(e);
                if end {
                    let _ = out.send(ShellOut::Bytes(said)).await;
                    let _ = out.send(ShellOut::Ended(Some(0))).await;
                    return;
                }
            }
            if !said.is_empty() && out.send(ShellOut::Bytes(said)).await.is_err() {
                return;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a future to its end on this thread (the test has no executor).
    fn futures_lite_block_on(f: super::super::Pump) {
        let _ = crate::select::block_on(f, None);
    }

    #[test]
    fn the_script_echoes_what_is_typed_and_ctrl_d_ends_it() {
        let (to, keys) = async_channel::unbounded();
        let (out, from) = async_channel::unbounded();
        let pump = run("web-1", keys, out);
        let _ = std::thread::spawn(move || futures_lite_block_on(pump));
        assert_eq!(
            from.recv_blocking().unwrap(),
            ShellOut::Began("bash".into())
        );
        let ShellOut::Bytes(first) = from.recv_blocking().unwrap() else {
            panic!("no script")
        };
        assert!(String::from_utf8_lossy(&first).ends_with("/app\x1b[0m# "));
        to.send_blocking(ShellIn::Size(80, 24)).unwrap();
        to.send_blocking(ShellIn::Keys(b"ls\x7f".to_vec())).unwrap();
        assert_eq!(
            from.recv_blocking().unwrap(),
            ShellOut::Bytes(b"ls\x08 \x08".to_vec())
        );
        to.send_blocking(ShellIn::Keys(vec![4])).unwrap();
        assert_eq!(
            from.recv_blocking().unwrap(),
            ShellOut::Bytes(b"exit\r\n".to_vec())
        );
        assert_eq!(from.recv_blocking().unwrap(), ShellOut::Ended(Some(0)));
    }
}
