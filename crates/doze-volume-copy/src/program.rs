//! The program of the container that holds volumes open while they are copied (`mounted.rs`), and the image it is in. It
//! reads its input until that ends, has the kernel write what it holds to the disk, and is over: when whoever attached to
//! it goes, killed or not, it goes too. It is given to the engine whole, so nothing is downloaded, and it runs beside any
//! image, also one with no shell.
//!
//! ```text
//! sub sp, sp, #4096                 sub $4096, %rsp
//! 1: read(0, sp, 4096)              1: read(0, rsp, 4096)
//!    b.gt 1b                           jg 1b
//! sync()                            sync()
//! exit(0)                           exit(0)
//! ```

use serde_json::json;
use sha2::{Digest as _, Sha256};
use std::io;

/// What the image is called while `container`'s volumes are copied. Each has its own, for the one who removes it when it is
/// done is not to take it from another that is about to begin.
pub(crate) fn name_for(container: &str) -> String {
    let mut hash = hex::encode(Sha256::digest(container.as_bytes()));
    hash.truncate(12);
    format!("doze-copies-a-volume:{hash}")
}
/// Where the program is in it.
const PATH: &str = "hold";

const ARM64: &[u8] = &[
    0xff, 0x07, 0x40, 0xd1, 0x00, 0x00, 0x80, 0xd2, 0xe1, 0x03, 0x00, 0x91, 0x02, 0x00, 0x82, 0xd2,
    0xe8, 0x07, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x1f, 0x00, 0x00, 0xf1, 0x4c, 0xff, 0xff, 0x54,
    0x28, 0x0a, 0x80, 0xd2, 0x01, 0x00, 0x00, 0xd4, 0x00, 0x00, 0x80, 0xd2, 0xa8, 0x0b, 0x80, 0xd2,
    0x01, 0x00, 0x00, 0xd4,
];

const X86_64: &[u8] = &[
    0x48, 0x81, 0xec, 0x00, 0x10, 0x00, 0x00, 0x31, 0xc0, 0x31, 0xff, 0x48, 0x89, 0xe6, 0xba, 0x00,
    0x10, 0x00, 0x00, 0x0f, 0x05, 0x48, 0x85, 0xc0, 0x7f, 0xed, 0xb8, 0xa2, 0x00, 0x00, 0x00, 0x0f,
    0x05, 0xb8, 0x3c, 0x00, 0x00, 0x00, 0x31, 0xff, 0x0f, 0x05,
];

/// Where the file is in memory, and how much of it comes before the program.
const AT: u64 = 0x40_0000;
const HEADERS: u64 = 64 + 56;

/// A Linux program of `code` alone: an ELF header, one program header, the code.
fn elf(code: &[u8], machine: u16) -> Vec<u8> {
    let mut f = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let half = |f: &mut Vec<u8>, all: &[u16]| all.iter().for_each(|n| f.extend(n.to_le_bytes()));
    let word = |f: &mut Vec<u8>, all: &[u32]| all.iter().for_each(|n| f.extend(n.to_le_bytes()));
    let long = |f: &mut Vec<u8>, all: &[u64]| all.iter().for_each(|n| f.extend(n.to_le_bytes()));
    let size = HEADERS + code.len() as u64;
    // An executable of this machine; where it begins; its program header follows this one.
    half(&mut f, &[2, machine]);
    word(&mut f, &[1]);
    long(&mut f, &[AT + HEADERS, 64, 0]);
    word(&mut f, &[0]);
    half(&mut f, &[64, 56, 1, 0, 0, 0]);
    // All of it, readable and executable.
    word(&mut f, &[1, 5]);
    long(&mut f, &[0, AT, AT, size, size, 0x1000]);
    f.extend(code);
    f
}

/// The image as `docker load` takes it, for this machine's processor, which is also that of the engine's VM.
pub(crate) fn image(name: &str) -> io::Result<Vec<u8>> {
    let (code, machine, arch) = match cfg!(target_arch = "x86_64") {
        true => (X86_64, 62, "amd64"),
        false => (ARM64, 183, "arm64"),
    };
    let layer = tar_of(&[(PATH, 0o755, &elf(code, machine))])?;
    let id = format!("sha256:{}", hex::encode(Sha256::digest(&layer)));
    let config = json!({
        "architecture": arch,
        "os": "linux",
        "config": {"Entrypoint": [format!("/{PATH}")]},
        "rootfs": {"type": "layers", "diff_ids": [id]},
    });
    let index = json!([{"Config": "config.json", "RepoTags": [name], "Layers": ["layer.tar"]}]);
    tar_of(&[
        ("config.json", 0o644, config.to_string().as_bytes()),
        ("layer.tar", 0o644, &layer),
        ("manifest.json", 0o644, index.to_string().as_bytes()),
    ])
}

fn tar_of(files: &[(&str, u32, &[u8])]) -> io::Result<Vec<u8>> {
    let mut out = tar::Builder::new(Vec::new());
    for (name, mode, bytes) in files {
        let mut h = tar::Header::new_ustar();
        h.set_mode(*mode);
        h.set_size(bytes.len() as u64);
        out.append_data(&mut h, name, *bytes)?;
    }
    out.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_begins_where_its_header_says() {
        for (code, machine) in [(ARM64, 183), (X86_64, 62)] {
            let f = elf(code, machine);
            assert_eq!(f.len(), 120 + code.len());
            let entry = u64::from_le_bytes(f[24..32].try_into().unwrap());
            assert_eq!(&f[usize::try_from(entry - AT).unwrap()..], code);
            assert_eq!(f[96..104], (f.len() as u64).to_le_bytes());
        }
    }
}
