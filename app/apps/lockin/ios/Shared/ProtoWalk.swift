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
