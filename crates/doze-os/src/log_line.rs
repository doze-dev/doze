//! A line to a long-running program's own log, which is its stderr: the one write that cannot take the program down.
//! `eprintln!` panics when the write fails, a release build aborts on a panic, and a log whose disk is full is exactly
//! when a daemon has most to say and most to lose by dying in the middle of a stop. A line that cannot be written is
//! dropped.

use std::fmt::Arguments;
use std::io::Write;

/// Writes `text` and a newline to stderr in one write (two threads' lines do not interleave); a failed write is
/// dropped, never a panic.
pub fn line(text: Arguments<'_>) {
    write_line(&mut std::io::stderr().lock(), text);
}

/// [`line()`], to any writer.
pub fn write_line(out: &mut dyn Write, text: Arguments<'_>) {
    let _ = out.write_all(format!("{text}\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A log that has no room left.
    struct Full;

    impl Write for Full {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
        }
    }

    /// A full disk drops the line; it does not panic, as `eprintln!` does.
    #[test]
    fn a_line_that_cannot_be_written_is_dropped() {
        write_line(&mut Full, format_args!("names: {}", "parked"));
        let mut kept = Vec::new();
        write_line(&mut kept, format_args!("doze daemon: {}", "serving"));
        assert_eq!(kept, b"doze daemon: serving\n");
    }
}
