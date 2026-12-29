//! Session-only access to the production daemon socket.
//!
//! Mode 0660 keeps other accounts out. `lockind` cannot change the socket
//! group because its capability set has no `CAP_CHOWN`, so the session user
//! is granted read and write with a POSIX ACL instead. Connecting is still
//! not enough: the daemon checks the caller uid and binary after accept.

#![allow(unsafe_code)]

use std::ffi::{CString, c_char, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const ACL_USER_OBJ: u16 = 0x01;
const ACL_USER: u16 = 0x02;
const ACL_GROUP_OBJ: u16 = 0x04;
const ACL_MASK: u16 = 0x10;
const ACL_OTHER: u16 = 0x20;
const ACL_UNDEFINED_ID: u32 = u32::MAX;
const ACL_RW: u16 = 0o6;
const ACL_VERSION: u32 = 2;
const XATTR_NAME: &[u8] = b"system.posix_acl_access\0";

unsafe extern "C" {
    fn lsetxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_void,
        size: usize,
        flags: i32,
    ) -> i32;
}

#[cfg(test)]
unsafe extern "C" {
    fn lgetxattr(
        path: *const c_char,
        name: *const c_char,
        value: *mut c_void,
        size: usize,
    ) -> isize;
}

/// Builds the access ACL that lets only root and `uid` open the socket.
#[must_use]
pub fn session_access_acl(uid: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity(4 + 5 * 8);
    buf.extend_from_slice(&ACL_VERSION.to_le_bytes());
    push_entry(&mut buf, ACL_USER_OBJ, ACL_RW, ACL_UNDEFINED_ID);
    push_entry(&mut buf, ACL_USER, ACL_RW, uid);
    push_entry(&mut buf, ACL_GROUP_OBJ, ACL_RW, ACL_UNDEFINED_ID);
    push_entry(&mut buf, ACL_MASK, ACL_RW, ACL_UNDEFINED_ID);
    push_entry(&mut buf, ACL_OTHER, 0, ACL_UNDEFINED_ID);
    buf
}

/// Grants `uid` read and write on `path` without changing the owner or group.
///
/// # Errors
/// Returns an IO error if the path cannot be encoded or the ACL cannot be stored.
pub fn grant_session_user(path: &Path, uid: u32) -> io::Result<()> {
    if uid == 0 {
        return Ok(());
    }
    let c_path = c_path(path)?;
    let acl = session_access_acl(uid);
    // SAFETY: `c_path` and `XATTR_NAME` are NUL-terminated, and `acl` stays
    // alive for the duration of the call.
    let rc = unsafe {
        lsetxattr(
            c_path.as_ptr(),
            XATTR_NAME.as_ptr().cast(),
            acl.as_ptr().cast(),
            acl.len(),
            0,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn c_path(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "socket path contains an interior NUL",
        )
    })
}

fn push_entry(buf: &mut Vec<u8>, tag: u16, perm: u16, id: u32) {
    buf.extend_from_slice(&tag.to_le_bytes());
    buf.extend_from_slice(&perm.to_le_bytes());
    buf.extend_from_slice(&id.to_le_bytes());
}

#[cfg(test)]
fn read_acl(path: &Path) -> io::Result<Vec<u8>> {
    let c_path = c_path(path)?;
    // SAFETY: `c_path` and `XATTR_NAME` are NUL-terminated. A null buffer asks
    // for the attribute length.
    let needed = unsafe {
        lgetxattr(
            c_path.as_ptr(),
            XATTR_NAME.as_ptr().cast(),
            std::ptr::null_mut(),
            0,
        )
    };
    if needed < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0_u8; usize::try_from(needed).unwrap_or(0)];
    // SAFETY: `buf` is writable for `buf.len()` bytes.
    let got = unsafe {
        lgetxattr(
            c_path.as_ptr(),
            XATTR_NAME.as_ptr().cast(),
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    if got < 0 {
        return Err(io::Error::last_os_error());
    }
    buf.truncate(usize::try_from(got).unwrap_or(0));
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::{grant_session_user, read_acl, session_access_acl};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::os::unix::net::UnixListener;

    #[test]
    fn session_acl_names_only_that_user_and_closes_other() {
        let acl = session_access_acl(1000);
        assert_eq!(&acl[..4], &2_u32.to_le_bytes());
        assert!(acl.windows(4).any(|chunk| chunk == 1000_u32.to_le_bytes()));
        assert!(!acl.windows(4).any(|chunk| chunk == 1001_u32.to_le_bytes()));
        let other_perm = u16::from_le_bytes([acl[acl.len() - 6], acl[acl.len() - 5]]);
        assert_eq!(other_perm, 0);
    }

    #[test]
    fn grant_on_a_root_style_socket_keeps_other_closed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("lockind.sock");
        let _listener = UnixListener::bind(&path).expect("bind");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o660)).expect("chmod");
        let self_uid = std::fs::metadata("/proc/self").expect("self").uid();
        // Root already owns the socket, so grant_session_user writes no ACL for uid 0.
        // The cloud builder runs this test as root; grant a normal session user instead.
        let uid = if self_uid == 0 { 1000 } else { self_uid };
        grant_session_user(&path, uid).expect("grant");
        let mode = std::fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode & 0o007, 0, "other must stay closed, mode={mode:o}");
        assert_eq!(read_acl(&path).expect("acl"), session_access_acl(uid));
    }
}
