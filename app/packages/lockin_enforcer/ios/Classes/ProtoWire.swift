import Foundation

/// Minimal protobuf writer for the DeviceApi / Screen Time snapshots iOS returns.
enum ProtoWire {
  static func screenWatchUnavailable() -> Data {
    var out = Data()
    writeBool(&out, 1, true)
    writeString(&out, 4, "unavailable_on_ios")
    return out
  }

  static func evalContextNow() -> Data {
    var out = Data()
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    writeInt64(&out, 1, now)
    let offset = Int32(TimeZone.current.secondsFromGMT() / 60)
    writeInt32(&out, 2, offset)
    // PLATFORM_IOS = 5. Writing 4 would evaluate Mac-scoped flows on iPhone.
    writeInt32(&out, 17, 5)
    return out
  }

  static func deviceState(
    screenTime: Bool,
    vpn: Bool,
    safari: Bool,
    notifications: Bool,
    camera: Bool
  ) -> Data {
    var bits = Data()
    writeBool(&bits, 1, notifications)
    writeBool(&bits, 2, screenTime)
    // Screen Time is the iOS usage source. Leaving usage_access unset made the
    // Rules card say "Enable usage access", which is an Android permission.
    writeBool(&bits, 4, screenTime)
    writeBool(&bits, 5, safari)
    writeBool(&bits, 6, vpn)

    var provisioning = Data()
    provisioning.append(
      step(
        id: "screen_time",
        title: "Allow Screen Time",
        detail: "Family Controls lets Lock-In shield apps you pick. Apple does not expose other apps' screens.",
        done: screenTime))
    provisioning.append(
      step(
        id: "vpn",
        title: "Allow the Lock-In VPN",
        detail: "The packet tunnel sends traffic through Lock-In. Always-on VPN needs a supervised device.",
        done: vpn))
    provisioning.append(
      step(
        id: "safari",
        title: "Turn on the Safari extension",
        detail: "Safari is the browser Lock-In can filter. Chrome and Firefox on iOS cannot load this extension.",
        done: safari))
    provisioning.append(
      step(
        id: "notifications",
        title: "Allow notifications",
        detail: "Tells you when a limit is close and when a wait ends.",
        done: notifications))
    provisioning.append(
      step(
        id: "camera",
        title: "Allow the camera",
        detail: "QR pairing and QR unlock use the camera.",
        done: camera))

    var state = Data()
    writeMessage(&state, 1, provisioning)
    writeMessage(&state, 2, bits)
    writeBool(&state, 3, false)
    return state
  }

  static func installedApps(_ rows: [(String, String)]) -> Data {
    var out = Data()
    for (id, label) in rows {
      var app = Data()
      writeString(&app, 1, id)
      writeString(&app, 2, label)
      writeMessage(&out, 1, app)
    }
    return out
  }

  static func networkClientState(running: Bool, note: String, blocked: UInt32) -> Data {
    var health = Data()
    writeInt32(&health, 1, running ? 1 : 3)
    if !running {
      writeString(&health, 4, note.isEmpty ? "tunnel_stopped" : note)
    }
    var out = Data()
    writeMessage(&out, 3, health)
    writeBool(&out, 12, running)
    if !note.isEmpty {
      writeString(&out, 13, note)
    }
    writeUInt32(&out, 16, blocked)
    writeString(&out, 17, "stopped")
    return out
  }

  static func capabilityReport(appId: String, version: String) -> Data {
    var out = Data()
    writeString(&out, 1, version)
    writeBool(&out, 4, true)
    writeBool(&out, 5, true)
    _ = appId
    return out
  }

  static func signalBool(
    extensionId: String, signalId: String, key: String, value: Bool, at: Int64
  ) -> Data {
    signal(extensionId: extensionId, signalId: signalId, key: key, at: at) { payload in
      writeBool(&payload, 1, value)
    }
  }

  static func signalInt(
    extensionId: String, signalId: String, key: String, value: Int64, at: Int64
  ) -> Data {
    signal(extensionId: extensionId, signalId: signalId, key: key, at: at) { payload in
      writeInt64(&payload, 2, value)
    }
  }

  private static func signal(
    extensionId: String, signalId: String, key: String, at: Int64, value: (inout Data) -> Void
  ) -> Data {
    var payload = Data()
    value(&payload)
    var out = Data()
    writeString(&out, 1, extensionId)
    writeString(&out, 2, signalId)
    if !key.isEmpty { writeString(&out, 3, key) }
    writeMessage(&out, 4, payload)
    writeInt64(&out, 5, at)
    return out
  }

  static func browserRegistrations(safariConnected: Bool, heartbeatUnixMs: Int64 = 0) -> Data {
    var row = Data()
    writeString(&row, 1, "com.apple.mobilesafari")
    let status: Int32
    if safariConnected {
      status = 3
    } else if heartbeatUnixMs > 0 {
      status = 4
    } else {
      status = 1
    }
    writeInt32(&row, 3, status)
    if heartbeatUnixMs > 0 {
      writeInt64(&row, 5, heartbeatUnixMs)
    }
    writeInt32(&row, 7, 15)
    var out = Data()
    writeMessage(&out, 1, row)
    return out
  }

  private static func step(id: String, title: String, detail: String, done: Bool) -> Data {
    var step = Data()
    writeString(&step, 1, id)
    writeString(&step, 2, title)
    writeString(&step, 3, detail)
    writeInt32(&step, 4, done ? 2 : 1)
    var wrapped = Data()
    writeMessage(&wrapped, 1, step)
    return wrapped
  }

  static func writeBool(_ out: inout Data, _ field: Int, _ value: Bool) {
    writeKey(&out, field, 0)
    out.append(value ? 1 : 0)
  }

  static func writeInt32(_ out: inout Data, _ field: Int, _ value: Int32) {
    writeKey(&out, field, 0)
    writeVarint(&out, UInt64(UInt32(bitPattern: value)))
  }

  static func writeUInt32(_ out: inout Data, _ field: Int, _ value: UInt32) {
    writeKey(&out, field, 0)
    writeVarint(&out, UInt64(value))
  }

  static func writeInt64(_ out: inout Data, _ field: Int, _ value: Int64) {
    writeKey(&out, field, 0)
    writeVarint(&out, UInt64(bitPattern: value))
  }

  static func writeString(_ out: inout Data, _ field: Int, _ value: String) {
    writeBytes(&out, field, Data(value.utf8))
  }

  static func writeBytes(_ out: inout Data, _ field: Int, _ value: Data) {
    writeKey(&out, field, 2)
    writeVarint(&out, UInt64(value.count))
    out.append(value)
  }

  static func writeMessage(_ out: inout Data, _ field: Int, _ value: Data) {
    writeBytes(&out, field, value)
  }

  private static func writeKey(_ out: inout Data, _ field: Int, _ wire: Int) {
    writeVarint(&out, UInt64((field << 3) | wire))
  }

  private static func writeVarint(_ out: inout Data, _ value: UInt64) {
    var v = value
    while v >= 0x80 {
      out.append(UInt8(v & 0x7f) | 0x80)
      v >>= 7
    }
    out.append(UInt8(v))
  }
}
