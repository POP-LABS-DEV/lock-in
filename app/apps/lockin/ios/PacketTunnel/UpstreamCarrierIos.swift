import Foundation
import Network

/// Physical UDP (and OpenVPN TCP) to the selected upstream. Incoming datagrams
/// go back through `netReceiveUpstream`.
final class UpstreamCarrierIos {
  private let queue: DispatchQueue
  private let onDatagram: (Data, String) -> Void
  private var udp: NWConnection?
  private var tcp: NWConnection?
  private var endpoint = ""

  init(queue: DispatchQueue, onDatagram: @escaping (Data, String) -> Void) {
    self.queue = queue
    self.onDatagram = onDatagram
  }

  func send(endpoint: String, bytes: Data) {
    guard !endpoint.isEmpty, !bytes.isEmpty else { return }
    if endpoint != self.endpoint {
      close()
      self.endpoint = endpoint
    }
    if looksTcp(endpoint) {
      sendTcp(bytes)
    } else {
      sendUdp(bytes)
    }
  }

  func close() {
    udp?.cancel()
    tcp?.cancel()
    udp = nil
    tcp = nil
    endpoint = ""
  }

  private func looksTcp(_ endpoint: String) -> Bool {
    TunnelStoreIos.text(id: TunnelStoreIos.load().activeId).lowercased().contains("proto tcp")
  }

  private func sendUdp(_ bytes: Data) {
    let conn = udp ?? connect(tcp: false)
    udp = conn
    conn.send(content: bytes, completion: .contentProcessed { _ in })
  }

  private func sendTcp(_ bytes: Data) {
    let conn = tcp ?? connect(tcp: true)
    tcp = conn
    conn.send(content: bytes, completion: .contentProcessed { _ in })
  }

  private func connect(tcp: Bool) -> NWConnection {
    let parsed = parse(endpoint)
    let conn = NWConnection(
      host: NWEndpoint.Host(parsed.host),
      port: NWEndpoint.Port(rawValue: parsed.port) ?? 51820,
      using: tcp ? .tcp : .udp)
    conn.start(queue: queue)
    receive(conn, tcp: tcp, source: endpoint)
    return conn
  }

  private func receive(_ conn: NWConnection, tcp: Bool, source: String) {
    if tcp {
      conn.receive(minimumIncompleteLength: 1, maximumLength: 16_384) { [weak self] data, _, complete, error in
        if let data, !data.isEmpty { self?.onDatagram(data, source) }
        if complete || error != nil { return }
        self?.receive(conn, tcp: tcp, source: source)
      }
    } else {
      conn.receiveMessage { [weak self] data, _, _, error in
        if let data, !data.isEmpty { self?.onDatagram(data, source) }
        if error != nil { return }
        self?.receive(conn, tcp: false, source: source)
      }
    }
  }

  private func parse(_ endpoint: String) -> (host: String, port: UInt16) {
    if endpoint.hasPrefix("["), let end = endpoint.firstIndex(of: "]") {
      let host = String(endpoint[endpoint.index(after: endpoint.startIndex)..<end])
      let portText = endpoint[endpoint.index(after: end)...].drop(while: { $0 == ":" })
      return (host, UInt16(portText) ?? 51820)
    }
    let parts = endpoint.split(separator: ":")
    if parts.count >= 2, let port = UInt16(parts.last!) {
      return (parts.dropLast().joined(separator: ":"), port)
    }
    return (endpoint, 51820)
  }
}
