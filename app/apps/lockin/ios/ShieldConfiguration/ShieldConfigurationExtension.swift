import ManagedSettings
import ManagedSettingsUI
import UIKit

final class ShieldConfigurationExtension: ShieldConfigurationDataSource {
  override func configuration(shielding application: Application) -> ShieldConfiguration {
    let explanation = sharedExplanation()
    return ShieldConfiguration(
      backgroundBlurStyle: .systemUltraThinMaterial,
      title: ShieldConfiguration.Label(text: "Blocked by Lock-In", color: .label),
      subtitle: ShieldConfiguration.Label(
        text: explanation.isEmpty
          ? (application.localizedDisplayName.map { "\($0) is blocked." } ?? "This app is blocked.")
          : explanation,
        color: .secondaryLabel),
      primaryButtonLabel: ShieldConfiguration.Label(text: "Close", color: .white),
      primaryButtonBackgroundColor: .systemBlue)
  }

  private func sharedExplanation() -> String {
    let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: "group.chrisalexanderpop.lockin.app")
    let urls = [
      group?.appendingPathComponent("shield-explanation.txt"),
      group?.appendingPathComponent("lockin/shield-explanation.txt"),
    ].compactMap { $0 }
    for url in urls {
      if let text = try? String(contentsOf: url, encoding: .utf8), !text.isEmpty {
        return text
      }
    }
    return ""
  }
}
