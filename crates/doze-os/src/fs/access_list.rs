//! Windows: who owns a file and who may do what with it, so that a new file can be given the same.
// Win32 calls: each unsafe block below does one thing and carries its SAFETY reason.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle as _;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    GetSecurityInfo, SE_FILE_OBJECT, SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    ACL, ACL_SIZE_INFORMATION, AclSizeInformation, DACL_SECURITY_INFORMATION, EqualSid,
    GetAclInformation, GetSecurityDescriptorControl, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
    UNPROTECTED_DACL_SECURITY_INFORMATION,
};

/// The owner and the list of a file as they were when it was asked.
pub(super) struct Access {
    /// What the other two point into.
    all: PSECURITY_DESCRIPTOR,
    owner: PSID,
    /// Null: the file has no list, and everybody may do everything.
    list: *mut ACL,
}

impl Drop for Access {
    fn drop(&mut self) {
        // SAFETY: it came from GetSecurityInfo, which says to free it so, and is freed exactly once.
        unsafe { LocalFree(self.all) };
    }
}

impl Access {
    pub(super) fn of(file: &File) -> io::Result<Access> {
        let mut it = Access {
            all: std::ptr::null_mut(),
            owner: std::ptr::null_mut(),
            list: std::ptr::null_mut(),
        };
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        let none = std::ptr::null_mut();
        // SAFETY: the handle is open for as long as the borrow, every out-pointer is to a field of `it`, and the two that are
        // null are not asked for.
        let r = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                what,
                &mut it.owner,
                none,
                &mut it.list,
                std::ptr::null_mut(),
                &mut it.all,
            )
        };
        said(r).map(|()| it)
    }

    pub(super) fn same_owner(&self, other: &Access) -> bool {
        if self.owner.is_null() || other.owner.is_null() {
            return false;
        }
        // SAFETY: both are valid SIDs inside the two descriptors, which live as long as the borrows.
        unsafe { EqualSid(self.owner, other.owner) != 0 }
    }

    /// Gives `file` this list. What the folder hands down is the folder's again, where this one took it from a folder.
    pub(super) fn give(&self, file: &File) -> io::Result<()> {
        let how = match self.is_closed_to_the_folder()? {
            true => PROTECTED_DACL_SECURITY_INFORMATION,
            false => UNPROTECTED_DACL_SECURITY_INFORMATION,
        };
        let none = std::ptr::null_mut();
        // SAFETY: the handle is open for as long as the borrow and the list valid for as long as `self`; owner, group and
        // SACL are left as they are (null).
        let r = unsafe {
            SetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | how,
                none,
                none,
                self.list,
                std::ptr::null(),
            )
        };
        said(r)
    }

    /// Whether both let the same people do the same.
    pub(super) fn same_list(&self, other: &Access) -> io::Result<bool> {
        let closed = self.is_closed_to_the_folder()? == other.is_closed_to_the_folder()?;
        Ok(closed && self.entries()? == other.entries()?)
    }

    /// Whether the list takes nothing from that of the folder ("inheritance disabled").
    pub(super) fn is_closed_to_the_folder(&self) -> io::Result<bool> {
        let (mut control, mut revision) = (0u16, 0u32);
        // SAFETY: the descriptor is valid for as long as `self`, and both out-pointers are to writable integers.
        let ok = unsafe { GetSecurityDescriptorControl(self.all, &mut control, &mut revision) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(control & SE_DACL_PROTECTED != 0)
    }

    /// The entries of the list as they lie in it; `None`: it has no list.
    fn entries(&self) -> io::Result<Option<Vec<u8>>> {
        if self.list.is_null() {
            return Ok(None);
        }
        let mut size = ACL_SIZE_INFORMATION::default();
        let room = size_of::<ACL_SIZE_INFORMATION>() as u32;
        let to = (&raw mut size).cast::<c_void>();
        // SAFETY: the list is valid for as long as `self`, and `to` is writable for `room` bytes of the type asked for.
        if unsafe { GetAclInformation(self.list, to, room, AclSizeInformation) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the system says that this many bytes of the list are in use, from its first one.
        let all = unsafe {
            std::slice::from_raw_parts(self.list.cast::<u8>(), size.AclBytesInUse as usize)
        };
        // Its head says how much room it has, too, which is no matter.
        Ok(Some(
            all.get(size_of::<ACL>()..).unwrap_or_default().to_vec(),
        ))
    }
}

/// What these calls give back: the error itself.
fn said(r: u32) -> io::Result<()> {
    match r {
        0 => Ok(()),
        e => Err(io::Error::from_raw_os_error(e as i32)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::{replace, windows};
    use super::*;
    use std::path::Path;

    fn access(file: &Path) -> Access {
        Access::of(&File::open(file).unwrap()).unwrap()
    }

    /// Writes `file` anew, and says whether a new one took its name.
    fn replaced(file: &Path) -> bool {
        let (was, id) = (access(file), windows::file_id(file).unwrap());
        replace(file, b"old", b"new").unwrap();
        assert_eq!(std::fs::read(file).unwrap(), b"new");
        let is = access(file);
        assert!(was.same_list(&is).unwrap(), "another list");
        assert!(was.same_owner(&is), "another owner");
        let beside = std::fs::read_dir(file.parent().unwrap()).unwrap();
        assert!(!beside.into_iter().any(|e| {
            let name = e.unwrap().file_name();
            name.to_string_lossy().contains(".doze-")
        }));
        windows::file_id(file).unwrap() != id
    }

    /// A person took the folder's list away from it, so that nobody else reads it.
    #[test]
    fn a_file_that_was_closed_stays_closed() {
        let t = tempfile::tempdir().unwrap();
        let (file, open) = (t.path().join("doze.hcl"), t.path().join("open.hcl"));
        std::fs::write(&file, "old").unwrap();
        std::fs::write(&open, "").unwrap();
        windows::make_private(&file).unwrap();
        assert!(!access(&file).same_list(&access(&open)).unwrap());
        assert!(replaced(&file), "its list can be carried over");
        assert!(access(&file).is_closed_to_the_folder().unwrap());
    }

    #[test]
    fn a_file_with_the_list_of_its_folder_keeps_that() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("doze.hcl");
        std::fs::write(&file, "old").unwrap();
        assert!(replaced(&file));
        assert!(!access(&file).is_closed_to_the_folder().unwrap());
    }

    /// Everybody (S-1-1-0) may read it, beside what the folder says. By a new file or in place: the list is the same.
    #[test]
    fn an_entry_of_its_own_stays() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("doze.hcl");
        std::fs::write(&file, "old").unwrap();
        let before = access(&file);
        let out = std::process::Command::new("icacls")
            .arg(&file)
            .args(["/grant", "*S-1-1-0:(R)"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(!access(&file).same_list(&before).unwrap());
        replaced(&file);
    }

    #[test]
    fn a_file_with_two_names_keeps_both() {
        let t = tempfile::tempdir().unwrap();
        let (file, other) = (t.path().join("doze.hcl"), t.path().join("other.hcl"));
        std::fs::write(&file, "old").unwrap();
        std::fs::hard_link(&file, &other).unwrap();
        assert!(!replaced(&file));
        assert_eq!(std::fs::read(&other).unwrap(), b"new");
    }
}
