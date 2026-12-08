//! A container's address as the edge resolves it (its name, with its port only when nothing holds doze's front door
//! here), and copying it to the terminal's clipboard with OSC 52: the terminal, not this program, holds the
//! clipboard, so it works over ssh. Terminals that refuse OSC 52 (some ask first, or turn it off) copy nothing and
//! say nothing; tmux passes it on only inside its own wrapping, which is added when `TMUX` is set.

use std::io::Write;
use std::path::PathBuf;

use crate::msg::Address;
use doze_containers_view::names;

/// The URL a container is opened and copied by, or why there is none.
pub(super) fn url(a: &Address) -> Result<String, String> {
    let fronted = front_door_held();
    names::url_of(a.name.as_deref(), a.https, a.port, fronted)
        .ok_or_else(|| names::nothing_to_open(&a.container, fronted))
}

/// Whether a doze program holds the front door here: the registry under the Doze home (`DOZE_HOME`, else `~/.doze`)
/// names its holder.
fn front_door_held() -> bool {
    let home = std::env::var_os("DOZE_HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".doze")));
    home.and_then(|h| std::fs::read(h.join("names.json")).ok())
        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
        .is_some_and(|v| v.get("_ingress").is_some())
}

/// Copies `a`'s URL to the terminal's clipboard; the words that say so, or why not.
pub(super) fn copy(a: &Address) -> Result<String, String> {
    let url = url(a)?;
    let tmux = std::env::var_os("TMUX").is_some_and(|t| !t.is_empty());
    let mut out = std::io::stdout();
    out.write_all(osc52(&url, tmux).as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| format!("the terminal could not be written: {e}"))?;
    Ok(names::copied(&url))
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
