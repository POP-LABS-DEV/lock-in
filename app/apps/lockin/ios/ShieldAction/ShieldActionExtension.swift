import Foundation
import ManagedSettings

final class ShieldActionExtension: ShieldActionDelegate {
  override func handle(
    action: ShieldAction,
    for application: ApplicationToken,
    completionHandler: @escaping (ShieldActionResponse) -> Void
  ) {
    let group = UserDefaults(suiteName: "group.chrisalexanderpop.lockin.app")
    group?.set(Date().timeIntervalSince1970, forKey: "shield-open-lockin")
    // Apple does not let a third-party shield open the containing app on every
    // stock iOS version. Close the shielded app; Lock-In shows the explanation
    // the next time it is in front.
    completionHandler(.close)
  }
}
