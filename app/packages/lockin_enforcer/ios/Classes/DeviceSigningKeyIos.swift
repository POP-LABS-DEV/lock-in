import Foundation
#if canImport(Security)
import Security
#endif

/// Ed25519 seed for tunnel signatures. Stored in the shared Keychain so the
/// packet tunnel process can open netcore with the same device public key.
enum DeviceSigningKeyIos {
  static func seed() throws -> Data {
    let dir = try PolicyFiles.directory()
    let directory = URL(fileURLWithPath: dir)
    if let existing = TunnelFilesIos.loadSeed(from: directory) {
      try UniFfi.setDeviceSeed(seed: existing)
      return existing
    }
    let created = try randomSeed()
    TunnelFilesIos.storeSeed(created, directory: directory)
    try UniFfi.setDeviceSeed(seed: created)
    return created
  }

  static func publicKey() throws -> Data {
    try UniFfi.devicePublicKey(seed: seed())
  }

  static func signWgQuick(text: String, nowUnixMs: Int64) throws -> Data {
    try UniFfi.signWgQuick(seed: seed(), text: text, nowUnixMs: nowUnixMs)
  }

  private static func randomSeed() throws -> Data {
    var bytes = [UInt8](repeating: 0, count: 32)
    #if canImport(Security)
    let status = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
    guard status == errSecSuccess else {
      throw NSError(
        domain: "DeviceSigningKeyIos",
        code: Int(status),
        userInfo: [NSLocalizedDescriptionKey: "device seed random failed"])
    }
    #else
    for index in bytes.indices {
      bytes[index] = UInt8.random(in: 0...255)
    }
    #endif
    return Data(bytes)
  }
}
