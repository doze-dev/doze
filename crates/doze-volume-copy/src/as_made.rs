//! Whether anything was written into a volume of a container that does not run. An empty volume is given what the image has
//! at the place where it is mounted, before the first program starts, so a file alone does not say it: each is compared
//! with the image's own. Folders are not looked at, and nor are owners and modes: an image's first step is often to make and
//! to own them, and it does that again over what is there.

use crate::mounted::Mounted;
use crate::{Engine, Stop};
use doze_containers_client::docker::{Docker, Ends};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::io::{self, BufReader, Read};
use std::path::PathBuf;

/// The most of what a program printed that is read for its last lines.
const PRINTED_MOST: u64 = 1 << 20;
/// The most of what the engine says of an image.
const IMAGE_MOST: u64 = 4 << 20;

/// A volume by its engine's name, and where the container mounts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct At {
    pub volume: String,
    pub path: String,
}

/// What tells one file from another: its kind, and its bytes or where it leads.
type Is = (u8, Vec<u8>);

/// Whether something was written into each of `volumes`, which `container` mounts, or did until it was removed. Nobody may be
/// writing to them.
///
/// # Errors
/// The engine says no, or `stop` does.
pub fn written(
    engine: &Engine,
    container: &str,
    volumes: &[At],
    stop: Stop<'_>,
) -> io::Result<Vec<bool>> {
    let named: Vec<(String, &str)> = (0..)
        .zip(volumes)
        .map(|(n, v): (u32, _)| (n.to_string(), v.volume.as_str()))
        .collect();
    let mounts: Vec<(&str, &str)> = named.iter().map(|(n, v)| (n.as_str(), *v)).collect();
    let open = Mounted::of(engine, container, &mounts, stop)?;
    let all = mounts.iter().zip(volumes);
    let out = all.map(|((its, _), at)| {
        let image = || images(engine, container, &at.path, stop);
        compared(image, || open.read(its, stop))
    });
    let out = out.collect::<io::Result<_>>()?;
    open.close()?;
    Ok(out)
}

/// The image first, and all of it: the engine shows no second place while somebody is still reading a first one, and a
/// volume that is only half read holds it until `stop` ends the wait.
fn compared<R: Read>(
    image: impl FnOnce() -> io::Result<BTreeMap<PathBuf, Is>>,
    volume: impl FnOnce() -> io::Result<R>,
) -> io::Result<bool> {
    let has = image()?;
    differs(volume()?, &has)
}

/// What the image has at `path`. Of a container that does not run the engine shows its root alone, without its volumes, and
/// nothing can have written under one there.
fn images(
    engine: &Engine,
    container: &str,
    path: &str,
    stop: Stop<'_>,
) -> io::Result<BTreeMap<PathBuf, Is>> {
    let docker = Docker::at(engine.docker.clone());
    let from = docker.get(
        &format!("/containers/{container}/archive?path={}", escaped(path)),
        until(stop),
    );
    let from = match from {
        Ok(from) => from,
        Err(e) if stop() => return Err(e),
        // No such place in the image, or no such container any more: then nothing in the volume is known to be the image's.
        Err(_) => return Ok(BTreeMap::new()),
    };
    let mut all = BTreeMap::new();
    for entry in tar::Archive::new(from).entries()? {
        let mut entry = entry?;
        if let Some(is) = file(&mut entry)? {
            all.insert(under(&entry)?, is);
        }
    }
    Ok(all)
}

/// Whether there is a file in the tar `from` that the image, which `has` these, does not have so.
fn differs(from: impl Read, has: &BTreeMap<PathBuf, Is>) -> io::Result<bool> {
    let mut all = tar::Archive::new(from);
    for entry in all.entries()? {
        let mut entry = entry?;
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let at = under(&entry)?;
        let Some(its) = has.get(&at) else {
            return Ok(true);
        };
        if file(&mut entry)?.as_ref() != Some(its) {
            return Ok(true);
        }
    }
    // One that ends before its end says nothing of what is not in it: its reader fails here.
    io::copy(&mut all.into_inner(), &mut io::sink())?;
    Ok(false)
}

