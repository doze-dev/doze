//! The bytes a key sends to a shell, as xterm sends them: what is typed as itself, Control and Option (as Meta: an
//! escape before the key), the arrows and the keys around them, the function keys, with xterm's modifier numbers.
//! Keys with ⌘ are the app's, never the shell's.
//!
//! A key is named as GPUI names it (`a`, `enter`, `up`, `f5`, `space`), with the text it types when there is one.

/// The modifiers held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub cmd: bool,
}

/// What a program has asked of the terminal that changes what keys send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modes {
    /// Arrows as `ESC O A` rather than `ESC [ A` (DECCKM).
    pub app_cursor: bool,
    /// Pastes between `ESC [200~` and `ESC [201~`.
    pub bracketed_paste: bool,
    /// A full-screen program's own screen.
    pub alt_screen: bool,
    /// The wheel sends arrows on that screen.
    pub alternate_scroll: bool,
}

impl Mods {
    /// xterm's modifier number: 1, plus 1 for Shift, 2 for Option, 4 for Control.
    fn number(self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl)
    }

    fn any(self) -> bool {
        self.shift || self.alt || self.ctrl
    }
}

/// An arrow, Home or End: its letter.
fn cursor_letter(key: &str) -> Option<u8> {
    Some(match key {
        "up" => b'A',
        "down" => b'B',
        "right" => b'C',
        "left" => b'D',
        "home" => b'H',
        "end" => b'F',
        _ => return None,
    })
}

/// A key sent as `ESC [ n ~`: its number.
fn tilde_number(key: &str) -> Option<u8> {
    Some(match key {
        "insert" => 2,
        "delete" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        "f5" => 15,
        "f6" => 17,
        "f7" => 18,
        "f8" => 19,
        "f9" => 20,
        "f10" => 21,
        "f11" => 23,
        "f12" => 24,
        "f13" => 25,
        "f14" => 26,
        "f15" => 28,
        "f16" => 29,
        "f17" => 31,
        "f18" => 32,
        "f19" => 33,
        "f20" => 34,
        _ => return None,
    })
}

/// F1 to F4: their letter (`ESC O P` to `ESC O S`).
fn pf_letter(key: &str) -> Option<u8> {
    Some(match key {
        "f1" => b'P',
        "f2" => b'Q',
        "f3" => b'R',
        "f4" => b'S',
        _ => return None,
    })
}

/// The arrows, Home and End, the keys sent with a tilde, and F1 to F4.
fn special(key: &str, m: Mods, modes: Modes) -> Option<Vec<u8>> {
    if let Some(l) = cursor_letter(key) {
        return Some(if m.any() {
            format!("\x1b[1;{}{}", m.number(), char::from(l)).into_bytes()
        } else if modes.app_cursor {
            vec![0x1b, b'O', l]
        } else {
            vec![0x1b, b'[', l]
        });
    }
    if let Some(n) = tilde_number(key) {
        return Some(if m.any() {
            format!("\x1b[{n};{}~", m.number()).into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        });
    }
    let l = pf_letter(key)?;
    Some(if m.any() {
        format!("\x1b[1;{}{}", m.number(), char::from(l)).into_bytes()
    } else {
        vec![0x1b, b'O', l]
    })
}

/// Return, Backspace, Tab, Escape and Space, which are not typed text.
fn editing(key: &str, m: Mods) -> Option<Vec<u8>> {
    let plain: &[u8] = match key {
        "enter" => b"\r",
        "backspace" if m.ctrl => b"\x08",
        "backspace" => b"\x7f",
        "tab" if m.shift => return Some(b"\x1b[Z".to_vec()),
        "tab" => b"\t",
        "escape" => b"\x1b",
        "space" if m.ctrl => b"\x00",
        "space" => b" ",
        _ => return None,
    };
    Some(meta(m.alt, plain.to_vec()))
}

fn meta(alt: bool, mut bytes: Vec<u8>) -> Vec<u8> {
    if alt {
        bytes.insert(0, 0x1b);
    }
    bytes
}

/// Control with a character: the letters and `@[\]^_?` as their control codes, and the digits xterm maps.
fn control(c: char) -> Option<u8> {
    let c = c.to_ascii_lowercase();
    Some(match c {
        'a'..='z' => (c as u8) - b'a' + 1,
        '@' | '2' | ' ' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '/' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

/// The bytes `key` sends with `m` held, `typed` being the text it types (`None`: it types nothing). `None` when
/// the shell is sent nothing: a key with ⌘, a modifier alone, a key no terminal sends.
#[must_use]
pub fn bytes(key: &str, typed: Option<&str>, m: Mods, modes: Modes) -> Option<Vec<u8>> {
    if m.cmd {
        return None;
    }
    if let Some(b) = special(key, m, modes).or_else(|| editing(key, m)) {
        return Some(b);
    }
    let mut chars = key.chars();
    let single = match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    };
    if m.ctrl {
        let c = control(single?)?;
        return Some(meta(m.alt, vec![c]));
    }
    if m.alt {
        // Option as Meta: an escape, then the key as Shift makes it (Option's own character is not typed).
        let c = single?;
        let c = if m.shift { c.to_ascii_uppercase() } else { c };
        return Some(meta(true, c.to_string().into_bytes()));
    }
    let text = typed.filter(|t| !t.is_empty())?;
    Some(text.as_bytes().to_vec())
}

/// The arrows the wheel sends on a full-screen program's screen: one per line, up for positive.
#[must_use]
pub fn wheel_keys(lines: i32, modes: Modes) -> Vec<u8> {
    let key = if lines > 0 { "up" } else { "down" };
    let one = special(key, Mods::default(), modes).unwrap_or_default();
    one.repeat(usize::try_from(lines.unsigned_abs()).unwrap_or(0))
}

/// A paste's bytes; see [`crate::Screen::paste`].
#[must_use]
pub fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if !bracketed {
        return text.into_bytes();
    }
    let inner = text.replace("\x1b[201~", "").replace("\x1b[200~", "");
    format!("\x1b[200~{inner}\x1b[201~").into_bytes()
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
