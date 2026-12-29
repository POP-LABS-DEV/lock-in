use std::collections::HashSet;
use std::env;
use std::hash::BuildHasher;

use crate::model::BASE_PORT;

#[must_use]
pub fn serial_for_shard(shard: u32) -> String {
    let port = BASE_PORT.saturating_add(shard.saturating_mul(2));
    format!("127.0.0.1:{port}")
}

#[must_use]
pub fn is_harness_loopback(serial: &str) -> bool {
    let Some(port_text) = serial.trim().strip_prefix("127.0.0.1:") else {
        return false;
    };
    if port_text.is_empty() || !port_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let Ok(port) = port_text.parse::<u32>() else {
        return false;
    };
    port >= BASE_PORT && (port - BASE_PORT).is_multiple_of(2)
}

/// `allowed` is the serial set of shards this run started. Loopback is checked first so a
/// physical-device serial is refused even if a caller stuffed it into that set.
///
/// # Errors
///
/// Returns an error when `serial` is not a harness loopback address in `allowed`.
pub fn validate_serial<S: BuildHasher>(
    serial: &str,
    allowed: &HashSet<String, S>,
) -> Result<(), String> {
    let serial = serial.trim();
    if !is_harness_loopback(serial) {
        return Err(format!(
            "refusing serial {serial}: harness adb is only 127.0.0.1:15555+2n"
        ));
    }
    if !allowed.contains(serial) {
        return Err(format!(
            "refusing serial {serial}: not a shard this run started"
        ));
    }
    Ok(())
}

/// Refuse `LOCKIN_HARNESS_SERIAL` before any emulator start. The pin is shard 0's
/// loopback serial. A mismatch is a refusal, not a retarget.
///
/// # Errors
///
/// Returns an error when the pin is set and is not `127.0.0.1:15555`.
pub fn refuse_pinned_serial() -> Result<(), String> {
    let pin = env::var("LOCKIN_HARNESS_SERIAL").ok();
    let expected = serial_for_shard(0);
    check_serial_pin(std::slice::from_ref(&expected), pin.as_deref())
}

/// `LOCKIN_HARNESS_SERIAL` pins shard 0. It does not retarget adb: a mismatch is a refusal.
///
/// # Errors
///
/// Returns an error when the pin is set and is not the shard 0 serial.
pub fn check_serial_pin(serials: &[String], pin: Option<&str>) -> Result<(), String> {
    let Some(pin) = pin else {
        return Ok(());
    };
    let Some(first) = serials.first() else {
        return Err("no shard serials to pin".to_string());
    };
    if first != pin {
        return Err(format!(
            "LOCKIN_HARNESS_SERIAL={pin} does not match shard 0 serial {first}"
        ));
    }
    Ok(())
}
