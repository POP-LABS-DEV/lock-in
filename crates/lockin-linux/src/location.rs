//! In-app location consent and a GeoClue2 fix for desktop rules.
//!
//! GeoClue drops a client when the caller disconnects, so the fix is read on one
//! system-bus socket rather than a separate `busctl` process per call.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const PERMISSION_FILE: &str = "location_permission.json";
const GEOCLUE_NAME: &str = "org.freedesktop.GeoClue2";
const FIX_TIMEOUT: Duration = Duration::from_secs(5);
const BUS_NAME: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// One GeoClue2 position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocationFix {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_meters: f64,
}

/// What the desktop can say about location right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocationStatus {
    pub granted: bool,
    #[serde(rename = "geoclueAvailable")]
    pub geoclue_available: bool,
    pub detail: String,
}

#[derive(Debug, Deserialize, Serialize)]
struct LocationPermission {
    granted: bool,
}

/// Whether this device has allowed location.
#[must_use]
pub fn is_granted(state_dir: &Path) -> bool {
    read_permission(state_dir).is_some_and(|perm| perm.granted)
}

/// Saves the in-app location choice.
///
/// # Errors
/// Returns an error when the state directory or permission file cannot be written.
pub fn set_granted(state_dir: &Path, granted: bool) -> io::Result<()> {
    fs::create_dir_all(state_dir)?;
    let mut body = serde_json::to_vec(&LocationPermission { granted }).map_err(io::Error::other)?;
    body.push(b'\n');
    let path = state_dir.join(PERMISSION_FILE);
    let tmp = state_dir.join(format!("{PERMISSION_FILE}.tmp"));
    fs::write(&tmp, body)?;
    fs::rename(tmp, path)?;
    Ok(())
}

/// Consent plus whether GeoClue2 is on the system bus.
#[must_use]
pub fn status(state_dir: &Path) -> LocationStatus {
    let granted = is_granted(state_dir);
    let geoclue_available = geoclue_available();
    let detail = if geoclue_available {
        if granted {
            "Location is allowed.".to_owned()
        } else {
            "GeoClue2 is available. Location stays off until it is allowed.".to_owned()
        }
    } else {
        let setup = crate::update::geoclue_setup_command(crate::update::detect_distro());
        format!("GeoClue2 is not reachable on the system bus. {setup}")
    };
    LocationStatus {
        granted,
        geoclue_available,
        detail,
    }
}

/// Reads one fix when location is allowed.
///
/// Returns `Ok(None)` when the in-app permission is off.
///
/// # Errors
/// Returns an error when GeoClue2 cannot be queried or does not answer in time.
pub fn current_location(state_dir: &Path) -> Result<Option<LocationFix>, String> {
    if !is_granted(state_dir) {
        return Ok(None);
    }
    query_geoclue().map(Some)
}

