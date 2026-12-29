//! Following the engine without a gap: read it whole once, then its events from the read's number on, those made between the
//! two among them. Each new connection reads anew, for another engine may answer there (an update, another home), whose
//! numbers say nothing of the one before. Kubernetes' informers begin the same way (list, then watch from the list's
//! version).

impl crate::Client {
    /// `read` reads the engine whole, hands it to the model and says the number its events follow from; then `each` is
    /// given the engine's events, the stock's with them, until the stream ends or it says stop. Never wakes anything;
    /// nothing is read on a timer.
    ///
    /// # Errors
    /// `read`'s fault, or as [`crate::Client::stream`].
    pub fn follow(
        &mut self,
        read: impl FnOnce(&mut crate::Client) -> Result<Option<u64>, crate::Fault>,
        each: impl FnMut(crate::control::Event) -> bool,
    ) -> Result<(), crate::Fault> {
        let since = read(self)?;
        self.events_and_stock(since, each)
    }
}
