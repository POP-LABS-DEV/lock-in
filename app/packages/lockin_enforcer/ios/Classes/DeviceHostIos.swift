import AVFoundation
import Darwin
import Flutter
import Foundation
import LocalAuthentication
import UIKit
import UserNotifications

final class DeviceHostIos: NSObject, DeviceApi {
  func deviceState() throws -> FlutterStandardTypedData {
    typed(
      ProtoWire.deviceState(
        screenTime: ScreenTimeEnforcer.shared.authorizationGranted,
        vpn: VpnController.shared.isRunning,
        safari: safariFresh(),
        notifications: DeviceHostIos.notificationsGranted,
        camera: AVCaptureDevice.authorizationStatus(for: .video) == .authorized))
  }

  func installedApps() throws -> FlutterStandardTypedData {
    let catalog = ShieldMapper.catalogBundleIds()
    var rows: [(String, String)] = []
    for (service, bundles) in catalog {
      for bundle in bundles {
        rows.append((bundle, service))
      }
    }
    return typed(ProtoWire.installedApps(rows))
  }

  func openPermission(step: String) throws {
    switch step {
    case "screen_time":
      Task { _ = await ScreenTimeEnforcer.shared.requestAuthorization() }
      Task { @MainActor in ScreenTimeEnforcer.shared.presentPicker() }
    case "vpn":
      Task { try? await VpnController.shared.prepare() }
    case "safari":
      if let url = URL(string: UIApplication.openSettingsURLString) {
        UIApplication.shared.open(url)
      }
    case "notifications":
      UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) {
        granted, _ in
        DeviceHostIos.notificationsGranted = granted
      }
    case "camera":
      AVCaptureDevice.requestAccess(for: .video) { _ in }
    case "location":
      ContextHostIos.shared.requestLocation()
    case "calendar":
      CalendarHostIos.requestAccess()
    default:
      if let url = URL(string: UIApplication.openSettingsURLString) {
        UIApplication.shared.open(url)
      }
    }
  }

  func requestBrowserRole() throws {
    throw unsupported("requestBrowserRole")
  }

  func pendingLink() throws -> FlutterStandardTypedData { typed(Data()) }

  func openLink(appId: String, url: String, privateTab: Bool) throws {
    guard let parsed = URL(string: url),
      let scheme = parsed.scheme?.lowercased(),
      scheme == "https" || scheme == "http"
    else {
      throw DevicePigeonError(code: "bad_url", message: "That link is not a URL.", details: nil)
    }
    if !appId.isEmpty && !validAppId(appId) {
      throw DevicePigeonError(code: "bad_app", message: "That app id is not allowed.", details: nil)
    }
    _ = privateTab
    UIApplication.shared.open(parsed, options: [:], completionHandler: nil)
  }

  func netState() throws -> FlutterStandardTypedData {
    try? NetworkSessionIos.ensure()
    let blocked = (try? UniFfi.netBlockedRequestCount()) ?? 0
    return typed(
      ProtoWire.networkClientState(
        running: VpnController.shared.isRunning,
        note: VpnController.shared.note,
        blocked: blocked))
  }

  func netRuntime() throws -> FlutterStandardTypedData {
    try? NetworkSessionIos.ensure()
    return typed((try? UniFfi.networkRuntime()) ?? Data())
  }

  func netBlockedRequests() throws -> FlutterStandardTypedData {
    try? NetworkSessionIos.ensure()
    return typed((try? UniFfi.netBlockedRequests()) ?? Data())
  }

  func netClearBlockedRequests() throws {
    try? NetworkSessionIos.ensure()
    try UniFfi.netClearBlockedRequests()
  }

  func netImport(text: String, grant: FlutterStandardTypedData) async throws {
    try ensureNet()
    let resolved = resolveEndpoints(text)
    let now = nowMs()
    let signature = try DeviceSigningKeyIos.signWgQuick(text: resolved, nowUnixMs: now)
    let id = TunnelStoreIos.tunnelId(text: resolved)
    let name = TunnelStoreIos.tunnelName(text: text)
    try UniFfi.netImportWgQuick(
      id: id, displayName: name, text: resolved, signature: signature, nowUnixMs: now,
      grant: grant.data)
    TunnelStoreIos.put(
      SavedTunnelIos(
        id: id, name: name, text: resolved, signature: signature, importedAt: now, kind: "wireguard"))
  }

  func netImportOpenvpn(rawOvpn: String, grant: FlutterStandardTypedData) async throws {
    if grant.data.isEmpty {
      try refuseIfNetworkLocked("netImportOpenvpn")
    }
    try ensureNet()
    _ = grant
    let now = nowMs()
    let id = TunnelStoreIos.tunnelId(text: rawOvpn)
    try UniFfi.netImportOpenvpn(
      id: id, displayName: "OpenVPN", rawOvpn: rawOvpn, nowUnixMs: now)
    TunnelStoreIos.put(
      SavedTunnelIos(
        id: id, name: "OpenVPN", text: rawOvpn, signature: Data(), importedAt: now, kind: "openvpn"))
  }

  func netImportTor(
    displayName: String, grant: FlutterStandardTypedData, bridgeLine: String, ptBinDir: String
  ) async throws -> String {
    _ = (displayName, grant, bridgeLine, ptBinDir)
    throw DevicePigeonError(
      code: "unsupported",
      message: "Tor is not available on iPhone. Arti does not compile for iOS.",
      details: nil)
  }

  func netTorStatus() throws -> String { "stopped" }

  func netImportFiles(files: [WgFile], grant: FlutterStandardTypedData) async throws -> [String] {
    try ensureNet()
    let parsed = try UniFfi.netParseLockinWgFiles(
      files: files.map { LockinWgFile(name: $0.name, bytes: $0.bytes.data) })
    var ids: [String] = []
    for draft in parsed {
      try await netImport(text: draft.text, grant: grant)
      ids.append(TunnelStoreIos.tunnelId(text: resolveEndpoints(draft.text)))
    }
    return ids
  }

  func netActivate(id: String, grant: FlutterStandardTypedData) throws -> String {
    try ensureNet()
    try UniFfi.netActivate(id: id, nowUnixMs: nowMs(), grant: grant.data)
    TunnelStoreIos.setActive(id)
    return "active"
  }

  func netDeactivate(grant: FlutterStandardTypedData) throws -> String {
    try ensureNet()
    try UniFfi.netDeactivate(nowUnixMs: nowMs(), grant: grant.data)
    TunnelStoreIos.setActive("")
    return "direct"
  }

  func netRemove(id: String, grant: FlutterStandardTypedData) throws -> String {
    try ensureNet()
    try UniFfi.netDelete(id: id, nowUnixMs: nowMs(), grant: grant.data)
    TunnelStoreIos.remove(id: id)
    return "removed"
  }

  func netRename(id: String, name: String) throws {
    try ensureNet()
    try UniFfi.netSetDisplayName(id: id, displayName: name)
    TunnelStoreIos.rename(id: id, name: name)
  }

  func netUpdate(id: String, name: String, text: String, grant: FlutterStandardTypedData) async throws
    -> String
  {
    try ensureNet()
    let resolved = resolveEndpoints(text)
    let now = nowMs()
    let signature = try DeviceSigningKeyIos.signWgQuick(text: resolved, nowUnixMs: now)
    try UniFfi.netUpdateWgQuick(
      id: id, displayName: name, text: resolved, signature: signature, nowUnixMs: now,
      grant: grant.data)
    TunnelStoreIos.put(
      SavedTunnelIos(
        id: id, name: name, text: resolved, signature: signature, importedAt: now, kind: "wireguard"))
    return "updated"
  }

  func netTunnelConfig(id: String) throws -> String {
    TunnelStoreIos.text(id: id)
  }

  func netStart() throws -> String {
    let box = DispatchSemaphore(value: 0)
    var token = "starting"
    Task {
      do {
        token = try await VpnController.shared.start()
      } catch {
        VpnController.shared.note = error.localizedDescription
        token = "stopped"
      }
      box.signal()
    }
    _ = box.wait(timeout: .now() + 8)
    return token
  }

  func netStop() throws -> String {
    try refuseIfNetworkLocked("netStop")
    VpnController.shared.stop()
    return "stopped"
  }

  func netOtherVpnActive() throws -> Bool {
    let box = DispatchSemaphore(value: 0)
    var active = false
    Task {
      active = await VpnController.shared.otherVpnActive()
      box.signal()
    }
    _ = box.wait(timeout: .now() + 3)
    return active
  }

  func netSetSplit(included: [String], excluded: [String]) throws {
    try refuseIfNetworkLocked("netSetSplit")
    try ensureNet()
    try UniFfi.netSetIncludedApps(apps: included)
    try UniFfi.netSetExcludedApps(apps: excluded)
  }

  func netSetDomainAllow(enabled: Bool, names: [String]) throws {
    try refuseIfNetworkLocked("netSetDomainAllow")
    try ensureNet()
    try UniFfi.netSetAllow(enabled: enabled, names: names)
  }

  func netSetLanBypass(enabled: Bool) throws {
    try refuseIfNetworkLocked("netSetLanBypass")
    try ensureNet()
    try UniFfi.netSetLanBypass(enabled: enabled)
  }

  func netSetHops(tunnelIds: [String]) throws {
    try ensureNet()
    try UniFfi.netSetHops(ids: tunnelIds, nowUnixMs: nowMs())
    TunnelStoreIos.setHops(tunnelIds)
  }

  func netSetOnDemand(rules: FlutterStandardTypedData) throws {
    try refuseIfNetworkLocked("netSetOnDemand")
    try ensureNet()
    try UniFfi.netSetOnDemand(rules: rules.data)
    let enabled = !rules.data.isEmpty
    Task { try? await VpnController.shared.setOnDemand(enabled: enabled) }
  }

  func netSetMode(dnsOnly: Bool) throws {
    try refuseIfNetworkLocked("netSetMode")
    try ensureNet()
    try UniFfi.netSetMode(mode: dnsOnly ? 2 : 1)
  }

  func netSetForceSlot(on: Bool?) throws -> Bool {
    throw DevicePigeonError(
      code: "unsupported",
      message: "Always-on VPN and the exclusive VPN slot need a supervised iPhone.",
      details: nil)
  }

  func netSetCoexist(on: Bool?) throws -> Bool {
    throw DevicePigeonError(
      code: "unsupported",
      message: "Coexist is a Linux mode. iPhone uses the packet tunnel.",
      details: nil)
  }

  func pushBundle(bundle: FlutterStandardTypedData) throws {
    let effective: Data
    if protectionActive() {
      // While protection is on, ignore caller-supplied bytes and re-project the authoritative store.
      effective = currentBundle()
    } else {
      effective = bundle.data
      try PolicyFiles.writeProtected(effective, to: PolicyFiles.url("policy_bundle.pb"))
    }
    if !effective.isEmpty,
      let group = FileManager.default.containerURL(
        forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    {
      try PolicyFiles.writeProtected(
        effective, to: group.appendingPathComponent("policy_bundle.pb"))
    }
    try? NetworkSessionIos.ensure()
    SafariProjection.publishFromStore()
    ScreenTimeEnforcer.shared.applyFromStore()
    AlarmSchedulerIos.sync(deferRing: true)
  }

  func pickBlockScreenImages() async throws -> [String] {
    await PhotoPickerIos.pick()
  }

  func dropBlockScreenImage(id: String) throws {
    PhotoPickerIos.drop(id: id)
  }

  func nfcReader() throws -> String { "missing" }
  func writeNfcKey(payload: FlutterStandardTypedData) async throws {
    throw DevicePigeonError(
      code: "missing",
      message: "Core NFC cannot run the Android Lock-In keyfob flow.",
      details: nil)
  }
  func readNfcKey() async throws -> FlutterStandardTypedData {
    throw DevicePigeonError(
      code: "missing",
      message: "Core NFC cannot run the Android Lock-In keyfob flow.",
      details: nil)
  }
  func cancelNfc() throws {}

  func cameraState() throws -> String {
    switch AVCaptureDevice.authorizationStatus(for: .video) {
    case .authorized: return "ready"
    case .denied, .restricted: return "denied"
    default:
      return UIImagePickerController.isSourceTypeAvailable(.camera) ? "denied" : "missing"
    }
  }

  func requestCamera() async throws -> String {
    let granted = await AVCaptureDevice.requestAccess(for: .video)
    return granted ? "ready" : "denied"
  }

  func biometricAuth() async throws -> Bool {
    let context = LAContext()
    return try await context.evaluatePolicy(
      .deviceOwnerAuthentication, localizedReason: "Confirm with Face ID or your passcode.")
  }

  func getBrowserRegistrations() throws -> FlutterStandardTypedData {
    typed(SafariProjection.registrations())
  }
  func getExtensionCapabilities(appId: String) throws -> FlutterStandardTypedData {
    typed(SafariProjection.capabilities(appId: appId))
  }
  func requestCapabilityReport(appId: String) throws { SafariProjection.publishFromStore() }

  func currentLocation() throws -> LocationFix? { ContextHostIos.shared.currentFix() }
  func observedWifiSsids() throws -> [String] { ContextHostIos.shared.wifiSsids() }
  func cellularSubscriptions() throws -> [CellularSubInfo] { ContextHostIos.shared.cellular() }
  func bondedBluetoothDevices() throws -> [BondedBtDevice] { [] }
  func hasContextPermission(kind: String) throws -> Bool {
    switch kind {
    case "location", "background_location":
      return ContextHostIos.shared.locationAllowed()
    case "calendar":
      return CalendarHostIos.allowed()
    case "bluetooth":
      return ContextHostIos.shared.bluetoothAllowed()
    default:
      return false
    }
  }

  func appVersionInfo() throws -> AppVersionInfo {
    AppVersionInfo(
      versionName: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "",
      versionCode: Int64(Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "0") ?? 0,
      platform: "ios",
      canSelfUpdate: false,
      silentInstallSupported: false,
      protectAppOverwrite: false,
      unavailableReason: "iOS updates come from the App Store or a signed install.")
  }

  func installAppUpdate(filePath: String, manifestJson: String, manifestSigHex: String) async throws
    -> AppUpdateInstallResult
  {
    AppUpdateInstallResult(
      status: "failed",
      message: "Self-update is not available on iOS.")
  }

  private func typed(_ data: Data) -> FlutterStandardTypedData {
    FlutterStandardTypedData(bytes: data)
  }

  private func unsupported(_ method: String) -> DevicePigeonError {
    DevicePigeonError(code: "unsupported", message: "\(method) is not available on iOS.", details: nil)
  }

  private func nowMs() -> Int64 { Int64(Date().timeIntervalSince1970 * 1000) }

  private func safariFresh() -> Bool {
    let stamp = SafariProjection.heartbeat()
    return IosHeartbeat.isFresh(stamp: stamp, nowMs: nowMs())
  }

  static var notificationsGranted = false

  private func ensureNet() throws {
    try NetworkSessionIos.ensure()
  }

  private func currentBundle() -> Data {
    guard let dir = try? PolicyFiles.directory() else { return Data() }
    return NetworkSessionIos.loadBundle(dir: dir)
  }

  private func protectionActive() -> Bool {
    ProtoWalk.commitmentIsOn(currentBundle())
  }

  private func networkLocked() -> Bool {
    let bundle = currentBundle()
    return ProtoWalk.commitmentIsOn(bundle) || !ProtoWalk.networkProtections(from: bundle).isEmpty
  }

  private func refuseIfNetworkLocked(_ method: String) throws {
    if networkLocked() {
      throw DevicePigeonError(
        code: "protected",
        message: "\(method) is locked while Device Protection is on.",
        details: nil)
    }
  }

  private func validAppId(_ appId: String) -> Bool {
    let allowed = CharacterSet(
      charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-")
    return !appId.isEmpty && appId.unicodeScalars.allSatisfy { allowed.contains($0) }
  }

  private func isNumericAddress(_ host: String) -> Bool {
    var v4 = in_addr()
    if host.withCString({ inet_pton(AF_INET, $0, &v4) }) == 1 { return true }
    var v6 = in6_addr()
    return host.withCString({ inet_pton(AF_INET6, $0, &v6) }) == 1
  }

  private func resolveEndpoints(_ text: String) -> String {
    var out = text
    let pattern = try? NSRegularExpression(pattern: #"(?im)^(\s*Endpoint\s*=\s*)(\S+)"#)
    let ns = text as NSString
    let matches = pattern?.matches(in: text, range: NSRange(location: 0, length: ns.length)) ?? []
    for match in matches.reversed() {
      guard match.numberOfRanges >= 3 else { continue }
      let endpoint = ns.substring(with: match.range(at: 2))
      if endpoint.hasPrefix("[") { continue }
      guard let colon = endpoint.lastIndex(of: ":") else { continue }
      let host = String(endpoint[..<colon])
      if isNumericAddress(host) { continue }
      guard let resolved = resolveHost(host) else { continue }
      let port = String(endpoint[endpoint.index(after: colon)...])
      let replacement = ns.substring(with: match.range(at: 1)) + "\(host)=\(resolved):\(port)"
      out = (out as NSString).replacingCharacters(in: match.range, with: replacement)
    }
    return out
  }

  private func resolveHost(_ host: String) -> String? {
    var hints = addrinfo(
      ai_flags: 0, ai_family: AF_UNSPEC, ai_socktype: SOCK_DGRAM, ai_protocol: 0, ai_addrlen: 0,
      ai_canonname: nil, ai_addr: nil, ai_next: nil)
    var result: UnsafeMutablePointer<addrinfo>?
    guard getaddrinfo(host, nil, &hints, &result) == 0, let first = result else { return nil }
    defer { freeaddrinfo(result) }
    var ipv4: String?
    var ipv6: String?
    var cursor: UnsafeMutablePointer<addrinfo>? = first
    while let info = cursor {
      var buffer = [CChar](repeating: 0, count: Int(NI_MAXHOST))
      if getnameinfo(
        info.pointee.ai_addr, info.pointee.ai_addrlen, &buffer, socklen_t(buffer.count), nil, 0,
        NI_NUMERICHOST) == 0
      {
        let value = String(cString: buffer)
        if info.pointee.ai_family == AF_INET { ipv4 = value } else { ipv6 = value }
      }
      cursor = info.pointee.ai_next
    }
    return ipv4 ?? ipv6
  }
}
