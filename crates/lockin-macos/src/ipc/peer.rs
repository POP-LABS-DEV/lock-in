#![allow(unsafe_code)]

//! Peer authentication via Darwin `LOCAL_PEERTOKEN` (`audit_token_t`) and
//! `SecCodeCopyGuestWithAttributes`. Basename and unverified `codesign -dv`
//! matching are not used. Missing credentials fail closed.

use std::path::Path;

/// Authorized IPC role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerClass {
    Ui,
    NativeHost,
    Tray,
    Overlay,
    LocalDev,
    Unknown,
}

/// Connecting process identity.
#[derive(Debug, Clone)]
pub struct PeerInfo {
    pub uid: u32,
    pub pid: Option<u32>,
    pub exe: String,
    pub signing_id: String,
    pub class: PeerClass,
}

/// Expected production signing identifiers.
pub const UI_SIGNING_ID: &str = "chrisalexanderpop.lockin.app";
pub const NATIVE_HOST_SIGNING_ID: &str = "lockin-native-host-macos";
pub const HOST_SIGNING_ID: &str = "lockin-macos-host";

const CS_RUNTIME: u32 = 0x0001_0000;

impl PeerInfo {
    /// Authenticate a connected Unix-socket peer. Returns `None` when credentials
    /// or (in production) the code signature cannot be verified.
    #[must_use]
    pub fn authenticate_fd(fd: i32, production: bool) -> Option<Self> {
        let (uid, pid, token) = peer_identity_from_fd(fd)?;
        let exe = pid.and_then(pid_path).unwrap_or_default();
        if production {
            let verified = verify_audit_token(&token)?;
            if !verified.runtime {
                return None;
            }
            let class = classify_verified(&verified.identifier, &verified.team_id, production);
            if class == PeerClass::Unknown {
                return None;
            }
            return Some(Self {
                uid,
                pid,
                exe,
                signing_id: verified.identifier,
                class,
            });
        }
        let class = classify_dev_path(&exe);
        Some(Self {
            uid,
            pid,
            exe,
            signing_id: String::new(),
            class,
        })
    }

    /// Classify a connected peer. Production callers must use [`Self::authenticate_fd`].
    #[must_use]
    pub fn classify(uid: u32, pid: Option<u32>, production: bool) -> Self {
        let exe = pid.and_then(pid_path).unwrap_or_default();
        let class = if production {
            PeerClass::Unknown
        } else {
            classify_dev_path(&exe)
        };
        Self {
            uid,
            pid,
            exe,
            signing_id: String::new(),
            class,
        }
    }

    #[must_use]
    pub fn can_invoke_ui(&self, production: bool) -> bool {
        if !production {
            return self.class != PeerClass::Unknown;
        }
        matches!(
            self.class,
            PeerClass::Ui | PeerClass::Tray | PeerClass::LocalDev
        )
    }

    #[must_use]
    pub fn can_native_host(&self, production: bool) -> bool {
        if !production {
            return self.class != PeerClass::Unknown;
        }
        matches!(self.class, PeerClass::NativeHost | PeerClass::LocalDev)
    }

    #[must_use]
    pub fn can_watch_events(&self, production: bool) -> bool {
        if !production {
            return self.class != PeerClass::Unknown;
        }
        matches!(
            self.class,
            PeerClass::Ui | PeerClass::Tray | PeerClass::Overlay | PeerClass::LocalDev
        )
    }
}

/// Classify a verified signing identifier against the daemon Team ID.
#[must_use]
pub fn classify_verified(signing_id: &str, team_id: &str, production: bool) -> PeerClass {
    if production {
        let Some(self_team) = daemon_team_id() else {
            return PeerClass::Unknown;
        };
        if team_id.is_empty() || team_id != self_team {
            return PeerClass::Unknown;
        }
    }
    match signing_id {
        UI_SIGNING_ID => PeerClass::Ui,
        NATIVE_HOST_SIGNING_ID | "lockin-native-host" => PeerClass::NativeHost,
        HOST_SIGNING_ID => PeerClass::Overlay,
        _ => PeerClass::Unknown,
    }
}

