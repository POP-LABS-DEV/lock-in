import Foundation

/// Minimal protobuf walker. Safari and Screen Time apply projections; they do not decide policy.
enum ProtoWalk {
  struct Field {
    var number: Int
    var wire: Int
    var varint: UInt64
    var bytes: Data
  }

  static func fields(_ data: Data) -> [Field] {
    var out: [Field] = []
    var i = data.startIndex
    while i < data.endIndex {
      guard let key = readVarint(data, &i) else { break }
      let number = Int(key >> 3)
      let wire = Int(key & 7)
      switch wire {
      case 0:
        guard let value = readVarint(data, &i) else { return out }
        out.append(Field(number: number, wire: wire, varint: value, bytes: Data()))
      case 1:
        guard data.distance(from: i, to: data.endIndex) >= 8 else { return out }
        let end = data.index(i, offsetBy: 8)
        out.append(Field(number: number, wire: wire, varint: 0, bytes: data[i..<end]))
        i = end
      case 2:
        guard let len = readVarint(data, &i) else { return out }
        guard let count = Int(exactly: len) else { return out }
        guard data.distance(from: i, to: data.endIndex) >= count else { return out }
        let end = data.index(i, offsetBy: count)
        out.append(Field(number: number, wire: wire, varint: 0, bytes: Data(data[i..<end])))
        i = end
      case 5:
        guard data.distance(from: i, to: data.endIndex) >= 4 else { return out }
        let end = data.index(i, offsetBy: 4)
        out.append(Field(number: number, wire: wire, varint: 0, bytes: data[i..<end]))
        i = end
      default:
        return out
      }
    }
    return out
  }

  static func string(_ field: Field) -> String {
    String(data: field.bytes, encoding: .utf8) ?? ""
  }

  static func double(_ field: Field) -> Double {
    guard field.bytes.count == 8 else { return 0 }
    var value = 0.0
    _ = withUnsafeMutableBytes(of: &value) { dest in
      field.bytes.copyBytes(to: dest)
    }
    return value
  }

  struct PlaceFix {
    var id: String
    var latitude: Double
    var longitude: Double
    var radiusMeters: Int
  }

  struct DrivingKnobs {
    var capKmh: Int
    var graceKmh: Int
    var tripOnKmh: Int
    var tripOffKmh: Int
    var tripOffMinutes: Int
    var manualTrip: Int
    var passengerMode: Bool
  }

  /// Saved places from `PolicyBundle.context` (field 20).
  static func places(from bundle: Data) -> [PlaceFix] {
    var context = Data()
    for field in fields(bundle) where field.number == 20 {
      context = field.bytes
    }
    var out: [PlaceFix] = []
    for field in fields(context) where field.number == 1 {
      var place = PlaceFix(id: "", latitude: 0, longitude: 0, radiusMeters: 0)
      for inner in fields(field.bytes) {
        if inner.number == 1 { place.id = string(inner) }
        if inner.number == 3 { place.latitude = double(inner) }
        if inner.number == 4 { place.longitude = double(inner) }
        if inner.number == 5 { place.radiusMeters = Int(inner.varint) }
      }
      if !place.id.isEmpty { out.append(place) }
    }
    return out
  }

  /// Driving knobs from `PolicyBundle.driving` (field 23). Zero means the product default.
  static func drivingKnobs(from bundle: Data) -> DrivingKnobs {
    var raw = DrivingKnobs(
      capKmh: 120, graceKmh: 10, tripOnKmh: 25, tripOffKmh: 5, tripOffMinutes: 3,
      manualTrip: 0, passengerMode: false)
    var driving = Data()
    for field in fields(bundle) where field.number == 23 {
      driving = field.bytes
    }
    for field in fields(driving) {
      if field.number == 1 && field.varint != 0 { raw.capKmh = Int(field.varint) }
      if field.number == 2 && field.varint != 0 { raw.graceKmh = Int(field.varint) }
      if field.number == 6 && field.varint != 0 { raw.tripOnKmh = Int(field.varint) }
      if field.number == 7 && field.varint != 0 { raw.tripOffKmh = Int(field.varint) }
      if field.number == 8 && field.varint != 0 { raw.tripOffMinutes = Int(field.varint) }
      if field.number == 10 { raw.manualTrip = Int(field.varint) }
      if field.number == 11 { raw.passengerMode = field.varint != 0 }
    }
    return raw
  }

  /// Saved Wi-Fi SSIDs from `PolicyBundle.context.networks`.
  static func savedWifiSsids(from bundle: Data) -> Set<String> {
    var context = Data()
    for field in fields(bundle) where field.number == 20 {
      context = field.bytes
    }
    var out = Set<String>()
    for field in fields(context) where field.number == 2 {
      for inner in fields(field.bytes) where inner.number == 3 {
        let ssid = string(inner).trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if !ssid.isEmpty { out.insert(ssid) }
      }
    }
    return out
  }

  /// Hosts named by a `PolicyPush` projection from `browser_policy_projection`.
  static func policyPushHosts(_ data: Data) -> (revision: Int64, hosts: [String]) {
    var revision: Int64 = 0
    var hosts = Set<String>()
    for field in fields(data) {
      switch field.number {
      case 1:
        revision = Int64(bitPattern: field.varint)
      case 2:
        collectFlowHosts(field.bytes, into: &hosts)
      case 8:
        collectServiceHosts(field.bytes, into: &hosts)
      case 9:
        collectPackHosts(field.bytes, into: &hosts)
      default:
        break
      }
    }
    return (revision, hosts.sorted())
  }

