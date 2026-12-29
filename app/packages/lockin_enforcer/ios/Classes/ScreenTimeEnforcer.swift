import DeviceActivity
import FamilyControls
import Flutter
import Foundation
import ManagedSettings
import UIKit

final class ScreenTimeEnforcer {
  static let shared = ScreenTimeEnforcer()
  private let store = ManagedSettingsStore(named: .init("lockin"))
  private let center = DeviceActivityCenter()

  var authorizationGranted: Bool {
    AuthorizationCenter.shared.authorizationStatus == .approved
  }

  func requestAuthorization() async -> Bool {
    do {
      try await AuthorizationCenter.shared.requestAuthorization(for: .individual)
      return authorizationGranted
    } catch {
      return false
    }
  }

  func applyFromStore() {
    guard authorizationGranted else {
      store.clearAllSettings()
      persistShieldState(tokens: [], explanation: "")
      return
    }
    let blocked = blockedAppKeys()
    let explanation = shieldExplanation()
    recordExplanation(explanation)
    var tokens = ShieldMapper.tokens(
      records: TokenStore.records(),
      blocked: blocked,
      catalog: ShieldMapper.catalogBundleIds())
    let selection = TokenStore.selection()
    if tokens.isEmpty && !blocked.isEmpty {
      tokens = selection.applicationTokens
    }
    persistShieldState(tokens: tokens, explanation: explanation)
    if tokens.isEmpty && selection.categoryTokens.isEmpty {
      store.shield.applications = nil
      store.shield.applicationCategories = nil
      return
    }
    store.shield.applications = tokens.isEmpty ? nil : tokens
    store.shield.applicationCategories =
      selection.categoryTokens.isEmpty || blocked.isEmpty
      ? nil
      : ShieldSettings.ActivityCategoryPolicy.specific(selection.categoryTokens)
    startDailyMonitor(tokens: tokens)
  }

  func usageCounters() -> [FlutterStandardTypedData] {
    UsageStoreIos.counters().map { FlutterStandardTypedData(bytes: $0) }
  }

  func explanation() -> String {
    (try? String(contentsOf: PolicyFiles.url("shield-explanation.txt"), encoding: .utf8))
      ?? "Lock-In blocked this app."
  }

  func recordExplanation(_ text: String) {
    let body = text.isEmpty ? "Lock-In blocked this app." : text
    try? PolicyFiles.writeProtected(body, to: PolicyFiles.url("shield-explanation.txt"))
    if let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    {
      try? PolicyFiles.writeProtected(
        body, to: group.appendingPathComponent("shield-explanation.txt"))
    }
  }

  private func blockedAppKeys() -> [String] {
    guard let blocks = activeBlocks() else { return [] }
    return ProtoWalk.activeAppKeys(blocks)
  }

  private func shieldExplanation() -> String {
    guard let blocks = activeBlocks() else { return "Lock-In blocked this app." }
    let text = ProtoWalk.activeBlockExplanation(blocks)
    return text.isEmpty ? "Lock-In blocked this app." : text
  }

  private func activeBlocks() -> Data? {
    guard let dir = try? PolicyFiles.directory() else { return nil }
    let bundleURL = URL(fileURLWithPath: dir).appendingPathComponent("policy_bundle.pb")
    guard let bundle = try? Data(contentsOf: bundleURL), !bundle.isEmpty else { return nil }
    return try? UniFfi.activeBlocks(bundle: bundle, context: UsageStoreIos.evalContextUsage())
  }

  private func persistShieldState(tokens: Set<ApplicationToken>, explanation: String) {
    let encoded = tokens.compactMap { try? JSONEncoder().encode($0) }
    let payload: [String: Any] = [
      "tokens": encoded.map { $0.base64EncodedString() },
      "explanation": explanation,
    ]
    guard let data = try? JSONSerialization.data(withJSONObject: payload) else { return }
    if let url = try? PolicyFiles.url("shield-apply.json") {
      try? PolicyFiles.writeProtected(data, to: url)
    }
    if let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    {
      try? PolicyFiles.writeProtected(data, to: group.appendingPathComponent("shield-apply.json"))
    }
  }

  private func startDailyMonitor(tokens: Set<ApplicationToken>) {
    let schedule = DeviceActivitySchedule(
      intervalStart: DateComponents(hour: 0, minute: 0),
      intervalEnd: DateComponents(hour: 23, minute: 59),
      repeats: true)
    var events: [DeviceActivityEvent.Name: DeviceActivityEvent] = [:]
    if !tokens.isEmpty {
      events[.init("lockin.quota")] = DeviceActivityEvent(
        applications: tokens,
        threshold: DateComponents(minute: 1))
    }
    for record in TokenStore.records() {
      guard let token = try? JSONDecoder().decode(ApplicationToken.self, from: record.token)
      else { continue }
      guard tokens.contains(token) else { continue }
      let key = record.selector.isEmpty ? record.bundleId : record.selector
      guard !key.isEmpty else { continue }
      events[.init(key)] = DeviceActivityEvent(
        applications: [token],
        threshold: DateComponents(minute: 1))
    }
    try? center.startMonitoring(.init("lockin.daily"), during: schedule, events: events)
  }
}

extension ScreenTimeEnforcer {
  @MainActor
  func presentPicker() {
    guard let root = UIApplication.shared.connectedScenes
      .compactMap({ $0 as? UIWindowScene })
      .flatMap(\.windows)
      .first(where: \.isKeyWindow)?
      .rootViewController
    else { return }
    let picker = FamilyActivityPickerHost { selection in
      try? TokenStore.save(selection: selection)
      ScreenTimeEnforcer.shared.applyFromStore()
    }
    root.present(picker, animated: true)
  }
}
