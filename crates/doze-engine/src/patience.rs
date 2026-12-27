//! A bounded wait that is not over while something is on its way: an image, whose download takes as long as the line
//! needs. What is fetched has an end of its own (whoever fetches it gives up on one that stands still), so the wait's
//! limit is for all that is not: the time in which something came does not count.

use std::time::Duration;
use tokio::time::Instant;

/// Waits for `wait`, at most `limit`, looking every `look` whether something `comes`: the time until the next look does
/// not count then. `None`: the limit is over.
pub async fn unless_it_comes<T, F: Future<Output = bool>>(
    (limit, look): (Duration, Duration),
    wait: impl Future<Output = T>,
    comes: impl Fn() -> F,
) -> Option<T> {
    tokio::pin!(wait);
    let mut left = limit;
    loop {
        let from = Instant::now();
        if let Ok(done) = tokio::time::timeout(look.min(left), &mut wait).await {
            return Some(done);
        }
        if !comes().await {
            left = left.saturating_sub(from.elapsed());
        }
        if left.is_zero() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    const LIMIT: (Duration, Duration) = (Duration::from_secs(600), Duration::from_secs(5));

    async fn after(secs: u64) -> u64 {
        tokio::time::sleep(Duration::from_secs(secs)).await;
        secs
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_time_in_which_nothing_comes_counts() {
        let comes = AtomicBool::new(false);
        let looks = || async { comes.load(Ordering::SeqCst) };
        assert_eq!(unless_it_comes(LIMIT, after(599), looks).await, Some(599));
        let from = Instant::now();
        assert_eq!(unless_it_comes(LIMIT, after(700), looks).await, None);
        assert_eq!(from.elapsed(), LIMIT.0);
        comes.store(true, Ordering::SeqCst);
        assert_eq!(
            unless_it_comes(LIMIT, after(86_400), looks).await,
            Some(86_400)
        );
        // It came for an hour, and then nothing did.
        let from = Instant::now();
        let ends = async {
            after(3600).await;
            comes.store(false, Ordering::SeqCst);
            std::future::pending::<()>().await;
        };
        let (none, ()) = tokio::join!(unless_it_comes(LIMIT, after(86_400), looks), async {
            let _ = tokio::time::timeout(Duration::from_secs(3601), ends).await;
        });
        assert_eq!(none, None);
        assert!(from.elapsed() <= Duration::from_secs(3600) + LIMIT.0 + LIMIT.1);
    }
}
