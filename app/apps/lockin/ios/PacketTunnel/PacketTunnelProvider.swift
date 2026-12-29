import Foundation
import Network
import NetworkExtension

/// Reads TUN packets, asks lockin-netcore, and writes allowed packets back.
/// DirectForwardIos is the physical carrier after netcore, not a bypass.
final class PacketTunnelProvider: NEPacketTunnelProvider {
  private let queue = DispatchQueue(label: "lockin.packet-tunnel")
  private var running = false
  private let generation: UInt64 = 1
  private var forwarder: DirectForwardIos?
  private var dns: DnsForwardIos?
  private var upstream: UpstreamCarrierIos?
  private var pollTimer: DispatchSourceTimer?
  private var lastBundleStamp: Date?

  override func startTunnel(options: [String: NSObject]?, completionHandler: @escaping (Error?) -> Void)
  {
    let settings = tunnelSettings()
    setTunnelNetworkSettings(settings) { error in
      if let error {
        completionHandler(error)
        return
      }
      do {
        try NetworkSessionIos.ensure()
        try? UniFfi.netOpenvpnPrepare(dataDir: PolicyFiles.directory())
      } catch {
        TunnelStateIos.write(running: false, note: error.localizedDescription)
        completionHandler(error)
        return
      }
      self.forwarder = DirectForwardIos(generation: self.generation, queue: self.queue) {
        [weak self] packets in
        self?.writeTun(packets)
      }
      self.dns = DnsForwardIos { [weak self] packet, proto in
        self?.packetFlow.writePackets([packet], withProtocols: [proto])
      }
      self.upstream = UpstreamCarrierIos(queue: self.queue) { [weak self] datagram, source in
        self?.queue.async { self?.receiveUpstream(datagram, source: source) }
      }
      self.running = true
      TunnelStateIos.write(running: true, note: "Packet tunnel carrying traffic.")
      try? UniFfi.netForceHandshake()
      self.readLoop()
      self.startPoll()
      completionHandler(nil)
    }
  }

  override func stopTunnel(with reason: NEProviderStopReason, completionHandler: @escaping () -> Void)
  {
    running = false
    pollTimer?.cancel()
    pollTimer = nil
    forwarder?.close()
    upstream?.close()
    try? UniFfi.netForwardClose(generation: generation)
    TunnelStateIos.write(running: false, note: "VPN is off.")
    completionHandler()
  }

  private func tunnelSettings() -> NEPacketTunnelNetworkSettings {
    let settings = NEPacketTunnelNetworkSettings(tunnelRemoteAddress: "10.7.0.1")
    let ipv4 = NEIPv4Settings(addresses: ["10.7.0.2"], subnetMasks: ["255.255.255.0"])
    ipv4.includedRoutes = [NEIPv4Route.default()]
    settings.ipv4Settings = ipv4
    // Capture IPv6 the way Android does: a ULA so v6 cannot leak around the tun.
    // Netcore drops v6 unless the active tunnel has a v6 address and route.
    let ipv6 = NEIPv6Settings(addresses: ["fd00:107:0::2"], networkPrefixLengths: [128])
    ipv6.includedRoutes = [NEIPv6Route.default()]
    settings.ipv6Settings = ipv6
    let dnsSettings = NEDNSSettings(servers: ["10.7.0.1", "fd00:107:0::1"])
    dnsSettings.matchDomains = [""]
    dnsSettings.matchDomainsNoSearch = true
    settings.dnsSettings = dnsSettings
    settings.mtu = 1280
    return settings
  }

  private func readLoop() {
    packetFlow.readPackets { [weak self] packets, protocols in
      guard let self, self.running else { return }
      self.queue.async {
        self.handle(packets: packets, protocols: protocols)
        self.readLoop()
      }
    }
  }

  private func startPoll() {
    let timer = DispatchSource.makeTimerSource(queue: queue)
    timer.schedule(deadline: .now() + 0.05, repeating: 0.05)
    timer.setEventHandler { [weak self] in
      self?.pollCore()
    }
    timer.resume()
    pollTimer = timer
  }

