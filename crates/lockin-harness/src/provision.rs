use std::collections::HashSet;
use std::env;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use crate::error::HarnessError;
use crate::host::{Adb, Ctl, HarnessLock, ensure};
use crate::model::{
    A11Y_COMPONENT, ADMIN_COMPONENT, APK_APP, APK_INSTAGRAM_STUB, APK_SCENARIOS, APP_PACKAGE,
    SNAPSHOT_NAME,
};
use crate::preflight::{accessibility_bound, dumpsys_has_harness_admin, preflight_emulator};
use crate::serial::{check_serial_pin, refuse_pinned_serial};

/// Install the harness APKs on the golden emulator and save `provisioned`.
///
/// # Errors
///
/// Returns a preflight error when the golden device is not the harness emulator, and a run
/// error when install, device-owner setup, or the snapshot fails.
pub fn cmd_provision(root: &Path) -> Result<i32, HarnessError> {
    refuse_pinned_serial().map_err(HarnessError::Preflight)?;
    let _lock = HarnessLock::acquire()?;
    let ctl = Ctl::holding_lock(root);
    let up = ctl.call(Some(0), &["up", "--golden", "--wipe-data"])?;
    ensure(&up, "up --golden --wipe-data")?;
    let outcome = provision_booted(root, &ctl);
    let down = ctl.call(Some(0), &["down"]);
    outcome?;
    ensure(&down?, "down golden")?;
    println!("provisioned");
    Ok(0)
}

fn provision_booted(root: &Path, ctl: &Ctl) -> Result<(), HarnessError> {
    ensure(&ctl.call(Some(0), &["wait-boot"])?, "wait-boot")?;
    let serial = ctl.serial(0)?;
    let pin = env::var("LOCKIN_HARNESS_SERIAL").ok();
    check_serial_pin(std::slice::from_ref(&serial), pin.as_deref())
        .map_err(HarnessError::Preflight)?;
    let allowed = HashSet::from([serial.clone()]);
    let adb = Adb::new(&serial, &allowed)?;
    preflight_emulator(&adb)?;
    // The app APK install takes long enough for GMS to add an account. API 35
    // then refuses device owner. Settle and clear before that window.
    settle_setup(&adb)?;
    clear_owner_blockers(&adb);
    install_apk(&adb, &root.join(APK_APP))?;
    install_apk(&adb, &root.join(APK_SCENARIOS))?;
    // Before Device Owner. The startup bundle blocks this package, and the owner then freezes installs.
    install_apk(&adb, &root.join(APK_INSTAGRAM_STUB))?;
    // A hard stop drops an install that has not been flushed to the AVD disk.
    sync_disk(&adb);
    apply_owner_and_service(&adb)?;
    if !wait_for_owner(&adb)? {
        // A wiped API 35 first boot drops an owner that dumpsys briefly showed.
        // The same userdata keeps it on the next boot. One retry, not a loop.
        sync_disk(&adb);
        reboot_for_owner(ctl, &adb)?;
        apply_owner_and_service(&adb)?;
        if !wait_for_owner(&adb)? {
            let policy = adb.call(&["shell", "dumpsys", "device_policy"])?;
            return Err(HarnessError::Run(format!(
                "device owner was not set: {}",
                policy.combined_text()
            )));
        }
    }
    let _ = adb.call(&["shell", "locksettings", "set-disabled", "true"]);
    let _ = adb.call(&["shell", "svc", "power", "stayon", "true"]);
    let _ = adb.call(&["shell", "wm", "dismiss-keyguard"]);
    let _ = adb.call(&["shell", "input", "keyevent", "KEYCODE_HOME"]);
    sync_disk(&adb);
    ensure(
        &ctl.call(Some(0), &["snapshot-save", SNAPSHOT_NAME])?,
        "snapshot-save provisioned",
    )?;
    list_saved_snapshot(ctl)?;
    Ok(())
}

fn list_saved_snapshot(ctl: &Ctl) -> Result<(), HarnessError> {
    let out = ctl.call(Some(0), &["console", "avd", "snapshot", "list"])?;
    let text = out.combined_text();
    if out.status != 0 || !text.split_whitespace().any(|word| word == SNAPSHOT_NAME) {
        return Err(HarnessError::Run(format!(
            "avd snapshot list did not include {SNAPSHOT_NAME}: {text}"
        )));
    }
    println!("snapshot {SNAPSHOT_NAME} is in avd snapshot list");
    Ok(())
}

fn install_apk(adb: &Adb, path: &Path) -> Result<(), HarnessError> {
    if !path.is_file() {
        return Err(HarnessError::Run(format!("missing apk {}", path.display())));
    }
    let Some(text) = path.to_str() else {
        return Err(HarnessError::Run(format!(
            "{} is not utf-8",
            path.display()
        )));
    };
    let out = adb.call(&["install", "-r", "-t", "-g", text])?;
    if out.status != 0 {
        return Err(HarnessError::Run(format!(
            "adb install {text} failed: {}",
            out.combined_text()
        )));
    }
    Ok(())
}

