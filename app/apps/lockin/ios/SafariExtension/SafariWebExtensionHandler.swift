import Foundation
import SafariServices

/// Applies the host projection written by the app. This handler does not decide policy.
final class SafariWebExtensionHandler: NSObject, NSExtensionRequestHandling {
  func beginRequest(with context: NSExtensionContext) {
    let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: "group.chrisalexanderpop.lockin.app")
    let projectionURL = group?.appendingPathComponent("safari-projection.pb")
    let projection = (try? Data(contentsOf: projectionURL ?? URL(fileURLWithPath: "/dev/null"))) ?? Data()
    let parsed = ProtoWalk.policyPushHosts(projection)
    if let group {
      let stamp = String(Int64(Date().timeIntervalSince1970 * 1000))
      writeProtectedHeartbeat(stamp, to: group.appendingPathComponent("safari-heartbeat"))
      try? FileManager.default.createDirectory(
        at: group.appendingPathComponent("lockin"), withIntermediateDirectories: true)
      writeProtectedHeartbeat(stamp, to: group.appendingPathComponent("lockin/safari-heartbeat"))
    }
    let item = context.inputItems.first as? NSExtensionItem
    let message = item?.userInfo?[SFExtensionMessageKey] as? [String: Any]
    let type = message?["type"] as? String ?? "projection"
    var reply: [String: Any] = [
      "revision": parsed.revision,
      "hosts": parsed.hosts,
    ]
    if type == "check" {
      let host = (message?["host"] as? String ?? "").lowercased()
      let blocked = parsed.hosts.contains { host == $0 || host.hasSuffix(".\($0)") }
      reply["blocked"] = blocked
      reply["reason"] = blocked ? "Lock-In blocked this site." : ""
    }
    let response = NSExtensionItem()
    response.userInfo = [SFExtensionMessageKey: reply]
    context.completeRequest(returningItems: [response], completionHandler: nil)
  }

  private func writeProtectedHeartbeat(_ stamp: String, to url: URL) {
    try? stamp.data(using: .utf8)?.write(
      to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    var values = URLResourceValues()
    values.isExcludedFromBackup = true
    var mutable = url
    try? mutable.setResourceValues(values)
  }
}