  /// Live `NetworkPolicy` from `PolicyBundle.network` (field 8).
  static func networkPolicy(from bundle: Data) -> Data? {
    for field in fields(bundle) where field.number == 8 && !field.bytes.isEmpty {
      return field.bytes
    }
    return nil
  }

  /// Encoded `NetworkProtections` for the active commitment level.
  static func networkProtections(from bundle: Data) -> Data {
    var commitment = Data()
    for field in fields(bundle) where field.number == 4 {
      commitment = field.bytes
    }
    guard !commitment.isEmpty else { return Data() }
    var active = ""
    var levels: [Data] = []
    for field in fields(commitment) {
      if field.number == 1 { levels.append(field.bytes) }
      if field.number == 2 { active = string(field) }
    }
    guard !active.isEmpty && active != "off" else { return Data() }
    for level in levels {
      var id = ""
      var protections = Data()
      for field in fields(level) {
        if field.number == 1 { id = string(field) }
        if field.number == 5 { protections = field.bytes }
      }
      guard id == active else { continue }
      for field in fields(protections) where field.number == 3 {
        return field.bytes
      }
    }
    return Data()
  }

  /// Full VPN, inspect unresolved, parse QUIC Initial, AdGuard DoH forwarder.
  static func defaultFullVpnPolicy() -> Data {
    var resolver = Data()
    ProtoWire.writeString(&resolver, 1, "https://dns.adguard-dns.com/dns-query")
    ProtoWire.writeInt32(&resolver, 2, 30)
    ProtoWire.writeString(&resolver, 3, "203.0.113.10")
    var out = Data()
    ProtoWire.writeInt32(&out, 1, 1)
    ProtoWire.writeMessage(&out, 3, resolver)
    ProtoWire.writeInt32(&out, 4, 1)
    ProtoWire.writeInt32(&out, 5, 1)
    return out
  }

  /// Rule titles and reasons from `ActiveBlocks`, for the Screen Time shield.
  static func activeBlockExplanation(_ data: Data) -> String {
    var lines: [String] = []
    for field in fields(data) where field.number == 1 {
      var title = ""
      var reason = ""
      var key = ""
      for inner in fields(field.bytes) {
        if inner.number == 2 { key = string(inner) }
        if inner.number == 3 { title = string(inner) }
        if inner.number == 4 { reason = string(inner) }
      }
      let rule = reason.isEmpty ? title : reason
      if rule.isEmpty { continue }
      if key.isEmpty {
        lines.append(rule)
      } else {
        lines.append("\(rule): \(key)")
      }
    }
    if lines.isEmpty { return "" }
    return lines.joined(separator: "\n")
  }

  /// App selectors named by `ActiveBlocks`.
  static func activeAppKeys(_ data: Data) -> [String] {
    var keys: [String] = []
    for field in fields(data) where field.number == 1 {
      var key = ""
      var kind = ""
      for inner in fields(field.bytes) {
        if inner.number == 2 { key = string(inner) }
        if inner.number == 7 { kind = string(inner) }
      }
      if key.isEmpty { continue }
      if kind.isEmpty || kind == "app" || kind == "app_list" || kind == "rule" {
        keys.append(key)
      }
    }
    return keys
  }

  static func enabledExtensionIds(_ bundle: Data) -> [String] {
    var ids: [String] = []
    for field in fields(bundle) where field.number == 5 {
      var enabled = false
      var manifest = Data()
      for inner in fields(field.bytes) {
        if inner.number == 1 { manifest = inner.bytes }
        if inner.number == 2 { enabled = inner.varint != 0 }
      }
      guard enabled else { continue }
      for inner in fields(manifest) where inner.number == 1 {
        let id = string(inner)
        if !id.isEmpty { ids.append(id) }
      }
    }
    return ids
  }

  static func bundleHasEnabledExtension(_ bundle: Data, id: String) -> Bool {
    enabledExtensionIds(bundle).contains(id)
  }

  static func commitmentIsOn(_ bundle: Data) -> Bool {
    for field in fields(bundle) where field.number == 4 {
      for inner in fields(field.bytes) where inner.number == 2 {
        let level = string(inner)
        return !level.isEmpty && level != "off"
      }
    }
    return false
  }

  private static func collectFlowHosts(_ data: Data, into hosts: inout Set<String>) {
    var enabled = false
    var selects: [Data] = []
    for field in fields(data) {
      if field.number == 6 { enabled = field.varint != 0 }
      if field.number == 10 { selects.append(field.bytes) }
    }
    guard enabled else { return }
    for select in selects {
      var kind = ""
      var key = ""
      for field in fields(select) {
        if field.number == 2 { kind = string(field) }
        if field.number == 3 { key = string(field) }
      }
      let host = key.lowercased()
      if host.contains(".") && (kind.isEmpty || kind == "host" || kind == "site" || kind == "domain")
      {
        hosts.insert(host)
      }
    }
  }

  private static func collectPackHosts(_ data: Data, into hosts: inout Set<String>) {
    for field in fields(data) where field.number == 3 {
      let host = string(field).lowercased()
      if !host.isEmpty { hosts.insert(host) }
    }
  }

  private static func collectServiceHosts(_ data: Data, into hosts: inout Set<String>) {
    for field in fields(data) where field.number == 2 || field.number == 3 {
      let host = string(field).lowercased()
      if !host.isEmpty { hosts.insert(host) }
    }
  }

  private static func readVarint(_ data: Data, _ i: inout Data.Index) -> UInt64? {
    var shift: UInt64 = 0
    var value: UInt64 = 0
    while i < data.endIndex {
      let byte = data[i]
      i = data.index(after: i)
      value |= UInt64(byte & 0x7f) << shift
      if byte & 0x80 == 0 { return value }
      shift += 7
      if shift > 63 { return nil }
    }
    return nil
  }
}
