import CoreBluetooth
import CoreLocation
import CoreTelephony
import Foundation
import NetworkExtension

final class ContextHostIos: NSObject, CLLocationManagerDelegate {
  static let shared = ContextHostIos()
  private let manager = CLLocationManager()
  private var last: CLLocation?
  var lastLocation: CLLocation? { last ?? manager.location }

  func start() {
    manager.delegate = self
    manager.desiredAccuracy = kCLLocationAccuracyHundredMeters
    if manager.authorizationStatus == .authorizedWhenInUse
      || manager.authorizationStatus == .authorizedAlways
    {
      manager.startUpdatingLocation()
    }
  }

  func requestLocation() {
    manager.requestWhenInUseAuthorization()
    manager.startUpdatingLocation()
  }

  func currentFix() -> LocationFix? {
    let location = last ?? manager.location
    guard let location else { return nil }
    return LocationFix(
      latitude: location.coordinate.latitude,
      longitude: location.coordinate.longitude,
      accuracyMeters: location.horizontalAccuracy)
  }

  func locationAllowed() -> Bool {
    switch manager.authorizationStatus {
    case .authorizedAlways, .authorizedWhenInUse: return true
    default: return false
    }
  }

  func bluetoothAllowed() -> Bool {
    CBCentralManager.authorization == .allowedAlways
  }

  func wifiSsids() -> [String] {
    var ssids: [String] = []
    let box = DispatchSemaphore(value: 0)
    NEHotspotNetwork.fetchCurrent { network in
      if let ssid = network?.ssid, !ssid.isEmpty { ssids.append(ssid) }
      box.signal()
    }
    _ = box.wait(timeout: .now() + 2)
    return ssids
  }

  func cellular() -> [CellularSubInfo] {
    let info = CTTelephonyNetworkInfo()
    guard let providers = info.serviceSubscriberCellularProviders else { return [] }
    var rows: [CellularSubInfo] = []
    var index: Int64 = 0
    for (_, carrier) in providers {
      let name = carrier.carrierName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
      rows.append(
        CellularSubInfo(
          subscriptionId: index,
          displayName: name.isEmpty ? "SIM \(index + 1)" : name,
          simSlotIndex: index,
          isEmbedded: false))
      index += 1
    }
    return rows
  }

  func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
    last = locations.last
    DrivingHostIos.shared.note(location: last)
  }

  func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
    if locationAllowed() { manager.startUpdatingLocation() }
  }
}
