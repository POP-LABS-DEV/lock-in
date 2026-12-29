import Foundation
import SafariServices
import UIKit

/// Writes the policy projection Safari applies. The extension is not a second policy engine.
enum SafariProjection {
  static let contentBlockerId = "chrisalexanderpop.lockin.app.ContentBlocker"

  static func publishFromStore() {
    guard let dir = try? PolicyFiles.directory() else { return }
    let bundleURL = URL(fileURLWithPath: dir).appendingPathComponent("policy_bundle.pb")
    let bundle = (try? Data(contentsOf: bundleURL)) ?? Data()
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    let projection = (try? UniFfi.browserPolicyProjection(bundle: bundle, nowUnixMs: now)) ?? Data()
    let parsed = ProtoWalk.policyPushHosts(projection)
    let blocker = IosContentBlocker.json(hosts: parsed.hosts)
    try? PolicyFiles.writeProtected(
      projection, to: URL(fileURLWithPath: dir).appendingPathComponent("safari-projection.pb"))
    try? PolicyFiles.writeProtected(
      blocker, to: URL(fileURLWithPath: dir).appendingPathComponent("content-blocker.json"))
    if let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    {
      try? PolicyFiles.writeProtected(
        projection, to: group.appendingPathComponent("safari-projection.pb"))
      try? PolicyFiles.writeProtected(
        blocker, to: group.appendingPathComponent("content-blocker.json"))
      try? PolicyFiles.writeProtected(bundle, to: group.appendingPathComponent("policy_bundle.pb"))
      try? FileManager.default.createDirectory(
        at: group.appendingPathComponent("lockin"), withIntermediateDirectories: true)
      PolicyFiles.excludeFromBackup(group.appendingPathComponent("lockin"))
      try? PolicyFiles.writeProtected(
        projection, to: group.appendingPathComponent("lockin/safari-projection.pb"))
      try? PolicyFiles.writeProtected(
        blocker, to: group.appendingPathComponent("lockin/content-blocker.json"))
    }
    reloadContentBlocker()
  }

  static func reloadContentBlocker() {
    SFContentBlockerManager.reloadContentBlocker(withIdentifier: contentBlockerId) { _ in }
  }

  static func registrations() -> Data {
    let stamp = heartbeat()
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    return ProtoWire.browserRegistrations(
      safariConnected: IosHeartbeat.isFresh(stamp: stamp, nowMs: now),
      heartbeatUnixMs: stamp)
  }

  static func capabilities(appId: String) -> Data {
    ProtoWire.capabilityReport(appId: appId, version: "1.0")
  }

  static func hasBundledExtension() -> Bool {
    guard let plugins = Bundle.main.builtInPlugInsURL else { return false }
    let safari = plugins.appendingPathComponent("SafariExtension.appex")
    let blocker = plugins.appendingPathComponent("ContentBlocker.appex")
    return FileManager.default.fileExists(atPath: safari.path)
      || FileManager.default.fileExists(atPath: blocker.path)
  }

  static func exportBundledExtension() -> String {
    "The Safari extension is already inside Lock-In. Turn it on in Settings, Safari, Extensions."
  }

  static func openBundledExtension() -> Bool {
    guard let url = URL(string: UIApplication.openSettingsURLString) else { return false }
    UIApplication.shared.open(url)
    return true
  }

  static func catalogUnsupported() -> [UnsupportedBrowserRow] {
    [
      UnsupportedBrowserRow(appId: "com.google.chrome.ios", reason: "engine"),
      UnsupportedBrowserRow(appId: "org.mozilla.ios.Firefox", reason: "engine"),
    ]
  }

  static func unsupportedBrowsers() -> [UnsupportedBrowserRow] {
    UnsupportedBrowsersIos.rows()
  }

  static func noteHeartbeat() {
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    try? PolicyFiles.writeProtected(String(now), to: PolicyFiles.url("safari-heartbeat"))
    if let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    {
      try? PolicyFiles.writeProtected(
        String(now), to: group.appendingPathComponent("safari-heartbeat"))
    }
  }

  static func heartbeat() -> Int64 {
    let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    let urls = [
      try? PolicyFiles.url("safari-heartbeat"),
      group?.appendingPathComponent("safari-heartbeat"),
      group?.appendingPathComponent("lockin/safari-heartbeat"),
    ].compactMap { $0 }
    return IosHeartbeat.newest(in: urls)
  }

  static func contentBlockerJSON(hosts: [String]) -> Data {
    IosContentBlocker.json(hosts: hosts)
  }
}
