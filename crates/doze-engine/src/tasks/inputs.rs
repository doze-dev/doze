//! The files a task lists as its `inputs`, and their hash (Go's `internal/inputs`, its hash kept byte for byte so a
//! task Go recorded as done is not run again after the switch). A task runs again when the hash changes; the watcher
//! uses the same matcher to decide which changes matter.
//!
//! A pattern is a path relative to the task's folder. `*` and `?` match within one path segment, `[…]` is a class (Go's
//! `path.Match`), and a segment of `**` matches any number of segments, none included.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Folders a pattern walks into only by naming them.
const SKIPPED: [&str; 3] = [".git", "node_modules", ".doze"];

/// Folders that tools fill, which a look for saved files leaves alone too, unless the pattern names them: nobody writes
/// there by hand. Names that people also give to folders of their own (`dist`, `build`, `out`, `vendor`, `target`)
/// are not here: such a folder is left alone only when it says itself what it is ([`MARK`]). `site-packages` is what a virtual environment
/// of Python holds, whatever it is called: one made in the folder of the code itself hides nothing of that.
const MADE: [&str; 10] = [
    "__pycache__",
    "site-packages",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".gradle",
    ".terraform",
    ".hg",
    ".svn",
];

/// The file by which a folder says that it is a cache (<https://bford.info/cachedir/>): Cargo's `target`, those of
/// pytest, mypy and ruff.
const MARK: &str = "CACHEDIR.TAG";

// fuzz:parser fuzz_glob
/// Whether the slash-separated relative path `name` matches `pattern`.
pub fn matches(pattern: &str, name: &str) -> bool {
    let pat: Vec<&str> = pattern.split('/').collect();
    let name: Vec<&str> = name.split('/').collect();
    let memo = vec![None; (pat.len() + 1) * (name.len() + 1)];
    Segs {
        pat: &pat,
        name: &name,
        memo,
    }
    .at(0, 0)
}

/// Segment matching, each (pattern segment, name segment) pair decided once: a pattern of many `**` against a deep
/// path would otherwise try every split at every `**` (exponential; the fuzzer's timeout found it).
struct Segs<'a> {
    pat: &'a [&'a str],
    name: &'a [&'a str],
    memo: Vec<Option<bool>>,
}

impl Segs<'_> {
    fn at(&mut self, pi: usize, ni: usize) -> bool {
        let key = pi * (self.name.len() + 1) + ni;
        if let Some(Some(v)) = self.memo.get(key) {
            return *v;
        }
        let v = self.decide(pi, ni);
        if let Some(slot) = self.memo.get_mut(key) {
            *slot = Some(v);
        }
        v
    }

    fn decide(&mut self, pi: usize, ni: usize) -> bool {
        let Some(first) = self.pat.get(pi) else {
            return ni >= self.name.len();
        };
        if *first == "**" {
            // A run of `**` is one.
            let mut next = pi + 1;
            while self.pat.get(next) == Some(&"**") {
                next += 1;
            }
            if next >= self.pat.len() {
                return true;
            }
            for i in ni..=self.name.len() {
                if self.at(next, i) {
                    return true;
                }
            }
            return false;
        }
        let Some(seg) = self.name.get(ni) else {
            return false;
        };
        let p: Vec<char> = first.chars().collect();
        let s: Vec<char> = seg.chars().collect();
        segment(&p, &s) && self.at(pi + 1, ni + 1)
    }
}

/// Go's `path.Match` within one segment, by its chunk algorithm: each run of stars is followed by a chunk of literal
/// characters, classes and `?`, and the first place a chunk matches is taken, trying later places only while the rest
/// fails. That keeps it linear in the stars (a naive backtracker took seconds on `*a*a*a*a*a*a*a*a*b`).
/// A malformed pattern matches nothing.
fn segment(p: &[char], s: &[char]) -> bool {
    let (mut p, mut s) = (p, s);
    'chunks: while !p.is_empty() {
        let (star, chunk, rest) = scan_chunk(p);
        p = rest;
        if star && chunk.is_empty() {
            return true; // a trailing star takes the rest of the segment
        }
        if let Some(t) = match_chunk(chunk, s)
            && (t.is_empty() || !p.is_empty())
        {
            s = t;
            continue;
        }
        if star {
            for i in 0..s.len() {
                if let Some(t) = match_chunk(chunk, s.get(i + 1..).unwrap_or_default()) {
                    if p.is_empty() && !t.is_empty() {
                        continue;
                    }
                    s = t;
                    continue 'chunks;
                }
            }
        }
        return false;
    }
    s.is_empty()
}

