import Foundation
#if canImport(Security)
import Security
#endif

enum LockInIds {
  static let appGroup = "group.chrisalexanderpop.lockin.app"
  static let bundleId = "chrisalexanderpop.lockin.app"
  static let tunnelId = "chrisalexanderpop.lockin.app.PacketTunnel"
}

enum PolicyFiles {
  static func directory() throws -> String {
    let fm = FileManager.default
    if let group = fm.containerURL(forSecurityApplicationGroupIdentifier: LockInIds.appGroup) {
      let dir = group.appendingPathComponent("lockin", isDirectory: true)
      try fm.createDirectory(at: dir, withIntermediateDirectories: true)
      excludeFromBackup(dir)
      return dir.path
    }
    let support = try fm.url(
      for: .applicationSupportDirectory,
      in: .userDomainMask,
      appropriateFor: nil,
      create: true)
    let dir = support.appendingPathComponent("lockin", isDirectory: true)
    try fm.createDirectory(at: dir, withIntermediateDirectories: true)
    excludeFromBackup(dir)
    return dir.path
  }

  static func url(_ name: String) throws -> URL {
    URL(fileURLWithPath: try directory()).appendingPathComponent(name)
  }

  static func writeProtected(_ data: Data, to url: URL) throws {
    #if os(iOS)
    try data.write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    #else
    try data.write(to: url, options: .atomic)
    #endif
    excludeFromBackup(url)
  }

  static func writeProtected(_ text: String, to url: URL) throws {
    try writeProtected(Data(text.utf8), to: url)
  }

  static func excludeFromBackup(_ url: URL) {
    var values = URLResourceValues()
    values.isExcludedFromBackup = true
    var mutable = url
    try? mutable.setResourceValues(values)
  }
}

enum LockInKeychain {
  static let service = "chrisalexanderpop.lockin.app"
  static let seedAccount = "device-ed25519.seed"
  static let tunnelsAccount = "net_tunnels.json"
  static let accessGroupSuffix = "group.chrisalexanderpop.lockin.app"

  static func read(_ account: String) -> Data? {
    #if canImport(Security)
    var query = baseQuery(account)
    query[kSecReturnData as String] = true
    query[kSecMatchLimit as String] = kSecMatchLimitOne
    var item: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &item)
    guard status == errSecSuccess else { return nil }
    return item as? Data
    #else
    return nil
    #endif
  }

  @discardableResult
  static func write(_ account: String, data: Data) -> Bool {
    #if canImport(Security)
    delete(account)
    var query = baseQuery(account)
    query[kSecValueData as String] = data
    query[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
    return SecItemAdd(query as CFDictionary, nil) == errSecSuccess
    #else
    return false
    #endif
  }

  static func delete(_ account: String) {
    #if canImport(Security)
    SecItemDelete(baseQuery(account) as CFDictionary)
    #endif
  }

  #if canImport(Security)
  private static func baseQuery(_ account: String) -> [String: Any] {
    var query: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: service,
      kSecAttrAccount as String: account,
    ]
    if let group = sharedAccessGroup() {
      query[kSecAttrAccessGroup as String] = group
    }
    return query
  }

  /// Team-prefixed shared group so Runner and PacketTunnel open the same items.
  private static func sharedAccessGroup() -> String? {
    guard let prefix = bundleSeedPrefix() else { return nil }
    return "\(prefix).\(accessGroupSuffix)"
  }

  private static var cachedPrefix: String?

  private static func bundleSeedPrefix() -> String? {
    if let cached = cachedPrefix { return cached }
    let probeAccount = "lockin.bundleSeedID"
    let query: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrAccount as String: probeAccount,
      kSecAttrService as String: "",
      kSecReturnAttributes as String: true,
    ]
    var item: CFTypeRef?
    var status = SecItemCopyMatching(query as CFDictionary, &item)
    if status == errSecItemNotFound {
      var addQuery = query
      addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
      status = SecItemAdd(addQuery as CFDictionary, &item)
    }
    guard status == errSecSuccess,
      let attrs = item as? [String: Any],
      let group = attrs[kSecAttrAccessGroup as String] as? String,
      let prefix = group.split(separator: ".").first
    else {
      return nil
    }
    let resolved = String(prefix)
    cachedPrefix = resolved
    return resolved
  }
  #endif
}