  private func handle(packets: [Data], protocols: [NSNumber]) {
    reloadBundleIfNeeded()
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    let mono = Int64(DispatchTime.now().uptimeNanoseconds / 1_000_000)
    var outbound: [Data] = []
    var outboundProto: [NSNumber] = []
    for (index, packet) in packets.enumerated() {
      let proto = index < protocols.count ? protocols[index] : PacketMetaIos.protocolNumber(packet)
      // iOS does not expose other apps' uids to a packet tunnel. uid 0 and an
      // empty app id are the honest attribution this platform can give.
      guard let io = try? UniFfi.netOnPacket(uid: 0, appId: "", packet: packet, nowUnixMs: now)
      else { continue }
      route(io: io, original: packet, proto: proto, now: now, mono: mono, outbound: &outbound, protocols: &outboundProto)
    }
    drainPoll(now: now, outbound: &outbound, protocols: &outboundProto)
    if !outbound.isEmpty {
      packetFlow.writePackets(outbound, withProtocols: outboundProto)
    }
  }

  private func pollCore() {
    guard running else { return }
    reloadBundleIfNeeded()
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    var outbound: [Data] = []
    var outboundProto: [NSNumber] = []
    drainPoll(now: now, outbound: &outbound, protocols: &outboundProto)
    if !outbound.isEmpty {
      packetFlow.writePackets(outbound, withProtocols: outboundProto)
    }
    let mono = Int64(DispatchTime.now().uptimeNanoseconds / 1_000_000)
    if let step = try? UniFfi.netForwardAdvance(generation: generation, nowMs: mono) {
      if !step.tun.isEmpty { writeTun(step.tun) }
      forwarder?.dispatch(step.sends)
    }
  }

  private func route(
    io: NetIo,
    original: Data,
    proto: NSNumber,
    now: Int64,
    mono: Int64,
    outbound: inout [Data],
    protocols: inout [NSNumber]
  ) {
    switch io.tag {
    case "drop":
      return
    case "inject", "tun":
      let bytes = io.bytes.isEmpty ? original : io.bytes
      outbound.append(bytes)
      protocols.append(PacketMetaIos.protocolNumber(bytes))
    case "forward_dns", "forward_dns_direct":
      dns?.submit(io: io, proto: proto, now: now)
    case "straight", "forward":
      offer(packet: io.bytes.isEmpty ? original : io.bytes, nowMs: mono)
    case "upstream", "datagram", "peer":
      upstream?.send(endpoint: io.endpoint, bytes: io.bytes)
    default:
      return
    }
  }

  private func receiveUpstream(_ datagram: Data, source: String) {
    guard running else { return }
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    let mono = Int64(DispatchTime.now().uptimeNanoseconds / 1_000_000)
    guard let io = try? UniFfi.netReceiveUpstream(datagram: datagram, source: source, nowUnixMs: now)
    else { return }
    var outbound: [Data] = []
    var protocols: [NSNumber] = []
    route(
      io: io, original: datagram, proto: PacketMetaIos.protocolNumber(datagram), now: now, mono: mono,
      outbound: &outbound, protocols: &protocols)
    drainPoll(now: now, outbound: &outbound, protocols: &protocols)
    if !outbound.isEmpty {
      packetFlow.writePackets(outbound, withProtocols: protocols)
    }
  }

  private func offer(packet: Data, nowMs: Int64) {
    guard let step = try? UniFfi.netForwardOffer(
      generation: generation, packet: packet, nowMs: nowMs)
    else { return }
    if !step.tun.isEmpty { writeTun(step.tun) }
    forwarder?.dispatch(step.sends)
  }

  private func drainPoll(now: Int64, outbound: inout [Data], protocols: inout [NSNumber]) {
    let mono = Int64(DispatchTime.now().uptimeNanoseconds / 1_000_000)
    for _ in 0..<64 {
      guard let io = try? UniFfi.netPoll(nowUnixMs: now) else { break }
      if io.tag == "idle" || io.tag == "none" { break }
      route(
        io: io, original: io.bytes, proto: PacketMetaIos.protocolNumber(io.bytes), now: now,
        mono: mono, outbound: &outbound, protocols: &protocols)
    }
  }

  private func writeTun(_ packets: [Data]) {
    packetFlow.writePackets(packets, withProtocols: PacketMetaIos.protocols(for: packets))
  }

  private func reloadBundleIfNeeded() {
    guard let url = try? PolicyFiles.url("policy_bundle.pb"),
      let stamp = (try? FileManager.default.attributesOfItem(atPath: url.path)[.modificationDate])
        as? Date
    else { return }
    if lastBundleStamp == stamp { return }
    lastBundleStamp = stamp
    NetworkSessionIos.applyLiveBundle()
  }
}
