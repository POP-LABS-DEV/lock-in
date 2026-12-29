use crate::error::HarnessError;
use crate::host::Adb;
use crate::model::{ADMIN_CLASS, APP_PACKAGE, V1_PACKAGE};
use crate::parse::looks_like_adb_disconnect;

/// A handset can leave one qemu property unset. Both have to be `1`.
#[must_use]
pub fn props_are_emulator(kernel_qemu: &str, boot_qemu: &str) -> bool {
    kernel_qemu.trim() == "1" && boot_qemu.trim() == "1"
}

#[must_use]
pub fn pm_path_shows_package(status_ok: bool, stdout: &str) -> bool {
    status_ok && stdout.contains("package:")
}

#[must_use]
pub fn dumpsys_has_harness_admin(text: &str) -> bool {
    text.contains(ADMIN_CLASS) || text.contains("dev.lockin.v2/.harness.HarnessDeviceAdminReceiver")
}

#[must_use]
pub fn device_owner_command_ok(status: i32, combined: &str) -> bool {
    let lower = combined.to_ascii_lowercase();
    // "already some accounts" also contains both words and is a real failure.
    if lower.contains("already set") || lower.contains("no need to set") {
        return true;
    }
    status == 0 && !lower.contains("exception") && !lower.contains("not allowed")
}

#[must_use]
pub fn accessibility_bound(text: &str) -> bool {
    let enabled = section_has_service(text, "enabled services") || service_flag(text, "enabled");
    let bound = section_has_service(text, "bound services") || service_flag(text, "bound");
    enabled && bound
}

fn is_our_a11y(line: &str) -> bool {
    // API 35's bound line is `Service[label=lockin-harness-a11y, …]` with no component.
    line.contains("lockin-harness-a11y")
        || (line.contains("HarnessAccessibilityService") && line.contains(APP_PACKAGE))
}

fn indent_of(line: &str) -> usize {
    line.chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .count()
}

fn section_has_service(text: &str, label: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let needle = label.to_ascii_lowercase();
    for (index, line) in lines.iter().enumerate() {
        if !line.to_ascii_lowercase().contains(&needle) {
            continue;
        }
        if is_our_a11y(line) {
            return true;
        }
        let heading = indent_of(line);
        for next in lines.iter().skip(index + 1) {
            if !next.trim().is_empty() && indent_of(next) <= heading {
                break;
            }
            if is_our_a11y(next) {
                return true;
            }
        }
    }
    false
}

fn flag_value(line: &str, flag: &str) -> Option<bool> {
    let lower = line.to_ascii_lowercase();
    let flag = flag.to_ascii_lowercase();
    let pos = lower.find(&flag)?;
    if pos > 0 && lower.as_bytes()[pos - 1].is_ascii_alphanumeric() {
        return None;
    }
    let mut after = lower[pos + flag.len()..].trim_start();
    after = after.strip_prefix([':', '=']).unwrap_or(after).trim_start();
    if let Some(rest) = after.strip_prefix("true") {
        word_ended(rest).then_some(true)
    } else if let Some(rest) = after.strip_prefix("false") {
        word_ended(rest).then_some(false)
    } else {
        None
    }
}

fn word_ended(rest: &str) -> bool {
    rest.chars()
        .next()
        .is_none_or(|ch| !ch.is_ascii_alphanumeric())
}

fn service_flag(text: &str, flag: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| is_our_a11y(line))
        .map(|(index, _)| index)
        .collect();
    for start in starts {
        let start_indent = indent_of(lines[start]);
        if flag_value(lines[start], flag) == Some(false) {
            return false;
        }
        let mut saw = flag_value(lines[start], flag) == Some(true);
        for next in lines.iter().skip(start + 1) {
            if !next.trim().is_empty() && indent_of(next) <= start_indent && !is_our_a11y(next) {
                break;
            }
            match flag_value(next, flag) {
                Some(false) => return false,
                Some(true) => saw = true,
                None => {}
            }
        }
        if saw {
            return true;
        }
    }
    false
}

pub(crate) fn preflight_emulator(adb: &Adb) -> Result<(), HarnessError> {
    let kernel = adb.call(&["shell", "getprop", "ro.kernel.qemu"])?;
    let boot = adb.call(&["shell", "getprop", "ro.boot.qemu"])?;
    let kernel_text = kernel.stdout_text();
    let boot_text = boot.stdout_text();
    let combined = format!("{}{}", kernel.combined_text(), boot.combined_text());
    if looks_like_adb_disconnect(&combined) {
        return Err(HarnessError::Preflight(format!(
            "adb disconnected while reading qemu props: {combined}"
        )));
    }
    if kernel.status != 0 || boot.status != 0 || !props_are_emulator(&kernel_text, &boot_text) {
        return Err(HarnessError::Preflight(format!(
            "device is not an emulator (ro.kernel.qemu={}, ro.boot.qemu={}); refusing",
            kernel_text.trim(),
            boot_text.trim()
        )));
    }
    Ok(())
}

pub(crate) fn preflight_packages(adb: &Adb) -> Result<(), HarnessError> {
    let v1 = adb.call(&["shell", "pm", "path", V1_PACKAGE])?;
    if looks_like_adb_disconnect(&v1.combined_text()) {
        return Err(HarnessError::Preflight(format!(
            "adb disconnected during package preflight: {}",
            v1.combined_text()
        )));
    }
    if pm_path_shows_package(v1.status == 0, &v1.stdout_text()) {
        return Err(HarnessError::Preflight(format!(
            "{V1_PACKAGE} is installed; v1 is forbidden on the harness emulator"
        )));
    }
    let app = adb.call(&["shell", "pm", "path", APP_PACKAGE])?;
    if !pm_path_shows_package(app.status == 0, &app.stdout_text()) {
        return Err(HarnessError::Preflight(format!(
            "{APP_PACKAGE} is not installed"
        )));
    }
    let dumpsys = adb.call(&["shell", "dumpsys", "package", APP_PACKAGE])?;
    if !dumpsys_has_harness_admin(&dumpsys.stdout_text()) {
        return Err(HarnessError::Preflight(format!(
            "{APP_PACKAGE} is installed but the harness flavor marker is missing ({ADMIN_CLASS}); release builds lack it"
        )));
    }
    Ok(())
}
