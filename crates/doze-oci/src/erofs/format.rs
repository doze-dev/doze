//! EROFS on disk: the superblock, the inode, extended attributes and directory blocks, as bytes.
//!
//! Only the uncompressed subset is written: 4 KiB blocks, extended (64-byte) inodes, data either in whole blocks
//! (`FLAT_PLAIN`) or in whole blocks with the last part kept next to the inode (`FLAT_INLINE`), and inline extended
//! attributes. Field layouts follow the kernel's `fs/erofs/erofs_fs.h`.

pub(super) const BLOCK: u64 = 4096;
pub(super) const BLOCK_BITS: u8 = 12;
/// An inode slot: inodes start on multiples of this, and an inode's number is its offset in slots.
pub(super) const SLOT: u64 = 32;
pub(super) const INODE: u64 = 64;
pub(super) const SUPER_OFFSET: u64 = 1024;
pub(super) const NO_BLOCK: u32 = u32::MAX;

const MAGIC: u32 = 0xE0F5_E1E2;
/// The extended inode's time is the file's modification time.
const COMPAT_MTIME: u32 = 2;

pub(super) const LAYOUT_PLAIN: u16 = 0;
pub(super) const LAYOUT_INLINE: u16 = 2;

pub(super) const S_IFIFO: u32 = 0o010_000;
pub(super) const S_IFCHR: u32 = 0o020_000;
pub(super) const S_IFDIR: u32 = 0o040_000;
pub(super) const S_IFBLK: u32 = 0o060_000;
pub(super) const S_IFREG: u32 = 0o100_000;
pub(super) const S_IFLNK: u32 = 0o120_000;

/// The file type a directory entry carries, from the inode's mode.
pub(super) fn dirent_type(mode: u32) -> u8 {
    match mode & 0o170_000 {
        S_IFREG => 1,
        S_IFDIR => 2,
        S_IFCHR => 3,
        S_IFBLK => 4,
        S_IFIFO => 5,
        S_IFLNK => 7,
        _ => 0,
    }
}

/// A device number as Linux packs it into 32 bits.
pub(super) fn rdev(major: u32, minor: u32) -> u32 {
    (minor & 0xff) | ((major & 0xfff) << 8) | ((minor & !0xff) << 12)
}

#[derive(Debug)]
pub(super) struct Super {
    pub root_nid: u16,
    pub inodes: u64,
    pub blocks: u32,
    pub meta_block: u32,
    pub build_time: u64,
}

