import Foundation

@main
enum IosSwiftUnit {
  static func main() {
    var failed = 0
    func check(_ name: String, _ ok: Bool) {
      if ok {
        print("ok \(name)")
      } else {
        failed += 1
        print("FAIL \(name)")
      }
    }

    // ActiveBlocks: field 1 repeated ActiveBlock; inner 2=key, 7=kind, 3=title, 4=reason.
    var block = Data()
    writeString(&block, 2, "instagram")
    writeString(&block, 3, "Social apps")
    writeString(&block, 4, "Social apps stay closed.")
    writeString(&block, 7, "app")
    var host = Data()
    writeString(&host, 2, "youtube.com")
    writeString(&host, 7, "host")
    var blocks = Data()
    writeMessage(&blocks, 1, block)
    writeMessage(&blocks, 1, host)
    check("active app keys", ProtoWalk.activeAppKeys(blocks) == ["instagram"])
    check(
      "shield explanation",
      ProtoWalk.activeBlockExplanation(blocks).contains("Social apps stay closed.: instagram"))

    // PolicyPush with one enabled host flow.
    var select = Data()
    writeString(&select, 2, "host")
    writeString(&select, 3, "YouTube.com")
    var flow = Data()
    writeBool(&flow, 6, true)
    writeMessage(&flow, 10, select)
    var push = Data()
    writeInt64(&push, 1, 9)
    writeMessage(&push, 2, flow)
    let parsed = ProtoWalk.policyPushHosts(push)
    check("projection revision", parsed.revision == 9)
    check("projection hosts", parsed.hosts == ["youtube.com"])

    let blocker = String(data: IosContentBlocker.json(hosts: parsed.hosts), encoding: .utf8) ?? ""
    check("content blocker host", blocker.contains("youtube.com"))
    check("content blocker block", blocker.contains("block"))
    let empty = String(data: IosContentBlocker.json(hosts: []), encoding: .utf8) ?? ""
    check("empty blocker reload", empty.contains("ignore-previous-rules"))

    let now: Int64 = 1_700_000_000_000
    check("fresh heartbeat", IosHeartbeat.isFresh(stamp: now - 1_000, nowMs: now))
    check("stale heartbeat", !IosHeartbeat.isFresh(stamp: now - 120_000, nowMs: now))
    check("missing heartbeat", !IosHeartbeat.isFresh(stamp: 0, nowMs: now))

    let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(
      "lockin-ios-unit-\(UUID().uuidString)", isDirectory: true)
    try! FileManager.default.createDirectory(at: tmp, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: tmp) }

    check("missing bundle", TunnelFilesIos.loadBundle(from: [tmp]).isEmpty)
    LockInKeychain.delete(LockInKeychain.seedAccount)
    check("missing seed", TunnelFilesIos.loadSeed(from: tmp) == nil)
    try! Data([0, 1, 2]).write(to: tmp.appendingPathComponent(TunnelFilesIos.seedName))
    check("short seed rejected", TunnelFilesIos.loadSeed(from: tmp) == nil)
    try! Data(repeating: 0, count: 32).write(to: tmp.appendingPathComponent(TunnelFilesIos.seedName))
    check("zero seed rejected", TunnelFilesIos.loadSeed(from: tmp) == nil)
    let seed = Data((1...32).map { UInt8($0) })
    try! seed.write(to: tmp.appendingPathComponent(TunnelFilesIos.seedName))
    check("real seed loads", TunnelFilesIos.loadSeed(from: tmp) == seed)

    let bundle = Data([0x0a, 0x01, 0x02])
    try! bundle.write(to: tmp.appendingPathComponent(TunnelFilesIos.bundleName))
    check("bundle loads", TunnelFilesIos.loadBundle(from: [tmp]) == bundle)

    let stampURL = tmp.appendingPathComponent("safari-heartbeat")
    try! "\(now - 5_000)".write(to: stampURL, atomically: true, encoding: .utf8)
    check("heartbeat file", IosHeartbeat.newest(in: [stampURL]) == now - 5_000)

    if failed > 0 {
      fputs("\(failed) failed\n", stderr)
      exit(1)
    }
    print("ios-swift-unit: ok")
  }

  static func writeBool(_ out: inout Data, _ field: Int, _ value: Bool) {
    writeKey(&out, field, 0)
    out.append(value ? 1 : 0)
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

  static func writeKey(_ out: inout Data, _ field: Int, _ wire: Int) {
    writeVarint(&out, UInt64((field << 3) | wire))
  }

  static func writeVarint(_ out: inout Data, _ value: UInt64) {
    var v = value
    while v >= 0x80 {
      out.append(UInt8(v & 0x7f) | 0x80)
      v >>= 7
    }
    out.append(UInt8(v))
  }
}
