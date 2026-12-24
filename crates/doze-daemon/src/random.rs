//! Words nobody can guess and nothing else has: a password, a name for something that has none.

/// `bytes` random ones, in hex: nothing in it means anything to a shell, a database or a URL.
///
/// # Errors
/// The system has none to give.
pub(crate) fn hex(bytes: usize) -> Result<String, String> {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).map_err(|e| format!("the system gave no random bytes: {e}"))?;
    Ok(hex::encode(b))
}