/// The path of `entry` in what was asked for, whose own name is the first part.
fn under<R: Read>(entry: &tar::Entry<'_, R>) -> io::Result<PathBuf> {
    let path = entry.path()?;
    let its = path.components().filter(|c| c.as_os_str() != ".");
    Ok(its.skip(1).collect())
}

/// `None`: a folder.
fn file<R: Read>(entry: &mut tar::Entry<'_, R>) -> io::Result<Option<Is>> {
    let kind = entry.header().entry_type();
    if kind.is_dir() {
        return Ok(None);
    }
    if let Some(to) = entry.link_name_bytes() {
        return Ok(Some((kind.as_byte(), to.into_owned())));
    }
    let mut hash = Sha256::new();
    let mut buf = vec![0; 64 << 10];
    loop {
        match entry.read(&mut buf)? {
            0 => break,
            n => hash.update(buf.get(..n).unwrap_or_default()),
        }
    }
    Ok(Some((kind.as_byte(), hash.finalize().to_vec())))
}

/// Where the image `image` says that it keeps its own data (`VOLUME`).
///
/// # Errors
/// The engine does not say, or has no such image.
pub fn declares(engine: &Engine, image: &str, stop: Stop<'_>) -> io::Result<Vec<String>> {
    let docker = Docker::at(engine.docker.clone());
    let from = docker.get(&format!("/images/{}/json", escaped(image)), until(stop))?;
    let mut said = Vec::new();
    from.take(IMAGE_MOST).read_to_end(&mut said)?;
    let said: serde_json::Value = serde_json::from_slice(&said).map_err(io::Error::other)?;
    let config = said
        .get("Config")
        .ok_or_else(|| io::Error::other("the containers engine does not say what the image is"))?;
    let all = config.get("Volumes").and_then(serde_json::Value::as_object);
    Ok(all.map(|v| v.keys().cloned().collect()).unwrap_or_default())
}

/// Whether the image of `container` has something at `path`. Asked of a container that never started: a start makes a folder
/// for each mount, and a program can write. `false`, too, when the engine does not say.
#[must_use]
pub fn has(engine: &Engine, container: &str, path: &str, stop: Stop<'_>) -> bool {
    let path = format!("/containers/{container}/archive?path={}", escaped(path));
    Docker::at(engine.docker.clone())
        .get(&path, until(stop))
        .is_ok()
}

/// The last `lines` lines `container` printed that say something; none when the engine does not say.
#[must_use]
pub fn last_said(engine: &Engine, container: &str, lines: usize, stop: Stop<'_>) -> Vec<String> {
    let docker = Docker::at(engine.docker.clone());
    let path = format!("/containers/{container}/logs?stdout=1&stderr=1&tail=50");
    let mut said = Vec::new();
    let read = docker
        .get(&path, until(stop))
        .and_then(|from| printed(&mut BufReader::new(from.take(PRINTED_MOST)), &mut said));
    if read.is_err() && said.is_empty() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&said).into_owned();
    let plain = |l: &str| -> String { l.chars().filter(|c| !c.is_control()).take(400).collect() };
    let all: Vec<String> = text
        .lines()
        .map(plain)
        .filter(|l| !l.trim().is_empty())
        .collect();
    all.get(all.len().saturating_sub(lines)..)
        .unwrap_or_default()
        .to_vec()
}

/// The text of both streams, whose pieces each come behind eight bytes: which stream it is, and how long the piece.
fn printed(from: &mut impl Read, to: &mut Vec<u8>) -> io::Result<()> {
    let mut head = [0u8; 8];
    loop {
        match from.read_exact(&mut head) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            read => read?,
        }
        let [_, _, _, _, a, b, c, d] = head;
        let long = u64::from(u32::from_be_bytes([a, b, c, d]));
        from.by_ref().take(long).read_to_end(to)?;
    }
}

fn until(stop: Stop<'_>) -> Ends<'_> {
    Ends {
        asked: stop,
        says: crate::STOPPED,
    }
}

/// `path` as a part of an address: a letter that means something there is spelled out.
fn escaped(path: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for b in path.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' | b':' | b'@' => {
                out.push(char::from(b));
            }
            b => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "as_made_tests.rs"]
mod tests;
