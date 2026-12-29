import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart' show isDesktopHost;
import 'package:path_provider/path_provider.dart';

import 'linux_device_api.dart';

/// What the device-lock step asks for. Linux confirms through the session
/// (face, then the account password). [phone] is the Android wording.
String deviceLockAsk({
  String phone = 'Confirm with your fingerprint, face, or screen lock.',
}) => isDesktopHost ? 'Confirm with your face or password.' : phone;

final ValueNotifier<bool> appLockEnabled = ValueNotifier<bool>(false);

/// Concealed profiles unlocked until the app is backgrounded.
final revealedProfiles = RevealedProfiles();

class RevealedProfiles extends ChangeNotifier {
  final _ids = <String>{};

  bool contains(String id) => _ids.contains(id);

  Set<String> get ids => Set<String>.unmodifiable(_ids);

  void add(String id) {
    if (_ids.add(id)) notifyListeners();
  }

  void clear() {
    if (_ids.isEmpty) return;
    _ids.clear();
    notifyListeners();
  }
}

/// Shows a concealed profile's rules after device unlock. Remembers [profileId] until background.
Future<bool> revealProfile(String profileId, {required bool hidden}) async {
  if (!hidden || profileId.isEmpty) return true;
  if (revealedProfiles.contains(profileId)) return true;
  final ok = await authenticateDeviceLock();
  if (!ok) return false;
  revealedProfiles.add(profileId);
  return true;
}

bool isAuthenticatingDeviceLock = false;
int lastDeviceLockAuthUnixMs = 0;

/// How many times the account-password window was asked to open.
int deviceLockPromptCount = 0;
Future<bool>? _inFlightAuth;

Future<File?> _appLockFile() async {
  if (Platform.environment.containsKey('FLUTTER_TEST')) return null;
  try {
    final dir = await getApplicationSupportDirectory();
    return File('${dir.path}/app_lock_enabled');
  } catch (_) {
    return null;
  }
}

Future<bool> loadAppLockEnabled() async {
  final file = await _appLockFile();
  if (file == null) return appLockEnabled.value;
  try {
    if (file.existsSync()) {
      final enabled = file.readAsStringSync().trim() == '1';
      appLockEnabled.value = enabled;
      return enabled;
    }
  } on FileSystemException {
    // Keep current value when storage cannot be read.
  }
  return appLockEnabled.value;
}

Future<void> setAppLockEnabled(bool value) async {
  appLockEnabled.value = value;
  final file = await _appLockFile();
  if (file == null) return;
  try {
    await file.writeAsString(value ? '1' : '0', flush: true);
  } on FileSystemException {
    // Ignore storage write errors in non-host environments.
  }
}

Future<bool> authenticateDeviceLock() {
  final existing = _inFlightAuth;
  if (existing != null) return existing;
  final future = _runAuth();
  _inFlightAuth = future;
  return future;
}

Future<bool> _runAuth() async {
  deviceLockPromptCount++;
  isAuthenticatingDeviceLock = true;
  try {
    final ok = await defaultDeviceApi().biometricAuth();
    if (ok) {
      lastDeviceLockAuthUnixMs = DateTime.now().millisecondsSinceEpoch;
    }
    return ok;
  } catch (_) {
    return false;
  } finally {
    isAuthenticatingDeviceLock = false;
    _inFlightAuth = null;
  }
}
