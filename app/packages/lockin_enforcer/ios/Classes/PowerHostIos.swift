import Foundation
import UIKit

/// Battery snapshot for EnforcerApi. iOS does not expose Android UID power ledgers.
enum PowerHostIos {
  static func snapshot(windowHours: Int64) -> Data {
    UIDevice.current.isBatteryMonitoringEnabled = true
    let level = UIDevice.current.batteryLevel
    let pct: Int32
    if level < 0 {
      pct = 0
    } else {
      pct = Int32((level * 100).rounded())
    }
    let charging =
      UIDevice.current.batteryState == .charging || UIDevice.current.batteryState == .full
    var overall = Data()
    ProtoWire.writeInt32(&overall, 7, pct)
    ProtoWire.writeBool(&overall, 8, charging)
    var out = Data()
    let window: Int32
    if windowHours <= 1 {
      window = 1
    } else if windowHours >= 168 {
      window = 3
    } else {
      window = 2
    }
    ProtoWire.writeInt32(&out, 1, window)
    ProtoWire.writeInt64(&out, 2, Int64(Date().timeIntervalSince1970 * 1000))
    ProtoWire.writeMessage(&out, 3, overall)
    if let prefs = try? Data(contentsOf: PolicyFiles.url("power-prefs.pb")), !prefs.isEmpty {
      ProtoWire.writeMessage(&out, 9, prefs)
    }
    return out
  }

  static func applyPrefs(_ prefs: Data) -> Data {
    try? PolicyFiles.writeProtected(prefs, to: PolicyFiles.url("power-prefs.pb"))
    return snapshot(windowHours: 24)
  }

  static func reset() {
    try? FileManager.default.removeItem(at: PolicyFiles.url("power-ledger.pb"))
  }
}
