import Foundation

import CoreLocation

/// Live extension facts iOS can publish: calendar gaps, driving, places, and Wi-Fi.
enum SignalHostIos {
  static func current() -> [Data] {
    var out: [Data] = []
    out.append(contentsOf: calendarSignals())
    out.append(contentsOf: DrivingHostIos.shared.currentSignals())
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    out.append(contentsOf: placeSignals(now: now))
    out.append(contentsOf: networkSignals(now: now))
    return out
  }

  static func refreshCalendar() {
    CalendarHostIos.requestAccess()
  }

  private static func calendarSignals() -> [Data] {
    guard CalendarHostIos.allowed() else { return [] }
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    let summary = CalendarHostIos.daySummary(nowUnixMs: now)
    let gaps = (summary.gaps ?? []).compactMap { $0 }
    var unlogged: Int64 = 0
    var largest: Int64 = 0
    for gap in gaps {
      let start = gap.startMs ?? 0
      let end = gap.endMs ?? 0
      let minutes = max(0, (end - start) / 60_000)
      unlogged += minutes
      if minutes > largest { largest = minutes }
    }
    let lastEnd = (summary.entries ?? []).compactMap { $0?.endMs }.max() ?? 0
    let sinceLast: Int64 = lastEnd == 0 ? -1 : max(0, (now - lastEnd) / 60_000)
    return [
      intSig("unlogged_minutes_today", unlogged, now),
      intSig("largest_gap_minutes", largest, now),
      intSig("minutes_since_last_entry", sinceLast, now),
      intSig("unlogged_gap_count", Int64(gaps.count), now),
    ]
  }

  private static func placeSignals(now: Int64) -> [Data] {
    guard let location = ContextHostIos.shared.lastLocation else { return [] }
    let bundle = liveBundle()
    var out: [Data] = []
    for place in ProtoWalk.places(from: bundle) {
      out.append(
        ProtoWire.signalBool(
          extensionId: "lockin.builtin.context",
          signalId: "inside_place",
          key: place.id,
          value: isInside(place: place, location: location),
          at: now))
    }
    return out
  }

  private static func networkSignals(now: Int64) -> [Data] {
    let ssids = ContextHostIos.shared.wifiSsids()
    guard let ssid = ssids.first, !ssid.isEmpty else { return [] }
    let known = ProtoWalk.savedWifiSsids(from: liveBundle())
    return [
      ProtoWire.signalBool(
        extensionId: "lockin.builtin.context",
        signalId: "unknown_wifi",
        key: "",
        value: !known.contains(ssid.lowercased()),
        at: now)
    ]
  }

  private static func isInside(place: ProtoWalk.PlaceFix, location: CLLocation) -> Bool {
    guard place.radiusMeters > 0 else { return false }
    let dest = CLLocation(latitude: place.latitude, longitude: place.longitude)
    let buffer = max(0, location.horizontalAccuracy)
    return location.distance(from: dest) + buffer < Double(place.radiusMeters)
  }

  private static func liveBundle() -> Data {
    guard let dir = try? PolicyFiles.directory() else { return Data() }
    return (try? Data(
      contentsOf: URL(fileURLWithPath: dir).appendingPathComponent("policy_bundle.pb"))) ?? Data()
  }

  private static func intSig(_ id: String, _ value: Int64, _ at: Int64) -> Data {
    var payload = Data()
    ProtoWire.writeInt64(&payload, 2, value)
    var out = Data()
    ProtoWire.writeString(&out, 1, "lock-in.extension.calendar")
    ProtoWire.writeString(&out, 2, id)
    ProtoWire.writeMessage(&out, 4, payload)
    ProtoWire.writeInt64(&out, 5, at)
    return out
  }
}
