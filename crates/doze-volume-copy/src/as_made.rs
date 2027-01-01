//! Whether anything was written into a volume of a container that does not run. An empty volume is given what the image has
//! at the place where it is mounted, before the first program starts, so a file alone does not say it: each is compared
//! with the image's own. Folders are not looked at, and nor are owners and modes: an image's first step is often to make and
//! to own them, and it does that again over what is there.

use crate::mounted::Mounted;
use crate::{Engine, Stop};
use doze_containers_client::docker::{Docker, Ends};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::path::PathBuf;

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
    let open = Mounted::to_look(engine, container, &mounts, stop)?;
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
    let config = config(engine, image, stop)?;
    let all = config.get("Volumes").and_then(serde_json::Value::as_object);
    Ok(all.map(|v| v.keys().cloned().collect()).unwrap_or_default())
}

/// What an image runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Serves {
    /// The TCP ports that it says it serves on (`EXPOSE`), lowest first.
    pub ports: Vec<u16>,
    /// What it runs its command with (`ENTRYPOINT`); empty: nothing.
    pub entrypoint: Vec<String>,
    /// The program that its command names (`CMD`); empty: it has none.
    pub program: String,
}

/// What the image `image` runs, as it says itself.
///
/// # Errors
/// The engine does not say, or has no such image.
pub fn serves(engine: &Engine, image: &str, stop: Stop<'_>) -> io::Result<Serves> {
    Ok(said_in(&config(engine, image, stop)?))
}

/// The same, from what the image says of itself.
fn said_in(config: &serde_json::Value) -> Serves {
    let all = config
        .get("ExposedPorts")
        .and_then(serde_json::Value::as_object);
    let entrypoint = config.get("Entrypoint").and_then(|e| e.as_array());
    let words = |all: &Vec<serde_json::Value>| {
        let word = |w: &serde_json::Value| w.as_str().map(str::to_owned);
        all.iter().filter_map(word).collect()
    };
    let program = config.pointer("/Cmd/0").and_then(|p| p.as_str());
    Serves {
        ports: all.map(|all| tcp(all.keys())).unwrap_or_default(),
        entrypoint: entrypoint.map(words).unwrap_or_default(),
        program: program.unwrap_or_default().to_owned(),
    }
}

/// Of ports written `5432/tcp` or `5432`, those that carry TCP.
fn tcp<'a>(all: impl Iterator<Item = &'a String>) -> Vec<u16> {
    let number = |said: &String| match said.split_once('/') {
        Some((port, "tcp")) => port.parse().ok(),
        Some(_) => None,
        None => said.parse().ok(),
    };
    let mut ports: Vec<u16> = all.filter_map(number).collect();
    ports.sort_unstable();
    ports
}

/// What the image says of itself.
fn config(engine: &Engine, image: &str, stop: Stop<'_>) -> io::Result<serde_json::Value> {
    let docker = Docker::at(engine.docker.clone());
    let from = docker.get(&format!("/images/{}/json", escaped(image)), until(stop))?;
    let mut said = Vec::new();
    from.take(IMAGE_MOST).read_to_end(&mut said)?;
    let said: serde_json::Value = serde_json::from_slice(&said).map_err(io::Error::other)?;
    said.get("Config")
        .cloned()
        .ok_or_else(|| io::Error::other("the containers engine does not say what the image is"))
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
