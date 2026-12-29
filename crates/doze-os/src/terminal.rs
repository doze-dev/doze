//! The size of the terminal this process has. Asked of the system alone, by one call that costs nothing and starts nothing:
//! crossterm's `terminal::size` starts `tput` twice when there is no terminal, for each time it is asked.

/// The columns and rows of the terminal that standard output, input or error is; `None` when none of them is one. One that
/// was never given a size, or was set to none, says 0 and 0.
#[cfg(unix)]
#[must_use]
pub fn size() -> Option<(u16, u16)> {
    of(std::io::stdout())
        .or_else(|| of(std::io::stdin()))
        .or_else(|| of(std::io::stderr()))
}

#[cfg(unix)]
fn of(stream: impl std::os::fd::AsFd) -> Option<(u16, u16)> {
    let size = rustix::termios::tcgetwinsize(stream).ok()?;
    Some((size.ws_col, size.ws_row))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rustix::pty::{OpenptFlags, openpt};
    use rustix::termios::{Winsize, tcsetwinsize};

    #[test]
    fn a_terminal_has_a_size_and_a_file_and_a_pipe_have_none() {
        let terminal = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        rustix::pty::grantpt(&terminal).unwrap();
        rustix::pty::unlockpt(&terminal).unwrap();
        // macOS gives the size only while the other side is open.
        let name = rustix::pty::ptsname(&terminal, Vec::new()).unwrap();
        let side = std::fs::File::open(std::ffi::OsStr::new(name.to_str().unwrap())).unwrap();
        assert_eq!(of(&side), Some((0, 0)), "it was never given one");
        let size = Winsize {
            ws_col: 101,
            ws_row: 33,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        tcsetwinsize(&side, size).unwrap();
        assert_eq!(of(&side), Some((101, 33)));
        assert_eq!(of(std::fs::File::open("/dev/null").unwrap()), None);
        assert_eq!(of(std::io::pipe().unwrap().0), None);
    }
}
