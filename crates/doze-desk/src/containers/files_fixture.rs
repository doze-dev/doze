//! The boards' container files: a small tree every fixed container shows in its Files tab (shots and tests).

use doze_containers_client::control::{DirEntry, DirListing, EntryKind, FileChunk};
use doze_containers_client::{ErrorCode, Fault};

/// When the boards' files were last changed: 2026-10-11 14:03 UTC, seconds.
const AT: i64 = 1_791_727_380;

/// (path, kind, size, minutes before [`AT`], link target)
const TREE: &[(&str, EntryKind, u64, i64, &str)] = &[
    ("/app", EntryKind::Dir, 4096, 30, ""),
    ("/bin", EntryKind::Link, 7, 90_000, "usr/bin"),
    ("/etc", EntryKind::Dir, 4096, 40, ""),
    ("/tmp", EntryKind::Dir, 4096, 2, ""),
    ("/usr", EntryKind::Dir, 4096, 90_000, ""),
    ("/var", EntryKind::Dir, 4096, 90_000, ""),
    ("/app/node_modules", EntryKind::Dir, 4096, 30, ""),
    ("/app/public", EntryKind::Dir, 4096, 30, ""),
    ("/app/data.db", EntryKind::File, 48_234_496, 1, ""),
    ("/app/logo.png", EntryKind::File, 18_342, 30, ""),
    ("/app/package.json", EntryKind::File, 612, 30, ""),
    ("/app/server.js", EntryKind::File, 1_342, 30, ""),
    ("/etc/nginx", EntryKind::Dir, 4096, 40, ""),
    ("/etc/hostname", EntryKind::File, 13, 3, ""),
    ("/etc/hosts", EntryKind::File, 174, 3, ""),
    (
        "/etc/os-release",
        EntryKind::Link,
        21,
        90_000,
        "../usr/lib/os-release",
    ),
    ("/etc/passwd", EntryKind::File, 1_172, 90_000, ""),
    ("/etc/resolv.conf", EntryKind::File, 38, 3, ""),
];

const SERVER_JS: &str = "import http from \"node:http\";\nimport { open } from \"./db.js\";\n\nconst port = Number(process.env.PORT ?? 3000);\nconst db = await open(process.env.DATABASE_URL);\n\nhttp\n  .createServer(async (req, res) => {\n    if (req.url === \"/health\") {\n      res.end(\"ok\");\n      return;\n    }\n    const posts = await db.query(\"select id, title from posts order by id desc limit 20\");\n    res.setHeader(\"content-type\", \"application/json\");\n    res.end(JSON.stringify(posts.rows));\n  })\n  .listen(port, () => console.log(`listening on :${port}`));\n";

const HOSTS: &str = "127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\nfe00::0\tip6-localnet\nff00::0\tip6-mcastprefix\n10.208.0.4\tblog-api-1\n";

fn entry(name: &str, (kind, size, minutes, link): (EntryKind, u64, i64, &str)) -> DirEntry {
    DirEntry {
        name: name.to_owned(),
        kind,
        size,
        mode: if kind == EntryKind::Dir {
            0o040_755
        } else {
            0o100_644
        },
        mtime_secs: AT - minutes * 60,
        link: (!link.is_empty()).then(|| link.to_owned()),
        leads_to: (kind == EntryKind::Link).then_some(if link.contains("bin") {
            EntryKind::Dir
        } else {
            EntryKind::File
        }),
    }
}

/// The folder `path` of the boards' tree.
///
/// # Errors
/// `not-found` for a folder the tree does not have.
pub fn listing(path: &str) -> Result<DirListing, Fault> {
    let path = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    let under = if path == "/" {
        "/".to_owned()
    } else {
        format!("{path}/")
    };
    let known = path == "/" || TREE.iter().any(|t| t.0 == path && t.1 == EntryKind::Dir);
    if !known {
        return Err(Fault::new(
            ErrorCode::NotFound,
            format!("Could not find the file {path}"),
        ));
    }
    let mut entries: Vec<DirEntry> = TREE
        .iter()
        .filter_map(|(p, k, s, m, l)| {
            let name = p.strip_prefix(&under)?;
            (!name.contains('/')).then(|| entry(name, (*k, *s, *m, l)))
        })
        .collect();
    doze_containers_client::control::sort_entries(&mut entries);
    let total = u32::try_from(entries.len()).unwrap_or(u32::MAX);
    Ok(DirListing {
        path: path.to_owned(),
        entries,
        total,
    })
}

/// The first `length` bytes of the file `path` of the boards' tree.
///
/// # Errors
/// `not-found` for a file the tree does not have.
pub fn read(path: &str, offset: u64, length: u32) -> Result<FileChunk, Fault> {
    let (_, _, size, minutes, _) = TREE
        .iter()
        .find(|t| t.0 == path && t.1 != EntryKind::Dir)
        .ok_or_else(|| {
            Fault::new(
                ErrorCode::NotFound,
                format!("Could not find the file {path}"),
            )
        })?;
    let whole: Vec<u8> = match path {
        "/app/server.js" => SERVER_JS.as_bytes().to_vec(),
        "/etc/hosts" => HOSTS.as_bytes().to_vec(),
        "/etc/hostname" => b"blog-api-1\n".to_vec(),
        "/app/logo.png" => [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &[0; 64]].concat(),
        _ => b"{}\n".repeat(usize::try_from(*size).unwrap_or(0).min(4096) / 3),
    };
    let from = usize::try_from(offset)
        .unwrap_or(usize::MAX)
        .min(whole.len());
    let to = from.saturating_add(length as usize).min(whole.len());
    Ok(FileChunk {
        path: path.to_owned(),
        size: if path == "/app/data.db" {
            *size
        } else {
            whole.len() as u64
        },
        mtime_secs: AT - minutes * 60,
        mtime_nanos: 0,
        offset,
        bytes: whole.get(from..to).unwrap_or_default().to_vec(),
    })
}
