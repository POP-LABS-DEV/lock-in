//! In-process JSON helper for the phone. The Linux tests use `lockin-envelope` instead.
//!
//! The two exports are a C string in and a C string out. Dart frees the result.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::sync::Mutex;

use lockin_crypto::Helper;

static HELPER: Mutex<Option<Helper>> = Mutex::new(None);

/// # Safety
///
/// `request` must be a valid C string. The returned pointer is freed with [`lockin_envelope_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lockin_envelope_line(request: *const c_char) -> *mut c_char {
    let text = if request.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(request) }
            .to_string_lossy()
            .into_owned()
    };
    let mut slot = HELPER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let helper = slot.get_or_insert_with(Helper::new);
    let response = helper.line(&text);
    CString::new(response)
        .unwrap_or_else(|_| CString::new(r#"{"ok":false,"error":"json"}"#).expect("error json"))
        .into_raw()
}

/// # Safety
///
/// `response` must be a pointer returned by [`lockin_envelope_line`], or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lockin_envelope_free(response: *mut c_char) {
    if !response.is_null() {
        drop(unsafe { CString::from_raw(response) });
    }
}
