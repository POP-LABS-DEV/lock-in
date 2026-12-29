import 'package:file_picker/file_picker.dart';
import 'package:flutter/services.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart'
    show isAndroidHost, isIOSHost, isLinuxDesktop, isMacOSHost;
// ignore: implementation_imports
import 'package:lockin_enforcer/src/linux/daemon_client.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../device_api.g.dart';
import 'fail_closed_device_api.dart';
import 'macos_device_api.dart';

/// Selects the host device API. Mac talks to `lockind-macos`. iPhone uses the
/// Swift Pigeon [DeviceApi] hosted by `DeviceHostIos`. Neither falls through
/// to the other platform's host.
DeviceApi defaultDeviceApi() {
  if (isLinuxDesktop) return LinuxDeviceApi();
  if (isMacOSHost) return MacDeviceApi();
  if (isIOSHost) return DeviceApi();
  if (isAndroidHost) return DeviceApi();
  return FailClosedDeviceApi(
    reason: 'Lock-In has no device host for this platform. Device calls stay closed.',
  );
}

/// Compile-time verified implementation of every [DeviceApi] method over Linux `lockind` UDS gRPC.
///
/// Any Pigeon API change causes a Dart compile error here until Linux parity is updated.
class LinuxDeviceApi implements DeviceApi {
  LinuxDeviceApi({LinuxDaemonClient? client})
    : _client = client ?? LinuxDaemonClient.instance;

  final LinuxDaemonClient _client;

  @override
  // ignore: non_constant_identifier_names
  BinaryMessenger? get pigeonVar_binaryMessenger => null;

  @override
  // ignore: non_constant_identifier_names
  String get pigeonVar_messageChannelSuffix => '';

  Future<RpcValue> _call(String method, [List<RpcValue> args = const []]) =>
      _client.invokeDevice(method, args);

  @override
  Future<Uint8List> deviceState() async =>
      decodeBytes(await _call('deviceState'));

  @override
  Future<Uint8List> installedApps() async =>
      decodeBytes(await _call('installedApps'));

  @override
  Future<void> openPermission(String step) async {
    await _call('openPermission', [rpcString(step)]);
  }

  @override
  Future<void> requestBrowserRole() async {
    await _call('requestBrowserRole');
  }

  @override
  Future<Uint8List> pendingLink() async =>
      decodeBytes(await _call('pendingLink'));

  @override
  Future<void> openLink(String appId, String url, bool privateTab) async {
    await _call('openLink', [
      rpcString(appId),
      rpcString(url),
      rpcBool(privateTab),
    ]);
  }

  @override
  Future<Uint8List> netState() async => decodeBytes(await _call('netState'));

  @override
  Future<Uint8List> netRuntime() async =>
      decodeBytes(await _call('netRuntime'));

  @override
  Future<Uint8List> netBlockedRequests() async =>
      decodeBytes(await _call('netBlockedRequests'));

  @override
  Future<void> netClearBlockedRequests() async {
    await _call('netClearBlockedRequests');
  }

  @override
  Future<void> netImport(String text, Uint8List grant) async {
    await _call('netImport', [rpcString(text), rpcBytes(grant)]);
  }

  @override
  Future<void> netImportOpenvpn(String rawOvpn, Uint8List grant) async {
    await _call('netImportOpenvpn', [rpcString(rawOvpn), rpcBytes(grant)]);
  }

  @override
  Future<String> netImportTor(
    String displayName,
    Uint8List grant,
    String bridgeLine,
    String ptBinDir,
  ) async => decodeString(
    await _call('netImportTor', [
      rpcString(displayName),
      rpcBytes(grant),
      rpcString(bridgeLine),
      rpcString(ptBinDir),
    ]),
  );

  @override
  Future<String> netTorStatus() async =>
      decodeString(await _call('netTorStatus'));

  @override
  Future<List<String>> netImportFiles(
    List<WgFile> files,
    Uint8List grant,
  ) async {
    final encodedFiles = rpcList([
      for (final f in files)
        rpcMap({'name': rpcString(f.name), 'bytes': rpcBytes(f.bytes)}),
    ]);
    return decodeStringList(
      await _call('netImportFiles', [encodedFiles, rpcBytes(grant)]),
    );
  }

