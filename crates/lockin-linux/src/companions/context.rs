//! NetworkManager (`nmcli`) Wi-Fi SSIDs and BlueZ (`bluetoothctl`) paired devices for
//! `lockin.builtin.context` parity on Linux desktop.

use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluetoothDeviceRow {
    pub id: String,
    pub name: String,
    pub address: String,
}

/// Returns active and saved Wi-Fi SSIDs observed by NetworkManager (`nmcli`).
#[must_use]
pub fn observed_wifi_ssids() -> Vec<String> {
    let Ok(out) = Command::new("nmcli")
        .args(["-t", "-f", "ACTIVE,SSID", "dev", "wifi"])
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut ssids = Vec::new();
    for line in text.lines() {
        if let Some((_, ssid)) = line.split_once(':') {
            let trimmed = ssid.trim();
            if !trimmed.is_empty() && !ssids.iter().any(|s| s == trimmed) {
                ssids.push(trimmed.to_owned());
            }
        }
    }
    ssids
}

/// Returns paired Bluetooth devices known to BlueZ (`bluetoothctl devices Paired`).
#[must_use]
pub fn bonded_bluetooth_devices() -> Vec<BluetoothDeviceRow> {
    let Ok(out) = Command::new("bluetoothctl")
        .args(["devices", "Paired"])
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_bluetoothctl_devices(&text)
}

#[must_use]
pub fn parse_bluetoothctl_devices(text: &str) -> Vec<BluetoothDeviceRow> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("Device ") else {
            continue;
        };
        let Some((addr, name)) = rest.split_once(' ') else {
            continue;
        };
        out.push(BluetoothDeviceRow {
            id: addr.to_ascii_lowercase(),
            name: name.trim().to_owned(),
            address: addr.to_owned(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bluetoothctl_output() {
        let rows = parse_bluetoothctl_devices("Device AA:BB:CC:DD:EE:FF AirPods Pro\n");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].address, "AA:BB:CC:DD:EE:FF");
        assert_eq!(rows[0].name, "AirPods Pro");
    }
}
