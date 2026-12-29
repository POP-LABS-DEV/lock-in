import DeviceActivity
import FamilyControls
import Foundation
import ManagedSettings

final class DeviceActivityMonitorExtension: DeviceActivityMonitor {
  private let store = ManagedSettingsStore(named: .init("lockin"))

  override func intervalDidStart(for activity: DeviceActivityName) {
    super.intervalDidStart(for: activity)
    reapplyShields()
  }

  override func intervalDidEnd(for activity: DeviceActivityName) {
    super.intervalDidEnd(for: activity)
  }

  override func eventDidReachThreshold(
    _ event: DeviceActivityEvent.Name, activity: DeviceActivityName
  ) {
    super.eventDidReachThreshold(event, activity: activity)
    noteUsage(event: event)
    reapplyShields()
  }

  private func reapplyShields() {
    let tokens = shieldedTokens()
    if tokens.isEmpty {
      store.shield.applications = nil
      return
    }
    store.shield.applications = tokens
  }

  private func shieldedTokens() -> Set<ApplicationToken> {
    let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: "group.chrisalexanderpop.lockin.app")
    let urls = [
      group?.appendingPathComponent("shield-apply.json"),
      group?.appendingPathComponent("lockin/shield-apply.json"),
    ].compactMap { $0 }
    for url in urls {
      guard let data = try? Data(contentsOf: url),
        let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
        let encoded = json["tokens"] as? [String]
      else { continue }
      var tokens = Set<ApplicationToken>()
      for item in encoded {
        guard let raw = Data(base64Encoded: item),
          let token = try? JSONDecoder().decode(ApplicationToken.self, from: raw)
        else { continue }
        tokens.insert(token)
      }
      return tokens
    }
    return []
  }

  private func noteUsage(event: DeviceActivityEvent.Name) {
    let key = event.rawValue
    guard !key.isEmpty, key != "lockin.quota" else { return }
    UsageStoreIos.noteThreshold(selector: key, minutes: 1)
  }
}
