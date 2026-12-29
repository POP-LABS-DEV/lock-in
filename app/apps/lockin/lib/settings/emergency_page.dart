import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import 'settings_page.dart';

class EmergencyCodePage extends ConsumerStatefulWidget {
  const EmergencyCodePage({super.key});

  @override
  ConsumerState<EmergencyCodePage> createState() => _EmergencyCodePageState();
}

class _EmergencyCodePageState extends ConsumerState<EmergencyCodePage> {
  String? _code;
  String? _fault;

  Future<void> _request() async {
    final session = ref.read(buddySessionProvider);
    if (session is! BuddySession) {
      setState(() => _fault = 'This phone has no relay session.');
      return;
    }
    try {
      final code = await session.requestEmergencyCode();
      if (!mounted) return;
      setState(() {
        _code = code;
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not ask the relay for a code.');
    }
  }

  @override
  Widget build(BuildContext context) {
    return EmergencyCodeScreen(
      code: _code,
      fault: _fault,
      onBack: () => settingsBack(context),
      onRequest: _code == null ? () => unawaited(_request()) : null,
    );
  }
}
