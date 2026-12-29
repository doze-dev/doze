//! A connection to a program that says when the program has said something: whoever connects to one that is not up gets
//! nothing back.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// `inner`, and what is done at the first byte that is read from it.
pub(crate) struct Answers<S> {
    inner: S,
    then: Option<Box<dyn FnOnce() + Send>>,
}

impl<S> Answers<S> {
    pub(crate) fn new(inner: S, then: Box<dyn FnOnce() + Send>) -> Answers<S> {
        Answers {
            inner,
            then: Some(then),
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Answers<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let me = self.get_mut();
        let had = buf.filled().len();
        ready!(Pin::new(&mut me.inner).poll_read(cx, buf))?;
        if buf.filled().len() > had
            && let Some(then) = me.then.take()
        {
            then();
        }
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Answers<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    #[tokio::test]
    async fn it_is_done_once_and_only_for_an_answer() {
        let done = Arc::new(AtomicU32::new(0));
        let count = |done: &Arc<AtomicU32>| {
            let done = done.clone();
            Box::new(move || {
                done.fetch_add(1, Ordering::Relaxed);
            })
        };
        // Taken, and closed without a word: nobody was there.
        let (here, there) = tokio::io::duplex(64);
        drop(there);
        let mut silent = Answers::new(here, count(&done));
        let _ = silent.write_all(b"hello").await;
        assert_eq!(silent.read(&mut [0; 8]).await.unwrap_or(0), 0);
        assert_eq!(done.load(Ordering::Relaxed), 0);

        let (here, mut there) = tokio::io::duplex(64);
        let mut speaks = Answers::new(here, count(&done));
        for _ in 0..3 {
            there.write_all(b"R").await.unwrap();
            assert_eq!(speaks.read(&mut [0; 8]).await.unwrap(), 1);
        }
        assert_eq!(done.load(Ordering::Relaxed), 1);
    }
}