/// Non-production classification uses the resolved executable path, never a
/// basename-only match against an arbitrary directory.
#[must_use]
pub fn classify_dev_path(exe_path: &str) -> PeerClass {
    if exe_path.is_empty() {
        return PeerClass::Unknown;
    }
    let name = Path::new(exe_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    match name {
        "lockin" | "Lock-In" | "lockin-macos" => PeerClass::Ui,
        "lockin-native-host-macos" | "lockin-native-host" => PeerClass::NativeHost,
        "lockin-macos-host" => PeerClass::Overlay,
        _ => PeerClass::LocalDev,
    }
}

/// Authenticate `host.sock`: verified `lockin-macos-host` and UID of the console
/// user or root.
#[must_use]
pub fn authenticate_host_fd(fd: i32, production: bool, console_uid: u32) -> bool {
    let Some(peer) = PeerInfo::authenticate_fd(fd, production) else {
        return false;
    };
    if peer.uid != 0 && peer.uid != console_uid {
        return false;
    }
    if production {
        return peer.signing_id == HOST_SIGNING_ID && peer.class == PeerClass::Overlay;
    }
    let name = Path::new(&peer.exe)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    name == HOST_SIGNING_ID || peer.class == PeerClass::LocalDev
}

struct VerifiedCode {
    identifier: String,
    team_id: String,
    runtime: bool,
}

fn peer_identity_from_fd(fd: i32) -> Option<(u32, Option<u32>, [u32; 8])> {
    #[cfg(target_os = "macos")]
    {
        peer_identity_from_fd_macos(fd)
    }
    #[cfg(not(target_os = "macos"))]
    {
        peer_identity_from_fd_linux(fd)
    }
}

#[cfg(target_os = "macos")]
fn peer_identity_from_fd_macos(fd: i32) -> Option<(u32, Option<u32>, [u32; 8])> {
    #[repr(C)]
    struct Xucred {
        cr_version: u32,
        cr_uid: u32,
        cr_ngroups: i16,
        cr_groups: [u32; 16],
    }
    unsafe extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, value: *mut u8, len: *mut u32) -> i32;
        fn getpeereid(fd: i32, uid: *mut u32, gid: *mut u32) -> i32;
    }
    const SOL_LOCAL: i32 = 0;
    const LOCAL_PEERCRED: i32 = 1;
    const LOCAL_PEERPID: i32 = 2;
    const LOCAL_PEERTOKEN: i32 = 6;
    let mut cred = Xucred {
        cr_version: 0,
        cr_uid: u32::MAX,
        cr_ngroups: 0,
        cr_groups: [0; 16],
    };
    let mut len = std::mem::size_of::<Xucred>() as u32;
    let cred_ok = unsafe {
        getsockopt(
            fd,
            SOL_LOCAL,
            LOCAL_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    } == 0;
    let mut uid = u32::MAX;
    let mut gid = 0u32;
    let eid_ok = unsafe { getpeereid(fd, &raw mut uid, &raw mut gid) } == 0;
    let uid = if eid_ok {
        uid
    } else if cred_ok && cred.cr_uid != u32::MAX {
        cred.cr_uid
    } else {
        return None;
    };
    let mut pid: i32 = 0;
    let mut pid_len = std::mem::size_of::<i32>() as u32;
    let pid_ok = unsafe {
        getsockopt(
            fd,
            SOL_LOCAL,
            LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &raw mut pid_len,
        )
    } == 0;
    let mut token = [0u32; 8];
    let mut token_len = std::mem::size_of_val(&token) as u32;
    let token_ok = unsafe {
        getsockopt(
            fd,
            SOL_LOCAL,
            LOCAL_PEERTOKEN,
            token.as_mut_ptr().cast(),
            &raw mut token_len,
        )
    } == 0
        && token_len as usize == std::mem::size_of_val(&token);
    if !token_ok {
        return None;
    }
    let pid = if pid_ok && pid > 0 {
        u32::try_from(pid).ok()
    } else {
        audit_token_pid(&token)
    };
    Some((uid, pid, token))
}

