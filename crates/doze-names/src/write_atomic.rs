//! A file written beside its place and moved there, so a reader sees the old one or the new one.

use crate::Error;
use std::path::Path;
use std::time::SystemTime;

pub(crate) fn write_atomic(path: &Path, data: &[u8], private: bool) -> Result<(), Error> {
    doze_os::guard::real_home_write(path, "write a doze file");
    // The temporary name is this process's own, so two writers never rename each other's half-written copy.
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = path.with_extension(format!("tmp.{}.{nanos}", std::process::id()));
    if private {
        doze_os::fs::write_private(&tmp, data)?
    } else {
        std::fs::write(&tmp, data)?
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Error::Io(e)
    })
}