  @override
  Future<String> netActivate(String id, Uint8List grant) async => decodeString(
    await _call('netActivate', [rpcString(id), rpcBytes(grant)]),
  );

  @override
  Future<String> netDeactivate(Uint8List grant) async =>
      decodeString(await _call('netDeactivate', [rpcBytes(grant)]));

  @override
  Future<String> netRemove(String id, Uint8List grant) async =>
      decodeString(await _call('netRemove', [rpcString(id), rpcBytes(grant)]));

  @override
  Future<void> netRename(String id, String name) async {
    await _call('netRename', [rpcString(id), rpcString(name)]);
  }

  @override
  Future<String> netUpdate(
    String id,
    String name,
    String text,
    Uint8List grant,
  ) async => decodeString(
    await _call('netUpdate', [
      rpcString(id),
      rpcString(name),
      rpcString(text),
      rpcBytes(grant),
    ]),
  );

  @override
  Future<String> netTunnelConfig(String id) async =>
      decodeString(await _call('netTunnelConfig', [rpcString(id)]));

  @override
  Future<String> netStart() async => decodeString(await _call('netStart'));

  @override
  Future<String> netStop() async => decodeString(await _call('netStop'));

  @override
  Future<bool> netOtherVpnActive() async =>
      decodeBool(await _call('netOtherVpnActive'));

  @override
  Future<void> netSetSplit(List<String> included, List<String> excluded) async {
    await _call('netSetSplit', [
      rpcStringList(included),
      rpcStringList(excluded),
    ]);
  }

  @override
  Future<void> netSetDomainAllow(bool enabled, List<String> names) async {
    await _call('netSetDomainAllow', [rpcBool(enabled), rpcStringList(names)]);
  }

  @override
  Future<void> netSetLanBypass(bool enabled) async {
    await _call('netSetLanBypass', [rpcBool(enabled)]);
  }

  @override
  Future<void> netSetHops(List<String> tunnelIds) async {
    await _call('netSetHops', [rpcStringList(tunnelIds)]);
  }

  @override
  Future<void> netSetOnDemand(Uint8List rules) async {
    await _call('netSetOnDemand', [rpcBytes(rules)]);
  }

  @override
  Future<void> netSetMode(bool dnsOnly) async {
    await _call('netSetMode', [rpcBool(dnsOnly)]);
  }

  @override
  Future<bool> netSetForceSlot(bool? on) async =>
      decodeBool(await _call('netSetForceSlot', [rpcOptBool(on)]));

  @override
  Future<bool> netSetCoexist(bool? on) async =>
      decodeBool(await _call('netSetCoexist', [rpcOptBool(on)]));

  @override
  Future<void> pushBundle(Uint8List bundle) async {
    await _call('pushBundle', [rpcBytes(bundle)]);
  }

  @override
  Future<List<String>> pickBlockScreenImages() async {
    final files = await FilePicker.pickFiles(type: FileType.image);
    return [
      for (final f in files)
        if (f.path case final path? when path.isNotEmpty) path,
    ];
  }

  @override
  Future<void> dropBlockScreenImage(String id) async {
    await _call('dropBlockScreenImage', [rpcString(id)]);
  }

  @override
  Future<String> nfcReader() async => decodeString(await _call('nfcReader'));

  @override
  Future<void> writeNfcKey(Uint8List payload) async {
    await _call('writeNfcKey', [rpcBytes(payload)]);
  }

  @override
  Future<Uint8List> readNfcKey() async =>
      decodeBytes(await _call('readNfcKey'));

  @override
  Future<void> cancelNfc() async {
    await _call('cancelNfc');
  }

  @override
  Future<String> cameraState() async =>
      decodeString(await _call('cameraState'));

  @override
  Future<String> requestCamera() async =>
      decodeString(await _call('requestCamera'));

  @override
  Future<bool> biometricAuth() async =>
      decodeBool(await _call('biometricAuth'));

  @override
  Future<Uint8List> getBrowserRegistrations() async =>
      decodeBytes(await _call('getBrowserRegistrations'));

  @override
  Future<Uint8List> getExtensionCapabilities(String appId) async =>
      decodeBytes(await _call('getExtensionCapabilities', [rpcString(appId)]));

  @override
  Future<void> requestCapabilityReport(String appId) async {
    await _call('requestCapabilityReport', [rpcString(appId)]);
  }