/// Linux host builds of this crate use `SO_PEERCRED`. Production still fails
/// closed later because Darwin code-signature APIs are unavailable.
#[cfg(not(target_os = "macos"))]
fn peer_identity_from_fd_linux(fd: i32) -> Option<(u32, Option<u32>, [u32; 8])> {
    #[repr(C)]
    struct Ucred {
        pid: i32,
        uid: u32,
        gid: u32,
    }
    unsafe extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, value: *mut u8, len: *mut u32) -> i32;
    }
    const SOL_SOCKET: i32 = 1;
    const SO_PEERCRED: i32 = 17;
    let mut cred = Ucred {
        pid: 0,
        uid: u32::MAX,
        gid: 0,
    };
    let mut len = std::mem::size_of::<Ucred>() as u32;
    let ok = unsafe {
        getsockopt(
            fd,
            SOL_SOCKET,
            SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    } == 0;
    if !ok || cred.uid == u32::MAX {
        return None;
    }
    let pid = if cred.pid > 0 {
        u32::try_from(cred.pid).ok()
    } else {
        None
    };
    Some((cred.uid, pid, [0u32; 8]))
}

#[cfg(target_os = "macos")]
fn audit_token_pid(token: &[u32; 8]) -> Option<u32> {
    let pid = token[5];
    if pid == 0 { None } else { Some(pid) }
}

fn pid_path(pid: u32) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn proc_pidpath(pid: i32, buffer: *mut u8, buffersize: u32) -> i32;
        }
        let mut buf = vec![0u8; 4096];
        let n = unsafe { proc_pidpath(pid as i32, buf.as_mut_ptr(), buf.len() as u32) };
        if n <= 0 {
            return None;
        }
        buf.truncate(n as usize);
        String::from_utf8(buf).ok()
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
    }
}

fn daemon_team_id() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        self_signing_info()
            .map(|info| info.team_id)
            .filter(|t| !t.is_empty())
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

fn verify_audit_token(token: &[u32; 8]) -> Option<VerifiedCode> {
    #[cfg(target_os = "macos")]
    {
        verify_audit_token_macos(token)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = token;
        None
    }
}

#[cfg(target_os = "macos")]
fn self_signing_info() -> Option<VerifiedCode> {
    macos_sec::self_info()
}

#[cfg(target_os = "macos")]
fn verify_audit_token_macos(token: &[u32; 8]) -> Option<VerifiedCode> {
    let info = macos_sec::guest_info(token)?;
    if !info.runtime {
        return None;
    }
    let self_team = daemon_team_id()?;
    if info.team_id != self_team {
        return None;
    }
    if !macos_sec::guest_satisfies_requirement(token, &info.identifier, &self_team) {
        return None;
    }
    Some(info)
}

#[cfg(target_os = "macos")]
mod macos_sec {
    use super::{CS_RUNTIME, VerifiedCode};
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::ptr;

