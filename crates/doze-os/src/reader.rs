//! Whether anyone still reads this process's standard output. A follow (`logs -f`) finds that out when a write fails,
//! which on a quiet stream may be never: `logs -f web | head -1` waited for a line that did not come.

/// Whether standard output is a pipe or a socket whose reader has gone. A file and a terminal have none to lose. On
/// Windows it is never said, and the next write finds out.
#[must_use]
pub fn gone() -> bool {
    #[cfg(unix)]
    return hung_up(std::io::stdout());
    #[cfg(not(unix))]
    return false;
}

/// Whether the other end of `out` has gone.
#[cfg(unix)]
fn hung_up(out: impl std::os::fd::AsFd) -> bool {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    // Room to write is asked for, though it is not needed: macOS tells the hang-up of a pipe that nothing is asked of to
    // nobody.
    let mut fds = [PollFd::new(&out, PollFlags::OUT)];
    let now = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if poll(&mut fds, Some(&now)).is_err() {
        return false;
    }
    let [fd] = fds;
    fd.revents().intersects(PollFlags::HUP | PollFlags::ERR)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_pipe_whose_reader_left_is_told_from_one_that_is_read_and_from_a_file() {
        let (reader, writer) = std::io::pipe().unwrap();
        assert!(!hung_up(&writer));
        drop(reader);
        assert!(hung_up(&writer));
        let (mine, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        assert!(!hung_up(&mine));
        drop(theirs);
        assert!(hung_up(&mine));
        assert!(!hung_up(tempfile::tempfile().unwrap()));
        assert!(!hung_up(std::fs::File::open("/dev/null").unwrap()));
    }
}
