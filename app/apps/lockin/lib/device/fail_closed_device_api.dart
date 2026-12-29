import 'package:flutter/services.dart';

import '../device_api.g.dart';

/// Fail-closed [DeviceApi] for hosts with no device plugin.
class FailClosedDeviceApi implements DeviceApi {
  FailClosedDeviceApi({required this.reason});

  final String reason;

  @override
  // ignore: non_constant_identifier_names
  BinaryMessenger? get pigeonVar_binaryMessenger => null;

  @override
  // ignore: non_constant_identifier_names
  String get pigeonVar_messageChannelSuffix => '';

  Future<T> _fail<T>() async {
    throw PlatformException(code: 'unimplemented', message: reason);
  }

  @override
  Future<Uint8List> deviceState() => _fail();

  @override
  Future<Uint8List> installedApps() => _fail();

  @override
  Future<void> openPermission(String step) => _fail();

  @override
  Future<void> requestBrowserRole() => _fail();

  @override
  Future<Uint8List> pendingLink() => _fail();

  @override
  Future<void> openLink(String appId, String url, bool privateTab) => _fail();

  @override
  Future<Uint8List> netState() => _fail();

  @override
  Future<Uint8List> netRuntime() => _fail();

  @override
  Future<Uint8List> netBlockedRequests() => _fail();

  @override
  Future<void> netClearBlockedRequests() => _fail();

  @override
  Future<void> netImport(String text, Uint8List grant) => _fail();

  @override
  Future<void> netImportOpenvpn(String rawOvpn, Uint8List grant) => _fail();

  @override
  Future<String> netImportTor(
    String displayName,
    Uint8List grant,
    String bridgeLine,
    String ptBinDir,
  ) => _fail();

  @override
  Future<String> netTorStatus() => _fail();

  @override
  Future<List<String>> netImportFiles(List<WgFile> files, Uint8List grant) =>
      _fail();

  @override
  Future<String> netActivate(String id, Uint8List grant) => _fail();

  @override
  Future<String> netDeactivate(Uint8List grant) => _fail();

  @override
  Future<String> netRemove(String id, Uint8List grant) => _fail();

  @override
  Future<void> netRename(String id, String name) => _fail();

  @override
  Future<String> netUpdate(
    String id,
    String name,
    String text,
    Uint8List grant,
  ) => _fail();

  @override
  Future<String> netTunnelConfig(String id) => _fail();

  @override
  Future<String> netStart() => _fail();

  @override
  Future<String> netStop() => _fail();

  @override
  Future<bool> netOtherVpnActive() => _fail();

  @override
  Future<void> netSetSplit(List<String> included, List<String> excluded) =>
      _fail();

  @override
  Future<void> netSetDomainAllow(bool enabled, List<String> names) => _fail();

  @override
  Future<void> netSetLanBypass(bool enabled) => _fail();

  @override
  Future<void> netSetHops(List<String> tunnelIds) => _fail();

  @override
  Future<void> netSetOnDemand(Uint8List rules) => _fail();

  @override
  Future<void> netSetMode(bool dnsOnly) => _fail();

  @override
  Future<bool> netSetForceSlot(bool? on) => _fail();

  @override
  Future<bool> netSetCoexist(bool? on) => _fail();

  @override
  Future<void> pushBundle(Uint8List bundle) => _fail();

  @override
  Future<List<String>> pickBlockScreenImages() => _fail();

  @override
  Future<void> dropBlockScreenImage(String id) => _fail();

  @override
  Future<String> nfcReader() => _fail();

  @override
  Future<void> writeNfcKey(Uint8List payload) => _fail();

  @override
  Future<Uint8List> readNfcKey() => _fail();

  @override
  Future<void> cancelNfc() => _fail();

  @override
  Future<String> cameraState() => _fail();

  @override
  Future<String> requestCamera() => _fail();

  @override
  Future<bool> biometricAuth() => _fail();

  @override
  Future<Uint8List> getBrowserRegistrations() => _fail();

  @override
  Future<Uint8List> getExtensionCapabilities(String appId) => _fail();

  @override
  Future<void> requestCapabilityReport(String appId) => _fail();

  @override
  Future<LocationFix?> currentLocation() => _fail();

  @override
  Future<List<String>> observedWifiSsids() => _fail();

  @override
  Future<List<CellularSubInfo>> cellularSubscriptions() => _fail();

  @override
  Future<List<BondedBtDevice>> bondedBluetoothDevices() => _fail();

  @override
  Future<bool> hasContextPermission(String kind) => _fail();

  @override
  Future<AppVersionInfo> appVersionInfo() => _fail();

  @override
  Future<AppUpdateInstallResult> installAppUpdate(
    String filePath,
    String manifestJson,
    String manifestSigHex,
  ) => _fail();
}
