import Foundation

enum PacketMetaIos {
  static func protocolNumber(_ packet: Data) -> NSNumber {
    guard let first = packet.first else { return NSNumber(value: AF_INET) }
    return NSNumber(value: (first >> 4) == 6 ? AF_INET6 : AF_INET)
  }

  static func protocols(for packets: [Data]) -> [NSNumber] {
    packets.map(protocolNumber)
  }

  static func isIpv6(_ packet: Data) -> Bool {
    guard let first = packet.first else { return false }
    return (first >> 4) == 6
  }
}