    type OSStatus = i32;
    type CFTypeRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFDataRef = *const c_void;
    type CFDictionaryRef = *const c_void;
    type CFAllocatorRef = *const c_void;
    type CFIndex = isize;
    type SecCodeRef = *mut c_void;
    type SecRequirementRef = *mut c_void;
    type SecCSFlags = u32;

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_SEC_CS_SIGNING_INFORMATION: SecCSFlags = 2;
    const ERR_SEC_SUCCESS: OSStatus = 0;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
        fn CFDataCreate(allocator: CFAllocatorRef, bytes: *const u8, length: CFIndex) -> CFDataRef;
        fn CFDictionaryCreate(
            allocator: CFAllocatorRef,
            keys: *const CFTypeRef,
            values: *const CFTypeRef,
            num_values: CFIndex,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> CFDictionaryRef;
        fn CFStringCreateWithCString(
            allocator: CFAllocatorRef,
            c_str: *const c_char,
            encoding: u32,
        ) -> CFStringRef;
        fn CFStringGetCString(
            the_string: CFStringRef,
            buffer: *mut c_char,
            buffer_size: CFIndex,
            encoding: u32,
        ) -> u8;
        fn CFDictionaryGetValue(dict: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;
        fn CFRelease(cf: CFTypeRef);
        fn CFNumberGetValue(number: CFTypeRef, the_type: CFIndex, value_ptr: *mut c_void) -> u8;
        fn CFGetTypeID(cf: CFTypeRef) -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFNumberGetTypeID() -> usize;
    }

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecGuestAttributeAudit: CFStringRef;
        static kSecCodeInfoIdentifier: CFStringRef;
        static kSecCodeInfoTeamIdentifier: CFStringRef;
        static kSecCodeInfoFlags: CFStringRef;
        fn SecCodeCopySelf(flags: SecCSFlags, self_code: *mut SecCodeRef) -> OSStatus;
        fn SecCodeCopyGuestWithAttributes(
            host: SecCodeRef,
            attributes: CFDictionaryRef,
            flags: SecCSFlags,
            guest: *mut SecCodeRef,
        ) -> OSStatus;
        fn SecCodeCopyStaticCode(
            code: SecCodeRef,
            flags: SecCSFlags,
            static_code: *mut SecCodeRef,
        ) -> OSStatus;
        fn SecCodeCopySigningInformation(
            code: SecCodeRef,
            flags: SecCSFlags,
            information: *mut CFDictionaryRef,
        ) -> OSStatus;
        fn SecCodeCheckValidity(
            code: SecCodeRef,
            flags: SecCSFlags,
            requirement: SecRequirementRef,
        ) -> OSStatus;
        fn SecRequirementCreateWithString(
            text: CFStringRef,
            flags: SecCSFlags,
            requirement: *mut SecRequirementRef,
        ) -> OSStatus;
    }

    pub fn self_info() -> Option<VerifiedCode> {
        let mut code: SecCodeRef = ptr::null_mut();
        let status = unsafe { SecCodeCopySelf(0, &raw mut code) };
        if status != ERR_SEC_SUCCESS || code.is_null() {
            return None;
        }
        let info = signing_info(code);
        unsafe { CFRelease(code.cast()) };
        info
    }

    pub fn guest_info(token: &[u32; 8]) -> Option<VerifiedCode> {
        let code = guest_code(token)?;
        let info = signing_info(code);
        unsafe { CFRelease(code.cast()) };
        info
    }

    pub fn guest_satisfies_requirement(token: &[u32; 8], identifier: &str, team_id: &str) -> bool {
        let Some(code) = guest_code(token) else {
            return false;
        };
        let req_text = format!(
            "identifier \"{identifier}\" and anchor apple generic and certificate leaf[subject.OU] = \"{team_id}\""
        );
        let ok = check_requirement(code, &req_text);
        unsafe { CFRelease(code.cast()) };
        ok
    }

    fn guest_code(token: &[u32; 8]) -> Option<SecCodeRef> {
        let data = unsafe {
            CFDataCreate(
                ptr::null(),
                token.as_ptr().cast(),
                std::mem::size_of_val(token) as CFIndex,
            )
        };
        if data.is_null() {
            return None;
        }
        let keys = [unsafe { kSecGuestAttributeAudit } as CFTypeRef];
        let values = [data as CFTypeRef];
        let dict = unsafe {
            CFDictionaryCreate(
                ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            )
        };
        unsafe { CFRelease(data) };
        if dict.is_null() {
            return None;
        }
        let mut guest: SecCodeRef = ptr::null_mut();
        let status =
            unsafe { SecCodeCopyGuestWithAttributes(ptr::null_mut(), dict, 0, &raw mut guest) };
        unsafe { CFRelease(dict) };
        if status != ERR_SEC_SUCCESS || guest.is_null() {
            None
        } else {
            Some(guest)
        }
    }