fn read_permission(state_dir: &Path) -> Option<LocationPermission> {
    let text = fs::read_to_string(state_dir.join(PERMISSION_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

fn geoclue_available() -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    let owned = Bus::connect(&deadline)
        .ok()
        .and_then(|mut bus| bus.name_has_owner(GEOCLUE_NAME, &deadline).ok())
        .unwrap_or(false);
    owned || activatable_via_busctl(GEOCLUE_NAME)
}

fn query_geoclue() -> Result<LocationFix, String> {
    let deadline = Instant::now() + FIX_TIMEOUT;
    let mut bus = Bus::connect(&deadline)?;
    let client = get_client(&mut bus, &deadline)?;
    let result = read_fix(&mut bus, &client, &deadline);
    let _ = client_call(&mut bus, &client, "Stop", &deadline);
    let _ = delete_client(&mut bus, &client, &deadline);
    result
}

fn get_client(bus: &mut Bus, deadline: &Instant) -> Result<String, String> {
    let msg = bus.call(
        &Call {
            destination: GEOCLUE_NAME,
            path: "/org/freedesktop/GeoClue2/Manager",
            interface: "org.freedesktop.GeoClue2.Manager",
            member: "GetClient",
            signature: "",
        },
        &[],
        deadline,
    )?;
    let path = message_path(&msg)?;
    if path.starts_with("/org/") {
        Ok(path)
    } else {
        Err(format!("GeoClue2 GetClient returned {path}"))
    }
}

fn read_fix(bus: &mut Bus, client: &str, deadline: &Instant) -> Result<LocationFix, String> {
    set_client_string(bus, client, "DesktopId", "lockin", deadline)?;
    if set_client_u32(bus, client, "RequestedAccuracyLevel", 8, deadline).is_err() {
        set_client_u32(bus, client, "RequestedAccuracyLevel", 6, deadline)?;
    }
    set_client_u32(bus, client, "DistanceThreshold", 0, deadline)?;
    client_call(bus, client, "Start", deadline)?;
    let location = wait_location(bus, client, deadline)?;
    Ok(LocationFix {
        latitude: location_f64(bus, &location, "Latitude", deadline)?,
        longitude: location_f64(bus, &location, "Longitude", deadline)?,
        accuracy_meters: location_f64(bus, &location, "Accuracy", deadline)?,
    })
}

fn set_client_string(
    bus: &mut Bus,
    client: &str,
    property: &str,
    value: &str,
    deadline: &Instant,
) -> Result<(), String> {
    let mut body = Vec::new();
    write_string(&mut body, "org.freedesktop.GeoClue2.Client");
    write_string(&mut body, property);
    push_signature(&mut body, "s");
    write_string(&mut body, value);
    set_property(bus, client, &body, deadline)
}

fn set_client_u32(
    bus: &mut Bus,
    client: &str,
    property: &str,
    value: u32,
    deadline: &Instant,
) -> Result<(), String> {
    let mut body = Vec::new();
    write_string(&mut body, "org.freedesktop.GeoClue2.Client");
    write_string(&mut body, property);
    push_signature(&mut body, "u");
    write_u32(&mut body, value);
    set_property(bus, client, &body, deadline)
}

fn set_property(
    bus: &mut Bus,
    client: &str,
    body: &[u8],
    deadline: &Instant,
) -> Result<(), String> {
    bus.call(
        &Call {
            destination: GEOCLUE_NAME,
            path: client,
            interface: "org.freedesktop.DBus.Properties",
            member: "Set",
            signature: "ssv",
        },
        body,
        deadline,
    )?;
    Ok(())
}

fn client_call(
    bus: &mut Bus,
    client: &str,
    member: &str,
    deadline: &Instant,
) -> Result<(), String> {
    bus.call(
        &Call {
            destination: GEOCLUE_NAME,
            path: client,
            interface: "org.freedesktop.GeoClue2.Client",
            member,
            signature: "",
        },
        &[],
        deadline,
    )?;
    Ok(())
}

fn delete_client(bus: &mut Bus, client: &str, deadline: &Instant) -> Result<(), String> {
    let mut body = Vec::new();
    write_string(&mut body, client);
    bus.call(
        &Call {
            destination: GEOCLUE_NAME,
            path: "/org/freedesktop/GeoClue2/Manager",
            interface: "org.freedesktop.GeoClue2.Manager",
            member: "DeleteClient",
            signature: "o",
        },
        &body,
        deadline,
    )?;
    Ok(())
}

fn wait_location(bus: &mut Bus, client: &str, deadline: &Instant) -> Result<String, String> {
    loop {
        if Instant::now() >= *deadline {
            return Err("GeoClue2 did not return a location before the timeout".to_owned());
        }
        let msg = get_property(
            bus,
            client,
            "org.freedesktop.GeoClue2.Client",
            "Location",
            deadline,
        )?;
        if let Ok(path) = message_path(&msg)
            && path.contains("/Location/")
        {
            return Ok(path);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("GeoClue2 did not return a location before the timeout".to_owned());
        }
        std::thread::sleep(Duration::from_millis(200).min(left));
    }
}

fn location_f64(
    bus: &mut Bus,
    path: &str,
    property: &str,
    deadline: &Instant,
) -> Result<f64, String> {
    let msg = get_property(
        bus,
        path,
        "org.freedesktop.GeoClue2.Location",
        property,
        deadline,
    )?;
    variant_f64(&msg.body).ok_or_else(|| format!("GeoClue2 {property} was not a number"))
}

fn get_property(
    bus: &mut Bus,
    path: &str,
    interface: &str,
    property: &str,
    deadline: &Instant,
) -> Result<RawMessage, String> {
    let mut body = Vec::new();
    write_string(&mut body, interface);
    write_string(&mut body, property);
    bus.call(
        &Call {
            destination: GEOCLUE_NAME,
            path,
            interface: "org.freedesktop.DBus.Properties",
            member: "Get",
            signature: "ss",
        },
        &body,
        deadline,
    )
}

fn message_path(msg: &RawMessage) -> Result<String, String> {
    if msg.signature == "o" || msg.signature == "s" {
        return read_string_at(&msg.body, 0).map(|(text, _)| text);
    }
    if msg.signature == "v" {
        return variant_path(&msg.body).ok_or_else(|| "expected an object path".to_owned());
    }
    Err(format!("unexpected D-Bus signature {}", msg.signature))
}

fn activatable_via_busctl(name: &str) -> bool {
    let Some(output) = busctl_output(&[
        "--system",
        "call",
        BUS_NAME,
        BUS_PATH,
        BUS_NAME,
        "ListActivatableNames",
    ]) else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.split(|c: char| c.is_whitespace() || c == '"')
        .any(|token| token == name)
}

fn busctl_output(args: &[&str]) -> Option<std::process::Output> {
    let timeout = if Path::new("/usr/bin/timeout").is_file() {
        "/usr/bin/timeout"
    } else {
        "timeout"
    };
    let busctl = if Path::new("/usr/bin/busctl").is_file() {
        "/usr/bin/busctl"
    } else {
        "busctl"
    };
    Command::new(timeout)
        .args(["--foreground", "2", busctl])
        .args(args)
        .output()
        .ok()
}

struct Call<'a> {
    destination: &'a str,
    path: &'a str,
    interface: &'a str,
    member: &'a str,
    signature: &'a str,
}

struct Bus {
    stream: UnixStream,
    serial: u32,
}

struct RawMessage {
    kind: u8,
    signature: String,
    error_name: String,
    reply_serial: Option<u32>,
    body: Vec<u8>,
}

impl Bus {
    fn connect(deadline: &Instant) -> Result<Self, String> {
        let stream = UnixStream::connect(system_bus_path()).map_err(|err| err.to_string())?;
        let mut bus = Self { stream, serial: 0 };
        authenticate(&mut bus.stream, *deadline)?;
        bus.call(
            &Call {
                destination: BUS_NAME,
                path: BUS_PATH,
                interface: BUS_NAME,
                member: "Hello",
                signature: "",
            },
            &[],
            deadline,
        )?;
        Ok(bus)
    }

    fn name_has_owner(&mut self, name: &str, deadline: &Instant) -> Result<bool, String> {
        let mut body = Vec::new();
        write_string(&mut body, name);
        let msg = self.call(
            &Call {
                destination: BUS_NAME,
                path: BUS_PATH,
                interface: BUS_NAME,
                member: "NameHasOwner",
                signature: "s",
            },
            &body,
            deadline,
        )?;
        read_bool(&msg.body).ok_or_else(|| "NameHasOwner reply was empty".to_owned())
    }

    fn call(
        &mut self,
        call: &Call<'_>,
        body: &[u8],
        deadline: &Instant,
    ) -> Result<RawMessage, String> {
        self.serial = self.serial.wrapping_add(1).max(1);
        let serial = self.serial;
        let fields = message_fields(
            call.destination,
            call.path,
            call.interface,
            call.member,
            call.signature,
        );
        let bytes = encode_message(1, serial, &fields, body);
        arm(&mut self.stream, *deadline);
        self.stream
            .write_all(&bytes)
            .map_err(|err| err.to_string())?;
        self.stream.flush().map_err(|err| err.to_string())?;
        for _ in 0..32 {
            let msg = read_message(&mut self.stream, *deadline)?;
            if msg.reply_serial != Some(serial) {
                continue;
            }
            if msg.kind == 3 {
                let detail = read_string_at(&msg.body, 0)
                    .map(|(text, _)| text)
                    .unwrap_or_default();
                let name = if msg.error_name.is_empty() {
                    "D-Bus error".to_owned()
                } else {
                    msg.error_name
                };
                return Err(if detail.is_empty() {
                    name
                } else {
                    format!("{name}: {detail}")
                });
            }
            return Ok(msg);
        }
        Err("D-Bus reply did not arrive".to_owned())
    }
}

fn system_bus_path() -> PathBuf {
    std::env::var("DBUS_SYSTEM_BUS_ADDRESS")
        .ok()
        .and_then(|addr| {
            addr.split(',')
                .find_map(|part| part.strip_prefix("unix:path=").map(PathBuf::from))
        })
        .unwrap_or_else(|| PathBuf::from("/run/dbus/system_bus_socket"))
}

fn authenticate(stream: &mut UnixStream, deadline: Instant) -> Result<(), String> {
    let uid = effective_uid();
    let command = format!("AUTH EXTERNAL {}\r\n", hex_encode(&uid.to_string()));
    arm(stream, deadline);
    stream.write_all(b"\0").map_err(|err| err.to_string())?;
    stream
        .write_all(command.as_bytes())
        .map_err(|err| err.to_string())?;
    stream.flush().map_err(|err| err.to_string())?;
    let line = read_auth_line(stream, deadline)?;
    if !line.starts_with("OK") {
        return Err(format!("D-Bus auth failed: {line}"));
    }
    stream
        .write_all(b"BEGIN\r\n")
        .map_err(|err| err.to_string())?;
    stream.flush().map_err(|err| err.to_string())?;
    Ok(())
}

fn effective_uid() -> u32 {
    let Ok(text) = fs::read_to_string("/proc/self/status") else {
        return 0;
    };
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("Uid:") else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let _real = parts.next();
        return parts
            .next()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
    }
    0
}

