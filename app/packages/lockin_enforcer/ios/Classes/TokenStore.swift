import FamilyControls
import Foundation
import ManagedSettings

enum TokenStore {
  private static let recordsName = "ios-tokens.json"
  private static let selectionName = "ios-selection.json"

  static func save(selection: FamilyActivitySelection) throws {
    let data = try JSONEncoder().encode(selection)
    try PolicyFiles.writeProtected(data, to: PolicyFiles.url(selectionName))
    var records: [ShieldMapper.TokenRecord] = []
    for token in selection.applicationTokens {
      let encoded = try JSONEncoder().encode(token)
      let name = Application(token: token).localizedDisplayName ?? ""
      let bound = ShieldMapper.bindCatalog(displayName: name)
      records.append(
        ShieldMapper.TokenRecord(
          selector: bound.selector, bundleId: bound.bundleId, displayName: name, token: encoded))
    }
    let encoded = try JSONEncoder().encode(records)
    try PolicyFiles.writeProtected(encoded, to: PolicyFiles.url(recordsName))
    if let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    {
      try PolicyFiles.writeProtected(data, to: group.appendingPathComponent(selectionName))
      try PolicyFiles.writeProtected(encoded, to: group.appendingPathComponent(recordsName))
    }
  }

  static func selection() -> FamilyActivitySelection {
    guard
      let data = try? Data(contentsOf: PolicyFiles.url(selectionName)),
      let selection = try? JSONDecoder().decode(FamilyActivitySelection.self, from: data)
    else {
      return FamilyActivitySelection()
    }
    return selection
  }

  static func records() -> [ShieldMapper.TokenRecord] {
    let urls = [
      try? PolicyFiles.url(recordsName),
      FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: LockInIds.appGroup)?
        .appendingPathComponent(recordsName),
      FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: LockInIds.appGroup)?
        .appendingPathComponent("lockin/\(recordsName)"),
    ].compactMap { $0 }
    for url in urls {
      if let data = try? Data(contentsOf: url),
        let records = try? JSONDecoder().decode([ShieldMapper.TokenRecord].self, from: data)
      {
        return records
      }
    }
    return []
  }

  static func bind(bundleId: String, token: ApplicationToken) throws {
    var records = records()
    let encoded = try JSONEncoder().encode(token)
    records.removeAll { $0.bundleId == bundleId }
    records.append(
      ShieldMapper.TokenRecord(
        selector: bundleId, bundleId: bundleId, displayName: "", token: encoded))
    try PolicyFiles.writeProtected(
      JSONEncoder().encode(records), to: PolicyFiles.url(recordsName))
  }
}
