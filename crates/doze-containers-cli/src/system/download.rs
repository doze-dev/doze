//! A download for a program with no http client of its own: the system's `curl`, which every Linux distribution and
//! macOS have. What is fetched is checked against the release's checksums by whoever asked for it.

use std::io::Read as _;
use std::path::Path;
use std::process::Stdio;

/// `url` by `curl`, at most `limit` bytes; the failure in words. A redirect is followed to https only.
pub(super) fn by_curl(curl: &Path, url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut child = doze_os::start::program(curl)
        .args(["-fsSL", "--proto", "=https,http,file"])
        .args(["--proto-redir", "=https", "--connect-timeout", "20"])
        .args(["--retry", "2", "--url", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl, which downloads it, did not start ({e})"))?;
    let mut bytes = Vec::new();
    let read = match child.stdout.take() {
        Some(out) => out.take(limit.saturating_add(1)).read_to_end(&mut bytes),
        None => Ok(0),
    };
    if bytes.len() as u64 > limit {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("it is larger than {limit} bytes"));
    }
    let end = child
        .wait_with_output()
        .map_err(|e| format!("curl did not end ({e})"))?;
    if !end.status.success() {
        let said = String::from_utf8_lossy(&end.stderr);
        let last = said.trim().lines().last().unwrap_or("curl failed");
        return Err(last.trim_start_matches("curl: ").to_owned());
    }
    read.map_err(|e| format!("the download broke off ({e})"))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(url: &str, limit: u64) -> Result<Vec<u8>, String> {
        by_curl(Path::new("curl"), url, limit)
    }

    #[test]
    fn a_file_comes_whole_up_to_its_limit_and_a_missing_one_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("engine.tar.gz");
        let bytes: Vec<u8> = (0..300_000u32).flat_map(u32::to_le_bytes).collect();
        std::fs::write(&at, &bytes).unwrap();
        let url = format!("file://{}", at.display());
        assert_eq!(get(&url, bytes.len() as u64).unwrap(), bytes);
        let over = get(&url, bytes.len() as u64 - 1).unwrap_err();
        assert!(over.contains("larger than"), "{over}");
        let gone = get(&format!("{url}.gone"), 10).unwrap_err();
        assert!(!gone.is_empty() && !gone.starts_with("curl:"), "{gone}");
        let none = by_curl(&dir.path().join("no-curl"), &url, 10).unwrap_err();
        assert!(none.contains("did not start"), "{none}");
    }
}
