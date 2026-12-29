import 'package:flutter/services.dart';

import '../device/linux_device_api.dart';
import '../device_api.g.dart';
import 'edit_result.dart';

import 'package:lockin_proto/lockin_proto.dart';

abstract class DeviceRepo {
  Future<Uint8List> state();

  Future<Uint8List> installedApps();

  Future<EditResult> openPermission(String step);

  Future<EditResult> requestBrowserRole();

  /// Browser registrations (heartbeat store).
  Future<BrowserRegistrations> getBrowserRegistrations();

  /// Extension capability report for [appId].
  Future<CapabilityReport> getExtensionCapabilities(String appId);

  /// Requests the extension to re-report capabilities.
  Future<void> requestCapabilityReport(String appId);

  /// `missing`, `off`, or `ready`. A missing reader never starts a session.
  Future<String> nfcReader();

  Future<void> writeNfcKey(Uint8List payload);

  Future<Uint8List> readNfcKey();

  Future<void> cancelNfc();

  /// `missing`, `denied`, or `ready`. Does not open the camera.
  Future<String> cameraState();

  /// Asks once. Returns the same labels as [cameraState].
  Future<String> requestCamera();

  Future<LocationFix?> currentLocation();

  /// Desktop GeoClue2 permission. Android keeps the OS permission and returns
  /// whether location is already granted.
  Future<bool> setLocationPermission(bool granted);

  /// Desktop location grant, GeoClue2 availability, and a status detail.
  /// Android reports the OS grant and treats GeoClue2 as not applicable.
  Future<({bool granted, bool geoclueAvailable, String detail})>
  locationStatus();

  Future<List<String>> observedWifiSsids();

  Future<List<CellularSubInfo>> cellularSubscriptions();

  Future<List<BondedBtDevice>> bondedBluetoothDevices();

  Future<bool> hasContextPermission(String kind);

  Future<AppVersionInfo> appVersionInfo();

  Future<AppUpdateInstallResult> installAppUpdate(
    String filePath,
    String manifestJson,
    String manifestSigHex,
  );
}

class HostDeviceRepo implements DeviceRepo {
  HostDeviceRepo(this._api);

  final DeviceApi _api;

  @override
  Future<Uint8List> state() => _api.deviceState();

  @override
  Future<Uint8List> installedApps() => _api.installedApps();

  @override
  Future<EditResult> openPermission(String step) =>
      _edit(() => _api.openPermission(step));

  @override
  Future<EditResult> requestBrowserRole() => _edit(_api.requestBrowserRole);

  @override
  Future<BrowserRegistrations> getBrowserRegistrations() async {
    final bytes = await _api.getBrowserRegistrations();
    return BrowserRegistrations.fromBuffer(bytes);
  }

  @override
  Future<CapabilityReport> getExtensionCapabilities(String appId) async {
    final bytes = await _api.getExtensionCapabilities(appId);
    return CapabilityReport.fromBuffer(bytes);
  }

  @override
  Future<void> requestCapabilityReport(String appId) =>
      _api.requestCapabilityReport(appId);

  @override
  Future<String> nfcReader() => _api.nfcReader();

  @override
  Future<void> writeNfcKey(Uint8List payload) => _api.writeNfcKey(payload);

  @override
  Future<Uint8List> readNfcKey() => _api.readNfcKey();

  @override
  Future<void> cancelNfc() => _api.cancelNfc();

  @override
  Future<String> cameraState() => _api.cameraState();

  @override
  Future<String> requestCamera() => _api.requestCamera();

  @override
  Future<LocationFix?> currentLocation() => _api.currentLocation();

  @override
  Future<bool> setLocationPermission(bool granted) {
    final api = _api;
    if (api is LinuxDeviceApi) return api.setLocationPermission(granted);
    return api.hasContextPermission('location');
  }

  @override
  Future<({bool granted, bool geoclueAvailable, String detail})>
  locationStatus() async {
    final api = _api;
    if (api is LinuxDeviceApi) return api.locationStatus();
    final granted = await api.hasContextPermission('location');
    return (granted: granted, geoclueAvailable: true, detail: '');
  }

  @override
  Future<List<String>> observedWifiSsids() => _api.observedWifiSsids();

  @override
  Future<List<CellularSubInfo>> cellularSubscriptions() =>
      _api.cellularSubscriptions();

  @override
  Future<List<BondedBtDevice>> bondedBluetoothDevices() =>
      _api.bondedBluetoothDevices();

  @override
  Future<bool> hasContextPermission(String kind) =>
      _api.hasContextPermission(kind);

  @override
  Future<AppVersionInfo> appVersionInfo() => _api.appVersionInfo();

  @override
  Future<AppUpdateInstallResult> installAppUpdate(
    String filePath,
    String manifestJson,
    String manifestSigHex,
  ) => _api.installAppUpdate(filePath, manifestJson, manifestSigHex);
}

Future<EditResult> _edit(Future<void> Function() call) async {
  try {
    await call();
    return const EditResult.ok();
  } catch (error) {
    return EditResult.from(error);
  }
}
