import 'package:pigeon/pigeon.dart';

// Payloads are protobuf bytes. Paths are relative to app/packages/lockin_enforcer,
// which is where `just pigeon` runs pigeon.
/// One picked file: its name and its bytes. A `.zip` name or a `PK\x03\x04`
/// magic means the bytes are an archive; anything else is one wg-quick config.
class WgFile {
  String name;
  Uint8List bytes;
}

class LocationFix {
  LocationFix({
    required this.latitude,
    required this.longitude,
    required this.accuracyMeters,
  });

  double latitude;
  double longitude;
  double accuracyMeters;
}

class CellularSubInfo {
  CellularSubInfo({
    required this.subscriptionId,
    required this.displayName,
    required this.simSlotIndex,
    required this.isEmbedded,
  });

  int subscriptionId;
  String displayName;
  int simSlotIndex;
  bool isEmbedded;
}

class BondedBtDevice {
  BondedBtDevice({required this.id, required this.name, required this.address});

  String id;
  String name;
  String address;
}

class AppVersionInfo {
  AppVersionInfo({
    required this.versionName,
    required this.versionCode,
    required this.platform,
    required this.canSelfUpdate,
    required this.silentInstallSupported,
    required this.protectAppOverwrite,
    required this.unavailableReason,
  });

  String versionName;
  int versionCode;
  String platform;
  bool canSelfUpdate;
  bool silentInstallSupported;
  bool protectAppOverwrite;
  String unavailableReason;
}

class AppUpdateInstallResult {
  AppUpdateInstallResult({required this.status, required this.message});

  String status;
  String message;
}

@ConfigurePigeon(
  PigeonOptions(
    dartOut: '../../apps/lockin/lib/device_api.g.dart',
    kotlinOut: '../../apps/lockin/android/app/src/main/kotlin/chrisalexanderpop/lockin/app/DeviceApi.g.kt',
    kotlinOptions: KotlinOptions(package: 'chrisalexanderpop.lockin.app'),
    swiftOut: 'ios/Classes/DeviceApi.g.swift',
  ),
)
@HostApi()
abstract class DeviceApi {
  /// Encoded DeviceState.
  Uint8List deviceState();

  /// Encoded InstalledApps.
  Uint8List installedApps();

  void openPermission(String step);

  void requestBrowserRole();

  /// Encoded PendingLink. Empty when nothing is waiting.
  Uint8List pendingLink();

  void openLink(String appId, String url, bool privateTab);

  /// Encoded NetworkClientState.
  Uint8List netState();

  /// Encoded NetworkRuntimeState. Empty when the coordinator has not published one.
  Uint8List netRuntime();

  /// Encoded BlockedRequests recorded by the active VPN session.
  Uint8List netBlockedRequests();

  /// Clears recorded blocked requests in the active VPN session.
  void netClearBlockedRequests();

  /// Resolves endpoint hostnames off the main thread before signing.
  /// [grant] is an encoded Grant. Empty means no grant.
  @async
  void netImport(String text, Uint8List grant);

  /// Imports an OpenVPN config from raw .ovpn text.
  /// [grant] is an encoded Grant for upstream change protection.
  @async
  void netImportOpenvpn(String rawOvpn, Uint8List grant);

  /// Stores the built-in Tor upstream. Returns its tunnel id.
  /// [grant] is an encoded Grant. Import itself does not consume it.
  /// [bridgeLine] empty means normal Tor. Saving a line does not mean it is connected.
  /// [ptBinDir] empty uses the app native library directory for obfs4proxy or snowflake-client.
  @async
  String netImportTor(
    String displayName,
    Uint8List grant,
    String bridgeLine,
    String ptBinDir,
  );

  /// `stopped`, `bootstrapping:<percent>`, `ready`, `dormant`, or `failed`.
  String netTorStatus();

  /// Imports multiple .conf files or a .zip archive containing .conf files.
  /// Each file is signed with the device key and imported as a tunnel.
  /// Returns the tunnel IDs in import order.
  /// [grant] is an encoded Grant for upstream change protection.
  @async
  List<String> netImportFiles(List<WgFile> files, Uint8List grant);

  /// Coordinator status token. Empty when this call did not run a command.
  String netActivate(String id, Uint8List grant);

  /// Coordinator status token. Empty when this call did not run a command.
  String netDeactivate(Uint8List grant);

  /// Coordinator status token. Empty when this call did not run a command.
  String netRemove(String id, Uint8List grant);

  /// Renames a stored tunnel. No grant required (signed config unchanged).
  void netRename(String id, String name);

