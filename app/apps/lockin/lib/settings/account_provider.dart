import 'dart:io' as io;
import 'dart:typed_data';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../platform/capabilities.dart';

class AccountIdentityState {
  const AccountIdentityState({
    this.profileName = '',
    this.avatarBytes,
    this.deviceName = '',
  });

  final String profileName;
  final Uint8List? avatarBytes;
  final String deviceName;

  String? get avatarInitial {
    final trimmed = profileName.trim();
    if (trimmed.isNotEmpty) return trimmed.substring(0, 1).toUpperCase();
    final dev = deviceName.trim();
    if (dev.isNotEmpty) return dev.substring(0, 1).toUpperCase();
    return null;
  }

  AccountIdentityState copyWith({
    String? profileName,
    Uint8List? avatarBytes,
    bool clearAvatar = false,
    String? deviceName,
  }) {
    return AccountIdentityState(
      profileName: profileName ?? this.profileName,
      avatarBytes: clearAvatar ? null : (avatarBytes ?? this.avatarBytes),
      deviceName: deviceName ?? this.deviceName,
    );
  }
}

class AccountIdentityNotifier extends Notifier<AccountIdentityState> {
  @override
  AccountIdentityState build() {
    Future<void>.microtask(refresh);
    return const AccountIdentityState();
  }

  Future<void> refresh() async {
    if (PlatformCapabilities.isDesktop) {
      try {
        final profile = await DesktopDaemonClient.instance.getAccountProfile();
        final status = await DesktopDaemonClient.instance.getSyncStatus();
        final host = status.displayName.trim().isNotEmpty
            ? status.displayName.trim()
            : io.Platform.localHostname;
        applyProfile(profile, deviceName: host);
      } catch (_) {}
      return;
    }
    final session = ref.read(buddySessionProvider);
    if (session is BuddySession) {
      try {
        final profile = await session.cachedProfile();
        applyProfile(profile, deviceName: session.displayName);
      } catch (_) {}
    }
  }

  void applyProfile(SyncedAccountProfile profile, {String? deviceName}) {
    final bytes = profile.avatarBytes.isEmpty
        ? null
        : Uint8List.fromList(profile.avatarBytes);
    state = AccountIdentityState(
      profileName: profile.displayName,
      avatarBytes: bytes,
      deviceName: deviceName ?? state.deviceName,
    );
  }

  void setDeviceName(String name) {
    state = state.copyWith(deviceName: name.trim());
  }
}

final accountIdentityProvider =
    NotifierProvider<AccountIdentityNotifier, AccountIdentityState>(
      AccountIdentityNotifier.new,
    );