fn hex_encode(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        out.push_str(&format!("{byte:02x}"));
        out
    })
}

fn read_auth_line(stream: &mut UnixStream, deadline: Instant) -> Result<String, String> {
    let mut buf = Vec::new();
    let mut byte = [0_u8; 1];
    loop {
        if Instant::now() >= deadline {
            return Err("D-Bus auth timed out".to_owned());
        }
        arm(stream, deadline);
        match stream.read(&mut byte) {
            Ok(0) => return Err("D-Bus closed during auth".to_owned()),
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) => buf.push(byte[0]),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err)
                if err.kind() == io::ErrorKind::WouldBlock
                    || err.kind() == io::ErrorKind::TimedOut => {}
            Err(err) => return Err(err.to_string()),
        }
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    String::from_utf8(buf).map_err(|_err| "D-Bus auth was not text".to_owned())
}

fn arm(stream: &mut UnixStream, deadline: Instant) {
    let left = deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(1));
    let _ = stream.set_read_timeout(Some(left));
    let _ = stream.set_write_timeout(Some(left));
}

fn message_fields(
    dest: &str,
    path: &str,
    interface: &str,
    member: &str,
    body_sig: &str,
) -> Vec<u8> {
    let mut fields = Vec::new();
    push_field_text(&mut fields, 1, "o", path);
    push_field_text(&mut fields, 6, "s", dest);
    push_field_text(&mut fields, 2, "s", interface);
    push_field_text(&mut fields, 3, "s", member);
    if !body_sig.is_empty() {
        push_field_text(&mut fields, 8, "g", body_sig);
    }
    fields
}

