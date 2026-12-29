import Foundation
import Network

/// Physical TCP/UDP for one packet-tunnel generation. Replies go back through netcore.
final class DirectForwardIos {
  private let generation: UInt64
  private let queue: DispatchQueue
  private let writeTun: ([Data]) -> Void
  private var tcp: [UInt64: NWConnection] = [:]
  private var udp: [UInt64: NWConnection] = [:]

  init(generation: UInt64, queue: DispatchQueue, writeTun: @escaping ([Data]) -> Void) {
    self.generation = generation
    self.queue = queue
    self.writeTun = writeTun
  }

  func dispatch(_ sends: [ForwardSend]) {
    for send in sends {
      if send.tcp {
        sendTcp(send)
      } else {
        sendUdp(send)
      }
    }
  }

  func close() {
    tcp.values.forEach { $0.cancel() }
    udp.values.forEach { $0.cancel() }
    tcp.removeAll()
    udp.removeAll()
  }

  private func sendTcp(_ send: ForwardSend) {
    let conn = tcp[send.flow] ?? connect(send, tcp: true)
    tcp[send.flow] = conn
    if send.bytes.isEmpty { return }
    conn.send(content: send.bytes, completion: .contentProcessed { [weak self] error in
      if error != nil { self?.reset(flow: send.flow) }
    })
  }

  private func sendUdp(_ send: ForwardSend) {
    let conn = udp[send.flow] ?? connect(send, tcp: false)
    udp[send.flow] = conn
    conn.send(content: send.bytes, completion: .contentProcessed { [weak self] error in
      if error != nil { self?.reset(flow: send.flow) }
    })
  }

  private func connect(_ send: ForwardSend, tcp: Bool) -> NWConnection {
    let parsed = parseDest(send.dest, tcp: tcp)
    let conn = NWConnection(host: NWEndpoint.Host(parsed.host), port: parsed.port, using: tcp ? .tcp : .udp)
    conn.stateUpdateHandler = { [weak self] state in
      if case .failed = state { self?.reset(flow: send.flow) }
    }
    conn.start(queue: queue)
    receive(conn, flow: send.flow, tcp: tcp)
    return conn
  }

  private func parseDest(_ dest: String, tcp: Bool) -> (host: String, port: NWEndpoint.Port) {
    let fallback: NWEndpoint.Port = tcp ? 443 : 53
    if dest.hasPrefix("["), let end = dest.firstIndex(of: "]") {
      let host = String(dest[dest.index(after: dest.startIndex)..<end])
      let portText = dest[dest.index(after: end)...].drop(while: { $0 == ":" })
      return (host, NWEndpoint.Port(String(portText)) ?? fallback)
    }
    if dest.filter({ $0 == ":" }).count > 1 {
      return (dest, fallback)
    }
    let parts = dest.split(separator: ":")
    let host = String(parts.first ?? "0.0.0.0")
    let port = NWEndpoint.Port(String(parts.count > 1 ? parts[1] : (tcp ? "443" : "53"))) ?? fallback
    return (host, port)
  }

  private func receive(_ conn: NWConnection, flow: UInt64, tcp: Bool) {
    let handler: (Data?, NWConnection.ContentContext?, Bool, NWError?) -> Void = {
      [weak self] data, _, complete, error in
      guard let self else { return }
      if let data, !data.isEmpty {
        self.reply(flow: flow, bytes: data)
      }
      if complete || error != nil {
        self.reset(flow: flow)
        return
      }
      self.receive(conn, flow: flow, tcp: tcp)
    }
    if tcp {
      conn.receive(minimumIncompleteLength: 1, maximumLength: 16_384, completion: handler)
    } else {
      conn.receiveMessage { data, context, complete, error in
        handler(data, context, complete, error)
      }
    }
  }

  private func reply(flow: UInt64, bytes: Data) {
    let now = Int64(DispatchTime.now().uptimeNanoseconds / 1_000_000)
    guard let io = try? UniFfi.netForwardReply(
      generation: generation, flow: flow, bytes: bytes, nowMs: now)
    else { return }
    if !io.tun.isEmpty { writeTun(io.tun) }
    if !io.sends.isEmpty { dispatch(io.sends) }
  }

  private func reset(flow: UInt64) {
    tcp[flow]?.cancel()
    udp[flow]?.cancel()
    tcp[flow] = nil
    udp[flow] = nil
    let now = Int64(DispatchTime.now().uptimeNanoseconds / 1_000_000)
    if let io = try? UniFfi.netForwardReset(generation: generation, flow: flow, nowMs: now),
      !io.tun.isEmpty
    {
      writeTun(io.tun)
    }
  }
}
