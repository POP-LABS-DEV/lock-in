import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../platform/capabilities.dart';
import 'settings_page.dart';

class PrivacySecurityPage extends ConsumerWidget {
  const PrivacySecurityPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (PlatformCapabilities.isDesktop) {
      return const _LinuxPrivacySecurityPage();
    }
    final session = ref.watch(buddySessionProvider);
    final phone = session is BuddySession ? session.phone : null;
    if (session == null || phone == null) {
      return PrivacySecurityScreen(
        relayStatusTitle: 'Not connected to a relay',
        relayStatusDetail:
            'Rules and enforcement run locally on ${PlatformCapabilities.deviceNoun}. No device keys '
            'have been registered with a relay yet.',
        relayStatusBadge: 'Local only',
        relayStatusTone: LockinTone.neutral,
        onOpenLegal: () => context.push('/settings/legal'),
        onBack: () => settingsBack(context),
      );
    }
    final sharesAllowed = session.sharesAllowed;
    final deviceId = phone.session.deviceId;
    return PrivacySecurityScreen(
      relayStatusTitle: sharesAllowed
          ? 'Pinned relay connected'
          : 'Key shares stay on this phone',
      relayStatusDetail: sharesAllowed
          ? 'All sync envelopes are end-to-end encrypted, and this relay '
                'matched a pinned attestation measurement.'
          : 'Sync envelopes are end-to-end encrypted with your keys. Because '
                'this relay is not pinned-attested, unlock key shares never '
                'leave this phone.',
      relayStatusBadge: sharesAllowed ? 'Pinned' : 'Encrypted',
      relayStatusTone: LockinTone.ok,
      deviceId: deviceId,
      onOpenLegal: () => context.push('/settings/legal'),
      onBack: () => settingsBack(context),
    );
  }
}

class _LinuxPrivacySecurityPage extends StatefulWidget {
  const _LinuxPrivacySecurityPage();

  @override
  State<_LinuxPrivacySecurityPage> createState() =>
      _LinuxPrivacySecurityPageState();
}

class _LinuxPrivacySecurityPageState extends State<_LinuxPrivacySecurityPage> {
  SyncStatusEvent? _status;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final status = await DesktopDaemonClient.instance.getSyncStatus();
      if (mounted) setState(() => _status = status);
    } catch (_) {
      // Daemon offline: render the local-only summary below.
    }
  }

  @override
  Widget build(BuildContext context) {
    final status = _status;
    final connected = status?.connected ?? false;
    final relayAddr = status?.relayAddr ?? '';
    return PrivacySecurityScreen(
      relayStatusTitle: connected
          ? 'Encrypted sync via lockind'
          : 'Running locally on this computer',
      relayStatusDetail: connected
          ? 'End-to-end encrypted sync runs inside the root daemon'
                '${relayAddr.isNotEmpty ? ' ($relayAddr)' : ''}. Key shares '
                'stay on your devices.'
          : 'Rules and blocking run locally inside lockind. Pair with your '
                'phone in Other Devices to enable encrypted sync.',
      relayStatusBadge: connected ? 'Encrypted' : 'Local only',
      relayStatusTone: connected ? LockinTone.ok : LockinTone.neutral,
      deviceId: status?.deviceId,
      onOpenLegal: () => context.push('/settings/legal'),
      onBack: () => settingsBack(context),
    );
  }
}