fn push_field_text(fields: &mut Vec<u8>, code: u8, sig: &str, value: &str) {
    pad(fields, 8);
    fields.push(code);
    push_signature(fields, sig);
    if sig == "g" {
        push_signature(fields, value);
    } else {
        write_string(fields, value);
    }
}

fn encode_message(kind: u8, serial: u32, fields: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + fields.len() + body.len() + 8);
    out.push(b'l');
    out.push(kind);
    out.push(0);
    out.push(1);
    let body_len = u32::try_from(body.len()).unwrap_or(u32::MAX);
    out.extend(body_len.to_le_bytes());
    out.extend(serial.to_le_bytes());
    let fields_len = u32::try_from(fields.len()).unwrap_or(u32::MAX);
    out.extend(fields_len.to_le_bytes());
    out.extend(fields);
    pad(&mut out, 8);
    out.extend(body);
    out
}

fn pad(buf: &mut Vec<u8>, align: usize) {
    while !buf.len().is_multiple_of(align) {
        buf.push(0);
    }
}

fn write_u32(buf: &mut Vec<u8>, value: u32) {
    pad(buf, 4);
    buf.extend(value.to_le_bytes());
}

fn write_string(buf: &mut Vec<u8>, value: &str) {
    pad(buf, 4);
    let len = u32::try_from(value.len()).unwrap_or(u32::MAX);
    buf.extend(len.to_le_bytes());
    buf.extend(value.as_bytes());
    buf.push(0);
}

