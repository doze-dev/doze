//! The Docker Engine API on the engine's Docker socket, for the little that the control protocol has no word for: a tar
//! stream out of a container and into it, and an image given as a file. HTTP/1.1, one connection a call, and nothing of
//! it is held in memory but one buffer.

mod ends;
mod tries;

pub use crate::heard::Ends;
use crate::heard::Heard;
use crate::polled::Polled;
use doze_local::LocalStream;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

pub use ends::{Ended, Endings};
pub use tries::Tries;

/// The API version asked for: the oldest the engine takes.
const VERSION: &str = "v1.44";
/// The most of a head, or of a refusal, that is read.
const HEAD_MOST: u64 = 64 << 10;
/// How much is sent at a time.
const PIECE: usize = 128 << 10;

/// The engine's Docker socket.
#[derive(Debug, Clone)]
pub struct Docker {
    socket: PathBuf,
}

/// The bytes of an answer as they come. One that ends before the engine said that it does is an error, never a short
/// answer.
#[derive(Debug)]
pub struct Body<R> {
    from: R,
    framing: Framing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Framing {
    /// What is left of the chunk being read; `None`: the next chunk's size comes first.
    Chunked(Option<u64>),
    Length(u64),
    /// Until the engine hangs up.
    Close,
    Over,
}

impl Docker {
    #[must_use]
    pub fn at(socket: PathBuf) -> Docker {
        Docker { socket }
    }

    /// What `GET path` answers. Every wait for it, and for more of it, ends when `ends` says so.
    ///
    /// # Errors
    /// The engine is not there, or refuses in words of its own.
    pub fn get<'a>(&self, path: &str, ends: Ends<'a>) -> io::Result<Body<BufReader<Heard<'a>>>> {
        let mut to = Heard::new(self.connect()?, ends)?;
        asks(&mut to, "GET", path, "")?;
        answer(to)
    }

    /// Asks how the container `name` ends, while it still runs: one that is removed as it ends says it to nobody after. The
    /// engine has begun to wait once this answers; its end is waited for at most `within`.
    ///
    /// # Errors
    /// The engine is not there, or has no such container.
    pub fn ending(&self, name: &str, within: std::time::Duration) -> io::Result<Ending> {
        let path = format!("/containers/{name}/wait?condition=not-running");
        let mut to = LocalStream::connect(&self.socket)?;
        asks(&mut to, "POST", &path, "Content-Length: 0\r\n")?;
        read_answer(BufReader::new(Polled::new(to, Some(within)))).map(Ending)
    }

    /// `method path` with all of `body`; what the engine says when it is done is read and dropped. Every wait for the engine
    /// ends when `ends` says so.
    ///
    /// # Errors
    /// As [`Docker::get`], and when `body` cannot be read to its end: the engine is then not told that it had one.
    pub fn send(
        &self,
        (method, path): (&str, &str),
        content: &str,
        body: &mut dyn Read,
        ends: Ends<'_>,
    ) -> io::Result<()> {
        let head = format!("Content-Type: {content}\r\nTransfer-Encoding: chunked\r\n");
        let mut to = Heard::new(self.connect()?, ends)?;
        asks(&mut to, method, path, &head)?;
        // A refusal (a full disk) may come before all is sent: its words are worth more than the broken pipe.
        match pour(body, &mut to) {
            Err(Poured::Reading(e)) => return Err(e),
            Err(Poured::Writing(broken)) => {
                return match answer(to) {
                    Err(refused) if refused.kind() == io::ErrorKind::Other => Err(refused),
                    _ => Err(broken),
                };
            }
            Ok(()) => {}
        }
        io::copy(&mut answer(to)?, &mut io::sink()).map(drop)
    }

    fn connect(&self) -> io::Result<UnixStream> {
        UnixStream::connect(&self.socket)
    }
}

/// The head of a request, `more` its other fields.
fn asks(to: &mut dyn Write, method: &str, path: &str, more: &str) -> io::Result<()> {
    write!(
        to,
        "{method} /{VERSION}{path} HTTP/1.1\r\nHost: doze\r\nConnection: close\r\n{more}\r\n"
    )
}