fn set_device_owner(adb: &Adb) -> Result<(), HarnessError> {
    // API 35 rejects `--name`. The component alone is the accepted form.
    // dpm's text is not the check: a line can contain "success" and still
    // leave Device Owner Type at -1. dumpsys is the check.
    clear_owner_blockers(adb);
    let first = device_owner_attempt(adb)?;
    if owner_is_set(adb)? {
        return Ok(());
    }
    stop_account_packages(adb);
    clear_owner_blockers(adb);
    let second = device_owner_attempt(adb)?;
    enable_account_packages(adb);
    if owner_is_set(adb)? {
        return Ok(());
    }
    Err(HarnessError::Run(format!(
        "dpm set-device-owner failed:\nfirst:{first}\nsecond:{second}"
    )))
}

fn owner_is_set(adb: &Adb) -> Result<bool, HarnessError> {
    let policy = adb.call(&["shell", "dumpsys", "device_policy"])?;
    if policy.status != 0 {
        return Err(HarnessError::Run(format!(
            "dumpsys device_policy failed: {}",
            policy.combined_text()
        )));
    }
    Ok(dumpsys_has_harness_admin(&policy.stdout_text()))
}

fn device_owner_attempt(adb: &Adb) -> Result<String, HarnessError> {
    let out = adb.call(&["shell", "dpm", "set-device-owner", ADMIN_COMPONENT])?;
    Ok(out.combined_text())
}

fn stop_account_packages(adb: &Adb) {
    for package in ["com.google.android.gms", "com.google.android.gsf"] {
        let _ = adb.call(&["shell", "am", "force-stop", package]);
        let _ = adb.call(&["shell", "pm", "disable-user", "--user", "0", package]);
    }
}

fn enable_account_packages(adb: &Adb) {
    for package in ["com.google.android.gms", "com.google.android.gsf"] {
        let _ = adb.call(&["shell", "pm", "enable", "--user", "0", package]);
    }
}

fn clear_owner_blockers(adb: &Adb) {
    for package in ["com.google.android.gms", "com.google.android.gsf"] {
        let _ = adb.call(&["shell", "pm", "clear", "--user", "0", package]);
    }
}

fn sync_disk(adb: &Adb) {
    let _ = adb.call(&["shell", "sync"]);
}

fn apply_owner_and_service(adb: &Adb) -> Result<(), HarnessError> {
    settle_setup(adb)?;
    set_device_owner(adb)?;
    enable_accessibility(adb)?;
    shell_ok(
        adb,
        &["appops", "set", APP_PACKAGE, "GET_USAGE_STATS", "allow"],
    )?;
    shell_ok(
        adb,
        &["appops", "set", APP_PACKAGE, "SYSTEM_ALERT_WINDOW", "allow"],
    )?;
    shell_ok(
        adb,
        &[
            "pm",
            "grant",
            APP_PACKAGE,
            "android.permission.WRITE_SECURE_SETTINGS",
        ],
    )
}

fn reboot_for_owner(ctl: &Ctl, adb: &Adb) -> Result<(), HarnessError> {
    // The shell command returns before the device is back. wait-boot returns
    // immediately while the current boot is still up, so wait for it to drop first.
    let _ = adb.call(&["shell", "reboot"]);
    let down_by = Instant::now() + Duration::from_secs(90);
    loop {
        let still_up = adb
            .call(&["shell", "getprop", "sys.boot_completed"])
            .is_ok_and(|out| out.status == 0 && out.stdout_text().trim() == "1");
        if !still_up {
            break;
        }
        if Instant::now() >= down_by {
            return Err(HarnessError::Run(
                "reboot did not take the emulator down".to_string(),
            ));
        }
        thread::sleep(Duration::from_secs(1));
    }
    ensure(
        &ctl.call(Some(0), &["wait-boot"])?,
        "wait-boot after device-owner retry",
    )
}

fn wait_for_owner(adb: &Adb) -> Result<bool, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if owner_is_set(adb)? {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        thread::sleep(Duration::from_secs(1));
    }
}

/// Snapshot restore keeps the secure setting and does not bind the service again.
/// Clear it and write it back so the enforcer is connected before a scenario runs.
pub(crate) fn rebind_accessibility(adb: &Adb) -> Result<(), HarnessError> {
    if a11y_is_bound(adb)? {
        return Ok(());
    }
    shell_ok(
        adb,
        &[
            "pm",
            "grant",
            APP_PACKAGE,
            "android.permission.WRITE_SECURE_SETTINGS",
        ],
    )?;
    let _ = adb.call(&[
        "shell",
        "settings",
        "delete",
        "secure",
        "enabled_accessibility_services",
    ]);
    let _ = adb.call(&[
        "shell",
        "settings",
        "put",
        "secure",
        "accessibility_enabled",
        "0",
    ]);
    enable_accessibility(adb)
}