fn push_signature(buf: &mut Vec<u8>, sig: &str) {
    let len = u8::try_from(sig.len()).unwrap_or(u8::MAX);
    buf.push(len);
    buf.extend(sig.as_bytes());
    buf.push(0);
}

fn read_message(stream: &mut UnixStream, deadline: Instant) -> Result<RawMessage, String> {
    let mut head = [0_u8; 16];
    read_exact(stream, &mut head, deadline)?;
    if head[0] != b'l' {
        return Err("unexpected D-Bus endianness".to_owned());
    }
    let body_len = usize_from_u32(u32::from_le_bytes(copy4(&head[4..8])?))?;
    let fields_len = usize_from_u32(u32::from_le_bytes(copy4(&head[12..16])?))?;
    if body_len > 1_000_000 || fields_len > 1_000_000 {
        return Err("D-Bus message is too large".to_owned());
    }
    let mut fields = vec![0_u8; fields_len];
    if fields_len > 0 {
        read_exact(stream, &mut fields, deadline)?;
    }
    let consumed = 16 + fields_len;
    let pad_len = (8 - (consumed % 8)) % 8;
    if pad_len > 0 {
        let mut padding = vec![0_u8; pad_len];
        read_exact(stream, &mut padding, deadline)?;
    }
    let mut body = vec![0_u8; body_len];
    if body_len > 0 {
        read_exact(stream, &mut body, deadline)?;
    }
    let info = parse_fields(&fields)?;
    Ok(RawMessage {
        kind: head[1],
        signature: info.signature,
        error_name: info.error_name,
        reply_serial: info.reply_serial,
        body,
    })
}

struct FieldInfo {
    signature: String,
    error_name: String,
    reply_serial: Option<u32>,
}

