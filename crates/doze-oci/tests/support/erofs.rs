//! A reader of EROFS images, written apart from the writer and strict about what the kernel's reader needs: entries
//! sorted, inline data inside one block, inodes on slots.

use std::collections::BTreeMap;

const BLOCK: usize = 4096;

pub struct Image(pub Vec<u8>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ino {
    pub nid: u64,
    pub mode: u32,
    pub size: u64,
    pub union: u32,
    pub ino: u32,
    pub uid: u32,
    pub gid: u32,
    pub mtime: u64,
    pub nlink: u32,
    pub layout: u16,
    /// Prefix number, name, value.
    pub xattrs: Vec<(u8, Vec<u8>, Vec<u8>)>,
    /// Where the inline data starts.
    data_pos: usize,
}

impl Ino {
    pub fn is_dir(&self) -> bool {
        self.mode & 0o170_000 == 0o040_000
    }

    pub fn perm(&self) -> u32 {
        self.mode & 0o7777
    }

    pub fn file_type(&self) -> u32 {
        self.mode & 0o170_000
    }

    pub fn xattr(&self, prefix: u8, name: &[u8]) -> Option<&[u8]> {
        self.xattrs
            .iter()
            .find(|(p, n, _)| *p == prefix && n == name)
            .map(|(_, _, v)| &v[..])
    }
}

fn le16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn le64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

impl Image {
    fn sb(&self) -> &[u8] {
        &self.0[1024..1152]
    }

    pub fn check_superblock(&self) {
        assert_eq!(le32(self.sb(), 0), 0xE0F5_E1E2, "magic");
        assert_eq!(self.sb()[12], 12, "block size bits");
        assert_eq!(self.0.len() % BLOCK, 0, "a whole number of blocks");
        assert_eq!(
            self.blocks() as usize * BLOCK,
            self.0.len(),
            "the block count is the file's size"
        );
        assert_eq!(le32(self.sb(), 80), 0, "no incompatible features");
    }

    pub fn root_nid(&self) -> u64 {
        u64::from(le16(self.sb(), 14))
    }

    pub fn inodes(&self) -> u64 {
        le64(self.sb(), 16)
    }

    pub fn blocks(&self) -> u32 {
        le32(self.sb(), 36)
    }

    fn meta(&self) -> usize {
        le32(self.sb(), 40) as usize * BLOCK
    }

    pub fn inode(&self, nid: u64) -> Ino {
        let at = self.meta() + nid as usize * 32;
        let b = &self.0[at..at + 64];
        assert_eq!(at / BLOCK, (at + 63) / BLOCK, "inode {nid} crosses a block");
        let format = le16(b, 0);
        assert_eq!(format & 1, 1, "inode {nid} is not in the extended form");
        let xattr_count = le16(b, 2) as usize;
        let xattr_len = if xattr_count == 0 {
            0
        } else {
            12 + (xattr_count - 1) * 4
        };
        let mut xattrs = Vec::new();
        let (mut x, end) = (at + 64 + 12, at + 64 + xattr_len);
        while xattr_len > 0 && x < end {
            let (name_len, prefix, value_len) = (
                self.0[x] as usize,
                self.0[x + 1],
                le16(&self.0, x + 2) as usize,
            );
            let name = self.0[x + 4..x + 4 + name_len].to_vec();
            let value = self.0[x + 4 + name_len..x + 4 + name_len + value_len].to_vec();
            xattrs.push((prefix, name, value));
            x += (4 + name_len + value_len).next_multiple_of(4);
        }
        assert!(
            xattr_len == 0 || x == end,
            "inode {nid}: attributes do not fill their space"
        );
        Ino {
            nid,
            layout: format >> 1,
            mode: u32::from(le16(b, 4)),
            size: le64(b, 8),
            union: le32(b, 16),
            ino: le32(b, 20),
            uid: le32(b, 24),
            gid: le32(b, 28),
            mtime: le64(b, 32),
            nlink: le32(b, 44),
            xattrs,
            data_pos: at + 64 + xattr_len,
        }
    }

    /// The inode's data, a block at a time (the last one as long as what is left).
    fn chunks(&self, ino: &Ino) -> Vec<&[u8]> {
        let size = ino.size as usize;
        let (whole, rest) = (size / BLOCK, size % BLOCK);
        let start = ino.union as usize * BLOCK;
        let mut out: Vec<&[u8]> = (0..whole)
            .map(|i| &self.0[start + i * BLOCK..start + (i + 1) * BLOCK])
            .collect();
        if whole > 0 {
            assert!(
                start + whole * BLOCK <= self.meta(),
                "inode {}: data runs into the metadata",
                ino.nid
            );
        }
        match (rest, ino.layout) {
            (0, 0 | 2) => {}
            (_, 0) => out.push(&self.0[start + whole * BLOCK..start + whole * BLOCK + rest]),
            (_, 2) => {
                let at = ino.data_pos;
                assert_eq!(
                    at / BLOCK,
                    (at + rest - 1) / BLOCK,
                    "inode {}: inline data crosses a block",
                    ino.nid
                );
                out.push(&self.0[at..at + rest]);
            }
            (_, other) => panic!("inode {}: layout {other}", ino.nid),
        }
        out
    }

    pub fn data(&self, ino: &Ino) -> Vec<u8> {
        self.chunks(ino).concat()
    }

    /// Name, inode number, file type; in the order stored, which must be sorted.
    pub fn list(&self, dir: &Ino) -> Vec<(Vec<u8>, u64, u8)> {
        assert!(dir.is_dir());
        let mut out: Vec<(Vec<u8>, u64, u8)> = Vec::new();
        for chunk in self.chunks(dir) {
            let count = le16(chunk, 8) as usize / 12;
            assert!(count > 0, "an empty directory block");
            for i in 0..count {
                let e = &chunk[i * 12..i * 12 + 12];
                let from = le16(e, 8) as usize;
                let to = if i + 1 < count {
                    le16(chunk, (i + 1) * 12 + 8) as usize
                } else {
                    chunk.len()
                };
                let mut name = &chunk[from..to];
                if let Some(nul) = name.iter().position(|b| *b == 0) {
                    assert_eq!(
                        i + 1,
                        count,
                        "a NUL inside a name that is not the block's last"
                    );
                    name = &name[..nul];
                }
                assert!(!name.is_empty());
                out.push((name.to_vec(), le64(e, 0), e[10]));
            }
        }
        assert!(
            out.windows(2).all(|w| w[0].0 < w[1].0),
            "directory {} is not sorted",
            dir.nid
        );
        out
    }

    /// Every path in the image with its inode. Checks `.` and `..`, entry types, and link counts on the way.
    pub fn walk(&self) -> BTreeMap<String, Ino> {
        self.check_superblock();
        let mut out = BTreeMap::new();
        let mut names_of: BTreeMap<u64, u32> = BTreeMap::new();
        let root = self.inode(self.root_nid());
        let mut stack = vec![(String::new(), root.clone(), root.nid)];
        while let Some((path, dir, parent)) = stack.pop() {
            let mut subdirs = 0;
            for (name, nid, kind) in self.list(&dir) {
                match &name[..] {
                    b"." => assert_eq!(nid, dir.nid, "{path}/."),
                    b".." => assert_eq!(nid, parent, "{path}/.."),
                    _ => {
                        let child = self.inode(nid);
                        let expect = match child.file_type() {
                            0o100_000 => 1,
                            0o040_000 => 2,
                            0o020_000 => 3,
                            0o060_000 => 4,
                            0o010_000 => 5,
                            0o120_000 => 7,
                            other => panic!("mode {other:o}"),
                        };
                        assert_eq!(kind, expect, "{path}: entry type");
                        let full = format!(
                            "{path}{}{}",
                            if path.is_empty() { "" } else { "/" },
                            String::from_utf8_lossy(&name)
                        );
                        *names_of.entry(nid).or_default() += 1;
                        if child.is_dir() {
                            subdirs += 1;
                            stack.push((full.clone(), child.clone(), dir.nid));
                        }
                        out.insert(full, child);
                    }
                }
            }
            assert_eq!(dir.nlink, 2 + subdirs, "{path}: a directory's link count");
        }
        for ino in out.values().filter(|i| !i.is_dir()) {
            assert_eq!(
                ino.nlink, names_of[&ino.nid],
                "inode {}: link count",
                ino.nid
            );
        }
        let distinct: std::collections::BTreeSet<u64> = out.values().map(|i| i.nid).collect();
        assert_eq!(
            self.inodes(),
            distinct.len() as u64 + 1,
            "the superblock's inode count"
        );
        out.insert(String::new(), root);
        out
    }
}
