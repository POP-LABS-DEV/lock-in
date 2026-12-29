import Foundation

/// Safari writes a unix-ms stamp. The app treats a stamp older than two minutes as stale.
enum IosHeartbeat {
  static let windowMs: Int64 = 120_000

  static func parse(_ text: String) -> Int64 {
    Int64(text.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 0
  }

  /// Prefer the newest stamp across App Group copies. A missing file is 0.
  static func newest(in urls: [URL]) -> Int64 {
    var best: Int64 = 0
    for url in urls {
      guard let text = try? String(contentsOf: url, encoding: .utf8) else { continue }
      best = max(best, parse(text))
    }
    return best
  }

  static func isFresh(stamp: Int64, nowMs: Int64, windowMs: Int64 = windowMs) -> Bool {
    stamp > 0 && (nowMs - stamp) < windowMs && nowMs >= stamp
  }
}
