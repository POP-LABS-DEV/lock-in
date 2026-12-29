import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

/// Test override for [PlatformCapabilities.isIOS]. Leave `null` in production.
bool? get debugIosOverride => debugIOSOverride;
set debugIosOverride(bool? value) => debugIOSOverride = value;

/// Test override for [PlatformCapabilities.isMacOS]. Leave `null` in production.
bool? get debugMacOverride => debugMacOSOverride;
set debugMacOverride(bool? value) => debugMacOSOverride = value;

/// Single source of truth for platform capabilities across Android, Linux, macOS, and iOS.
///
/// Screens check capabilities rather than scattering `Platform.isAndroid` checks or forking UI.
/// Under `flutter test`, hosts default to Android so existing tests run unaltered unless a
/// debug override is set.
class PlatformCapabilities {
  const PlatformCapabilities._();

  static bool get isLinux => isLinuxDesktop;
  static bool get isMacOS => isMacOSHost;
  static bool get isMac => isMacOSHost;
  static bool get isIOS => isIOSHost;
  static bool get isAndroid => isAndroidHost;
  static bool get isDesktop => isDesktopHost;

  static bool get supportsNfc => isAndroid;
  static bool get supportsCameraQrScan => isAndroid || isIOS || isMacOS;
  static bool get supportsDeviceOwner => isAndroid;
  static bool get supportsHealthConnect => isAndroid;
  static bool get supportsDrivingGps => isAndroid || isIOS;
  static bool get supportsCellularSim => isAndroid || isIOS;
  static bool get supportsLinkTrampoline => isAndroid;
  static bool get supportsForceVpnSlot => isAndroid;
  static bool get supportsTor => !isIOS;
  static bool get supportsScreenTime => isIOS;
  static bool get supportsSafariExtension => isIOS;
  static bool get supportsPacketTunnel => isIOS;
  static bool get supportsSupervisedMdm => isIOS;

  static bool get supportsLinuxProtections => isLinux;
  static bool get supportsMacProtections => isMacOS;
  static bool get supportsIosScreenTime => isIOS;
  static bool get supportsReverseQrDisplay => isDesktop;
  static bool get supportsNativeFilePicker => isDesktop || isIOS;

  static String get deviceNoun {
    if (isLinux || isMacOS) return 'this computer';
    if (isIOS) return 'this iPhone';
    return 'this device';
  }

  /// Relay [Platform] for this host. Tests default to Android with the rest of the suite.
  static Platform get relayPlatform {
    if (isLinux) return Platform.PLATFORM_LINUX;
    if (isMacOS) return Platform.PLATFORM_MACOS;
    if (isIOS) return Platform.PLATFORM_IOS;
    return Platform.PLATFORM_ANDROID;
  }
}