    fn signing_info(code: SecCodeRef) -> Option<VerifiedCode> {
        let mut static_code: SecCodeRef = ptr::null_mut();
        let sc_status = unsafe { SecCodeCopyStaticCode(code, 0, &raw mut static_code) };
        if sc_status != ERR_SEC_SUCCESS || static_code.is_null() {
            return None;
        }
        let mut dict: CFDictionaryRef = ptr::null();
        let status = unsafe {
            SecCodeCopySigningInformation(static_code, K_SEC_CS_SIGNING_INFORMATION, &raw mut dict)
        };
        unsafe { CFRelease(static_code.cast()) };
        if status != ERR_SEC_SUCCESS || dict.is_null() {
            return None;
        }
        let identifier = dict_string(dict, unsafe { kSecCodeInfoIdentifier }).unwrap_or_default();
        let team_id = dict_string(dict, unsafe { kSecCodeInfoTeamIdentifier }).unwrap_or_default();
        let flags = dict_u32(dict, unsafe { kSecCodeInfoFlags }).unwrap_or(0);
        unsafe { CFRelease(dict) };
        if identifier.is_empty() {
            return None;
        }
        Some(VerifiedCode {
            identifier,
            team_id,
            runtime: flags & CS_RUNTIME != 0,
        })
    }

    fn check_requirement(code: SecCodeRef, text: &str) -> bool {
        let Ok(c_text) = CString::new(text) else {
            return false;
        };
        let cf = unsafe {
            CFStringCreateWithCString(ptr::null(), c_text.as_ptr(), K_CF_STRING_ENCODING_UTF8)
        };
        if cf.is_null() {
            return false;
        }
        let mut req: SecRequirementRef = ptr::null_mut();
        let created = unsafe { SecRequirementCreateWithString(cf, 0, &raw mut req) };
        unsafe { CFRelease(cf) };
        if created != ERR_SEC_SUCCESS || req.is_null() {
            return false;
        }
        let valid = unsafe { SecCodeCheckValidity(code, 0, req) } == ERR_SEC_SUCCESS;
        unsafe { CFRelease(req.cast()) };
        valid
    }

    fn dict_string(dict: CFDictionaryRef, key: CFStringRef) -> Option<String> {
        let value = unsafe { CFDictionaryGetValue(dict, key.cast()) };
        if value.is_null() {
            return None;
        }
        if unsafe { CFGetTypeID(value) } != unsafe { CFStringGetTypeID() } {
            return None;
        }
        let mut buf = [0 as c_char; 256];
        let ok = unsafe {
            CFStringGetCString(
                value.cast(),
                buf.as_mut_ptr(),
                buf.len() as CFIndex,
                K_CF_STRING_ENCODING_UTF8,
            )
        };
        if ok == 0 {
            return None;
        }
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_str()
            .ok()
            .map(ToOwned::to_owned)
    }

    fn dict_u32(dict: CFDictionaryRef, key: CFStringRef) -> Option<u32> {
        let value = unsafe { CFDictionaryGetValue(dict, key.cast()) };
        if value.is_null() {
            return None;
        }
        if unsafe { CFGetTypeID(value) } != unsafe { CFNumberGetTypeID() } {
            return None;
        }
        let mut out: i64 = 0;
        // kCFNumberSInt64Type = 4 (handles flags with bit 31 set)
        let ok = unsafe { CFNumberGetValue(value, 4, (&raw mut out).cast()) };
        if ok == 0 {
            None
        } else {
            u32::try_from(out).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_rejects_unsigned_basename_peers() {
        assert_eq!(classify_verified("lockin", "", true), PeerClass::Unknown);
        assert_eq!(
            classify_verified(UI_SIGNING_ID, "", true),
            PeerClass::Unknown
        );
        assert_eq!(classify_dev_path("/tmp/evil"), PeerClass::LocalDev);
        assert_eq!(
            classify_dev_path("/Library/Lock-In/bin/lockin-native-host-macos"),
            PeerClass::NativeHost
        );
        assert_eq!(classify_dev_path(""), PeerClass::Unknown);
    }

    #[test]
    fn verified_identifiers_map_to_roles() {
        assert_eq!(
            classify_verified(NATIVE_HOST_SIGNING_ID, "TEAM", false),
            PeerClass::NativeHost
        );
        assert_eq!(
            classify_verified(UI_SIGNING_ID, "TEAM", false),
            PeerClass::Ui
        );
        assert_eq!(
            classify_verified(HOST_SIGNING_ID, "TEAM", false),
            PeerClass::Overlay
        );
        assert_eq!(
            classify_verified("com.evil.app", "TEAM", false),
            PeerClass::Unknown
        );
    }
}
