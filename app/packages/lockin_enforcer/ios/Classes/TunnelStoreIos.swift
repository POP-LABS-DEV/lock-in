import CryptoKit
import Foundation

struct SavedTunnelIos: Codable {
  var id: String
  var name: String
  var text: String
  var signature: Data
  var importedAt: Int64
  var kind: String
}

struct SavedTunnelsIos: Codable {
  var tunnels: [SavedTunnelIos]
  var activeId: String
  var hops: [String]
}

/// Imported upstreams live in the App Group. Netcore keeps them in memory only,
/// so the app process and the packet tunnel each restore from this file.
enum TunnelStoreIos {
  private static let fileName = "net_tunnels.json"

  static func tunnelId(text: String) -> String {
    let digest = SHA256.hash(data: Data(text.utf8))
    return digest.prefix(6).map { String(format: "%02x", $0) }.joined()
  }

  static func tunnelName(text: String) -> String {
    for raw in text.split(separator: "\n") {
      let line = raw.trimmingCharacters(in: .whitespaces)
      if line.lowercased().hasPrefix("# name") || line.lowercased().hasPrefix("#name") {
        let named = line.split(separator: ":", maxSplits: 1).last?
          .split(separator: "=", maxSplits: 1).last?
          .trimmingCharacters(in: .whitespaces) ?? ""
        if !named.isEmpty { return named }
      }
    }
    if let endpoint = endpointOf(text), !endpoint.isEmpty {
      return endpoint.split(separator: ":").first.map(String.init) ?? endpoint
    }
    return "Tunnel"
  }

  static func endpointOf(_ text: String) -> String? {
    for raw in text.split(separator: "\n") {
      let line = raw.trimmingCharacters(in: .whitespaces)
      if line.lowercased().hasPrefix("endpoint") {
        return line.split(separator: "=", maxSplits: 1).last?
          .trimmingCharacters(in: .whitespaces)
      }
    }
    return nil
  }

  static func load() -> SavedTunnelsIos {
    if let data = LockInKeychain.read(LockInKeychain.tunnelsAccount),
      let saved = try? JSONDecoder().decode(SavedTunnelsIos.self, from: data)
    {
      deletePlaintextCopies()
      return saved
    }
    if let url = try? PolicyFiles.url(fileName),
      let data = try? Data(contentsOf: url),
      let saved = try? JSONDecoder().decode(SavedTunnelsIos.self, from: data)
    {
      if LockInKeychain.write(LockInKeychain.tunnelsAccount, data: data) {
        deletePlaintextCopies()
      }
      return saved
    }
    if let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup),
      let data = try? Data(contentsOf: group.appendingPathComponent(fileName)),
      let saved = try? JSONDecoder().decode(SavedTunnelsIos.self, from: data)
    {
      if LockInKeychain.write(LockInKeychain.tunnelsAccount, data: data) {
        deletePlaintextCopies()
      }
      return saved
    }
    return SavedTunnelsIos(tunnels: [], activeId: "", hops: [])
  }

  static func save(_ saved: SavedTunnelsIos) {
    guard let data = try? JSONEncoder().encode(saved) else { return }
    if LockInKeychain.write(LockInKeychain.tunnelsAccount, data: data) {
      deletePlaintextCopies()
    }
  }

  private static func deletePlaintextCopies() {
    if let url = try? PolicyFiles.url(fileName) {
      try? FileManager.default.removeItem(at: url)
    }
    if let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    {
      try? FileManager.default.removeItem(at: group.appendingPathComponent(fileName))
    }
  }

  static func put(_ tunnel: SavedTunnelIos) {
    var saved = load()
    saved.tunnels.removeAll { $0.id == tunnel.id }
    saved.tunnels.append(tunnel)
    save(saved)
  }

  static func remove(id: String) {
    var saved = load()
    saved.tunnels.removeAll { $0.id == id }
    if saved.activeId == id { saved.activeId = "" }
    saved.hops.removeAll { $0 == id }
    save(saved)
  }

  static func rename(id: String, name: String) {
    var saved = load()
    if let index = saved.tunnels.firstIndex(where: { $0.id == id }) {
      saved.tunnels[index].name = name
      save(saved)
    }
  }

  static func setActive(_ id: String) {
    var saved = load()
    saved.activeId = id
    save(saved)
  }

  static func setHops(_ hops: [String]) {
    var saved = load()
    saved.hops = hops
    save(saved)
  }

  static func text(id: String) -> String {
    load().tunnels.first { $0.id == id }?.text ?? ""
  }

  static func restoreIntoCore(nowUnixMs: Int64) {
    let saved = load()
    for tunnel in saved.tunnels {
      if tunnel.kind == "openvpn" {
        try? UniFfi.netImportOpenvpn(
          id: tunnel.id, displayName: tunnel.name, rawOvpn: tunnel.text, nowUnixMs: nowUnixMs)
      } else {
        try? UniFfi.netReloadWgQuick(
          id: tunnel.id,
          displayName: tunnel.name,
          text: tunnel.text,
          signature: tunnel.signature,
          nowUnixMs: nowUnixMs)
      }
    }
    if !saved.activeId.isEmpty {
      try? UniFfi.netReloadActive(id: saved.activeId, nowUnixMs: nowUnixMs)
    }
    if !saved.hops.isEmpty {
      try? UniFfi.netSetHops(ids: saved.hops, nowUnixMs: nowUnixMs)
    }
  }
}
