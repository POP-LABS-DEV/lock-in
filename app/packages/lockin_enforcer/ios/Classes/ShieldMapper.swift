import Foundation
import ManagedSettings

/// Maps Lock-In app selectors onto Family Controls tokens.
/// iOS does not let a third-party app turn an arbitrary bundle id into a shield.
enum ShieldMapper {
  struct TokenRecord: Codable {
    var selector: String
    var bundleId: String
    var displayName: String?
    var token: Data
  }

  static func matchedRecords(
    records: [TokenRecord],
    blocked: [String],
    catalog: [String: [String]]
  ) -> [TokenRecord] {
    var wanted = Set(blocked)
    for (service, bundles) in catalog {
      if wanted.contains(service) {
        wanted.formUnion(bundles)
      }
    }
    return records.filter { record in
      wanted.contains(record.selector) || wanted.contains(record.bundleId)
        || wanted.contains(record.displayName ?? "")
    }
  }

  static func tokens(
    records: [TokenRecord],
    blocked: [String],
    catalog: [String: [String]]
  ) -> Set<ApplicationToken> {
    var out = Set<ApplicationToken>()
    for record in matchedRecords(records: records, blocked: blocked, catalog: catalog) {
      if let token = try? JSONDecoder().decode(ApplicationToken.self, from: record.token) {
        out.insert(token)
      }
    }
    return out
  }

  static func catalogBundleIds() -> [String: [String]] {
    catalog()["bundles"] ?? [:]
  }

  static func catalogLabels() -> [String: String] {
    var out: [String: String] = [:]
    guard let json = catalogJSON(), let services = json["services"] as? [[String: Any]] else {
      return out
    }
    for service in services {
      guard let id = service["id"] as? String else { continue }
      out[id] = service["label"] as? String ?? id
    }
    return out
  }

  static func bindCatalog(displayName: String) -> (selector: String, bundleId: String) {
    let needle = displayName.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    guard !needle.isEmpty else { return ("", "") }
    let labels = catalogLabels()
    let bundles = catalogBundleIds()
    for (id, label) in labels {
      if label.lowercased() == needle || id.lowercased() == needle {
        return (id, bundles[id]?.first ?? "")
      }
    }
    return ("", "")
  }

  private static func catalog() -> [String: [String: [String]]] {
    guard let json = catalogJSON(), let services = json["services"] as? [[String: Any]] else {
      return [:]
    }
    var bundles: [String: [String]] = [:]
    for service in services {
      guard let id = service["id"] as? String else { continue }
      bundles[id] = service["ios_bundle_ids"] as? [String] ?? []
    }
    return ["bundles": bundles]
  }

  private static func catalogJSON() -> [String: Any]? {
    let urls = [
      Bundle.main.url(forResource: "services", withExtension: "json"),
      Bundle.main.url(forResource: "services", withExtension: "json", subdirectory: "assets"),
      Bundle.main.url(
        forResource: "services", withExtension: "json",
        subdirectory: "Frameworks/App.framework/flutter_assets/assets"),
    ].compactMap { $0 }
    for url in urls {
      if let data = try? Data(contentsOf: url),
        let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
      {
        return json
      }
    }
    return nil
  }
}