fn parse_fields(data: &[u8]) -> Result<FieldInfo, String> {
    let mut index = 0_usize;
    let mut info = FieldInfo {
        signature: String::new(),
        error_name: String::new(),
        reply_serial: None,
    };
    while index < data.len() {
        index = align_up(index, 8);
        if index >= data.len() {
            break;
        }
        let code = data[index];
        index += 1;
        let (sig, next) = read_signature(data, index)?;
        let (value, next) = take_field_value(data, next, &sig)?;
        index = next;
        match code {
            4 => {
                if let FieldValue::Text(text) = value {
                    info.error_name = text;
                }
            }
            5 => {
                if let FieldValue::Number(number) = value {
                    info.reply_serial = Some(number);
                }
            }
            8 => {
                if let FieldValue::Text(text) = value {
                    info.signature = text;
                }
            }
            _ => {}
        }
    }
    Ok(info)
}

enum FieldValue {
    Text(String),
    Number(u32),
}

fn take_field_value(data: &[u8], index: usize, sig: &str) -> Result<(FieldValue, usize), String> {
    match sig {
        "g" => {
            let (text, next) = read_signature(data, index)?;
            Ok((FieldValue::Text(text), next))
        }
        "s" | "o" => {
            let (text, next) = read_string_at(data, index)?;
            Ok((FieldValue::Text(text), next))
        }
        "u" => {
            let index = align_up(index, 4);
            let number = read_u32(data, index)?;
            Ok((FieldValue::Number(number), index + 4))
        }
        _ => Err(format!("unsupported D-Bus header type {sig}")),
    }
}

fn read_exact(stream: &mut UnixStream, buf: &mut [u8], deadline: Instant) -> Result<(), String> {
    let mut got = 0;
    while got < buf.len() {
        if Instant::now() >= deadline {
            return Err("D-Bus timed out".to_owned());
        }
        arm(stream, deadline);
        match stream.read(&mut buf[got..]) {
            Ok(0) => return Err("D-Bus connection closed".to_owned()),
            Ok(n) => got += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err)
                if err.kind() == io::ErrorKind::WouldBlock
                    || err.kind() == io::ErrorKind::TimedOut => {}
            Err(err) => return Err(err.to_string()),
        }
    }
    Ok(())
}

fn read_string_at(data: &[u8], index: usize) -> Result<(String, usize), String> {
    let index = align_up(index, 4);
    let len = usize_from_u32(read_u32(data, index)?)?;
    let start = index + 4;
    let end = start + len;
    let bytes = data
        .get(start..end)
        .ok_or_else(|| "short D-Bus string".to_owned())?;
    let text = String::from_utf8_lossy(bytes).into_owned();
    Ok((text, end + 1))
}

fn read_signature(data: &[u8], index: usize) -> Result<(String, usize), String> {
    let len = usize::from(
        *data
            .get(index)
            .ok_or_else(|| "short D-Bus signature".to_owned())?,
    );
    let start = index + 1;
    let end = start + len;
    let bytes = data
        .get(start..end)
        .ok_or_else(|| "short D-Bus signature".to_owned())?;
    let text = String::from_utf8_lossy(bytes).into_owned();
    Ok((text, end + 1))
}

fn read_u32(data: &[u8], index: usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(copy4(
        data.get(index..index + 4)
            .ok_or_else(|| "short D-Bus value".to_owned())?,
    )?))
}

fn read_bool(body: &[u8]) -> Option<bool> {
    let index = align_up(0, 4);
    let number = read_u32(body, index).ok()?;
    Some(number != 0)
}

fn variant_path(body: &[u8]) -> Option<String> {
    let (sig, index) = read_signature(body, 0).ok()?;
    if sig == "o" || sig == "s" {
        read_string_at(body, index).ok().map(|(text, _)| text)
    } else {
        None
    }
}

fn variant_f64(body: &[u8]) -> Option<f64> {
    let (sig, index) = read_signature(body, 0).ok()?;
    match sig.as_str() {
        "d" => {
            let index = align_up(index, 8);
            let bytes: [u8; 8] = body.get(index..index + 8)?.try_into().ok()?;
            Some(f64::from_le_bytes(bytes))
        }
        "u" => {
            let index = align_up(index, 4);
            Some(f64::from(read_u32(body, index).ok()?))
        }
        _ => None,
    }
}