/// Splits off the stars at the front, then the chunk up to the next star outside a class.
fn scan_chunk(p: &[char]) -> (bool, &[char], &[char]) {
    let start = p.iter().take_while(|c| **c == '*').count();
    let p = p.get(start..).unwrap_or_default();
    let (mut i, mut in_class) = (0, false);
    while let Some(c) = p.get(i) {
        match c {
            '\\' => i += 1,
            '[' => in_class = true,
            ']' => in_class = false,
            '*' if !in_class => break,
            _ => {}
        }
        i += 1;
    }
    let i = i.min(p.len());
    (
        start > 0,
        p.get(..i).unwrap_or_default(),
        p.get(i..).unwrap_or_default(),
    )
}

/// Matches `chunk` against the front of `s`: what is left of `s`, or `None`.
fn match_chunk<'s>(mut chunk: &[char], mut s: &'s [char]) -> Option<&'s [char]> {
    while let Some((pc, rest)) = chunk.split_first() {
        let (c, s_rest) = s.split_first()?;
        chunk = match pc {
            '[' => {
                let (set, after) = class(rest)?;
                if !set.has(*c) {
                    return None;
                }
                after
            }
            '?' => rest,
            '\\' => {
                let (e, after) = rest.split_first()?;
                if e != c {
                    return None;
                }
                after
            }
            pc => {
                if pc != c {
                    return None;
                }
                rest
            }
        };
        s = s_rest;
    }
    Some(s)
}

/// A `[…]` class: its ranges and whether it is negated.
struct Class {
    negated: bool,
    ranges: Vec<(char, char)>,
}

impl Class {
    fn has(&self, c: char) -> bool {
        self.ranges.iter().any(|(lo, hi)| *lo <= c && c <= *hi) != self.negated
    }
}

/// Parses a class after its `[`: the class and what follows its `]`. `None` when malformed (Go's `ErrBadPattern`).
fn class(mut p: &[char]) -> Option<(Class, &[char])> {
    let mut cls = Class {
        negated: false,
        ranges: Vec::new(),
    };
    if let Some(('^', rest)) = p.split_first() {
        cls.negated = true;
        p = rest;
    }
    loop {
        if let Some((']', rest)) = p.split_first()
            && !cls.ranges.is_empty()
        {
            return Some((cls, rest));
        }
        let (lo, rest) = escaped(p)?;
        p = rest;
        let mut hi = lo;
        if let Some(('-', rest)) = p.split_first() {
            let (h, rest) = escaped(rest)?;
            hi = h;
            p = rest;
        }
        cls.ranges.push((lo, hi));
    }
}

/// One character of a class, `\` escaping the next; `-`, `]` or the end are malformed here.
fn escaped(p: &[char]) -> Option<(char, &[char])> {
    match p.split_first()? {
        ('-' | ']', _) => None,
        ('\\', rest) => rest.split_first().map(|(c, r)| (*c, r)),
        (c, rest) => Some((*c, rest)),
    }
}

/// The folder a pattern can match under: its segments before the first with a wildcard.
pub(crate) fn root(pattern: &str) -> String {
    let keep: Vec<&str> = pattern
        .split('/')
        .take_while(|seg| !seg.contains(['*', '?', '[']))
        .collect();
    keep.join("/")
}

/// The files under `dir` that any pattern matches, as sorted slash-separated paths relative to `dir`. Folders that
/// are not there yet match nothing; `.git`, `node_modules` and `.doze` are walked only by a pattern that names them;
/// links are not followed into.
pub fn files(dir: &Path, patterns: &[String]) -> Vec<String> {
    found(dir, patterns)
        .into_keys()
        .map(|rel| String::from_utf8_lossy(&rel).into_owned())
        .collect()
}