pub(super) fn superblock(s: &Super) -> Vec<u8> {
    let mut b = Vec::with_capacity(128);
    b.extend_from_slice(&MAGIC.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // checksum: not used (feature bit off)
    b.extend_from_slice(&COMPAT_MTIME.to_le_bytes());
    b.push(BLOCK_BITS);
    b.push(0); // extra superblock slots
    b.extend_from_slice(&s.root_nid.to_le_bytes());
    b.extend_from_slice(&s.inodes.to_le_bytes());
    b.extend_from_slice(&s.build_time.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // build time, nanoseconds
    b.extend_from_slice(&s.blocks.to_le_bytes());
    b.extend_from_slice(&s.meta_block.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // shared xattr area: none
    b.extend_from_slice(&[0; 16]); // uuid: zero, so the same layer always gives the same image
    b.extend_from_slice(&[0; 16]); // volume name
    b.extend_from_slice(&0u32.to_le_bytes()); // incompatible features: none
    b.resize(128, 0);
    b
}

#[derive(Debug)]
pub(super) struct Inode {
    pub layout: u16,
    pub xattr_count: u16,
    /// Type and permission bits.
    pub mode: u32,
    pub size: u64,
    /// The first data block, or a device number.
    pub union: u32,
    pub ino: u32,
    pub uid: u32,
    pub gid: u32,
    pub mtime: u64,
    pub nlink: u32,
}

pub(super) fn inode(i: &Inode) -> Vec<u8> {
    let mut b = Vec::with_capacity(64);
    b.extend_from_slice(&(i.layout << 1 | 1).to_le_bytes()); // bit 0: the extended form
    b.extend_from_slice(&i.xattr_count.to_le_bytes());
    b.extend_from_slice(&(i.mode as u16).to_le_bytes());
    b.extend_from_slice(&0u16.to_le_bytes());
    b.extend_from_slice(&i.size.to_le_bytes());
    b.extend_from_slice(&i.union.to_le_bytes());
    b.extend_from_slice(&i.ino.to_le_bytes());
    b.extend_from_slice(&i.uid.to_le_bytes());
    b.extend_from_slice(&i.gid.to_le_bytes());
    b.extend_from_slice(&i.mtime.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // mtime, nanoseconds
    b.extend_from_slice(&i.nlink.to_le_bytes());
    b.resize(64, 0);
    b
}

/// An extended attribute with its name split the way EROFS stores it: a prefix number and the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Xattr {
    pub prefix: u8,
    pub name: Vec<u8>,
    pub value: Vec<u8>,
}

impl Xattr {
    /// Splits a full name (`security.capability`). `None` for a namespace EROFS has no number for, a name longer
    /// than 255 bytes or a value longer than 65535.
    pub(super) fn new(full: &[u8], value: &[u8]) -> Option<Self> {
        let prefixes: [(&[u8], u8); 3] = [(b"user.", 1), (b"trusted.", 4), (b"security.", 6)];
        let split = match full {
            b"system.posix_acl_access" => Some((2, &[][..])),
            b"system.posix_acl_default" => Some((3, &[][..])),
            _ => prefixes
                .iter()
                .find_map(|(p, n)| full.strip_prefix(*p).map(|rest| (*n, rest))),
        };
        let (prefix, name) = split?;
        let fits = name.len() <= 255 && value.len() <= usize::from(u16::MAX);
        fits.then(|| Self {
            prefix,
            name: name.to_vec(),
            value: value.to_vec(),
        })
    }

    fn len(&self) -> usize {
        (4 + self.name.len() + self.value.len()).next_multiple_of(4)
    }
}

/// The bytes of extended attributes that follow an inode: a 12-byte header, then each entry padded to 4 bytes.
/// Empty if there are none.
pub(super) fn xattr_body(xattrs: &[Xattr]) -> Vec<u8> {
    if xattrs.is_empty() {
        return Vec::new();
    }
    let mut b = vec![0u8; 12];
    for x in xattrs {
        let start = b.len();
        b.push(x.name.len() as u8);
        b.push(x.prefix);
        b.extend_from_slice(&(x.value.len() as u16).to_le_bytes());
        b.extend_from_slice(&x.name);
        b.extend_from_slice(&x.value);
        b.resize(start + x.len(), 0);
    }
    b
}

/// The size of [`xattr_body`] without building it.
pub(super) fn xattr_len(xattrs: &[Xattr]) -> u64 {
    if xattrs.is_empty() {
        0
    } else {
        12 + xattrs.iter().map(|x| x.len() as u64).sum::<u64>()
    }
}

/// The inode's count field for a body of `len` bytes.
pub(super) fn xattr_count(len: u64) -> Option<u16> {
    if len == 0 {
        Some(0)
    } else {
        u16::try_from((len - 12) / 4 + 1).ok()
    }
}

/// One directory entry to serialise.
#[derive(Debug)]
pub(super) struct Dirent<'a> {
    pub name: &'a [u8],
    pub nid: u64,
    pub kind: u8,
}

/// How many bytes a block holding `entries` uses.
pub(super) fn dirents_len<'a>(names: impl Iterator<Item = &'a [u8]>) -> u64 {
    names.map(|n| 12 + n.len() as u64).sum()
}

/// One directory block: the entries (already sorted by name), then their names. Not padded.
pub(super) fn dir_block(entries: &[Dirent<'_>]) -> Vec<u8> {
    let mut b = Vec::with_capacity(BLOCK as usize);
    let mut name_at = entries.len() * 12;
    for e in entries {
        b.extend_from_slice(&e.nid.to_le_bytes());
        b.extend_from_slice(&(name_at as u16).to_le_bytes());
        b.push(e.kind);
        b.push(0);
        name_at += e.name.len();
    }
    for e in entries {
        b.extend_from_slice(e.name);
    }
    b
}
