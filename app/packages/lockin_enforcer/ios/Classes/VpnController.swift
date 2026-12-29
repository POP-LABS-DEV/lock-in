import Foundation
import NetworkExtension

final class VpnController {
  static let shared = VpnController()
  var note = "VPN is off. Stock iOS starts the tunnel when you ask."

  var isRunning: Bool {
    let status = currentManager()?.connection.status
    if status == .connected || status == .connecting || status == .reasserting {
      return true
    }
    if status == .disconnected || status == .invalid || status == .disconnecting {
      return false
    }
    return TunnelStateIos.read().running
  }

  var statusToken: String {
    switch currentManager()?.connection.status {
    case .connected: return "connected"
    case .connecting, .reasserting: return "starting"
    case .disconnecting: return "stopping"
    default:
      return TunnelStateIos.read().running ? "connected" : "stopped"
    }
  }

  func prepare() async throws {
    let manager = try await loadManager()
    let proto = NETunnelProviderProtocol()
    proto.providerBundleIdentifier = LockInIds.tunnelId
    proto.serverAddress = "Lock-In"
    proto.providerConfiguration = ["appGroup": LockInIds.appGroup]
    let keepOnDemand = manager.isOnDemandEnabled
    let keepRules = manager.onDemandRules
    manager.protocolConfiguration = proto
    manager.localizedDescription = "Lock-In"
    manager.isEnabled = true
    manager.isOnDemandEnabled = keepOnDemand
    manager.onDemandRules = keepRules
    try await manager.saveToPreferences()
  }

  func start() async throws -> String {
    try await NetworkSessionIos.ensure()
    try await prepare()
    let manager = try await loadManager()
    try manager.connection.startVPNTunnel()
    note = "Packet tunnel starting. Always-on VPN is supervised-only."
    TunnelStateIos.write(running: false, note: note)
    for _ in 0..<20 {
      try await Task.sleep(nanoseconds: 150_000_000)
      let status = manager.connection.status
      if status == .connected {
        note = "Packet tunnel carrying traffic."
        TunnelStateIos.write(running: true, note: note)
        return "connected"
      }
      if status == .disconnected || status == .invalid {
        break
      }
    }
    let token = statusToken
    if token == "stopped" {
      note = "The packet tunnel did not start. Allow the VPN prompt, then try again."
      TunnelStateIos.write(running: false, note: note)
    }
    return token
  }

  func stop() {
    currentManager()?.connection.stopVPNTunnel()
    note = "VPN is off. Stock iOS starts the tunnel when you ask."
    TunnelStateIos.write(running: false, note: note)
  }

  func otherVpnActive() async -> Bool {
    let managers = (try? await NETunnelProviderManager.loadAllFromPreferences()) ?? []
    return managers.contains { manager in
      let id = (manager.protocolConfiguration as? NETunnelProviderProtocol)?.providerBundleIdentifier
      let status = manager.connection.status
      return id != LockInIds.tunnelId && (status == .connected || status == .connecting)
    }
  }

  func setOnDemand(enabled: Bool) async throws {
    let manager = try await loadManager()
    if enabled {
      let rule = NEOnDemandRuleConnect()
      rule.interfaceTypeMatch = .any
      manager.onDemandRules = [rule]
      manager.isOnDemandEnabled = true
    } else {
      manager.onDemandRules = []
      manager.isOnDemandEnabled = false
    }
    try await manager.saveToPreferences()
  }

  private var cached: NETunnelProviderManager?

  private func currentManager() -> NETunnelProviderManager? { cached }

  private func loadManager() async throws -> NETunnelProviderManager {
    let managers = try await NETunnelProviderManager.loadAllFromPreferences()
    let manager =
      managers.first { ($0.protocolConfiguration as? NETunnelProviderProtocol)?
        .providerBundleIdentifier == LockInIds.tunnelId
      } ?? NETunnelProviderManager()
    try await manager.loadFromPreferences()
    cached = manager
    return manager
  }

  func refresh() async {
    _ = try? await loadManager()
  }
}
