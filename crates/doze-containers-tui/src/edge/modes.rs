//! Which screen a program in a lent shell has the terminal on. `vi` and `less` draw on the other one and go back when
//! they end; when they are cut off, whoever ends the view goes back for them, and only then: the way back also puts the
//! cursor where it was before, which is wrong for a terminal that never left.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

/// A program is on the other screen.
static ELSEWHERE: AtomicBool = AtomicBool::new(false);
/// The end of what was seen, where half of a code may stand.
static TAIL: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// The longest code looked for, less a byte.
const LONGEST: usize = b"\x1b[?1049h".len() - 1;

/// Takes in what a program writes to the terminal.
pub(super) fn seen(bytes: &[u8]) {
    let mut tail = TAIL.lock().unwrap_or_else(PoisonError::into_inner);
    let from = tail.len();
    tail.extend_from_slice(bytes);
    let mut on = None;
    // Only codes that end in what is new.
    for end in from..tail.len() {
        let Some(so_far) = tail.get(..=end) else {
            continue;
        };
        let code = |last| {
            ["47", "1047", "1049"]
                .iter()
                .any(|n| so_far.ends_with(format!("\x1b[?{n}{last}").as_bytes()))
        };
        match tail.get(end) {
            Some(b'h') if code('h') => on = Some(true),
            Some(b'l') if code('l') => on = Some(false),
            _ => {}
        }
    }
    if let Some(on) = on {
        ELSEWHERE.store(on, Ordering::SeqCst);
    }
    let old = tail.len().saturating_sub(LONGEST);
    tail.drain(..old);
}

/// Whether a program has the terminal on the other screen.
pub(super) fn elsewhere() -> bool {
    ELSEWHERE.load(Ordering::SeqCst)
}

/// The shell is over.
pub(super) fn forget() {
    ELSEWHERE.store(false, Ordering::SeqCst);
    TAIL.lock().unwrap_or_else(PoisonError::into_inner).clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_on_the_other_screen_is_known_however_its_code_arrives() {
        for code in ["47", "1047", "1049"] {
            for cut in 0..=code.len() + 4 {
                let on = format!("\x1b[?{code}h");
                let (a, b) = on.as_bytes().split_at(cut);
                forget();
                seen(b"$ vi notes\r\n");
                seen(a);
                seen(b);
                seen(b"text");
                assert!(elsewhere(), "{code} cut at {cut}");
                seen(format!("bye\x1b[?{code}l$ ").as_bytes());
                assert!(!elsewhere(), "{code}");
            }
        }
        seen(b"\x1b[?25h\x1b[?1h\x1b[47h");
        assert!(!elsewhere());
    }
}