  /// Updates a stored tunnel's config. Requires grant when guard_upstreams is on.
  /// Returns the coordinator status token.
  @async
  String netUpdate(String id, String name, String text, Uint8List grant);

  /// Returns the stored wg-quick config text for a tunnel id, or empty if not found.
  String netTunnelConfig(String id);

  /// Asks for VPN consent when Android has not given it, then starts the
  /// Lock-In VPN service. State arrives through onNetState either way.
  /// The string is the coordinator status token, not a completion by itself.
  String netStart();

  /// Coordinator status token for the disable command.
  String netStop();

  /// True when another VPN app currently holds Android's active VPN transport.
  bool netOtherVpnActive();

  void netSetSplit(List<String> included, List<String> excluded);

  void netSetDomainAllow(bool enabled, List<String> names);

  void netSetLanBypass(bool enabled);

  void netSetHops(List<String> tunnelIds);

  /// Encoded OnDemandRules.
  void netSetOnDemand(Uint8List rules);

  /// `true` writes DNS-only. `false` writes full VPN.
  void netSetMode(bool dnsOnly);

  /// Null reads the stored switch. A value writes it. Returns what is stored.
  /// On takes Android's VPN slot. Off leaves another VPN app alone.
  bool netSetForceSlot(bool? on);

  /// Null reads Linux Coexist mode. A value writes it. Returns what is stored.
  /// Always false on Android.
  bool netSetCoexist(bool? on);

  /// Pushes a policy bundle to update network protections (requireVpn, guardUpstreams).
  void pushBundle(Uint8List bundle);

  /// Copies picked pictures into device-protected block-screen storage.
  /// Empty when the picker is cancelled. Skips a file that is not a bitmap.
  @async
  List<String> pickBlockScreenImages();

  /// Deletes one stored block-screen picture. A bad id is ignored.
  void dropBlockScreenImage(String id);

  /// "missing" when this phone has no NFC reader, "off" when NFC is switched
  /// off, "ready" when a tag can be written or read. Does not unlock.
  String nfcReader();

  /// Writes [payload] as MIME application/vnd.dev.lockin.nfc-key.
  /// Throws missing, off, or unwritable. Does not change protection.
  @async
  void writeNfcKey(Uint8List payload);

  /// Reads that MIME record. Throws missing, off, or wrong.
  @async
  Uint8List readNfcKey();

  /// Stops a write or a read that is still waiting for a tag.
  void cancelNfc();

  /// "missing" when this phone has no camera, "denied" when the permission
  /// is off, "ready" when a code can be scanned. Does not open the camera.
  String cameraState();

  /// Asks for the camera permission once. Returns the same labels as [cameraState].
  @async
  String requestCamera();

  /// Authenticates using device lock (biometric/PIN/pattern/password).
  /// Returns true on success, throws on failure/cancel.
  @async
  bool biometricAuth();

  /// Browser registrations (heartbeat store). Encoded BrowserRegistrations.
  Uint8List getBrowserRegistrations();

  /// Extension capability report for [appId]. Encoded CapabilityReport.
  Uint8List getExtensionCapabilities(String appId);

  /// Requests the extension to re-report capabilities.
  void requestCapabilityReport(String appId);

  /// Best last-known GPS/Network fix, or null when permission/provider is missing.
  LocationFix? currentLocation();

  /// Wi-Fi SSIDs currently connected or previously observed on this device.
  List<String> observedWifiSsids();

  /// Active physical SIM and eSIM subscriptions on this device.
  List<CellularSubInfo> cellularSubscriptions();

  /// Bonded classic Bluetooth devices on this device.
  List<BondedBtDevice> bondedBluetoothDevices();

  /// Whether a context permission ("location", "background_location", "phone_state", "bluetooth") is granted.
  bool hasContextPermission(String kind);

  /// Installed app version, platform update capability, and overwrite-protection state.
  AppVersionInfo appVersionInfo();

  /// Verifies and installs a downloaded self-update package/APK.
  /// Returns status: started, installed, pending_user_action, permission_required, blocked_overwrite, or failed.
  @async
  AppUpdateInstallResult installAppUpdate(
    String filePath,
    String manifestJson,
    String manifestSigHex,
  );
}

@FlutterApi()
abstract class DeviceEvents {
  void onNetState(Uint8List state);

  void onLink(Uint8List link);

  /// Only `/buddy/ask` is sent. Other strings are ignored by the app.
  void onAskRoute(String route);

  /// Live progress during native update verification, staging, and installation.
  /// [stage] is one of `verifying`, `staging`, `awaiting_confirmation`, `installing`.
  /// [progress] is in `[0.0, 1.0]`, or negative when indeterminate.
  void onUpdateProgress(String stage, double progress, String message);
}
