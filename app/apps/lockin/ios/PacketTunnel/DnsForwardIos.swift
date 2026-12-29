import Foundation
import Network

/// Resolves allowed DNS the way Android does: DoH/DoT for `forward_dns`, and
/// a physical UDP/DoH query for `forward_dns_direct`. Answers go back through
/// `netReceiveDns`. Provider sockets leave on the physical interface; Apple
/// does not route Packet Tunnel sockets through the tun.
final class DnsForwardIos {
  private let callbackQueue = DispatchQueue(label: "lockin.dns", attributes: .concurrent)
  private let connectionQueue = DispatchQueue(label: "lockin.dns.conn", attributes: .concurrent)
  private let writeTun: (Data, NSNumber) -> Void

  init(writeTun: @escaping (Data, NSNumber) -> Void) {
    self.writeTun = writeTun
  }

  func submit(io: NetIo, proto: NSNumber, now: Int64) {
    let spec = io.endpoint
    let query = io.bytes
    let token = io.dnsToken
    callbackQueue.async {
      let answer = self.resolve(spec: spec, query: query)
      guard let answer, !answer.isEmpty else { return }
      if let reply = try? UniFfi.netReceiveDns(message: answer, nowUnixMs: now, token: token),
        !reply.bytes.isEmpty
      {
        self.writeTun(reply.bytes, proto)
      }
    }
  }

  private func resolve(spec: String, query: Data) -> Data? {
    let parts = spec.split(separator: " ").map(String.init)
    guard let kind = parts.first else { return nil }
    switch kind {
    case "doh":
      let host = parts.count > 2 ? parts[2] : "dns.adguard-dns.com"
      let path = parts.count > 3 ? parts[3] : "/dns-query"
      return doh(host: host, path: path, query: query)
    case "dot":
      let ip = parts.count > 1 ? parts[1] : "?"
      let host = parts.count > 2 ? parts[2] : "dns.adguard-dns.com"
      return dot(ip: ip, host: host, query: query)
        ?? doh(host: host, path: "/dns-query", query: query)
    case "udp":
      let hostPort = parts.count > 1 ? parts[1] : "1.1.1.1:53"
      return udpSpec(hostPort, query: query)
    default:
      if spec.contains(".") {
        return udpSpec(spec, query: query)
      }
      return nil
    }
  }

  private func udpSpec(_ hostPort: String, query: Data) -> Data? {
    if hostPort.hasPrefix("[") {
      let host = hostPort.split(separator: "]").first.map { String($0.dropFirst()) } ?? hostPort
      let port = UInt16(hostPort.split(separator: ":").last ?? "53") ?? 53
      return udp(host: host, port: port, query: query)
    }
    let split = hostPort.split(separator: ":")
    if split.count == 2, let port = UInt16(split[1]) {
      return udp(host: String(split[0]), port: port, query: query)
    }
    return udp(host: hostPort, port: 53, query: query)
  }

  private func doh(host: String, path: String, query: Data) -> Data? {
    let trimmed = path.hasPrefix("/") ? path : "/\(path)"
    guard let url = URL(string: "https://\(host)\(trimmed)") else { return nil }
    var request = URLRequest(url: url)
    request.httpMethod = "POST"
    request.setValue("application/dns-message", forHTTPHeaderField: "Content-Type")
    request.setValue("application/dns-message", forHTTPHeaderField: "Accept")
    request.httpBody = query
    request.timeoutInterval = 4
    let box = DispatchSemaphore(value: 0)
    var answer: Data?
    URLSession.shared.dataTask(with: request) { data, response, _ in
      if let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) {
        answer = data
      }
      box.signal()
    }.resume()
    _ = box.wait(timeout: .now() + 5)
    return answer
  }

  private func dot(ip: String, host: String, query: Data) -> Data? {
    let connectHost = (ip == "?" || ip.isEmpty) ? host : ip
    let tls = NWProtocolTLS.Options()
    sec_protocol_options_set_tls_server_name(tls.securityProtocolOptions, host)
    let conn = NWConnection(
      host: NWEndpoint.Host(connectHost), port: 853, using: NWParameters(tls: tls))
    var framed = Data([UInt8((query.count >> 8) & 0xff), UInt8(query.count & 0xff)])
    framed.append(query)
    guard let raw = exchange(conn: conn, payload: framed), raw.count > 2 else { return nil }
    return raw.dropFirst(2)
  }

  private func udp(host: String, port: UInt16, query: Data) -> Data? {
    let conn = NWConnection(
      host: NWEndpoint.Host(host),
      port: NWEndpoint.Port(rawValue: port) ?? 53,
      using: .udp)
    return exchange(conn: conn, payload: query)
  }

  private func exchange(conn: NWConnection, payload: Data) -> Data? {
    let box = DispatchSemaphore(value: 0)
    let lock = NSLock()
    var answer: Data?
    var signaled = false
    let finish: (Data?) -> Void = { data in
      lock.lock()
      let already = signaled
      if !already {
        signaled = true
        answer = data
      }
      lock.unlock()
      if !already {
        box.signal()
      }
    }
    conn.stateUpdateHandler = { state in
      if case .failed = state { finish(nil) }
      if case .ready = state {
        conn.send(content: payload, completion: .contentProcessed { _ in
          conn.receive(minimumIncompleteLength: 1, maximumLength: 4096) { data, _, _, _ in
            finish(data)
            conn.cancel()
          }
        })
      }
    }
    conn.start(queue: connectionQueue)
    _ = box.wait(timeout: .now() + 5)
    conn.cancel()
    lock.lock()
    let result = answer
    lock.unlock()
    return result
  }
}