  @override
  Future<LocationFix?> currentLocation() async {
    try {
      return decodeLocationFix(await _call('currentLocation', []));
    } catch (_) {
      return null;
    }
  }

  /// Grants or clears the desktop GeoClue2 location permission.
  Future<bool> setLocationPermission(bool granted) async {
    try {
      return decodeBool(
        await _call('setLocationPermission', [rpcBool(granted)]),
      );
    } catch (_) {
      return false;
    }
  }

  /// `granted`, whether GeoClue2 is running, and a daemon detail string.
  Future<({bool granted, bool geoclueAvailable, String detail})>
  locationStatus() async {
    try {
      final raw = await _call('locationStatus', []);
      if (!raw.hasMapValue()) {
        return (
          granted: false,
          geoclueAvailable: false,
          detail: 'Location status is unavailable.',
        );
      }
      final m = decodeMap(raw);
      return (
        granted: decodeBool(m['granted'] ?? RpcValue()),
        geoclueAvailable: decodeBool(m['geoclueAvailable'] ?? RpcValue()),
        detail: decodeString(m['detail'] ?? RpcValue()),
      );
    } catch (_) {
      return (
        granted: false,
        geoclueAvailable: false,
        detail: 'Could not read desktop location status.',
      );
    }
  }

  @override
  Future<List<String>> observedWifiSsids() async =>
      decodeStringList(await _call('observedWifiSsids'));

  @override
  Future<List<CellularSubInfo>> cellularSubscriptions() async => const [];

  @override
  Future<List<BondedBtDevice>> bondedBluetoothDevices() async {
    final raw = await _call('bondedBluetoothDevices');
    if (!raw.hasListValue()) return const [];
    return [
      for (final item in raw.listValue.items)
        () {
          final m = decodeMap(item);
          return BondedBtDevice(
            id: decodeString(m['id'] ?? RpcValue()),
            name: decodeString(m['name'] ?? RpcValue()),
            address: decodeString(m['address'] ?? RpcValue()),
          );
        }(),
    ];
  }

  @override
  Future<bool> hasContextPermission(String kind) async =>
      decodeBool(await _call('hasContextPermission', [rpcString(kind)]));

  @override
  Future<AppVersionInfo> appVersionInfo() async {
    final m = decodeMap(await _call('appVersionInfo'));
    return AppVersionInfo(
      versionName: decodeString(m['versionName'] ?? RpcValue()),
      versionCode: decodeInt(m['versionCode'] ?? RpcValue()),
      platform: decodeString(m['platform'] ?? RpcValue()),
      canSelfUpdate: decodeBool(m['canSelfUpdate'] ?? RpcValue()),
      silentInstallSupported: decodeBool(
        m['silentInstallSupported'] ?? RpcValue(),
      ),
      protectAppOverwrite: decodeBool(m['protectAppOverwrite'] ?? RpcValue()),
      unavailableReason: decodeString(m['unavailableReason'] ?? RpcValue()),
    );
  }

  @override
  Future<AppUpdateInstallResult> installAppUpdate(
    String filePath,
    String manifestJson,
    String manifestSigHex,
  ) async {
    final m = decodeMap(
      await _call('installAppUpdate', [
        rpcString(filePath),
        rpcString(manifestJson),
        rpcString(manifestSigHex),
      ]),
    );
    return AppUpdateInstallResult(
      status: decodeString(m['status'] ?? RpcValue()),
      message: decodeString(m['message'] ?? RpcValue()),
    );
  }
}

/// Decodes a `currentLocation` map, or null when the daemon has no fix.
LocationFix? decodeLocationFix(RpcValue raw) {
  if (raw.hasNullValue() || !raw.hasMapValue()) return null;
  final m = decodeMap(raw);
  final latitude = rpcNumber(m['latitude']);
  final longitude = rpcNumber(m['longitude']);
  if (latitude == null || longitude == null) return null;
  return LocationFix(
    latitude: latitude,
    longitude: longitude,
    accuracyMeters: rpcNumber(m['accuracyMeters']) ?? 0,
  );
}

double? rpcNumber(RpcValue? raw) {
  if (raw == null) return null;
  if (raw.hasDoubleValue()) return raw.doubleValue;
  if (raw.hasIntValue()) return raw.intValue.toDouble();
  return null;
}
