//! Whether doze's front door is held here, and copying a container's address. Sat at this machine, its own clipboard
//! program is used: Apple's Terminal and GNOME's ignore OSC 52 and say nothing. Over ssh, or with no such program,
//! the terminal is asked with OSC 52 (tmux passes it on only inside its own wrapping, added when `TMUX` is set), and
//! the words say only that it was asked.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::msg::Address;
use doze_containers_view::names;

/// Whether a live doze program holds the front door here: the registry under the Doze home (`DOZE_HOME`, else `~/.doze`)
/// names its holder, and it is alive.
pub(super) fn front_door_held() -> bool {
    let home = std::env::var_os("DOZE_HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".doze")));
    home.is_some_and(|h| doze_containers_client::front_door::held(&h))
}

/// Copies `a` as it is shown (a web address with its scheme); the words that say so, or why not.
pub(super) fn copy(a: &Address) -> Result<String, String> {
    let url = &a.at.copy;
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    if programs(cfg!(target_os = "macos"), set)
        .iter()
        .any(|p| piped(p, url))
    {
        return Ok(names::copied(url));
    }
    let tmux = set("TMUX");
    let mut out = std::io::stdout();
    out.write_all(osc52(url, tmux).as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| format!("the terminal could not be written: {e}"))?;
    Ok(names::asked_to_copy(url))
}

/// The clipboard programs of the machine the person sits at, best first; none over ssh, where this machine's
/// clipboard is not theirs.
fn programs(mac: bool, set: impl Fn(&str) -> bool) -> Vec<&'static [&'static str]> {
    let mut to: Vec<&'static [&'static str]> = Vec::new();
    if set("SSH_CONNECTION") || set("SSH_TTY") {
        return to;
    }
    if mac {
        to.push(&["pbcopy"]);
        return to;
    }
    if set("WAYLAND_DISPLAY") {
        to.push(&["wl-copy"]);
    }
    if set("DISPLAY") {
        to.push(&["xclip", "-selection", "clipboard"]);
    }
    to
}

/// Whether `program` was there and took `text`.
fn piped(program: &[&str], text: &str) -> bool {
    let Some((name, args)) = program.split_first() else {
        return false;
    };
    // Its own output goes nowhere: it must not draw over the view, and the ones that stay to hold the selection
    // must not keep a pipe open.
    let child = Command::new(name)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return false };
    let written = child
        .stdin
        .take()
        .is_some_and(|mut pipe| pipe.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|s| s.success()) && written
}

/// The OSC 52 sequence that sets the clipboard to `text`, wrapped for tmux when `tmux`.
pub(crate) fn osc52(text: &str, tmux: bool) -> String {
    let set = format!("\x1b]52;c;{}\x07", base64(text.as_bytes()));
    if tmux {
        // tmux's passthrough: every ESC inside doubled.
        format!("\x1bPtmux;{}\x1b\\", set.replace('\x1b', "\x1b\x1b"))
    } else {
        set
    }
}

/// Standard base64 with padding (RFC 4648 §4).
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            if i <= chunk.len() {
                let at = usize::try_from(n >> (18 - 6 * i) & 0x3f).unwrap_or(0);
                out.push(char::from(ABC.get(at).copied().unwrap_or(b'=')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machines_clipboard_is_used_only_by_someone_sat_at_it() {
        let with = |names: &'static [&'static str]| move |n: &str| names.contains(&n);
        assert_eq!(programs(true, with(&[])), [["pbcopy"]]);
        assert!(programs(true, with(&["SSH_CONNECTION"])).is_empty());
        assert!(programs(false, with(&["SSH_TTY", "DISPLAY"])).is_empty());
        assert!(programs(false, with(&[])).is_empty());
        let both = programs(false, with(&["WAYLAND_DISPLAY", "DISPLAY"]));
        assert_eq!(both.first().and_then(|p| p.first()), Some(&"wl-copy"));
        assert_eq!(both.last().and_then(|p| p.first()), Some(&"xclip"));
    }

    #[test]
    fn base64_is_rfc_4648s() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded, "{plain}");
        }
    }

    #[test]
    fn the_sequence_sets_the_clipboard_and_is_wrapped_for_tmux() {
        let plain = osc52("http://web.containers.doze", false);
        assert_eq!(plain, "\x1b]52;c;aHR0cDovL3dlYi5jb250YWluZXJzLmRvemU=\x07");
        let wrapped = osc52("http://web.containers.doze", true);
        assert_eq!(
            wrapped,
            "\x1bPtmux;\x1b\x1b]52;c;aHR0cDovL3dlYi5jb250YWluZXJzLmRvemU=\x07\x1b\\"
        );
    }
}
