import Foundation
import SafariServices

/// Serves the daemon projection. This handler does not decide policy.
final class SafariWebExtensionHandler: NSObject, NSExtensionRequestHandling {
    func beginRequest(with context: NSExtensionContext) {
        let home = NSHomeDirectory()
        let candidates = [
            "/Library/Application Support/Lock-In/safari-projection.pb",
            home + "/Library/Application Support/Lock-In/safari-projection.pb",
            home + "/Library/Application Support/Lock-In-dev/state/safari-projection.pb",
        ]
        var hosts: [String] = []
        var revision = 0
        for path in candidates {
            if let data = try? Data(contentsOf: URL(fileURLWithPath: path)), !data.isEmpty {
                let parsed = parseHosts(data)
                hosts = parsed.hosts
                revision = parsed.revision
                break
            }
        }
        let item = context.inputItems.first as? NSExtensionItem
        let message = item?.userInfo?[SFExtensionMessageKey] as? [String: Any]
        let type = message?["type"] as? String ?? "projection"
        var reply: [String: Any] = [
            "revision": revision,
            "hosts": hosts,
        ]
        if type == "check" {
            let host = (message?["host"] as? String ?? "").lowercased()
            let blocked = hosts.contains { host == $0 || host.hasSuffix(".\($0)") }
            reply["blocked"] = blocked
            reply["reason"] = blocked ? "Lock-In blocked this site." : ""
        }
        let response = NSExtensionItem()
        response.userInfo = [SFExtensionMessageKey: reply]
        context.completeRequest(returningItems: [response], completionHandler: nil)
    }

    func parseHosts(_ data: Data) -> (revision: Int, hosts: [String]) {
        // PolicyPush protobuf: field 1 revision, field 2 flows. Hosts are selector keys.
        var hosts: [String] = []
        var revision = 0
        var i = 0
        let bytes = [UInt8](data)
        while i < bytes.count {
            let key = Int(bytes[i]); i += 1
            let field = key >> 3
            let wire = key & 7
            if wire == 0 {
                guard let value = readVarint(bytes, &i) else { break }
                if field == 1 { revision = Int(exactly: value) ?? 0 }
            } else if wire == 2 {
                guard let len = readVarint(bytes, &i), let count = Int(exactly: len) else { break }
                guard count <= bytes.count - i else { break }
                let end = i + count
                if field == 2 {
                    hosts.append(contentsOf: hostsFromFlow(Array(bytes[i..<end])))
                }
                i = end
            } else {
                break
            }
        }
        return (revision, hosts)
    }

    func hostsFromFlow(_ bytes: [UInt8]) -> [String] {
        var hosts: [String] = []
        var i = 0
        while i < bytes.count {
            let key = Int(bytes[i]); i += 1
            let field = key >> 3
            let wire = key & 7
            if wire == 2 {
                guard let len = readVarint(bytes, &i), let count = Int(exactly: len) else { break }
                guard count <= bytes.count - i else { break }
                let end = i + count
                if field == 4 {
                    if let host = selectorHost(Array(bytes[i..<end])) {
                        hosts.append(host)
                    }
                }
                i = end
            } else if wire == 0 {
                guard readVarint(bytes, &i) != nil else { break }
            } else {
                break
            }
        }
        return hosts
    }

    func selectorHost(_ bytes: [UInt8]) -> String? {
        var kind = ""
        var key = ""
        var i = 0
        while i < bytes.count {
            let tag = Int(bytes[i]); i += 1
            let field = tag >> 3
            let wire = tag & 7
            if wire == 2 {
                guard let len = readVarint(bytes, &i), let count = Int(exactly: len) else { break }
                guard count <= bytes.count - i else { break }
                let end = i + count
                let text = String(bytes: bytes[i..<end], encoding: .utf8) ?? ""
                if field == 2 { kind = text }
                if field == 3 { key = text }
                i = end
            } else {
                break
            }
        }
        if kind == "host" && !key.isEmpty {
            return key.lowercased()
        }
        return nil
    }

    func readVarint(_ bytes: [UInt8], _ i: inout Int) -> UInt64? {
        var value: UInt64 = 0
        var shift = 0
        while i < bytes.count {
            let b = bytes[i]; i += 1
            if shift >= 64 { return nil }
            value |= UInt64(b & 0x7f) << shift
            if b & 0x80 == 0 { return value }
            shift += 7
        }
        return nil
    }
}