fn enable_accessibility(adb: &Adb) -> Result<(), HarnessError> {
    // Setup is settled before device owner is set. Doing it again afterwards, on a
    // fresh API 35 boot, clears the owner. The poll below rewrites the secure setting
    // if the wizard wipes it.
    shell_ok(
        adb,
        &[
            "appops",
            "set",
            APP_PACKAGE,
            "ACCESS_RESTRICTED_SETTINGS",
            "allow",
        ],
    )?;
    write_a11y_setting(adb)?;
    if poll_accessibility_bound(adb)? {
        return Ok(());
    }
    write_a11y_setting(adb)?;
    if poll_accessibility_bound(adb)? {
        return Ok(());
    }
    let setting = adb.call(&[
        "shell",
        "settings",
        "get",
        "secure",
        "enabled_accessibility_services",
    ])?;
    let dump = adb.call(&["shell", "dumpsys", "accessibility"])?;
    let log = adb.call(&["logcat", "-d", "-t", "400", "*:E"])?;
    Err(HarnessError::Run(format!(
        "accessibility was not bound:\nsetting={}\n{}\n{}",
        setting.stdout_text().trim(),
        a11y_hint(&dump.stdout_text()),
        a11y_log_hint(&log.stdout_text())
    )))
}

fn settle_setup(adb: &Adb) -> Result<(), HarnessError> {
    shell_ok(
        adb,
        &["settings", "put", "global", "device_provisioned", "1"],
    )?;
    shell_ok(
        adb,
        &["settings", "put", "secure", "user_setup_complete", "1"],
    )?;
    for package in ["com.google.android.setupwizard", "com.android.setupwizard"] {
        let _ = adb.call(&["shell", "pm", "disable-user", "--user", "0", package]);
    }
    Ok(())
}

fn poll_accessibility_bound(adb: &Adb) -> Result<bool, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(25);
    let mut ticks = 0u32;
    loop {
        if a11y_is_bound(adb)? {
            return Ok(true);
        }
        // Setup Wizard can clear the secure setting once after we write it.
        if ticks.is_multiple_of(5) && !a11y_setting_present(adb)? {
            write_a11y_setting(adb)?;
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        thread::sleep(Duration::from_secs(1));
        ticks += 1;
    }
}

fn a11y_setting_present(adb: &Adb) -> Result<bool, HarnessError> {
    let out = adb.call(&[
        "shell",
        "settings",
        "get",
        "secure",
        "enabled_accessibility_services",
    ])?;
    Ok(out.stdout_text().contains(A11Y_COMPONENT))
}

fn a11y_log_hint(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            lower.contains("harnessaccessibility")
                || lower.contains("accessibilitymanagerservice")
                || lower.contains("fatal")
        })
        .take(40)
        .collect();
    if lines.is_empty() {
        "logcat had no accessibility crash lines".to_string()
    } else {
        lines.join("\n")
    }
}

fn write_a11y_setting(adb: &Adb) -> Result<(), HarnessError> {
    shell_ok(
        adb,
        &[
            "settings",
            "put",
            "secure",
            "enabled_accessibility_services",
            A11Y_COMPONENT,
        ],
    )?;
    shell_ok(
        adb,
        &["settings", "put", "secure", "accessibility_enabled", "1"],
    )
}

fn a11y_is_bound(adb: &Adb) -> Result<bool, HarnessError> {
    let dump = adb.call(&["shell", "dumpsys", "accessibility"])?;
    if dump.status != 0 {
        return Err(HarnessError::Run(format!(
            "dumpsys accessibility failed: {}",
            dump.combined_text()
        )));
    }
    Ok(accessibility_bound(&dump.stdout_text()))
}

fn a11y_hint(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            lower.contains("harnessaccessibility")
                || lower.contains("enabled service")
                || lower.contains("bound service")
                || lower.contains("enabled=")
                || lower.contains("bound=")
                || lower.contains("bound:")
        })
        .take(40)
        .collect();
    if lines.is_empty() {
        "dumpsys accessibility had no harness service lines".to_string()
    } else {
        lines.join("\n")
    }
}

fn shell_ok(adb: &Adb, args: &[&str]) -> Result<(), HarnessError> {
    let mut full = Vec::with_capacity(args.len() + 1);
    full.push("shell");
    full.extend_from_slice(args);
    let out = adb.call(&full)?;
    if out.status == 0 {
        Ok(())
    } else {
        Err(HarnessError::Run(format!(
            "adb shell {} failed: {}",
            args.join(" "),
            out.combined_text()
        )))
    }
}
