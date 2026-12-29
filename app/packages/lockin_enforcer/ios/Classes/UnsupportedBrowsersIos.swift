import Foundation

/// Chrome and Firefox stay unsupported on iOS. Forget hides a row after the lock allows it.
enum UnsupportedBrowsersIos {
  static func rows() -> [UnsupportedBrowserRow] {
    let forgotten = forgottenIds()
    return SafariProjection.catalogUnsupported().filter { row in
      guard let id = row.appId else { return true }
      return !forgotten.contains(id)
    }
  }

  static func forget(appId: String, nowUnixMs: Int64) throws {
    if protectionOn() {
      throw PigeonError(
        code: "EDIT_CHALLENGE",
        message: "Forgetting an unsupported browser waits for Device Protection.",
        details: nil)
    }
    var ids = forgottenIds()
    ids.insert(appId)
    let data = try JSONEncoder().encode(Array(ids).sorted())
    try PolicyFiles.writeProtected(
      data, to: PolicyFiles.url("forgotten-unsupported-browsers.json"))
    _ = nowUnixMs
  }

  private static func forgottenIds() -> Set<String> {
    guard let data = try? Data(contentsOf: PolicyFiles.url("forgotten-unsupported-browsers.json")),
      let ids = try? JSONDecoder().decode([String].self, from: data)
    else {
      return []
    }
    return Set(ids)
  }

  private static func protectionOn() -> Bool {
    guard let dir = try? PolicyFiles.directory() else { return false }
    let url = URL(fileURLWithPath: dir).appendingPathComponent("policy_bundle.pb")
    guard let bundle = try? Data(contentsOf: url) else { return false }
    return ProtoWalk.commitmentIsOn(bundle)
  }
}