/// The folders under `dir` that a look for saved files leaves alone because they say that they are caches, though `pattern`
/// matches a file in them. Not one that a tool names so itself (`target`, or a hidden one): those are no surprise.
#[must_use]
pub fn left_alone(dir: &Path, pattern: &str) -> Vec<PathBuf> {
    let pat = slashed(pattern);
    let mut walk = Walk {
        saves: true,
        ..Walk::default()
    };
    walk.of(dir, &pat);
    let mut out = walk.skipped;
    out.retain(|at| {
        let name = at.file_name().unwrap_or_default().to_string_lossy();
        let tools = name == "target" || name.starts_with('.');
        let Ok(rel) = at.strip_prefix(dir) else {
            return false;
        };
        if tools || !at.join(MARK).exists() {
            return false;
        }
        let rel = rel.to_string_lossy();
        let rel = rel.replace(std::path::MAIN_SEPARATOR, "/");
        let mut inside = Walk::default();
        inside.folder(at, rel.as_bytes(), &pat, true);
        !inside.files.is_empty()
    });
    out
}

/// What [`files`] finds, with where each file is.
fn found(dir: &Path, patterns: &[String]) -> BTreeMap<Vec<u8>, PathBuf> {
    let mut walk = Walk::default();
    for pat in patterns {
        walk.of(dir, &slashed(pat));
    }
    walk.files
}

/// A pattern as it is matched. Go's `filepath.ToSlash`: a backslash is turned only where it is the separator; elsewhere
/// it escapes the next character.
pub(crate) fn slashed(pat: &str) -> String {
    let pat = if std::path::MAIN_SEPARATOR == '\\' {
        pat.replace('\\', "/")
    } else {
        pat.to_owned()
    };
    pat.strip_prefix("./").unwrap_or(&pat).to_owned()
}

/// Where a pattern's walk starts, for its [`root`]. Go's `filepath.Join`: a pattern is always under the folder, a leading
/// `/` included, and on Windows a drive letter too (`C:/x` is a name under the folder, not another drive): appended,
/// never joined, since a joined absolute path would replace the folder.
pub(crate) fn start(dir: &Path, base: &str) -> PathBuf {
    under(dir, base.trim_start_matches('/'))
}

/// `rel` (slash-separated) under `dir`, whatever it looks like.
fn under(dir: &Path, rel: &str) -> PathBuf {
    if rel.is_empty() {
        return dir.to_path_buf();
    }
    let mut s = dir.as_os_str().to_owned();
    s.push(std::path::MAIN_SEPARATOR_STR);
    s.push(rel);
    PathBuf::from(s)
}

/// A walk over what patterns can match.
#[derive(Debug, Default)]
pub(crate) struct Walk {
    /// It is for files that somebody saves: what tools fill is left alone ([`MADE`], [`MARK`]), and the folders are
    /// noted. A hash of inputs reads those too, as it always did: with other files it would be another hash, and every
    /// task that was done would run again.
    pub(crate) saves: bool,
    /// The files that match, keyed by the relative path's bytes (a name that is not UTF-8 is kept as Go keeps it; it is
    /// matched as text with its invalid bytes replaced), with where each is.
    pub(crate) files: BTreeMap<Vec<u8>, PathBuf>,
    /// Those of them that are links.
    pub(crate) links: Vec<PathBuf>,
    /// Every folder that was looked into.
    pub(crate) folders: Vec<PathBuf>,
    /// Every folder that was left alone.
    pub(crate) skipped: Vec<PathBuf>,
}

impl Walk {
    /// Takes in what `pat` ([`slashed`]) matches under `dir`.
    pub(crate) fn of(&mut self, dir: &Path, pat: &str) {
        let base = root(pat);
        let start = start(dir, &base);
        let Ok(meta) = std::fs::metadata(&start) else {
            return; // nothing there yet: nothing matches
        };
        // Go's `WalkDir` does not walk into a root that is a link: it is matched as itself.
        let link = std::fs::symlink_metadata(&start).is_ok_and(|m| m.file_type().is_symlink());
        if !meta.is_dir() || link {
            if matches(pat, &base) {
                self.matched(base.into_bytes(), start, link);
            }
            return;
        }
        self.folder(&start, base.as_bytes(), pat, true);
    }