/// The end of a container, asked for before it came.
#[derive(Debug)]
pub struct Ending(Body<BufReader<Polled>>);

impl Ending {
    /// Its exit code, once it has one.
    ///
    /// # Errors
    /// The engine does not say.
    pub fn code(self) -> io::Result<i64> {
        let mut said = Vec::new();
        self.0.take(HEAD_MOST).read_to_end(&mut said)?;
        let said: serde_json::Value = serde_json::from_slice(&said).map_err(io::Error::other)?;
        let code = said.get("StatusCode").and_then(serde_json::Value::as_i64);
        code.ok_or_else(|| io::Error::other("the containers engine did not say how it ended"))
    }
}

/// Which side failed.
enum Poured {
    Reading(io::Error),
    Writing(io::Error),
}

/// All of `body` as chunks, and the one that ends them.
fn pour(body: &mut dyn Read, to: &mut dyn Write) -> Result<(), Poured> {
    let mut buf = vec![0; PIECE];
    loop {
        let n = match body.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Poured::Reading(e)),
        };
        let piece = buf.get(..n).unwrap_or_default();
        let mut write = || {
            write!(to, "{n:x}\r\n")?;
            to.write_all(piece)?;
            to.write_all(b"\r\n")
        };
        write().map_err(Poured::Writing)?;
        if n == 0 {
            return Ok(());
        }
    }
}

fn answer(from: Heard<'_>) -> io::Result<Body<BufReader<Heard<'_>>>> {
    read_answer(BufReader::with_capacity(PIECE, from))
}

// fuzz:parser fuzz_docker_answer
/// The body of the answer on `from`, or what the engine refused with.
///
/// # Errors
/// It is no HTTP answer, or a refusal: `NotFound` for what the engine does not have, with no system error in it.
pub fn read_answer<R: BufRead>(mut from: R) -> io::Result<Body<R>> {
    let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_owned());
    let mut head = (&mut from).take(HEAD_MOST);
    let mut line = String::new();
    head.read_line(&mut line)?;
    let status: u16 = line
        .split_ascii_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| bad("the containers engine's answer is no HTTP"))?;
    let mut framing = Framing::Close;
    loop {
        line.clear();
        if head.read_line(&mut line)? == 0 {
            return Err(bad("the containers engine's answer has no end to its head"));
        }
        let field = line.trim_ascii_end();
        if field.is_empty() {
            break;
        }
        let Some((name, value)) = field.split_once(':') else {
            continue;
        };
        let value = value.trim_ascii();
        if name.eq_ignore_ascii_case("transfer-encoding") && value.eq_ignore_ascii_case("chunked") {
            framing = Framing::Chunked(None);
        } else if name.eq_ignore_ascii_case("content-length") && framing == Framing::Close {
            let n = value.parse().map_err(|_| bad("a length that is none"))?;
            framing = Framing::Length(n);
        }
    }
    if status == 204 {
        framing = Framing::Over;
    }
    let mut body = Body { from, framing };
    if (200..300).contains(&status) {
        return Ok(body);
    }
    let mut said = Vec::new();
    let _ = (&mut body).take(HEAD_MOST).read_to_end(&mut said);
    let words = serde_json::from_slice::<serde_json::Value>(&said).ok();
    let words = words.and_then(|v| v.get("message")?.as_str().map(str::to_owned));
    let words = words.unwrap_or_else(|| format!("the containers engine answered {status}"));
    Err(match status {
        404 => io::Error::new(io::ErrorKind::NotFound, words),
        _ => io::Error::other(words),
    })
}

impl<R: BufRead> Body<R> {
    /// The size of the next chunk; none is left after one of nothing.
    fn next_chunk(&mut self) -> io::Result<()> {
        let mut line = String::new();
        (&mut self.from).take(64).read_line(&mut line)?;
        let size = line.trim_ascii_end().split(';').next().unwrap_or_default();
        let Ok(n) = u64::from_str_radix(size, 16) else {
            return Err(cut_short());
        };
        self.framing = match n {
            0 => Framing::Over,
            n => Framing::Chunked(Some(n)),
        };
        Ok(())
    }

