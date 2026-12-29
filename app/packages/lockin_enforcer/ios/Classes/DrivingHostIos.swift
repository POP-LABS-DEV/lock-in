import CoreLocation
import Foundation

/// GPS speed watch for lock-in.extension.driving. Observe-only.
final class DrivingHostIos: NSObject, CLLocationManagerDelegate {
  static let shared = DrivingHostIos()
  private let manager = CLLocationManager()
  private var lastLimitKmh: Int64 = 0
  private var lastLimitKnown = false
  private var lastLimitAt: CLLocation?
  private var tripActive = false
  private var overCapSince: Int64 = 0
  private var signals: [Data] = []

  override init() {
    super.init()
    manager.delegate = self
    manager.desiredAccuracy = kCLLocationAccuracyBest
    manager.activityType = .automotiveNavigation
  }

  func rememberLiveLimit(latitude: Double, longitude: Double, limitKmh: Int64) {
    lastLimitKmh = max(0, limitKmh)
    lastLimitKnown = limitKmh > 0
    lastLimitAt = CLLocation(latitude: latitude, longitude: longitude)
  }

  func refresh() {
    guard drivingInstalled() else {
      stop()
      return
    }
    if ContextHostIos.shared.locationAllowed() {
      manager.startUpdatingLocation()
    }
    publish(from: manager.location)
  }

  func currentSignals() -> [Data] {
    signals
  }

  func note(location: CLLocation?) {
    publish(from: location)
  }

  func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
    publish(from: locations.last)
  }

  private func currentLimitKnown(_ location: CLLocation?) -> Bool {
    guard lastLimitKnown, let anchor = lastLimitAt, let location else { return false }
    return location.distance(from: anchor) <= 1500
  }

  private func stop() {
    manager.stopUpdatingLocation()
    tripActive = false
    overCapSince = 0
    signals = []
  }

  private func publish(from location: CLLocation?) {
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    let gpsOk = location != nil && (location?.horizontalAccuracy ?? -1) >= 0
    let speedMs = max(0, location?.speed ?? -1)
    let speedKmh = speedMs >= 0 ? Int64((speedMs * 3.6).rounded()) : 0
    if speedKmh >= 8 { tripActive = true }
    if speedKmh < 3 { tripActive = false }
    let limitKnown = currentLimitKnown(location)
    let over = limitKnown && speedKmh > lastLimitKmh
    if over {
      if overCapSince == 0 { overCapSince = now }
    } else {
      overCapSince = 0
    }
    let overFor = overCapSince == 0 ? 0 : max(0, (now - overCapSince) / 1000)
    let overBy = over ? speedKmh - lastLimitKmh : 0
    signals = [
      boolSig("gps_ok", gpsOk, now),
      intSig("speed_kmh", speedKmh, now),
      boolSig("trip_active", tripActive, now),
      intSig("limit_kmh", limitKnown ? lastLimitKmh : 0, now),
      boolSig("limit_known", limitKnown, now),
      intSig("over_cap_for_s", overFor, now),
      intSig("over_limit_by_kmh", overBy, now),
      intSig("over_limit_for_s", overFor, now),
      intSig("distracted_for_s", 0, now),
      boolSig("phone_interaction_while_moving", false, now),
    ]
  }

  private func drivingInstalled() -> Bool {
    guard let dir = try? PolicyFiles.directory() else { return false }
    let url = URL(fileURLWithPath: dir).appendingPathComponent("policy_bundle.pb")
    guard let bundle = try? Data(contentsOf: url) else { return false }
    return ProtoWalk.bundleHasEnabledExtension(bundle, id: "lock-in.extension.driving")
  }

  private func intSig(_ id: String, _ value: Int64, _ at: Int64) -> Data {
    signal(id: id, at: at, intValue: value, boolValue: nil)
  }

  private func boolSig(_ id: String, _ value: Bool, _ at: Int64) -> Data {
    signal(id: id, at: at, intValue: nil, boolValue: value)
  }

  private func signal(id: String, at: Int64, intValue: Int64?, boolValue: Bool?) -> Data {
    var value = Data()
    if let intValue {
      ProtoWire.writeInt64(&value, 2, intValue)
    }
    if let boolValue {
      ProtoWire.writeBool(&value, 1, boolValue)
    }
    var out = Data()
    ProtoWire.writeString(&out, 1, "lock-in.extension.driving")
    ProtoWire.writeString(&out, 2, id)
    ProtoWire.writeMessage(&out, 4, value)
    ProtoWire.writeInt64(&out, 5, at)
    return out
  }
}