    fn matched(&mut self, rel: Vec<u8>, at: PathBuf, link: bool) {
        if link && self.saves {
            self.links.push(at.clone());
        }
        self.files.insert(rel, at);
    }

    /// Takes in the folder `at`. One the pattern starts at is named by it.
    fn folder(&mut self, at: &Path, rel: &[u8], pat: &str, named: bool) {
        let Ok(entries) = std::fs::read_dir(at) else {
            return;
        };
        let entries: Vec<std::fs::DirEntry> = entries.flatten().collect();
        if self.saves {
            if !named && entries.iter().any(|e| e.file_name() == MARK) {
                self.skipped.push(at.to_path_buf());
                return;
            }
            self.folders.push(at.to_path_buf());
        }
        for e in entries {
            let os = e.file_name();
            let name = os.to_string_lossy();
            let mut child = rel.to_vec();
            if !rel.is_empty() {
                child.push(b'/');
            }
            child.extend_from_slice(os.as_encoded_bytes());
            let kind = e.file_type().ok();
            if kind.is_some_and(|t| t.is_dir()) {
                let named = pat.contains(name.as_ref());
                if named || !self.leaves(&name) {
                    self.folder(&e.path(), &child, pat, named);
                } else if self.saves {
                    self.skipped.push(e.path());
                }
            } else if matches(pat, &String::from_utf8_lossy(&child)) {
                self.matched(child, e.path(), kind.is_some_and(|t| t.is_symlink()));
            }
        }
    }

    /// Whether a folder of this name is left alone by a pattern that does not name it.
    fn leaves(&self, name: &str) -> bool {
        SKIPPED.contains(&name) || self.saves && MADE.contains(&name)
    }
}

/// A digest of the paths and contents of the files the patterns match, and how many there are; Go's: sha256 over each
/// file's path, a zero byte and its content's sha256, in path order. No match is a valid, stable hash.
pub fn hash(dir: &Path, patterns: &[String]) -> (String, usize) {
    hash_unless(dir, patterns, &std::sync::atomic::AtomicBool::new(false)).unwrap_or_default()
}

/// [`hash`], given up (`None`) as soon as `abandon` is set: a task stopped while it decides does not leave a thread
/// reading a large input to the end, holding one of the daemon's few blocking threads and its shutdown.
pub fn hash_unless(
    dir: &Path,
    patterns: &[String],
    abandon: &std::sync::atomic::AtomicBool,
) -> Option<(String, usize)> {
    let files = found(dir, patterns);
    let mut h = Sha256::new();
    for (rel, path) in &files {
        // Streamed, as Go's `io.Copy`: a large input costs a buffer, not its size.
        let digest = match file_digest(path, abandon) {
            Part::Abandoned => return None,
            Part::Gone => continue, // gone between the walk and the read, or not a regular file
            Part::Of(d) => d,
        };
        h.update(rel);
        h.update([0]);
        h.update(digest);
    }
    Some((hex::encode(h.finalize()), files.len()))
}

/// One input's part of the hash.
enum Part {
    Of(Vec<u8>),
    Gone,
    Abandoned,
}

fn file_digest(path: &Path, abandon: &std::sync::atomic::AtomicBool) -> Part {
    use std::io::Read;
    use std::sync::atomic::Ordering;
    // Only a regular file is read, checked before the open: opening a FIFO for reading is itself what waits, for a
    // writer that may never come (Go's hash hung there, and with it the task's stop and the daemon's exit), and a
    // device may never end. Anything else is skipped as an unreadable file is (a folder always was: its read fails).
    match std::fs::metadata(path) {
        Err(_) => return Part::Gone,
        Ok(m) if !m.is_file() => return Part::Gone,
        Ok(_) => {}
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return Part::Gone;
    };
    let mut fh = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if abandon.load(Ordering::Relaxed) {
            return Part::Abandoned;
        }
        match f.read(&mut buf) {
            Ok(0) => return Part::Of(fh.finalize().to_vec()),
            Ok(n) => fh.update(buf.get(..n).unwrap_or_default()),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Part::Gone,
        }
    }
}

#[cfg(test)]
#[path = "inputs_tests.rs"]
mod tests;