    /// The line end after a chunk.
    fn chunk_over(&mut self) -> io::Result<()> {
        let mut end = [0; 2];
        self.from.read_exact(&mut end).map_err(|_| cut_short())?;
        self.framing = Framing::Chunked(None);
        Ok(())
    }
}

fn cut_short() -> io::Error {
    io::Error::new(
        io::ErrorKind::UnexpectedEof,
        "the containers engine stopped in the middle of its answer",
    )
}

impl<R: BufRead> Read for Body<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.framing == Framing::Chunked(None) {
            self.next_chunk()?;
        }
        let left = match self.framing {
            Framing::Over | Framing::Length(0) => return Ok(0),
            Framing::Close => return self.from.read(buf),
            Framing::Chunked(None) => return Err(cut_short()),
            Framing::Chunked(Some(n)) | Framing::Length(n) => n,
        };
        let most = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
        let n = self.from.read(buf.get_mut(..most).unwrap_or_default())?;
        if n == 0 {
            return Err(cut_short());
        }
        let left = left - n as u64;
        match &mut self.framing {
            Framing::Chunked(at) if left > 0 => *at = Some(left),
            Framing::Chunked(_) => self.chunk_over()?,
            Framing::Length(at) => *at = left,
            Framing::Close | Framing::Over => {}
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(answer: &str) -> io::Result<String> {
        let mut out = String::new();
        read_answer(answer.as_bytes())?.read_to_string(&mut out)?;
        Ok(out)
    }

    #[test]
    fn each_way_an_answer_ends() {
        let ok = "HTTP/1.1 200 OK\r\n";
        let chunked = "Transfer-Encoding: chunked\r\n\r\n";
        let said = body(&format!(
            "{ok}{chunked}5\r\nhello\r\n6;x=1\r\n world\r\n0\r\n\r\n"
        ));
        assert_eq!(said.unwrap(), "hello world");
        assert_eq!(
            body(&format!("{ok}content-length: 2\r\n\r\nhi there")).unwrap(),
            "hi"
        );
        assert_eq!(body(&format!("{ok}\r\nto the end")).unwrap(), "to the end");
        assert_eq!(body("HTTP/1.1 204 No Content\r\n\r\n").unwrap(), "");
    }

    /// An engine that goes away in the middle never looks like the end.
    #[test]
    fn one_cut_short_is_an_error() {
        let whole = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n";
        for cut in 0..whole.len() - 4 {
            let got = body(whole.get(..cut).unwrap());
            assert!(got.is_err(), "cut at {cut}: {got:?}");
        }
        assert!(body("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nhello").is_err());
    }

    #[test]
    fn a_refusal_is_in_the_engines_words() {
        let said =
            body("HTTP/1.1 500 x\r\nContent-Length: 28\r\n\r\n{\"message\":\"the disk is full\"}");
        assert!(said.is_err(), "{said:?}");
        let text = "{\"message\":\"the disk is full\"}";
        let said = body(&format!(
            "HTTP/1.1 500 x\r\nContent-Length: {}\r\n\r\n{text}",
            text.len()
        ));
        assert_eq!(said.unwrap_err().to_string(), "the disk is full");
        let bare = body("HTTP/1.1 502 x\r\nContent-Length: 0\r\n\r\n");
        assert_eq!(
            bare.unwrap_err().to_string(),
            "the containers engine answered 502"
        );
    }

    #[test]
    fn what_is_sent_is_read_back_by_the_same_rules() {
        let mut sent = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        let data = vec![7; PIECE + 3];
        assert!(pour(&mut data.as_slice(), &mut sent).is_ok());
        let mut back = Vec::new();
        read_answer(sent.as_slice())
            .unwrap()
            .read_to_end(&mut back)
            .unwrap();
        assert_eq!(back, data);
    }
}
