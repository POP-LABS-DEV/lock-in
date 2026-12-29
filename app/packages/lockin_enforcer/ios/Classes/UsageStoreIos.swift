import Foundation

/// DeviceActivity publishes usage into the App Group. The app encodes those
/// counters for Lock-In usage APIs. Apple does not give stock iOS a silent
/// per-app UsageStats feed.
enum UsageStoreIos {
  static let fileName = "ios-usage.json"

  struct Row: Codable {
    var key: String
    var foregroundMsDay: Int64
    var opensDay: Int32
    var dayStamp: String
  }

  static func noteThreshold(selector: String, minutes: Int) {
    var rows = load()
    let today = dayStamp()
    if let index = rows.firstIndex(where: { $0.key == selector && $0.dayStamp == today }) {
      rows[index].foregroundMsDay += Int64(minutes) * 60_000
      rows[index].opensDay += 1
    } else {
      rows.removeAll { $0.dayStamp != today }
      rows.append(
        Row(
          key: selector, foregroundMsDay: Int64(minutes) * 60_000, opensDay: 1, dayStamp: today))
    }
    save(rows)
  }

  static func counters() -> [Data] {
    let today = dayStamp()
    return load().filter { $0.dayStamp == today }.map(encode)
  }

  static func evalContextUsage() -> Data {
    var ctx = ProtoWire.evalContextNow()
    for counter in counters() {
      ProtoWire.writeMessage(&ctx, 5, counter)
    }
    return ctx
  }

  private static func encode(_ row: Row) -> Data {
    var selector = Data()
    ProtoWire.writeString(&selector, 2, "app")
    ProtoWire.writeString(&selector, 3, row.key)
    var out = Data()
    ProtoWire.writeMessage(&out, 1, selector)
    ProtoWire.writeInt64(&out, 2, row.foregroundMsDay)
    ProtoWire.writeInt32(&out, 4, row.opensDay)
    return out
  }

  private static func load() -> [Row] {
    let urls = [
      try? PolicyFiles.url(fileName),
      FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: LockInIds.appGroup)?
        .appendingPathComponent(fileName),
    ].compactMap { $0 }
    for url in urls {
      if let data = try? Data(contentsOf: url),
        let rows = try? JSONDecoder().decode([Row].self, from: data)
      {
        return rows
      }
    }
    return []
  }

  private static func save(_ rows: [Row]) {
    guard let data = try? JSONEncoder().encode(rows) else { return }
    if let url = try? PolicyFiles.url(fileName) {
      try? PolicyFiles.writeProtected(data, to: url)
    }
    if let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: LockInIds.appGroup)
    {
      try? PolicyFiles.writeProtected(data, to: group.appendingPathComponent(fileName))
    }
  }

  private static func dayStamp() -> String {
    let formatter = DateFormatter()
    formatter.calendar = Calendar.current
    formatter.dateFormat = "yyyy-MM-dd"
    return formatter.string(from: Date())
  }
}
