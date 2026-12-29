import Foundation

/// Opens this process's netcore session with the real device key and the live
/// policy bundle from the App Group. The packet tunnel is a different process
/// and opens its own session from the same files.
enum NetworkSessionIos {
  private static var opened = false
  private static let lock = NSLock()

  static func isOpen() -> Bool {
    lock.lock()
    defer { lock.unlock() }
    return opened
  }

  @discardableResult
  static func ensure() throws -> Bool {
    lock.lock()
    defer { lock.unlock() }
    let dir = try PolicyFiles.directory()
    let bundle = loadBundle(dir: dir)
    if !opened {
      let policy = ProtoWalk.networkPolicy(from: bundle) ?? ProtoWalk.defaultFullVpnPolicy()
      let protections = ProtoWalk.networkProtections(from: bundle)
      try UniFfi.netOpen(
        publicKey: DeviceSigningKeyIos.publicKey(),
        policy: policy,
        protections: protections)
      UniFfi.netSetBlockedLogDir(dir: dir)
      opened = true
      TunnelStoreIos.restoreIntoCore(nowUnixMs: nowMs())
    }
    if !bundle.isEmpty {
      let context = UsageStoreIos.evalContextUsage()
      try UniFfi.netApplyBundleWithContext(bundle: bundle, context: context)
    }
    return true
  }

  static func applyLiveBundle() {
    guard opened else { return }
    guard let dir = try? PolicyFiles.directory() else { return }
    let bundle = loadBundle(dir: dir)
    guard !bundle.isEmpty else { return }
    try? UniFfi.netApplyBundleWithContext(bundle: bundle, context: UsageStoreIos.evalContextUsage())
    TunnelStoreIos.restoreIntoCore(nowUnixMs: nowMs())
  }

  static func loadBundle(dir: String) -> Data {
    let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    let directories = [
      URL(fileURLWithPath: dir),
      group,
      group?.appendingPathComponent("lockin"),
    ].compactMap { $0 }
    return TunnelFilesIos.loadBundle(from: directories)
  }

  static func nowMs() -> Int64 { Int64(Date().timeIntervalSince1970 * 1000) }
}

enum TunnelStateIos {
  static let fileName = "tunnel-state.json"

  static func write(running: Bool, note: String) {
    let payload: [String: Any] = [
      "running": running,
      "note": note,
      "at": Int64(Date().timeIntervalSince1970 * 1000),
    ]
    guard let data = try? JSONSerialization.data(withJSONObject: payload) else { return }
    if let url = try? PolicyFiles.url(fileName) {
      try? PolicyFiles.writeProtected(data, to: url)
    }
    if let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    {
      try? PolicyFiles.writeProtected(data, to: group.appendingPathComponent(fileName))
      try? PolicyFiles.writeProtected(
        data, to: group.appendingPathComponent("lockin").appendingPathComponent(fileName))
    }
  }

  static func read() -> (running: Bool, note: String) {
    let urls = [
      try? PolicyFiles.url(fileName),
      FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: LockInIds.appGroup)?
        .appendingPathComponent(fileName),
    ].compactMap { $0 }
    for url in urls {
      guard let data = try? Data(contentsOf: url),
        let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
      else { continue }
      return (json["running"] as? Bool ?? false, json["note"] as? String ?? "")
    }
    return (false, "")
  }
}
