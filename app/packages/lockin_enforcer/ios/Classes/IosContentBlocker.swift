import Foundation

/// Safari content-blocker JSON. Empty host lists still produce a valid rule list
/// so `SFContentBlockerManager` can reload after the last site rule is removed.
enum IosContentBlocker {
  static func json(hosts: [String]) -> Data {
    let cleaned = hosts.map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
      .filter { !$0.isEmpty }
    let rules: [[String: Any]]
    if cleaned.isEmpty {
      rules = [
        [
          "trigger": ["url-filter": ".*", "if-domain": ["*invalid.lockin.invalid"]],
          "action": ["type": "ignore-previous-rules"],
        ]
      ]
    } else {
      rules = cleaned.map { host in
        [
          "trigger": ["url-filter": ".*", "if-domain": ["*\(host)"]],
          "action": ["type": "block"],
        ]
      }
    }
    return (try? JSONSerialization.data(withJSONObject: rules, options: [.prettyPrinted]))
      ?? Data("[]".utf8)
  }
}