fn copy4(bytes: &[u8]) -> Result<[u8; 4], String> {
    bytes
        .try_into()
        .map_err(|_err| "short D-Bus value".to_owned())
}

fn usize_from_u32(value: u32) -> Result<usize, String> {
    usize::try_from(value).map_err(|_err| "D-Bus length does not fit".to_owned())
}

fn align_up(index: usize, align: usize) -> usize {
    let mis = index % align;
    if mis == 0 {
        index
    } else {
        index + (align - mis)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_permission_defaults_off_and_round_trips() {
        let dir = tempfile::tempdir().expect("temp");
        assert!(!is_granted(dir.path()));
        assert!(current_location(dir.path()).expect("ungranted").is_none());

        set_granted(dir.path(), true).expect("grant");
        assert!(is_granted(dir.path()));
        let saved: LocationPermission = serde_json::from_str(
            &fs::read_to_string(dir.path().join(PERMISSION_FILE)).expect("file"),
        )
        .expect("json");
        assert!(saved.granted);

        set_granted(dir.path(), false).expect("revoke");
        assert!(!is_granted(dir.path()));

        fs::write(dir.path().join(PERMISSION_FILE), "{").expect("break");
        assert!(!is_granted(dir.path()));
    }

    #[test]
    fn location_status_serializes_geoclue_fields() {
        let dir = tempfile::tempdir().expect("temp");
        let report = status(dir.path());
        assert!(!report.granted);
        let value = serde_json::to_value(&report).expect("json");
        assert_eq!(value["granted"], false);
        assert!(value["geoclueAvailable"].is_boolean());
        let detail = value["detail"].as_str().expect("detail");
        if !report.geoclue_available {
            let expected = crate::update::geoclue_setup_command(crate::update::detect_distro());
            assert!(detail.contains(&expected), "unexpected detail: {detail}");
            assert!(detail.contains("sudo systemctl enable --now geoclue.service"));
        }
        set_granted(dir.path(), true).expect("grant");
        assert!(status(dir.path()).granted);
    }

    #[test]
    fn a_method_call_header_round_trips() {
        let fields = message_fields(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            "s",
        );
        let mut body = Vec::new();
        write_string(&mut body, "org.freedesktop.DBus");
        let bytes = encode_message(1, 2, &fields, &body);
        let fields_len =
            usize::try_from(u32::from_le_bytes(bytes[12..16].try_into().unwrap())).expect("length");
        let parsed = parse_fields(&bytes[16..16 + fields_len]).expect("fields");
        assert_eq!(parsed.signature, "s");
        let body_at = align_up(16 + fields_len, 8);
        let (text, _) = read_string_at(&bytes[body_at..], 0).expect("body");
        assert_eq!(text, "org.freedesktop.DBus");
    }

    #[test]
    fn variant_numbers_and_paths_decode() {
        let mut body = Vec::new();
        push_signature(&mut body, "d");
        pad(&mut body, 8);
        body.extend(f64::to_le_bytes(12.5));
        assert_eq!(variant_f64(&body), Some(12.5));

        let mut path = Vec::new();
        push_signature(&mut path, "o");
        write_string(&mut path, "/org/freedesktop/GeoClue2/Client/1/Location/0");
        assert_eq!(
            variant_path(&path).as_deref(),
            Some("/org/freedesktop/GeoClue2/Client/1/Location/0")
        );
    }

    #[test]
    fn the_system_bus_answers_name_has_owner_for_the_dbus_daemon() {
        if std::env::var_os("DBUS_SYSTEM_BUS_ADDRESS").is_none()
            && !Path::new("/run/dbus/system_bus_socket").exists()
        {
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut bus = Bus::connect(&deadline).expect("system bus");
        let owned = bus
            .name_has_owner("org.freedesktop.DBus", &deadline)
            .expect("NameHasOwner");
        assert!(owned);
    }
}
