import Foundation

/// App Group files the packet tunnel and the app both read. Missing files stay
/// missing: this loader never invents a policy bundle or a device seed.
enum TunnelFilesIos {
  static let bundleName = "policy_bundle.pb"
  static let seedName = "device-ed25519.seed"
  static let publicKeyName = "device_public_key"

  static func loadBundle(from directories: [URL]) -> Data {
    for dir in directories {
      let url = dir.appendingPathComponent(bundleName)
      if let data = try? Data(contentsOf: url), !data.isEmpty {
        return data
      }
    }
    return Data()
  }

  /// Returns a 32-byte seed when Keychain or a migrated file holds it.
  /// A missing, short, or empty seed is `nil`. Callers must not substitute zeros.
  static func loadSeed(from directory: URL) -> Data? {
    if let data = LockInKeychain.read(LockInKeychain.seedAccount), validSeed(data) {
      writeSeedMarker(directory.appendingPathComponent(seedName))
      return data
    }
    let url = directory.appendingPathComponent(seedName)
    guard let data = try? Data(contentsOf: url), validSeed(data) else { return nil }
    if LockInKeychain.write(LockInKeychain.seedAccount, data: data) {
      writeSeedMarker(url)
    }
    return data
  }

  static func storeSeed(_ data: Data, directory: URL) {
    guard validSeed(data) else { return }
    let url = directory.appendingPathComponent(seedName)
    if LockInKeychain.write(LockInKeychain.seedAccount, data: data) {
      writeSeedMarker(url)
      return
    }
    try? data.write(to: url, options: .atomic)
  }

  static func loadPublicKey(from directory: URL) -> Data? {
    let url = directory.appendingPathComponent(publicKeyName)
    guard let data = try? Data(contentsOf: url), data.count == 32 else { return nil }
    if data.allSatisfy({ $0 == 0 }) { return nil }
    return data
  }

  private static func validSeed(_ data: Data) -> Bool {
    data.count == 32 && !data.allSatisfy({ $0 == 0 })
  }

  /// Leaves a non-seed marker so UniFFI will not mint a replacement 32-byte file.
  private static func writeSeedMarker(_ url: URL) {
    try? Data([0x4b]).write(to: url, options: .atomic)
  }
}
