import 'dart:io' as io;

/// Test override for [isLinuxDesktop]. Leave `null` in production.
bool? debugLinuxDesktopOverride;

/// Test override for [isMacOSHost]. Leave `null` in production.
bool? debugMacOSOverride;

/// Alias used by the Mac daemon client. Prefer [debugMacOSOverride].
bool? get debugMacDesktopOverride => debugMacOSOverride;
set debugMacDesktopOverride(bool? value) => debugMacOSOverride = value;

/// Test override for [isIOSHost]. Leave `null` in production.
bool? debugIOSOverride;

/// Test override for [isAndroidHost]. Leave `null` in production.
bool? debugAndroidOverride;

bool get _inFlutterTest => io.Platform.environment.containsKey('FLUTTER_TEST');

/// True when running as the live Linux desktop app (never inside `flutter test`
/// running on a Linux host, unless [debugLinuxDesktopOverride] is set).
bool get isLinuxDesktop =>
    debugLinuxDesktopOverride ?? (io.Platform.isLinux && !_inFlutterTest);

/// True when running as the live macOS app. `flutter test` stays on the Android
/// default unless [debugMacOSOverride] is set.
bool get isMacOSHost =>
    debugMacOSOverride ?? (io.Platform.isMacOS && !_inFlutterTest);

/// Alias used by the Mac daemon client and permissions page.
bool get isMacDesktop => isMacOSHost;

/// True when running as the live iOS app. `flutter test` stays on the Android
/// default unless [debugIOSOverride] is set.
bool get isIOSHost =>
    debugIOSOverride ?? (io.Platform.isIOS && !_inFlutterTest);

/// True on a real Android host, and inside `flutter test` unless a desktop or
/// iOS override is set. Existing widget tests keep the Android pigeon path.
bool get isAndroidHost {
  if (debugAndroidOverride != null) return debugAndroidOverride!;
  if (isLinuxDesktop || isMacOSHost || isIOSHost) return false;
  return io.Platform.isAndroid || _inFlutterTest;
}

/// macOS or Linux desktop. Used for reverse-QR display and native file pickers.
bool get isDesktopHost => isLinuxDesktop || isMacOSHost;
